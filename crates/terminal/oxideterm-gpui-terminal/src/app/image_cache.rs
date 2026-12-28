use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Instant,
};

use gpui::RenderImage;
use image::Delay;
use oxideterm_terminal::{TerminalImageId, TerminalImageSnapshot};

use super::image_animation::{ImageClock, ImagePlayback};
use crate::image_budget::{release_image_bytes, try_reserve_image_bytes};

const DEFAULT_RENDER_IMAGE_CACHE_BYTES: usize = 64 * 1024 * 1024;

pub use oxideterm_gpui_terminal_view::TerminalRenderedImage;

pub(crate) struct ImageRenderCache {
    entries: HashMap<ImageCacheKey, CachedRenderImage>,
    pub(super) generation: u64,
    idle: BTreeMap<u64, ImageCacheKey>,
    previous_desired: HashMap<ImageCacheKey, u64>,
    animate: bool,
    pending: HashMap<ImageCacheKey, bool>,
    desired: HashMap<ImageCacheKey, u64>,
    clocks: HashMap<TerminalImageId, ImageClock>,
    blocked: HashMap<ImageCacheKey, usize>,
    pub(super) retry: Option<(usize, gpui::Task<()>)>,
    retired_images: Vec<Arc<RenderImage>>,
    bytes: usize,
    byte_limit: usize,
    usage_clock: u64,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct ImageCacheKey {
    id: TerminalImageId,
    version: u64,
    source_x: u32,
    source_y: u32,
    source_width: u32,
    source_height: u32,
}

pub(crate) struct CachedRenderImage {
    version: u64,
    fallback: bool,
    image: Arc<RenderImage>,
    bytes: usize,
    last_used: u64,
    source: Arc<oxideterm_terminal::TerminalImageData>,
}

#[derive(Clone)]
pub(crate) struct ImagePreparation {
    pub(crate) key: ImageCacheKey,
    source: Arc<oxideterm_terminal::TerminalImageData>,
    previous: Option<Arc<RenderImage>>,
}

impl std::borrow::Borrow<ImageCacheKey> for ImagePreparation {
    fn borrow(&self) -> &ImageCacheKey {
        &self.key
    }
}

pub(crate) enum PreparedRenderImage {
    Ready(ImageCacheKey, CachedRenderImage),
    Busy(ImageCacheKey, usize),
    Invalid(ImageCacheKey),
}

struct ImageUploadReservation(usize);

impl Drop for ImageUploadReservation {
    fn drop(&mut self) {
        release_image_bytes(self.0);
    }
}

impl Default for ImageRenderCache {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            generation: 0,
            idle: BTreeMap::new(),
            previous_desired: HashMap::new(),
            animate: true,
            pending: HashMap::new(),
            desired: HashMap::new(),
            clocks: HashMap::new(),
            blocked: HashMap::new(),
            retry: None,
            retired_images: Vec::new(),
            bytes: 0,
            byte_limit: DEFAULT_RENDER_IMAGE_CACHE_BYTES,
            usage_clock: 0,
        }
    }
}

impl ImageRenderCache {
    pub(crate) fn apply_limits(&mut self, limits: oxideterm_terminal::GraphicsLimits) {
        self.release_visible();
        self.cancel_pending();
        let bytes = (limits.storage_limit_mb as usize).saturating_mul(1024 * 1024);
        let obsolete: Vec<_> = self
            .entries
            .iter()
            .filter_map(|(&key, entry)| {
                (entry
                    .source
                    .rgba
                    .len()
                    .saturating_mul(entry.source.frames.len().max(1))
                    > bytes
                    || entry.source.rgba.len() / 4 > limits.pixel_limit as usize)
                    .then_some(key)
            })
            .collect();
        for key in obsolete {
            self.retire(key);
        }
        self.clocks.retain(|_, clock| clock.within_limits(limits));
    }

    pub(crate) fn suspend(&mut self) -> Vec<Arc<RenderImage>> {
        let now = Instant::now();
        for clock in self.clocks.values_mut() {
            clock.suspend(now);
        }
        for entry in std::mem::take(&mut self.entries).into_values() {
            self.retired_images.push(entry.image);
        }
        self.bytes = 0;
        self.idle.clear();
        self.previous_desired.clear();
        self.desired.clear();
        self.cancel_pending();
        self.take_retired_images()
    }

    fn cancel_pending(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending.clear();
        self.blocked.clear();
        self.retry = None;
    }

    pub(super) fn reset_session(&mut self) {
        self.retired_images = self.suspend();
        self.clocks.clear();
    }

