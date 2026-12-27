use anyhow::{Context as _, Result};
use etagere::{AtlasAllocator, size2};
use gpui::{
    AtlasBackend, AtlasInvalidationFlag, AtlasKey, AtlasState, AtlasTextureId, AtlasTextureKind,
    AtlasTextureList, AtlasTile, Bounds, DevicePixels, PlatformAtlas, Point, Size, TileId,
};
use gpui_util::collections::FxHashMap;
use parking_lot::Mutex;
use std::{borrow::Cow, ops, sync::Arc};
#[cfg(not(target_family = "wasm"))]
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use crate::WgpuContext;

const DEFAULT_ATLAS_SIZE: Size<DevicePixels> = Size {
    width: DevicePixels(1024),
    height: DevicePixels(1024),
};

const DEDICATED_TEXTURE_THRESHOLD: i32 = 512;
const MAX_PACKED_TILES_PER_TEXTURE: u32 = 16_384;

fn is_dedicated_size(size: Size<DevicePixels>) -> bool {
    size.width.0 > DEDICATED_TEXTURE_THRESHOLD || size.height.0 > DEDICATED_TEXTURE_THRESHOLD
}

fn device_size_to_etagere(size: Size<DevicePixels>) -> etagere::Size {
    size2(size.width.0, size.height.0)
}

fn etagere_point_to_device(point: etagere::Point) -> Point<DevicePixels> {
    Point {
        x: DevicePixels(point.x),
        y: DevicePixels(point.y),
    }
}

#[cfg(not(target_family = "wasm"))]
#[derive(Default)]
struct ReclaimPollState {
    running: bool,
    pending: Option<Arc<AtomicBool>>,
    stopped: bool,
}

pub struct WgpuAtlas {
    state: Mutex<AtlasState<WgpuAtlasTextures>>,
    submissions: Mutex<Vec<gpui::GpuSubmission>>,
    glyphs_invalidated: AtlasInvalidationFlag,
}

impl Drop for WgpuAtlas {
    fn drop(&mut self) {
        self.fail_pending_submissions();
        #[cfg(not(target_family = "wasm"))]
        {
            self.state.lock().backend.reclaim_poll.lock().stopped = true;
        }
    }
}

struct PendingUpload {
    bounds: Bounds<DevicePixels>,
    data: UploadPixels,
}

enum UploadPixels {
    Owned(Vec<u8>),
    Shared(Arc<Vec<u8>>),
}

impl AsRef<[u8]> for UploadPixels {
    fn as_ref(&self) -> &[u8] {
        match self {
            Self::Owned(data) => data,
            Self::Shared(data) => data,
        }
    }
}

struct WgpuAtlasTextures {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    max_texture_size: u32,
    color_texture_format: wgpu::TextureFormat,
    storage: WgpuAtlasStorage,
    scratch: Option<wgpu::Texture>,
    pending_uploads: FxHashMap<(AtlasTextureId, u32), smallvec::SmallVec<[PendingUpload; 1]>>,
    resource_generation: u64,
    next_texture_generation: u64,
    dropped_textures: bool,
    dropped_texture_count: u64,
    #[cfg(not(target_family = "wasm"))]
    reclaim_poll: Arc<Mutex<ReclaimPollState>>,
}

pub struct WgpuTextureInfo {
    pub view: wgpu::TextureView,
    /// Distinguishes new textures that reuse an [`AtlasTextureId`].
    pub generation: u64,
    /// Changes when queued pixels reach this allocation, without rebinding its view.
    pub(crate) content_version: u64,
}

