use super::helpers::{WelcomeRecentTarget, effective_shortcut_label, welcome_recent_connections};
use super::*;
use oxideterm_gpui_shell::tabs::{
    geometry::{TabStripItemKind, TabStripState},
    strip::{TabStripFrame, TabStripPlacement, TabVisual},
};
use oxideterm_gpui_shell::welcome::{
    BrandIcon, RECENT_CONNECTION_LIMIT, RecentConnection, TerminalLaunch, WELCOME_BRAND_BADGE_SIZE,
    WelcomeActions, WelcomeHost, WelcomePage,
};

use gpui::StatefulInteractiveElement;

const TAB_RECONNECT_PHASES: [ReconnectPhase; 8] = [
    ReconnectPhase::Snapshot,
    ReconnectPhase::GracePeriod,
    ReconnectPhase::SshConnect,
    ReconnectPhase::AwaitTerminal,
    ReconnectPhase::RestoreForwards,
    ReconnectPhase::ResumeTransfers,
    ReconnectPhase::RestoreIde,
    ReconnectPhase::Verify,
];

fn tab_reconnect_phase_text(job: &ReconnectProgress) -> String {
    let label = reconnect_phase_label(&job.status);
    if job.attempt > 1 {
        format!("{label} {}/{}", job.attempt, job.max_attempts)
    } else {
        label.to_string()
    }
}

#[derive(Clone, Copy)]
pub(crate) enum WelcomeToolAction {
    NewConnection,
    LocalTerminal,
    ImportConnections,
    SessionManager,
    CloudSync,
}

fn tab_kind_icon(
    workspace: &WorkspaceApp,
    kind: &TabKind,
    cx: &Context<WorkspaceApp>,
) -> LucideIcon {
    match kind {
        TabKind::Plugin { plugin_id, tab_id } => workspace
            .plugin_entity
            .read(cx)
            .registry()
            .contributions()
            .tab_contribution(plugin_id, tab_id)
            .map(|contribution| LucideIcon::from_plugin_name(&contribution.definition.icon))
            .unwrap_or(LucideIcon::Puzzle),
        _ => oxideterm_gpui_shell::chrome::tab_icon(kind),
    }
}

