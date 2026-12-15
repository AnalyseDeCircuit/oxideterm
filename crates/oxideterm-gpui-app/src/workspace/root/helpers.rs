use super::super::*;
use oxideterm_atomic_file::durable_write_with_before_replace;

pub(in crate::workspace) use oxideterm_workspace::tab_background_key;

/// Resolves the background routing key for rendered tab content. Terminal-like
/// tabs without a live pane render the empty welcome canvas instead, so they
/// route through the non-terminal window-background path (`None`).
pub(in crate::workspace) fn content_background_key(
    kind: &TabKind,
    has_root_pane: bool,
) -> Option<&'static str> {
    if !has_root_pane
        && matches!(
            kind,
            TabKind::Workspace
                | TabKind::LocalTerminal
                | TabKind::SshTerminal
                | TabKind::MoshTerminal
                | TabKind::EtTerminal
        )
    {
        None
    } else {
        Some(tab_background_key(kind))
    }
}

pub(in crate::workspace) fn current_window_size(window: &Window) -> (f32, f32) {
    // Pointer and overlay coordinates use the drawable viewport. On Windows,
    // inner bounds may describe the restored window while it is maximized.
    let viewport = window.viewport_size();
    let viewport_size = (f32::from(viewport.width), f32::from(viewport.height));
    if viewport_size.0 > 0.0 && viewport_size.1 > 0.0 {
        return viewport_size;
    }
    // A newly created native window can briefly report an empty viewport
    // before its first layout; inner bounds are only a bootstrap fallback.
    let bounds = window.inner_window_bounds().get_bounds();
    (f32::from(bounds.size.width), f32::from(bounds.size.height))
}

pub(in crate::workspace) fn background_scope_includes_content(
    scope: BackgroundScope,
    enabled_tabs: &[String],
    background_key: &str,
) -> bool {
    scope.includes_content(enabled_tabs, background_key)
}

pub(in crate::workspace) fn background_scope_includes_window(scope: BackgroundScope) -> bool {
    scope == BackgroundScope::Window
}

pub(in crate::workspace) fn root_locale_from_settings(language: Language) -> Locale {
    match language {
        Language::De => Locale::De,
        Language::En => Locale::En,
        Language::EsEs => Locale::EsEs,
        Language::FrFr => Locale::FrFr,
        Language::It => Locale::It,
        Language::Ja => Locale::Ja,
        Language::Ko => Locale::Ko,
        Language::PtBr => Locale::PtBr,
        Language::Vi => Locale::Vi,
        Language::ZhCn => Locale::ZhCn,
        Language::ZhTw => Locale::ZhTw,
    }
}

pub(in crate::workspace) fn settings_language_from_locale(locale: Locale) -> Language {
    match locale {
        Locale::De => Language::De,
        Locale::En => Language::En,
        Locale::EsEs => Language::EsEs,
        Locale::FrFr => Language::FrFr,
        Locale::It => Language::It,
        Locale::Ja => Language::Ja,
        Locale::Ko => Language::Ko,
        Locale::PtBr => Language::PtBr,
        Locale::Vi => Language::Vi,
        Locale::ZhCn => Language::ZhCn,
        Locale::ZhTw => Language::ZhTw,
    }
}

pub(crate) fn tokens_from_settings(settings: &PersistedSettings, system_dark: bool) -> ThemeTokens {
    let mut tokens = oxideterm_settings_model::theme_tokens_for_system(settings, system_dark);
    let radius = settings.appearance.border_radius as f32;
    tokens.radii = UiRadii {
        xs: (radius - 4.0).max(0.0),
        sm: (radius - 2.0).max(0.0),
        md: radius,
        lg: radius + 4.0,
        active_indicator: 2.0_f32.min(radius.max(1.0)),
    };
    tokens.apply_density(match settings.appearance.ui_density {
        oxideterm_settings::UiDensity::Compact => UiDensityProfile::Compact,
        oxideterm_settings::UiDensity::Comfortable => UiDensityProfile::Comfortable,
        oxideterm_settings::UiDensity::Spacious => UiDensityProfile::Spacious,
    });
    tokens.apply_ui_font_scale(
        settings.appearance.ui_font_size as f32 / oxideterm_settings::DEFAULT_UI_FONT_SIZE as f32,
    );
    tokens.apply_motion(match settings.appearance.animation_speed {
        oxideterm_settings::AnimationSpeed::Off => UiMotionProfile::Off,
        oxideterm_settings::AnimationSpeed::Reduced => UiMotionProfile::Reduced,
        oxideterm_settings::AnimationSpeed::Normal => UiMotionProfile::Normal,
        oxideterm_settings::AnimationSpeed::Fast => UiMotionProfile::Fast,
    });
    tokens
}

pub(in crate::workspace) fn native_vibrancy_mode(mode: FrostedGlassMode) -> NativeVibrancyMode {
    match mode {
        FrostedGlassMode::Off => NativeVibrancyMode::Off,
        // Keep old persisted "css" values usable without exposing the
        // WebView-era option in GPUI settings.
        FrostedGlassMode::Css => NativeVibrancyMode::System,
        FrostedGlassMode::Native | FrostedGlassMode::System => NativeVibrancyMode::System,
        FrostedGlassMode::Mica => NativeVibrancyMode::Mica,
        FrostedGlassMode::Acrylic => NativeVibrancyMode::Acrylic,
    }
}

pub(in crate::workspace) fn effective_vibrancy_mode(
    settings: &PersistedSettings,
    policy: &EffectiveRenderPolicy,
) -> NativeVibrancyMode {
    if policy.allow_vibrancy {
        native_vibrancy_mode(settings.appearance.frosted_glass)
    } else {
        NativeVibrancyMode::Off
    }
}

pub(crate) fn render_profile_from_env() -> Option<RenderProfile> {
    let value = std::env::var(crate::RENDER_PROFILE_ENV).ok()?;
    let normalized = value.trim().to_ascii_lowercase().replace('_', "-");
    match normalized.as_str() {
        "auto" => Some(RenderProfile::Auto),
        "quality" | "high-quality" | "high" => Some(RenderProfile::Quality),
        "low-power" | "lowpower" | "low" => Some(RenderProfile::LowPower),
        "compatibility" | "compat" | "safe" | "safe-mode" => Some(RenderProfile::Compatibility),
        _ => None,
    }
}