impl WgpuAtlas {
    pub fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        color_texture_format: wgpu::TextureFormat,
    ) -> Self {
        let max_texture_size = device.limits().max_texture_dimension_2d;
        let state = AtlasState::new(WgpuAtlasTextures {
            device,
            queue,
            max_texture_size,
            color_texture_format,
            storage: WgpuAtlasStorage::default(),
            scratch: None,
            pending_uploads: FxHashMap::default(),
            next_texture_generation: 0,
            resource_generation: 0,
            dropped_textures: false,
            dropped_texture_count: 0,
            #[cfg(not(target_family = "wasm"))]
            reclaim_poll: Arc::new(Mutex::new(ReclaimPollState::default())),
        });
        let glyphs_invalidated = state.glyphs_invalidated_flag();
        WgpuAtlas {
            state: Mutex::new(state),
            submissions: Mutex::new(Vec::new()),
            glyphs_invalidated,
        }
    }

    pub fn from_context(context: &WgpuContext) -> Self {
        Self::new(
            context.device.clone(),
            context.queue.clone(),
            context.color_texture_format(),
        )
    }

    pub fn before_frame(&self) {
        self.state.lock().backend.flush_uploads();
    }

    fn queue_update(
        &self,
        key: &AtlasKey,
        bounds: Bounds<DevicePixels>,
        bytes: &[u8],
        shared: Option<&Arc<Vec<u8>>>,
    ) -> Result<()> {
        let mut lock = self.state.lock();
        let Some(tile) = lock.tile(key) else {
            return Ok(());
        };
        let texture = lock.backend.validate_upload(tile, bounds, bytes)?;
        let format = texture.format;
        let data = if format == wgpu::TextureFormat::Rgba8Unorm {
            let generation = texture.generation;
            // Dynamic textures have dedicated allocations. Do not block other
            // atlas users during conversion or queue the result on a replacement.
            if matches!(key, AtlasKey::DynamicTexture(_)) {
                drop(lock);
                let converted = swizzle_upload_data(bytes, format).into_owned();
                lock = self.state.lock();
                if lock.tile(key) != Some(tile)
                    || lock
                        .backend
                        .storage
                        .get(tile.texture_id)
                        .is_none_or(|t| t.generation != generation)
                {
                    return Ok(());
                }
                UploadPixels::Owned(converted)
            } else {
                UploadPixels::Owned(swizzle_upload_data(bytes, format).into_owned())
            }
        } else if let Some(shared) = shared {
            UploadPixels::Shared(Arc::clone(shared))
        } else {
            UploadPixels::Owned(bytes.to_vec())
        };
        lock.backend
            .pending_uploads
            .entry((tile.texture_id, tile.tile_id.0))
            .or_default()
            .push(PendingUpload {
                bounds: Bounds {
                    origin: tile.bounds.origin + bounds.origin,
                    size: bounds.size,
                },
                data,
            });
        Ok(())
    }

    pub fn take_dropped_textures(&self) -> bool {
        std::mem::take(&mut self.state.lock().backend.dropped_textures)
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn schedule_reclaim_poll(&self) {
        let (device, queue, reclaim_poll) = {
            let lock = self.state.lock();
            (
                Arc::clone(&lock.backend.device),
                Arc::clone(&lock.backend.queue),
                Arc::clone(&lock.backend.reclaim_poll),
            )
        };
        Self::schedule_reclaim_poll_with(device, queue, reclaim_poll);
    }

    #[cfg(not(target_family = "wasm"))]
    fn schedule_reclaim_poll_with(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        reclaim_poll: Arc<Mutex<ReclaimPollState>>,
    ) {
        let done = Arc::new(AtomicBool::new(false));
        queue.on_submitted_work_done({
            let done = Arc::clone(&done);
            move || {
                done.store(true, Ordering::Release);
            }
        });

        let mut state = reclaim_poll.lock();
        if state.stopped {
            return;
        }
        state.pending = Some(done);
        if state.running {
            return;
        }
        state.running = true;
        drop(state);

        if let Err(error) = std::thread::Builder::new()
            .name("wgpu-atlas-reclaim".to_owned())
            .spawn({
                let reclaim_poll = Arc::clone(&reclaim_poll);
                move || {
                    loop {
                        let mut target_done = {
                            let mut state = reclaim_poll.lock();
                            if state.stopped {
                                state.running = false;
                                break;
                            }
                            let Some(done) = state.pending.take() else {
                                state.running = false;
                                break;
                            };
                            done
                        };
                        let mut delay_ms = 16u64;
                        loop {
                            if target_done.load(Ordering::Acquire) {
                                break;
                            }
                            std::thread::sleep(Duration::from_millis(delay_ms));
                            {
                                let mut state = reclaim_poll.lock();
                                if state.stopped {
                                    state.running = false;
                                    return;
                                }
                            }
                            match device.poll(wgpu::PollType::Poll) {
                                Ok(wgpu::PollStatus::QueueEmpty) => break,
                                Ok(_) => {
                                    if target_done.load(Ordering::Acquire) {
                                        break;
                                    }
                                    let mut state = reclaim_poll.lock();
                                    if state.stopped {
                                        state.running = false;
                                        return;
                                    }
                                    if let Some(newer_done) = state.pending.take() {
                                        target_done = newer_done;
                                        delay_ms = 16;
                                    } else {
                                        delay_ms = (delay_ms * 2).min(250);
                                    }
                                }
                                Err(error) => {
                                    log::debug!("wgpu atlas reclaim poll stopped: {error}");
                                    reclaim_poll.lock().running = false;
                                    return;
                                }
                            }
                        }
                    }
                }
            })
        {
            log::warn!("failed to spawn wgpu atlas reclaim thread: {error}");
            reclaim_poll.lock().running = false;
        }
    }

    fn fail_pending_submissions(&self) {
        for receipt in self.take_gpu_submissions() {
            receipt.fail();
        }
    }

    pub(crate) fn take_gpu_submissions(&self) -> Vec<gpui::GpuSubmission> {
        std::mem::take(&mut *self.submissions.lock())
    }

    /// Returns the view backing `id`, or `None` once every tile in it has been
    /// removed. A scene can still reference such a texture when a cached view
    /// replays a paint from before the image was dropped, so callers must skip
    /// those sprites rather than assume the texture exists.
    pub fn get_texture_info(&self, id: AtlasTextureId) -> Option<WgpuTextureInfo> {
        let lock = self.state.lock();
        let texture = lock.backend.storage.get(id)?;
        Some(WgpuTextureInfo {
            view: texture.view.clone(),
            generation: texture.generation,
            content_version: texture.content_version,
        })
    }

    /// Clears all cached textures and tiles, forcing them to be recreated.
    /// Use this for incremental recovery when the device is still valid.
    pub fn clear(&self) {
        self.fail_pending_submissions();
        self.state.lock().clear(|textures| {
            textures.dropped_textures |= textures.storage.has_live_textures();
            textures.storage = WgpuAtlasStorage::default();
            textures.scratch = None;
            textures.pending_uploads.clear();
            textures.resource_generation = textures.resource_generation.wrapping_add(1);
        });
    }

    /// Handles device lost by clearing all textures and cached tiles.
    /// The atlas will lazily recreate textures as needed on subsequent frames.
    pub fn handle_device_lost(&self, context: &WgpuContext) {
        self.fail_pending_submissions();
        self.state.lock().clear(|textures| {
            textures.device = context.device.clone();
            textures.queue = context.queue.clone();
            textures.color_texture_format = context.color_texture_format();
            textures.storage = WgpuAtlasStorage::default();
            textures.scratch = None;
            textures.pending_uploads.clear();
            textures.max_texture_size = context.device.limits().max_texture_dimension_2d;
            textures.resource_generation = textures.resource_generation.wrapping_add(1);
            textures.dropped_textures = false;
            #[cfg(not(target_family = "wasm"))]
            {
                textures.reclaim_poll.lock().stopped = true;
                textures.reclaim_poll = Arc::new(Mutex::new(ReclaimPollState::default()));
            }
        });
    }
}

