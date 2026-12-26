use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant, UNIX_EPOCH},
};

use gpui::{RenderImage, Size};
use image::Frame;

use crate::{
    BackgroundFit as TerminalBackgroundFit, BackgroundPreferences as TerminalBackgroundPreferences,
};

const DEFAULT_BACKGROUND_IMAGE_CACHE_BYTES: usize = 64 * 1024 * 1024;
const BACKGROUND_METADATA_RECHECK_INTERVAL: Duration = Duration::from_secs(2);
// Quantizes the display target so small viewport changes reuse the cached
// texture instead of re-decoding the background on every intermediate resize.
const BACKGROUND_TARGET_ALIGN: u32 = 64;
// Serialize source decodes across panes; cache admission only accounts for
// final pixels, not the temporary full-resolution image.
static BACKGROUND_DECODE_LOCK: Mutex<()> = Mutex::new(());
// Stores sampled perceptual luminance (0.0..=1.0) per decoded RenderImage so
// light themes can soften dark wallpapers before frosted panels composite over them.
static IMAGE_LUMINANCE_MAP: OnceLock<Mutex<HashMap<gpui::ImageId, f32>>> = OnceLock::new();

fn image_luminance_map() -> &'static Mutex<HashMap<gpui::ImageId, f32>> {
    IMAGE_LUMINANCE_MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn record_image_luminance(id: gpui::ImageId, luma: f32) {
    if let Ok(mut map) = image_luminance_map().lock() {
        map.insert(id, luma.clamp(0.0, 1.0));
    }
}

fn forget_image_luminances<'a>(images: impl IntoIterator<Item = &'a Arc<RenderImage>>) {
    if let Ok(mut map) = image_luminance_map().lock() {
        for image in images {
            map.remove(&image.id);
        }
    }
}

pub(crate) fn cached_image_luminance(id: gpui::ImageId) -> Option<f32> {
    image_luminance_map()
        .lock()
        .ok()
        .and_then(|map| map.get(&id).copied())
}

/// Computes mean perceptual luminance (0.0..=1.0) across strided BGRA pixels.
pub(crate) fn sample_bgra_luminance(pixels: &[u8]) -> f32 {
    let pixel_count = pixels.len() / 4;
    if pixel_count == 0 {
        return 0.5;
    }
    let stride = (pixel_count / 2048).max(1);
    let mut sum = 0.0_f64;
    let mut weight_sum = 0.0_f64;
    let mut idx = 0;
    while idx < pixel_count {
        let base = idx * 4;
        let b = pixels[base] as f64 / 255.0;
        let g = pixels[base + 1] as f64 / 255.0;
        let r = pixels[base + 2] as f64 / 255.0;
        let a = pixels[base + 3] as f64 / 255.0;
        if a > 0.01 {
            sum += (0.2126 * r + 0.7152 * g + 0.0722 * b) * a;
            weight_sum += a;
        }
        idx += stride;
    }
    if weight_sum <= 0.0 {
        0.5
    } else {
        (sum / weight_sum).clamp(0.0, 1.0) as f32
    }
}

/// The device-pixel size the background image should be downscaled to.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct BackgroundImageTargetSize {
    width: u32,
    height: u32,
}

/// Quantizes a logical display size to an aligned device-pixel target so the
/// background cache key stays stable during incremental window resizes.
pub fn background_display_target(
    size: Size<gpui::Pixels>,
    scale_factor: f32,
) -> BackgroundImageTargetSize {
    let aligned = |logical: gpui::Pixels| {
        let pixels = (logical.as_f32() * scale_factor).ceil().max(1.0) as u32;
        pixels
            .div_ceil(BACKGROUND_TARGET_ALIGN)
            .saturating_mul(BACKGROUND_TARGET_ALIGN)
    };
    BackgroundImageTargetSize {
        width: aligned(size.width),
        height: aligned(size.height),
    }
}

