// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::super::*;
use oxideterm_settings::{WindowGeometry, WindowUiState};

const WINDOW_STATE_SAVE_DELAY: Duration = Duration::from_millis(300);

impl WorkspaceApp {
    pub(in crate::workspace) fn capture_main_window_state(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        // Minimize events can report synthetic positions or restore bounds.
        // Neither represents a user-selected normal window placement.
        if window.is_minimized() {
            return;
        }

        let fullscreen = window.is_fullscreen();
        let maximized = !fullscreen && window.is_maximized();
        let tiled = cfg!(target_os = "linux")
            && matches!(window.window_decorations(), gpui::Decorations::Client { tiling } if tiling.is_tiled());
        let normal_bounds = if fullscreen || maximized || tiled {
            self.settings_store.settings().window_ui.normal_bounds
        } else {
            let Some(geometry) = geometry_from_window(window) else {
                return;
            };
            Some(geometry)
        };
        let current = self.settings_store.settings().window_ui.clone();
        let next = WindowUiState {
            normal_bounds,
            maximized,
            fullscreen,
            ..current.clone()
        };
        if current == next {
            self.pending_window_ui_state = None;
            self.window_state_save_task = None;
            return;
        }
        if self.pending_window_ui_state.as_ref() == Some(&next) {
            return;
        }

        self.pending_window_ui_state = Some(next);
        self.window_state_save_task = Some(cx.spawn(async move |weak, cx| {
            Timer::after(WINDOW_STATE_SAVE_DELAY).await;
            let _ = weak.update(cx, |this, cx| {
                this.window_state_save_task = None;
                if this.apply_main_window_state() {
                    this.persist_main_window_state(cx);
                }
            });
        }));
    }

    pub(in crate::workspace) fn flush_main_window_state(&mut self, cx: &mut App) -> bool {
        self.window_state_save_task = None;
        if self.apply_main_window_state() {
            if self.settings_store.queue_layout_save(true)().is_err() {
                return false;
            }
        } else if self.settings_store.flush_layout().is_err() {
            return false;
        }
        self.settings_workspace.update(cx, |settings, _| {
            settings.acknowledge_external_store_state()
        });
        true
    }

    fn apply_main_window_state(&mut self) -> bool {
        let Some(mut state) = self.pending_window_ui_state.take() else {
            return false;
        };
        state.knowledge_editor = self
            .settings_store
            .settings()
            .window_ui
            .knowledge_editor
            .clone();
        let current = &self.settings_store.settings().window_ui;
        state.left_group_percent = current.left_group_percent;
        if self.settings_store.settings().window_ui == state {
            return false;
        }
        self.settings_store.settings_mut().window_ui = state;
        true
    }

    pub(in crate::workspace) fn persist_main_window_state(&mut self, cx: &mut Context<Self>) {
        self.schedule_layout_save(true, cx);
    }
    pub(in crate::workspace) fn schedule_layout_save(
        &mut self,
        window: bool,
        cx: &mut Context<Self>,
    ) {
        let write = self.settings_store.queue_layout_save(window);
        cx.spawn(async move |owner, cx| {
            let result = cx.background_executor().spawn(async move { write() }).await;
            let _ = owner.update(cx, |this, cx| match result {
                Ok(Some(stamp)) => {
                    this.settings_store.acknowledge_layout(stamp);
                    this.settings_workspace.update(cx, |settings, _| {
                        settings.acknowledge_external_store_state()
                    });
                }
                Ok(None) => {}
                Err(_) => this.push_ai_settings_toast(
                    this.i18n.t("sidebar.actions.save_failed"),
                    TerminalNoticeVariant::Warning,
                    cx,
                ),
            });
        })
        .detach();
    }
}

fn geometry_from_window(window: &Window) -> Option<WindowGeometry> {
    // Linux workspace creation adds the native shadow once, outside these bounds.
    let bounds = if cfg!(target_os = "linux") {
        window.inner_window_bounds()
    } else {
        window.window_bounds()
    }
    .get_bounds();
    let x = f32::from(bounds.origin.x);
    let y = f32::from(bounds.origin.y);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if !x.is_finite()
        || !y.is_finite()
        || !width.is_finite()
        || !height.is_finite()
        || width <= 0.0
        || height <= 0.0
    {
        return None;
    }

    Some(WindowGeometry {
        x: x.round() as i64,
        y: y.round() as i64,
        width: width.round() as i64,
        height: height.round() as i64,
    })
}