impl PlatformAtlas for WgpuAtlas {
    fn draw_texture(
        &self,
        key: &AtlasKey,
        bounds: Bounds<DevicePixels>,
        draw: gpui::TextureDraw,
    ) -> Result<()> {
        let mut state = self.state.lock();
        let tile = state.tile(key).context("missing dynamic texture")?;
        draw.validate(key, &tile, bounds)?;
        let gpu = &mut state.backend;
        // queue.write_texture is deferred until submit; flush earlier pixels before a source read.
        gpu.flush_uploads();
        let id = tile.texture_id;
        let dst = gpu.storage[id.kind]
            .textures
            .get_mut(id.index as usize)
            .and_then(Option::as_mut)
            .context("retired texture")?;
        let size = wgpu::Extent3d {
            width: bounds.size.width.0 as u32,
            height: bounds.size.height.0 as u32,
            depth_or_array_layers: 1,
        };
        if gpu.scratch.as_ref().is_none_or(|t| {
            t.width() < size.width || t.height() < size.height || t.format() != dst.format
        }) {
            gpu.scratch = Some(gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("dynamic texture scratch"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: dst.format,
                usage: wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
                texture_binding_view_dimension: None,
            }));
        }
        let tmp = gpu.scratch.as_ref().context("missing scratch")?;
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let at = |p: Point<DevicePixels>| wgpu::TexelCopyTextureInfo {
            texture: &dst.texture,
            mip_level: 0,
            aspect: wgpu::TextureAspect::All,
            origin: wgpu::Origin3d {
                x: p.x.0 as u32,
                y: p.y.0 as u32,
                z: 0,
            },
        };
        match draw {
            gpui::TextureDraw::Copy(src) => {
                encoder.copy_texture_to_texture(at(src), tmp.as_image_copy(), size)
            }
            gpui::TextureDraw::Fill([b, g, r, _]) => {
                let view = tmp.create_view(&Default::default());
                let color = wgpu::Color {
                    r: r as f64 / 255.,
                    g: g as f64 / 255.,
                    b: b as f64 / 255.,
                    a: 1.,
                };
                let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(color),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
            }
        }
        encoder.copy_texture_to_texture(tmp.as_image_copy(), at(bounds.origin), size);
        gpu.queue.submit([encoder.finish()]);
        dst.content_version = dst.content_version.wrapping_add(1);
        Ok(())
    }

    fn gpu_submission(&self) -> Result<gpui::GpuSubmission> {
        let submission = gpui::GpuSubmission::default();
        self.submissions.lock().push(submission.clone());
        Ok(submission)
    }

    fn poll_gpu_submissions(&self) {
        let device = self.state.lock().backend.device.clone();
        let _ = device.poll(wgpu::PollType::Poll);
    }

    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        self.state.lock().get_or_insert_with(key, build)
    }

    fn update(&self, key: &AtlasKey, bounds: Bounds<DevicePixels>, bytes: &[u8]) -> Result<()> {
        self.queue_update(key, bounds, bytes, None)
    }

    fn update_shared(
        &self,
        key: &AtlasKey,
        bounds: Bounds<DevicePixels>,
        bytes: &Arc<Vec<u8>>,
    ) -> Result<()> {
        self.queue_update(key, bounds, bytes, Some(bytes))
    }

    fn remove(&self, key: &AtlasKey) {
        #[cfg(not(target_family = "wasm"))]
        let reclaim_targets = {
            let mut lock = self.state.lock();
            let dropped_before = lock.backend.dropped_texture_count;
            lock.remove(key);
            (lock.backend.dropped_texture_count != dropped_before).then(|| {
                (
                    Arc::clone(&lock.backend.device),
                    Arc::clone(&lock.backend.queue),
                    Arc::clone(&lock.backend.reclaim_poll),
                )
            })
        };
        #[cfg(target_family = "wasm")]
        self.state.lock().remove(key);
        #[cfg(not(target_family = "wasm"))]
        if let Some((device, queue, reclaim_poll)) = reclaim_targets {
            match device.poll(wgpu::PollType::Poll) {
                Ok(wgpu::PollStatus::QueueEmpty) => {}
                Ok(_) => Self::schedule_reclaim_poll_with(device, queue, reclaim_poll),
                Err(error) => log::debug!("wgpu atlas remove poll skipped: {error}"),
            }
        }
    }

    fn remove_where(&self, predicate: &mut dyn FnMut(&AtlasKey) -> bool) {
        #[cfg(not(target_family = "wasm"))]
        let reclaim_targets = {
            let mut lock = self.state.lock();
            let dropped_before = lock.backend.dropped_texture_count;
            lock.remove_where(predicate);
            (lock.backend.dropped_texture_count != dropped_before).then(|| {
                (
                    Arc::clone(&lock.backend.device),
                    Arc::clone(&lock.backend.queue),
                    Arc::clone(&lock.backend.reclaim_poll),
                )
            })
        };
        #[cfg(target_family = "wasm")]
        self.state.lock().remove_where(predicate);
        #[cfg(not(target_family = "wasm"))]
        if let Some((device, queue, reclaim_poll)) = reclaim_targets {
            match device.poll(wgpu::PollType::Poll) {
                Ok(wgpu::PollStatus::QueueEmpty) => {}
                Ok(_) => Self::schedule_reclaim_poll_with(device, queue, reclaim_poll),
                Err(error) => log::debug!("wgpu atlas remove_where poll skipped: {error}"),
            }
        }
    }

    fn texture_bytes(&self, texture_id: AtlasTextureId) -> usize {
        self.state.lock().texture_bytes(texture_id)
    }

    fn take_glyphs_invalidated(&self) -> bool {
        self.glyphs_invalidated.take()
    }

    fn resource_generation(&self) -> u64 {
        self.state.lock().backend.resource_generation
    }

    fn contains(&self, key: &AtlasKey) -> bool {
        self.state.lock().contains(key)
    }
}

impl AtlasBackend for WgpuAtlasTextures {
    fn insert(
        &mut self,
        key: &AtlasKey,
        size: Size<DevicePixels>,
        bytes: &[u8],
    ) -> Result<AtlasTile> {
        let kind = key.texture_kind();
        let tile = self
            .allocate(
                size,
                kind,
                matches!(key, AtlasKey::Image(_)),
                matches!(key, AtlasKey::DynamicTexture(_)),
            )
            .context("failed to allocate")?;
        self.upload_texture(tile.texture_id, tile.tile_id, tile.bounds, bytes);
        Ok(tile)
    }

    fn remove(&mut self, tile: AtlasTile) {
        let id = tile.texture_id;
        let Some(texture_slot) = self.storage[id.kind].textures.get_mut(id.index as usize) else {
            return;
        };

        if let Some(mut texture) = texture_slot.take() {
            self.pending_uploads.remove(&(id, tile.tile_id.0));
            texture.allocator.deallocate(tile.tile_id.into());
            texture.decrement_ref_count();
            if texture.is_unreferenced() {
                self.dropped_textures = true;
                self.dropped_texture_count = self.dropped_texture_count.wrapping_add(1);
                self.storage[id.kind]
                    .free_list
                    .push(texture.id.index as usize);
            } else {
                *texture_slot = Some(texture);
            }
        }
    }

