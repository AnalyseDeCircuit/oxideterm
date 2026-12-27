use anyhow::{Context as _, Result, ensure};
use etagere::AtlasAllocator;
use gpui::{
    AtlasBackend, AtlasInvalidationFlag, AtlasKey, AtlasState, AtlasTextureId, AtlasTextureKind,
    AtlasTextureList, AtlasTile, Bounds, DevicePixels, PlatformAtlas, Point, Size, TileId,
};
use objc2::{rc::Retained, runtime::ProtocolObject};
use objc2_metal::{
    MTLBlitCommandEncoder, MTLBuffer, MTLClearColor, MTLCommandBuffer, MTLCommandEncoder,
    MTLCommandQueue, MTLDevice, MTLLoadAction, MTLOrigin, MTLPixelFormat, MTLRegion,
    MTLRenderPassDescriptor, MTLResource, MTLResourceOptions, MTLSize, MTLStorageMode,
    MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureUsage,
};
use parking_lot::Mutex;
use std::{borrow::Cow, ptr::NonNull, sync::Arc};

const DEFAULT_ATLAS_SIZE: Size<DevicePixels> = Size {
    width: DevicePixels(1024),
    height: DevicePixels(1024),
};

const MAX_ATLAS_SIZE: Size<DevicePixels> = Size {
    width: DevicePixels(16384),
    height: DevicePixels(16384),
};

const DEDICATED_TEXTURE_THRESHOLD: i32 = 512;
const MAX_PACKED_TILES_PER_TEXTURE: u32 = 16_384;

fn is_dedicated_size(size: Size<DevicePixels>) -> bool {
    size.width.0 > DEDICATED_TEXTURE_THRESHOLD || size.height.0 > DEDICATED_TEXTURE_THRESHOLD
}

pub(crate) struct MetalAtlasFrameGuard {
    atlas: Arc<MetalAtlas>,
    frame: u64,
}

impl Drop for MetalAtlasFrameGuard {
    fn drop(&mut self) {
        self.atlas.finish_frame(self.frame);
    }
}

pub struct MetalAtlas {
    state: Mutex<AtlasState<MetalAtlasTextures>>,
    submissions: Mutex<Vec<gpui::GpuSubmission>>,
    uploads: Mutex<Vec<StreamUpload>>,
    queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    scratch: Mutex<Option<Retained<ProtocolObject<dyn MTLTexture>>>>,
    glyphs_invalidated: AtlasInvalidationFlag,
}

struct StreamUpload {
    texture: AtlasTextureId,
    bounds: Bounds<DevicePixels>,
    bytes: Vec<u8>,
}

impl MetalAtlas {
    pub(crate) fn new(
        device: Retained<ProtocolObject<dyn MTLDevice>>,
        supports_shared_storage: bool,
        queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    ) -> Self {
        let state = AtlasState::new(MetalAtlasTextures {
            device,
            supports_shared_storage,
            monochrome_textures: AtlasTextureList::default(),
            polychrome_textures: AtlasTextureList::default(),
            next_texture_generation: 0,
            next_frame_id: 0,
            in_flight_frames: Vec::new(),
            pending_deallocations: Vec::new(),
        });
        let glyphs_invalidated = state.glyphs_invalidated_flag();
        MetalAtlas {
            state: Mutex::new(state),
            submissions: Mutex::new(Vec::new()),
            uploads: Mutex::new(Vec::new()),
            queue,
            scratch: Mutex::new(None),
            glyphs_invalidated,
        }
    }

    pub(crate) fn begin_frame(self: &Arc<Self>) -> MetalAtlasFrameGuard {
        let frame = {
            let mut lock = self.state.lock();
            lock.backend.next_frame_id = lock.backend.next_frame_id.saturating_add(1);
            let frame = lock.backend.next_frame_id;
            lock.backend.in_flight_frames.push(frame);
            frame
        };
        MetalAtlasFrameGuard {
            atlas: Arc::clone(self),
            frame,
        }
    }

    pub(crate) fn finish_frame(&self, frame: u64) {
        self.state.lock().backend.finish_frame(frame);
    }

    /// Returns the GPU texture backing `id`, or `None` once every tile in it
    /// has been removed. A scene can still reference such a texture when a
    /// cached view replays a paint from before the image was dropped, so
    /// callers must skip those sprites rather than assume the texture exists.
    pub(crate) fn metal_texture(
        &self,
        id: AtlasTextureId,
    ) -> Option<Retained<ProtocolObject<dyn MTLTexture>>> {
        Some(self.state.lock().backend.texture(id)?.metal_texture.clone())
    }

    pub(crate) fn take_gpu_submissions(&self) -> Vec<gpui::GpuSubmission> {
        std::mem::take(&mut *self.submissions.lock())
    }

    pub(crate) fn encode_stream_uploads(
        &self,
        command: &ProtocolObject<dyn MTLCommandBuffer>,
    ) -> Result<()> {
        let lock = self.state.lock();
        let mut uploads = self.uploads.lock();
        if uploads.is_empty() {
            return Ok(());
        }
        let encoder = command
            .blitCommandEncoder()
            .context("creating stream blit encoder")?;
        let result = (|| {
            for upload in uploads.iter() {
                let Some(texture) = lock.backend.texture(upload.texture) else {
                    continue;
                };
                let width = upload.bounds.size.width.0 as usize;
                let height = upload.bounds.size.height.0 as usize;
                let pitch = (width * 4).div_ceil(256) * 256;
                let buffer = lock
                    .backend
                    .device
                    .newBufferWithLength_options(
                        pitch * height,
                        MTLResourceOptions::StorageModeShared,
                    )
                    .context("allocating stream staging buffer")?;
                // Rows are aligned for discrete Macs; the command buffer retains its resources.
                unsafe {
                    for y in 0..height {
                        std::ptr::copy_nonoverlapping(
                            upload.bytes.as_ptr().add(y * width * 4),
                            buffer.contents().as_ptr().cast::<u8>().add(y * pitch),
                            width * 4,
                        );
                    }
                    encoder.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                        &buffer, 0, pitch, pitch * height, MTLSize { width, height, depth: 1 },
                        &texture.metal_texture, 0, 0, MTLOrigin {
                            x: upload.bounds.origin.x.0 as usize, y: upload.bounds.origin.y.0 as usize, z: 0,
                        },
                    );
                }
            }
            Ok(())
        })();
        encoder.endEncoding();
        if result.is_ok() {
            uploads.clear();
        }
        result
    }
}