pub(in crate::workspace) fn workspace_background(
    tokens: &ThemeTokens,
    mode: NativeVibrancyMode,
    has_window_background: bool,
) -> Rgba {
    // A window-scoped image may have its own opacity, but it must blend with an
    // opaque app color instead of sampling the macOS desktop through the window.
    if has_window_background {
        return rgb(tokens.ui.bg);
    }
    match mode {
        NativeVibrancyMode::Off => rgb(tokens.ui.bg),
        NativeVibrancyMode::System | NativeVibrancyMode::Mica | NativeVibrancyMode::Acrylic => {
            rgba((tokens.ui.bg << 8) | alpha_byte(tokens.metrics.window_vibrancy_tint_alpha))
        }
    }
}

pub(in crate::workspace) fn alpha_byte(alpha: f32) -> u32 {
    (alpha.clamp(0.0, 1.0) * 255.0).round() as u32
}

pub(in crate::workspace) fn sidebar_surface_background(
    color: u32,
    has_window_background: bool,
    opacity: f32,
) -> Rgba {
    if has_window_background {
        rgba((color << 8) | alpha_byte(opacity))
    } else {
        rgb(color)
    }
}

pub(in crate::workspace) fn context_sidebar_inner_surface_background(
    color: u32,
    has_window_background: bool,
) -> Rgba {
    if has_window_background {
        rgba(0x00000000)
    } else {
        rgb(color)
    }
}

pub(in crate::workspace) fn settings_mono_font_family(
    settings: &PersistedSettings,
) -> SharedString {
    oxideterm_gpui_settings_view::components::settings_mono_font_family(settings)
}

pub(in crate::workspace) fn terminal_cjk_font_family_preference(family: &str) -> Option<String> {
    let family = family.trim();
    if family.is_empty() {
        None
    } else {
        Some(family.to_string())
    }
}

