use super::*;
use gpui::{Div, Stateful, WeakEntity};
use oxideterm_gpui_ui::text_input::{text_input_anchor_probe, text_input_value_segments};
use oxideterm_settings_model::{settings_multiline_line_ranges, settings_multiline_line_selection};
use std::rc::Rc;

impl WorkspaceApp {
    pub(in crate::workspace) fn mount_host_tools_panel(
        host: Entity<HostToolsEntity>,
        cx: &mut Context<Self>,
    ) -> Entity<HostToolsContextPanelView> {
        let window = HostToolsWindow(cx.weak_entity());
        cx.new(|cx| HostToolsContextPanelView::new(host, Box::new(window), cx))
    }

    pub(in crate::workspace) fn mount_host_tool_dialogs(
        host: Entity<HostToolsEntity>,
        tokens: ThemeTokens,
        i18n: I18n,
        font: SharedString,
        cx: &mut Context<Self>,
    ) -> Entity<HostToolsDialogs> {
        let window = HostToolsWindow(cx.weak_entity());
        cx.new(|cx| HostToolsDialogs::new(host, Box::new(window), tokens, i18n, font, cx))
    }

    pub(in crate::workspace) fn host_tools_portal(
        &self,
        cx: &mut Context<Self>,
    ) -> Entity<HostToolsDialogs> {
        self.host_tool_dialogs.update(cx, |view, _| {
            view.sync_window(
                self.tokens,
                &self.i18n,
                settings_mono_font_family(self.settings_store.settings()),
                self.standard_confirm_focus(),
            );
        });
        self.host_tool_dialogs.clone()
    }

    fn host_tools_terminal_available(&self, connection_id: &str) -> bool {
        // NodeRouter owns the connection; an open pane is not a prerequisite.
        connection_id == LOCAL_HOST_CONNECTION_ID
            || self
                .node_router
                .node_id_for_connection(connection_id)
                .is_some_and(|node_id| self.ssh_nodes.contains_key(&node_id))
    }

    pub(in crate::workspace) fn set_host_tool_monitoring_enabled(
        &mut self,
        tool: ContextSidebarTool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        self.edit_settings(
            move |settings| tool.set_monitoring_enabled(&mut settings.host_tools, enabled),
            cx,
        );
        let clear_ime = self
            .host_tools
            .update(cx, |host, cx| host.monitoring_toggled(tool, enabled, cx));
        if clear_ime {
            self.clear_host_tools_composition(cx);
        }
    }

    pub(in crate::workspace) fn set_host_tool_monitor_sampling_interval(
        &mut self,
        secs: u64,
        cx: &mut Context<Self>,
    ) {
        let secs = oxideterm_connection_monitor::clamp_monitor_interval_secs(secs);
        self.edit_settings(
            move |settings| settings.host_tools.monitor_sampling_interval_secs = secs,
            cx,
        );
    }

    pub(in crate::workspace) fn set_host_tool_gpu_sampling_interval(
        &mut self,
        secs: u64,
        cx: &mut Context<Self>,
    ) {
        let secs = oxideterm_connection_monitor::clamp_gpu_interval_secs(secs);
        self.edit_settings(
            move |settings| settings.host_tools.gpu_sampling_interval_secs = secs,
            cx,
        );
    }

    pub(in crate::workspace) fn set_host_tool_container_sampling_interval(
        &mut self,
        secs: u64,
        cx: &mut Context<Self>,
    ) {
        let secs = oxideterm_connection_monitor::container::clamp_interval_secs(secs);
        // edit_settings reapplies HostToolsSettings through the lifecycle, which
        // restarts the sampler because its ResourceSamplingConfig changed.
        self.edit_settings(
            move |settings| settings.host_tools.container_sampling_interval_secs = secs,
            cx,
        );
    }

    pub(in crate::workspace) fn handle_host_tools_key(
        &mut self,
        route: HostToolsKeyRoute,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let confirm = if self.host_tools.read(cx).uses_confirm_footer(route) {
            self.handle_standard_confirm_key(event, cx)
                .map(|action| match action {
                    ConfirmKeyboardAction::Cancel => HostToolsConfirmKey::Cancel,
                    ConfirmKeyboardAction::Confirm => HostToolsConfirmKey::Confirm,
                    ConfirmKeyboardAction::Handled => HostToolsConfirmKey::Handled,
                })
        } else {
            None
        };
        let key = &event.keystroke;
        let outcome = self.host_tools.update(cx, |host, cx| match route {
            HostToolsKeyRoute::WindowModal(modal) => host.handle_window_modal_key(
                modal,
                key,
                confirm,
                &self.tokens,
                &self.i18n,
                self.forwarding_runtime.handle(),
                window,
                cx,
            ),
            _ => host.handle_search_or_input_key(route, key, confirm, &self.i18n, window, cx),
        });
        if outcome.clear_ime {
            self.clear_host_tools_composition(cx);
        }
        if outcome.clear_confirm_focus {
            self.clear_standard_confirm_focus();
        }
        if confirm.is_some() {
            App::notify(cx, self.host_tool_dialogs.entity_id());
        }
        for notice in outcome.notices {
            self.push_host_tools_notice(notice, cx);
        }
        outcome.handled
    }