struct PendingTileDeallocation {
    required_frame: u64,
    texture_id: AtlasTextureId,
    texture_generation: u64,
    tile_id: TileId,
}

struct MetalAtlasTextures {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    supports_shared_storage: bool,
    monochrome_textures: AtlasTextureList<MetalAtlasTexture>,
    polychrome_textures: AtlasTextureList<MetalAtlasTexture>,
    next_texture_generation: u64,
    next_frame_id: u64,
    in_flight_frames: Vec<u64>,
    pending_deallocations: Vec<PendingTileDeallocation>,
}

impl PlatformAtlas for MetalAtlas {
    fn draw_texture(
        &self,
        key: &AtlasKey,
        bounds: Bounds<DevicePixels>,
        draw: gpui::TextureDraw,
    ) -> Result<()> {
        let dst = {
            let state = self.state.lock();
            let tile = state.tile(key).context("missing dynamic texture")?;
            draw.validate(key, &tile, bounds)?;
            let texture = state
                .backend
                .texture(tile.texture_id)
                .context("missing texture")?;
            texture
                .gpu_writes
                .store(true, std::sync::atomic::Ordering::Relaxed);
            texture.metal_texture.clone()
        };
        let width = bounds.size.width.0 as usize;
        let height = bounds.size.height.0 as usize;
        let origin = |p: Point<DevicePixels>| MTLOrigin {
            x: p.x.0 as usize,
            y: p.y.0 as usize,
            z: 0,
        };
        let zero = MTLOrigin { x: 0, y: 0, z: 0 };
        let size = MTLSize {
            width,
            height,
            depth: 1,
        };
        let mut scratch = self.scratch.lock();
        if scratch
            .as_ref()
            .is_none_or(|t| t.width() < width || t.height() < height)
        {
            let desc = MTLTextureDescriptor::new();
            // SAFETY: both extents were checked against the resident tile.
            unsafe {
                desc.setWidth(width);
                desc.setHeight(height);
            }
            desc.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
            desc.setUsage(MTLTextureUsage::RenderTarget);
            desc.setStorageMode(MTLStorageMode::Private);
            *scratch = Some(
                self.state
                    .lock()
                    .backend
                    .device
                    .newTextureWithDescriptor(&desc)
                    .context("allocating dynamic texture scratch")?,
            );
        }
        let tmp = scratch
            .as_ref()
            .context("missing dynamic texture scratch")?;
        let command = self
            .queue
            .commandBuffer()
            .context("creating texture command buffer")?;
        // Uploads and edits must be visible to later copies on the same renderer queue.
        if let gpui::TextureDraw::Fill([b, g, r, _]) = draw {
            let pass = MTLRenderPassDescriptor::new();
            // SAFETY: attachment zero is always present.
            let color = unsafe { pass.colorAttachments().objectAtIndexedSubscript(0) };
            color.setTexture(Some(tmp));
            color.setStoreAction(MTLStoreAction::Store);
            color.setLoadAction(MTLLoadAction::Clear);
            color.setClearColor(MTLClearColor {
                red: r as f64 / 255.,
                green: g as f64 / 255.,
                blue: b as f64 / 255.,
                alpha: 1.,
            });
            command
                .renderCommandEncoderWithDescriptor(&pass)
                .context("creating clear encoder")?
                .endEncoding();
        }
        let blit = command
            .blitCommandEncoder()
            .context("creating texture copy encoder")?;
        // SAFETY: the scratch is a distinct, retained BGRA8 resource covering the checked rectangle.
        unsafe {
            if let gpui::TextureDraw::Copy(src) = draw {
                blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                    &dst, 0, 0, origin(src), size, tmp, 0, 0, zero);
            }
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                tmp, 0, 0, zero, size, &dst, 0, 0, origin(bounds.origin));
        }
        blit.endEncoding();
        command.commit();
        Ok(())
    }

    fn update_shared(
        &self,
        key: &AtlasKey,
        bounds: Bounds<DevicePixels>,
        bytes: &Arc<Vec<u8>>,
    ) -> Result<()> {
        // replaceRegion is a CPU write and cannot be ordered after an in-flight blit.
        let state = self.state.lock();
        let tile = state.tile(key).context("missing dynamic texture")?;
        gpui::TextureDraw::Copy(bounds.origin).validate(key, &tile, bounds)?;
        let upload = AtlasUpload::new(tile.texture_id.kind, bounds.size, bytes)?;
        let dst = state
            .backend
            .texture(tile.texture_id)
            .context("missing texture")?;
        if !dst.gpu_writes.load(std::sync::atomic::Ordering::Relaxed) {
            return dst.upload(bounds.origin, &upload);
        }
        let pitch = upload.bytes_per_row.div_ceil(256) * 256;
        let height = bounds.size.height.0 as usize;
        let buffer = state
            .backend
            .device
            .newBufferWithLength_options(pitch * height, MTLResourceOptions::StorageModeShared)
            .context("allocating dynamic texture upload")?;
        let command = self
            .queue
            .commandBuffer()
            .context("creating texture upload command")?;
        let blit = command
            .blitCommandEncoder()
            .context("creating texture upload encoder")?;
        // SAFETY: AtlasUpload checked the byte count. Metal retains the padded staging buffer.
        unsafe {
            for (y, row) in bytes.chunks_exact(upload.bytes_per_row).enumerate() {
                std::ptr::copy_nonoverlapping(
                    row.as_ptr(),
                    buffer.contents().as_ptr().cast::<u8>().add(y * pitch),
                    row.len(),
                );
            }
            blit.copyFromBuffer_sourceOffset_sourceBytesPerRow_sourceBytesPerImage_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                &buffer, 0, pitch, pitch * height, MTLSize { width: bounds.size.width.0 as usize, height, depth: 1 },
                &dst.metal_texture, 0, 0, MTLOrigin { x: bounds.origin.x.0 as usize, y: bounds.origin.y.0 as usize, z: 0 });
        }
        blit.endEncoding();
        command.commit();
        Ok(())
    }

    fn contains(&self, key: &AtlasKey) -> bool {
        self.state.lock().contains(key)
    }

    fn stream_gpu_staging_bytes(&self, size: Size<DevicePixels>) -> Result<usize> {
        let width = usize::try_from(size.width.0)?;
        let height = usize::try_from(size.height.0)?;
        width
            .checked_mul(4)
            .and_then(|row| row.div_ceil(256).checked_mul(256))
            .and_then(|row| row.checked_mul(height))
            .context("stream upload size overflow")
    }

    fn stream_upload_staging_bytes(&self, size: Size<DevicePixels>) -> Result<usize> {
        let packed = usize::try_from(size.width.0)?
            .checked_mul(usize::try_from(size.height.0)?)
            .and_then(|n| n.checked_mul(4))
            .context("stream upload size overflow")?;
        packed
            .checked_add(self.stream_gpu_staging_bytes(size)?)
            .context("stream upload size overflow")
    }

    fn update_stream(
        &self,
        key: &AtlasKey,
        bounds: Bounds<DevicePixels>,
        bytes: &[u8],
    ) -> Result<()> {
        let lock = self.state.lock();
        let tile = lock
            .tile(key)
            .context("stream texture was retired before upload")?;
        self.uploads.lock().push(StreamUpload {
            texture: tile.texture_id,
            bounds: Bounds {
                origin: tile.bounds.origin + bounds.origin,
                size: bounds.size,
            },
            bytes: bytes.to_vec(),
        });
        Ok(())
    }

    fn gpu_submission(&self) -> Result<gpui::GpuSubmission> {
        let submission = gpui::GpuSubmission::default();
        self.submissions.lock().push(submission.clone());
        Ok(submission)
    }

    fn get_or_insert_with<'a>(
        &self,
        key: AtlasKey,
        build: &mut dyn FnMut() -> Result<Option<(Size<DevicePixels>, Cow<'a, [u8]>)>>,
    ) -> Result<Option<AtlasTile>> {
        self.state.lock().get_or_insert_with(key, build)
    }

    fn update(&self, key: &AtlasKey, bounds: Bounds<DevicePixels>, bytes: &[u8]) -> Result<()> {
        let lock = self.state.lock();
        let Some(tile) = lock.tile(key) else {
            return Ok(());
        };
        let upload_bounds = Bounds {
            origin: tile.bounds.origin + bounds.origin,
            size: bounds.size,
        };
        lock.backend
            .texture(tile.texture_id)
            .context("atlas tile refers to a missing texture")?
            .upload(
                upload_bounds.origin,
                &AtlasUpload::new(tile.texture_id.kind, bounds.size, bytes)?,
            )?;
        Ok(())
    }

    fn resource_generation(&self) -> u64 {
        // Metal devices are not recreated by the current backend.
        0
    }

    fn remove(&self, key: &AtlasKey) {
        if let Some(tile) = self.state.lock().tile(key) {
            self.uploads
                .lock()
                .retain(|upload| upload.texture != tile.texture_id);
        }
        self.state.lock().remove(key);
    }

    fn remove_where(&self, predicate: &mut dyn FnMut(&AtlasKey) -> bool) {
        self.state.lock().remove_where(predicate);
    }

    fn texture_bytes(&self, texture_id: AtlasTextureId) -> usize {
        self.state.lock().texture_bytes(texture_id)
    }

    fn take_glyphs_invalidated(&self) -> bool {
        self.glyphs_invalidated.take()
    }
}