    fn texture_bytes(&self, texture_id: AtlasTextureId) -> usize {
        self.storage
            .get(texture_id)
            .map_or(0, |texture| texture.byte_size)
    }
}

impl WgpuAtlasTextures {
    fn allocate(
        &mut self,
        size: Size<DevicePixels>,
        texture_kind: AtlasTextureKind,
        is_image: bool,
        dynamic: bool,
    ) -> Option<AtlasTile> {
        let max_texture_size = self.max_texture_size as i32;
        if size.width.0 <= 0
            || size.height.0 <= 0
            || size.width.0 > max_texture_size
            || size.height.0 > max_texture_size
        {
            return None;
        }
        // OxideTerm: mutable framebuffers must not share an allocation with cached images.
        let dedicated = dynamic || is_dedicated_size(size);
        if !dedicated {
            let textures = &mut self.storage[texture_kind];

            if let Some(tile) = textures
                .iter_mut()
                .rev()
                .filter(|texture| !texture.dedicated && texture.is_image == is_image)
                .find_map(|texture| texture.allocate(size))
            {
                return Some(tile);
            }
        }

        let texture = self.push_texture(size, texture_kind, dedicated, is_image, dynamic);
        texture.allocate(size)
    }

    fn push_texture(
        &mut self,
        min_size: Size<DevicePixels>,
        kind: AtlasTextureKind,
        dedicated: bool,
        is_image: bool,
        dynamic: bool,
    ) -> &mut WgpuAtlasTexture {
        let max_texture_size = self.max_texture_size as i32;
        let max_atlas_size = Size {
            width: DevicePixels(max_texture_size),
            height: DevicePixels(max_texture_size),
        };

        let size = if dedicated {
            min_size.min(&max_atlas_size)
        } else {
            DEFAULT_ATLAS_SIZE.min(&max_atlas_size)
        };
        let format = match kind {
            AtlasTextureKind::Monochrome => wgpu::TextureFormat::R8Unorm,
            AtlasTextureKind::Subpixel | AtlasTextureKind::Polychrome => self.color_texture_format,
        };
        let bytes_per_pixel = match format {
            wgpu::TextureFormat::R8Unorm => 1usize,
            _ => 4usize,
        };
        let byte_size = (size.width.0 as usize)
            .saturating_mul(size.height.0 as usize)
            .saturating_mul(bytes_per_pixel);

        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("atlas"),
            size: wgpu::Extent3d {
                width: size.width.0 as u32,
                height: size.height.0 as u32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | if dynamic {
                    wgpu::TextureUsages::COPY_SRC
                } else {
                    wgpu::TextureUsages::empty()
                },
            view_formats: &[],
            texture_binding_view_dimension: None,
        });

        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        let texture_list = &mut self.storage[kind];
        let index = texture_list.free_list.pop();
        let generation = self.next_texture_generation;
        self.next_texture_generation = self.next_texture_generation.wrapping_add(1);

        let atlas_texture = WgpuAtlasTexture {
            id: AtlasTextureId {
                index: index.unwrap_or(texture_list.textures.len()) as u32,
                kind,
            },
            generation,
            content_version: 0,
            dedicated,
            is_image,
            byte_size,
            allocator: AtlasAllocator::new(device_size_to_etagere(size)),
            format,
            texture,
            view,
            live_atlas_keys: 0,
        };

        if let Some(ix) = index {
            texture_list.textures[ix] = Some(atlas_texture);
            texture_list
                .textures
                .get_mut(ix)
                .and_then(|t| t.as_mut())
                .expect("texture must exist")
        } else {
            texture_list.textures.push(Some(atlas_texture));
            texture_list
                .textures
                .last_mut()
                .and_then(|t| t.as_mut())
                .expect("texture must exist")
        }
    }

    fn upload_texture(
        &mut self,
        id: AtlasTextureId,
        tile_id: TileId,
        bounds: Bounds<DevicePixels>,
        bytes: &[u8],
    ) {
        let data = self
            .storage
            .get(id)
            .map(|texture| swizzle_upload_data(bytes, texture.format).into_owned())
            .unwrap_or_else(|| bytes.to_vec());

        self.pending_uploads
            .entry((id, tile_id.0))
            .or_default()
            .push(PendingUpload {
                bounds,
                data: UploadPixels::Owned(data),
            });
    }

    fn validate_upload(
        &self,
        tile: AtlasTile,
        bounds: Bounds<DevicePixels>,
        bytes: &[u8],
    ) -> Result<&WgpuAtlasTexture> {
        anyhow::ensure!(
            bounds.origin.x.0 >= 0 && bounds.origin.y.0 >= 0,
            "texture update origin must be non-negative"
        );
        anyhow::ensure!(
            bounds.size.width.0 > 0 && bounds.size.height.0 > 0,
            "texture update size must be positive"
        );
        let right = bounds
            .origin
            .x
            .0
            .checked_add(bounds.size.width.0)
            .context("texture update horizontal bounds overflow")?;
        let bottom = bounds
            .origin
            .y
            .0
            .checked_add(bounds.size.height.0)
            .context("texture update vertical bounds overflow")?;
        anyhow::ensure!(
            right <= tile.bounds.size.width.0 && bottom <= tile.bounds.size.height.0,
            "texture update exceeds the allocated tile bounds"
        );

        let texture = self
            .storage
            .get(tile.texture_id)
            .context("texture update references a missing texture")?;
        let expected_len = bounds.size.width.0 as usize
            * bounds.size.height.0 as usize
            * texture.bytes_per_pixel() as usize;
        anyhow::ensure!(
            bytes.len() == expected_len,
            "texture update contains {} bytes, expected {expected_len}",
            bytes.len()
        );
        Ok(texture)
    }

    fn flush_uploads(&mut self) {
        for ((id, _), uploads) in self.pending_uploads.drain() {
            let Some(texture) = self.storage[id.kind]
                .textures
                .get_mut(id.index as usize)
                .and_then(Option::as_mut)
            else {
                continue;
            };
            let bytes_per_pixel = texture.bytes_per_pixel();

            // A frame can include both the initial upload and several ordered dirty regions.
            for upload in uploads {
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture.texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: upload.bounds.origin.x.0 as u32,
                            y: upload.bounds.origin.y.0 as u32,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    upload.data.as_ref(),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(
                            upload.bounds.size.width.0 as u32 * bytes_per_pixel as u32,
                        ),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width: upload.bounds.size.width.0 as u32,
                        height: upload.bounds.size.height.0 as u32,
                        depth_or_array_layers: 1,
                    },
                );
            }
            // Version flushed writes, not pending updates that a frame cannot sample yet.
            texture.content_version = texture.content_version.wrapping_add(1);
        }
    }
}

