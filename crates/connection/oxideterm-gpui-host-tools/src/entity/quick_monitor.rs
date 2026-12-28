use super::*;
use crate::{notice::i18n_replace, toolbar::interval_label};
use gpui::{Entity, FocusHandle, Render, RenderOnce, ScrollHandle};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions, icon_button},
    icons::LucideIcon,
    tooltip::tooltip_view,
};
use oxideterm_settings::{HostToolId, HostToolsSettings};
use std::rc::Rc;

mod menu;
mod sampling;
mod summary;

impl HostToolsEntity {
    pub fn shows_quick_monitor_entry(&self, id: &str) -> bool {
        self.desktop_registry()
            .and_then(|registry| registry.get(id))
            .is_some_and(|handle| !handle.requires_dedicated_consumers())
    }

    pub fn quick_monitor_owns_keyboard(&self, window: &Window) -> bool {
        matches!(&self.backend, HostBackend::Desktop(desktop)
            if desktop.quick_monitor_focus.as_ref().and_then(gpui::WeakFocusHandle::upgrade)
                .is_some_and(|focus| focus.is_focused(window)))
    }

    fn terminal_preferences(
        &self,
        node: &NodeId,
        id: &str,
    ) -> Option<(Option<String>, oxideterm_settings::HostToolOverrides)> {
        let HostBackend::Desktop(desktop) = &self.backend else {
            return None;
        };
        desktop
            .router_for_node(node, id)?
            .runtime_store()
            .host_tool_preferences(node)
    }

    pub fn select_terminal_monitor(
        &mut self,
        node: &NodeId,
        id: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.shows_quick_monitor_entry(id) || self.terminal_preferences(node, id).is_none() {
            return false;
        }
        // Set both targets before mounting. Restoring the last page first would
        // issue its initial read against an unrelated host or tool.
        self.select_host(id.to_owned(), Some(node), cx);
        self.close_selector(true, cx);
        self.select_sidebar_tool(ContextSidebarTool::Monitor, cx);
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum QuickMonitorAction {
    Enabled(Option<bool>),
    Interval(Option<u64>),
    Open,
}

#[derive(IntoElement)]
pub struct QuickMonitorBar {
    pub host: Entity<HostToolsEntity>,
    pub node: NodeId,
    pub connection_id: String,
    pub runtime: HostToolsRuntime,
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub defaults: HostToolsSettings,
    pub latency: Option<oxideterm_ssh::SshLatencySnapshot>,
    pub target_label: String,
    pub dispatch: Box<dyn Fn(Option<&str>, QuickMonitorAction, &mut App)>,
}

struct QuickMonitor {
    frame: Rc<QuickMonitorBar>,
    _subscriptions: [gpui::Subscription; 3],
    _delivery: Task<()>,
    samples: sampling::Samples,
    last_summary: Option<(Option<Arc<ResourceMetrics>>, ProfilerState)>,
    updates: tokio::sync::mpsc::Sender<()>,
    menu: Option<menu::Menu>,
    profile: Option<String>,
}

impl RenderOnce for QuickMonitorBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let frame = Rc::new(self);
        // Only the holder is keyed to the parent. Sample notifications repaint the child.
        let holder = window.use_state(cx, |window, cx| {
            cx.new(|cx| QuickMonitor::new(frame.clone(), window, cx))
        });
        let view = holder.read(cx).clone();
        view.update(cx, |view, cx| {
            if view.frame.node != frame.node || view.frame.connection_id != frame.connection_id {
                view.close_menu(window, cx);
                view.samples.pause();
                view.last_summary = None;
            }
            view.frame = frame;
        });
        view
    }
}

impl QuickMonitor {
    fn probe_status(&self, host: &HostToolsEntity) -> (&'static str, bool) {
        let id = &self.frame.connection_id;
        let handle = host
            .desktop_registry()
            .and_then(|registry| registry.get(id));
        HostToolsEntity::probe_reason(host.tool_channel_state(id), handle.as_ref())
    }

