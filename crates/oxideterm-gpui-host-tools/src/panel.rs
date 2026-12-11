use super::*;
use gpui::{Entity, Render};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions, icon_button},
    icons::LucideIcon,
    motion::{MotionDuration, fade_in},
};

pub struct HostToolsPanelFrame {
    pub render: MonitorRenderContext,
    pub monitoring: oxideterm_settings::HostToolsSettings,
    pub background: Rgba,
}

/// The window owns IME geometry and knows which existing nodes can open a terminal.
pub trait HostToolsPanelWindow {
    fn panel_frame(&self, cx: &App) -> Option<HostToolsPanelFrame>;
    fn plain_text_ime(&self, input: HostToolsTextInput, cx: &App) -> HostToolsPlainTextImeFrame;
    fn redis_password_ime(&self, cx: &App) -> HostToolsSecretImeFrame;
    fn terminal_available(&self, connection_id: &str, cx: &App) -> bool;
}

pub struct HostToolsContextPanelView {
    host_tools: Entity<HostToolsEntity>,
    window: Box<dyn HostToolsPanelWindow>,
}

impl HostToolsContextPanelView {
    pub fn new(
        host_tools: Entity<HostToolsEntity>,
        window: Box<dyn HostToolsPanelWindow>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&host_tools, |_, _, cx| cx.notify()).detach();
        Self { host_tools, window }
    }

    fn render_tool(
        &self,
        tool: ContextSidebarTool,
        render: &MonitorRenderContext,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use ContextSidebarTool::*;
        use HostToolsTextInput::*;

        let tokens = &render.tokens;
        let i18n = &render.i18n;
        let font = &render.mono_font_family;
        let text = &render.selectable_text;
        let width = render.sidebar_width;
        // Resolve window inputs before updating Host Tools: the window's IME routing
        // may itself read the focused field from the entity.
        let ime = |input, cx: &App| self.window.plain_text_ime(input, cx);
        let has_terminal = |cx: &App, first_connection_fallback| {
            let host = self.host_tools.read(cx);
            let fallback = if first_connection_fallback && host.selected_connection_id().is_none() {
                host.monitor_connections().into_iter().next()
            } else {
                None
            };
            host.selected_connection_id()
                .or_else(|| fallback.as_ref().map(|row| row.connection_id.as_str()))
                .is_some_and(|id| self.window.terminal_available(id, cx))
        };

        match tool {
            Monitor => div()
                .id("host-tools-monitor-context-panel")
                .w_full()
                .min_w_0()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .occlude()
                .child(self.host_tools.update(cx, |host, cx| {
                    host.render_host_monitor_panel(render, true, cx)
                }))
                .into_any_element(),
            Gpu => self.host_tools.update(cx, |host, cx| {
                host.render_host_gpu_panel(tokens, i18n, font.clone(), text, cx)
            }),
            Processes => {
                let search = ime(ProcessSearch, cx);
                let renice = ime(ProcessRenice, cx);
                self.host_tools.update(cx, |host, cx| {
                    host.render_host_processes_panel(
                        search,
                        renice,
                        width,
                        tokens,
                        i18n,
                        font.clone(),
                        text,
                        cx,
                    )
                })
            }
            Services => {
                let search = ime(ServiceSearch, cx);
                let terminal = has_terminal(cx, true);
                self.host_tools.update(cx, |host, cx| {
                    host.render_host_services_panel(
                        search,
                        terminal,
                        width,
                        tokens,
                        i18n,
                        font.clone(),
                        text,
                        cx,
                    )
                })
            }
            Logs => {
                let search = ime(LogSearch, cx);
                self.host_tools.update(cx, |host, cx| {
                    host.render_host_logs_panel(
                        search,
                        tokens,
                        i18n,
                        font.clone(),
                        text,
                        width >= HOST_LOG_CONTEXT_COLUMNS_MIN_WIDTH,
                        cx,
                    )
                })
            }
            Tmux => {
                let search = ime(TmuxSearch, cx);
                let terminal = has_terminal(cx, false);
                self.host_tools.update(cx, |host, cx| {
                    host.render_host_tmux_panel(
                        search,
                        width,
                        terminal,
                        tokens,
                        i18n,
                        font.clone(),
                        text,
                        cx,
                    )
                })
            }
            Docker => {
                let search = ime(DockerSearch, cx);
                let terminal = has_terminal(cx, true);
                self.host_tools.update(cx, |host, cx| {
                    host.render_host_docker_panel(
                        search,
                        terminal,
                        width,
                        tokens,
                        i18n,
                        font.clone(),
                        text,
                        cx,
                    )
                })
            }
            Container => {
                let search = ime(ContainerSearch, cx);
                self.host_tools.update(cx, |host, cx| {
                    host.render_host_container_panel(search, tokens, i18n, font.clone(), text, cx)
                })
            }
            Ports => {
                let search = ime(PortSearch, cx);
                self.host_tools.update(cx, |host, cx| {
                    host.render_host_ports_panel(
                        search,
                        width,
                        tokens,
                        i18n,
                        font.clone(),
                        text,
                        cx,
                    )
                })
            }
            Schedules => {
                let search = ime(ScheduleSearch, cx);
                self.host_tools.update(cx, |host, cx| {
                    host.render_host_schedules_panel(
                        search,
                        width,
                        tokens,
                        i18n,
                        font.clone(),
                        text,
                        cx,
                    )
                })
            }
            Filesystems => {
                let focused = self
                    .host_tools
                    .read(cx)
                    .ui
                    .input_is_focused(FilesystemSearch);
                let search = ime(FilesystemSearch, cx).into_filesystem_search(focused);
                self.host_tools.update(cx, |host, cx| {
                    host.render_filesystems_panel(
                        search,
                        width,
                        tokens,
                        i18n,
                        font.clone(),
                        text,
                        cx,
                    )
                })
            }
            Packages => {
                let search = ime(PackageSearch, cx);
                self.host_tools.update(cx, |host, cx| {
                    host.render_host_packages_panel(
                        search,
                        width,
                        tokens,
                        i18n,
                        font.clone(),
                        text,
                        cx,
                    )
                })
            }
            Redis => {
                let password = self.window.redis_password_ime(cx);
                let search = ime(RedisSearch, cx);
                self.host_tools.update(cx, |host, cx| {
                    host.render_host_redis_panel(
                        password,
                        search,
                        tokens,
                        i18n,
                        font.clone(),
                        text,
                        cx,
                    )
                })
            }
        }
    }
}