#[derive(Default)]
struct WgpuAtlasStorage {
    monochrome_textures: AtlasTextureList<WgpuAtlasTexture>,
    subpixel_textures: AtlasTextureList<WgpuAtlasTexture>,
    polychrome_textures: AtlasTextureList<WgpuAtlasTexture>,
}

impl ops::Index<AtlasTextureKind> for WgpuAtlasStorage {
    type Output = AtlasTextureList<WgpuAtlasTexture>;
    fn index(&self, kind: AtlasTextureKind) -> &Self::Output {
        match kind {
            AtlasTextureKind::Monochrome => &self.monochrome_textures,
            AtlasTextureKind::Subpixel => &self.subpixel_textures,
            AtlasTextureKind::Polychrome => &self.polychrome_textures,
        }
    }
}

impl ops::IndexMut<AtlasTextureKind> for WgpuAtlasStorage {
    fn index_mut(&mut self, kind: AtlasTextureKind) -> &mut Self::Output {
        match kind {
            AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
            AtlasTextureKind::Subpixel => &mut self.subpixel_textures,
            AtlasTextureKind::Polychrome => &mut self.polychrome_textures,
        }
    }
}

impl WgpuAtlasStorage {
    fn get(&self, id: AtlasTextureId) -> Option<&WgpuAtlasTexture> {
        self[id.kind]
            .textures
            .get(id.index as usize)
            .and_then(|t| t.as_ref())
    }

    fn has_live_textures(&self) -> bool {
        self.monochrome_textures
            .textures
            .iter()
            .any(Option::is_some)
            || self.subpixel_textures.textures.iter().any(Option::is_some)
            || self
                .polychrome_textures
                .textures
                .iter()
                .any(Option::is_some)
    }
}

struct WgpuAtlasTexture {
    id: AtlasTextureId,
    generation: u64,
    content_version: u64,
    dedicated: bool,
    is_image: bool,
    byte_size: usize,
    allocator: AtlasAllocator,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    format: wgpu::TextureFormat,
    live_atlas_keys: u32,
}

impl WgpuAtlasTexture {
    fn allocate(&mut self, size: Size<DevicePixels>) -> Option<AtlasTile> {
        if !self.dedicated && self.live_atlas_keys >= MAX_PACKED_TILES_PER_TEXTURE {
            return None;
        }
        let allocation = self.allocator.allocate(device_size_to_etagere(size))?;
        let tile = AtlasTile {
            texture_id: self.id,
            tile_id: allocation.id.into(),
            padding: 0,
            bounds: Bounds {
                origin: etagere_point_to_device(allocation.rectangle.min),
                size,
            },
        };
        self.live_atlas_keys += 1;
        Some(tile)
    }

    fn bytes_per_pixel(&self) -> u8 {
        match self.format {
            wgpu::TextureFormat::R8Unorm => 1,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm => 4,
            _ => 4,
        }
    }

    fn decrement_ref_count(&mut self) {
        self.live_atlas_keys -= 1;
    }

    fn is_unreferenced(&self) -> bool {
        self.live_atlas_keys == 0
    }
}