    fn clear_host_tools_composition(&mut self, cx: &mut Context<Self>) {
        self.ime_marked_text = None;
        self.clear_ime_selection();
        cx.notify();
    }

    pub(in crate::workspace) fn begin_host_tools_ime_selection(
        &mut self,
        target: WorkspaceImeTarget,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.terminal_command_sender.update(cx, |sender, cx| {
            sender.set_compact_focused(false, cx);
        });
        self.ime_marked_text = None;
        self.show_active_input_caret(cx);
        window.focus(&self.focus_handle, cx);
        self.begin_ime_selection_from_mouse_down(target, event, window, cx);
    }
}

struct HostToolsWindow(WeakEntity<WorkspaceApp>);

impl HostToolsWindow {
    fn dialog_target(input: HostToolsTextInput) -> WorkspaceImeTarget {
        match input {
            HostToolsTextInput::TmuxDialog => WorkspaceImeTarget::HostTmuxDialogInput,
            HostToolsTextInput::MuxDialog => WorkspaceImeTarget::HostMuxDialog,
            _ => workspace_ime_target_for_plain_host_tools_input(input)
                .expect("dialog field must have a workspace IME target"),
        }
    }

    fn terminal_available(&self, connection_id: &str, cx: &App) -> bool {
        self.0
            .upgrade()
            .is_some_and(|owner| owner.read(cx).host_tools_terminal_available(connection_id))
    }

    fn wire_input<E: InteractiveElement>(
        &self,
        element: E,
        input: HostToolsTextInput,
        target: WorkspaceImeTarget,
    ) -> E {
        let click_owner = self.0.clone();
        let drag_owner = self.0.clone();
        element
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let _ = click_owner.update(cx, |app, cx| {
                    app.host_tools.update(cx, |host, cx| {
                        host.ui.focus_input(input);
                        cx.notify();
                    });
                    app.ime_marked_text = None;
                    app.show_active_input_caret(cx);
                    window.focus(&app.focus_handle, cx);
                    app.begin_ime_selection_from_mouse_down(target, event, window, cx);
                    cx.stop_propagation();
                });
            })
            .on_mouse_move(move |event, window, cx| {
                let _ = drag_owner.update(cx, |app, cx| {
                    app.update_ime_selection_drag_from_mouse_move(event, window, cx);
                });
            })
    }

    fn probe(&self, target: WorkspaceImeTarget, element: impl IntoElement) -> AnyElement {
        let owner = self.0.clone();
        text_input_anchor_probe(target.anchor_id(), element, move |anchor, _, cx| {
            let _ = owner.update(cx, |app, cx| app.update_text_input_anchor(anchor, cx));
        })
        .into_any_element()
    }
}

impl HostToolsPanelWindow for HostToolsWindow {
    fn panel_frame(&self, cx: &App) -> Option<HostToolsPanelFrame> {
        let owner = self.0.upgrade()?;
        let app = owner.read(cx);
        let settings = app.settings_store.settings();
        Some(HostToolsPanelFrame {
            render: MonitorRenderContext {
                tokens: app.tokens,
                i18n: app.i18n.clone(),
                mono_font_family: settings_mono_font_family(settings),
                selectable_text: app.host_tools_text_for_entity(owner, cx),
                sidebar_width: app.rails.right.width(),
            },
            monitoring: settings.host_tools.clone(),
            background: app.context_sidebar_content_background(app.tokens.ui.shell_bg()),
        })
    }

    fn plain_text_ime(&self, input: HostToolsTextInput, cx: &App) -> HostToolsPlainTextImeFrame {
        self.0
            .upgrade()
            .and_then(|owner| owner.read(cx).host_tools_plain_text_ime_frame(input, cx))
            .expect("context panel only requests registered plain-text inputs")
    }