pub struct BackgroundImageRenderCache {
    entries: HashMap<BackgroundImageCacheKey, CachedBackgroundImage>,
    key_cache: HashMap<BackgroundImageRequestKey, CachedBackgroundImageKey>,
    order: VecDeque<BackgroundImageCacheKey>,
    pending: HashSet<BackgroundImageCacheKey>,
    cancelled: Arc<AtomicBool>,
    failed: Option<BackgroundImageCacheKey>,
    retired_images: Vec<Arc<RenderImage>>,
    sender: mpsc::Sender<BackgroundImageLoadResult>,
    receiver: mpsc::Receiver<BackgroundImageLoadResult>,
    completion: Option<futures::channel::oneshot::Receiver<()>>,
    bytes: usize,
    byte_limit: usize,
}

struct CachedBackgroundImage {
    image: Arc<RenderImage>,
    bytes: usize,
}

struct CachedBackgroundImageKey {
    key: BackgroundImageCacheKey,
    checked_at: Instant,
}

enum BackgroundImageLoadResult {
    Loaded {
        key: BackgroundImageCacheKey,
        image: Arc<RenderImage>,
        bytes: usize,
        luminance: f32,
    },
    Failed {
        key: BackgroundImageCacheKey,
    },
}

#[derive(Clone, Hash, Eq, PartialEq)]
pub(crate) struct BackgroundImageRequestKey {
    path: PathBuf,
    blur_millis: u32,
    target: BackgroundImageTargetSize,
    fit: TerminalBackgroundFit,
    limits: crate::PlaybackLimits,
}

#[derive(Clone, Hash, Eq, PartialEq)]
struct BackgroundImageCacheKey {
    path: PathBuf,
    blur_millis: u32,
    target: BackgroundImageTargetSize,
    fit: TerminalBackgroundFit,
    limits: crate::PlaybackLimits,
    modified_millis: Option<u128>,
    len: Option<u64>,
}

impl BackgroundImageRenderCache {
    pub fn set_byte_limit(&mut self, byte_limit: usize) {
        if self.byte_limit != byte_limit {
            self.byte_limit = byte_limit;
            self.failed = None;
        }
        self.evict_over_budget();
    }

    pub fn take_retired_images(&mut self) -> Vec<Arc<RenderImage>> {
        let retired = std::mem::take(&mut self.retired_images);
        forget_image_luminances(&retired);
        retired
    }

    pub(crate) fn take_all_images(&mut self) -> Vec<Arc<RenderImage>> {
        self.cancelled.store(true, Ordering::Release);
        let mut images = std::mem::take(&mut self.retired_images);
        images.extend(self.entries.drain().map(|(_, entry)| entry.image));
        forget_image_luminances(&images);
        images
    }

    /// Releases decoded background images and invalidates in-flight decodes while
    /// the owning pane is hidden; the next visible render decodes on demand.
    pub fn suspend(&mut self) -> Vec<Arc<RenderImage>> {
        let images = self.take_all_images();
        self.cancelled = Arc::new(AtomicBool::new(false));
        self.completion = None;
        self.key_cache.clear();
        let (sender, receiver) = mpsc::channel();
        self.sender = sender;
        self.receiver = receiver;
        self.pending.clear();
        self.order.clear();
        self.failed = None;
        self.bytes = 0;
        images
    }