impl WorkspaceApp {
    fn render_tab_bar_icon(
        &self,
        kind: &TabKind,
        icon_color: Rgba,
        cx: &Context<Self>,
    ) -> AnyElement {
        let size = self.tokens.metrics.tab_icon_size;
        if *kind == TabKind::Onboarding {
            let icon_source = crate::app_icon::app_icon_trimmed_source_sized(
                self.settings_store.settings().appearance.app_icon,
                size,
            );
            let radius = (size * 0.22).round().max(2.5);
            return div()
                .size(px(size))
                .relative()
                .flex_none()
                .rounded(px(radius))
                .overflow_hidden()
                .child(
                    gpui::img(icon_source)
                        .size(px(size))
                        .object_fit(ObjectFit::Contain),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(radius))
                        .border_1()
                        .border_color(rgba((self.tokens.ui.border << 8) | 0x66)),
                )
                .into_any_element();
        }
        Self::render_lucide_icon(tab_kind_icon(self, kind, cx), size, icon_color)
    }

    pub(super) fn tab_reconnect_controls_width(
        &self,
        state: &TabStripState,
        job: &ReconnectProgress,
        window: &Window,
    ) -> f32 {
        let phases_width =
            TAB_RECONNECT_PHASES.len() as f32 * 4.0 + (TAB_RECONNECT_PHASES.len() - 1) as f32 * 2.0;
        12.0 + phases_width
            + state.text_width(
                &tab_reconnect_phase_text(job),
                self.tokens.metrics.ui_text_2xs,
                settings_ui_font_family(&self.settings_store.settings().appearance.ui_font_family),
                window,
            )
            + self.tokens.metrics.tab_close_button_size
            + 3.0 * 4.0
    }

    fn render_skip_future_ssh_close_confirmations(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .w_full()
            .flex()
            .justify_center()
            .child(
                checkbox(
                    &self.tokens,
                    "skip-ssh-close-confirmation",
                    self.i18n.t("common.actions.do_not_ask_again"),
                    self.skip_future_ssh_close_confirmations,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.toggle_skip_future_ssh_close_confirmations(cx);
                        cx.stop_propagation();
                    }),
                ),
            )
            .into_any_element()
    }

    pub(in crate::workspace) fn tab_strip_frame(
        &mut self,
        right: bool,
        state: &TabStripState,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> TabStripFrame {
        let active = self.tab_host.read(cx).group_selection(right);
        let theme = self.tokens.ui;
        let host = self.tab_host.read(cx);
        let bells = host.bell_highlighted_tab_ids();
        let unread = host.unread_terminal_output_tab_ids();
        let locked = self.onboarding_disclaimer_locked();
        let mut visuals = Vec::new();
        let mut returning = None;
        let layout = self.measure_strip_with(right, state, window, cx, |measured| {
            let tab = measured.tab;
            let mut tooltip = self.tab_tooltip_title(tab, &measured.title);
            let progress = measured.activity.and_then(|activity| {
                tooltip.push('\n');
                tooltip.push_str(&oxideterm_gpui_terminal::activity::details(
                    activity, &self.i18n,
                ));
                oxideterm_gpui_terminal::activity::progress(activity, &self.tokens)
            });
            let bell = bells.contains(&tab.id);
            let unread = unread.contains(&tab.id);
            let color = if measured.returning {
                rgba((theme.accent << 8) | 0xcc)
            } else {
                TabVisual::color(&self.tokens, Some(tab.id) == active, bell, unread)
            };
            let icon = self.render_tab_bar_icon(&tab.kind, color, cx);
            let onboarding = tab.kind == TabKind::Onboarding;
            let status = measured
                .reconnect
                .map(|(node, job)| self.render_tab_reconnect_indicator(&job, node, cx));
            let visual = TabVisual {
                progress,
                activity: measured.activity_badge,
                title: measured.title,
                tooltip: Some(tooltip),
                icon,
                status,
                env_color: self.tab_host.read(cx).tab_color(tab.id),
                bell,
                unread,
                closeable: !onboarding || !locked,
                draggable: !locked && !onboarding,
                detachable: !onboarding,
            };
            if measured.returning {
                returning = Some(visual);
            } else {
                visuals.push(visual);
            }
        });
        // Layout preserves live tab order and inserts animation slots between them.
        for (slot, item) in layout.items.iter().enumerate() {
            let visual = match item.kind {
                TabStripItemKind::Live => continue,
                TabStripItemKind::Returning => returning.take().expect("measured returning tab"),
                TabStripItemKind::Exiting(index) => {
                    let exit = &state.exiting_tabs[index];
                    TabVisual {
                        progress: None,
                        activity: None,
                        title: exit.title.clone(),
                        tooltip: None,
                        icon: self.render_tab_bar_icon(
                            &exit.kind,
                            TabVisual::color(&self.tokens, exit.was_active, false, false),
                            cx,
                        ),
                        status: None,
                        env_color: None,
                        bell: false,
                        unread: false,
                        closeable: false,
                        draggable: false,
                        detachable: false,
                    }
                }
            };
            visuals.insert(slot, visual);
        }
        let zen = !right && self.settings_store.settings().sidebar_ui.zen_mode;
        let quick_actions = zen.then(|| {
            let label = self.i18n.t("zen_mode.exit");
            let shortcut = effective_shortcut_label(
                "app.zenMode",
                &self.settings_store.settings().keybindings.overrides,
            );
            let tokens = self.tokens;
            let workspace = cx.entity().downgrade();
            let icon_size = if tokens.is_modern_shell() {
                16.0
            } else {
                tokens.metrics.sidebar_action_icon_size
            };
            div()
                .flex_none()
                .w(px(self.zen_exit_tabbar_width()))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .child(
                    oxideterm_gpui_ui::button::icon_button(
                        &tokens,
                        Self::render_lucide_icon(LucideIcon::Eye, icon_size, rgb(theme.text_muted)),
                        oxideterm_gpui_ui::IconButtonOptions {
                            radius: oxideterm_gpui_ui::button::ButtonRadius::Md,
                            hover_background: Some(rgb(theme.bg_hover)),
                            idle_opacity: 1.0,
                            ..oxideterm_gpui_ui::IconButtonOptions::compact(
                                tokens.metrics.activity_icon_size,
                            )
                        },
                    )
                    .id("zen-exit-tabbar-button")
                    .debug_selector(|| "zen-exit-tabbar-button".into())
                    .flex_none()
                    .role(gpui::Role::Button)
                    .aria_label(label.clone())
                    .on_a11y_action(gpui::AccessibleAction::Click, move |_, _, cx| {
                        let _ = workspace.update(cx, |this, cx| this.toggle_zen_mode(cx));
                    })
                    .tooltip(move |_, cx| {
                        oxideterm_gpui_ui::tooltip::tooltip_view(
                            tokens,
                            label.clone(),
                            shortcut.clone(),
                            cx,
                        )
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_zen_mode(cx))),
                )
                .into_any_element()
        });
        let translucent = self.window_background_preferences().is_some()
            || oxideterm_gpui_ui::in_app_frosted_glass_enabled()
            || self.native_vibrancy_active();
        let zen_mode = self.settings_store.settings().sidebar_ui.zen_mode;
        let titlebar_visible = self.window_titlebar_visible(window);
        let placement = if !right
            && self.tokens.is_modern_shell()
            && !zen_mode
            && titlebar_visible
            && !self.two_groups_visible(cx)
        {
            TabStripPlacement::Titlebar
        } else if zen_mode || !titlebar_visible {
            TabStripPlacement::WindowChrome
        } else {
            TabStripPlacement::Sheet
        };
        TabStripFrame {
            tokens: self.tokens,
            layout,
            visuals,
            active,
            supports_detach: true,
            background: self.workspace_chrome_background(theme.shell_bg()),
            divider: self.workspace_chrome_divider(),
            active_background: self.workspace_tab_background(true),
            idle_background: self.workspace_tab_background(false),
            translucent,
            placement,
            leading_margin: 0.,
            filler: Some(
                self.render_window_drag_region("workspace-tabbar-drag-region", cx)
                    .on_mouse_down(MouseButton::Right, Self::chrome_menu_listener(cx))
                    .into_any_element(),
            ),
            quick_actions,
            quick_actions_width: if right {
                0.
            } else {
                self.zen_exit_tabbar_width()
            },
        }
    }
    fn workspace_tab_background(&self, active: bool) -> Rgba {
        if !active
            && (self.window_background_preferences().is_some()
                || oxideterm_gpui_ui::in_app_frosted_glass_enabled())
        {
            // The strip owns the idle fill; only the selected tab adds a surface.
            rgba(0x00000000)
        } else {
            self.workspace_chrome_background(if active {
                self.tokens.ui.shell_active_tab_bg()
            } else {
                self.tokens.ui.shell_bg()
            })
        }
    }

    pub(in crate::workspace) fn render_node_disconnect_confirm_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(snapshot) = self.overlay.read(cx).confirm_snapshot() else {
            return div().into_any_element();
        };
        let WorkspaceOverlayConfirmKind::NodeDisconnect { display_name, .. } = &snapshot.kind
        else {
            return div().into_any_element();
        };
        let title = self
            .i18n
            .t("common.confirm.disconnect_node")
            .replace("{{name}}", display_name);
        oxideterm_gpui_ui::confirm::confirm_dialog_with_focus_motion(
            &self.tokens,
            "node-disconnect-confirm-motion",
            snapshot.phase,
            ConfirmDialogView {
                variant: ConfirmDialogVariant::Danger,
                title: div().child(title).into_any_element(),
                description: Some(self.render_skip_future_ssh_close_confirmations(cx)),
                cancel_label: div()
                    .child(self.i18n.t("common.actions.cancel"))
                    .into_any_element(),
                confirm_label: div()
                    .child(self.i18n.t("common.actions.confirm"))
                    .into_any_element(),
            },
            snapshot.focused_action,
            cx.listener(|this, _event, _window, cx| {
                this.cancel_node_disconnect_confirm(cx);
                cx.stop_propagation();
            }),
            cx.listener(|this, _event, window, cx| {
                this.confirm_node_disconnect_confirm(window, cx);
                cx.stop_propagation();
            }),
        )
    }

    pub(in crate::workspace) fn render_tab_close_confirm_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(snapshot) = self.tab_host.read(cx).close_confirm_snapshot() else {
            return div().into_any_element();
        };
        let exit_intent = if snapshot.confirm == TabCloseConfirm::ApplicationQuit {
            super::history_quit::active_exit_intent(cx)
        } else {
            super::history_quit::ExitIntent::Quit
        };
        let (variant, title_key, description_text, confirm_key) = match &snapshot.confirm {
            TabCloseConfirm::ApplicationQuit => match exit_intent {
                super::history_quit::ExitIntent::Install => (
                    ConfirmDialogVariant::Default,
                    "menu.install_update_title",
                    self.i18n.t("menu.confirm_install_update"),
                    "menu.install_update_confirm",
                ),
                super::history_quit::ExitIntent::Restart => (
                    ConfirmDialogVariant::Default,
                    "menu.restart_title",
                    self.i18n.t("menu.confirm_restart"),
                    "menu.restart_confirm",
                ),
                super::history_quit::ExitIntent::Quit => (
                    ConfirmDialogVariant::Danger,
                    "menu.quit",
                    self.i18n.t("menu.confirm_quit"),
                    "common.actions.confirm",
                ),
            },
            TabCloseConfirm::Single { .. }
            | TabCloseConfirm::SshPanes { .. }
            | TabCloseConfirm::SshPane { .. } => (
                ConfirmDialogVariant::Danger,
                "tabbar.confirm_close_terminal_title",
                self.i18n.t("tabbar.confirm_close_terminal_desc"),
                "common.actions.confirm",
            ),
            TabCloseConfirm::LocalChildPane { .. }
            | TabCloseConfirm::LocalChildPanes { .. }
            | TabCloseConfirm::LocalChildProcess { .. }
            | TabCloseConfirm::LocalChildProcessBatch { .. } => (
                ConfirmDialogVariant::Danger,
                "tabbar.child_process_warning",
                String::new(),
                "common.actions.confirm",
            ),
            TabCloseConfirm::Other { tab_ids } => (
                ConfirmDialogVariant::Danger,
                "tabbar.confirm_close_other_title",
                self.i18n
                    .t_count("tabbar.confirm_close_other_desc", tab_ids.len() as u64),
                "common.actions.confirm",
            ),
        };
        let is_ssh_confirmation = matches!(
            &snapshot.confirm,
            TabCloseConfirm::Single { .. }
                | TabCloseConfirm::SshPanes { .. }
                | TabCloseConfirm::SshPane { .. }
                | TabCloseConfirm::Other { .. }
        );
        let is_application_quit = snapshot.confirm == TabCloseConfirm::ApplicationQuit;
        let install_version_span = (is_application_quit
            && exit_intent == super::history_quit::ExitIntent::Install)
            .then(|| {
                self.settings_workspace
                    .read(cx)
                    .native_update_package_description()
            })
            .flatten();
        let restore_note = is_application_quit
            .then(|| {
                match self
                    .settings_store
                    .settings()
                    .general
                    .startup_workspace_restore
                {
                    oxideterm_settings::StartupWorkspaceRestoreMode::Off => None,
                    oxideterm_settings::StartupWorkspaceRestoreMode::LayoutOnly => {
                        Some(self.i18n.t("menu.confirm_quit_restore_layout"))
                    }
                    oxideterm_settings::StartupWorkspaceRestoreMode::RestoreAndReconnect => {
                        Some(self.i18n.t("menu.confirm_quit_restore_reconnect"))
                    }
                }
            })
            .flatten();
        let description = if is_ssh_confirmation {
            Some(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_3()
                    .when(!description_text.is_empty(), |body| {
                        body.child(description_text)
                    })
                    .child(self.render_skip_future_ssh_close_confirmations(cx))
                    .into_any_element(),
            )
        } else if install_version_span.is_some() || restore_note.is_some() {
            let ui = self.tokens.ui;
            Some(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .when_some(install_version_span, |body, version_span| {
                        body.child(
                            div()
                                .px(px(8.0))
                                .py(px(2.0))
                                .rounded_full()
                                .bg(oxideterm_gpui_ui::surface::color_with_alpha(
                                    ui.accent,
                                    if ui.is_light() { 0x18 } else { 0x24 },
                                ))
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .font_family(self.tokens.metrics.markdown_code_font_family)
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(rgb(ui.accent))
                                .child(version_span),
                        )
                    })
                    .when(!description_text.is_empty(), |body| {
                        body.child(description_text)
                    })
                    .when_some(restore_note, |body, note| {
                        body.child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(ui.text_muted))
                                .child(note),
                        )
                    })
                    .into_any_element(),
            )
        } else {
            (!description_text.is_empty()).then(|| div().child(description_text).into_any_element())
        };
        oxideterm_gpui_ui::confirm::confirm_dialog_with_focus_motion(
            &self.tokens,
            "tab-close-confirm-motion",
            snapshot.phase,
            ConfirmDialogView {
                variant,
                title: div().child(self.i18n.t(title_key)).into_any_element(),
                description,
                cancel_label: div()
                    .child(self.i18n.t("common.actions.cancel"))
                    .into_any_element(),
                confirm_label: div().child(self.i18n.t(confirm_key)).into_any_element(),
            },
            snapshot.focused_action,
            cx.listener(|this, _event, _window, cx| {
                this.cancel_tab_close_confirm(cx);
                cx.stop_propagation();
            }),
            cx.listener(|this, _event, window, cx| {
                this.confirm_tab_close_confirm(window, cx);
                cx.stop_propagation();
            }),
        )
    }

    pub(super) fn reconnect_node_id_for_tab(&self, tab: &Tab, cx: &App) -> Option<NodeId> {
        match tab.kind {
            TabKind::SshTerminal | TabKind::LocalTerminal => {
                if let Some(active_pane_id) = tab.active_pane_id
                    && let Some(session_id) = tab
                        .root_pane
                        .as_ref()
                        .and_then(|root| root.session_id_for_pane(active_pane_id))
                    && let Some(node_id) = self
                        .workspace_runtime
                        .read(cx)
                        .ssh_terminal_node_id(session_id)
                {
                    return Some(node_id);
                }
                let root = tab.root_pane.as_ref()?;
                let runtime = self.workspace_runtime.read(cx);
                let mut first = None;
                let mut reconnecting = None;
                root.visit_leaves(&mut |_, session| {
                    if let Some(session) = session
                        && reconnecting.is_none()
                    {
                        first.get_or_insert(session);
                        reconnecting = runtime
                            .ssh_terminal_node_id(session)
                            .filter(|id| self.has_active_reconnect_job(id, cx));
                    }
                });
                reconnecting.or_else(|| runtime.ssh_terminal_node_id(first?))
            }
            TabKind::Sftp => self
                .sftp_tab_nodes
                .get(&tab.id)
                .cloned()
                .filter(|node_id| self.has_active_reconnect_job(node_id, cx)),
            TabKind::Forwards => self
                .forwarding
                .read(cx)
                .node_for_tab(tab.id)
                .filter(|node_id| self.has_active_reconnect_job(node_id, cx)),
            TabKind::Ide => self
                .ide_workspace
                .read(cx)
                .node_for_tab(tab.id)
                .cloned()
                .filter(|node_id| self.has_active_reconnect_job(node_id, cx)),
            _ => None,
        }
    }

    fn render_tab_reconnect_indicator(
        &self,
        job: &ReconnectProgress,
        node_id: NodeId,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let phase_text = tab_reconnect_phase_text(job);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.0))
            .text_size(px(self.tokens.metrics.ui_text_2xs))
            .text_color(rgb(theme.warning))
            .child(oxideterm_gpui_ui::motion::animated_spinner(
                &self.tokens,
                (
                    gpui::ElementId::from("tab-reconnect-spinner"),
                    node_id.0.clone(),
                ),
                gpui::svg()
                    .path(LucideIcon::RefreshCw.path())
                    .size(px(12.0))
                    .text_color(rgb(theme.warning)),
            ))
            .child(self.render_reconnect_phase_strip(job))
            .child(div().whitespace_nowrap().child(phase_text))
            .child(
                div()
                    .id((
                        gpui::ElementId::from("tabbar-cancel-reconnect"),
                        node_id.0.clone(),
                    ))
                    .size(px(self.tokens.metrics.tab_close_button_size))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(self.tokens.radii.sm))
                    .cursor_pointer()
                    .hover(move |button| button.bg(rgb(theme.bg_hover)))
                    .child(Self::render_lucide_icon(
                        LucideIcon::X,
                        self.tokens.metrics.tab_close_icon_size,
                        rgb(theme.warning),
                    ))
                    .on_mouse_move(cx.listener({
                        let label = self.i18n.t("sessions.tree.actions.cancel_reconnect");
                        move |this, event: &MouseMoveEvent, _window, cx| {
                            this.queue_workspace_tooltip(
                                "tabbar-cancel-reconnect",
                                label.clone(),
                                f32::from(event.position.x) + 12.0,
                                f32::from(event.position.y) + 16.0,
                                cx,
                            );
                        }
                    }))
                    .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                        if !*hovered {
                            // The reconnect tooltip is mounted at the workspace
                            // root, so the tab button owns the explicit leave
                            // clear just like a browser TooltipTrigger.
                            this.clear_workspace_tooltip("tabbar-cancel-reconnect", cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.cancel_reconnect_for_node(&node_id, cx);
                            cx.stop_propagation();
                        }),
                    ),
            )
            .into_any_element()
    }

    fn render_reconnect_phase_strip(&self, job: &ReconnectProgress) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(2.0))
            .children(TAB_RECONNECT_PHASES.into_iter().map(|phase| {
                let result = job
                    .phase_history
                    .iter()
                    .rev()
                    .find(|event| event.phase == phase)
                    .map(|event| event.result);
                let color = match result {
                    Some(PhaseResult::Ok) => self.tokens.ui.success,
                    Some(PhaseResult::Failed) => self.tokens.ui.error,
                    Some(PhaseResult::Skipped) => self.tokens.ui.text_muted,
                    Some(PhaseResult::Running) => self.tokens.ui.warning,
                    None => self.tokens.ui.border,
                };
                div()
                    .size(px(4.0))
                    .rounded_full()
                    .bg(rgb(color))
                    .into_any_element()
            }))
            .into_any_element()
    }

    pub(in crate::workspace) fn render_empty_workspace(
        &self,
        available_width: f32,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_background = has_background
            || self.native_vibrancy_active()
            || (cfg!(target_os = "macos") && oxideterm_gpui_ui::in_app_frosted_glass_enabled());
        let settings = self.settings_store.settings();
        let recent = welcome_recent_connections(&self.connection_store, RECENT_CONNECTION_LIMIT);
        let saved_count = self.connection_store.connections().len()
            + self.connection_store.serial_profiles().len()
            + self.connection_store.telnet_profiles().len()
            + self.connection_store.mosh_profiles().len()
            + self.connection_store.et_profiles().len()
            + self.connection_store.remote_desktop_profiles().len();

        let icon = crate::app_icon::app_icon_trimmed_source_sized(
            settings.appearance.app_icon,
            WELCOME_BRAND_BADGE_SIZE,
        );
        WelcomePage {
            host: self,
            tokens: &self.tokens,
            i18n: &self.i18n,
            ui_font: Some(&settings.appearance.ui_font_family),
            mono_font: settings_mono_font_family(settings),
            privacy_mode: self.privacy_mode,
            saved_count,
            actions: WelcomeActions {
                new_connection: Some(WelcomeToolAction::NewConnection),
                terminal: Some(TerminalLaunch::Local(WelcomeToolAction::LocalTerminal)),
                import: Some((
                    WelcomeToolAction::ImportConnections,
                    "layout.empty.import_connections_hint",
                )),
                session_manager: Some(WelcomeToolAction::SessionManager),
                cloud_sync: Some((WelcomeToolAction::CloudSync, "layout.empty.cloud_sync_hint")),
                bluetooth: None,
            },
        }
        .render(
            available_width,
            has_background,
            BrandIcon::Trimmed(icon),
            recent.into_iter().map(|row| RecentConnection {
                target: row.target,
                name: row.name,
                subtitle: row.subtitle,
                kind: row.kind,
                element_id: None,
            }),
            cx,
        )
    }

    pub(in crate::workspace) fn welcome_main_content_width(&self, window: &Window, _: &App) -> f32 {
        let available_width = f32::from(window.viewport_size().width)
            - self.rails.left.occupied_width(&self.tokens)
            - self.rails.right.occupied_width(&self.tokens);
        available_width.max(self.tokens.metrics.min_main_width)
    }
}