    fn redis_password_ime(&self, cx: &App) -> HostToolsSecretImeFrame {
        let owner = self
            .0
            .upgrade()
            .expect("the mounted panel belongs to a window");
        let app = owner.read(cx);
        let target = WorkspaceImeTarget::HostRedisPassword;
        let anchor_id = target.anchor_id();
        let anchors = app.text_input_anchors.clone();
        HostToolsSecretImeFrame {
            anchor_id,
            viewport: anchors.viewport(anchor_id),
            caret_visible: app.input_caret.visible(),
            selected_range: app.ime_selected_range_for_target(target, cx),
            active_offset: app.ime_active_selection_offset(target),
            update_anchor: Rc::new(move |anchor| anchors.update(anchor)),
        }
    }

    fn terminal_available(&self, connection_id: &str, cx: &App) -> bool {
        self.terminal_available(connection_id, cx)
    }
}

impl HostToolDialogWindow for HostToolsWindow {
    fn input(
        &self,
        input: HostToolsTextInput,
        value: &str,
        placeholder: String,
        height: f32,
        cx: &App,
    ) -> AnyElement {
        let Some(owner) = self.0.upgrade() else {
            return div().into_any_element();
        };
        let app = owner.read(cx);
        let target = Self::dialog_target(input);
        let control = app
            .workspace_text_input(
                target,
                TextInputView {
                    value,
                    placeholder,
                    focused: app.host_tools.read(cx).ui.input_is_focused(input),
                    caret_visible: app.input_caret.visible(),
                    secret: false,
                    selected_all: false,
                    selected_range: app.ime_selected_range_for_target(target, cx),
                    marked_text: app.marked_text_for_target(target, cx),
                },
            )
            .h(px(height))
            .cursor(CursorStyle::IBeam);
        self.probe(target, self.wire_input(control, input, target))
    }

    fn multiline_input(
        &self,
        input: HostToolsTextInput,
        value: &str,
        placeholder: Option<String>,
        min_content_width: Option<f32>,
        viewport: Stateful<Div>,
        cx: &App,
    ) -> AnyElement {
        let Some(owner) = self.0.upgrade() else {
            return viewport.into_any_element();
        };
        let app = owner.read(cx);
        let target = Self::dialog_target(input);
        let lines = div().w_full().flex().flex_col().items_start();
        let lines =
            if let Some(placeholder) = placeholder.filter(|_| value.is_empty()) {
                lines
                    .text_color(rgb(app.tokens.ui.text_muted))
                    .child(placeholder)
            } else {
                // The same line ranges drive both painted selections and pointer-to-IME offsets.
                let selection = app.ime_selected_range_for_target(target, cx);
                let line_height = px(HOST_REDIS_VALUE_EDITOR_LINE_HEIGHT);
                lines
                    .w_auto()
                    .min_w_full()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .children(settings_multiline_line_ranges(value).into_iter().map(
                        |(range, text)| {
                            let (selection, caret) =
                                settings_multiline_line_selection(selection.as_ref(), &range);
                            div()
                                .h(line_height)
                                .min_h(line_height)
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .child(text_input_value_segments(
                                    &app.tokens,
                                    &text,
                                    false,
                                    selection,
                                    caret,
                                    app.input_caret.visible(),
                                ))
                        },
                    ))
            };
        if let Some(width) = min_content_width {
            let lines = self.probe(target, lines.min_w(px(width)));
            self.wire_input(viewport.child(lines), input, target)
                .into_any_element()
        } else {
            viewport
                .child(self.probe(target, self.wire_input(lines, input, target)))
                .into_any_element()
        }
    }

    fn selection(
        &self,
        group: u64,
        scope: &'static str,
        order: usize,
        text: String,
        color: u32,
        font: Option<SharedString>,
        cx: &mut App,
    ) -> AnyElement {
        self.0
            .update(cx, |app, cx| {
                app.render_row_safe_selectable_display_text_in_group(
                    group, scope, order, order, text, color, font, cx,
                )
            })
            .unwrap_or_else(|_| div().into_any_element())
    }

    fn terminal_available(&self, connection_id: &str, cx: &App) -> bool {
        self.terminal_available(connection_id, cx)
    }

    fn clear_composition(&self, cx: &mut App) {
        let _ = self
            .0
            .update(cx, WorkspaceApp::clear_host_tools_composition);
    }

    fn clear_confirm_focus(&self, cx: &mut App) {
        let _ = self.0.update(cx, |app, cx| {
            app.clear_standard_confirm_focus();
            cx.notify();
        });
    }
}