    pub(super) fn waiting_bytes(&self) -> Option<usize> {
        self.blocked
            .values()
            .copied()
            .filter(|&bytes| bytes != 0)
            .min()
    }

    pub(super) fn retry_uploads(&mut self, available: usize) {
        self.retry = None;
        self.blocked
            .retain(|_, bytes| *bytes == 0 || *bytes > available);
    }

    pub(crate) fn set_byte_limit(&mut self, byte_limit: usize) {
        self.byte_limit = byte_limit;
        self.evict_idle();
    }

    /// Source image payloads retained by live cache entries, for deduplicated
    /// memory accounting with backend graphics storage.
    pub(crate) fn retained_source_images(
        &self,
    ) -> impl Iterator<Item = &Arc<oxideterm_terminal::TerminalImageData>> {
        self.entries.values().map(|entry| &entry.source)
    }

    pub(crate) fn take_retired_images(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.retired_images)
    }

    pub(crate) fn set_animation_enabled(&mut self, enabled: bool) {
        if self.animate && !enabled {
            let now = Instant::now();
            for clock in self.clocks.values_mut() {
                clock.suspend(now);
            }
        }
        self.animate = enabled;
    }

    pub(crate) fn cached_images(
        &mut self,
        images: &[TerminalImageSnapshot],
        decode_images: bool,
    ) -> Vec<TerminalRenderedImage> {
        let now = Instant::now();
        images
            .iter()
            .cloned()
            .map(|snapshot| {
                let key = ImageCacheKey::from_snapshot(&snapshot);
                let cached = if decode_images && snapshot.data.is_some() {
                    self.entries
                        .get_mut(&key.crop())
                        .filter(|entry| entry.version == key.version || entry.fallback)
                } else {
                    None
                };
                let render_image = cached.as_ref().map(|entry| entry.image.clone());
                let playback = if let Some(source) = cached.map(|entry| &entry.source)
                    && source.frames.len() > 1
                {
                    let clock = self
                        .clocks
                        .entry(snapshot.id)
                        .or_insert_with(|| ImageClock::new(source.clone(), now));
                    clock.sample_visible(source, now, self.animate)
                } else {
                    ImagePlayback::default()
                };
                TerminalRenderedImage {
                    snapshot,
                    render_image,
                    playback,
                }
            })
            .collect()
    }

    pub(crate) fn take_preparation_requests(
        &mut self,
        images: &[TerminalImageSnapshot],
        decode_images: bool,
    ) -> Vec<ImagePreparation> {
        // The local budget is an idle-cache target. Visible uploads already
        // hold global reservations and must not continually evict one another.
        std::mem::swap(&mut self.desired, &mut self.previous_desired);
        self.desired.clear();
        if decode_images {
            for snapshot in images.iter().filter(|s| s.data.is_some()) {
                let key = ImageCacheKey::from_snapshot(snapshot);
                self.desired.insert(key.crop(), key.version);
            }
        }
        for crop in self.previous_desired.keys() {
            if !self.desired.contains_key(crop) {
                if let Some(live) = self.pending.get_mut(crop) {
                    *live = false;
                }
                if let Some(entry) = self.entries.get_mut(crop) {
                    entry.fallback = false;
                    self.idle.insert(entry.last_used, *crop);
                }
            }
        }
        self.blocked
            .retain(|key, _| self.desired.get(&key.crop()) == Some(&key.version));
        self.clocks.retain(|_, clock| clock.has_source());
        let mut requests = Vec::new();
        if decode_images {
            for snapshot in images {
                let Some(source) = snapshot.data.as_ref() else {
                    continue;
                };
                let key = ImageCacheKey::from_snapshot(snapshot);
                let crop = key.crop();
                let mut previous = None;
                if let Some(entry) = self.entries.get_mut(&crop) {
                    if !self.previous_desired.contains_key(&crop) {
                        self.idle.remove(&entry.last_used);
                    }
                    self.usage_clock = self.usage_clock.wrapping_add(1);
                    entry.last_used = self.usage_clock;
                    if entry.version == key.version {
                        continue;
                    }
                    if self.pending.contains_key(&crop) || self.blocked.contains_key(&key) {
                        continue;
                    }
                    if same_render_frames(&entry.source, source) {
                        entry.version = key.version;
                        entry.source = source.clone();
                        continue;
                    }
                    entry.fallback = self.previous_desired.contains_key(&crop);
                    previous = Some(entry.image.clone());
                }
                // Only one conversion per crop may be in flight. The next paint
                // picks up the latest revision instead of queuing intermediate frames.
                if self.blocked.contains_key(&key) || self.pending.contains_key(&crop) {
                    continue;
                }
                self.pending.insert(crop, true);
                requests.push(ImagePreparation {
                    key,
                    source: source.clone(),
                    previous,
                });
            }
        }
        self.previous_desired.clear();
        self.evict_idle();
        requests
    }

    pub(crate) fn prepare_snapshot(request: ImagePreparation) -> Option<PreparedRenderImage> {
        let ImagePreparation {
            key,
            source,
            previous,
        } = request;
        let Some(bytes) = (key.source_width as usize)
            .checked_mul(key.source_height as usize)
            .and_then(|n| n.checked_mul(4))
            .and_then(|n| n.checked_mul(source.frames.len().max(1)))
        else {
            return Some(PreparedRenderImage::Invalid(key));
        };
        if !try_reserve_image_bytes(bytes) {
            return Some(PreparedRenderImage::Busy(key, bytes));
        }
        let reservation = ImageUploadReservation(bytes);
        let Some(image) = render_image_for_snapshot(&source, &key, previous.as_deref()) else {
            return Some(PreparedRenderImage::Invalid(key));
        };
        let image = image.retaining(reservation).retaining(source.clone());
        Some(PreparedRenderImage::Ready(
            key,
            CachedRenderImage {
                version: key.version,
                fallback: false,
                image: Arc::new(image),
                source,
                bytes,
                last_used: 0,
            },
        ))
    }

    pub(crate) fn finish_preparations(
        &mut self,
        requested: &[impl std::borrow::Borrow<ImageCacheKey>],
        prepared: Vec<PreparedRenderImage>,
    ) {
        for result in prepared {
            let (key, mut entry) = match result {
                PreparedRenderImage::Ready(key, entry) => (key, entry),
                PreparedRenderImage::Busy(key, _) | PreparedRenderImage::Invalid(key) => {
                    let crop = key.crop();
                    if self.desired.get(&crop) != Some(&key.version) {
                        continue;
                    }
                    let bytes = if let PreparedRenderImage::Busy(_, bytes) = result {
                        bytes
                    } else {
                        0
                    };
                    self.blocked.insert(key, bytes);
                    // A previous revision can itself prevent admission of its successor.
                    self.retire(crop);
                    if bytes != 0 {
                        let mut freed = 0;
                        while freed < bytes {
                            let Some((_, idle)) = self.idle.pop_first() else {
                                break;
                            };
                            freed += self.entries[&idle].bytes;
                            self.retire(idle);
                        }
                    }
                    continue;
                }
            };
            let crop = key.crop();
            let Some(&desired) = self.desired.get(&crop) else {
                continue;
            };
            if self.pending.get(&crop) != Some(&true) {
                continue;
            }
            // Show the completed frame while a continuously updating producer
            // is already ahead. A delete or visibility gap cancels that handoff.
            entry.fallback = desired != key.version;
            self.retire(crop);
            self.usage_clock = self.usage_clock.wrapping_add(1);
            entry.last_used = self.usage_clock;
            self.bytes += entry.bytes;
            self.entries.insert(crop, entry);
        }
        for request in requested {
            self.pending.remove(&request.borrow().crop());
        }
        self.evict_idle();
    }

    fn release_visible(&mut self) {
        for (crop, _) in self.desired.drain() {
            if let Some(entry) = self.entries.get_mut(&crop) {
                entry.fallback = false;
                self.idle.insert(entry.last_used, crop);
            }
        }
    }

    fn evict_idle(&mut self) {
        while self.bytes > self.byte_limit {
            let Some((_, key)) = self.idle.pop_first() else {
                break;
            };
            self.retire(key);
        }
    }

    fn retire(&mut self, key: ImageCacheKey) -> bool {
        let Some(entry) = self.entries.remove(&key) else {
            return false;
        };
        self.idle.remove(&entry.last_used);
        self.bytes = self.bytes.saturating_sub(entry.bytes);
        self.retired_images.push(entry.image);
        true
    }

    #[cfg(test)]
    fn render_images(
        &mut self,
        images: &[TerminalImageSnapshot],
        decode_images: bool,
    ) -> Vec<TerminalRenderedImage> {
        let requested = self.take_preparation_requests(images, decode_images);
        let prepared = requested
            .iter()
            .cloned()
            .filter_map(Self::prepare_snapshot)
            .collect();
        self.finish_preparations(&requested, prepared);
        self.cached_images(images, decode_images)
    }
}

