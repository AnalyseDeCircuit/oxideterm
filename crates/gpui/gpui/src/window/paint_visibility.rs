// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: Apache-2.0

use super::{AnyWindowHandle, App, Window};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Window-local visibility of a retained, paint-only overlay. Its owner drives
/// changes; this handle never starts a timer or owns the window.
#[derive(Clone)]
pub struct PaintVisibility {
    window: AnyWindowHandle,
    hidden: Arc<AtomicBool>,
}

impl PaintVisibility {
    /// Bind a fresh overlay to a window.
    pub fn new(window: &Window, visible: bool) -> Self {
        Self {
            window: window.window_handle(),
            hidden: Arc::new(AtomicBool::new(!visible)),
        }
    }

    /// Change visibility without invalidating the view or requesting continuous VSync.
    pub fn set_visible(&self, visible: bool, cx: &mut App) {
        let hidden = !visible;
        if self.hidden.swap(hidden, Ordering::Relaxed) == hidden {
            return;
        }
        let handle = self.clone();
        cx.defer(move |cx| {
            let _ = handle.window.update(cx, |_, window, _| {
                if window
                    .rendered_frame
                    .scene
                    .visibility_changed(&handle.hidden)
                    && window.is_visible()
                {
                    window.needs_present.set(true);
                    window.platform_window.schedule_frame();
                    window.invalidator.wake_platform();
                }
            });
        });
    }

    /// Record an overlay in the normal paint order. Its geometry is retained
    /// while hidden. Do not put hitboxes or platform views in this closure.
    pub fn paint(&self, window: &mut Window, paint: impl FnOnce(&mut Window)) {
        window.invalidator.debug_assert_paint();
        debug_assert_eq!(window.window_handle(), self.window);
        window
            .next_frame
            .scene
            .begin_visibility(self.hidden.clone());
        paint(window);
        window.next_frame.scene.end_visibility();
    }
}