    // A render can drain a finished result before its wake runs. Keep notification
    // separate from ownership of the pixels, with at most one waiter per request.
    pub fn take_completion(&mut self) -> Option<impl Future<Output = ()> + Send + 'static + use<>> {
        let ready = self.completion.take()?;
        Some(async move {
            let _ = ready.await;
        })
    }

    pub fn render_background_image(
        &mut self,
        background: &TerminalBackgroundPreferences,
        target: BackgroundImageTargetSize,
    ) -> Option<Arc<RenderImage>> {
        if background.path.as_os_str().is_empty() || background.opacity <= 0.0 {
            return None;
        }
        self.drain_completed();

        // Native-size backgrounds retain GPUI's original loading path; reducing
        // their dimensions would alter ObjectFit::None's scale and crop.
        if background.fit == TerminalBackgroundFit::Tile && background.blur <= 0.01 {
            return None;
        }

        let target = fit_target_to_byte_limit(target, self.byte_limit);
        let key = self.cached_key_for_background(background, target);
        if self
            .entries
            .get(&key)
            .is_some_and(|entry| entry.image.needs_reload())
        {
            self.order.retain(|cached| cached != &key);
            if let Some(entry) = self.entries.remove(&key) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
                self.retired_images.push(entry.image);
            }
        }
        if self.entries.contains_key(&key) {
            self.touch(&key);
            return self.entries.get(&key).map(|entry| entry.image.clone());
        }

        // Keep at most one request per cache. New resize targets are picked up
        // by the completion-triggered render, without queuing intermediate sizes.
        if self.pending.is_empty() && self.failed.as_ref() != Some(&key) {
            self.pending.insert(key.clone());
            let sender = self.sender.clone();
            let background = background.clone();
            let cancelled = self.cancelled.clone();
            let load_key = key.clone();
            let byte_limit = self.byte_limit;
            let (notify, ready) = futures::channel::oneshot::channel();
            self.completion = Some(ready);
            let worker = std::thread::Builder::new()
                .name("background-poster".into())
                .spawn(move || {
                    let key = load_key;
                    let _decode = BACKGROUND_DECODE_LOCK
                        .lock()
                        .unwrap_or_else(|error| error.into_inner());
                    if cancelled.load(Ordering::Acquire) {
                        return;
                    }
                    let result = match load_background_image(
                        key.clone(),
                        &background,
                        target,
                        byte_limit,
                        &cancelled,
                    ) {
                        Some((image, bytes, luminance)) => BackgroundImageLoadResult::Loaded {
                            key,
                            image,
                            bytes,
                            luminance,
                        },
                        None => BackgroundImageLoadResult::Failed { key },
                    };
                    let _ = sender.send(result);
                    let _ = notify.send(());
                });
            if worker.is_err() {
                self.pending.remove(&key);
                self.completion = None;
                self.failed = Some(key.clone());
                log::warn!("Could not start background poster decoder");
            }
        }

        // Keep the previous resolution visible while a resized image loads.
        self.order.iter().rev().find_map(|cached| {
            (cached.path == background.path
                && cached.blur_millis == key.blur_millis
                && cached.fit == background.fit
                && cached.limits == background.limits)
                .then(|| {
                    self.entries
                        .get(cached)
                        .filter(|entry| !entry.image.needs_reload())
                        .map(|entry| entry.image.clone())
                })
                .flatten()
        })
    }

    fn cached_key_for_background(
        &mut self,
        background: &TerminalBackgroundPreferences,
        target: BackgroundImageTargetSize,
    ) -> BackgroundImageCacheKey {
        let request = BackgroundImageRequestKey::new(background, target);
        if let Some(cached) = self.key_cache.get(&request)
            && cached.checked_at.elapsed() < BACKGROUND_METADATA_RECHECK_INTERVAL
        {
            return cached.key.clone();
        }

        // The cache key includes file metadata so a changed image is eventually
        // reloaded, but metadata() must not run on every render/scroll frame.
        let key = BackgroundImageCacheKey::new(background, target);
        // Key entries are keyed by the quantized target size, so they would
        // grow without bound across every distinct resize step. Entries older
        // than the recheck interval are useless anyway, so drop them on insert.
        self.key_cache
            .retain(|_, cached| cached.checked_at.elapsed() < BACKGROUND_METADATA_RECHECK_INTERVAL);
        self.key_cache.insert(
            request,
            CachedBackgroundImageKey {
                key: key.clone(),
                checked_at: Instant::now(),
            },
        );
        key
    }

    pub fn drain_completed(&mut self) -> bool {
        let mut changed = false;
        while let Ok(result) = self.receiver.try_recv() {
            match result {
                BackgroundImageLoadResult::Loaded {
                    key,
                    image,
                    bytes,
                    luminance,
                } => {
                    self.pending.remove(&key);
                    if let Some(existing) = self.entries.remove(&key) {
                        self.bytes = self.bytes.saturating_sub(existing.bytes);
                        self.retired_images.push(existing.image);
                    }
                    if bytes > self.byte_limit {
                        self.failed = Some(key);
                        self.retired_images.push(image);
                        changed = true;
                        continue;
                    }
                    self.evict_for_admission(bytes);
                    // A cancelled, undelivered or over-budget frame must never enter the global map.
                    record_image_luminance(image.id, luminance);
                    self.entries.insert(
                        key.clone(),
                        CachedBackgroundImage {
                            image: image.clone(),
                            bytes,
                        },
                    );
                    self.touch(&key);
                    self.bytes += bytes;
                    self.evict_over_budget();
                    changed = true;
                }
                BackgroundImageLoadResult::Failed { key } => {
                    self.pending.remove(&key);
                    self.failed = Some(key);
                    changed = true;
                }
            }
        }
        changed
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    fn touch(&mut self, key: &BackgroundImageCacheKey) {
        self.order.retain(|existing| existing != key);
        self.order.push_back(key.clone());
    }

    fn evict_over_budget(&mut self) {
        while self.bytes > self.byte_limit {
            let Some(key) = self.order.pop_front() else {
                self.bytes = 0;
                break;
            };
            if let Some(entry) = self.entries.remove(&key) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
                self.retired_images.push(entry.image);
            }
        }
    }

    fn evict_for_admission(&mut self, bytes: usize) {
        while self.bytes.saturating_add(bytes) > self.byte_limit {
            let Some(key) = self.order.pop_front() else {
                break;
            };
            if let Some(entry) = self.entries.remove(&key) {
                self.bytes = self.bytes.saturating_sub(entry.bytes);
                self.retired_images.push(entry.image);
            }
        }
    }
}

