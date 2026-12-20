use crate::cache::BackgroundImageRequestKey;
use crate::{
    BackgroundImageRenderCache, BackgroundImageTargetSize, BackgroundPreferences,
    background_display_target, background_layer,
};
use gpui::{
    Context, Entity, Global, Render, RenderImage, Subscription, Task, WeakEntity, Window, WindowId,
    canvas, div, prelude::*,
};
use std::{collections::HashMap, sync::Arc, time::Duration};

/// Owns the same cache and playback path as a workspace background inside a preview.
pub struct BackgroundPreview {
    preview_hour: Option<f32>,
    preferences: Option<BackgroundPreferences>,
}

// Settings outlive their visible sections. Only a mounted preview may own
// decoded pixels or wake up to deliver them, even when its tab was detached.
#[derive(Default)]
struct Mount {
    target: Option<BackgroundImageTargetSize>,
    image: Option<(Entity<PreviewPixels>, Subscription)>,
}

type PreviewKey = (WindowId, BackgroundImageRequestKey);

#[derive(Default)]
struct PreviewImages(HashMap<PreviewKey, WeakEntity<PreviewPixels>>);
impl Global for PreviewImages {}

struct PreviewPixels {
    key: PreviewKey,
    cache: BackgroundImageRenderCache,
    completion: Option<Task<()>>,
}

impl BackgroundPreview {
    pub fn new(_cx: &mut Context<Self>) -> Self {
        Self {
            preview_hour: None,
            preferences: None,
        }
    }

    pub fn set_preferences(
        &mut self,
        preferences: Option<BackgroundPreferences>,
        _cx: &mut Context<Self>,
    ) {
        self.preferences = preferences;
        if !self
            .preferences
            .as_ref()
            .is_some_and(|preferences| preferences.scene.day_cycle)
        {
            self.preview_hour = None;
        }
    }

    pub fn preview_hour(&self) -> Option<f32> {
        self.preview_hour
    }

    pub fn set_preview_hour(&mut self, hour: Option<f32>, cx: &mut Context<Self>) {
        self.preview_hour = hour;
        cx.notify();
    }
}

impl Mount {
    fn image(
        &mut self,
        preferences: &BackgroundPreferences,
        target: BackgroundImageTargetSize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        if preferences.opacity <= 0.0
            || preferences.path.as_os_str().is_empty()
            || crate::is_streaming_source(&preferences.path)
            || (preferences.fit == crate::BackgroundFit::Tile && preferences.blur <= 0.01)
        {
            self.image = None;
            return None;
        }
        // The two settings previews can show the same source concurrently.
        // Opacity and alignment affect composition, not decoded pixels.
        let key = (
            window.window_handle().window_id(),
            BackgroundImageRequestKey::new(preferences, target),
        );
        if self
            .image
            .as_ref()
            .is_none_or(|(image, _)| image.read(cx).key != key)
        {
            if self
                .image
                .as_ref()
                .is_some_and(|(image, _)| image.read(cx).cache.has_pending())
            {
                // Deliver the outstanding request before accepting another slider value.
                return None;
            }
            let shared = cx
                .default_global::<PreviewImages>()
                .0
                .get(&key)
                .and_then(WeakEntity::upgrade);
            let image = shared.unwrap_or_else(|| {
                let image = cx.new(|cx| PreviewPixels::new(key.clone(), cx));
                cx.default_global::<PreviewImages>()
                    .0
                    .insert(key, image.downgrade());
                image
            });
            let subscription = cx.observe(&image, |_, _, cx| cx.notify());
            self.image = Some((image, subscription));
        }
        let (image, _) = self.image.as_ref()?;
        image.update(cx, |owner, cx| {
            let image = owner.cache.render_background_image(preferences, target);
            for retired in owner.cache.take_retired_images() {
                cx.drop_image(retired, Some(window));
            }
            owner.poll(cx);
            image
        })
    }
}

impl PreviewPixels {
    fn new(key: PreviewKey, cx: &mut Context<Self>) -> Self {
        cx.on_release(|this, cx| {
            let images = &mut cx.default_global::<PreviewImages>().0;
            if images
                .get(&this.key)
                .is_some_and(|weak| weak.upgrade().is_none())
            {
                images.remove(&this.key);
            }
            for image in this.cache.take_all_images() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        Self {
            key,
            cache: BackgroundImageRenderCache::default(),
            completion: None,
        }
    }

    fn poll(&mut self, cx: &mut Context<Self>) {
        if self.completion.is_some() || !self.cache.has_pending() {
            return;
        }
        self.completion = Some(cx.spawn(async move |preview, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(16))
                .await;
            let _ = preview.update(cx, |preview, cx| {
                preview.completion = None;
                if preview.cache.drain_completed() || !preview.cache.has_pending() {
                    for image in preview.cache.take_retired_images() {
                        cx.drop_image(image, None);
                    }
                    cx.notify();
                }
                preview.poll(cx);
            });
        }));
    }
}

impl Render for BackgroundPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(mut preferences) = self.preferences.clone() else {
            return div().into_any_element();
        };
        preferences.scene.preview_hour = self.preview_hour;
        if let Some(effect) = &mut preferences.effect {
            let viewport = window.viewport_size();
            effect.preview_viewport = Some((viewport.width.as_f32(), viewport.height.as_f32()));
        }
        let mount = window.use_keyed_state("background-preview-mount", cx, |_, _| Mount::default());
        // Wait for actual clipped bounds instead of decoding a speculative poster.
        let target = mount.read(cx).target;
        let layer = target.map(|target| {
            let image = mount.update(cx, |mount, cx| {
                mount.image(&preferences, target, window, cx)
            });
            background_layer(preferences, image, window, cx)
        });
        let mount = mount.downgrade();
        div()
            .absolute()
            .inset_0()
            .overflow_hidden()
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let target = bounds
                            .intersects(&window.content_mask().bounds)
                            .then(|| background_display_target(bounds.size, window.scale_factor()));
                        let _ = mount.update(cx, |preview, cx| {
                            if preview.target != target {
                                preview.target = target;
                                if target.is_none() {
                                    preview.image = None;
                                }
                                cx.notify();
                            }
                        });
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .children(layer)
            .into_any_element()
    }
}