impl Render for HostToolsContextPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(frame) = self.window.panel_frame(cx) else {
            return div().into_any_element();
        };
        let tool = self.host_tools.read(cx).active_tool();
        let content = if tool.monitoring_enabled(&frame.monitoring) {
            self.render_tool(tool, &frame.render, cx)
        } else {
            render_monitoring_disabled(tool, &frame.render, cx)
        };
        div()
            .id("host-tools-context-panel")
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_hidden()
            .bg(frame.background)
            .text_size(px(frame.render.tokens.metrics.ui_text_sm))
            .text_color(rgb(frame.render.tokens.ui.text))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    // Tool bodies must remain clipped to the companion-sidebar width.
                    .overflow_hidden()
                    .child(fade_in(
                        &frame.render.tokens,
                        SharedString::from(format!("host-tools-page-{tool:?}")),
                        div()
                            .w_full()
                            .min_w_0()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .overflow_hidden()
                            .child(content),
                        MotionDuration::Micro,
                    )),
            )
            .into_any_element()
    }
}

pub fn render_host_tool_monitoring_toggle(
    tool: ContextSidebarTool,
    settings: &oxideterm_settings::HostToolsSettings,
    tokens: &ThemeTokens,
) -> Option<AnyElement> {
    // Container discovery has no persisted monitoring switch.
    if tool == ContextSidebarTool::Container {
        return None;
    }
    let enabled = tool.monitoring_enabled(settings);
    let color = if enabled {
        MONITOR_EMERALD
    } else {
        tokens.ui.text_muted
    };
    Some(
        icon_button(
            tokens,
            render_lucide_icon(LucideIcon::Power.path(), 14.0, rgb(color)),
            IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Md),
        )
        .id("host-tool-monitoring-toggle")
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            request_monitoring(tool, !enabled, window, cx);
        })
        .into_any_element(),
    )
}

fn render_monitoring_disabled(
    tool: ContextSidebarTool,
    render: &MonitorRenderContext,
    cx: &mut App,
) -> AnyElement {
    let theme = render.tokens.ui;
    let color = theme.text_muted;
    let key = format!("{tool:?}");
    div()
        .size_full()
        .p_4()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_align(gpui::TextAlign::Center)
        .text_color(rgb(color))
        .child(div().mb_2().opacity(0.3).child(render_lucide_icon(
            LucideIcon::Power.path(),
            24.0,
            rgb(color),
        )))
        .child(
            div()
                .mb_3()
                .text_size(px(render.tokens.metrics.ui_text_sm))
                .child(render.selectable_text.render_label(
                    HostToolsTextRole::PlainDocument,
                    "host-tool-monitoring-disabled",
                    &key,
                    render.i18n.t("profiler.panel.disabled"),
                    color,
                    cx,
                )),
        )
        .child(
            div()
                .px_3()
                .py_1()
                .rounded(px(render.tokens.radii.md))
                .border_1()
                .border_color(rgba((theme.border << 8) | MONITOR_BORDER_ALPHA))
                .text_size(px(render.tokens.metrics.ui_text_xs))
                .cursor_pointer()
                .hover(move |button| button.bg(rgb(theme.bg_hover)))
                .child(render.selectable_text.render_label(
                    HostToolsTextRole::NonSelectable,
                    "host-tool-monitoring-enable",
                    &key,
                    render.i18n.t("profiler.panel.enable"),
                    color,
                    cx,
                ))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    request_monitoring(tool, true, window, cx);
                }),
        )
        .into_any_element()
}

fn request_monitoring(tool: ContextSidebarTool, enabled: bool, window: &mut Window, cx: &mut App) {
    window.dispatch_action(
        Box::new(HostToolsWindowRequest::new(
            HostToolsWindowIntent::SetMonitoringEnabled { tool, enabled },
        )),
        cx,
    );
    cx.stop_propagation();
}