impl Drop for BackgroundImageRenderCache {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        forget_image_luminances(
            self.entries
                .values()
                .map(|entry| &entry.image)
                .chain(self.retired_images.iter()),
        );
        self.bytes = 0;
    }
}

impl Default for BackgroundImageRenderCache {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            entries: HashMap::new(),
            key_cache: HashMap::new(),
            order: VecDeque::new(),
            pending: HashSet::new(),
            cancelled: Arc::new(AtomicBool::new(false)),
            failed: None,
            retired_images: Vec::new(),
            sender,
            receiver,
            completion: None,
            bytes: 0,
            byte_limit: DEFAULT_BACKGROUND_IMAGE_CACHE_BYTES,
        }
    }
}

impl BackgroundImageRequestKey {
    pub(crate) fn new(
        background: &TerminalBackgroundPreferences,
        target: BackgroundImageTargetSize,
    ) -> Self {
        Self {
            path: background.path.clone(),
            blur_millis: (background.blur.max(0.0) * 1000.0).round() as u32,
            target,
            fit: background.fit,
            limits: background.limits,
        }
    }
}

impl BackgroundImageCacheKey {
    fn new(background: &TerminalBackgroundPreferences, target: BackgroundImageTargetSize) -> Self {
        let metadata = background.path.metadata().ok();
        let modified_millis = metadata
            .as_ref()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis());

        Self {
            path: background.path.clone(),
            blur_millis: (background.blur.max(0.0) * 1000.0).round() as u32,
            target,
            fit: background.fit,
            limits: background.limits,
            modified_millis,
            len: metadata.map(|metadata| metadata.len()),
        }
    }
}

fn fit_target_to_byte_limit(
    target: BackgroundImageTargetSize,
    byte_limit: usize,
) -> BackgroundImageTargetSize {
    if byte_limit == 0 {
        return target;
    }
    let bytes = u64::from(target.width) * u64::from(target.height) * 4;
    if bytes <= byte_limit as u64 {
        return target;
    }
    let scale = (byte_limit as f64 / bytes as f64).sqrt();
    BackgroundImageTargetSize {
        width: ((target.width as f64 * scale).floor() as u32).max(1),
        height: ((target.height as f64 * scale).floor() as u32).max(1),
    }
}