fn same_render_frames(
    left: &oxideterm_terminal::TerminalImageData,
    right: &oxideterm_terminal::TerminalImageData,
) -> bool {
    left.width == right.width
        && left.height == right.height
        && Arc::ptr_eq(&left.rgba, &right.rgba)
        && left.frames.len() == right.frames.len()
        && left
            .frames
            .iter()
            .zip(&right.frames)
            .all(|(left, right)| Arc::ptr_eq(&left.rgba, &right.rgba))
}

impl ImageCacheKey {
    fn crop(self) -> Self {
        Self { version: 0, ..self }
    }

    fn from_snapshot(snapshot: &TerminalImageSnapshot) -> Self {
        Self {
            id: snapshot.id,
            version: snapshot.version,
            source_x: snapshot.source_x,
            source_y: snapshot.source_y,
            source_width: snapshot.source_width,
            source_height: snapshot.source_height,
        }
    }
}

fn render_image_for_snapshot(
    data: &oxideterm_terminal::TerminalImageData,
    snapshot: &ImageCacheKey,
    previous: Option<&RenderImage>,
) -> Option<RenderImage> {
    let dimensions = gpui::size(data.width, data.height);
    let crop = gpui::Bounds::new(
        gpui::point(snapshot.source_x, snapshot.source_y),
        gpui::size(snapshot.source_width, snapshot.source_height),
    );
    if data.frames.is_empty() {
        RenderImage::from_rgba_frames_reusing(
            [(data.rgba.clone(), Delay::from_numer_denom_ms(0, 1))],
            dimensions,
            crop,
            previous,
        )
    } else {
        RenderImage::from_rgba_frames_reusing(
            data.frames.iter().map(|frame| {
                (
                    frame.rgba.clone(),
                    Delay::from_numer_denom_ms(
                        frame.delay_ms_numerator,
                        frame.delay_ms_denominator.max(1),
                    ),
                )
            }),
            dimensions,
            crop,
            previous,
        )
    }
}