impl Drop for MetalAtlas {
    fn drop(&mut self) {
        for submission in self.submissions.get_mut().drain(..) {
            submission.fail();
        }
    }
}

impl AtlasBackend for MetalAtlasTextures {
    fn insert(
        &mut self,
        key: &AtlasKey,
        size: Size<DevicePixels>,
        bytes: &[u8],
    ) -> Result<AtlasTile> {
        let kind = key.texture_kind();
        let upload = AtlasUpload::new(kind, size, bytes)?;
        let tile = self.allocate(
            size,
            kind,
            matches!(key, AtlasKey::Image(_)),
            matches!(key, AtlasKey::DynamicTexture(_)),
        )?;
        let texture = self
            .texture(tile.texture_id)
            .context("looking up allocated atlas texture")?;
        texture.upload(tile.bounds.origin, &upload)?;
        Ok(tile)
    }

    fn remove(&mut self, tile: AtlasTile) {
        let id = tile.texture_id;
        let required_frame = self.in_flight_frames.last().copied();

        let textures = match id.kind {
            AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
            AtlasTextureKind::Polychrome => &mut self.polychrome_textures,
            AtlasTextureKind::Subpixel => unreachable!(),
        };

        let Some(texture_slot) = textures.textures.get_mut(id.index as usize) else {
            return;
        };

        let mut dropped_generation = None;
        let mut deferred_deallocation = None;

        if let Some(mut texture) = texture_slot.take() {
            if texture.id != id {
                *texture_slot = Some(texture);
                return;
            }
            texture.decrement_ref_count();
            if texture.is_unreferenced() {
                textures.free_list.push(id.index as usize);
                dropped_generation = Some(texture.generation);
            } else {
                if let Some(required_frame) = required_frame {
                    deferred_deallocation = Some(PendingTileDeallocation {
                        required_frame,
                        texture_id: id,
                        texture_generation: texture.generation,
                        tile_id: tile.tile_id,
                    });
                } else {
                    texture.deallocate_tile(tile.tile_id);
                }
                *texture_slot = Some(texture);
            }
        }

        if let Some(generation) = dropped_generation {
            self.pending_deallocations
                .retain(|entry| entry.texture_id != id || entry.texture_generation != generation);
        } else if let Some(entry) = deferred_deallocation {
            self.pending_deallocations.push(entry);
        }
    }