fn clamp_output_limits_to_byte_limit(
    path: &std::path::Path,
    params: &mut oxideterm_background_media::OutputParams,
    byte_limit: usize,
) {
    if byte_limit == 0 {
        return;
    }
    let Ok(source) = oxideterm_background_media::poster_dimensions(path) else {
        return;
    };
    let Ok((width, height)) = oxideterm_background_media::output_dimensions(source, *params) else {
        return;
    };
    let bytes = u64::from(width) * u64::from(height) * 4;
    if bytes <= byte_limit as u64 {
        return;
    }
    // Cover mode can exceed the viewport along the non-limiting axis (for example
    // an ultrawide wallpaper); cap max_width/max_height uniformly so the decoded
    // frame fits the cache budget instead of being decoded and discarded.
    let scale = (byte_limit as f64 / bytes as f64).sqrt();
    let max_width = ((width as f64 * scale).floor() as u32).clamp(1, 8192);
    let max_height = ((height as f64 * scale).floor() as u32).clamp(1, 8192);
    params.limits.max_width = Some(
        params
            .limits
            .max_width
            .map_or(max_width, |existing| existing.min(max_width)),
    );
    params.limits.max_height = Some(
        params
            .limits
            .max_height
            .map_or(max_height, |existing| existing.min(max_height)),
    );
}

// Keep the original admission with the pixels until the atlas accepts them.
struct PosterUpload(oxideterm_background_media::MediaFrame);

impl AsRef<[u8]> for PosterUpload {
    fn as_ref(&self) -> &[u8] {
        &self.0.pixels
    }
}

fn load_background_image(
    key: BackgroundImageCacheKey,
    background: &TerminalBackgroundPreferences,
    target: BackgroundImageTargetSize,
    byte_limit: usize,
    cancelled: &AtomicBool,
) -> Option<(Arc<RenderImage>, usize, f32)> {
    if key != BackgroundImageCacheKey::new(background, target) {
        return None;
    }
    let mut params = oxideterm_background_media::OutputParams {
        width: target.width,
        height: target.height,
        fit: background.fit,
        blur: background.blur,
        limits: background.limits,
    };
    clamp_output_limits_to_byte_limit(&background.path, &mut params, byte_limit);
    let (_, mut frame) =
        oxideterm_background_media::decode_poster_cancellable(&background.path, params, cancelled)
            .ok()?;
    if cancelled.load(Ordering::Acquire) {
        return None;
    }
    let bytes = frame.pixels.len();
    let luminance = sample_bgra_luminance(&frame.pixels);
    // Admission continues to count the texture even after releasing CPU storage.
    // Streaming media and native-size tiles have separate playback/asset owners.
    if !crate::is_streaming_source(&background.path) {
        let image = RenderImage::from_upload(frame.width, frame.height, PosterUpload(frame))?;
        return Some((Arc::new(image), bytes, luminance));
    }
    let pixels =
        image::RgbaImage::from_raw(frame.width, frame.height, std::mem::take(&mut frame.pixels))?;
    let image = RenderImage::new(vec![Frame::new(pixels)]).retaining(frame);
    Some((Arc::new(image), bytes, luminance))
}

#[cfg(test)]
mod performance_probe {
    use super::*;
    use crate::BackgroundFit as TerminalBackgroundFit;
    use image::RgbaImage;
    use std::fs::File;

    #[test]
    fn display_target_accounts_for_dpi_and_quantizes_resize_steps() {
        assert_eq!(
            background_display_target(Size::new(gpui::px(950.0), gpui::px(530.0)), 2.0),
            BackgroundImageTargetSize {
                width: 1920,
                height: 1088
            },
        );
    }