#[cfg(test)]
mod tests {
    use oxideterm_terminal::{
        TerminalImageAnimationState, TerminalImageData, TerminalImageFrame, TerminalImageProtocol,
        TerminalImageSnapshot,
    };

    use super::*;

    #[test]
    fn render_cache_crops_protocol_rgba_from_snapshot_source_rect() {
        let mut cache = ImageRenderCache::default();
        let snapshot = TerminalImageSnapshot {
            id: TerminalImageId(10),
            protocol: TerminalImageProtocol::Kitty,
            row: 0,
            col: 0,
            cols: 1,
            rows: 1,
            pixel_width: 2,
            pixel_height: 1,
            source_x: 1,
            source_y: 0,
            source_width: 1,
            source_height: 1,
            z_index: 0,
            placeholder: true,
            kitty: None,
            sixel: None,
            clipped_rows: 0,
            version: 1,
            data: Some(Arc::new(TerminalImageData {
                memory: None,
                id: TerminalImageId(10),
                protocol: TerminalImageProtocol::Kitty,
                version: 1,
                width: 2,
                height: 1,
                rgba: vec![255, 0, 0, 255, 0, 0, 255, 255].into(),
                frames: Default::default(),
                animation: TerminalImageAnimationState::default(),
                name: None,
            })),
        };

        let owner = Arc::downgrade(snapshot.data.as_ref().unwrap());
        let rendered = cache.render_images(&[snapshot], true);
        let image = rendered[0].render_image.as_ref().unwrap().clone();

        assert_eq!(image.as_bytes(0), Some([255, 0, 0, 255].as_slice()));
        drop(cache);
        drop(rendered);
        assert!(owner.upgrade().is_some());
        drop(image);
        assert!(owner.upgrade().is_none());
    }