impl WelcomeHost for WorkspaceApp {
    type Action = WelcomeToolAction;
    type Target = WelcomeRecentTarget;

    fn welcome_shortcut(&self, id: &str, _: &App) -> Option<String> {
        effective_shortcut_label(id, &self.settings_store.settings().keybindings.overrides)
    }

    fn open_welcome_recent_target(
        &mut self,
        target: &WelcomeRecentTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            WelcomeRecentTarget::Ssh(id) => self.open_saved_connection(id, window, cx),
            WelcomeRecentTarget::Serial(id) => self.open_saved_serial_profile(id, window, cx),
            WelcomeRecentTarget::Telnet(id) => self.open_saved_telnet_profile(id, window, cx),
            WelcomeRecentTarget::Mosh(id) => self.open_saved_mosh_profile(id, window, cx),
            WelcomeRecentTarget::Et(id) => self.open_saved_et_profile(id, window, cx),
            WelcomeRecentTarget::RemoteDesktop(id) => {
                self.open_saved_remote_desktop_profile(id, window, cx)
            }
        }
    }

    fn run_welcome_action(
        &mut self,
        action: WelcomeToolAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            WelcomeToolAction::NewConnection => self.open_new_connection_form(window, cx),
            WelcomeToolAction::LocalTerminal => {
                let _ = self.create_local_terminal_tab(window, cx);
            }
            WelcomeToolAction::ImportConnections => {
                self.open_connection_importers_settings(window, cx)
            }
            WelcomeToolAction::SessionManager => self.open_session_manager_tab(window, cx),
            WelcomeToolAction::CloudSync => self.open_cloud_sync_tab(window, cx),
        }
    }

    fn bind_welcome_action(
        &self,
        element: gpui::Div,
        title_key: &str,
        description: String,
        action: WelcomeToolAction,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tooltip_id = format!("welcome-action-{title_key}");
        element
            .id(tooltip_id.clone())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener({
                    let tooltip_id = tooltip_id.clone();
                    move |this, _event, window, cx| {
                        this.clear_workspace_tooltip(&tooltip_id, cx);
                        this.run_welcome_action(action, window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_move(cx.listener({
                let tooltip_id = tooltip_id.clone();
                move |this, event: &MouseMoveEvent, _window, cx| {
                    this.queue_workspace_tooltip(
                        tooltip_id.clone(),
                        description.clone(),
                        f32::from(event.position.x) + 12.0,
                        f32::from(event.position.y) + 16.0,
                        cx,
                    );
                }
            }))
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if !*hovered {
                    this.clear_workspace_tooltip(&tooltip_id, cx);
                }
            }))
            .into_any_element()
    }
}