fn swizzle_upload_data<'a>(bytes: &'a [u8], format: wgpu::TextureFormat) -> Cow<'a, [u8]> {
    match format {
        wgpu::TextureFormat::Rgba8Unorm => {
            let (pixels, tail) = bytes.as_chunks::<4>();
            let mut data = pixels
                .iter()
                .map(|&[b, g, r, a]| [r, g, b, a])
                .collect::<Vec<_>>()
                .into_flattened();
            data.extend_from_slice(tail);
            Cow::Owned(data)
        }
        _ => Cow::Borrowed(bytes),
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;
    use gpui::block_on;
    use gpui::{DynamicTextureId, DynamicTextureParams, ImageId, RenderImageParams};
    use std::sync::Arc;

    fn dynamic_texture_key(id: usize) -> AtlasKey {
        AtlasKey::DynamicTexture(DynamicTextureParams {
            texture_id: DynamicTextureId(id),
        })
    }

    fn texture_size(width: i32, height: i32) -> Size<DevicePixels> {
        Size {
            width: DevicePixels(width),
            height: DevicePixels(height),
        }
    }

    fn texture_bounds(x: i32, y: i32, width: i32, height: i32) -> Bounds<DevicePixels> {
        Bounds {
            origin: Point {
                x: DevicePixels(x),
                y: DevicePixels(y),
            },
            size: texture_size(width, height),
        }
    }

    fn test_device_and_queue() -> anyhow::Result<(Arc<wgpu::Device>, Arc<wgpu::Queue>)> {
        block_on(async {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::all(),
                flags: wgpu::InstanceFlags::default(),
                backend_options: wgpu::BackendOptions::default(),
                memory_budget_thresholds: wgpu::MemoryBudgetThresholds::default(),
                display: None,
            });
            let adapter = instance
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::LowPower,
                    compatible_surface: None,
                    force_fallback_adapter: false,
                    apply_limit_buckets: false,
                })
                .await
                .map_err(|error| anyhow::anyhow!("failed to request adapter: {error}"))?;
            let (device, queue) = adapter
                .request_device(&wgpu::DeviceDescriptor {
                    label: Some("wgpu_atlas_test_device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::downlevel_defaults()
                        .using_resolution(adapter.limits())
                        .using_alignment(adapter.limits()),
                    memory_hints: wgpu::MemoryHints::MemoryUsage,
                    trace: wgpu::Trace::Off,
                    experimental_features: wgpu::ExperimentalFeatures::disabled(),
                    default_queue: wgpu::QueueDescriptor::default(),
                })
                .await
                .map_err(|error| anyhow::anyhow!("failed to request device: {error}"))?;
            Ok((Arc::new(device), Arc::new(queue)))
        })
    }

    #[test]
    fn before_frame_skips_uploads_for_removed_texture() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;

        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
        let key = AtlasKey::Image(RenderImageParams {
            image_id: ImageId(1),
            frame_index: 0,
        });
        let size = Size {
            width: DevicePixels(1),
            height: DevicePixels(1),
        };
        let mut build = || Ok(Some((size, Cow::Owned(vec![0, 0, 0, 255]))));

        // Regression test: before the fix, this panicked in flush_uploads
        atlas
            .get_or_insert_with(key.clone(), &mut build)?
            .expect("tile should be created");
        let pixels = Arc::new(vec![1, 2, 3, 255]);
        atlas.update_shared(&key, texture_bounds(0, 0, 1, 1), &pixels)?;
        assert_eq!(Arc::strong_count(&pixels), 2);
        atlas.remove(&key);
        // A closed window may never flush another frame. Its queued pixels
        // must be available to the reader as soon as the tile is removed.
        assert_eq!(Arc::try_unwrap(pixels), Ok(vec![1, 2, 3, 255]));
        atlas.before_frame();
        Ok(())
    }

    #[test]
    fn remove_deallocates_tile_space_for_reuse() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

        let small = Size {
            width: DevicePixels(64),
            height: DevicePixels(64),
        };
        let medium = Size {
            width: DevicePixels(500),
            height: DevicePixels(500),
        };

        let make_key = |image_id: usize| {
            AtlasKey::Image(RenderImageParams {
                image_id: ImageId(image_id),
                frame_index: 0,
            })
        };
        let insert = |key: AtlasKey, size: Size<DevicePixels>| {
            let byte_count = (size.width.0 as usize) * (size.height.0 as usize) * 4;
            atlas
                .get_or_insert_with(key, &mut || {
                    Ok(Some((size, Cow::Owned(vec![0u8; byte_count]))))
                })
                .expect("allocation should succeed")
                .expect("callback returns Some")
        };

        let keeper_key = make_key(1);
        let medium_key_a = make_key(2);
        let medium_key_b = make_key(3);
        let medium_key_c = make_key(4);

        let keeper_tile = insert(keeper_key, small);
        let tile_a = insert(medium_key_a.clone(), medium);
        let tile_b = insert(medium_key_b, medium);
        assert_eq!(keeper_tile.texture_id, tile_a.texture_id);
        assert_eq!(keeper_tile.texture_id, tile_b.texture_id);

        atlas.remove(&medium_key_a);
        let tile_c = insert(medium_key_c, medium);
        assert_eq!(tile_c.texture_id, keeper_tile.texture_id);
        Ok(())
    }

    #[test]
    fn dynamic_textures_receive_dedicated_exact_size_allocations() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
        let size = texture_size(3, 2);
        let bytes = vec![0; 3 * 2 * 4];

        let first_key = dynamic_texture_key(1);
        let second_key = dynamic_texture_key(2);
        let mut first_build = || Ok(Some((size, Cow::Borrowed(bytes.as_slice()))));
        let mut second_build = || Ok(Some((size, Cow::Borrowed(bytes.as_slice()))));
        let first_tile = atlas
            .get_or_insert_with(first_key.clone(), &mut first_build)?
            .expect("first dynamic texture should be allocated");
        let second_tile = atlas
            .get_or_insert_with(second_key, &mut second_build)?
            .expect("second dynamic texture should be allocated");

        assert_ne!(first_tile.texture_id, second_tile.texture_id);
        assert_eq!(first_tile.bounds, texture_bounds(0, 0, 3, 2));
        assert_eq!(second_tile.bounds, texture_bounds(0, 0, 3, 2));

        let shared = Arc::new(vec![7; 24]);
        atlas.update_shared(&first_key, texture_bounds(0, 0, 3, 2), &shared)?;
        let lock = atlas.state.lock();
        let upload = lock.backend.pending_uploads[&(first_tile.texture_id, first_tile.tile_id.0)]
            .last()
            .unwrap();
        assert_eq!(upload.data.as_ref().as_ptr(), shared.as_ptr());
        let first_texture = lock
            .backend
            .storage
            .get(first_tile.texture_id)
            .expect("first backing texture should exist");
        assert_eq!(first_texture.texture.width(), 3);
        assert_eq!(first_texture.texture.height(), 2);
        Ok(())
    }

    #[test]
    fn dynamic_texture_update_offsets_and_swizzles_pending_upload() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Rgba8Unorm);
        let key = dynamic_texture_key(3);
        let size = texture_size(2, 2);
        let initial_bytes = vec![0; 2 * 2 * 4];
        let mut build = || Ok(Some((size, Cow::Borrowed(initial_bytes.as_slice()))));
        let tile = atlas
            .get_or_insert_with(key.clone(), &mut build)?
            .expect("dynamic texture should be allocated");
        atlas.before_frame();
        let before = atlas.get_texture_info(tile.texture_id).unwrap();

        let dirty_bytes = [0x10, 0x20, 0x30, 0x40, 0xAA, 0xBB, 0xCC, 0xDD];
        atlas.update(&key, texture_bounds(1, 0, 1, 2), &dirty_bytes)?;

        let lock = atlas.state.lock();
        let upload = lock
            .backend
            .pending_uploads
            .get(&(tile.texture_id, tile.tile_id.0))
            .and_then(|uploads| uploads.last())
            .expect("dirty upload should be queued");
        assert_eq!(upload.bounds, texture_bounds(1, 0, 1, 2));
        assert_eq!(
            upload.data.as_ref(),
            vec![0x30, 0x20, 0x10, 0x40, 0xCC, 0xBB, 0xAA, 0xDD]
        );
        drop(lock);
        let shared = Arc::new(vec![1, 2, 3, 4]);
        atlas.update_shared(&key, texture_bounds(0, 1, 1, 1), &shared)?;
        let lock = atlas.state.lock();
        let updates = &lock.backend.pending_uploads[&(tile.texture_id, tile.tile_id.0)];
        assert_eq!(updates[0].bounds, texture_bounds(1, 0, 1, 2));
        assert_eq!(updates[1].bounds, texture_bounds(0, 1, 1, 1));
        assert_eq!(updates[1].data.as_ref(), &[3, 2, 1, 4]);
        assert_eq!(shared.as_slice(), &[1, 2, 3, 4]);
        drop(lock);
        atlas.before_frame();
        let after = atlas.get_texture_info(tile.texture_id).unwrap();
        assert_eq!(after.generation, before.generation);
        assert_ne!(after.content_version, before.content_version);
        Ok(())
    }

    #[test]
    fn removing_dynamic_texture_drops_its_pending_uploads() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
        let key = dynamic_texture_key(4);
        let size = texture_size(2, 2);
        let bytes = vec![0; 2 * 2 * 4];
        let mut build = || Ok(Some((size, Cow::Borrowed(bytes.as_slice()))));
        let tile = atlas
            .get_or_insert_with(key.clone(), &mut build)?
            .expect("dynamic texture should be allocated");

        atlas.remove(&key);

        let lock = atlas.state.lock();
        assert!(
            lock.backend
                .pending_uploads
                .keys()
                .all(|(id, _)| *id != tile.texture_id)
        );
        assert!(lock.backend.storage.get(tile.texture_id).is_none());
        Ok(())
    }

    #[test]
    fn clearing_atlas_advances_resource_generation_and_drops_uploads() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
        let key = dynamic_texture_key(5);
        let size = texture_size(1, 1);
        let bytes = vec![0; 4];
        let mut build = || Ok(Some((size, Cow::Borrowed(bytes.as_slice()))));
        atlas
            .get_or_insert_with(key, &mut build)?
            .expect("dynamic texture should be allocated");

        assert_eq!(atlas.resource_generation(), 0);
        atlas.clear();
        assert_eq!(atlas.resource_generation(), 1);
        assert!(atlas.state.lock().backend.pending_uploads.is_empty());
        atlas.clear();
        assert_eq!(atlas.resource_generation(), 2);
        Ok(())
    }

    #[test]
    fn dynamic_texture_update_rejects_invalid_bounds_and_byte_count() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
        let key = dynamic_texture_key(6);
        let size = texture_size(2, 2);
        let bytes = vec![0; 2 * 2 * 4];
        let mut build = || Ok(Some((size, Cow::Borrowed(bytes.as_slice()))));
        atlas
            .get_or_insert_with(key.clone(), &mut build)?
            .expect("dynamic texture should be allocated");

        let out_of_bounds = atlas.update(&key, texture_bounds(2, 0, 1, 1), &[0; 4]);
        assert!(out_of_bounds.is_err());
        let wrong_byte_count = atlas.update(&key, texture_bounds(0, 0, 1, 1), &[0; 3]);
        assert!(wrong_byte_count.is_err());
        Ok(())
    }

    #[test]
    fn reused_texture_id_has_new_generation() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);
        let size = Size {
            width: DevicePixels(700),
            height: DevicePixels(700),
        };
        let make_key = |image_id| {
            AtlasKey::Image(RenderImageParams {
                image_id: ImageId(image_id),
                frame_index: 0,
            })
        };
        let insert = |key: AtlasKey| {
            atlas
                .get_or_insert_with(key, &mut || {
                    Ok(Some((
                        size,
                        Cow::Owned(vec![0; size.width.0 as usize * size.height.0 as usize * 4]),
                    )))
                })
                .expect("allocation should succeed")
                .expect("callback returns Some")
        };

        let first_key = make_key(1);
        let first_tile = insert(first_key.clone());
        let first_generation = atlas
            .get_texture_info(first_tile.texture_id)
            .context("first texture should exist")?
            .generation;
        atlas.remove(&first_key);
        assert!(atlas.get_texture_info(first_tile.texture_id).is_none());

        let second_tile = insert(make_key(2));
        let second_generation = atlas
            .get_texture_info(second_tile.texture_id)
            .context("second texture should exist")?
            .generation;

        assert_eq!(second_tile.texture_id, first_tile.texture_id);
        assert_ne!(second_generation, first_generation);
        Ok(())
    }

    #[test]
    fn swizzle_upload_data_preserves_bgra_uploads() {
        let input = vec![0x10, 0x20, 0x30, 0x40];
        assert_eq!(
            swizzle_upload_data(&input, wgpu::TextureFormat::Bgra8Unorm).as_ref(),
            input.as_slice()
        );
    }

    #[test]
    fn swizzle_upload_data_converts_bgra_to_rgba() {
        let input = vec![0x10, 0x20, 0x30, 0x40, 0xAA, 0xBB, 0xCC, 0xDD];
        assert_eq!(
            swizzle_upload_data(&input, wgpu::TextureFormat::Rgba8Unorm).as_ref(),
            &[0x30, 0x20, 0x10, 0x40, 0xCC, 0xBB, 0xAA, 0xDD]
        );
    }

    #[test]
    fn oversized_tiles_use_dedicated_exact_size_textures() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

        let wide = Size {
            width: DevicePixels(1400),
            height: DevicePixels(300),
        };
        let small = Size {
            width: DevicePixels(32),
            height: DevicePixels(32),
        };

        let wide_key = AtlasKey::Image(RenderImageParams {
            image_id: ImageId(1),
            frame_index: 0,
        });
        let small_key = AtlasKey::Image(RenderImageParams {
            image_id: ImageId(2),
            frame_index: 0,
        });

        let wide_tile = atlas
            .get_or_insert_with(wide_key.clone(), &mut || {
                Ok(Some((wide, Cow::Owned(vec![0u8; 1400 * 300 * 4]))))
            })?
            .context("wide tile should be allocated")?;
        let small_tile = atlas
            .get_or_insert_with(small_key, &mut || {
                Ok(Some((small, Cow::Owned(vec![0u8; 32 * 32 * 4]))))
            })?
            .context("small tile should be allocated")?;

        assert_ne!(wide_tile.texture_id, small_tile.texture_id);
        {
            let lock = atlas.state.lock();
            let wide_texture = lock
                .backend
                .storage
                .get(wide_tile.texture_id)
                .context("wide texture should exist")?;
            assert_eq!(wide_texture.texture.width(), 1400);
            assert_eq!(wide_texture.texture.height(), 300);
        }

        assert!(!atlas.take_dropped_textures());
        atlas.remove(&wide_key);
        assert!(atlas.get_texture_info(wide_tile.texture_id).is_none());
        assert!(atlas.get_texture_info(small_tile.texture_id).is_some());
        assert!(atlas.take_dropped_textures());
        assert!(!atlas.take_dropped_textures());
        Ok(())
    }

    #[test]
    fn transient_and_small_keeper_cycles_do_not_fragment_pages() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

        let make_key = |image_id: usize| {
            AtlasKey::Image(RenderImageParams {
                image_id: ImageId(image_id),
                frame_index: 0,
            })
        };
        let insert = |key: AtlasKey, size: Size<DevicePixels>| {
            let byte_count = (size.width.0 as usize) * (size.height.0 as usize) * 4;
            atlas
                .get_or_insert_with(key, &mut || {
                    Ok(Some((size, Cow::Owned(vec![0u8; byte_count]))))
                })
                .expect("allocation should succeed")
                .expect("callback returns Some")
        };

        for (base_id, transient_side) in [(0usize, 1000i32), (100usize, 500i32)] {
            let transient_size = Size {
                width: DevicePixels(transient_side),
                height: DevicePixels(transient_side),
            };
            let keeper_size = Size {
                width: DevicePixels(8),
                height: DevicePixels(8),
            };
            for step in 0..17 {
                let transient_key = make_key(base_id + step * 2);
                let keeper_key = make_key(base_id + step * 2 + 1);
                insert(transient_key.clone(), transient_size);
                insert(keeper_key, keeper_size);
                atlas.remove(&transient_key);
            }
        }

        let live_polychrome_textures = atlas
            .state
            .lock()
            .backend
            .storage
            .polychrome_textures
            .textures
            .iter()
            .filter(|slot| slot.is_some())
            .count();
        assert_eq!(live_polychrome_textures, 1);
        Ok(())
    }

    #[test]
    fn remove_cancels_pending_upload_on_shared_packed_texture() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

        let keeper_key = AtlasKey::Image(RenderImageParams {
            image_id: ImageId(1),
            frame_index: 0,
        });
        let transient_key = AtlasKey::Image(RenderImageParams {
            image_id: ImageId(2),
            frame_index: 0,
        });
        let small = Size {
            width: DevicePixels(32),
            height: DevicePixels(32),
        };

        let keeper_tile = atlas
            .get_or_insert_with(keeper_key, &mut || {
                Ok(Some((small, Cow::Owned(vec![0u8; 32 * 32 * 4]))))
            })?
            .context("keeper tile should be allocated")?;
        let transient_tile = atlas
            .get_or_insert_with(transient_key.clone(), &mut || {
                Ok(Some((small, Cow::Owned(vec![1u8; 32 * 32 * 4]))))
            })?
            .context("transient tile should be allocated")?;
        assert_eq!(keeper_tile.texture_id, transient_tile.texture_id);

        atlas.remove(&transient_key);
        let pending_uploads = &atlas.state.lock().backend.pending_uploads;
        assert_eq!(pending_uploads.len(), 1);
        assert!(pending_uploads.contains_key(&(keeper_tile.texture_id, keeper_tile.tile_id.0)));
        Ok(())
    }

    #[test]
    fn tiny_tile_churn_does_not_overlap_live_tile() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

        let total = 65_535usize;
        let tiny = Size {
            width: DevicePixels(1),
            height: DevicePixels(1),
        };
        let mut tiles = Vec::with_capacity(total);
        for index in 0..total {
            let key = AtlasKey::Image(RenderImageParams {
                image_id: ImageId(index + 1),
                frame_index: 0,
            });
            let tile = atlas
                .get_or_insert_with(key, &mut || {
                    Ok(Some((tiny, Cow::Borrowed(&[0u8, 0, 0, 255]))))
                })?
                .context("tiny tile should be allocated")?;
            tiles.push(tile);
        }

        let keeper_tile = *tiles.last().context("keeper tile should exist")?;
        for index in 0..(total - 1) {
            atlas.remove(&AtlasKey::Image(RenderImageParams {
                image_id: ImageId(index + 1),
                frame_index: 0,
            }));
        }

        let replacement = atlas
            .get_or_insert_with(
                AtlasKey::Image(RenderImageParams {
                    image_id: ImageId(total + 1),
                    frame_index: 0,
                }),
                &mut || Ok(Some((tiny, Cow::Borrowed(&[255u8, 0, 0, 255])))),
            )?
            .context("replacement tile should be allocated")?;

        if replacement.texture_id == keeper_tile.texture_id {
            assert_ne!(replacement.bounds.origin, keeper_tile.bounds.origin);
        }

        let mono_size = Size {
            width: DevicePixels(1),
            height: DevicePixels(8),
        };
        let mono_bytes = [255u8; 8];
        let mut mono_tiles = Vec::with_capacity(total);
        for index in 0..total {
            let key = AtlasKey::Svg(gpui::RenderSvgParams {
                path: gpui::SharedString::from(format!("g{index}")),
                size: mono_size,
            });
            let tile = atlas
                .get_or_insert_with(key, &mut || {
                    Ok(Some((mono_size, Cow::Borrowed(&mono_bytes))))
                })?
                .context("monochrome tile should be allocated")?;
            mono_tiles.push(tile);
        }

        let mono_keeper = *mono_tiles.last().context("mono keeper should exist")?;
        for index in 0..(total - 1) {
            atlas.remove(&AtlasKey::Svg(gpui::RenderSvgParams {
                path: gpui::SharedString::from(format!("g{index}")),
                size: mono_size,
            }));
        }

        let mono_replacement = atlas
            .get_or_insert_with(
                AtlasKey::Svg(gpui::RenderSvgParams {
                    path: gpui::SharedString::from("g_replacement"),
                    size: mono_size,
                }),
                &mut || Ok(Some((mono_size, Cow::Borrowed(&mono_bytes)))),
            )?
            .context("monochrome replacement should be allocated")?;

        if mono_replacement.texture_id == mono_keeper.texture_id {
            assert_ne!(mono_replacement.bounds.origin, mono_keeper.bounds.origin);
        }
        Ok(())
    }

    #[test]
    fn clear_reports_glyphs_invalidated_once() -> anyhow::Result<()> {
        let (device, queue) = test_device_and_queue()?;
        let atlas = WgpuAtlas::new(device, queue, wgpu::TextureFormat::Bgra8Unorm);

        assert!(!atlas.take_glyphs_invalidated());
        atlas.clear();
        assert!(atlas.take_glyphs_invalidated());
        assert!(!atlas.take_glyphs_invalidated());
        Ok(())
    }
}