    fn texture_bytes(&self, texture_id: AtlasTextureId) -> usize {
        self.texture(texture_id)
            .map_or(0, |texture| texture.byte_size)
    }
}

impl MetalAtlasTextures {
    fn finish_frame(&mut self, frame: u64) {
        if let Some(position) = self
            .in_flight_frames
            .iter()
            .position(|&active| active == frame)
        {
            self.in_flight_frames.remove(position);
        }
        let min_in_flight = self
            .in_flight_frames
            .iter()
            .copied()
            .min()
            .unwrap_or(u64::MAX);
        let mut ready = Vec::new();
        let mut index = 0;
        while index < self.pending_deallocations.len() {
            if self.pending_deallocations[index].required_frame < min_in_flight {
                ready.push(self.pending_deallocations.swap_remove(index));
            } else {
                index += 1;
            }
        }
        for entry in ready {
            let textures = match entry.texture_id.kind {
                AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
                AtlasTextureKind::Polychrome => &mut self.polychrome_textures,
                AtlasTextureKind::Subpixel => unreachable!(),
            };
            if let Some(texture) = textures
                .textures
                .get_mut(entry.texture_id.index as usize)
                .and_then(Option::as_mut)
                && texture.generation == entry.texture_generation
            {
                texture.deallocate_tile(entry.tile_id);
            }
        }
    }

    fn allocate(
        &mut self,
        size: Size<DevicePixels>,
        texture_kind: AtlasTextureKind,
        is_image: bool,
        dynamic: bool,
    ) -> Result<AtlasTile> {
        ensure!(
            size.width.0 > 0
                && size.height.0 > 0
                && size.width <= MAX_ATLAS_SIZE.width
                && size.height <= MAX_ATLAS_SIZE.height,
            "atlas tile dimensions {size:?} exceed maximum texture size {MAX_ATLAS_SIZE:?}"
        );
        // OxideTerm: mutable framebuffers must not share an allocation with cached images.
        let dedicated = dynamic || is_dedicated_size(size);
        if !dedicated {
            let textures = match texture_kind {
                AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
                AtlasTextureKind::Polychrome => &mut self.polychrome_textures,
                AtlasTextureKind::Subpixel => unreachable!(),
            };

            if let Some(tile) = textures
                .iter_mut()
                .rev()
                .filter(|texture| !texture.dedicated && texture.is_image == is_image)
                .find_map(|texture| texture.allocate(size))
            {
                return Ok(tile);
            }
        }

        let texture = self.push_texture(size, texture_kind, dedicated, is_image)?;
        texture.allocate(size).context("allocating atlas tile")
    }

    fn push_texture(
        &mut self,
        min_size: Size<DevicePixels>,
        kind: AtlasTextureKind,
        dedicated: bool,
        is_image: bool,
    ) -> Result<&mut MetalAtlasTexture> {
        let size = if dedicated {
            min_size.min(&MAX_ATLAS_SIZE)
        } else {
            DEFAULT_ATLAS_SIZE
        };
        let texture_descriptor = MTLTextureDescriptor::new();
        // SAFETY: Both dimensions are clamped to the existing 1024..=16384 atlas size limits.
        unsafe {
            texture_descriptor.setWidth(size.width.0 as usize);
            texture_descriptor.setHeight(size.height.0 as usize);
        }
        let pixel_format;
        let usage;
        let bytes_per_pixel;
        match kind {
            AtlasTextureKind::Monochrome => {
                pixel_format = MTLPixelFormat::A8Unorm;
                usage = MTLTextureUsage::ShaderRead;
                bytes_per_pixel = 1usize;
            }
            AtlasTextureKind::Polychrome => {
                pixel_format = MTLPixelFormat::BGRA8Unorm;
                usage = MTLTextureUsage::ShaderRead;
                bytes_per_pixel = 4usize;
            }
            AtlasTextureKind::Subpixel => unreachable!(),
        }
        let pixel_bytes = (size.width.0 as usize)
            .saturating_mul(size.height.0 as usize)
            .saturating_mul(bytes_per_pixel);
        texture_descriptor.setPixelFormat(pixel_format);
        texture_descriptor.setUsage(usage);
        // Shared memory mode can be used only on Apple GPU families
        // https://developer.apple.com/documentation/metal/mtlresourceoptions/storagemodeshared
        texture_descriptor.setStorageMode(if self.supports_shared_storage {
            MTLStorageMode::Shared
        } else {
            MTLStorageMode::Managed
        });
        let metal_texture = self
            .device
            .newTextureWithDescriptor(&texture_descriptor)
            .context("allocating atlas texture")?;
        let byte_size = metal_texture.allocatedSize().max(pixel_bytes);

        let texture_list = match kind {
            AtlasTextureKind::Monochrome => &mut self.monochrome_textures,
            AtlasTextureKind::Polychrome => &mut self.polychrome_textures,
            AtlasTextureKind::Subpixel => unreachable!(),
        };

        let index = texture_list.free_list.pop().unwrap_or_else(|| {
            let index = texture_list.textures.len();
            texture_list.textures.push(None);
            index
        });

        let generation = self.next_texture_generation;
        self.next_texture_generation = self.next_texture_generation.wrapping_add(1);

        let atlas_texture = MetalAtlasTexture {
            id: AtlasTextureId {
                index: index as u32,
                kind,
            },
            generation,
            dedicated,
            is_image,
            byte_size,
            allocator: AtlasAllocator::new(size_to_etagere(size)),
            metal_texture,
            live_atlas_keys: 0,
            allocated_tiles: 0,
            gpu_writes: Default::default(),
        };

        Ok(texture_list.textures[index].insert(atlas_texture))
    }

    fn texture(&self, id: AtlasTextureId) -> Option<&MetalAtlasTexture> {
        let textures = match id.kind {
            AtlasTextureKind::Monochrome => &self.monochrome_textures,
            AtlasTextureKind::Polychrome => &self.polychrome_textures,
            AtlasTextureKind::Subpixel => unreachable!(),
        };
        textures.textures.get(id.index as usize)?.as_ref()
    }
}