    #[test]
    fn render_cache_preserves_animation_frames_and_delays() {
        let mut cache = ImageRenderCache::default();
        let mut snapshot = TerminalImageSnapshot {
            id: TerminalImageId(12),
            protocol: TerminalImageProtocol::Kitty,
            row: 0,
            col: 0,
            cols: 1,
            rows: 1,
            pixel_width: 1,
            pixel_height: 1,
            source_x: 0,
            source_y: 0,
            source_width: 1,
            source_height: 1,
            z_index: 0,
            placeholder: true,
            kitty: None,
            sixel: None,
            clipped_rows: 0,
            version: 1,
            data: Some(Arc::new(TerminalImageData {
                memory: None,
                id: TerminalImageId(12),
                protocol: TerminalImageProtocol::Kitty,
                version: 1,
                width: 1,
                height: 1,
                rgba: vec![255, 0, 0, 255].into(),
                frames: vec![
                    TerminalImageFrame {
                        memory: None,
                        rgba: vec![255, 0, 0, 255].into(),
                        delay_ms_numerator: 50,
                        delay_ms_denominator: 1,
                        gapless: false,
                    },
                    TerminalImageFrame {
                        memory: None,
                        rgba: vec![0, 255, 0, 255].into(),
                        delay_ms_numerator: 75,
                        delay_ms_denominator: 1,
                        gapless: false,
                    },
                ]
                .into(),
                animation: TerminalImageAnimationState {
                    running: true,
                    loading: false,
                    current_frame: 0,
                    loop_limit: None,
                    ..Default::default()
                },
                name: None,
            })),
        };

        let rendered = cache.render_images(std::slice::from_ref(&snapshot), true);
        let image = rendered[0].render_image.as_ref().unwrap();

        assert_eq!(image.frame_count(), 2);
        assert_eq!(image.delay(0).numer_denom_ms(), (50, 1));
        assert_eq!(image.delay(1).numer_denom_ms(), (75, 1));
        assert_eq!(image.as_bytes(0), Some([0, 0, 255, 255].as_slice()));
        assert_eq!(image.as_bytes(1), Some([0, 255, 0, 255].as_slice()));
        assert!(rendered[0].playback.next.is_some());

        snapshot.version = 2;
        let data = Arc::make_mut(snapshot.data.as_mut().unwrap());
        data.version = 2;
        data.animation.running = false;
        let controlled = cache.render_images(std::slice::from_ref(&snapshot), true);
        assert_eq!(controlled[0].render_image.as_ref().unwrap().id, image.id);
        assert!(
            !controlled[0]
                .snapshot
                .data
                .as_ref()
                .unwrap()
                .animation
                .running
        );
        let playback = controlled[0].playback;
        let retired = cache.suspend();
        assert_eq!(
            retired.iter().map(|image| image.id).collect::<Vec<_>>(),
            [image.id]
        );
        let restored = cache.render_images(std::slice::from_ref(&snapshot), true);
        assert_eq!(restored[0].playback, playback);
        assert_eq!(
            restored[0].render_image.as_ref().unwrap().as_bytes(1),
            Some([0, 255, 0, 255].as_slice())
        );

        snapshot.version = 3;
        Arc::make_mut(snapshot.data.as_mut().unwrap()).frames[1].rgba = vec![0, 0, 255, 255].into();
        let requested = cache.take_preparation_requests(std::slice::from_ref(&snapshot), true);
        let prepared = requested
            .iter()
            .cloned()
            .filter_map(ImageRenderCache::prepare_snapshot)
            .collect();
        drop(cache.suspend());
        cache.finish_preparations(&requested, prepared);
        assert!(
            cache.cached_images(std::slice::from_ref(&snapshot), true)[0]
                .render_image
                .is_none()
        );
        let latest = cache.render_images(&[snapshot], true);
        assert_eq!(
            latest[0].render_image.as_ref().unwrap().as_bytes(1),
            Some([255, 0, 0, 255].as_slice())
        );
    }

    #[test]
    fn render_cache_can_suppress_decode_for_compatibility_mode() {
        let mut cache = ImageRenderCache::default();
        let snapshot = TerminalImageSnapshot {
            id: TerminalImageId(11),
            protocol: TerminalImageProtocol::Kitty,
            row: 0,
            col: 0,
            cols: 1,
            rows: 1,
            pixel_width: 1,
            pixel_height: 1,
            source_x: 0,
            source_y: 0,
            source_width: 1,
            source_height: 1,
            z_index: 0,
            placeholder: true,
            kitty: None,
            sixel: None,
            clipped_rows: 0,
            version: 1,
            data: Some(Arc::new(TerminalImageData {
                memory: None,
                id: TerminalImageId(11),
                protocol: TerminalImageProtocol::Kitty,
                version: 1,
                width: 1,
                height: 1,
                rgba: vec![255, 0, 0, 255].into(),
                frames: Default::default(),
                animation: TerminalImageAnimationState::default(),
                name: None,
            })),
        };

        let enabled = cache.render_images(std::slice::from_ref(&snapshot), true);
        assert_eq!(
            enabled[0].render_image.as_ref().unwrap().as_bytes(0),
            Some([0, 0, 255, 255].as_slice())
        );
        cache.apply_limits(oxideterm_terminal::GraphicsLimits {
            pixel_limit: 1,
            storage_limit_mb: 0,
        });
        let rendered = cache.render_images(&[snapshot], false);

        assert!(rendered[0].render_image.is_none());
        assert!(cache.entries.is_empty());
    }
}