pub(in crate::workspace) fn reconnect_phase_label(phase: &ReconnectPhase) -> &'static str {
    match phase {
        ReconnectPhase::Queued => "queued",
        ReconnectPhase::Snapshot => "snapshot",
        ReconnectPhase::GracePeriod => "grace-period",
        ReconnectPhase::SshConnect => "ssh-connect",
        ReconnectPhase::AwaitTerminal => "await-terminal",
        ReconnectPhase::RestoreForwards => "restore-forwards",
        ReconnectPhase::ResumeTransfers => "resume-transfers",
        ReconnectPhase::RestoreIde => "restore-ide",
        ReconnectPhase::Verify => "verify",
        ReconnectPhase::Done => "done",
        ReconnectPhase::Failed => "failed",
        ReconnectPhase::Cancelled => "cancelled",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum WorkspaceContextMenuDismissal {
    Close,
    KeepOpen,
}

impl WorkspaceApp {
    pub(in crate::workspace) fn sidebar_search_row(&self, background: Rgba) -> gpui::Div {
        div()
            .w_full()
            .min_w_0()
            .flex_none()
            .h(px(36.0))
            .px_3()
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.one))
            .border_b_1()
            .border_color(self.workspace_chrome_divider())
            .bg(background)
    }

    pub(in crate::workspace) fn workspace_tooltip_icon_button(
        &self,
        icon: LucideIcon,
        icon_size: f32,
        icon_color: Rgba,
        options: oxideterm_gpui_ui::button::IconButtonOptions,
        tooltip: String,
        element_id_prefix: &'static str,
        flex_none: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        workspace: gpui::Entity<Self>,
    ) -> AnyElement {
        let actionable = !(options.disabled || options.loading);
        let tooltip_for_move = tooltip.clone();
        let tooltip_element_id = tooltip.clone();
        let tooltip_request_id = tooltip.clone();
        let tooltip_workspace = workspace.clone();
        let clear_workspace = workspace;

        // FileManager, SFTP, and launcher toolbar buttons all map to Tauri
        // icon buttons with hover tooltips. Keep tooltip ownership and the
        // disabled/loading click guard in one helper so feature surfaces only
        // supply button metrics and the action body.
        oxideterm_gpui_ui::button::icon_button(
            &self.tokens,
            Self::render_lucide_icon(icon, icon_size, icon_color),
            options,
        )
        .id((gpui::ElementId::from(element_id_prefix), tooltip_element_id))
        .on_mouse_move(move |event: &MouseMoveEvent, _window, cx| {
            let _ = tooltip_workspace.update(cx, |this, cx| {
                this.queue_workspace_tooltip(
                    tooltip_request_id.clone(),
                    tooltip_for_move.clone(),
                    f32::from(event.position.x) + 12.0,
                    f32::from(event.position.y) + 16.0,
                    cx,
                );
            });
        })
        .on_hover(move |hovered: &bool, _window, cx| {
            if !*hovered {
                let _ = clear_workspace.update(cx, |this, cx| {
                    this.clear_workspace_tooltip(&tooltip, cx);
                });
            }
        })
        .when(actionable, |button| {
            button.on_mouse_down(MouseButton::Left, listener)
        })
        .when(!actionable, |button| {
            // Disabled browser buttons do not activate their parent row. Stop the
            // click at the shared tooltip button so file/SFTP/sidebar toolbars do
            // not each need a local disabled-event patch.
            button.on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
        })
        .when(flex_none, |button| button.flex_none())
        .into_any_element()
    }

    pub(in crate::workspace) fn workspace_icon_action_button(
        &self,
        icon: LucideIcon,
        icon_size: f32,
        icon_color: Rgba,
        options: oxideterm_gpui_ui::button::IconButtonOptions,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let actionable = !(options.disabled || options.loading);

        // Row-level icon buttons do not always have tooltips, but they still
        // share the browser button contract: disabled/loading buttons keep
        // their visual state and never dispatch pointer activation.
        oxideterm_gpui_ui::button::icon_button(
            &self.tokens,
            Self::render_lucide_icon(icon, icon_size, icon_color),
            options,
        )
        .when(actionable, |button| {
            button.on_mouse_down(MouseButton::Left, cx.listener(listener))
        })
        .when(!actionable, |button| {
            // Match the DOM disabled button contract for inline row actions:
            // inert buttons consume the pointer instead of selecting/opening the row.
            button.on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
        })
    }

    pub(in crate::workspace) fn workspace_toolbar_action_button(
        &self,
        label: String,
        icon: Option<AnyElement>,
        options: oxideterm_gpui_ui::button::ToolbarButtonOptions,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        oxideterm_gpui_ui::button::toolbar_action_button(
            &self.tokens,
            label,
            icon,
            options,
            listener,
        )
    }

    pub(in crate::workspace) fn workspace_confirm_footer_action_button(
        &self,
        label: String,
        variant: oxideterm_gpui_ui::button::ButtonVariant,
        action: ConfirmDialogAction,
        disabled: bool,
        focused_action: Option<ConfirmDialogAction>,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        self.workspace_modal_footer_action_button(
            label,
            variant,
            action,
            disabled,
            focused_action,
            None,
            listener,
            cx,
        )
    }

    pub(in crate::workspace) fn workspace_modal_footer_action_button<T>(
        &self,
        label: String,
        variant: oxideterm_gpui_ui::button::ButtonVariant,
        action: T,
        disabled: bool,
        focused_action: Option<T>,
        min_width: Option<f32>,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div
    where
        T: std::marker::Copy + Eq,
    {
        // DialogFooter buttons across settings, AI, FileManager, and import/export
        // use the same shadcn Button contract: disabled buttons are inert, and the
        // focus ring only follows explicit keyboard-owned footer focus.
        self.workspace_toolbar_action_button(
            label,
            None,
            oxideterm_gpui_ui::button::ToolbarButtonOptions {
                button: oxideterm_gpui_ui::button::ButtonOptions {
                    variant,
                    size: oxideterm_gpui_ui::button::ButtonSize::Sm,
                    radius: oxideterm_gpui_ui::button::ButtonRadius::Md,
                    disabled,
                },
                min_width,
                focus_visible: focused_action == Some(action),
                ..oxideterm_gpui_ui::button::ToolbarButtonOptions::default()
            },
            cx.listener(listener),
        )
    }

    pub(in crate::workspace) fn workspace_context_menu_backdrop(
        &self,
        menu: impl gpui::IntoElement,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // Radix context menus close for primary and secondary outside clicks.
        // Keep all native context-menu backdrops on the same dismissal path so
        // focus restoration and overlay arbitration do not diverge by feature.
        oxideterm_gpui_ui::context_menu::context_menu_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, window, cx| {
                    this.dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _event, window, cx| {
                    this.dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(menu)
    }

    pub(in crate::workspace) fn workspace_context_menu_action(
        &self,
        item: gpui::Div,
        disabled: bool,
        loading: bool,
        close_menu: impl Fn(&mut Self) + 'static,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        self.workspace_context_menu_action_with_dismissal(
            item,
            disabled,
            loading,
            WorkspaceContextMenuDismissal::Close,
            close_menu,
            listener,
            cx,
        )
    }

    pub(in crate::workspace) fn workspace_context_menu_styled_action(
        &self,
        item: gpui::Div,
        disabled: bool,
        loading: bool,
        style: oxideterm_gpui_ui::context_menu::ContextMenuActionableStyle,
        close_menu: impl Fn(&mut Self) + 'static,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // Closing Radix menu items share the same row hover/disabled/loading
        // state as persistent checkbox-style items, but run a close callback
        // before the action. Keep that two-step behavior centralized so file,
        // SFTP, session, topology, and terminal menus do not compose guards manually.
        let item = oxideterm_gpui_ui::context_menu::context_menu_actionable_row(
            item, disabled, loading, style,
        );
        self.workspace_context_menu_action(item, disabled, loading, close_menu, listener, cx)
    }

    pub(in crate::workspace) fn workspace_context_menu_persistent_action(
        &self,
        item: gpui::Div,
        disabled: bool,
        loading: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        self.workspace_context_menu_action_with_dismissal(
            item,
            disabled,
            loading,
            WorkspaceContextMenuDismissal::KeepOpen,
            |_| {},
            listener,
            cx,
        )
    }

    pub(in crate::workspace) fn workspace_context_menu_persistent_styled_action(
        &self,
        item: gpui::Div,
        disabled: bool,
        loading: bool,
        style: oxideterm_gpui_ui::context_menu::ContextMenuActionableStyle,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // Checkbox-like Radix menu rows, such as terminal broadcast targets,
        // keep the menu open after activation but must still share the same
        // disabled/loading guard and hover semantics as closing menu items.
        let item = oxideterm_gpui_ui::context_menu::context_menu_actionable_row(
            item, disabled, loading, style,
        );
        self.workspace_context_menu_persistent_action(item, disabled, loading, listener, cx)
    }

    pub(in crate::workspace) fn workspace_context_menu_action_with_dismissal(
        &self,
        item: gpui::Div,
        disabled: bool,
        loading: bool,
        dismissal: WorkspaceContextMenuDismissal,
        close_menu: impl Fn(&mut Self) + 'static,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // Browser/Radix context-menu item activation has a common sequence:
        // ignore disabled/loading rows, apply the menu's dismissal policy, run
        // the action, then stop the pointer from reaching the underlying row or
        // terminal. Checkbox/dropdown menus such as broadcast target selection
        // intentionally keep the popover open while still sharing the guard.
        oxideterm_gpui_ui::context_menu::context_menu_action(
            item,
            disabled,
            loading,
            cx.listener(move |this, event, window, cx| {
                if dismissal == WorkspaceContextMenuDismissal::Close {
                    close_menu(this);
                }
                listener(this, event, window, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
    }

    pub(in crate::workspace) fn push_event_log_entry(
        &mut self,
        severity: WorkspaceEventSeverity,
        category: WorkspaceEventCategory,
        node_id: Option<NodeId>,
        connection_id: Option<String>,
        title: impl Into<String>,
        detail: Option<String>,
        source: &'static str,
    ) {
        let title = title.into();
        let redacted_title = oxideterm_audit::redact(&title);
        let redacted_detail = detail.as_deref().map(oxideterm_audit::redact);
        let detail_str = redacted_detail.as_deref().map_or("", String::as_str);
        let node_id_str = node_id.as_ref().map(|id| id.0.as_str()).unwrap_or("");
        match severity {
            WorkspaceEventSeverity::Error | WorkspaceEventSeverity::Warn => {
                tracing::warn!(
                    source,
                    severity = ?severity,
                    category = ?category,
                    node_id = %node_id_str,
                    title = %redacted_title.as_str(),
                    detail = %detail_str,
                    "workspace event"
                );
            }
            WorkspaceEventSeverity::Info => {
                tracing::debug!(
                    source,
                    severity = ?severity,
                    category = ?category,
                    node_id = %node_id_str,
                    title = %redacted_title.as_str(),
                    detail = %detail_str,
                    "workspace event"
                );
            }
        }
        self.notification_center.event_log.push(
            severity,
            category,
            node_id.map(|node_id| node_id.0),
            connection_id,
            title,
            detail,
            source,
        );
    }

    pub(in crate::workspace) fn push_notification_entry(
        &mut self,
        kind: WorkspaceNotificationKind,
        severity: WorkspaceNotificationSeverity,
        title: impl Into<String>,
        body: Option<String>,
        scope: WorkspaceNotificationScope,
        dedupe_key: Option<String>,
    ) {
        let title = title.into();
        let redacted_title = oxideterm_audit::redact(&title);
        let redacted_body = body.as_deref().map(oxideterm_audit::redact);
        let body_str = redacted_body.as_deref().map_or("", String::as_str);
        match severity {
            WorkspaceNotificationSeverity::Error
            | WorkspaceNotificationSeverity::Critical
            | WorkspaceNotificationSeverity::Warning => {
                tracing::warn!(
                    kind = ?kind,
                    severity = ?severity,
                    title = %redacted_title.as_str(),
                    body = %body_str,
                    "workspace notification"
                );
            }
            WorkspaceNotificationSeverity::Info => {
                tracing::debug!(
                    kind = ?kind,
                    severity = ?severity,
                    title = %redacted_title.as_str(),
                    body = %body_str,
                    "workspace notification"
                );
            }
        }
        self.notification_center
            .notifications
            .push(kind, severity, title, body, scope, dedupe_key);
    }

    pub(in crate::workspace) fn resolve_connection_notifications_for_node(
        &mut self,
        node_id: &NodeId,
    ) {
        self.notification_center
            .notifications
            .resolve_connection_for_node(&node_id.0);
    }

    pub(in crate::workspace) fn push_reconnect_notice(
        &self,
        title: impl Into<String>,
        description: Option<String>,
        variant: TerminalNoticeVariant,
        cx: &App,
    ) {
        self.push_workspace_notice(
            TerminalNotice {
                title: title.into(),
                description,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
    }

    pub(in crate::workspace) fn i18n_with(
        &self,
        key: &str,
        replacements: &[(&str, String)],
    ) -> String {
        let mut text = self.i18n.t(key);
        for (name, value) in replacements {
            text = text.replace(&format!("{{{{{name}}}}}"), value);
        }
        text
    }

    pub(in crate::workspace) fn ssh_algorithm_diagnostic_parts(
        &self,
        error: &str,
    ) -> Option<(String, String)> {
        let diagnostic = oxideterm_ssh::parse_algorithm_negotiation_error(error)?;
        let kind_label = self.i18n.t(ssh_algorithm_kind_label_key(diagnostic.kind));
        let summary_key = ssh_algorithm_summary_key(diagnostic.kind, &diagnostic.server_algorithms);
        let summary = self.i18n.t(summary_key).replace("{{kind}}", &kind_label);
        let no_common = self
            .i18n
            .t("connections.trace.diagnostics.no_common")
            .replace("{{kind}}", &kind_label);
        let detail = [
            self.i18n_with(
                "connections.trace.diagnostics.client_offered",
                &[(
                    "algorithms",
                    format_algorithm_list(&diagnostic.client_algorithms),
                )],
            ),
            self.i18n_with(
                "connections.trace.diagnostics.server_offered",
                &[(
                    "algorithms",
                    format_algorithm_list(&diagnostic.server_algorithms),
                )],
            ),
            self.i18n_with(
                "connections.trace.diagnostics.missing_match",
                &[("reason", no_common)],
            ),
        ]
        .join("\n");
        Some((summary, detail))
    }

    pub(in crate::workspace) fn ssh_algorithm_diagnostic_message(
        &self,
        error: &str,
    ) -> Option<String> {
        let (summary, detail) = self.ssh_algorithm_diagnostic_parts(error)?;
        Some(format!("{summary}\n{detail}"))
    }

    pub(in crate::workspace) fn connection_failure_notice_for_node(
        &self,
        node_id: &NodeId,
        error: &str,
        cx: &App,
    ) -> Option<(String, Option<String>)> {
        if connection_error_is_cancelled(error) {
            return None;
        }

        if connection_error_is_proxy_hop_unsupported(error) {
            return Some((
                self.i18n.t("connections.toast.proxy_chain_invalid"),
                Some(self.i18n.t("connections.toast.proxy_hop_kbi_unsupported")),
            ));
        }

        if let Some((position, total)) = self
            .workspace_runtime
            .read(cx)
            .connection_chain_position(node_id)
        {
            let description = self
                .ssh_algorithm_diagnostic_message(error)
                .unwrap_or_else(|| error.to_string());
            return Some((
                self.i18n.t("ssh.errors.chain_failed_title"),
                Some(self.i18n_with(
                    "ssh.errors.chain_failed_desc",
                    &[
                        ("position", (position + 1).to_string()),
                        ("total", total.to_string()),
                        ("error", description),
                    ],
                )),
            ));
        }

        Some((
            self.i18n.t("ssh.errors.generic_title"),
            Some(
                self.ssh_algorithm_diagnostic_message(error)
                    .unwrap_or_else(|| error.to_string()),
            ),
        ))
    }

    pub(in crate::workspace) fn connection_trace_node_is_ready(&self, node_id: &NodeId) -> bool {
        self.node_router
            .node_state(node_id)
            .is_ok_and(|snapshot| snapshot.state.readiness == NodeReadiness::Ready)
    }

    pub(in crate::workspace) fn begin_connection_trace_for_node(
        &mut self,
        node_id: &NodeId,
        plan: Option<&ConnectionTracePlan>,
        parent_id: Option<&NodeId>,
        cx: &mut Context<Self>,
    ) {
        let connection_identity = self.ssh_nodes.get(node_id).map(|node| {
            (
                node.title.clone(),
                format!(
                    "{}@{}:{}",
                    node.endpoint.username, node.endpoint.host, node.endpoint.port
                ),
            )
        });
        let (label, endpoint) = connection_identity
            .map(|(label, endpoint)| (Some(label), Some(endpoint)))
            .unwrap_or_default();
        self.workspace_runtime.update(cx, |runtime, cx| {
            runtime.begin_connection_trace(node_id, label, endpoint, plan, parent_id, cx);
        });
    }

    pub(in crate::workspace) fn log_reconnect_phase(
        &mut self,
        node_id: &NodeId,
        phase: ReconnectPhase,
        detail: Option<String>,
    ) {
        let phase_label = reconnect_phase_label(&phase);
        let detail_str = detail.as_deref().unwrap_or("");
        match phase {
            ReconnectPhase::Failed | ReconnectPhase::Cancelled => {
                tracing::warn!(
                    node_id = %node_id.0,
                    phase = phase_label,
                    detail = %detail_str,
                    "SSH reconnect phase transition"
                );
            }
            _ => {
                tracing::info!(
                    node_id = %node_id.0,
                    phase = phase_label,
                    detail = %detail_str,
                    "SSH reconnect phase transition"
                );
            }
        }
        let severity = match phase {
            ReconnectPhase::Failed => WorkspaceEventSeverity::Error,
            ReconnectPhase::Cancelled => WorkspaceEventSeverity::Warn,
            _ => WorkspaceEventSeverity::Info,
        };
        self.push_event_log_entry(
            severity,
            WorkspaceEventCategory::Reconnect,
            Some(node_id.clone()),
            self.node_router.connection_id_for_node(node_id),
            "event_log.events.reconnect_phase",
            Some(phase_label.to_string()),
            "reconnect_orchestrator",
        );
    }

    pub(in crate::workspace) fn log_connection_event(
        &mut self,
        node_id: &NodeId,
        connection_id: Option<String>,
        title: impl Into<String>,
        severity: WorkspaceEventSeverity,
        detail: Option<String>,
        source: &'static str,
    ) {
        self.push_event_log_entry(
            severity,
            WorkspaceEventCategory::Connection,
            Some(node_id.clone()),
            connection_id,
            title,
            detail,
            source,
        );
    }

    pub(in crate::workspace) fn has_active_reconnect_job(
        &self,
        node_id: &NodeId,
        cx: &App,
    ) -> bool {
        self.workspace_runtime
            .read(cx)
            .has_active_reconnect_job(node_id)
    }

    pub(in crate::workspace) fn cancel_reconnect_for_node(
        &mut self,
        node_id: &NodeId,
        cx: &mut Context<Self>,
    ) {
        let mut affected_nodes = self.node_router.subtree_postorder(node_id);
        if affected_nodes.is_empty() {
            affected_nodes.push(node_id.clone());
        }
        let reconnect_was_active = affected_nodes.iter().any(|affected_node_id| {
            self.workspace_runtime
                .read(cx)
                .has_active_reconnect_job(affected_node_id)
        });
        if reconnect_was_active {
            // Runtime owns retry tasks, transport attempts, traces, and node state;
            // cancel them together so the UI cannot remain stuck at Connecting.
            let disconnected_nodes = self.workspace_runtime.update(cx, |runtime, cx| {
                runtime.disconnect_node_runtime_subtree(node_id, cx)
            });
            for disconnected_node_id in disconnected_nodes {
                self.clear_waiting_reconnect_panes(&disconnected_node_id, cx);
                if let Some(node) = self.ssh_nodes.get_mut(&disconnected_node_id) {
                    node.readiness = NodeReadiness::Disconnected;
                }
            }
            self.cancel_proxy_connect_for_nodes(&affected_nodes, cx);
            self.push_event_log_entry(
                WorkspaceEventSeverity::Warn,
                WorkspaceEventCategory::Reconnect,
                Some(node_id.clone()),
                self.node_router.connection_id_for_node(node_id),
                "event_log.events.reconnect_phase",
                Some(reconnect_phase_label(&ReconnectPhase::Cancelled).to_string()),
                "reconnect_orchestrator",
            );
            self.push_reconnect_notice(
                self.i18n.t("connections.reconnect.cancelled"),
                None,
                TerminalNoticeVariant::Default,
                cx,
            );
            self.persist_session_tree_snapshot();
            cx.notify();
        }
    }

    pub(in crate::workspace) fn prepare_modal_interaction_boundary(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.audit
            .update(cx, |audit, cx| audit.dismiss_transients(cx));
        self.prepare_other_modal_interactions(cx);
    }

    pub(in crate::workspace) fn prepare_other_modal_interactions(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.session_sort_menu_open = false;
        self.chrome_menu = None;
        self.context_tools_menu = None;
        // Tauri dialogs are Radix modal roots: opening one dismisses background
        // popovers and input focus before the overlay starts trapping events.
        self.release_active_remote_desktop_inputs(cx);
        self.close_settings_select();
        self.close_new_connection_select(cx);
        // Cloud Sync provider/config selects are Radix-like transient popovers;
        // a modal boundary must release both the open menu and the trigger
        // focus owner so keyboard rings do not leak behind the dialog.
        self.cloud_sync.update(cx, |cloud_sync, cx| {
            let open_changed = cloud_sync.view.open_select.take().is_some();
            let focus_changed = cloud_sync.view.focused_select.take().is_some();
            let changed = open_changed || focus_changed;
            if changed {
                cx.notify();
            }
        });
        // Modal actions may originate from the Cloud Sync form. Return the
        // active IME-owned value before the modal replaces the focus owner.
        self.apply_focused_cloud_sync_input_draft(cx);
        self.focused_settings_input = None;
        self.settings_workspace
            .update(cx, |settings, _| settings.set_slider_drag(None));
        self.ime_marked_text = None;
        self.clear_all_workspace_tooltips(cx);
    }

    pub(in crate::workspace) fn dismiss_transient_workspace_overlays(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = self.audit.update(cx, |audit, cx| audit.dismiss_filter(cx));
        changed |= self.close_native_plugin_select(cx);

        // Match browser/Radix outside-click behavior for non-modal UI only.
        // Auth prompts, confirm dialogs, QuickLook, and SFTP editor shells keep
        // their dedicated dialog_backdrop() close policy and are intentionally
        // excluded from this shared background dismiss path.
        if self.open_settings_select.is_some() {
            self.close_settings_select();
            changed = true;
        }
        if self.connection_form_state(cx).open_select.is_some() {
            self.close_new_connection_select(cx);
            changed = true;
        }
        if self.cloud_sync.update(cx, |cloud_sync, cx| {
            let open_changed = cloud_sync.view.open_select.take().is_some();
            if open_changed {
                cloud_sync.view.select_highlighted = None;
            }
            // Outside pointer focus in the browser leaves the Radix trigger;
            // mirror that owner release so the native focus ring cannot linger.
            let focus_changed = cloud_sync.view.focused_select.take().is_some();
            let changed = open_changed || focus_changed;
            if changed {
                cx.notify();
            }
            changed
        }) {
            changed = true;
        }
        if self
            .host_tools
            .update(cx, |host_tools, cx| host_tools.close_selector(true, cx))
        {
            changed = true;
        }
        if self
            .connections
            .session_manager
            .update(cx, |session_manager, cx| {
                if !session_manager.show_batch_move {
                    return false;
                }
                session_manager.show_batch_move = false;
                cx.notify();
                true
            })
        {
            changed = true;
        }
        if self
            .connections
            .session_manager
            .update(cx, |session_manager, cx| {
                let Some(dialog) = session_manager.batch_add.as_mut() else {
                    return false;
                };
                if !dialog.template_menu_open && !dialog.key_menu_open {
                    return false;
                }
                dialog.template_menu_open = false;
                dialog.key_menu_open = false;
                dialog.renaming_id = None;
                dialog.new_template_naming = false;
                dialog.rename_draft.clear();
                cx.notify();
                true
            })
        {
            changed = true;
        }
        if self.dismiss_workspace_context_menus(cx) {
            changed = true;
        }
        if self.detached_local_terminals_popover_open {
            self.detached_local_terminals_popover_open = false;
            changed = true;
        }
        if self.has_ai_sidebar_floating_overlay(cx) {
            self.close_ai_sidebar_popovers(cx);
            changed = true;
        } else if self
            .ai
            .state
            .read(cx)
            .model_selector_is_open(AiModelSelectorScope::TerminalInline)
        {
            // The terminal inline model selector is painted inside the pane
            // instead of the sidebar popover portal, so include it in the same
            // transient-dismiss path used by wheel/outside-pointer behavior.
            self.close_ai_model_selector(cx);
            changed = true;
        }
        if self.clear_all_workspace_tooltips(cx) {
            changed = true;
        }
        if changed {
            self.ime_marked_text = None;
        }

        changed
    }

    pub(in crate::workspace) fn dismiss_workspace_context_menus(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut changed = false;

        if self.chrome_menu.is_some() {
            self.chrome_menu = None;
            changed = true;
        }

        // Radix ContextMenu uses one close policy for outside pointer and Esc.
        // Keep all native context-menu owners here so feature handlers do not
        // each mutate their own menu state differently.
        if self
            .host_tools
            .update(cx, |host_tools, cx| host_tools.dismiss_topology_menu(cx))
        {
            changed = true;
        }
        if self.close_session_row_menus(cx) {
            changed = true;
        }
        if self.dismiss_file_manager_context_menu(cx) {
            changed = true;
        }
        if self
            .sftp_view()
            .update(cx, |sftp, cx| sftp.dismiss_context_menu(cx))
        {
            changed = true;
        }
        if self.dismiss_terminal_broadcast_menu(cx) {
            changed = true;
        }
        if self.dismiss_terminal_recording_menu() {
            changed = true;
        }
        if self.dismiss_privilege_credential_picker() {
            changed = true;
        }
        if self.dismiss_terminal_highlight_popover() {
            changed = true;
        }
        if self
            .remote_desktop
            .update(cx, |desktops, _| desktops.close_resize_menu())
        {
            changed = true;
        }
        if self.close_terminal_git_branch_picker(cx) {
            changed = true;
        }
        if self.close_tab_context_menu() {
            changed = true;
        }

        changed
    }

    pub(in crate::workspace) fn dismiss_transient_workspace_overlays_from_outside_pointer(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let changed = self.dismiss_transient_workspace_overlays(cx);
        if changed {
            // Radix restores focus to the trigger/outside target after closing
            // transient popovers. Native tracks most triggers as workspace
            // state, so returning focus to the Workspace root keeps keyboard
            // routing alive while leaving feature focus flags unchanged.
            window.focus(&self.focus_handle, cx);
            cx.notify();
        }
        changed
    }

    pub(in crate::workspace) fn handle_transient_workspace_overlay_escape(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.keystroke.key.as_str() != "escape" || event.keystroke.modifiers.platform {
            return false;
        }
        if self.dismiss_transient_workspace_overlays(cx) {
            window.focus(&self.focus_handle, cx);
            cx.notify();
            return true;
        }
        false
    }

    pub(in crate::workspace) fn restore_session_tree_snapshot(&mut self) {
        let path = default_session_tree_path();
        let Ok(bytes) = fs::read(&path) else {
            return;
        };
        let Ok(persisted) = serde_json::from_slice::<NodeTreePersistenceSnapshot>(&bytes) else {
            tracing::warn!(path = %path.display(), "failed to parse session tree snapshot");
            return;
        };
        let mut restored_nodes = Vec::new();
        let mut restored_ids = HashSet::new();

        for mut node in persisted.nodes {
            let config = node.config.or_else(|| {
                saved_origin_config(
                    &self.connection_store,
                    self.settings_store.settings(),
                    &mut node.origin,
                )
            });
            let Some(config) = config else {
                continue;
            };
            restored_ids.insert(node.id.clone());
            restored_nodes.push(NodeTreeSnapshotNode {
                id: node.id,
                parent_id: node.parent_id,
                children_ids: node.children_ids,
                depth: node.depth,
                config,
                origin: node.origin,
                state: NodeState::default(),
                connection_id: None,
                terminal_session_id: None,
                terminal_endpoints: Vec::new(),
                sftp_session_id: None,
                created_at_ms: node.created_at_ms,
                generation: node.generation,
            });
        }

        let restored_roots = persisted
            .root_ids
            .into_iter()
            .filter(|id| restored_ids.contains(id))
            .collect::<Vec<_>>();
        let mut snapshot = NodeTreeSnapshot {
            version: persisted.version,
            exported_at_ms: persisted.exported_at_ms,
            root_ids: restored_roots,
            nodes: restored_nodes,
        };

        // Rebuild the UI-facing node cache from the SessionTree owner. Runtime
        // ids are deliberately cleared above: after process restart, Tauri also
        // needs reconnect/connect_tree_node to create fresh SSH/SFTP/terminal
        // owners instead of trusting stale ids from disk.
        let before = snapshot.nodes.len();
        let saved_targets = deduplicate_restored_routes(&mut snapshot, &self.connection_store);
        let cleaned = snapshot.nodes.len() != before;
        let mut ui_nodes = Vec::with_capacity(snapshot.nodes.len());
        for node in &snapshot.nodes {
            let title = saved_tree_node_title(
                &self.connection_store,
                &node.origin,
                &node.config.username,
                &node.config.host,
            );
            ui_nodes.push((
                node.id.clone(),
                WorkspaceSshNode::new(
                    node.origin
                        .saved_connection_id()
                        .or_else(|| node.origin.ssh_tools_profile_id())
                        .map(str::to_string),
                    &node.config,
                    title,
                    Vec::new(),
                    NodeReadiness::Disconnected,
                ),
            ));
        }
        // Move the only reconstructed secret-bearing tree into NodeRouter after
        // deriving the display-safe projection; do not clone the full snapshot.
        if let Err(error) = self.node_router.apply_tree_snapshot(snapshot) {
            tracing::warn!(
                error = %format!("{error:#}"),
                "failed to restore session tree snapshot"
            );
            return;
        }
        for (node_id, node) in ui_nodes {
            self.note_closed_ssh_session(&node_id);
            self.ssh_nodes.insert(node_id, node);
        }
        self.saved_ssh_nodes.extend(saved_targets);
        if cleaned {
            self.persist_session_tree_snapshot();
        }
    }

    pub(in crate::workspace) fn persist_session_tree_snapshot(&self) {
        // Build the disk projection inside the SSH runtime so secret-bearing
        // configs and endpoint tokens are never cloned into an app snapshot.
        let persisted = self.node_router.export_persistence_snapshot();
        let path = default_session_tree_path();
        if let Err(error) = write_session_tree_snapshot(&path, &persisted) {
            tracing::warn!(
                path = %path.display(),
                error = %error,
                "failed to persist session tree snapshot"
            );
        }
    }
}

fn restored_route_matches(
    nodes: &[NodeTreeSnapshotNode],
    positions: &HashMap<&NodeId, usize>,
    target: usize,
    endpoints: &[(&str, u16, &str)],
) -> bool {
    let mut current = Some(&nodes[target].id);
    for &endpoint in endpoints.iter().rev() {
        let Some(&index) = current.and_then(|id| positions.get(id)) else {
            return false;
        };
        let step = &nodes[index];
        let config = &step.config;
        if (config.host.as_str(), config.port, config.username.as_str()) != endpoint {
            return false;
        }
        current = step.parent_id.as_ref();
    }
    current.is_none()
}

// Only reconstructed startup data is eligible. Never remove nodes from a running router.
pub(in crate::workspace) fn deduplicate_restored_routes(
    snapshot: &mut NodeTreeSnapshot,
    store: &ConnectionStore,
) -> HashMap<String, NodeId> {
    let nodes = &snapshot.nodes;
    let mut positions = HashMap::new();
    let mut targets: HashMap<&str, Vec<usize>> = HashMap::new();
    let mut children = HashMap::new();
    for (i, node) in nodes.iter().enumerate() {
        positions.insert(&node.id, i);
        if let Some(owner) = node.origin.saved_target_id() {
            targets.entry(owner).or_default().push(i);
        }
        // Parent links are authoritative even if a historical child list is incomplete.
        if let Some(parent) = &node.parent_id {
            *children.entry(parent).or_insert(0usize) += 1;
        }
    }
    let mut winners = HashMap::new();
    let mut losers = HashSet::new();
    for (owner, candidates) in targets {
        if let [only] = candidates.as_slice() {
            winners.insert(owner.to_owned(), nodes[*only].id.clone());
            continue;
        }
        let route = store.get(owner).and_then(|connection| {
            let mut endpoints = tabs::saved_connection_proxy_route(store, connection)?
                .into_iter()
                .map(|(endpoint, _)| endpoint)
                .collect::<Vec<_>>();
            endpoints.push((
                connection.host.as_str(),
                connection.port,
                connection.username.as_str(),
            ));
            Some(endpoints)
        });
        let winner = candidates
            .iter()
            .copied()
            .max_by_key(|&i| {
                let node = &nodes[i];
                let matches = route
                    .as_ref()
                    .is_some_and(|route| restored_route_matches(nodes, &positions, i, route));
                (
                    matches,
                    restored_saved_node_rank(&node.origin),
                    node.created_at_ms,
                    i,
                )
            })
            .expect("each saved route has a target");
        winners.insert(owner.to_owned(), nodes[winner].id.clone());
        losers.extend(candidates.into_iter().filter(|&i| i != winner));
    }

    // A retained child blocks every ancestor. Revisit a parent only after its last child goes.
    let mut pending = losers.iter().copied().collect::<Vec<_>>();
    let mut pruned = HashSet::new();
    while let Some(i) = pending.pop() {
        let node = &nodes[i];
        if children.get(&node.id).copied().unwrap_or_default() != 0
            || node.state.readiness != NodeReadiness::Disconnected
            || node.connection_id.is_some()
            || node.sftp_session_id.is_some()
            || node.terminal_session_id.is_some()
            || !node.terminal_endpoints.is_empty()
            || node.state.sftp_ready
            || node.state.ws_endpoint.is_some()
            || !pruned.insert(node.id.clone())
        {
            continue;
        }
        let Some(parent) = node.parent_id.as_ref() else {
            continue;
        };
        let count = children.get_mut(parent).expect("counted parent link");
        *count -= 1;
        let Some(&parent_index) = positions.get(parent) else {
            continue;
        };
        if *count != 0 {
            continue;
        }
        let owner = match &node.origin {
            NodeOrigin::AutoRoute { route_id, .. } => Some(route_id.as_str()),
            origin => origin.saved_connection_id(),
        };
        let same_route_hop = match &nodes[parent_index].origin {
            NodeOrigin::ManualPreset {
                saved_connection_id,
                is_target: false,
                ..
            } => Some(saved_connection_id.as_str()) == owner,
            NodeOrigin::AutoRoute { route_id, .. } => Some(route_id.as_str()) == owner,
            _ => false,
        };
        if losers.contains(&parent_index) || same_route_hop {
            pending.push(parent_index);
        }
    }
    if !pruned.is_empty() {
        snapshot.nodes.retain(|node| !pruned.contains(&node.id));
        snapshot.root_ids.retain(|id| !pruned.contains(id));
        for node in &mut snapshot.nodes {
            node.children_ids.retain(|id| !pruned.contains(id));
        }
    }
    winners
}

pub(in crate::workspace) fn restored_saved_node_rank(origin: &NodeOrigin) -> u32 {
    match origin {
        NodeOrigin::ManualPreset { hop_index, .. } => *hop_index,
        NodeOrigin::Restored { .. } => u32::MAX,
        NodeOrigin::AutoRoute { hop_index, .. } => *hop_index,
        NodeOrigin::DrillDown { .. } | NodeOrigin::Direct => 0,
    }
}

pub(in crate::workspace) fn saved_tree_node_title(
    store: &ConnectionStore,
    origin: &NodeOrigin,
    username: &str,
    host: &str,
) -> String {
    let title = saved_tree_node_profile(store, origin).map(|connection| connection.name.as_str());
    title.map_or_else(
        || format!("{username}@{host}"),
        new_connection::ssh_connection_display_title,
    )
}

pub(in crate::workspace) fn saved_tree_node_profile<'a>(
    store: &'a ConnectionStore,
    origin: &NodeOrigin,
) -> Option<&'a oxideterm_connections::SavedConnection> {
    let id = origin
        .saved_connection_id()
        .or_else(|| origin.ssh_tools_profile_id())?;
    let connection = store.get(id)?;
    if let NodeOrigin::ManualPreset { hop_index, .. } = origin {
        // The route owner is not the identity of each jump host.
        if let Some(hop) = connection.proxy_chain.get(*hop_index as usize) {
            return store.get(hop.saved_connection_id.as_deref()?);
        }
        if connection.proxy_chain.is_empty()
            && *hop_index == 0
            && let Some(jump_id) = connection.options.jump_host.as_deref()
        {
            return store.get(jump_id);
        }
    }
    Some(connection)
}

pub(in crate::workspace) fn write_session_tree_snapshot(
    path: &Path,
    snapshot: &NodeTreePersistenceSnapshot,
) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(snapshot)?;
    durable_write_with_before_replace(path, &bytes, fail_before_session_tree_replace_for_tests)?;
    Ok(())
}

#[cfg(test)]
pub(in crate::workspace) fn fail_before_session_tree_replace_for_tests() -> io::Result<()> {
    FAIL_NEXT_SESSION_TREE_REPLACE.with(|fail| {
        if fail.replace(false) {
            Err(io::Error::other(
                "injected failure before session tree replace",
            ))
        } else {
            Ok(())
        }
    })
}

#[cfg(not(test))]
pub(in crate::workspace) fn fail_before_session_tree_replace_for_tests() -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
pub(in crate::workspace) fn inject_session_tree_replace_failure() {
    FAIL_NEXT_SESSION_TREE_REPLACE.with(|fail| fail.set(true));
}

pub(in crate::workspace) fn connection_error_is_cancelled(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    error.contains("cancelled")
        || error.contains("user_cancelled")
        || error.contains("manual disconnect")
        || error.contains("explicit disconnect")
}

pub(in crate::workspace) fn connection_error_is_proxy_hop_unsupported(error: &str) -> bool {
    let error = error.to_ascii_lowercase();
    error.contains("proxy")
        && (error.contains("keyboard-interactive")
            || error.contains("2fa")
            || error.contains("unsupported auth"))
}

pub(in crate::workspace) fn saved_origin_config(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    origin: &mut NodeOrigin,
) -> Option<SshConfig> {
    match origin {
        NodeOrigin::Restored {
            saved_connection_id,
        } => {
            let connection = store.get(saved_connection_id)?;
            oxideterm_session_adapter::ssh_config_from_saved_connection(store, settings, connection)
        }
        NodeOrigin::ManualPreset {
            saved_connection_id,
            hop_index,
            is_target,
        } => {
            let connection = store.get(saved_connection_id)?;
            let (config, target) = oxideterm_session_adapter::resolve_saved_connection_hop(
                store, settings, connection, *hop_index,
            )?;
            *is_target = target;
            Some(config)
        }
        NodeOrigin::DrillDown {
            saved_connection_id: Some(id),
            saved_prefix_count,
            ..
        } => {
            let connection = store.get(id)?;
            let mut config = oxideterm_session_adapter::ssh_config_from_saved_connection(
                store, settings, connection,
            )?;
            let prefix_count = saved_prefix_count.unwrap_or_default();
            if prefix_count > 0 {
                let chain = config
                    .proxy_chain
                    .as_mut()
                    .filter(|chain| chain.len() >= prefix_count)?;
                chain.drain(..prefix_count);
                if chain.is_empty() {
                    config.proxy_chain = None;
                }
            }
            Some(config)
        }
        NodeOrigin::AutoRoute { .. } | NodeOrigin::DrillDown { .. } | NodeOrigin::Direct => None,
    }
}

pub(in crate::workspace) fn ssh_algorithm_kind_label_key(
    kind: SshAlgorithmDiagnosticKind,
) -> &'static str {
    match kind {
        SshAlgorithmDiagnosticKind::KeyExchange => {
            "connections.trace.diagnostics.kind.key_exchange"
        }
        SshAlgorithmDiagnosticKind::HostKey => "connections.trace.diagnostics.kind.host_key",
        SshAlgorithmDiagnosticKind::Cipher => "connections.trace.diagnostics.kind.cipher",
        SshAlgorithmDiagnosticKind::Mac => "connections.trace.diagnostics.kind.mac",
        SshAlgorithmDiagnosticKind::Compression => "connections.trace.diagnostics.kind.compression",
    }
}

pub(in crate::workspace) fn ssh_algorithm_summary_key(
    kind: SshAlgorithmDiagnosticKind,
    server_algorithms: &[String],
) -> &'static str {
    match kind {
        SshAlgorithmDiagnosticKind::KeyExchange => {
            "connections.trace.diagnostics.summary.key_exchange"
        }
        SshAlgorithmDiagnosticKind::HostKey
            if oxideterm_ssh::server_only_offers_ssh_rsa(server_algorithms) =>
        {
            "connections.trace.diagnostics.summary.host_key_ssh_rsa"
        }
        SshAlgorithmDiagnosticKind::HostKey => "connections.trace.diagnostics.summary.host_key",
        SshAlgorithmDiagnosticKind::Cipher
            if oxideterm_ssh::server_offers_legacy_cipher(server_algorithms) =>
        {
            "connections.trace.diagnostics.summary.cipher_legacy"
        }
        SshAlgorithmDiagnosticKind::Cipher => "connections.trace.diagnostics.summary.cipher",
        SshAlgorithmDiagnosticKind::Mac => "connections.trace.diagnostics.summary.mac",
        SshAlgorithmDiagnosticKind::Compression => {
            "connections.trace.diagnostics.summary.compression"
        }
    }
}

pub(in crate::workspace) fn format_algorithm_list(algorithms: &[String]) -> String {
    if algorithms.is_empty() {
        "-".to_string()
    } else {
        algorithms.join(", ")
    }
}