    fn new(frame: Rc<QuickMonitorBar>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (updates, mut rx) = tokio::sync::mpsc::channel(1);
        // The mounted bar owns delivery and all observers, including while disabled.
        let delivery = cx.spawn(async move |weak, cx| {
            while rx.recv().await.is_some() {
                if weak.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        });
        let host = cx.observe(&frame.host, |_, _, cx| cx.notify());
        let visibility = cx.observe_window_visibility(window, |this, visibility, window, cx| {
            if !visibility.is_visible() || window.is_minimized() {
                this.samples.pause();
                this.close_menu(window, cx);
            }
            cx.notify();
        });
        let activation = cx.observe_window_activation(window, |_, _, cx| cx.notify());
        Self {
            frame,
            _subscriptions: [host, visibility, activation],
            _delivery: delivery,
            samples: Default::default(),
            last_summary: None,
            updates,
            menu: None,
            profile: None,
        }
    }

    fn dispatch(
        &mut self,
        action: QuickMonitorAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(window, cx);
        let frame = &self.frame;
        if frame.host.read(cx).channel_ready(&frame.connection_id) {
            (frame.dispatch)(self.profile.as_deref(), action, cx);
        }
    }
}

impl Render for QuickMonitor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self
            .menu
            .as_ref()
            .is_some_and(|menu| !menu.focus.is_focused(window))
        {
            self.menu = None;
        }
        let frame = self.frame.clone();
        let id = &frame.connection_id;
        let Some((profile, preferences)) =
            frame.host.read(cx).terminal_preferences(&frame.node, id)
        else {
            self.close_menu(window, cx);
            self.samples.pause();
            return div();
        };
        let ready = frame.host.read(cx).channel_ready(id);
        if self.profile != profile || (!ready && self.menu.is_some()) {
            self.close_menu(window, cx);
            self.profile = profile;
        }
        let host = frame.host.read(cx);
        let enabled = ready
            && preferences
                .get(HostToolId::QuickMonitor)
                .enabled
                .unwrap_or(frame.defaults.quick_monitor_enabled);
        let interval = preferences
            .get(HostToolId::Monitor)
            .interval_secs
            .unwrap_or(frame.defaults.monitor_sampling_interval_secs);
        let tokens = frame.tokens;
        let i18n = &frame.i18n;
        let mut row = div().flex().flex_initial().min_w_0().items_center();
        let show_summary = enabled && window.is_visible() && !window.is_minimized();
        if show_summary {
            let (sample, state) = self.samples.current(
                host,
                id,
                interval,
                &frame.runtime,
                &self.updates,
                window.is_window_active(),
            );
            self.last_summary = Some((sample, state));
        } else {
            self.samples.pause();
        }
        let summary_content = self.last_summary.as_ref().map(|(sample, state)| {
            div()
                .pr(px(4.))
                .flex()
                .items_center()
                .child(self.summary(sample.as_deref(), *state, cx))
                .into_any_element()
        });
        row = row.child(div().flex_initial().min_w_0().overflow_hidden().child(
            oxideterm_gpui_ui::motion::inline_presence(
                &tokens,
                SharedString::from(format!("terminal-quick-monitor-presence-{}", frame.node.0)),
                show_summary,
                summary_content,
            ),
        ));
        let label = i18n.t(HostToolId::QuickMonitor.panel_label_key());
        let title = if ready {
            let state = i18n.t(if enabled {
                "common.enabled"
            } else {
                "common.disabled"
            });
            format!("{label} · {state} · {}", interval_label(i18n, interval))
        } else {
            let (reason, _) = self.probe_status(host);
            format!("{label} · {}", i18n.t(reason))
        };
        let color = if enabled {
            tokens.ui.accent
        } else {
            tokens.ui.text_muted
        };
        let modern = tokens.is_modern_shell();
        let expanded = self.menu.is_some();
        let button = icon_button(
            &tokens,
            svg()
                .path(LucideIcon::Activity.path())
                .size(px(14.))
                .text_color(rgb(color))
                .into_any_element(),
            IconButtonOptions {
                disabled: !ready,
                background: Some(if enabled {
                    rgba((tokens.ui.accent << 8) | 0x26)
                } else {
                    rgba(0)
                }),
                hover_background: Some(if modern {
                    oxideterm_gpui_ui::control_soft_hover_color(&tokens)
                } else {
                    rgb(tokens.ui.bg_hover)
                }),
                ..IconButtonOptions::opaque_toolbar(24., ButtonRadius::Md)
            },
        )
        .id("terminal-quick-monitor")
        .debug_selector(|| "terminal-quick-monitor".into())
        .role(gpui::Role::Button)
        .aria_label(title.clone())
        .flex_none()
        .tooltip(move |_, cx| tooltip_view(tokens, title.clone(), None, cx))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, window, cx| {
                if ready {
                    this.dispatch(QuickMonitorAction::Enabled(Some(!enabled)), window, cx);
                }
                cx.stop_propagation();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, _, window, cx| {
                // Outside capture already dismissed the menu on this press.
                if ready && !expanded {
                    this.open_menu(window, cx);
                }
                cx.stop_propagation();
            }),
        );
        let mut slot = div().relative().flex_none().child(button);
        if let Some(menu) = &self.menu {
            slot = slot.child(self.popup(menu, &preferences, window, cx));
        }
        row.child(slot)
    }
}

#[cfg(test)]
#[gpui::test]
fn quick_monitor_blocks_edits_when_detection_is_disabled(cx: &mut gpui::TestAppContext) {
    use oxideterm_ssh::{ConnectionConsumer, ConnectionState, SshConfig};
    let registry = SshConnectionRegistry::default();
    let router = NodeRouter::new(registry.clone());
    let node = NodeId::new("disabled");
    let config = SshConfig {
        disable_remote_env_detection: true,
        ..Default::default()
    };
    let handle = registry.acquire(
        config.clone(),
        ConnectionConsumer::NodeRouter(node.0.clone()),
    );
    let id = handle.connection_id();
    registry.mark_state(id, ConnectionState::Active).unwrap();
    router.upsert_node(node.clone(), config);
    router.bind_connection(&node, id).unwrap();
    let (tx, rx) = tokio::sync::mpsc::channel(1);
    let host = cx.new(|cx| {
        let mut host = HostToolsEntity::new(tx, rx, registry, cx);
        host.set_ssh_consumer_context(router, Arc::new(crate::entity::tests::NoPrompts));
        host
    });
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let (_, window) = cx.add_window_view(|w, cx| {
        QuickMonitor::new(
            Rc::new(QuickMonitorBar {
                host,
                node,
                connection_id: id.into(),
                runtime: runtime.handle().clone(),
                tokens: oxideterm_theme::default_tokens(),
                i18n: I18n::default(),
                mono_font: "monospace".into(),
                defaults: Default::default(),
                latency: None,
                target_label: String::new(),
                dispatch: Box::new(|_, _, _| panic!("disabled controls must not submit changes")),
            }),
            w,
            cx,
        )
    });
    window.update(|w, cx| w.draw(cx).clear(cx));
    let pos = window
        .debug_bounds("terminal-quick-monitor")
        .unwrap()
        .center();
    window.simulate_click(pos, Default::default());
    window.simulate_mouse_down(pos, MouseButton::Right, Default::default());
    assert!(window.debug_bounds("terminal-quick-monitor-menu").is_none());
}