    #[gpui::test]
    fn static_background_reloads_on_fit_change_or_atlas_loss(cx: &mut gpui::TestAppContext) {
        use gpui::{Styled, point, px, size};
        let cx = cx.add_empty_window();
        let paint = |cx: &mut gpui::VisualTestContext, image: Arc<RenderImage>| {
            cx.draw(point(px(0.), px(0.)), size(px(192.), px(64.)), |_, _| {
                gpui::img(image).size_full()
            });
        };
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("background.png");
        RgbaImage::from_pixel(600, 400, image::Rgba([20, 40, 60, 255]))
            .save(&path)
            .unwrap();
        let mut background = TerminalBackgroundPreferences {
            path,
            opacity: 1.0,
            blur: 0.0,
            fit: TerminalBackgroundFit::Cover,
            alignment: (0.5, 0.5),
            effect: Some(crate::GeneratedEffectPreferences {
                kind: crate::GeneratedEffectKind::Fog,
                strength: 0.35,
                sheen: 0.0,
                max_fps: None,
                colors: [0x8090aa, 0x90aa80],
                speed: 1.0,
                size: 1.0,
                brightness: 0.6,
                roughness: 0.6,
                direction: 25.0,
                particle_count: 12,
                preview_viewport: None,
            }),
            readability: None,
            limits: Default::default(),
            scene: Default::default(),
            on_failure: None,
        };
        let target = BackgroundImageTargetSize {
            width: 192,
            height: 64,
        };
        let mut cache = BackgroundImageRenderCache::default();
        for (fit, bytes) in [
            (TerminalBackgroundFit::Cover, 192 * 128 * 4),
            (TerminalBackgroundFit::Contain, 96 * 64 * 4),
        ] {
            background.fit = fit;
            assert!(cache.render_background_image(&background, target).is_none());
            // Await the actual worker result before allowing cache admission.
            let result = cache
                .receiver
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
            match &result {
                BackgroundImageLoadResult::Loaded { bytes: actual, .. } => {
                    assert_eq!(*actual, bytes)
                }
                BackgroundImageLoadResult::Failed { .. } => panic!("background decode failed"),
            }
            cache.sender.send(result).unwrap();
            let image = cache.render_background_image(&background, target).unwrap();
            assert_eq!(image.retained_bytes(), bytes);
            paint(cx, image.clone());
            assert_eq!(image.retained_bytes(), 0, "CPU pixels survived the upload");
            paint(cx, image.clone());
            assert!(cx.update(|window, _| window.has_image_atlas_entry(&image)));
            assert!(!image.needs_reload());

            // Evict an inactive tile, then bring the same background back.
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.drop_image(image.clone()).unwrap();
                window.draw(cx).clear(cx);
            });
            assert!(!cx.update(|window, _| window.has_image_atlas_entry(&image)));
            paint(cx, image.clone());
            assert!(image.needs_reload());
            assert!(cache.render_background_image(&background, target).is_none());
            let restored = cache
                .receiver
                .recv_timeout(Duration::from_secs(10))
                .unwrap();
            cache.sender.send(restored).unwrap();
            let replacement = cache.render_background_image(&background, target).unwrap();
            assert_ne!(image.id, replacement.id);
            assert_eq!(replacement.size(0), image.size(0));
            paint(cx, replacement.clone());
            assert!(cx.update(|window, _| window.has_image_atlas_entry(&replacement)));
        }
    }

    #[test]
    fn resize_requests_keep_one_worker_and_retain_the_visible_image() {
        let _decode = BACKGROUND_DECODE_LOCK.lock().unwrap();
        let mut cache = BackgroundImageRenderCache::default();
        let directory = tempfile::tempdir().unwrap();
        let background = TerminalBackgroundPreferences {
            path: directory.path().join("pending-background.png"),
            opacity: 1.0,
            blur: 0.0,
            fit: TerminalBackgroundFit::Cover,
            alignment: (0.5, 0.5),
            effect: None,
            readability: None,
            limits: Default::default(),
            scene: Default::default(),
            on_failure: None,
        };
        let first = BackgroundImageTargetSize {
            width: 192,
            height: 128,
        };
        let image = Arc::new(RenderImage::new(vec![Frame::new(RgbaImage::new(1, 1))]));
        cache
            .sender
            .send(BackgroundImageLoadResult::Loaded {
                key: BackgroundImageCacheKey::new(
                    &background,
                    BackgroundImageTargetSize {
                        width: 64,
                        height: 64,
                    },
                ),
                image: image.clone(),
                bytes: 4,
                luminance: 0.25,
            })
            .unwrap();
        assert!(Arc::ptr_eq(
            &cache.render_background_image(&background, first).unwrap(),
            &image
        ));
        for width in [256, 320, 384] {
            assert!(Arc::ptr_eq(
                &cache
                    .render_background_image(
                        &background,
                        BackgroundImageTargetSize { width, ..first }
                    )
                    .unwrap(),
                &image
            ));
        }
        assert_eq!(cache.pending.len(), 1);
        assert_eq!(cache.pending.iter().next().unwrap().target, first);
        assert_eq!(cached_image_luminance(image.id), Some(0.25));
        let stale_sender = cache.sender.clone();
        let retired = cache.suspend();
        assert_eq!(retired.len(), 1);
        assert_eq!(cached_image_luminance(image.id), None);
        assert!(Arc::ptr_eq(&retired[0], &image));
        assert_eq!(cache.bytes, 0);
        assert!(cache.entries.is_empty());
        assert!(!cache.has_pending());
        // A late decode completing after suspend targets the dropped channel and cannot repopulate.
        assert!(
            stale_sender
                .send(BackgroundImageLoadResult::Loaded {
                    key: BackgroundImageCacheKey::new(&background, first),
                    image,
                    bytes: 4,
                    luminance: 0.25,
                })
                .is_err()
        );
        assert!(!cache.drain_completed());
        assert!(cache.entries.is_empty());
    }

    #[test]
    fn animation_poster_contains_only_the_processed_first_frame() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("background.gif");
        let mut encoder = image::codecs::gif::GifEncoder::new(File::create(&path).unwrap());
        for (color, millis) in [([255, 0, 0, 255], 100), ([0, 0, 255, 255], 200)] {
            encoder
                .encode_frame(Frame::from_parts(
                    RgbaImage::from_pixel(64, 64, image::Rgba(color)),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(millis, 1),
                ))
                .unwrap();
        }
        drop(encoder);
        let mut background = TerminalBackgroundPreferences {
            path,
            opacity: 1.0,
            blur: 0.0,
            fit: TerminalBackgroundFit::Cover,
            alignment: (0.5, 0.5),
            effect: None,
            readability: None,
            limits: Default::default(),
            scene: Default::default(),
            on_failure: None,
        };
        let target = BackgroundImageTargetSize {
            width: 32,
            height: 32,
        };
        for blur in [0.0, 4.0] {
            background.blur = blur;
            let (image, bytes, _) = load_background_image(
                BackgroundImageCacheKey::new(&background, target),
                &background,
                target,
                DEFAULT_BACKGROUND_IMAGE_CACHE_BYTES,
                &AtomicBool::new(false),
            )
            .unwrap();
            assert_eq!(image.frame_count(), 1, "blur={blur}");
            assert_eq!(bytes, 32 * 32 * 4);
            assert_eq!(&image.as_bytes(0).unwrap()[..4], &[0, 0, 255, 255]);
            assert_eq!(image.delay(0).numer_denom_ms(), (0, 1));
        }
    }

    #[test]
    fn low_power_budget_scales_4k_background_instead_of_failing_admission() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("4k-wide.png");
        RgbaImage::from_pixel(3840, 2160, image::Rgba([30, 60, 90, 255]))
            .save(&path)
            .unwrap();
        let background = TerminalBackgroundPreferences {
            path,
            opacity: 1.0,
            blur: 0.0,
            fit: TerminalBackgroundFit::Cover,
            alignment: (0.5, 0.5),
            effect: None,
            readability: None,
            limits: Default::default(),
            scene: Default::default(),
            on_failure: None,
        };
        let mut cache = BackgroundImageRenderCache::default();
        // Matches EffectiveRenderPolicy::low_power().image_cache_bytes (24 MiB),
        // which is smaller than a raw 4K RGBA frame (~31.64 MiB).
        let low_power_limit = 24 * 1024 * 1024;
        cache.set_byte_limit(low_power_limit);
        let target = BackgroundImageTargetSize {
            width: 3840,
            height: 2176,
        };
        assert!(cache.render_background_image(&background, target).is_none());
        let ready = cache
            .take_completion()
            .expect("decode should wake the viewer");
        assert!(cache.take_completion().is_none());
        let result = cache
            .receiver
            .recv_timeout(Duration::from_secs(10))
            .unwrap();
        futures::executor::block_on(ready);
        match &result {
            BackgroundImageLoadResult::Loaded { bytes, image, .. } => {
                assert_eq!(cached_image_luminance(image.id), None);
                assert!(*bytes > 0 && *bytes <= low_power_limit);
            }
            BackgroundImageLoadResult::Failed { .. } => {
                panic!("4K background should downscale to fit the 24 MiB low-power cache budget")
            }
        }
        cache.sender.send(result).unwrap();
        assert!(cache.render_background_image(&background, target).is_some());
        assert!(cache.failed.is_none());
        assert!(cache.bytes <= low_power_limit);
    }
}