struct MetalAtlasTexture {
    id: AtlasTextureId,
    generation: u64,
    dedicated: bool,
    is_image: bool,
    byte_size: usize,
    allocator: AtlasAllocator,
    metal_texture: Retained<ProtocolObject<dyn MTLTexture>>,
    live_atlas_keys: u32,
    allocated_tiles: u32,
    gpu_writes: std::sync::atomic::AtomicBool,
}

impl MetalAtlasTexture {
    fn allocate(&mut self, size: Size<DevicePixels>) -> Option<AtlasTile> {
        if !self.dedicated && self.allocated_tiles >= MAX_PACKED_TILES_PER_TEXTURE {
            return None;
        }
        let allocation = self.allocator.allocate(size_to_etagere(size))?;
        let tile = AtlasTile {
            texture_id: self.id,
            tile_id: allocation.id.into(),
            bounds: Bounds {
                origin: point_from_etagere(allocation.rectangle.min),
                size,
            },
            padding: 0,
        };
        self.live_atlas_keys += 1;
        self.allocated_tiles += 1;
        Some(tile)
    }

    fn deallocate_tile(&mut self, tile_id: TileId) {
        self.allocator.deallocate(tile_id.into());
        self.allocated_tiles -= 1;
    }

    fn upload(&self, origin: Point<DevicePixels>, upload: &AtlasUpload<'_>) -> Result<()> {
        ensure!(
            self.id.kind == upload.kind,
            "atlas upload kind does not match texture"
        );
        ensure!(
            origin.x.0 >= 0
                && origin.y.0 >= 0
                && (origin.x.0 as usize)
                    .checked_add(upload.size.width.0 as usize)
                    .is_some_and(|end| end <= self.metal_texture.width())
                && (origin.y.0 as usize)
                    .checked_add(upload.size.height.0 as usize)
                    .is_some_and(|end| end <= self.metal_texture.height()),
            "atlas upload is outside texture bounds"
        );
        let region = MTLRegion {
            origin: MTLOrigin {
                x: origin.x.0 as usize,
                y: origin.y.0 as usize,
                z: 0,
            },
            size: MTLSize {
                width: upload.size.width.0 as usize,
                height: upload.size.height.0 as usize,
                depth: 1,
            },
        };
        // SAFETY: Validated bytes cover every row of the checked region in this CPU-accessible texture.
        // The borrowed bytes remain live for the copy; GPU ordering is a separate caller requirement.
        unsafe {
            self.metal_texture
                .replaceRegion_mipmapLevel_withBytes_bytesPerRow(
                    region,
                    0,
                    NonNull::from(upload.bytes).cast(),
                    upload.bytes_per_row,
                );
        }
        Ok(())
    }

    fn decrement_ref_count(&mut self) {
        self.live_atlas_keys -= 1;
    }

    fn is_unreferenced(&mut self) -> bool {
        self.live_atlas_keys == 0
    }
}

struct AtlasUpload<'a> {
    kind: AtlasTextureKind,
    size: Size<DevicePixels>,
    bytes: &'a [u8],
    bytes_per_row: usize,
}

impl<'a> AtlasUpload<'a> {
    fn new(kind: AtlasTextureKind, size: Size<DevicePixels>, bytes: &'a [u8]) -> Result<Self> {
        ensure!(
            size.width.0 > 0 && size.height.0 > 0,
            "atlas dimensions must be positive"
        );
        let bytes_per_pixel = match kind {
            AtlasTextureKind::Monochrome => 1,
            AtlasTextureKind::Polychrome => 4,
            AtlasTextureKind::Subpixel => unreachable!(),
        };
        let bytes_per_row = (size.width.0 as usize)
            .checked_mul(bytes_per_pixel)
            .context("calculating atlas row byte count")?;
        let byte_count = bytes_per_row
            .checked_mul(size.height.0 as usize)
            .context("calculating atlas byte count")?;
        ensure!(
            bytes.len() >= byte_count,
            "atlas upload byte length is {}, expected at least {byte_count}",
            bytes.len()
        );
        Ok(Self {
            kind,
            size,
            bytes,
            bytes_per_row,
        })
    }
}

fn size_to_etagere(size: Size<DevicePixels>) -> etagere::Size {
    etagere::Size::new(size.width.into(), size.height.into())
}

