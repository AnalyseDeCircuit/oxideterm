use super::*;
use gpui::{Entity, Render};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_gpui_ui::motion::{MotionDuration, fade_in};
use std::rc::Rc;

pub struct HostToolsPanelFrame {
    pub render: MonitorRenderContext,
    pub background: Rgba,
    pub group_host_tools: bool,
    pub pinned_host_tools: Vec<String>,
    pub host_tools_layout: oxideterm_settings::HostToolsLayoutState,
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
    window: Rc<dyn HostToolsPanelWindow>,
    toolbar: Entity<HostToolsToolbar>,
}

impl HostToolsContextPanelView {
    pub fn new(
        host_tools: Entity<HostToolsEntity>,
        window: Box<dyn HostToolsPanelWindow>,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&host_tools, |_, _, cx| cx.notify()).detach();
        let window: Rc<dyn HostToolsPanelWindow> = window.into();
        let services = window.clone();
        let toolbar = cx.new(|cx| {
            HostToolsToolbar::new(
                host_tools.clone(),
                move |cx| {
                    services
                        .panel_frame(cx)
                        .map(|frame| (frame.render.tokens, frame.render.i18n))
                },
                |intent, window, cx| {
                    window.dispatch_action(Box::new(HostToolsWindowRequest::new(intent)), cx)
                },
                cx,
            )
        });
        Self {
            host_tools,
            window,
            toolbar,
        }
    }

    pub fn toolbar(&self) -> Entity<HostToolsToolbar> {
        self.toolbar.clone()
    }
}
fn render_tool(
    host_tools: &Entity<HostToolsEntity>,
    window: &dyn HostToolsPanelWindow,
    tool: ContextSidebarTool,
    render: &MonitorRenderContext,
    cx: &mut App,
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
    let ime = |input, cx: &App| window.plain_text_ime(input, cx);
    let has_terminal = |cx: &App| {
        host_tools
            .read(cx)
            .selected_connection_id()
            .is_some_and(|id| window.terminal_available(id, cx))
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
            .child(host_tools.update(cx, |host, cx| host.render_host_monitor_panel(render, cx)))
            .into_any_element(),
        Gpu => host_tools.update(cx, |host, cx| {
            host.render_host_gpu_panel(tokens, i18n, text, cx)
        }),
        Processes => {
            let search = ime(ProcessSearch, cx);
            let renice = ime(ProcessRenice, cx);
            host_tools.update(cx, |host, cx| {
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
            let terminal = has_terminal(cx);
            host_tools.update(cx, |host, cx| {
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
            host_tools.update(cx, |host, cx| {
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
            let terminal = has_terminal(cx);
            host_tools.update(cx, |host, cx| {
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
        Container => {
            let search = ime(ContainerSearch, cx);
            host_tools.update(cx, |host, cx| {
                host.render_host_container_panel(search, tokens, i18n, font.clone(), text, cx)
            })
        }
        Ports => {
            let search = ime(PortSearch, cx);
            host_tools.update(cx, |host, cx| {
                host.render_host_ports_panel(search, width, tokens, i18n, font.clone(), text, cx)
            })
        }
        Schedules => {
            let search = ime(ScheduleSearch, cx);
            host_tools.update(cx, |host, cx| {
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
            let focused = host_tools.read(cx).ui.input_is_focused(FilesystemSearch);
            let search = ime(FilesystemSearch, cx).into_filesystem_search(focused);
            host_tools.update(cx, |host, cx| {
                host.render_filesystems_panel(search, width, tokens, i18n, font.clone(), text, cx)
            })
        }
        Packages => {
            let search = ime(PackageSearch, cx);
            host_tools.update(cx, |host, cx| {
                host.render_host_packages_panel(search, width, tokens, i18n, font.clone(), text, cx)
            })
        }
        Redis => {
            let password = window.redis_password_ime(cx);
            let search = ime(RedisSearch, cx);
            host_tools.update(cx, |host, cx| {
                host.render_host_redis_panel(password, search, tokens, i18n, font.clone(), text, cx)
            })
        }
    }
}

impl Render for HostToolsContextPanelView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let host = self.host_tools.read(cx);
        let connection = host.selected_connection_id_owned();
        let owner = host.selected_host_config_id();
        render_host_panel(
            &self.host_tools,
            &self.toolbar,
            window,
            self.window.as_ref(),
            move |tool, enabled, window, cx| {
                if let Some(connection_id) = connection.clone() {
                    window.dispatch_action(
                        Box::new(HostToolsWindowRequest::new(
                            HostToolsWindowIntent::UpdatePreference {
                                connection_id,
                                config_id: owner.clone(),
                                tool,
                                change: oxideterm_settings::HostToolChange::Enabled(Some(enabled)),
                            },
                        )),
                        cx,
                    );
                }
                cx.stop_propagation();
            },
            cx,
        )
    }
}
pub fn render_host_panel(
    host_tools: &Entity<HostToolsEntity>,
    toolbar: &Entity<HostToolsToolbar>,
    viewport: &Window,
    window: &dyn HostToolsPanelWindow,
    request: impl Fn(ContextSidebarTool, bool, &mut Window, &mut App) + 'static,
    cx: &mut App,
) -> AnyElement {
    let Some(frame) = window.panel_frame(cx) else {
        return div().into_any_element();
    };
    #[cfg(not(target_family = "wasm"))]
    let probe = host_tools.update(cx, |host, cx| host.render_probe_state(&frame.render, cx));
    #[cfg(target_family = "wasm")]
    let probe: Option<AnyElement> = None;
    let host = host_tools.read(cx);
    let tool = host.active_tool();
    let content = if host.selected_connection_id().is_none() {
        div().into_any_element()
    } else if let Some(probe) = probe {
        probe
    } else if tool.monitoring_enabled(&host.monitoring) {
        render_tool(host_tools, window, tool, &frame.render, cx)
    } else {
        let target = host.selected_connection_id_owned();
        let tools = host_tools.clone();
        render_monitoring_disabled(
            tool,
            &frame.render,
            move |tool, enabled, window, cx| {
                let host = tools.read(cx);
                if host.selected_connection_id() == target.as_deref()
                    && host.active_tool() == tool
                    && target.as_deref().is_some_and(|id| host.channel_ready(id))
                {
                    request(tool, enabled, window, cx);
                }
            },
            cx,
        )
    };
    // Anchor both menus to the panel, independent of the title width and page scroll.
    let menu = toolbar.update(cx, |toolbar, cx| {
        toolbar.render_connection_menu(&frame.render, viewport, cx)
    });
    let switcher_menu = toolbar.update(cx, |toolbar, cx| {
        toolbar.render_tool_switcher_menu(
            &frame.render.tokens,
            &frame.render.i18n,
            frame.group_host_tools,
            &frame.pinned_host_tools,
            &frame.host_tools_layout,
            cx,
        )
    });
    div()
        .id("host-tools-context-panel")
        .relative()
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
        .children(menu)
        .children(switcher_menu)
        .into_any_element()
}

fn render_monitoring_disabled(
    tool: ContextSidebarTool,
    render: &MonitorRenderContext,
    request: impl Fn(ContextSidebarTool, bool, &mut Window, &mut App) + 'static,
    cx: &mut App,
) -> AnyElement {
    let theme = render.tokens.ui;
    let color = theme.text_muted;
    let key = format!("{tool:?}");
    div()
        .debug_selector(|| "host-tool-disabled".into())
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
                    render.i18n.t("sidebar.host_tools_polling.tool_disabled"),
                    color,
                    cx,
                )),
        )
        .child({
            let modern = render.tokens.is_modern_shell();
            let hover_bg = if modern {
                oxideterm_gpui_ui::control_soft_hover_color(&render.tokens)
            } else {
                rgb(theme.bg_hover)
            };
            div()
                .px_3()
                .py_1()
                .rounded(px(if modern {
                    render.tokens.radii.modern_row()
                } else {
                    render.tokens.radii.md
                }))
                .border_1()
                .border_color(if modern {
                    oxideterm_gpui_ui::control_border_color(&render.tokens)
                } else {
                    rgba((theme.border << 8) | MONITOR_BORDER_ALPHA)
                })
                .when(modern, |button| {
                    button.bg(oxideterm_gpui_ui::control_soft_fill_color(&render.tokens))
                })
                .text_size(px(render.tokens.metrics.ui_text_xs))
                .cursor_pointer()
                .hover(move |button| button.bg(hover_bg))
                .child(render.selectable_text.render_label(
                    HostToolsTextRole::NonSelectable,
                    "host-tool-monitoring-enable",
                    &key,
                    render.i18n.t("sidebar.host_tools_polling.enable_tool"),
                    if modern { theme.text } else { color },
                    cx,
                ))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    request(tool, true, window, cx);
                })
        })
        .into_any_element()
}
