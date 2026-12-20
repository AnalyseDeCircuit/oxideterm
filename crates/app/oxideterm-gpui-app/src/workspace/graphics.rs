// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{ime::WorkspaceImeTarget, *};
use oxideterm_gpui_remote_desktop::graphics::{
    GraphicsAppearance, GraphicsHost, GraphicsKeyResult,
};
pub(super) use oxideterm_gpui_remote_desktop::graphics::{
    GraphicsInput, GraphicsSurfaceView, GraphicsWorkspaceEntity, GraphicsWorkspaceEvent,
};
use oxideterm_gpui_ui::TextInputView;
use oxideterm_workspace::{Tab, TabKind, TabTitleSource};

const GRAPHICS_INPUT_H: f32 = 36.0; // Tauri shadcn Input default h-9.
pub(super) struct WorkspaceGraphicsHost(pub(super) gpui::WeakEntity<WorkspaceApp>);
impl GraphicsHost for WorkspaceGraphicsHost {
    fn appearance(&self, selector: bool, cx: &App) -> Option<GraphicsAppearance> {
        let owner = self.0.upgrade()?;
        let app = owner.read(cx);
        Some(GraphicsAppearance {
            tokens: app.tokens,
            i18n: app.i18n.clone(),
            has_background: selector && app.background_surface_active("graphics"),
            diagnostics: if selector {
                String::new()
            } else {
                app.graphics_canvas_diagnostics_text()
            },
        })
    }

    fn command_input(&self, cx: &mut App) -> AnyElement {
        self.0
            .update(cx, |app, cx| app.render_graphics_app_command_input(cx))
            .unwrap_or_else(|_| div().into_any_element())
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn apply_graphics_worker_results(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let retired_images = self
            .graphics
            .update(cx, |graphics, cx| graphics.drain_worker_results(cx));
        for image in retired_images {
            // Retired atlas entries must be dropped against a live window.
            cx.drop_image(image, Some(window));
        }
    }

    pub(super) fn open_graphics_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab_id = if let Some(tab) = self
            .tabs(cx)
            .iter()
            .find(|tab| tab.kind == TabKind::Graphics)
        {
            tab.id
        } else {
            let tab_id = self.alloc_tab_id(cx);
            self.insert_tab(
                Tab {
                    id: tab_id,
                    kind: TabKind::Graphics,
                    title: self.i18n.t("graphics.tab_title"),
                    title_source: TabTitleSource::I18nKey("graphics.tab_title"),
                    root_pane: None,
                    active_pane_id: None,
                },
                cx,
            );
            tab_id
        };
        if self.focus_detached_tab_window(tab_id, cx) {
            return;
        }
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        self.needs_active_pane_focus = false;
        self.graphics.update(cx, |graphics, cx| graphics.open(cx));
        window.focus(&self.focus_handle, cx);
        self.reveal_active_tab(window, cx);
        cx.notify();
    }

    pub(super) fn render_graphics_surface(&self) -> AnyElement {
        self.graphics_surface.clone().into_any_element()
    }

    pub(in crate::workspace) fn sync_graphics_surface_visibility(&self, cx: &mut App) {
        let visible = self
            .tabs(cx)
            .iter()
            .find(|tab| tab.kind == TabKind::Graphics)
            .is_some_and(|tab| self.tab_host.read(cx).surface_is_visible(tab.id));
        self.graphics.update(cx, |graphics, cx| {
            graphics.set_surface_visible(visible, cx);
        });
    }

    pub(super) fn handle_graphics_key(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        match self
            .graphics
            .update(cx, |graphics, cx| graphics.handle_key(event, cx))
        {
            GraphicsKeyResult::Ignored => return false,
            GraphicsKeyResult::Handled => {}
            GraphicsKeyResult::Escape => {
                self.ime_marked_text = None;
                cx.notify();
            }
            GraphicsKeyResult::Backspace { command_changed } => {
                if command_changed || self.ime_marked_text.take().is_some() {
                    cx.notify();
                }
            }
        }
        true
    }
    fn render_graphics_app_command_input(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let graphics = self.graphics.read(cx);
        let focused = graphics.focused_input() == Some(GraphicsInput::AppCommand);
        let target = WorkspaceImeTarget::Graphics(GraphicsInput::AppCommand);
        let marked = self.marked_text_for_target(target, cx);
        div()
            .relative()
            .child(
                self.text_input_with_workspace_ime(
                    target,
                    self.workspace_text_input(
                        target,
                        TextInputView {
                            value: graphics.input_value(GraphicsInput::AppCommand),
                            placeholder: self.i18n.t("graphics.app_command_placeholder"),
                            focused,
                            caret_visible: self.input_caret.visible(),
                            secret: false,
                            selected_all: false,
                            selected_range: self.ime_selected_range_for_target(target, cx),
                            marked_text: marked,
                        },
                    )
                    .h(px(GRAPHICS_INPUT_H))
                    .bg(rgb(theme.bg))
                    .border_color(rgb(theme.border)),
                    |this, cx| {
                        this.graphics
                            .update(cx, |graphics, cx| graphics.focus_command(cx));
                        this.show_active_input_caret(cx);
                    },
                    cx,
                ),
            )
            .into_any_element()
    }
    fn graphics_canvas_diagnostics_text(&self) -> String {
        let backend = if self.detected_graphics.driver_name.is_empty() {
            format!("{:?}", self.detected_graphics.kind)
        } else {
            self.detected_graphics.driver_name.clone()
        };
        format!("{}: {backend}", self.i18n.t("graphics.gpu_canvas_backend"))
    }
}