fn point_from_etagere(value: etagere::Point) -> Point<DevicePixels> {
    Point {
        x: DevicePixels::from(value.x),
        y: DevicePixels::from(value.y),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{DynamicTextureId, DynamicTextureParams, PlatformAtlas, point, size};
    use objc2_metal::{MTLCreateSystemDefaultDevice, MTLGPUFamily};
    use std::borrow::Cow;

    fn make_dynamic_texture_key(texture_id: usize) -> AtlasKey {
        AtlasKey::DynamicTexture(DynamicTextureParams {
            texture_id: DynamicTextureId(texture_id),
        })
    }

    #[test]
    fn test_remove_clears_stale_keys_from_tiles_by_key() {
        let Some(atlas) = create_atlas() else {
            return;
        };

        let small = Size {
            width: DevicePixels(64),
            height: DevicePixels(64),
        };

        let key_a = make_image_key(1, 0);
        let key_b = make_image_key(2, 0);
        let key_c = make_image_key(3, 0);

        let tile_a = insert_tile(&atlas, key_a.clone(), small);
        let tile_b = insert_tile(&atlas, key_b.clone(), small);
        let tile_c = insert_tile(&atlas, key_c.clone(), small);

        assert_eq!(tile_a.texture_id, tile_b.texture_id);
        assert_eq!(tile_b.texture_id, tile_c.texture_id);

        // Remove A: texture still has B and C, so it stays.
        // The key for A must be removed from tiles_by_key.
        atlas.remove(&key_a);

        // Remove B: texture still has C.
        atlas.remove(&key_b);

        // Remove C: texture becomes unreferenced and is deleted.
        atlas.remove(&key_c);

        // Re-inserting A must allocate a fresh tile on a new texture,
        // NOT return a stale tile referencing the deleted texture.
        let tile_a2 = insert_tile(&atlas, key_a, small);
        assert_eq!(tile_a2.texture_id, tile_a.texture_id);

        // The texture must actually exist — this would panic before the fix.
        assert!(atlas.metal_texture(tile_a2.texture_id).is_some());
    }

    #[test]
    fn test_metal_texture_is_none_after_last_tile_removed() {
        let Some(atlas) = create_atlas() else {
            return;
        };

        let key = make_image_key(1, 0);
        let tile = insert_tile(
            &atlas,
            key.clone(),
            Size {
                width: DevicePixels(64),
                height: DevicePixels(64),
            },
        );
        assert!(atlas.metal_texture(tile.texture_id).is_some());

        // A scene built before the removal may still carry `tile`; looking its
        // texture up must report the gap instead of panicking.
        atlas.remove(&key);
        assert!(atlas.metal_texture(tile.texture_id).is_none());
    }

    #[test]
    fn test_remove_nonexistent_key_is_noop() {
        let Some(atlas) = create_atlas() else {
            return;
        };
        let key = make_image_key(999, 0);
        atlas.remove(&key);
    }

    #[test]
    fn test_remove_deallocates_tile_space_for_reuse() {
        let Some(atlas) = create_atlas() else {
            return;
        };

        let small = Size {
            width: DevicePixels(64),
            height: DevicePixels(64),
        };
        let medium = Size {
            width: DevicePixels(500),
            height: DevicePixels(500),
        };

        let keeper_key = make_image_key(1, 0);
        let medium_key_a = make_image_key(2, 0);
        let medium_key_b = make_image_key(3, 0);
        let medium_key_c = make_image_key(4, 0);

        let keeper_tile = insert_tile(&atlas, keeper_key, small);
        let tile_a = insert_tile(&atlas, medium_key_a.clone(), medium);
        let tile_b = insert_tile(&atlas, medium_key_b, medium);
        assert_eq!(keeper_tile.texture_id, tile_a.texture_id);
        assert_eq!(keeper_tile.texture_id, tile_b.texture_id);

        atlas.remove(&medium_key_a);
        let tile_c = insert_tile(&atlas, medium_key_c, medium);
        assert_eq!(tile_c.texture_id, keeper_tile.texture_id);
    }

    #[test]
    fn dynamic_textures_use_exact_sized_dedicated_metal_textures() {
        let Some(atlas) = create_atlas() else {
            return;
        };
        let size = Size {
            width: DevicePixels(64),
            height: DevicePixels(32),
        };

        let first = insert_tile(&atlas, make_dynamic_texture_key(1), size);
        let second = insert_tile(&atlas, make_dynamic_texture_key(2), size);

        assert_ne!(first.texture_id, second.texture_id);
        let first_texture = atlas.metal_texture(first.texture_id).unwrap();
        assert_eq!(first_texture.width(), 64);
        assert_eq!(first_texture.height(), 32);
        assert_eq!(atlas.resource_generation(), 0);
    }

    #[test]
    fn dynamic_texture_updates_upload_only_the_requested_region() {
        let Some(atlas) = create_atlas() else {
            return;
        };
        let size = Size {
            width: DevicePixels(2),
            height: DevicePixels(2),
        };
        let key = make_dynamic_texture_key(3);
        let tile = insert_tile(&atlas, key.clone(), size);
        let dirty_pixel = [1, 2, 3, 4];

        atlas
            .update(
                &key,
                Bounds {
                    origin: Point::new(DevicePixels(1), DevicePixels(1)),
                    size: Size {
                        width: DevicePixels(1),
                        height: DevicePixels(1),
                    },
                },
                &dirty_pixel,
            )
            .expect("partial upload should succeed");

        let texture = atlas.metal_texture(tile.texture_id).unwrap();
        let mut uploaded = [0u8; 16];
        unsafe {
            texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
                NonNull::new(uploaded.as_mut_ptr()).unwrap().cast(),
                8,
                MTLRegion {
                    origin: MTLOrigin { x: 0, y: 0, z: 0 },
                    size: MTLSize {
                        width: 2,
                        height: 2,
                        depth: 1,
                    },
                },
                0,
            );
        }
        assert_eq!(&uploaded[..12], &[0; 12]);
        assert_eq!(&uploaded[12..], &dirty_pixel);
    }

    #[test]
    fn graphics_commands_copy_overlapping_rows_and_order_uploads() {
        let atlas = create_atlas().expect("Metal device required");
        let key = make_dynamic_texture_key(4);
        let dims = size(DevicePixels(1), DevicePixels(4));
        let tile = insert_tile(&atlas, key.clone(), dims);
        let row = |y| point(DevicePixels(0), DevicePixels(y));
        let bounds = |y, h| Bounds::new(row(y), size(DevicePixels(1), DevicePixels(h)));
        atlas
            .update(
                &key,
                bounds(0, 4),
                &[1, 0, 0, 255, 2, 0, 0, 255, 3, 0, 0, 255, 4, 0, 0, 255],
            )
            .unwrap();
        atlas
            .draw_texture(&key, bounds(1, 3), gpui::TextureDraw::Copy(row(0)))
            .unwrap();
        atlas
            .update_shared(&key, bounds(2, 1), &Arc::new(vec![7, 8, 9, 255]))
            .unwrap();
        atlas
            .draw_texture(&key, bounds(0, 3), gpui::TextureDraw::Copy(row(1)))
            .unwrap();
        atlas
            .draw_texture(&key, bounds(3, 1), gpui::TextureDraw::Fill([4, 5, 6, 255]))
            .unwrap();
        let texture = atlas.metal_texture(tile.texture_id).unwrap();
        let fence = atlas.queue.commandBuffer().unwrap();
        #[cfg(target_os = "macos")]
        if texture.storageMode() == MTLStorageMode::Managed {
            let blit = fence.blitCommandEncoder().unwrap();
            blit.synchronizeResource(ProtocolObject::from_ref(&*texture));
            blit.endEncoding();
        }
        fence.commit();
        fence.waitUntilCompleted();
        let mut bytes = [0u8; 16];
        // SAFETY: four complete pixels fit the buffer; the queue has finished all writes.
        unsafe {
            texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
                NonNull::from(&mut bytes).cast(),
                4,
                MTLRegion {
                    origin: MTLOrigin { x: 0, y: 0, z: 0 },
                    size: MTLSize {
                        width: 1,
                        height: 4,
                        depth: 1,
                    },
                },
                0,
            );
        }
        assert_eq!(
            bytes,
            [1, 0, 0, 255, 7, 8, 9, 255, 3, 0, 0, 255, 4, 5, 6, 255]
        );
    }

    #[test]
    fn test_invalid_upload_does_not_allocate() {
        let Some(atlas) = create_atlas() else {
            return;
        };
        let mut state = atlas.state.lock();
        for (kind, short_bytes, short_error) in [
            (
                AtlasTextureKind::Monochrome,
                &[][..],
                "atlas upload byte length is 0, expected at least 1",
            ),
            (
                AtlasTextureKind::Polychrome,
                &[0][..],
                "atlas upload byte length is 1, expected at least 4",
            ),
        ] {
            for (width, height, bytes, expected_error) in [
                (1, 1, short_bytes, short_error),
                (0, 1, &[][..], "atlas dimensions must be positive"),
                (1, 0, &[][..], "atlas dimensions must be positive"),
                (i32::MIN, 1, &[][..], "atlas dimensions must be positive"),
                (1, i32::MIN, &[][..], "atlas dimensions must be positive"),
            ] {
                let dimensions = size(DevicePixels(width), DevicePixels(height));
                let key = match kind {
                    AtlasTextureKind::Monochrome => AtlasKey::Svg(gpui::RenderSvgParams {
                        path: "test.svg".into(),
                        size: dimensions,
                    }),
                    AtlasTextureKind::Polychrome => make_image_key(1, 0),
                    AtlasTextureKind::Subpixel => unreachable!(),
                };
                assert_eq!(
                    state
                        .backend
                        .insert(&key, dimensions, bytes)
                        .err()
                        .map(|error| error.to_string()),
                    Some(expected_error.to_owned())
                );
                for textures in [
                    &state.backend.monochrome_textures,
                    &state.backend.polychrome_textures,
                ] {
                    assert_eq!((textures.textures.len(), textures.free_list.len()), (0, 0));
                }
            }
        }
    }

    #[test]
    fn test_texture_upload_preserves_pixel_layout() -> Result<()> {
        let Some(atlas) = create_atlas() else {
            return Ok(());
        };
        let mut state = atlas.state.lock();
        for (kind, bytes_per_pixel) in [
            (AtlasTextureKind::Monochrome, 1),
            (AtlasTextureKind::Polychrome, 4),
        ] {
            let texture = state.backend.push_texture(
                size(DevicePixels(8), DevicePixels(8)),
                kind,
                false,
                true,
            )?;
            texture.upload(
                Point::default(),
                &AtlasUpload::new(
                    kind,
                    size(DevicePixels(8), DevicePixels(8)),
                    &vec![0; 8 * 8 * bytes_per_pixel],
                )?,
            )?;
            let pixels = (1..=3 * 2 * bytes_per_pixel)
                .map(|value| value as u8)
                .collect::<Vec<_>>();
            texture.upload(
                point(DevicePixels(2), DevicePixels(3)),
                &AtlasUpload::new(kind, size(DevicePixels(3), DevicePixels(2)), &pixels)?,
            )?;
            let mut actual = vec![0; 8 * 8 * bytes_per_pixel];
            unsafe {
                texture
                    .metal_texture
                    .getBytes_bytesPerRow_fromRegion_mipmapLevel(
                        NonNull::from(actual.as_mut_slice()).cast(),
                        8 * bytes_per_pixel,
                        MTLRegion {
                            origin: MTLOrigin { x: 0, y: 0, z: 0 },
                            size: MTLSize {
                                width: 8,
                                height: 8,
                                depth: 1,
                            },
                        },
                        0,
                    );
            }
            let mut expected = vec![0; actual.len()];
            for row in 0..2 {
                let start = ((row + 3) * 8 + 2) * bytes_per_pixel;
                let source = row * 3 * bytes_per_pixel;
                expected[start..start + 3 * bytes_per_pixel]
                    .copy_from_slice(&pixels[source..source + 3 * bytes_per_pixel]);
            }
            assert_eq!(actual, expected);
        }
        Ok(())
    }

    #[test]
    fn test_oversized_tiles_use_dedicated_exact_size_textures() {
        let Some(atlas) = create_atlas() else {
            return;
        };

        let wide = size(DevicePixels(1400), DevicePixels(300));
        let small = size(DevicePixels(32), DevicePixels(32));

        let wide_key = make_image_key(1, 0);
        let small_key = make_image_key(2, 0);

        let wide_tile = insert_tile(&atlas, wide_key.clone(), wide);
        let small_tile = insert_tile(&atlas, small_key, small);

        assert_ne!(wide_tile.texture_id, small_tile.texture_id);
        let wide_texture = atlas
            .metal_texture(wide_tile.texture_id)
            .expect("wide texture should exist");
        assert_eq!(wide_texture.width(), 1400);
        assert_eq!(wide_texture.height(), 300);
        assert_eq!(
            atlas.texture_bytes(wide_tile.texture_id),
            wide_texture.allocatedSize().max(1400 * 300 * 4)
        );

        atlas.remove(&wide_key);
        assert!(atlas.metal_texture(wide_tile.texture_id).is_none());
        assert!(atlas.metal_texture(small_tile.texture_id).is_some());
    }

    #[test]
    fn test_in_flight_packed_tile_deallocation_waits_for_frame_completion() {
        let Some(atlas) = create_atlas().map(Arc::new) else {
            return;
        };

        let small = size(DevicePixels(64), DevicePixels(64));
        let medium = size(DevicePixels(500), DevicePixels(500));

        let keeper_tile = insert_tile(&atlas, make_image_key(1, 0), small);
        let key_a = make_image_key(2, 0);
        let tile_a = insert_tile(&atlas, key_a.clone(), medium);
        let tile_b = insert_tile(&atlas, make_image_key(3, 0), medium);
        assert_eq!(keeper_tile.texture_id, tile_a.texture_id);
        assert_eq!(keeper_tile.texture_id, tile_b.texture_id);

        let frame_guard = atlas.begin_frame();
        atlas.remove(&key_a);

        let key_in_flight = make_image_key(4, 0);
        let tile_while_in_flight = insert_tile(&atlas, key_in_flight.clone(), medium);
        assert_ne!(tile_while_in_flight.texture_id, keeper_tile.texture_id);
        atlas.remove(&key_in_flight);

        drop(frame_guard);

        let tile_after_complete = insert_tile(&atlas, make_image_key(5, 0), medium);
        assert_eq!(tile_after_complete.texture_id, keeper_tile.texture_id);
    }

    #[test]
    fn test_cancelled_frame_does_not_retire_earlier_in_flight_frame() {
        let Some(atlas) = create_atlas().map(Arc::new) else {
            return;
        };

        let small = size(DevicePixels(64), DevicePixels(64));
        let medium = size(DevicePixels(500), DevicePixels(500));

        let keeper_tile = insert_tile(&atlas, make_image_key(1, 0), small);
        let key_a = make_image_key(2, 0);
        let tile_a = insert_tile(&atlas, key_a.clone(), medium);
        let tile_b = insert_tile(&atlas, make_image_key(3, 0), medium);
        assert_eq!(keeper_tile.texture_id, tile_a.texture_id);
        assert_eq!(keeper_tile.texture_id, tile_b.texture_id);

        let frame_one = atlas.begin_frame();
        atlas.remove(&key_a);
        let frame_two = atlas.begin_frame();
        drop(frame_two);

        let key_while_frame_one_active = make_image_key(4, 0);
        let tile_while_active = insert_tile(&atlas, key_while_frame_one_active.clone(), medium);
        assert_ne!(tile_while_active.texture_id, keeper_tile.texture_id);
        atlas.remove(&key_while_frame_one_active);

        drop(frame_one);

        let tile_after_frame_one = insert_tile(&atlas, make_image_key(5, 0), medium);
        assert_eq!(tile_after_frame_one.texture_id, keeper_tile.texture_id);
    }

    #[test]
    fn test_tiny_tile_churn_does_not_overlap_live_tile() {
        let Some(atlas) = create_atlas() else {
            return;
        };

        let total = 65_535usize;
        let tiny = size(DevicePixels(1), DevicePixels(1));
        let mut tiles = Vec::with_capacity(total);
        for index in 0..total {
            tiles.push(insert_tile(&atlas, make_image_key(index + 1, 0), tiny));
        }

        let keeper_tile = *tiles.last().expect("keeper tile should exist");
        for index in 0..(total - 1) {
            atlas.remove(&make_image_key(index + 1, 0));
        }

        let replacement = insert_tile(&atlas, make_image_key(total + 1, 0), tiny);
        if replacement.texture_id == keeper_tile.texture_id {
            assert_ne!(replacement.bounds.origin, keeper_tile.bounds.origin);
        }

        let mono_size = size(DevicePixels(1), DevicePixels(8));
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
                })
                .expect("monochrome allocation should succeed")
                .expect("callback returns Some");
            mono_tiles.push(tile);
        }

        let mono_keeper = *mono_tiles.last().expect("mono keeper should exist");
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
            )
            .expect("monochrome replacement allocation should succeed")
            .expect("callback returns Some");
        if mono_replacement.texture_id == mono_keeper.texture_id {
            assert_ne!(mono_replacement.bounds.origin, mono_keeper.bounds.origin);
        }
    }

    #[test]
    fn test_transient_and_small_keeper_cycles_do_not_fragment_pages() {
        let Some(atlas) = create_atlas() else {
            return;
        };

        for (base_id, transient_side) in [(0usize, 1000i32), (100usize, 500i32)] {
            let transient_size = size(DevicePixels(transient_side), DevicePixels(transient_side));
            let keeper_size = size(DevicePixels(8), DevicePixels(8));
            for step in 0..17 {
                let transient_key = make_image_key(base_id + step * 2, 0);
                let keeper_key = make_image_key(base_id + step * 2 + 1, 0);
                insert_tile(&atlas, transient_key.clone(), transient_size);
                insert_tile(&atlas, keeper_key, keeper_size);
                atlas.remove(&transient_key);
            }
        }

        let live_polychrome_textures = atlas
            .state
            .lock()
            .backend
            .polychrome_textures
            .textures
            .iter()
            .filter(|slot| slot.is_some())
            .count();
        assert_eq!(live_polychrome_textures, 1);
    }

    fn create_atlas() -> Option<MetalAtlas> {
        let device = MTLCreateSystemDefaultDevice()?;
        let supports_shared_storage =
            cfg!(target_os = "ios") || device.supportsFamily(MTLGPUFamily::Apple1);
        let queue = device.newCommandQueue()?;
        Some(MetalAtlas::new(device, supports_shared_storage, queue))
    }

    fn make_image_key(image_id: usize, frame_index: usize) -> AtlasKey {
        AtlasKey::Image(gpui::RenderImageParams {
            image_id: gpui::ImageId(image_id),
            frame_index,
        })
    }

    fn insert_tile(atlas: &MetalAtlas, key: AtlasKey, size: Size<DevicePixels>) -> AtlasTile {
        atlas
            .get_or_insert_with(key, &mut || {
                let byte_count = (size.width.0 as usize) * (size.height.0 as usize) * 4;
                Ok(Some((size, Cow::Owned(vec![0u8; byte_count]))))
            })
            .expect("inserting atlas tile")
            .expect("retrieving inserted atlas tile")
    }
}
