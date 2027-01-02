use super::*;
use crate::form_model::{
    ConnectionSftpOnConnectPolicy, ConnectionTerminalBellPolicy, ConnectionTerminalSessionLogPolicy,
};
use gpui::{App, CursorStyle, InteractiveElement};
use oxideterm_remote_desktop::RemoteDesktopRdpNetworkProfile;
use oxideterm_settings_model::parse_rgb24_hex;

const REMOTE_DESKTOP_CLIPBOARD_FEATURES: &[(RemoteDesktopSessionFeature, &str, &str)] = &[
    (
        RemoteDesktopSessionFeature::ClipboardText,
        "modals.new_connection.remote_desktop_clipboard_text",
        "modals.new_connection.remote_desktop_clipboard_text_hint",
    ),
    (
        RemoteDesktopSessionFeature::ClipboardImages,
        "modals.new_connection.remote_desktop_clipboard_images",
        "modals.new_connection.remote_desktop_clipboard_images_hint",
    ),
    (
        RemoteDesktopSessionFeature::ClipboardFiles,
        "modals.new_connection.remote_desktop_clipboard_files",
        "modals.new_connection.remote_desktop_clipboard_files_hint",
    ),
];
const REMOTE_DESKTOP_AUDIO_FEATURES: &[(RemoteDesktopSessionFeature, &str, &str)] = &[
    (
        RemoteDesktopSessionFeature::AudioPlayback,
        "modals.new_connection.remote_desktop_audio_playback",
        "modals.new_connection.remote_desktop_audio_playback_hint",
    ),
    (
        RemoteDesktopSessionFeature::AudioCapture,
        "modals.new_connection.remote_desktop_audio_capture",
        "modals.new_connection.remote_desktop_audio_capture_hint",
    ),
];
const REMOTE_DESKTOP_DISPLAY_FEATURES: &[(RemoteDesktopSessionFeature, &str, &str)] = &[(
    RemoteDesktopSessionFeature::MultiMonitor,
    "modals.new_connection.remote_desktop_multi_monitor",
    "modals.new_connection.remote_desktop_multi_monitor_hint",
)];
const RDP_COMPATIBILITY_FEATURES: &[(RemoteDesktopSessionFeature, &str, &str)] = &[(
    RemoteDesktopSessionFeature::DisableRdpGraphicsPipeline,
    "modals.new_connection.remote_desktop_disable_graphics_pipeline",
    "modals.new_connection.remote_desktop_disable_graphics_pipeline_hint",
)];
const VNC_COMPATIBILITY_FEATURES: &[(RemoteDesktopSessionFeature, &str, &str)] = &[(
    RemoteDesktopSessionFeature::DisableVncExtendedClipboard,
    "modals.new_connection.remote_desktop_disable_vnc_extended_clipboard",
    "modals.new_connection.remote_desktop_disable_vnc_extended_clipboard_hint",
)];
const RDP_NETWORK_PROFILES: &[(RemoteDesktopRdpNetworkProfile, &str)] = &[
    (
        RemoteDesktopRdpNetworkProfile::Automatic,
        "modals.new_connection.remote_desktop_rdp_network_auto",
    ),
    (
        RemoteDesktopRdpNetworkProfile::Lan,
        "modals.new_connection.remote_desktop_rdp_network_lan",
    ),
    (
        RemoteDesktopRdpNetworkProfile::Broadband,
        "modals.new_connection.remote_desktop_rdp_network_broadband",
    ),
    (
        RemoteDesktopRdpNetworkProfile::LowBandwidth,
        "modals.new_connection.remote_desktop_rdp_network_low_bandwidth",
    ),
];
const VNC_SECURITY_PREFERENCES: &[(RemoteDesktopVncPreference, &str)] = &[
    (
        RemoteDesktopVncPreference::Security(
            RemoteDesktopVncSecurityPolicy::RequireVerifiedEncryption,
        ),
        "modals.new_connection.vnc_security_verified",
    ),
    (
        RemoteDesktopVncPreference::Security(
            RemoteDesktopVncSecurityPolicy::AllowUnverifiedEncryption,
        ),
        "modals.new_connection.vnc_security_unverified",
    ),
    (
        RemoteDesktopVncPreference::Security(RemoteDesktopVncSecurityPolicy::AllowLegacy),
        "modals.new_connection.vnc_security_legacy",
    ),
];
const VNC_SESSION_MODE_PREFERENCES: &[(RemoteDesktopVncPreference, &str)] = &[
    (
        RemoteDesktopVncPreference::SessionMode(RemoteDesktopVncSessionMode::Shared),
        "modals.new_connection.vnc_session_shared",
    ),
    (
        RemoteDesktopVncPreference::SessionMode(RemoteDesktopVncSessionMode::Exclusive),
        "modals.new_connection.vnc_session_exclusive",
    ),
];
const VNC_IMAGE_QUALITY_PREFERENCES: &[(RemoteDesktopVncPreference, &str)] = &[
    (
        RemoteDesktopVncPreference::ImageQuality(RemoteDesktopVncImageQuality::Performance),
        "modals.new_connection.vnc_quality_performance",
    ),
    (
        RemoteDesktopVncPreference::ImageQuality(RemoteDesktopVncImageQuality::Balanced),
        "modals.new_connection.vnc_quality_balanced",
    ),
    (
        RemoteDesktopVncPreference::ImageQuality(RemoteDesktopVncImageQuality::BestQuality),
        "modals.new_connection.vnc_quality_best",
    ),
];
const VNC_COMPRESSION_PREFERENCES: &[(RemoteDesktopVncPreference, &str)] = &[
    (
        RemoteDesktopVncPreference::Compression(RemoteDesktopVncCompression::Low),
        "modals.new_connection.vnc_compression_low",
    ),
    (
        RemoteDesktopVncPreference::Compression(RemoteDesktopVncCompression::Balanced),
        "modals.new_connection.vnc_compression_balanced",
    ),
    (
        RemoteDesktopVncPreference::Compression(RemoteDesktopVncCompression::High),
        "modals.new_connection.vnc_compression_high",
    ),
];

/// Icon shown when a connection has no explicit icon, matching the fallback the
/// session manager uses after the profile is saved.
fn default_icon_for_transport(transport: NewConnectionTransport) -> LucideIcon {
    match transport {
        NewConnectionTransport::Ssh => LucideIcon::Server,
        NewConnectionTransport::StandaloneSftp | NewConnectionTransport::Ftp => {
            LucideIcon::FolderSync
        }
        NewConnectionTransport::Mosh => LucideIcon::Wifi,
        NewConnectionTransport::Et => LucideIcon::Terminal,
        NewConnectionTransport::Telnet | NewConnectionTransport::LocalTerminal => {
            LucideIcon::Terminal
        }
        NewConnectionTransport::Serial => LucideIcon::Radio,
        #[cfg(not(target_family = "wasm"))]
        NewConnectionTransport::Container => LucideIcon::Package,
        NewConnectionTransport::Ble => LucideIcon::Bluetooth,
        NewConnectionTransport::Rdp | NewConnectionTransport::WslGraphics => LucideIcon::Monitor,
        NewConnectionTransport::Vnc => LucideIcon::Layers,
        NewConnectionTransport::Spice => LucideIcon::Gpu,
        NewConnectionTransport::Sqlite => LucideIcon::Database,
    }
}

/// Maps a discovered engine onto the listing target. Kube listing scopes to
/// the context's declared namespace like kubectl (empty means "default"),
/// while docker-compatible engines address their exact socket.
#[cfg(not(target_family = "wasm"))]
fn container_listing_target(
    engine: &oxideterm_docker::EngineInfo,
) -> oxideterm_docker::EngineTarget {
    container_listing_target_with_namespace(engine, None)
}

#[cfg(not(target_family = "wasm"))]
fn container_listing_target_with_namespace(
    engine: &oxideterm_docker::EngineInfo,
    namespace_override: Option<&str>,
) -> oxideterm_docker::EngineTarget {
    match engine.kind {
        oxideterm_docker::EngineKind::Kube => oxideterm_docker::EngineTarget::Kube {
            context: engine.kube_context.clone(),
            // A context-declared namespace scopes the listing like kubectl;
            // an explicit form selection overrides it (including "*").
            namespace: namespace_override
                .filter(|namespace| !namespace.is_empty())
                .map(str::to_owned)
                .or_else(|| engine.kube_context_namespace.clone())
                .unwrap_or_default(),
        },
        _ => oxideterm_docker::EngineTarget::DockerSocket {
            socket_path: engine.socket_path.clone().unwrap_or_default(),
        },
    }
}

#[cfg(not(target_family = "wasm"))]
fn same_container_engine_transport(
    left: &oxideterm_docker::EngineTarget,
    right: &oxideterm_docker::EngineTarget,
) -> bool {
    match (left, right) {
        (
            oxideterm_docker::EngineTarget::DockerSocket {
                socket_path: listed,
            },
            oxideterm_docker::EngineTarget::DockerSocket {
                socket_path: pending,
            },
        ) => listed == pending,
        (
            oxideterm_docker::EngineTarget::Kube {
                context: listed, ..
            },
            oxideterm_docker::EngineTarget::Kube {
                context: pending, ..
            },
        ) => listed == pending,
        _ => false,
    }
}

/// Render-time inputs for the container table overflow hints: the available
/// width per column, derived from the bounds probe's previous-frame table
/// width, plus the two text sizes the cells render with. `None` widths (first
/// frame, before the probe reports) keep tooltips off, the safe default.
#[cfg(not(target_family = "wasm"))]
pub(in crate::views) struct ContainerCellMetrics {
    pub(in crate::views) name: Option<f32>,
    pub(in crate::views) image: Option<f32>,
    pub(in crate::views) namespace: Option<f32>,
    pub(in crate::views) state: Option<f32>,
    /// Inherited window text size of the name cell.
    pub(in crate::views) base_size: f32,
    /// Explicit `ui_text_xs` size of the image, namespace and state cells.
    pub(in crate::views) small_size: f32,
}

/// One clipped table cell of the container table. The tooltip is attached
/// only when the render-time measurement says the text overflows its column,
/// so cells whose text fits stay hint-free.
#[cfg(not(target_family = "wasm"))]
pub(in crate::views) fn container_table_cell(
    tokens: ThemeTokens,
    id: &'static str,
    text: &str,
    color: u32,
    small: bool,
    fits: bool,
) -> gpui::Stateful<Div> {
    let mut cell = div().truncate().text_color(rgb(color));
    if small {
        cell = cell.text_size(px(tokens.metrics.ui_text_xs));
    }
    let cell = cell.child(text.to_string()).id(id);
    if fits {
        // Only overflowing cells need their own copy for the hint; most
        // cells fit and would pay an allocation per frame otherwise.
        return cell;
    }
    let tooltip_text = text.to_string();
    cell.tooltip(move |_, cx| {
        oxideterm_gpui_ui::tooltip::tooltip_view(tokens, tooltip_text.clone(), None, cx)
    })
}

/// Relative column tracks of the inline container table. The header, rows and
/// overflow measurements all derive from these so tracks stay aligned.
#[cfg(not(target_family = "wasm"))]
const CONTAINER_NAME_TRACK_DOCKER: f32 = 0.40;
#[cfg(not(target_family = "wasm"))]
const CONTAINER_NAME_TRACK_KUBE: f32 = 0.30;
#[cfg(not(target_family = "wasm"))]
const CONTAINER_NAMESPACE_TRACK: f32 = 0.16;
#[cfg(not(target_family = "wasm"))]
const CONTAINER_STATE_TRACK_DOCKER: f32 = 0.18;
#[cfg(not(target_family = "wasm"))]
const CONTAINER_STATE_TRACK_KUBE: f32 = 0.16;
#[cfg(not(target_family = "wasm"))]
const CONTAINER_CHECK_SLOT_WIDTH: f32 = 18.0;
#[cfg(not(target_family = "wasm"))]
const CONTAINER_STATE_DOT_SIZE: f32 = 6.0;

#[cfg(not(target_family = "wasm"))]
pub(in crate::views) fn container_state_dot_overhead(tokens: &ThemeTokens) -> f32 {
    CONTAINER_STATE_DOT_SIZE + tokens.spacing.one + 1.0
}

#[cfg(not(target_family = "wasm"))]
fn container_state_cell(
    tokens: &ThemeTokens,
    id: &'static str,
    state: &str,
    state_color: u32,
    fits: bool,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(tokens.spacing.one + 1.0))
        .child(
            div()
                .flex_none()
                .size(px(CONTAINER_STATE_DOT_SIZE))
                .rounded_full()
                .bg(rgb(state_color)),
        )
        .child(
            container_table_cell(*tokens, id, state, state_color, true, fits)
                .min_w_0()
                .flex_1(),
        )
}

/// One table row of the inline container table: name, image, state, (for
/// kube pods) namespace, and trailing selection checkmark matching `tauri_table_row`.
#[allow(clippy::too_many_arguments)]
#[cfg(not(target_family = "wasm"))]
fn container_table_row(
    tokens: &ThemeTokens,
    colors: oxideterm_gpui_ui::TauriTableColors,
    table_metrics: oxideterm_gpui_ui::TauriTableMetrics,
    entry: &oxideterm_docker::ContainerEntry,
    selected: bool,
    running: bool,
    show_namespace: bool,
    metrics: &ContainerCellMetrics,
    fits: &impl Fn(&str, f32, bool, bool, Option<f32>) -> bool,
) -> Div {
    let state_color = if running {
        tokens.ui.success
    } else {
        tokens.ui.text_muted
    };
    let (name_track, state_track) = if show_namespace {
        (CONTAINER_NAME_TRACK_KUBE, CONTAINER_STATE_TRACK_KUBE)
    } else {
        (CONTAINER_NAME_TRACK_DOCKER, CONTAINER_STATE_TRACK_DOCKER)
    };
    let mut row = oxideterm_gpui_ui::tauri_table_row(colors, table_metrics, selected)
        .w_full()
        .min_h(px(tokens.metrics.ui_control_height))
        .gap(px(tokens.spacing.two))
        .cursor_pointer()
        .child(
            container_table_cell(
                *tokens,
                "container-name",
                &entry.name,
                tokens.ui.text,
                false,
                fits(&entry.name, metrics.base_size, true, false, metrics.name),
            )
            .w(gpui::relative(name_track))
            .flex_none()
            .text_size(px(metrics.base_size))
            .font_weight(gpui::FontWeight::MEDIUM),
        )
        .child(
            container_table_cell(
                *tokens,
                "container-image",
                &entry.image,
                tokens.ui.text_muted,
                true,
                fits(&entry.image, metrics.small_size, false, true, metrics.image),
            )
            .min_w_0()
            .flex_1(),
        );
    if show_namespace {
        let namespace = entry.namespace.as_deref().unwrap_or("—");
        row = row.child(
            container_table_cell(
                *tokens,
                "container-namespace",
                namespace,
                tokens.ui.text_muted,
                true,
                fits(
                    namespace,
                    metrics.small_size,
                    false,
                    false,
                    metrics.namespace,
                ),
            )
            .w(gpui::relative(CONTAINER_NAMESPACE_TRACK))
            .flex_none(),
        );
    }
    row.child(
        container_state_cell(
            tokens,
            "container-state",
            &entry.state,
            state_color,
            fits(
                &entry.state,
                metrics.small_size,
                false,
                false,
                metrics.state,
            ),
        )
        .w(gpui::relative(state_track))
        .flex_none(),
    )
    .child(
        div()
            .w(px(CONTAINER_CHECK_SLOT_WIDTH))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .when(selected, |slot| {
                slot.child(ConnectionFormView::render_lucide_icon(
                    LucideIcon::Check,
                    12.0,
                    rgb(tokens.ui.accent),
                ))
            }),
    )
}

/// One row of the pod-container picker popup: the docker table layout (name,
/// image, state) over the pod's spec-order containers. Shares the cell chrome
/// and overflow hints with [`container_table_row`] so both tables behave
/// identically; cell ids differ so popups and inline tables never collide.
#[cfg(not(target_family = "wasm"))]
pub(in crate::views) fn pod_container_table_row(
    tokens: &ThemeTokens,
    container: &oxideterm_docker::PodContainerInfo,
    running: bool,
    metrics: &ContainerCellMetrics,
    fits: &impl Fn(&str, f32, Option<f32>) -> bool,
) -> AnyElement {
    let state_color = if running {
        tokens.ui.success
    } else {
        tokens.ui.text_muted
    };
    div()
        .flex()
        .flex_row()
        .w_full()
        .items_center()
        .gap(px(tokens.spacing.two))
        .pr(px(tokens.metrics.ui_menu_inset_padding_left))
        .child(
            container_table_cell(
                *tokens,
                "pod-container-name",
                &container.name,
                tokens.ui.text,
                false,
                fits(&container.name, metrics.base_size, metrics.name),
            )
            .w(gpui::relative(0.42))
            .flex_none(),
        )
        .child(
            container_table_cell(
                *tokens,
                "pod-container-image",
                &container.image,
                tokens.ui.text_muted,
                true,
                fits(&container.image, metrics.small_size, metrics.image),
            )
            .min_w_0()
            .flex_1(),
        )
        .child(
            container_state_cell(
                tokens,
                "pod-container-state",
                &container.state,
                state_color,
                fits(&container.state, metrics.small_size, metrics.state),
            )
            .w(gpui::relative(0.18))
            .flex_none(),
        )
        .into_any_element()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum AuthSelectorContext {
    Standard,
    StandaloneSftpSecondary,
    EditProperties,
    Prompt,
    DrillDown,
    Jump,
    EtJumphost,
}

fn connection_secret_field_value(
    form: &NewConnectionForm,
    field: NewConnectionField,
) -> Option<&str> {
    // Return a view into the Entity-owned draft so rendering cannot create a
    // second credential owner before the text input builds its presentation.
    match field {
        NewConnectionField::Password => Some(&form.password),
        NewConnectionField::Passphrase => Some(&form.passphrase),
        NewConnectionField::EtJumphostPassword => Some(&form.et_jumphost_password),
        NewConnectionField::EtJumphostKeyPassphrase => Some(&form.et_jumphost_key_passphrase),
        NewConnectionField::StandaloneSftpSecondaryPassword => {
            Some(&form.standalone_sftp_secondary.password)
        }
        NewConnectionField::StandaloneSftpSecondaryPassphrase => {
            Some(&form.standalone_sftp_secondary.passphrase)
        }
        NewConnectionField::UpstreamProxyPassword => Some(&form.upstream_proxy_password),
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyPassword => {
            Some(&form.standalone_sftp_secondary.upstream_proxy_password)
        }
        NewConnectionField::JumpPassword => form
            .jump_server_form
            .as_ref()
            .map(|jump_form| jump_form.password.as_str()),
        NewConnectionField::JumpPassphrase => form
            .jump_server_form
            .as_ref()
            .map(|jump_form| jump_form.passphrase.as_str()),
        _ => None,
    }
}

fn toggle_primary_sftp_empty_password(form: &mut NewConnectionForm) {
    form.empty_password = !form.empty_password;
    form.field_focused = false;
    form.saved_password_keychain_id = None;
    form.password_from_store = false;
    form.password_loaded = true;
    form.password.zeroize();
}

fn toggle_secondary_sftp_empty_password(form: &mut NewConnectionForm) {
    let endpoint = &mut form.standalone_sftp_secondary;
    endpoint.empty_password = !endpoint.empty_password;
    endpoint.password_keychain_id = None;
    endpoint.password.zeroize();
    form.field_focused = false;
}

fn toggle_primary_sftp_password_persistence(form: &mut NewConnectionForm) {
    form.save_password = !form.save_password;
}

fn toggle_secondary_sftp_password_persistence(form: &mut NewConnectionForm) {
    form.standalone_sftp_secondary.save_password = !form.standalone_sftp_secondary.save_password;
}

fn toggle_primary_sftp_gssapi_delegation(form: &mut NewConnectionForm) {
    form.gssapi_delegate_credentials = !form.gssapi_delegate_credentials;
}

fn toggle_primary_sftp_gssapi(form: &mut NewConnectionForm) {
    form.gssapi_enabled = !form.gssapi_enabled;
}

fn toggle_secondary_sftp_gssapi(form: &mut NewConnectionForm) {
    let endpoint = &mut form.standalone_sftp_secondary;
    endpoint.gssapi_enabled = !endpoint.gssapi_enabled;
}

fn toggle_secondary_sftp_gssapi_delegation(form: &mut NewConnectionForm) {
    let endpoint = &mut form.standalone_sftp_secondary;
    endpoint.gssapi_delegate_credentials = !endpoint.gssapi_delegate_credentials;
}

mod et;

impl ConnectionFormView {
    pub(in crate::views) fn new_connection_select_anchor_id(
        select: NewConnectionSelect,
    ) -> SelectAnchorId {
        crate::views::select_anchor_id(select)
    }

    fn new_connection_select_trigger(
        &self,
        select: NewConnectionSelect,
        value: String,
        placeholder: bool,
        disabled: bool,
        cx: &App,
    ) -> Div {
        let mixed = self.mixed(select.batch_key(), cx);
        let value = if mixed {
            self.i18n.t("sessionManager.batch.mixed")
        } else {
            value
        };
        let placeholder = placeholder || mixed;
        super::super::select::select_trigger(
            self.flow.state(cx),
            &self.tokens,
            select,
            value,
            placeholder,
            disabled,
        )
    }

    fn track_new_connection_select_anchor(
        &self,
        select: NewConnectionSelect,
        trigger: impl IntoElement,
        cx: &App,
    ) -> AnyElement {
        let control = super::super::select::track_select_anchor(&self.flow, select, trigger, cx);
        if let Some(reset) = self.batch_reset(select.batch_key(), false, cx) {
            div()
                .flex()
                .items_center()
                .w_full()
                .child(div().flex_1().min_w_0().child(control))
                .child(reset)
                .into_any_element()
        } else {
            control
        }
    }

    fn open_new_connection_select_from_pointer(
        &mut self,
        select_id: NewConnectionSelect,
        cx: &mut Context<Self>,
    ) {
        // New-connection selects share browser focus-origin semantics with
        // settings selects: pointer-opened menus should not render a keyboard
        // focus-visible ring on the trigger.
        if self.connection_form_state(cx).open_select == Some(select_id) {
            self.close_new_connection_select(cx);
            return;
        }
        self.update_connection_form_state(cx, |state| {
            state.open_select = Some(select_id);
            state.select_focus_origin = Some(BrowserFocusOrigin::Pointer);
        });
    }

    pub(in crate::views) fn close_new_connection_select(&mut self, cx: &mut Context<Self>) {
        self.update_connection_form_state(cx, ConnectionFormState::close_select);
    }

    pub(in crate::views) fn clear_new_connection_select_anchor(&mut self, cx: &App) {
        // Every entry in this store belongs to the moving form viewport, so a
        // scroll can invalidate the entire set without enumerating anchor IDs.
        self.flow.anchors(cx).clear();
    }

    pub(super) fn render_connection_hint(&self, text: String) -> AnyElement {
        self.render_connection_hint_with_color(text, self.tokens.ui.text_muted)
    }

    pub(super) fn render_connection_hint_with_color(&self, text: String, color: u32) -> AnyElement {
        div()
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(color))
            .child(text)
            .into_any_element()
    }

    pub(super) fn render_agent_status(&self, available: Option<bool>) -> AnyElement {
        ssh_agent_status(&self.tokens, &self.i18n, available)
    }

    pub(super) fn render_kerberos_credentials_status(&self, available: Option<bool>) -> AnyElement {
        let (color, label) = match available {
            Some(true) => (
                self.tokens.ui.success,
                self.i18n.t("ssh.form.kerberos_credentials_available"),
            ),
            Some(false) => (
                self.tokens.ui.warning,
                self.i18n.t("ssh.form.kerberos_credentials_unavailable"),
            ),
            None => (
                self.tokens.ui.text_muted,
                self.i18n.t("ssh.form.kerberos_credentials_checking"),
            ),
        };
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .child(div().size(px(8.0)).rounded_full().bg(rgb(color)))
            .child(div().text_color(rgb(color)).child(label))
            .into_any_element()
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn render_macos_xquartz_status(
        &self,
        status: Option<crate::form_model::MacOsXQuartzStatus>,
        check_pending: bool,
        brew_copied: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::form_model::MacOsXQuartzState;

        let Some(status) = status else {
            let color = self.tokens.ui.text_muted;
            return div()
                .pb(px(8.0))
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .child(div().size(px(8.0)).rounded_full().bg(rgb(color)))
                .child(
                    div()
                        .text_color(rgb(color))
                        .child(self.i18n.t("ssh.x11.macos_checking")),
                )
                .into_any_element();
        };

        match status.state {
            MacOsXQuartzState::Ready => {
                let color = self.tokens.ui.success;
                div()
                    .pb(px(8.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .child(div().size(px(8.0)).rounded_full().bg(rgb(color)))
                    .child(
                        div()
                            .text_color(rgb(color))
                            .child(self.i18n.t("ssh.x11.macos_ready")),
                    )
                    .into_any_element()
            }
            MacOsXQuartzState::InstalledNotRunning => {
                let color = self.tokens.ui.accent;
                div()
                    .pb(px(8.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .child(div().size(px(8.0)).rounded_full().bg(rgb(color)))
                    .child(
                        div()
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.i18n.t("ssh.x11.macos_installed_not_running")),
                    )
                    .into_any_element()
            }
            MacOsXQuartzState::NotInstalled => {
                let warning = self.tokens.ui.warning;
                let chip_options = ActionChipOptions::new()
                    .height(22.0)
                    .padding_x(8.0)
                    .font_size(self.tokens.metrics.ui_text_xs)
                    .radius(ButtonRadius::Sm)
                    .icon_gap(4.0)
                    .idle_text_tone(ActionChipTextTone::Primary)
                    .hover_border_accent(true);
                let chip_icon_color = action_chip_foreground(&self.tokens, chip_options);
                let recheck_options = chip_options.disabled(check_pending);
                let recheck_icon_color = action_chip_foreground(&self.tokens, recheck_options);
                let copied_options = chip_options.active(brew_copied);
                let copied_icon_color = action_chip_foreground(&self.tokens, copied_options);

                let download_chip = action_chip(
                    &self.tokens,
                    self.i18n.t("ssh.x11.macos_download_xquartz"),
                    Some(Self::render_lucide_icon(
                        LucideIcon::ExternalLink,
                        11.0,
                        chip_icon_color,
                    )),
                    chip_options,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_this, _event, _window, cx| {
                        cx.open_url(crate::form_model::XQUARTZ_DOWNLOAD_URL);
                        cx.stop_propagation();
                    }),
                );

                let recheck_chip = action_chip(
                    &self.tokens,
                    self.i18n.t("ssh.x11.macos_recheck"),
                    Some(Self::render_lucide_icon(
                        LucideIcon::RefreshCw,
                        11.0,
                        recheck_icon_color,
                    )),
                    recheck_options,
                )
                .when(!check_pending, |chip| {
                    chip.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.ensure_macos_xquartz_status(true, cx);
                            cx.stop_propagation();
                        }),
                    )
                });

                div()
                    .pb(px(8.0))
                    .child(
                        div()
                            .rounded(px(self.tokens.radii.sm))
                            .border_1()
                            .border_color(rgba((warning << 8) | 0x4d))
                            .bg(rgba((warning << 8) | 0x12))
                            .px(px(10.0))
                            .py(px(8.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .child(div().size(px(8.0)).rounded_full().bg(rgb(warning)))
                                    .child(
                                        div()
                                            .text_color(rgb(warning))
                                            .child(self.i18n.t("ssh.x11.macos_not_installed")),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(download_chip)
                                    .when(status.homebrew_available, |row| {
                                        let label = if brew_copied {
                                            self.i18n.t("ssh.x11.macos_copied")
                                        } else {
                                            self.i18n.t("ssh.x11.macos_copy_brew_command")
                                        };
                                        let icon = if brew_copied {
                                            LucideIcon::Check
                                        } else {
                                            LucideIcon::Copy
                                        };
                                        row.child(
                                            action_chip(
                                                &self.tokens,
                                                label,
                                                Some(Self::render_lucide_icon(
                                                    icon,
                                                    11.0,
                                                    copied_icon_color,
                                                )),
                                                copied_options,
                                            )
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _event, _window, cx| {
                                                    this.copy_macos_xquartz_brew_command(cx);
                                                    cx.stop_propagation();
                                                }),
                                            ),
                                        )
                                    })
                                    .child(recheck_chip),
                            ),
                    )
                    .into_any_element()
            }
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn render_windows_x11_status(
        &self,
        status: Option<crate::form_model::WindowsX11Status>,
        check_pending: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::form_model::{WindowsX11RuntimeSource, WindowsX11State};

        let Some(status) = status else {
            let color = self.tokens.ui.text_muted;
            return div()
                .pb(px(8.0))
                .flex()
                .items_center()
                .gap_2()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .child(div().size(px(8.0)).rounded_full().bg(rgb(color)))
                .child(
                    div()
                        .text_color(rgb(color))
                        .child(self.i18n.t("ssh.x11.windows_checking")),
                )
                .into_any_element();
        };

        match status.state {
            WindowsX11State::Ready(source) => {
                let (dot_color, text_color, message_key) = match source {
                    WindowsX11RuntimeSource::ManagedPlugin => (
                        self.tokens.ui.success,
                        self.tokens.ui.success,
                        "ssh.x11.windows_ready_plugin",
                    ),
                    WindowsX11RuntimeSource::ExternalDisplay => (
                        self.tokens.ui.success,
                        self.tokens.ui.success,
                        "ssh.x11.windows_ready_display",
                    ),
                    WindowsX11RuntimeSource::ExternalLocalZero => (
                        self.tokens.ui.success,
                        self.tokens.ui.success,
                        "ssh.x11.windows_ready_local_server",
                    ),
                    WindowsX11RuntimeSource::SystemVcXsrv => (
                        self.tokens.ui.accent,
                        self.tokens.ui.text_muted,
                        "ssh.x11.windows_ready_system_vcxsrv",
                    ),
                    WindowsX11RuntimeSource::SystemXming => (
                        self.tokens.ui.accent,
                        self.tokens.ui.text_muted,
                        "ssh.x11.windows_ready_system_xming",
                    ),
                };
                div()
                    .pb(px(8.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .child(div().size(px(8.0)).rounded_full().bg(rgb(dot_color)))
                    .child(
                        div()
                            .text_color(rgb(text_color))
                            .child(self.i18n.t(message_key)),
                    )
                    .into_any_element()
            }
            WindowsX11State::PluginNeedsAttention | WindowsX11State::NotInstalled => {
                let warning = self.tokens.ui.warning;
                let chip_options = ActionChipOptions::new()
                    .height(22.0)
                    .padding_x(8.0)
                    .font_size(self.tokens.metrics.ui_text_xs)
                    .radius(ButtonRadius::Sm)
                    .icon_gap(4.0)
                    .idle_text_tone(ActionChipTextTone::Primary)
                    .hover_border_accent(true);
                let chip_icon_color = action_chip_foreground(&self.tokens, chip_options);
                let recheck_options = chip_options.disabled(check_pending);
                let recheck_icon_color = action_chip_foreground(&self.tokens, recheck_options);

                let (message, plugin_action_label) = if status.state
                    == WindowsX11State::PluginNeedsAttention
                {
                    (
                        self.plugin_requirement_message("com.oxideterm.x11.vcxsrv", "VcXsrv", cx),
                        self.i18n.t("remote_desktop.manage_plugin"),
                    )
                } else {
                    (
                        self.i18n.t("ssh.x11.windows_not_installed"),
                        self.i18n.t("ssh.x11.windows_install_plugin"),
                    )
                };

                let plugin_chip = action_chip(
                    &self.tokens,
                    plugin_action_label,
                    Some(Self::render_lucide_icon(
                        LucideIcon::Puzzle,
                        11.0,
                        chip_icon_color,
                    )),
                    chip_options,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, window, cx| {
                        this.close_new_connection_form(window, cx);
                        this.request(FormAction::OpenX11Plugin, Some(window), cx);
                        cx.stop_propagation();
                    }),
                );

                let recheck_chip = action_chip(
                    &self.tokens,
                    self.i18n.t("ssh.x11.macos_recheck"),
                    Some(Self::render_lucide_icon(
                        LucideIcon::RefreshCw,
                        11.0,
                        recheck_icon_color,
                    )),
                    recheck_options,
                )
                .when(!check_pending, |chip| {
                    chip.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.ensure_windows_x11_status(true, cx);
                            cx.stop_propagation();
                        }),
                    )
                });

                div()
                    .pb(px(8.0))
                    .child(
                        div()
                            .rounded(px(self.tokens.radii.sm))
                            .border_1()
                            .border_color(rgba((warning << 8) | 0x4d))
                            .bg(rgba((warning << 8) | 0x12))
                            .px(px(10.0))
                            .py(px(8.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .child(div().size(px(8.0)).rounded_full().bg(rgb(warning)))
                                    .child(div().text_color(rgb(warning)).child(message)),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(plugin_chip)
                                    .child(recheck_chip),
                            ),
                    )
                    .into_any_element()
            }
        }
    }

    pub(super) fn render_prompt_feedback_box(&self, message: String, success: bool) -> AnyElement {
        let feedback_color = if success {
            self.tokens.ui.success
        } else {
            self.tokens.ui.error
        };
        div()
            .rounded(px(self.tokens.radii.sm))
            .border_1()
            .border_color(rgba(
                (feedback_color << 8) | TAURI_PROMPT_FEEDBACK_BORDER_ALPHA,
            ))
            .bg(rgba((feedback_color << 8) | TAURI_PROMPT_FEEDBACK_ALPHA))
            .px(px(self.tokens.spacing.three))
            .py(px(self.tokens.spacing.two))
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(feedback_color))
            .child(message)
            .into_any_element()
    }

    pub(in crate::views) fn render_connection_field(
        &self,
        label: String,
        value: &str,
        placeholder: String,
        field: NewConnectionField,
        secret: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let secret_visible = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .and_then(|form| connection_secret_field_visible(form, field));
        let input = self.render_connection_input(
            value,
            placeholder,
            field,
            secret && !secret_visible.unwrap_or(false),
            cx,
        );
        let control = if secret {
            self.render_connection_secret_visibility(input, field, secret_visible, cx)
        } else {
            input
        };

        form_field(&self.tokens, label, control)
    }

    pub(super) fn render_connection_multiline_field(
        &self,
        label: String,
        value: &str,
        placeholder: String,
        field: NewConnectionField,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let placeholder = self.batch_placeholder(field, placeholder, cx);
        let target = ConnectionsInput::Form(field);
        let focused = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .is_some_and(|form| form.field_focused && form.focused_field == field);
        let Some(frame) = self.frame(target, cx) else {
            return div().into_any_element();
        };
        let marked_range = frame.marked_range;
        let selection = frame.selected_range;
        let caret_visible = frame.caret_visible;
        let showing_placeholder = value.is_empty() && marked_range.is_none();
        let display = if showing_placeholder {
            placeholder
        } else {
            frame
                .notes_with_composition
                .unwrap_or_else(|| value.to_owned())
        };
        let theme = self.tokens.ui;
        let mut textarea = div()
            .w_auto()
            .min_w_full()
            .flex_shrink_0()
            .whitespace_nowrap()
            .min_h(px(CONNECTION_NOTES_MIN_HEIGHT))
            .px(px(self.tokens.metrics.ui_control_padding_x))
            .py(px(CONNECTION_NOTES_VERTICAL_PADDING))
            .flex()
            .flex_col()
            .items_start()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(if focused {
                rgb(theme.accent)
            } else {
                rgb(theme.border)
            })
            .bg(rgba((theme.bg << 8) | 0x80))
            .cursor(CursorStyle::IBeam)
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .line_height(px(CONNECTION_NOTES_LINE_HEIGHT))
            .text_color(if showing_placeholder {
                rgb(theme.text_muted)
            } else {
                rgb(theme.text)
            });
        let lines = settings_multiline_line_ranges(&display);
        for (index, (line_range, line_text)) in lines.iter().enumerate() {
            let is_last_line = index + 1 == lines.len();
            let local_marked_range = marked_range.as_ref().and_then(|marked| {
                let start = marked.start.max(line_range.start);
                let end = marked.end.min(line_range.end);
                (start < end).then_some(start - line_range.start..end - line_range.start)
            });
            let (line_selection, line_caret) = if showing_placeholder || marked_range.is_some() {
                (None, None)
            } else {
                settings_multiline_line_selection(selection.as_ref(), line_range)
            };
            let segments = if showing_placeholder {
                div().child(line_text.as_str().to_string())
            } else if let Some(marked_range) = local_marked_range {
                text_input_value_segments_with_marked_range(&self.tokens, line_text, marked_range)
            } else {
                text_input_value_segments(
                    &self.tokens,
                    line_text,
                    false,
                    line_selection,
                    line_caret,
                    caret_visible,
                )
            };
            textarea = textarea.child(
                div()
                    .w_full()
                    .min_w_0()
                    .h(px(CONNECTION_NOTES_LINE_HEIGHT))
                    .min_h(px(CONNECTION_NOTES_LINE_HEIGHT))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .flex()
                    .items_center()
                    .when(focused && showing_placeholder && index == 0, |line| {
                        line.child(text_caret(&self.tokens, caret_visible))
                    })
                    .child(segments)
                    .when(
                        focused
                            && is_last_line
                            && !showing_placeholder
                            && selection.is_none()
                            && marked_range.is_none(),
                        |line| line.child(text_caret(&self.tokens, caret_visible)),
                    ),
            );
        }
        form_field(
            &self.tokens,
            label,
            self.settings_multiline_input_viewport(
                target,
                self.finish_connection_input(textarea, field, cx),
                cx,
            ),
        )
    }

    pub(super) fn render_connection_notes_fields(
        &self,
        notes: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Notes are ordinary metadata; the warning keeps credentials in protected fields.
        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(self.render_connection_multiline_field(
                self.i18n.t("ssh.form.notes"),
                notes,
                self.i18n.t("ssh.form.notes_placeholder"),
                NewConnectionField::Notes,
                cx,
            ))
            .child(self.render_connection_hint(self.i18n.t("ssh.form.notes_hint")))
            .into_any_element()
    }

    pub(super) fn render_connection_secret_field(
        &self,
        label: String,
        placeholder: String,
        field: NewConnectionField,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((input, secret_visible)) =
            self.render_connection_secret_input(placeholder, field, cx)
        else {
            return div().into_any_element();
        };
        let control = self.render_connection_secret_visibility(input, field, secret_visible, cx);
        form_field(&self.tokens, label, control)
    }

    fn render_connection_secret_input(
        &self,
        placeholder: String,
        field: NewConnectionField,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, Option<bool>)> {
        let form = self.connection_form_state(cx).form.as_ref()?;
        let use_empty = match field {
            NewConnectionField::Password => {
                form.empty_password
                    && (form.auth_tab == SshAuthTab::Password
                        || matches!(
                            form.transport,
                            NewConnectionTransport::Rdp
                                | NewConnectionTransport::Vnc
                                | NewConnectionTransport::Spice
                        ))
            }
            NewConnectionField::StandaloneSftpSecondaryPassword => {
                form.standalone_sftp_secondary.empty_password
            }
            NewConnectionField::JumpPassword => form
                .jump_server_form
                .as_ref()
                .is_some_and(|jump| jump.empty_password),
            _ => false,
        };
        if use_empty {
            let input = oxideterm_gpui_ui::text_input(
                &self.tokens,
                TextInputView {
                    value: "",
                    placeholder,
                    focused: false,
                    caret_visible: false,
                    secret: true,
                    selected_all: false,
                    selected_range: None,
                    marked_text: None,
                },
            );
            return Some((div().opacity(0.5).child(input).into_any_element(), None));
        }
        let value = connection_secret_field_value(form, field)?;
        let visible = connection_secret_field_visible(form, field);
        Some((
            self.render_connection_input(value, placeholder, field, !visible.unwrap_or(false), cx),
            visible,
        ))
    }

    fn secret_visibility_button_size(&self) -> f32 {
        (self.tokens.metrics.ui_control_height - 6.0).clamp(20.0, SECRET_VISIBILITY_BUTTON_SIZE)
    }

    fn mount_secret_visibility_button(&self, input: AnyElement, button: Div) -> AnyElement {
        div()
            .relative()
            .child(input)
            .child(
                // Center vertically across compact/comfortable/spacious control heights.
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(SECRET_VISIBILITY_BUTTON_OFFSET))
                    .flex()
                    .items_center()
                    .child(button),
            )
            .into_any_element()
    }

    fn render_connection_secret_visibility(
        &self,
        input: AnyElement,
        field: NewConnectionField,
        secret_visible: Option<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(visible) = secret_visible {
            let icon = if visible {
                LucideIcon::EyeOff
            } else {
                LucideIcon::Eye
            };
            let button = self.workspace_icon_action_button(
                icon,
                SECRET_VISIBILITY_ICON_SIZE,
                rgb(self.tokens.ui.text_muted),
                IconButtonOptions {
                    hover_background: Some(rgba((self.tokens.ui.bg_hover << 8) | 0x99)),
                    ..IconButtonOptions::opaque_toolbar(
                        self.secret_visibility_button_size(),
                        ButtonRadius::Sm,
                    )
                },
                move |this, _event, _window, cx| {
                    let toggled = this.update_connection_form_state(cx, |state| {
                        state.form.as_mut().is_some_and(|form| {
                            toggle_connection_secret_field_visibility(form, field)
                        })
                    });
                    if toggled {
                        cx.notify();
                    }
                    cx.stop_propagation();
                },
                cx,
            );
            self.mount_secret_visibility_button(input, button)
        } else {
            input
        }
    }

    pub(super) fn render_edit_saved_password_field(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((input, _)) = self.render_connection_secret_input(
            self.i18n
                .t("sessionManager.edit_properties.password_placeholder"),
            NewConnectionField::Password,
            cx,
        ) else {
            return div().into_any_element();
        };
        let Some(form) = self.connection_form_state(cx).form.as_ref() else {
            return div().into_any_element();
        };
        if self.environment.browser.is_some() {
            return form_field(&self.tokens, self.i18n.t("ssh.form.password"), input);
        }
        let loading = form.password_load_id.is_some();
        let error = form.password_load_error;
        let button_size = self.secret_visibility_button_size();
        let button = if loading {
            oxideterm_gpui_ui::button::icon_button(
                &self.tokens,
                self.render_loading_icon(
                    "saved-password-loading",
                    SECRET_VISIBILITY_ICON_SIZE,
                    rgb(self.tokens.ui.text_muted),
                ),
                IconButtonOptions {
                    loading: true,
                    ..IconButtonOptions::opaque_toolbar(button_size, ButtonRadius::Sm)
                },
            )
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        } else {
            self.workspace_icon_action_button(
                LucideIcon::Eye,
                SECRET_VISIBILITY_ICON_SIZE,
                rgb(self.tokens.ui.text_muted),
                IconButtonOptions {
                    hover_background: Some(rgba((self.tokens.ui.bg_hover << 8) | 0x99)),
                    ..IconButtonOptions::opaque_toolbar(button_size, ButtonRadius::Sm)
                },
                |this, _, _, cx| {
                    this.reveal_edit_saved_password(cx);
                    cx.stop_propagation();
                },
                cx,
            )
        };
        let control = self.mount_secret_visibility_button(input, button);
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(form_field(
                &self.tokens,
                self.i18n.t("sessionManager.edit_properties.saved_password"),
                control,
            ))
            .when_some(error, |this, error| {
                this.child(self.render_connection_hint_with_color(
                    self.i18n.t(error.message_key()),
                    self.tokens.ui.error,
                ))
            })
            .into_any_element()
    }

    fn reveal_edit_saved_password(&mut self, cx: &mut Context<Self>) {
        self.request(FormAction::RevealSavedPassword, None, cx);
    }

    pub(super) fn render_connection_field_with_browse(
        &self,
        label: String,
        value: &str,
        placeholder: String,
        field: NewConnectionField,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.environment.browser.is_some() {
            return form_field(
                &self.tokens,
                label,
                self.render_connection_input(value, placeholder, field, false, cx),
            );
        }
        form_field(
            &self.tokens,
            label,
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .child(self.render_connection_input(value, placeholder, field, false, cx)),
                )
                .child(
                    // Tauri browse controls are outline Buttons beside the
                    // path input. Keep this modal-form action on the shared
                    // toolbar primitive so disabled/focus behavior can be
                    // centralized with other form buttons.
                    self.workspace_toolbar_action_button(
                        self.i18n.t("sessionManager.edit_properties.browse"),
                        None,
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                ..ButtonOptions::default()
                            },
                            ..ToolbarButtonOptions::default()
                        },
                        cx.listener(move |this, _event, _window, cx| {
                            this.close_new_connection_select(cx);
                            this.pick_new_connection_path(field, cx);
                            cx.stop_propagation();
                        }),
                    ),
                ),
        )
    }

    pub(super) fn render_connection_group_select(
        &self,
        label: String,
        value: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = super::super::select::group_select(
            &self.flow,
            &self.dispatch,
            &self.tokens,
            &self.i18n,
            label,
            value,
            cx,
        );
        self.batch_input(input, NewConnectionField::Group, cx)
    }

    pub(super) fn set_new_connection_group(&mut self, group: String, cx: &mut Context<Self>) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.assign("group");
                form.group = group;
                form.field_focused = false;
                form.selected_field = None;
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn render_managed_key_select(
        &self,
        label: String,
        selected_id: &str,
        jump_form: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let select_id = if jump_form {
            NewConnectionSelect::JumpManagedKey
        } else {
            NewConnectionSelect::ManagedKey
        };
        self.render_managed_key_select_for_target(label, selected_id, select_id, cx)
    }

    pub(super) fn offers_login_credentials(&self, cx: &Context<Self>) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            let state = self.connection_form_state(cx);
            self.environment.browser.is_none()
                && state.drill_down_parent_node_id.is_none()
                && state.mode() != NewConnectionFormMode::SavedConnectionPrompt
                && state.form.as_ref().is_some_and(|form| {
                    matches!(
                        form.transport,
                        NewConnectionTransport::Ssh
                            | NewConnectionTransport::Mosh
                            | NewConnectionTransport::StandaloneSftp
                    ) && form.discovery_origin.is_none()
                        && (form.transport != NewConnectionTransport::Ssh
                            || form.standalone_connection_id.is_none())
                })
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = cx;
            false
        }
    }

    pub(super) fn render_connection_credential_select(
        &self,
        select: NewConnectionSelect,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let login = matches!(
            select,
            NewConnectionSelect::LoginCredential
                | NewConnectionSelect::JumpLoginCredential
                | NewConnectionSelect::SecondaryLoginCredential
        );
        if !login
            && self
                .connection_form_state(cx)
                .form
                .as_ref()
                .is_none_or(|form| form.transport != NewConnectionTransport::Ssh)
        {
            return div().into_any_element();
        }
        let jump = matches!(
            select,
            NewConnectionSelect::JumpLoginCredential | NewConnectionSelect::JumpTotp
        );
        let (entries, empty, unavailable, title) = if login {
            (
                &self.environment.login_credentials,
                "settings_view.ssh_login.independent",
                "settings_view.ssh_login.unavailable",
                "settings_view.ssh_login.connection_label",
            )
        } else {
            (
                &self.environment.totp,
                "settings_view.totp.none",
                "settings_view.totp.unavailable",
                "settings_view.totp.connection_label",
            )
        };
        let id = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .and_then(|form| {
                if select == NewConnectionSelect::SecondaryLoginCredential {
                    form.standalone_sftp_secondary
                        .shared_credential_id
                        .as_deref()
                } else if jump {
                    form.jump_server_form.as_ref().and_then(|hop| {
                        if login {
                            hop.shared_credential_id.as_deref()
                        } else {
                            hop.totp_credential_id.as_deref()
                        }
                    })
                } else {
                    if login {
                        form.shared_credential_id.as_deref()
                    } else {
                        form.totp_credential_id.as_deref()
                    }
                }
            });
        let label = id
            .map(|id| {
                entries
                    .iter()
                    .find(|entry| entry.id == id)
                    .map(|entry| entry.name.clone())
                    .unwrap_or_else(|| self.i18n.t(unavailable))
            })
            .unwrap_or_else(|| self.i18n.t(empty));
        #[cfg(not(target_family = "wasm"))]
        if login
            && self
                .connection_form_state(cx)
                .form
                .as_ref()
                .is_some_and(|form| form.discovery_origin.is_some())
        {
            // The source editor owns this selection. The target form can only display the authorized name.
            return form_field(
                &self.tokens,
                self.i18n.t(title),
                self.new_connection_select_trigger(select, label, false, true, cx),
            )
            .into_any_element();
        }
        let trigger = self
            .new_connection_select_trigger(select, label, id.is_none(), false, cx)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.update_connection_form_state(cx, |state| {
                        if let Some(form) = &mut state.form {
                            form.field_focused = false;
                            form.selected_field = None;
                        }
                    });
                    this.open_new_connection_select_from_pointer(select, cx);
                    this.request(FormAction::FocusForm, Some(window), cx);
                    cx.stop_propagation();
                }),
            );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(form_field(
                &self.tokens,
                self.i18n.t(title),
                self.track_new_connection_select_anchor(select, trigger, cx),
            ))
            .when(!login, |view| {
                view.child(
                    self.render_connection_hint(self.i18n.t("settings_view.totp.connection_hint")),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_standalone_sftp_secondary_managed_key_select(
        &self,
        label: String,
        selected_id: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_managed_key_select_for_target(
            label,
            selected_id,
            NewConnectionSelect::StandaloneSftpSecondaryManagedKey,
            cx,
        )
    }

    fn render_managed_key_select_for_target(
        &self,
        label: String,
        selected_id: &str,
        select_id: NewConnectionSelect,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let keys = self.environment.keys.clone();
        let selected_key = (!selected_id.trim().is_empty())
            .then(|| keys.iter().find(|key| key.id == selected_id).cloned())
            .flatten();
        let selected_label = if selected_id.trim().is_empty() {
            self.i18n.t("ssh.form.managed_key_placeholder")
        } else {
            selected_key
                .as_ref()
                .map(|key| key.name.clone())
                .unwrap_or_else(|| selected_id.to_string())
        };
        let trigger = self
            .new_connection_select_trigger(
                select_id,
                selected_label,
                selected_id.trim().is_empty(),
                keys.is_empty(),
                cx,
            )
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, window, cx| {
                    if this.environment.keys.clone().is_empty() {
                        cx.stop_propagation();
                        return;
                    }
                    this.update_connection_form_state(cx, |state| {
                        if let Some(form) = state.form.as_mut() {
                            form.field_focused = false;
                            form.selected_field = None;
                        }
                    });
                    this.request(FormAction::ClearComposition, None, cx);
                    this.open_new_connection_select_from_pointer(select_id, cx);
                    this.request(FormAction::FocusForm, Some(window), cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );

        #[cfg(not(target_family = "wasm"))]
        let theme = self.tokens.ui;
        let control_row = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.track_new_connection_select_anchor(select_id, trigger, cx)),
            );

        #[cfg(not(target_family = "wasm"))]
        let mut control_row = control_row;
        // The browser catalog carries key metadata, not the public key itself.
        #[cfg(not(target_family = "wasm"))]
        if let Some(key) = selected_key {
            let public_key = key.public_key;
            control_row = control_row.child(self.workspace_icon_action_button(
                LucideIcon::Copy,
                14.0,
                rgb(theme.text),
                IconButtonOptions {
                    has_background: self.environment.panel_glass,
                    background: Some(rgb(theme.bg_panel)),
                    hover_background: Some(rgb(theme.bg_hover)),
                    ..IconButtonOptions::opaque_toolbar(32.0, ButtonRadius::Md)
                },
                move |_this, _event, _window, cx| {
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(public_key.clone()));
                    cx.stop_propagation();
                },
                cx,
            ));
        }

        #[cfg(not(target_family = "wasm"))]
        let mut field_body = div().w_full().min_w_0().flex().flex_col().gap(px(8.0));
        #[cfg(target_family = "wasm")]
        let field_body = div().w_full().min_w_0().flex().flex_col().gap(px(8.0));

        #[cfg(not(target_family = "wasm"))]
        if self.environment.browser.is_none() {
            let open = self.quick_key_gen_target == Some(select_id);
            control_row = control_row.child(
                oxideterm_gpui_ui::button::toolbar_button(
                    &self.tokens,
                    self.i18n.t("ssh.form.generate_key"),
                    Some(Self::render_lucide_icon(
                        LucideIcon::KeyRound,
                        13.0,
                        rgb(if open { theme.accent } else { theme.text }),
                    )),
                    ToolbarButtonOptions {
                        button: ButtonOptions {
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Sm,
                            radius: ButtonRadius::Md,
                            disabled: self.quick_key_gen_pending,
                        },
                        height: Some(32.0),
                        padding_x: Some(10.0),
                        font_size: Some(self.tokens.metrics.ui_text_xs),
                        ..ToolbarButtonOptions::default()
                    },
                )
                .flex_none()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        if this.quick_key_gen_pending {
                            cx.stop_propagation();
                            return;
                        }
                        this.quick_key_gen_target = if this.quick_key_gen_target == Some(select_id)
                        {
                            None
                        } else {
                            Some(select_id)
                        };
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
            );
        }

        #[cfg(not(target_family = "wasm"))]
        {
            field_body = field_body.child(control_row);
            if self.environment.browser.is_none() && self.quick_key_gen_target == Some(select_id) {
                use oxideterm_connections::SshKeyGenerationAlgorithm as Alg;
                let selected_alg = self.quick_key_gen_algorithm;
                let pending = self.quick_key_gen_pending;
                let mut alg_bar = div()
                    .w_full()
                    .pl(px(10.0))
                    .border_l_2()
                    .border_color(rgba((theme.accent << 8) | 0x66))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0));
                for (alg, label) in [
                    (Alg::Ed25519, "Ed25519"),
                    (Alg::EcdsaP256, "ECDSA P-256"),
                    (Alg::Rsa4096, "RSA 4096"),
                ] {
                    let active = alg == selected_alg;
                    alg_bar = alg_bar.child(
                        div()
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(self.tokens.radii.sm))
                            .border_1()
                            .border_color(if active {
                                rgb(theme.accent)
                            } else {
                                rgb(theme.border)
                            })
                            .bg(if active {
                                rgba((theme.accent << 8) | 0x1f)
                            } else {
                                rgb(theme.bg_panel)
                            })
                            .flex()
                            .items_center()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(if active {
                                rgb(theme.accent)
                            } else {
                                rgb(theme.text_muted)
                            })
                            .when(!pending, |el| {
                                el.cursor_pointer().on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.quick_key_gen_algorithm = alg;
                                        cx.stop_propagation();
                                        cx.notify();
                                    }),
                                )
                            })
                            .child(label),
                    );
                }
                alg_bar = alg_bar.child(
                    oxideterm_gpui_ui::button::toolbar_button(
                        &self.tokens,
                        if pending {
                            self.i18n.t("modals.managed_key.generate.generating")
                        } else {
                            self.i18n.t("ssh.form.generate_key_confirm")
                        },
                        None,
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Default,
                                size: ButtonSize::Sm,
                                radius: ButtonRadius::Sm,
                                disabled: pending,
                            },
                            height: Some(26.0),
                            padding_x: Some(10.0),
                            font_size: Some(self.tokens.metrics.ui_text_xs),
                            ..ToolbarButtonOptions::default()
                        },
                    )
                    .ml_auto()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            if this.quick_key_gen_pending {
                                cx.stop_propagation();
                                return;
                            }
                            this.quick_key_gen_pending = true;
                            let algorithm = this.quick_key_gen_algorithm;
                            this.request(
                                FormAction::GenerateManagedKey {
                                    target: select_id,
                                    algorithm,
                                },
                                Some(window),
                                cx,
                            );
                            this.quick_key_gen_pending = false;
                            this.quick_key_gen_target = None;
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ),
                );
                field_body = field_body.child(alg_bar);
            }
        }
        #[cfg(target_family = "wasm")]
        let field_body = field_body.child(control_row);

        form_field(&self.tokens, label, field_body).into_any_element()
    }

    pub(super) fn render_jump_saved_connection_select(
        &self,
        selected_id: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let connections = &self.environment.connections;
        let selected_label = if selected_id.trim().is_empty() {
            self.i18n.t("ssh.form.proxy_jump_saved_connection_custom")
        } else {
            connections
                .iter()
                .find(|connection| connection.id == selected_id)
                .map(|connection| {
                    format!(
                        "{} · {}@{}:{}",
                        connection.name, connection.username, connection.host, connection.port
                    )
                })
                .unwrap_or_else(|| selected_id.to_string())
        };
        let trigger = self
            .new_connection_select_trigger(
                NewConnectionSelect::JumpSavedConnection,
                selected_label,
                selected_id.trim().is_empty(),
                false,
                cx,
            )
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, window, cx| {
                    this.update_connection_form_state(cx, |state| {
                        if let Some(form) = state.form.as_mut() {
                            form.field_focused = false;
                            form.selected_field = None;
                        }
                    });
                    this.request(FormAction::ClearComposition, None, cx);
                    this.open_new_connection_select_from_pointer(
                        NewConnectionSelect::JumpSavedConnection,
                        cx,
                    );
                    this.request(FormAction::FocusForm, Some(window), cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );

        form_field(
            &self.tokens,
            self.i18n.t("ssh.form.proxy_jump_saved_connection"),
            self.track_new_connection_select_anchor(
                NewConnectionSelect::JumpSavedConnection,
                trigger,
                cx,
            ),
        )
        .into_any_element()
    }

    pub(super) fn render_remote_desktop_ssh_gateway_select(
        &self,
        selected_id: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let connections = &self.environment.connections;
        let selected_connection = selected_id.and_then(|selected_id| {
            connections
                .iter()
                .find(|connection| connection.id == selected_id)
        });
        let selected_label = match (selected_id, selected_connection) {
            (_, Some(connection)) => format!(
                "{} · {}@{}:{}",
                connection.name, connection.username, connection.host, connection.port
            ),
            (Some(_), None) => self
                .i18n
                .t("modals.new_connection.remote_desktop_ssh_gateway_missing"),
            (None, None) => self
                .i18n
                .t("modals.new_connection.remote_desktop_ssh_gateway_direct"),
        };
        let unavailable = connections.is_empty() && selected_id.is_none();
        let trigger = self
            .new_connection_select_trigger(
                NewConnectionSelect::RemoteDesktopSshGateway,
                selected_label,
                selected_id.is_none(),
                unavailable,
                cx,
            )
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, window, cx| {
                    let gateway_selected = this
                        .connection_form_state(cx)
                        .form
                        .as_ref()
                        .is_some_and(|form| {
                            form.remote_desktop_ssh_gateway_connection_id.is_some()
                        });
                    if this.environment.connections.is_empty() && !gateway_selected {
                        cx.stop_propagation();
                        return;
                    }
                    this.update_connection_form_state(cx, |state| {
                        if let Some(form) = state.form.as_mut() {
                            form.field_focused = false;
                            form.selected_field = None;
                        }
                    });
                    this.request(FormAction::ClearComposition, None, cx);
                    this.open_new_connection_select_from_pointer(
                        NewConnectionSelect::RemoteDesktopSshGateway,
                        cx,
                    );
                    this.request(FormAction::FocusForm, Some(window), cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );

        // The surrounding route section owns the label and explanatory copy.
        self.track_new_connection_select_anchor(
            NewConnectionSelect::RemoteDesktopSshGateway,
            trigger,
            cx,
        )
    }

    pub(super) fn set_new_connection_managed_key(
        &mut self,
        select_id: NewConnectionSelect,
        key_id: String,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                match select_id {
                    NewConnectionSelect::ManagedKey => {
                        form.managed_key_id = key_id;
                        form.focused_field = NewConnectionField::ManagedKeyId;
                    }
                    NewConnectionSelect::StandaloneSftpSecondaryManagedKey => {
                        form.standalone_sftp_secondary.managed_key_id = key_id;
                        form.focused_field =
                            NewConnectionField::StandaloneSftpSecondaryManagedKeyId;
                    }
                    NewConnectionSelect::JumpManagedKey => {
                        let Some(jump_form) = form.jump_server_form.as_mut() else {
                            return;
                        };
                        jump_form.managed_key_id = key_id;
                        form.focused_field = NewConnectionField::JumpManagedKeyId;
                    }
                    NewConnectionSelect::Group
                    | NewConnectionSelect::LoginCredential
                    | NewConnectionSelect::JumpLoginCredential
                    | NewConnectionSelect::SecondaryLoginCredential
                    | NewConnectionSelect::Totp
                    | NewConnectionSelect::JumpTotp
                    | NewConnectionSelect::KeyAuthSource
                    | NewConnectionSelect::StandaloneSftpSecondaryKeyAuthSource
                    | NewConnectionSelect::JumpSavedConnection
                    | NewConnectionSelect::TunnelHost
                    | NewConnectionSelect::RemoteDesktopSshGateway
                    | NewConnectionSelect::JumpKeyAuthSource
                    | NewConnectionSelect::UpstreamProxyPolicy
                    | NewConnectionSelect::UpstreamProxyProtocol
                    | NewConnectionSelect::UpstreamProxyAuth
                    | NewConnectionSelect::StandaloneSftpSecondaryUpstreamProxyPolicy
                    | NewConnectionSelect::StandaloneSftpSecondaryUpstreamProxyProtocol
                    | NewConnectionSelect::StandaloneSftpSecondaryUpstreamProxyAuth
                    | NewConnectionSelect::LocalShell
                    | NewConnectionSelect::SerialPort
                    | NewConnectionSelect::ContainerEngine
                    | NewConnectionSelect::ContainerNamespace
                    | NewConnectionSelect::ContainerPodContainer
                    | NewConnectionSelect::BleAdapter
                    | NewConnectionSelect::SerialDataBits
                    | NewConnectionSelect::SerialStopBits
                    | NewConnectionSelect::SerialParity
                    | NewConnectionSelect::SerialFlowControl
                    | NewConnectionSelect::SshTerm
                    | NewConnectionSelect::TerminalEncoding
                    | NewConnectionSelect::TerminalEmulationMode
                    | NewConnectionSelect::TerminalBackspaceSequence
                    | NewConnectionSelect::TerminalDeleteSequence
                    | NewConnectionSelect::TelnetInputLineEnding
                    | NewConnectionSelect::TelnetOutputLineEnding
                    | NewConnectionSelect::BleInputLineEnding
                    | NewConnectionSelect::BleOutputLineEnding
                    | NewConnectionSelect::BleSendMode
                    | NewConnectionSelect::BleDisplayMode
                    | NewConnectionSelect::TerminalSemanticScheme
                    | NewConnectionSelect::TerminalHighlightRuleSet
                    | NewConnectionSelect::SftpOnConnect
                    | NewConnectionSelect::TerminalSessionLogPolicy
                    | NewConnectionSelect::TerminalBellPolicy
                    | NewConnectionSelect::X11ForwardingMode
                    | NewConnectionSelect::X11UntrustedTimeout
                    | NewConnectionSelect::PrimaryActionMenu => return,
                }
                form.field_focused = false;
                form.selected_field = None;
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn clear_new_connection_jump_saved_connection(&mut self, cx: &mut Context<Self>) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                if let Some(jump_form) = form.jump_server_form.as_mut() {
                    jump_form.saved_connection_id.clear();
                }
                form.field_focused = false;
                form.selected_field = None;
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_jump_saved_connection(
        &mut self,
        connection_id: String,
        cx: &mut Context<Self>,
    ) {
        let selected_connection = self
            .environment
            .connections
            .iter()
            .find(|connection| connection.id == connection_id);
        if let Some(connection) = selected_connection {
            self.update_connection_form_state(cx, |state| {
                let Some(form) = state.form.as_mut() else {
                    return;
                };
                if let Some(jump_form) = form.jump_server_form.as_mut() {
                    jump_form.apply_saved_connection(connection);
                }
                form.field_focused = false;
                form.selected_field = None;
                form.error = None;
            });
        }
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn connection_form_group_options(&self, current_group: &str) -> Vec<String> {
        let mut groups = self.environment.groups.clone();
        let current = current_group.trim();
        if !current.is_empty()
            && !self.connection_form_group_is_ungrouped(current)
            && !groups.iter().any(|group| group == current)
        {
            groups.push(current.to_string());
        }
        groups.sort();
        groups.dedup();
        groups
    }

    pub(in crate::views) fn connection_form_group_is_ungrouped(&self, group: &str) -> bool {
        crate::form_state::connection_group_is_ungrouped(group, &self.i18n)
    }

    pub(super) fn connection_form_ungrouped_label(&self) -> String {
        self.i18n.t("ssh.form.ungrouped")
    }

    pub(super) fn render_proxy_command_section(
        &self,
        enabled: bool,
        command: &str,
        configured: bool,
        secondary: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(self.render_connection_switch_row(
                if secondary {
                    "standalone_sftp_secondary.proxy_command_enabled"
                } else {
                    "proxy_command_enabled"
                },
                format!("proxy-command-{secondary}"),
                self.i18n.t("ssh.form.proxy_command_enable"),
                enabled,
                false,
                move |form| {
                    if secondary {
                        let route = &mut form.standalone_sftp_secondary;
                        route.proxy_command_enabled = !route.proxy_command_enabled;
                    } else {
                        form.proxy_command_enabled = !form.proxy_command_enabled;
                    }
                },
                cx,
            ))
            .when(enabled, |content| {
                content
                    .child(self.render_connection_field(
                        self.i18n.t("ssh.form.proxy_command"),
                        command,
                        self.i18n.t(if configured && command.is_empty() {
                            "ssh.form.proxy_command_configured_placeholder"
                        } else {
                            "ssh.form.proxy_command_placeholder"
                        }),
                        if secondary {
                            NewConnectionField::StandaloneSftpSecondaryProxyCommand
                        } else {
                            NewConnectionField::ProxyCommand
                        },
                        false,
                        cx,
                    ))
                    .child(self.render_connection_hint(self.i18n.t("ssh.form.proxy_command_hint")))
            })
            .into_any_element()
    }

    fn pick_new_connection_path(&mut self, field: NewConnectionField, cx: &mut Context<Self>) {
        if !matches!(
            field,
            NewConnectionField::KeyPath
                | NewConnectionField::CertPath
                | NewConnectionField::StandaloneSftpSecondaryKeyPath
                | NewConnectionField::StandaloneSftpSecondaryCertPath
                | NewConnectionField::JumpKeyPath
                | NewConnectionField::JumpCertPath
        ) {
            return;
        }
        (self.pick_path)(field, &self.i18n, cx);
    }

    pub(super) fn render_connection_input(
        &self,
        value: &str,
        placeholder: String,
        field: NewConnectionField,
        secret: bool,
        cx: &App,
    ) -> AnyElement {
        let placeholder = self.batch_placeholder(field, placeholder, cx);
        let target = ConnectionsInput::Form(field);
        let Some(frame) = self.frame(target, cx) else {
            return div().into_any_element();
        };
        let form = self.connection_form_state(cx).form.as_ref();
        let input = form_text_input(
            &self.tokens,
            &self.dispatch,
            target,
            frame,
            TextInputView {
                value,
                placeholder,
                focused: form.is_some_and(|form| form.field_focused && form.focused_field == field),
                caret_visible: false,
                secret,
                selected_all: form.is_some_and(|form| connection_field_is_selected(form, field)),
                selected_range: None,
                marked_text: None,
            },
        );
        self.batch_input(input, field, cx)
    }

    pub(super) fn render_connection_centered_mono_input(
        &self,
        value: &str,
        placeholder: String,
        field: NewConnectionField,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let placeholder = self.batch_placeholder(field, placeholder, cx);
        let target = ConnectionsInput::Form(field);
        let Some(frame) = self.frame(target, cx) else {
            return div().into_any_element();
        };
        let form = self.connection_form_state(cx).form.as_ref();
        let focused = form.is_some_and(|form| form.field_focused && form.focused_field == field);
        let mut input = text_input_with_viewport_and_content_align(
            &self.tokens,
            TextInputView {
                value,
                placeholder,
                focused,
                caret_visible: frame.caret_visible,
                secret: false,
                selected_all: form.is_some_and(|form| connection_field_is_selected(form, field)),
                selected_range: frame.selected_range,
                marked_text: frame.marked_text.as_ref().map(|text| text.as_str()),
            },
            TextInputContentAlign::Center,
            &frame.viewport,
            frame.active_offset,
        )
        .font_family(SharedString::from(
            self.tokens.metrics.markdown_code_font_family,
        ));
        if !focused {
            input = input.border_color(rgba((self.tokens.ui.border << 8) | 0xb8));
        }
        self.finish_connection_input(input, field, cx)
    }

    fn finish_connection_input(
        &self,
        input: Div,
        field: NewConnectionField,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = ConnectionsInput::Form(field);
        let Some(frame) = self.frame(target, cx) else {
            return input.into_any_element();
        };
        let input = crate::views::bind_connection_input(
            input,
            target,
            frame.anchor_id,
            frame.update_anchor,
            &self.dispatch,
        );
        self.batch_input(input, field, cx)
    }

    fn render_connection_mono_input(
        &self,
        value: &str,
        placeholder: String,
        field: NewConnectionField,
        align: TextInputContentAlign,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let placeholder = self.batch_placeholder(field, placeholder, cx);
        let target = ConnectionsInput::Form(field);
        let Some(frame) = self.frame(target, cx) else {
            return div().into_any_element();
        };
        let form = self.connection_form_state(cx).form.as_ref();
        let focused = form.is_some_and(|form| form.field_focused && form.focused_field == field);
        let input = text_input_with_viewport_and_content_align(
            &self.tokens,
            TextInputView {
                value,
                placeholder,
                focused,
                caret_visible: frame.caret_visible,
                secret: false,
                selected_all: form.is_some_and(|form| connection_field_is_selected(form, field)),
                selected_range: frame.selected_range,
                marked_text: frame.marked_text.as_ref().map(|text| text.as_str()),
            },
            align,
            &frame.viewport,
            frame.active_offset,
        )
        .font_family(SharedString::from(
            self.tokens.metrics.markdown_code_font_family,
        ));
        self.finish_connection_input(input, field, cx)
    }

    fn render_endpoint_separator_symbol(&self, glyph: &'static str, width: f32) -> Div {
        div()
            .w(px(width))
            .h(px(self.tokens.metrics.ui_control_height))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .font_family(SharedString::from(
                self.tokens.metrics.markdown_code_font_family,
            ))
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(glyph)
    }

    /// Clickable connection avatar badge that opens the Appearance Popover directly
    /// from the Basic identity row.
    pub(super) fn render_identity_avatar_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let avatar_size = self.tokens.metrics.ui_control_height;
        div()
            .id("ssh-identity-avatar-trigger")
            .flex_none()
            .cursor_pointer()
            .rounded(px(self.tokens.radii.md))
            .hover(|el| el.opacity(0.88))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.close_new_connection_select(cx);
                    this.update_connection_form_state(cx, |state| {
                        if let Some(form) = state.form.as_mut() {
                            form.appearance_popover_open = !form.appearance_popover_open;
                            form.icon_picker_expanded = true;
                        }
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(self.render_identity_avatar_preview(avatar_size, 16.0, cx))
            .into_any_element()
    }

    /// Responsive identity row (`[ Avatar ] [ Name ] [ Group ]`) that stacks Group
    /// onto a full-width second line on narrow viewports.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_identity_row(
        &self,
        name_label: String,
        name_value: &str,
        name_placeholder: String,
        name_field: NewConnectionField,
        group: Option<(String, &str)>,
        show_avatar: bool,
        layout: composer::StudioLayoutMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let avatar = show_avatar.then(|| self.render_identity_avatar_button(cx));
        let name_control = self.render_connection_field(
            name_label,
            name_value,
            name_placeholder,
            name_field,
            false,
            cx,
        );
        let Some((group_label, group_value)) = group else {
            return div()
                .w_full()
                .flex()
                .flex_row()
                .items_end()
                .gap(px(10.0))
                .when_some(avatar, |row, trigger| row.child(trigger))
                .child(div().flex_1().min_w_0().child(name_control))
                .into_any_element();
        };
        let group_control = self.render_connection_group_select(group_label, group_value, cx);
        if layout.narrow_content {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_end()
                        .gap(px(10.0))
                        .when_some(avatar, |row, trigger| row.child(trigger))
                        .child(div().flex_1().min_w_0().child(name_control)),
                )
                .child(div().w_full().child(group_control))
                .into_any_element()
        } else {
            let group_width = (layout.content_width * 0.30).clamp(148.0, 220.0).round();
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_end()
                .gap(px(12.0))
                .when_some(avatar, |row, trigger| row.child(trigger))
                .child(div().flex_1().min_w_0().child(name_control))
                .child(div().w(px(group_width)).flex_none().child(group_control))
                .into_any_element()
        }
    }

    /// Shared sunken segmented control track whose inner height stays strictly flush
    /// with child tabs to prevent capsule overflow.
    pub(super) fn render_sunken_segmented_track(&self) -> Div {
        oxideterm_gpui_ui::segmented_control::sunken_segmented_track(&self.tokens)
    }

    pub(super) fn render_sunken_segmented_tab(
        &self,
        id: impl Into<gpui::ElementId>,
        label: String,
        selected: bool,
    ) -> gpui::Stateful<Div> {
        let theme = self.tokens.ui;
        segmented_tab(&self.tokens, label, selected)
            .id(id)
            .h_full()
            .min_h_0()
            .py_0()
            .rounded(px(self.tokens.radii.sm))
            .bg(if selected {
                rgb(theme.bg_card)
            } else {
                rgba(0x00000000)
            })
            .when(selected, |el| {
                el.border_1().border_color(rgba((theme.border << 8) | 0xc0))
            })
    }

    /// Separate monospace `host` and `port` inputs with a standalone `:`
    /// separator between them (Telnet, RDP, VNC, SSH tunnel endpoints).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_unified_host_port_bar(
        &self,
        host_label: String,
        host_field: NewConnectionField,
        host: &str,
        host_placeholder: String,
        port_label: String,
        port_field: NewConnectionField,
        port: &str,
        port_placeholder: String,
        content_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let port_width = (content_width * 0.16).clamp(68.0, 96.0).round();
        let host_control = form_field(
            &self.tokens,
            host_label,
            self.render_connection_mono_input(
                host,
                host_placeholder,
                host_field,
                TextInputContentAlign::Start,
                cx,
            ),
        );
        let port_control = form_field(
            &self.tokens,
            port_label,
            self.render_connection_mono_input(
                port,
                port_placeholder,
                port_field,
                TextInputContentAlign::Center,
                cx,
            ),
        );

        div()
            .w_full()
            .flex()
            .flex_row()
            .items_end()
            .child(div().flex_1().min_w_0().child(host_control))
            .child(self.render_endpoint_separator_symbol(":", 18.0))
            .child(div().w(px(port_width)).flex_none().child(port_control))
            .into_any_element()
    }

    /// Separate monospace `username`, `host`, and `port` inputs with standalone
    /// `@` and `:` symbols between them. Folds cleanly onto two rows on narrow
    /// panes to preserve host readability.
    pub(super) fn render_unified_address_bar(
        &self,
        username: &str,
        host: &str,
        host_placeholder: String,
        port: &str,
        content_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_unified_address_bar_with_fields(
            NewConnectionField::Username,
            username,
            "root".to_string(),
            NewConnectionField::Host,
            host,
            host_placeholder,
            NewConnectionField::Port,
            port,
            SSH_DEFAULT_PORT_TEXT.to_string(),
            content_width,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_unified_address_bar_with_fields(
        &self,
        username_field: NewConnectionField,
        username: &str,
        username_placeholder: String,
        host_field: NewConnectionField,
        host: &str,
        host_placeholder: String,
        port_field: NewConnectionField,
        port: &str,
        port_placeholder: String,
        content_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let username_control = form_field(
            &self.tokens,
            self.i18n.t("ssh.form.username"),
            self.render_connection_mono_input(
                username,
                username_placeholder,
                username_field,
                TextInputContentAlign::Start,
                cx,
            ),
        );
        let host_control = form_field(
            &self.tokens,
            self.i18n.t("ssh.form.host"),
            self.render_connection_mono_input(
                host,
                host_placeholder,
                host_field,
                TextInputContentAlign::Start,
                cx,
            ),
        );
        let port_control = form_field(
            &self.tokens,
            self.i18n.t("ssh.form.port"),
            self.render_connection_mono_input(
                port,
                port_placeholder,
                port_field,
                TextInputContentAlign::Center,
                cx,
            ),
        );

        if content_width < 420.0 {
            let port_width = 72.0;
            return div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(div().w_full().min_w_0().child(host_control))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_end()
                        .gap(px(10.0))
                        .child(div().flex_1().min_w_0().child(username_control))
                        .child(div().w(px(port_width)).flex_none().child(port_control)),
                )
                .into_any_element();
        }

        let user_width = (content_width * 0.24).clamp(96.0, 168.0).round();
        let port_width = (content_width * 0.12).clamp(64.0, 88.0).round();

        div()
            .w_full()
            .flex()
            .flex_row()
            .items_end()
            .child(div().w(px(user_width)).flex_none().child(username_control))
            .child(self.render_endpoint_separator_symbol("@", 22.0))
            .child(div().flex_1().min_w_0().child(host_control))
            .child(self.render_endpoint_separator_symbol(":", 18.0))
            .child(div().w(px(port_width)).flex_none().child(port_control))
            .into_any_element()
    }

    pub(super) fn render_auth_selector(
        &self,
        active_tab: SshAuthTab,
        context: AuthSelectorContext,
        jump_form: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = if jump_form {
            ""
        } else if context == AuthSelectorContext::StandaloneSftpSecondary {
            "standalone_sftp_secondary.auth_tab"
        } else if context == AuthSelectorContext::EtJumphost {
            "et_jumphost_auth_tab"
        } else {
            "auth_tab"
        };
        let mixed = self.mixed(key, cx)
            && !self.mixed(
                if context == AuthSelectorContext::StandaloneSftpSecondary {
                    "secondary_key_sources"
                } else {
                    "key_sources"
                },
                cx,
            );
        let active_family = auth_family_from_tab(active_tab);
        let label = match context {
            AuthSelectorContext::EditProperties => {
                self.i18n.t("sessionManager.edit_properties.auth_type")
            }
            AuthSelectorContext::DrillDown => self.i18n.t("ssh.drill_down.auth_method"),
            AuthSelectorContext::Jump => self.i18n.t("ssh.form.proxy_jump_auth"),
            AuthSelectorContext::Standard
            | AuthSelectorContext::StandaloneSftpSecondary
            | AuthSelectorContext::EtJumphost
            | AuthSelectorContext::Prompt => self.i18n.t("ssh.form.authentication"),
        };
        let choices = Self::auth_family_choices(context);
        let active_index = choices
            .iter()
            .position(|(family, _)| *family == active_family)
            .unwrap_or(0);
        let control_id = Self::auth_selector_motion_id(context);
        let previous_index = self
            .segmented_control_user_previous_index(control_id, active_index)
            .unwrap_or(active_index);
        let transition_generation = self
            .segmented_control_user_transition(control_id, active_index)
            .map(|(generation, _)| generation);
        let mut items = Vec::with_capacity(choices.len());
        for (choice_index, (family, label_key)) in choices.iter().enumerate() {
            let family = *family;
            let item = oxideterm_gpui_ui::segmented_control::sunken_segmented_item(
                &self.tokens,
                self.i18n.t(label_key),
                !mixed && family == active_family,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.set_new_connection_auth_family(family, context, jump_form, cx);
                    if choice_index != active_index {
                        this.begin_user_segmented_control_transition_from(
                            control_id,
                            active_index,
                            choice_index,
                            cx,
                        );
                    }
                }),
            );
            items.push(item.into_any_element());
        }
        let row = if mixed {
            self.render_sunken_segmented_track()
                .children(items)
                .into_any_element()
        } else {
            oxideterm_gpui_ui::segmented_control(
                &self.tokens,
                control_id,
                oxideterm_gpui_ui::SegmentedControlOptions::new(
                    active_index,
                    previous_index,
                    choices.len(),
                )
                .sunken()
                .user_transition_active(transition_generation.is_some()),
                items,
            )
            .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.three))
            .child(form_field(&self.tokens, label, row))
            .children(self.batch_reset(key, false, cx))
            .when(
                !mixed
                    && active_family == SshAuthFamily::Key
                    && !matches!(
                        context,
                        AuthSelectorContext::DrillDown | AuthSelectorContext::EtJumphost
                    ),
                |content| {
                    content.child(
                        self.render_key_auth_source_select(active_tab, context, jump_form, cx),
                    )
                },
            )
            .into_any_element()
    }

    pub(super) fn render_standalone_sftp_endpoint_auth(
        &self,
        active_tab: SshAuthTab,
        secondary: bool,
        key_path: &str,
        managed_key_id: &str,
        cert_path: &str,
        identity_agent: &str,
        gssapi_enabled: bool,
        gssapi_server_identity: &str,
        gssapi_delegate_credentials: bool,
        gssapi_credentials_available: Option<bool>,
        agent_available: Option<bool>,
        saved_credential_present: bool,
        save_password: bool,
        empty_password: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let context = if secondary {
            AuthSelectorContext::StandaloneSftpSecondary
        } else {
            AuthSelectorContext::Standard
        };
        if self.mixed(
            if secondary {
                "standalone_sftp_secondary.auth_tab"
            } else {
                "auth_tab"
            },
            cx,
        ) {
            return self.render_auth_selector(active_tab, context, false, cx);
        }
        let password_field = if secondary {
            NewConnectionField::StandaloneSftpSecondaryPassword
        } else {
            NewConnectionField::Password
        };
        let key_path_field = if secondary {
            NewConnectionField::StandaloneSftpSecondaryKeyPath
        } else {
            NewConnectionField::KeyPath
        };
        let cert_path_field = if secondary {
            NewConnectionField::StandaloneSftpSecondaryCertPath
        } else {
            NewConnectionField::CertPath
        };
        let passphrase_field = if secondary {
            NewConnectionField::StandaloneSftpSecondaryPassphrase
        } else {
            NewConnectionField::Passphrase
        };
        let identity_agent_field = if secondary {
            NewConnectionField::StandaloneSftpSecondaryIdentityAgent
        } else {
            NewConnectionField::IdentityAgent
        };
        let gssapi_server_identity_field = if secondary {
            NewConnectionField::StandaloneSftpSecondaryGssapiServerIdentity
        } else {
            NewConnectionField::GssapiServerIdentity
        };

        let shared = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .is_some_and(|f| {
                if secondary {
                    f.standalone_sftp_secondary.shared_credential_id.is_some()
                } else {
                    f.shared_credential_id.is_some()
                }
            });
        let method = (!shared).then_some(active_tab);
        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.metrics.modal_section_gap))
            .when(
                self.offers_login_credentials(cx)
                    && (shared || !self.environment.login_credentials.is_empty()),
                |view| {
                    view.child(self.render_connection_credential_select(
                        if secondary {
                            NewConnectionSelect::SecondaryLoginCredential
                        } else {
                            NewConnectionSelect::LoginCredential
                        },
                        cx,
                    ))
                },
            )
            .when(!shared, |view| {
                view.child(self.render_auth_selector(active_tab, context, false, cx))
            })
            .when(method == Some(SshAuthTab::Password), |content| {
                content
                    .child(self.render_connection_secret_field(
                        self.i18n.t("ssh.form.password"),
                        String::new(),
                        password_field,
                        cx,
                    ))
                    .when(saved_credential_present, |content| {
                        content.child(self.render_connection_hint(
                            self.i18n.t("sessionManager.edit_properties.password_hint"),
                        ))
                    })
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .when(!saved_credential_present, |rows| {
                                rows.child(self.render_connection_switch_row(
                                    if secondary {
                                        "standalone_sftp_secondary.save_password"
                                    } else {
                                        "save_password"
                                    },
                                    format!("sftp-save-password-{secondary}"),
                                    self.i18n.t("ssh.form.save_password"),
                                    save_password,
                                    false,
                                    if secondary {
                                        toggle_secondary_sftp_password_persistence
                                    } else {
                                        toggle_primary_sftp_password_persistence
                                    },
                                    cx,
                                ))
                                .child(self.form_hairline())
                            })
                            .child(self.render_connection_switch_row(
                                if secondary {
                                    "standalone_sftp_secondary.empty_password"
                                } else {
                                    "empty_password"
                                },
                                format!("sftp-empty-password-{secondary}"),
                                self.i18n.t("ssh.form.use_empty_password"),
                                empty_password,
                                false,
                                if secondary {
                                    toggle_secondary_sftp_empty_password
                                } else {
                                    toggle_primary_sftp_empty_password
                                },
                                cx,
                            )),
                    )
            })
            .when(method == Some(SshAuthTab::DefaultKey), |content| {
                content
                    .child(self.render_connection_hint(self.i18n.t("ssh.form.default_key_desc")))
                    .child(self.render_connection_secret_field(
                        self.i18n.t("ssh.form.passphrase"),
                        self.i18n.t("ssh.form.passphrase_placeholder"),
                        passphrase_field,
                        cx,
                    ))
            })
            .when(method == Some(SshAuthTab::SshKey), |content| {
                content
                    .child(self.render_connection_field_with_browse(
                        self.i18n.t("ssh.form.key_file"),
                        key_path,
                        "~/.ssh/id_ed25519".to_string(),
                        key_path_field,
                        cx,
                    ))
                    .child(self.render_connection_secret_field(
                        self.i18n.t("ssh.form.passphrase"),
                        self.i18n.t("ssh.form.passphrase_placeholder"),
                        passphrase_field,
                        cx,
                    ))
            })
            .when(method == Some(SshAuthTab::ManagedKey), |content| {
                let managed_key = if secondary {
                    self.render_standalone_sftp_secondary_managed_key_select(
                        self.i18n.t("ssh.form.managed_key"),
                        managed_key_id,
                        cx,
                    )
                } else {
                    self.render_managed_key_select(
                        self.i18n.t("ssh.form.managed_key"),
                        managed_key_id,
                        false,
                        cx,
                    )
                };
                content
                    .child(managed_key)
                    .child(self.render_connection_secret_field(
                        self.i18n.t("ssh.form.passphrase"),
                        self.i18n.t("ssh.form.passphrase_placeholder"),
                        passphrase_field,
                        cx,
                    ))
                    .child(self.render_connection_hint(self.i18n.t("ssh.form.managed_key_hint")))
            })
            .when(method == Some(SshAuthTab::Certificate), |content| {
                content
                    .child(self.render_connection_hint(self.i18n.t("ssh.form.certificate_note")))
                    .child(self.render_connection_field_with_browse(
                        self.i18n.t("ssh.form.private_key"),
                        key_path,
                        "~/.ssh/id_ed25519".to_string(),
                        key_path_field,
                        cx,
                    ))
                    .child(self.render_connection_field_with_browse(
                        self.i18n.t("ssh.form.certificate"),
                        cert_path,
                        "~/.ssh/id_ed25519-cert.pub".to_string(),
                        cert_path_field,
                        cx,
                    ))
                    .child(self.render_connection_secret_field(
                        self.i18n.t("ssh.form.passphrase"),
                        self.i18n.t("ssh.form.passphrase_placeholder"),
                        passphrase_field,
                        cx,
                    ))
            })
            .when(method == Some(SshAuthTab::Agent), |content| {
                content
                    .child(self.render_connection_hint(self.i18n.t("ssh.form.agent_desc")))
                    .child(self.render_connection_field(
                        self.i18n.t("ssh.form.agent_endpoint"),
                        identity_agent,
                        self.i18n.t("ssh.form.agent_endpoint_placeholder"),
                        identity_agent_field,
                        false,
                        cx,
                    ))
                    .child(self.render_connection_hint(self.i18n.t("ssh.form.agent_endpoint_hint")))
                    .child(self.render_agent_status(agent_available))
            })
            .when(method == Some(SshAuthTab::TwoFactor), |content| {
                content.children(ssh_two_factor_hints(&self.tokens, &self.i18n))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(self.form_hairline())
                    .child(self.render_connection_switch_row(
                        if secondary {
                            "standalone_sftp_secondary.gssapi_enabled"
                        } else {
                            "gssapi_enabled"
                        },
                        format!("sftp-kerberos-{secondary}"),
                        self.i18n.t("ssh.form.kerberos_preferred"),
                        gssapi_enabled,
                        false,
                        if secondary {
                            toggle_secondary_sftp_gssapi
                        } else {
                            toggle_primary_sftp_gssapi
                        },
                        cx,
                    ))
                    .when(gssapi_enabled, |content| {
                        content
                            .child(self.render_connection_hint(self.i18n.t("ssh.form.gssapi_desc")))
                            .child(self.render_connection_field(
                                self.i18n.t("ssh.form.gssapi_server_identity"),
                                gssapi_server_identity,
                                self.i18n.t("ssh.form.gssapi_server_identity_placeholder"),
                                gssapi_server_identity_field,
                                false,
                                cx,
                            ))
                            .child(
                                self.render_kerberos_credentials_status(
                                    gssapi_credentials_available,
                                ),
                            )
                            .child(self.render_connection_switch_row_with_warning(
                                if secondary {
                                    "standalone_sftp_secondary.gssapi_delegate_credentials"
                                } else {
                                    "gssapi_delegate_credentials"
                                },
                                if secondary {
                                    "secondary-sftp-kerberos-delegation-help"
                                } else {
                                    "primary-sftp-kerberos-delegation-help"
                                },
                                if secondary {
                                    "secondary-sftp-kerberos-delegation-tooltip"
                                } else {
                                    "primary-sftp-kerberos-delegation-tooltip"
                                },
                                "ssh.form.gssapi_delegate_credentials",
                                "ssh.form.gssapi_delegation_warning",
                                gssapi_delegate_credentials,
                                false,
                                if secondary {
                                    toggle_secondary_sftp_gssapi_delegation
                                } else {
                                    toggle_primary_sftp_gssapi_delegation
                                },
                                cx,
                            ))
                    }),
            )
            .into_any_element()
    }

    fn auth_family_choices(
        context: AuthSelectorContext,
    ) -> &'static [(SshAuthFamily, &'static str)] {
        match context {
            AuthSelectorContext::EtJumphost => &[
                (SshAuthFamily::Agent, "ssh.auth.agent"),
                (SshAuthFamily::Password, "ssh.auth.password"),
                (SshAuthFamily::Key, "ssh.auth.key"),
            ],
            AuthSelectorContext::DrillDown => &[
                (SshAuthFamily::Agent, "ssh.drill_down.auth_agent"),
                (SshAuthFamily::Key, "ssh.drill_down.auth_key"),
                (SshAuthFamily::Password, "ssh.drill_down.auth_password"),
            ],
            AuthSelectorContext::Jump => &[
                (SshAuthFamily::Password, "ssh.auth.password"),
                (SshAuthFamily::Key, "ssh.auth.key"),
                (SshAuthFamily::Agent, "ssh.auth.agent"),
            ],
            AuthSelectorContext::EditProperties | AuthSelectorContext::Prompt => &[
                (SshAuthFamily::Password, "ssh.auth.password"),
                (SshAuthFamily::Key, "ssh.auth.key"),
                (SshAuthFamily::Agent, "ssh.auth.agent"),
            ],
            AuthSelectorContext::Standard | AuthSelectorContext::StandaloneSftpSecondary => &[
                (SshAuthFamily::Password, "ssh.auth.password"),
                (SshAuthFamily::Key, "ssh.auth.key"),
                (SshAuthFamily::Agent, "ssh.auth.agent"),
                (SshAuthFamily::TwoFactor, "ssh.auth.two_factor"),
            ],
        }
    }

    fn auth_selector_motion_id(context: AuthSelectorContext) -> &'static str {
        match context {
            AuthSelectorContext::Standard => NEW_CONNECTION_AUTH_SELECTOR_ID,
            AuthSelectorContext::StandaloneSftpSecondary => {
                "standalone-sftp-secondary-auth-selector"
            }
            AuthSelectorContext::EditProperties => EDIT_CONNECTION_AUTH_SELECTOR_ID,
            AuthSelectorContext::Prompt => PROMPT_CONNECTION_AUTH_SELECTOR_ID,
            AuthSelectorContext::DrillDown => DRILL_DOWN_AUTH_SELECTOR_ID,
            AuthSelectorContext::Jump => JUMP_CONNECTION_AUTH_SELECTOR_ID,
            AuthSelectorContext::EtJumphost => "et-jumphost-auth-selector",
        }
    }

    pub(super) fn key_auth_source_choices(
        context: AuthSelectorContext,
    ) -> &'static [SshKeyAuthSource] {
        match context {
            AuthSelectorContext::Standard
            | AuthSelectorContext::StandaloneSftpSecondary
            | AuthSelectorContext::Jump => &[
                SshKeyAuthSource::DefaultKey,
                SshKeyAuthSource::SshKey,
                SshKeyAuthSource::ManagedKey,
                SshKeyAuthSource::Certificate,
            ],
            AuthSelectorContext::EditProperties | AuthSelectorContext::Prompt => &[
                SshKeyAuthSource::SshKey,
                SshKeyAuthSource::ManagedKey,
                SshKeyAuthSource::Certificate,
            ],
            AuthSelectorContext::DrillDown | AuthSelectorContext::EtJumphost => {
                &[SshKeyAuthSource::SshKey]
            }
        }
    }

    pub(super) fn current_main_auth_selector_context(
        &self,
        cx: &Context<Self>,
    ) -> AuthSelectorContext {
        let mode = self.connection_form_state(cx).mode();
        if self
            .connection_form_state(cx)
            .drill_down_parent_node_id
            .is_some()
        {
            AuthSelectorContext::DrillDown
        } else if mode == NewConnectionFormMode::SavedConnectionPrompt {
            AuthSelectorContext::Prompt
        } else if mode == NewConnectionFormMode::EditProperties {
            AuthSelectorContext::EditProperties
        } else {
            AuthSelectorContext::Standard
        }
    }

    pub(super) fn key_auth_source_label(&self, source: SshKeyAuthSource) -> String {
        let key = match source {
            SshKeyAuthSource::DefaultKey => "ssh.auth.key_source_default",
            SshKeyAuthSource::SshKey => "ssh.auth.key_source_file",
            SshKeyAuthSource::ManagedKey => "ssh.auth.key_source_managed",
            SshKeyAuthSource::Certificate => "ssh.auth.key_source_certificate",
        };
        self.i18n.t(key)
    }

    pub(super) fn normalized_key_source_for_context(
        active_tab: SshAuthTab,
        context: AuthSelectorContext,
    ) -> SshKeyAuthSource {
        let choices = Self::key_auth_source_choices(context);
        let source = key_source_from_tab(active_tab).unwrap_or(SshKeyAuthSource::SshKey);
        if choices.contains(&source) {
            source
        } else {
            SshKeyAuthSource::SshKey
        }
    }

    fn render_key_auth_source_select(
        &self,
        active_tab: SshAuthTab,
        context: AuthSelectorContext,
        jump_form: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let source = Self::normalized_key_source_for_context(active_tab, context);
        let select_id = if context == AuthSelectorContext::StandaloneSftpSecondary {
            NewConnectionSelect::StandaloneSftpSecondaryKeyAuthSource
        } else if jump_form {
            NewConnectionSelect::JumpKeyAuthSource
        } else {
            NewConnectionSelect::KeyAuthSource
        };
        let trigger = self
            .new_connection_select_trigger(
                select_id,
                self.key_auth_source_label(source),
                false,
                false,
                cx,
            )
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, window, cx| {
                    this.update_connection_form_state(cx, |state| {
                        if let Some(form) = state.form.as_mut() {
                            form.field_focused = false;
                            form.selected_field = None;
                        }
                    });
                    this.request(FormAction::ClearComposition, None, cx);
                    this.open_new_connection_select_from_pointer(select_id, cx);
                    this.request(FormAction::FocusForm, Some(window), cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            );

        form_field(
            &self.tokens,
            self.i18n.t("ssh.auth.key_source"),
            self.track_new_connection_select_anchor(select_id, trigger, cx),
        )
        .into_any_element()
    }

    fn set_new_connection_auth_family(
        &mut self,
        family: SshAuthFamily,
        context: AuthSelectorContext,
        jump_form: bool,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                if !jump_form {
                    let key = if context == AuthSelectorContext::EtJumphost {
                        "et_jumphost_auth_tab"
                    } else if context == AuthSelectorContext::StandaloneSftpSecondary {
                        "standalone_sftp_secondary.auth_tab"
                    } else {
                        "auth_tab"
                    };
                    form.assign(key);
                    if key == "auth_tab" {
                        form.assign("shared_credential_id");
                    }
                }
                let current_tab = if context == AuthSelectorContext::EtJumphost {
                    form.et_jumphost_auth_tab
                } else if context == AuthSelectorContext::StandaloneSftpSecondary {
                    form.standalone_sftp_secondary.auth_tab
                } else if jump_form {
                    form.jump_server_form
                        .as_ref()
                        .map(|jump_form| jump_form.auth_tab)
                        .unwrap_or(SshAuthTab::Password)
                } else {
                    form.auth_tab
                };
                let next_tab = Self::auth_tab_for_family_selection(family, current_tab, context);
                #[cfg(not(target_family = "wasm"))]
                if !jump_form
                    && context != AuthSelectorContext::EtJumphost
                    && current_tab != next_tab
                {
                    form.discard_auth_secrets(
                        context == AuthSelectorContext::StandaloneSftpSecondary,
                    );
                }
                if context == AuthSelectorContext::EtJumphost {
                    if next_tab != current_tab {
                        form.et_jumphost_password.zeroize();
                        form.et_jumphost_key_passphrase.zeroize();
                    }
                    form.et_jumphost_auth_tab = next_tab;
                    form.focused_field = match next_tab {
                        SshAuthTab::Password => NewConnectionField::EtJumphostPassword,
                        SshAuthTab::SshKey => NewConnectionField::EtJumphostKeyPath,
                        _ => NewConnectionField::EtJumphostHost,
                    };
                } else {
                    form.focused_field = Self::focus_field_for_auth_tab(
                        next_tab,
                        jump_form,
                        context == AuthSelectorContext::StandaloneSftpSecondary,
                    );
                    if context == AuthSelectorContext::StandaloneSftpSecondary {
                        form.standalone_sftp_secondary.auth_tab = next_tab;
                    } else if jump_form {
                        if let Some(jump_form) = form.jump_server_form.as_mut() {
                            jump_form.auth_tab = next_tab;
                        }
                    } else {
                        form.auth_tab = next_tab;
                    }
                }
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.close_new_connection_select(cx);
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    fn auth_tab_for_family_selection(
        family: SshAuthFamily,
        current_tab: SshAuthTab,
        context: AuthSelectorContext,
    ) -> SshAuthTab {
        match family {
            SshAuthFamily::Password => SshAuthTab::Password,
            SshAuthFamily::Agent => SshAuthTab::Agent,
            SshAuthFamily::TwoFactor => SshAuthTab::TwoFactor,
            SshAuthFamily::Key => {
                // A top-level switch into Key should land on the file-key form,
                // while repeated clicks preserve the selected key source.
                if auth_family_from_tab(current_tab) == SshAuthFamily::Key {
                    auth_tab_from_key_source(Self::normalized_key_source_for_context(
                        current_tab,
                        context,
                    ))
                } else {
                    default_auth_tab_for_family(family)
                }
            }
        }
    }

    pub(super) fn set_new_connection_key_auth_source(
        &mut self,
        select_id: NewConnectionSelect,
        source: SshKeyAuthSource,
        cx: &mut Context<Self>,
    ) {
        let tab = auth_tab_from_key_source(source);
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                #[cfg(not(target_family = "wasm"))]
                if select_id != NewConnectionSelect::JumpKeyAuthSource {
                    let secondary =
                        select_id == NewConnectionSelect::StandaloneSftpSecondaryKeyAuthSource;
                    if (if secondary {
                        form.standalone_sftp_secondary.auth_tab
                    } else {
                        form.auth_tab
                    }) != tab
                    {
                        form.discard_auth_secrets(secondary);
                    }
                }
                match select_id {
                    NewConnectionSelect::KeyAuthSource => form.auth_tab = tab,
                    NewConnectionSelect::StandaloneSftpSecondaryKeyAuthSource => {
                        form.standalone_sftp_secondary.auth_tab = tab;
                    }
                    NewConnectionSelect::JumpKeyAuthSource => {
                        let Some(jump_form) = form.jump_server_form.as_mut() else {
                            return;
                        };
                        jump_form.auth_tab = tab;
                    }
                    _ => return,
                }
                form.focused_field = Self::focus_field_for_auth_tab(
                    tab,
                    select_id == NewConnectionSelect::JumpKeyAuthSource,
                    select_id == NewConnectionSelect::StandaloneSftpSecondaryKeyAuthSource,
                );
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    fn focus_field_for_auth_tab(
        tab: SshAuthTab,
        jump_form: bool,
        standalone_sftp_secondary: bool,
    ) -> NewConnectionField {
        if standalone_sftp_secondary {
            match tab {
                SshAuthTab::Password => NewConnectionField::StandaloneSftpSecondaryPassword,
                SshAuthTab::SshKey | SshAuthTab::Certificate => {
                    NewConnectionField::StandaloneSftpSecondaryKeyPath
                }
                SshAuthTab::ManagedKey => NewConnectionField::StandaloneSftpSecondaryManagedKeyId,
                SshAuthTab::DefaultKey => NewConnectionField::StandaloneSftpSecondaryPassphrase,
                SshAuthTab::Agent | SshAuthTab::TwoFactor => {
                    NewConnectionField::StandaloneSftpSecondaryHost
                }
            }
        } else if jump_form {
            match tab {
                SshAuthTab::Password => NewConnectionField::JumpPassword,
                SshAuthTab::SshKey | SshAuthTab::Certificate => NewConnectionField::JumpKeyPath,
                SshAuthTab::ManagedKey => NewConnectionField::JumpManagedKeyId,
                SshAuthTab::DefaultKey | SshAuthTab::Agent | SshAuthTab::TwoFactor => {
                    NewConnectionField::JumpHost
                }
            }
        } else {
            match tab {
                SshAuthTab::Password => NewConnectionField::Password,
                SshAuthTab::SshKey | SshAuthTab::Certificate => NewConnectionField::KeyPath,
                SshAuthTab::ManagedKey => NewConnectionField::ManagedKeyId,
                SshAuthTab::DefaultKey => NewConnectionField::Passphrase,
                SshAuthTab::Agent | SshAuthTab::TwoFactor => NewConnectionField::Host,
            }
        }
    }

    pub(super) fn render_edit_color_field(
        &self,
        label: String,
        value: &str,
        field: NewConnectionField,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let swatch = parse_rgb24_hex(value).unwrap_or(TAURI_EDIT_COLOR_FALLBACK);
        let can_clear = !value.is_empty() || self.mixed(field.batch_key(), cx);
        let picker_owner = cx.weak_entity();
        form_field(
            &self.tokens,
            label,
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(oxideterm_gpui_ui::color_picker_swatch(
                    SharedString::from(format!("connection-color-picker-{}", field.batch_key())),
                    &self.tokens,
                    swatch,
                    self.tokens.metrics.form_input_height,
                    self.tokens.radii.md,
                    move |hex, _window, cx| {
                        let _ = picker_owner.update(cx, |this, cx| {
                            this.update_connection_form_state(cx, |state| {
                                if let Some(form) = state.form.as_mut() {
                                    form.assign(field.batch_key());
                                    match field {
                                        NewConnectionField::Color => form.color = hex,
                                        NewConnectionField::IconBackgroundColor => {
                                            form.icon_background_color = hex
                                        }
                                        _ => {}
                                    }
                                    form.error = None;
                                }
                            });
                            cx.notify();
                        });
                    },
                ))
                .child(div().flex_1().child(self.render_connection_input(
                    value,
                    TAURI_EDIT_COLOR_FALLBACK_TEXT.to_string(),
                    field,
                    false,
                    cx,
                )))
                .when(can_clear, |row| {
                    row.child(
                        button(
                            &self.tokens,
                            self.i18n.t("sessionManager.edit_properties.clear_color"),
                            ButtonTone::Secondary,
                        )
                        .debug_selector(move || format!("appearance-clear-{}", field.batch_key()))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                this.update_connection_form_state(cx, |state| {
                                    if let Some(form) = state.form.as_mut() {
                                        form.assign(field.batch_key());
                                        match field {
                                            NewConnectionField::Color => form.color.clear(),
                                            NewConnectionField::IconBackgroundColor => {
                                                form.icon_background_color.clear()
                                            }
                                            _ => {}
                                        }
                                        clear_connection_selection(form);
                                    }
                                });
                                cx.notify();
                            }),
                        ),
                    )
                }),
        )
    }

    pub(super) fn render_edit_icon_field(
        &self,
        icon_value: &str,
        color_value: &str,
        background_color_value: &str,
        expanded: bool,
        supports_auto_icon: bool,
        default_icon: LucideIcon,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let mixed = self.mixed("icon", cx);
        let has_icon = !icon_value.trim().is_empty();
        let show_default = mixed || supports_auto_icon || has_icon;
        let automatic = supports_auto_icon && !mixed && !has_icon;
        let preview_color = parse_rgb24_hex(color_value).unwrap_or(theme.accent);
        let preview_bg_rgb = parse_rgb24_hex(background_color_value);
        let preview_background = preview_bg_rgb
            .map(rgb)
            .unwrap_or_else(|| rgba((preview_color << 8) | 0x22));
        let preview_dark_surface = is_dark_surface(preview_bg_rgb.unwrap_or(theme.bg));
        let picker_dark_surface = is_dark_surface(theme.bg);
        let picker_unselected_color = readable_unlit_icon_color(&theme, theme.bg);
        // An empty (or unknown) icon id means "use the transport default"; the
        // preview must show that same icon so clearing the picker is visible.
        let active_icon = session_icon_from_id(Some(icon_value)).unwrap_or(default_icon.into());
        let mut grid = div().flex().flex_wrap().gap(px(self.tokens.spacing.two));

        let choices = DISTRO_ICONS
            .iter()
            .chain(SERVICE_ICONS.iter())
            .map(|icon| (icon.id, icon.name, SessionIcon::Distro(icon)))
            .chain(
                SESSION_ICON_CHOICES
                    .iter()
                    .map(|choice| (choice.id, choice.id, choice.icon.into())),
            );
        for (id, name, icon) in choices {
            let selected = icon_value.trim() == id;
            let icon_id = id.to_string();
            let tokens = self.tokens;
            grid = grid.child(
                div()
                    .size(px(38.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(if selected {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.border)
                    })
                    .bg(if selected {
                        rgba((theme.accent << 8) | 0x22)
                    } else {
                        rgb(theme.bg)
                    })
                    .cursor_pointer()
                    .id(gpui::SharedString::from(format!(
                        "session-icon-choice-{id}"
                    )))
                    .when(matches!(icon, SessionIcon::Distro(_)), |button| {
                        button.aria_label(name).tooltip(move |_, cx| {
                            oxideterm_gpui_ui::tooltip::tooltip_view(
                                tokens,
                                name.to_owned(),
                                None,
                                cx,
                            )
                        })
                    })
                    .child(icon.render(
                        18.0,
                        if selected {
                            rgb(theme.accent)
                        } else {
                            picker_unselected_color
                        },
                        true,
                        picker_dark_surface,
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.update_connection_form_state(cx, |state| {
                                if let Some(form) = state.form.as_mut() {
                                    form.select_appearance_icon(&icon_id);
                                }
                            });
                            cx.notify();
                        }),
                    ),
            );
        }

        form_field(
            &self.tokens,
            self.batch_segmented_label(
                "icon",
                self.i18n.t("sessionManager.edit_properties.icon"),
                cx,
            ),
            div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.three))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(self.tokens.spacing.three))
                        .child(if mixed {
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                .text_color(rgb(theme.text_muted))
                                .child(self.i18n.t("sessionManager.batch.mixed"))
                        } else {
                            div()
                                .size(px(self.tokens.metrics.form_input_height))
                                .rounded(px(self.tokens.radii.md))
                                .border_1()
                                .border_color(rgb(theme.border))
                                .bg(preview_background)
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(active_icon.render(
                                    18.0,
                                    rgb(preview_color),
                                    true,
                                    preview_dark_surface,
                                ))
                        })
                        .child(
                            button(
                                &self.tokens,
                                if supports_auto_icon {
                                    self.i18n.t("sessionManager.edit_properties.custom_icon")
                                } else if expanded {
                                    self.i18n.t("sessionManager.edit_properties.hide_icons")
                                } else {
                                    self.i18n.t("sessionManager.edit_properties.choose_icon")
                                },
                                if supports_auto_icon && has_icon {
                                    ButtonTone::Primary
                                } else {
                                    ButtonTone::Secondary
                                },
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.update_connection_form_state(cx, |state| {
                                        if let Some(form) = state.form.as_mut() {
                                            form.icon_picker_expanded = !form.icon_picker_expanded;
                                            clear_connection_selection(form);
                                        }
                                    });
                                    cx.notify();
                                }),
                            ),
                        )
                        .when(show_default, |row| {
                            row.child(
                                button(
                                    &self.tokens,
                                    self.i18n.t(if supports_auto_icon {
                                        "sessionManager.edit_properties.auto_icon"
                                    } else {
                                        "sessionManager.edit_properties.default_icon"
                                    }),
                                    if automatic {
                                        ButtonTone::Primary
                                    } else {
                                        ButtonTone::Secondary
                                    },
                                )
                                .debug_selector(|| "appearance-default-icon".into())
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.update_connection_form_state(cx, |state| {
                                            if let Some(form) = state.form.as_mut() {
                                                form.select_appearance_icon("");
                                            }
                                        });
                                        cx.notify();
                                    }),
                                ),
                            )
                        }),
                )
                .when(automatic, |content| {
                    content.child(self.render_connection_hint(
                        self.i18n.t("sessionManager.edit_properties.auto_icon_hint"),
                    ))
                })
                .when(matches!(active_icon, SessionIcon::Distro(_)), |content| {
                    content.child(
                        self.render_connection_hint(
                            self.i18n
                                .t("sessionManager.edit_properties.brand_icon_hint"),
                        ),
                    )
                })
                .when(expanded, |content| {
                    content.child(
                        div()
                            .id("edit-connection-icon-grid")
                            .max_h(px(180.0))
                            .overflow_y_scroll()
                            .track_scroll(
                                &self.selectable_text_scroll_handle("edit-connection-icon-grid"),
                            )
                            // The icon grid is a nested scroll surface inside
                            // the edit dialog. Wheel input over it should not
                            // also move the outer form body.
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                            .child(grid),
                    )
                }),
        )
    }

    pub(super) fn render_local_terminal_form_branch(
        &self,
        active_drawer: Option<crate::form_state::ConnectionFormDrawer>,
        layout: composer::StudioLayoutMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::form_state::ConnectionFormDrawer;
        let form = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .expect("local form");
        let name = form.name.clone();
        let executable = form.local_executable.clone();
        let args = form.local_args.clone();
        let cwd = form.local_cwd.clone();
        let group = form.group.clone();
        let notes = form.notes.clone();
        let appearance_customized = !form.icon.trim().is_empty()
            || !form.color.trim().is_empty()
            || !form.icon_background_color.trim().is_empty();
        let selected_shell_id = form.local_shell_id.as_deref();
        if active_drawer == Some(ConnectionFormDrawer::Terminal) {
            return self.render_connection_terminal_options(layout.narrow_content, cx);
        }
        if active_drawer == Some(ConnectionFormDrawer::Notes) {
            return div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.metrics.modal_section_gap))
                .child(self.render_connection_appearance_options(cx))
                .child(self.form_hairline())
                .child(self.render_connection_notes_fields(&notes, cx))
                .into_any_element();
        }
        let resolved_shell = match selected_shell_id {
            Some(id) => self
                .environment
                .local_shells
                .iter()
                .cloned()
                .into_iter()
                .find(|shell| shell.id == id),
            None => self
                .environment
                .local_shells
                .iter()
                .find(|shell| {
                    Some(shell.id.as_str()) == self.environment.default_shell_id.as_deref()
                })
                .or_else(|| self.environment.local_shells.first())
                .cloned(),
        };
        let default_shell_id = self.environment.default_shell_id.as_deref();
        let selected_label = resolved_shell
            .as_ref()
            .map(|shell| {
                if default_shell_id == Some(shell.id.as_str()) {
                    format!(
                        "{} · {}",
                        shell.label,
                        self.i18n.t("settings_view.local_terminal.default")
                    )
                } else {
                    shell.label.clone()
                }
            })
            .unwrap_or_else(|| {
                selected_shell_id
                    .map(str::to_owned)
                    .unwrap_or_else(|| self.i18n.t("local_session.inherit_shell"))
            });
        let selected_label = if selected_shell_id.is_none() {
            self.i18n.t("local_session.inherit_shell")
        } else {
            selected_label
        };
        let selected_path = resolved_shell.as_ref().map(|shell| {
            format!(
                "{}: {}",
                self.i18n.t("settings_view.local_terminal.path"),
                shell.path.display()
            )
        });
        let executable_overridden = !executable.trim().is_empty();
        let shell_field = div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .when(executable_overridden, |field| field.opacity(0.55))
            .child(form_field(
                &self.tokens,
                self.i18n.t("settings_view.local_terminal.select_shell"),
                self.render_new_connection_select_control(
                    NewConnectionSelect::LocalShell,
                    selected_label,
                    resolved_shell.is_none(),
                    false,
                    cx,
                ),
            ))
            .when_some(selected_path, |field, path| {
                field.child(self.render_connection_hint(path))
            })
            .into_any_element();
        let directory_field = self.render_connection_field(
            self.i18n.t("local_session.directory"),
            &cwd,
            self.i18n.t("local_session.inherit_directory"),
            NewConnectionField::LocalCwd,
            false,
            cx,
        );
        let executable_field = self.render_connection_field(
            self.i18n.t("local_session.executable"),
            &executable,
            self.i18n.t_with(
                "local_session.executable_placeholder",
                &[(
                    "example",
                    if cfg!(target_os = "windows") {
                        "gsudo.exe"
                    } else {
                        "tmux"
                    },
                )],
            ),
            NewConnectionField::LocalExecutable,
            false,
            cx,
        );
        let args_field = self.render_connection_field(
            self.i18n.t("local_session.args"),
            &args,
            self.i18n.t_with(
                "local_session.args_placeholder",
                &[(
                    "example",
                    if cfg!(target_os = "windows") {
                        "pwsh -NoLogo"
                    } else {
                        "new -A -s work"
                    },
                )],
            ),
            NewConnectionField::LocalArgs,
            false,
            cx,
        );
        let primary_row = if layout.compact_content {
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(shell_field)
                .child(directory_field)
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(12.0))
                .child(div().flex_1().min_w_0().child(shell_field))
                .child(div().flex_1().min_w_0().child(directory_field))
                .into_any_element()
        };
        let command_override_row = if layout.compact_content {
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(executable_field)
                .child(args_field)
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(12.0))
                .child(div().flex_1().min_w_0().child(executable_field))
                .child(div().flex_1().min_w_0().child(args_field))
                .into_any_element()
        };
        let notes_trimmed = notes.trim();
        let notes_highlighted = !notes_trimmed.is_empty() || appearance_customized;
        let notes_summary = if !notes_trimmed.is_empty() {
            notes_trimmed
                .lines()
                .next()
                .unwrap_or(notes_trimmed)
                .to_string()
        } else if appearance_customized {
            self.i18n.t("ssh.form.ssh_algorithms_custom")
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_default")
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_identity_row(
                self.i18n.t("ssh.form.name"),
                &name,
                self.i18n.t("ssh.form.name_placeholder"),
                NewConnectionField::Name,
                Some((self.i18n.t("ssh.form.group"), &group)),
                true,
                layout,
                cx,
            ))
            .child(self.form_hairline())
            .child(primary_row)
            .child(command_override_row)
            .child(self.form_hairline())
            .child(self.render_connection_pre_connect_command(cx))
            .child(self.form_hairline())
            .child({
                let terminal_custom = self
                    .connection_form_state(cx)
                    .form
                    .as_ref()
                    .is_some_and(|form| !form.terminal.inherits_application_defaults());
                let terminal_summary = if terminal_custom {
                    self.i18n.t("ssh.form.ssh_algorithms_custom")
                } else {
                    self.i18n.t("ssh.form.ssh_algorithms_default")
                };
                self.render_connection_disclosure_row(
                    "local-summary-Terminal",
                    LucideIcon::Terminal,
                    self.i18n.t("ssh.form.terminal_options"),
                    terminal_summary,
                    terminal_custom,
                    ConnectionFormDrawer::Terminal,
                    cx,
                )
            })
            .child(self.form_hairline())
            .child(self.render_connection_disclosure_row(
                "local-summary-Notes",
                LucideIcon::Sparkles,
                self.i18n.t("ssh.form.appearance"),
                notes_summary,
                notes_highlighted,
                ConnectionFormDrawer::Notes,
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn render_sqlite_form_branch(
        &self,
        active_drawer: Option<crate::form_state::ConnectionFormDrawer>,
        layout: composer::StudioLayoutMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use crate::form_state::ConnectionFormDrawer;
        let Some((name, group, path, read_only, notes, appearance_customized)) =
            self.connection_form_state(cx).form.as_ref().map(|form| {
                (
                    form.name.clone(),
                    form.group.clone(),
                    form.sqlite_path.clone(),
                    form.sqlite_read_only,
                    form.notes.clone(),
                    !form.icon.trim().is_empty()
                        || !form.color.trim().is_empty()
                        || !form.icon_background_color.trim().is_empty(),
                )
            })
        else {
            return div().into_any_element();
        };
        if active_drawer == Some(ConnectionFormDrawer::Notes) {
            return div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.metrics.modal_section_gap))
                .child(self.render_connection_appearance_options(cx))
                .child(self.form_hairline())
                .child(self.render_connection_notes_fields(&notes, cx))
                .into_any_element();
        }
        let notes_trimmed = notes.trim();
        let notes_highlighted = !notes_trimmed.is_empty() || appearance_customized;
        let notes_summary = if !notes_trimmed.is_empty() {
            notes_trimmed
                .lines()
                .next()
                .unwrap_or(notes_trimmed)
                .to_string()
        } else if appearance_customized {
            self.i18n.t("ssh.form.ssh_algorithms_custom")
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_default")
        };

        let path_row = div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(self.render_connection_field(
                self.i18n.t("sqlite.form.database_path"),
                &path,
                self.i18n.t("sqlite.form.path_placeholder"),
                NewConnectionField::SqlitePath,
                false,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(self.tokens.spacing.two))
                    .child(
                        button(
                            &self.tokens,
                            self.i18n.t("sqlite.library.open_existing"),
                            ButtonTone::Secondary,
                        )
                        .h(px(self.tokens.metrics.ui_control_height))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.request(FormAction::BrowseSqliteFile, Some(window), cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        button(
                            &self.tokens,
                            self.i18n.t("sqlite.library.create_new"),
                            ButtonTone::Secondary,
                        )
                        .h(px(self.tokens.metrics.ui_control_height))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.request(FormAction::CreateSqliteFile, Some(window), cx);
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );

        let mode_row = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(self.tokens.spacing.three))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text))
                            .child(self.i18n.t("sqlite.form.read_only_label")),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.i18n.t("sqlite.form.read_only_hint")),
                    ),
            )
            .child(
                oxideterm_gpui_ui::switch::switch(
                    &self.tokens,
                    "sqlite-form-read-only-switch",
                    "",
                    read_only,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.update_connection_form_state(cx, |state| {
                            if let Some(form) = state.form.as_mut() {
                                form.sqlite_read_only = !form.sqlite_read_only;
                            }
                        });
                        cx.notify();
                        cx.stop_propagation();
                    }),
                ),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_identity_row(
                self.i18n.t("ssh.form.name"),
                &name,
                self.i18n.t("ssh.form.name_placeholder"),
                NewConnectionField::Name,
                Some((self.i18n.t("ssh.form.group"), &group)),
                true,
                layout,
                cx,
            ))
            .child(self.form_hairline())
            .child(path_row)
            .child(self.form_hairline())
            .child(mode_row)
            .child(self.form_hairline())
            .child(self.render_connection_disclosure_row(
                "sqlite-summary-Notes",
                LucideIcon::Sparkles,
                self.i18n.t("ssh.form.appearance"),
                notes_summary,
                notes_highlighted,
                ConnectionFormDrawer::Notes,
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn render_wsl_graphics_form_branch(&self, _cx: &mut Context<Self>) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        div()
            .rounded(px(if modern {
                self.tokens.radii.lg
            } else {
                self.tokens.radii.md
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(&self.tokens)
            } else {
                rgb(theme.border)
            })
            .bg(if modern {
                rgb(theme.bg_card)
            } else {
                rgb(theme.bg_panel)
            })
            .p(px(self.tokens.spacing.three))
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(self.tokens.spacing.two))
                    .child(Self::render_lucide_icon(
                        LucideIcon::AppWindow,
                        18.0,
                        rgb(theme.accent),
                    ))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_base))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text_heading))
                            .child(self.i18n.t("modals.new_connection.transport_wsl_graphics")),
                    ),
            )
            .child(
                self.render_connection_hint(
                    self.i18n.t("modals.new_connection.wsl_graphics_detail"),
                ),
            )
            .when(!cfg!(target_os = "windows"), |panel| {
                panel.child(
                    self.render_connection_hint_with_color(
                        self.i18n
                            .t("modals.new_connection.wsl_graphics_windows_only"),
                        theme.error,
                    ),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_mosh_plugin_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.render_terminal_plugin_status(
            self.environment.mosh_available,
            "com.oxideterm.terminal.mosh",
            "Mosh",
            || FormAction::OpenMoshPlugin,
            cx,
        )
    }

    pub(super) fn render_terminal_plugin_status(
        &self,
        available: bool,
        plugin_id: &str,
        plugin_name: &str,
        open_plugin: impl Fn() -> FormAction + 'static,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if available {
            return None;
        }
        let installed = self.environment.installed_plugins.contains(plugin_id);
        let badge_label = self.i18n.t(if installed {
            "remote_desktop.plugin_status_unavailable"
        } else {
            "remote_desktop.plugin_status_not_installed"
        });
        let button_label = self.i18n.t(if installed {
            "remote_desktop.manage_plugin"
        } else {
            "remote_desktop.install_plugin"
        });
        Some(self.render_plugin_unavailable_banner(
            badge_label,
            self.plugin_requirement_message(plugin_id, plugin_name, cx),
            button_label,
            open_plugin,
            cx,
        ))
    }

    pub(super) fn render_plugin_unavailable_banner(
        &self,
        badge_label: String,
        message: String,
        button_label: String,
        open_plugin: impl Fn() -> FormAction + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let warning = self.tokens.ui.warning;
        let radius = if self.tokens.is_modern_shell() {
            self.tokens.radii.md
        } else {
            self.tokens.radii.sm
        };
        div()
            .rounded(px(radius))
            .border_1()
            .border_color(rgba((warning << 8) | TAURI_PROMPT_FEEDBACK_BORDER_ALPHA))
            .bg(rgba((warning << 8) | TAURI_PROMPT_FEEDBACK_ALPHA))
            .px(px(self.tokens.spacing.three))
            .py(px(self.tokens.spacing.two))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .child(oxideterm_gpui_ui::status_pill(
                        &self.tokens,
                        badge_label,
                        oxideterm_gpui_ui::StatusPillOptions::new(
                            oxideterm_gpui_ui::StatusTone::Warning,
                        )
                        .compact(),
                    ))
                    .child(self.render_connection_hint_with_color(message, self.tokens.ui.text)),
            )
            .child(self.workspace_toolbar_action_button(
                button_label,
                None,
                ToolbarButtonOptions::default(),
                cx.listener(move |this, _event, window, cx| {
                    this.close_new_connection_form(window, cx);
                    this.request(open_plugin(), Some(window), cx);
                }),
            ))
            .into_any_element()
    }

    pub(super) fn render_footer_plugin_status_chip(
        &self,
        id: &'static str,
        plugin_name: String,
        open_plugin: impl Fn() -> FormAction + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let tokens = self.tokens;
        let modern = self.tokens.is_modern_shell();
        let label = self
            .i18n
            .t("plugin.enabled_badge")
            .replace("{{name}}", &plugin_name);
        let manage_tip = self.i18n.t("remote_desktop.manage_plugin");

        div()
            .id(id)
            .flex_none()
            .max_w(px(240.0))
            .h(px(26.0))
            .px(px(8.0))
            .when(modern, |chip| chip.rounded_full())
            .when(!modern, |chip| chip.rounded(px(self.tokens.radii.sm)))
            .border_1()
            .border_color(rgba(0x0000_0000))
            .cursor_pointer()
            .role(gpui::Role::Button)
            .aria_label(manage_tip.clone())
            .tooltip(move |_, cx| {
                oxideterm_gpui_ui::tooltip::tooltip_view(tokens, manage_tip.clone(), None, cx)
            })
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(theme.text_secondary))
            .hover(move |style| {
                style
                    .bg(rgba((theme.bg_hover << 8) | 0xb8))
                    .border_color(rgba((theme.border << 8) | 0x90))
                    .text_color(rgb(theme.text))
            })
            .child(
                div()
                    .flex_none()
                    .size(px(6.0))
                    .rounded_full()
                    .bg(rgb(theme.success)),
            )
            .child(div().min_w_0().truncate().child(label))
            .child(Self::render_lucide_icon(
                LucideIcon::ChevronRight,
                11.0,
                rgb(theme.text_muted),
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, window, cx| {
                    this.close_new_connection_form(window, cx);
                    this.request(open_plugin(), Some(window), cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    fn render_bootstrap_kerberos(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((
            gssapi_enabled,
            gssapi_server_identity,
            gssapi_delegate_credentials,
            gssapi_credentials_available,
        )) = self.connection_form_state(cx).form.as_ref().map(|form| {
            (
                form.gssapi_enabled,
                form.gssapi_server_identity.clone(),
                form.gssapi_delegate_credentials,
                form.gssapi_credentials_available,
            )
        })
        else {
            return div().into_any_element();
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_connection_switch_row(
                "gssapi_enabled",
                "bootstrap-kerberos",
                self.i18n.t("ssh.form.kerberos_preferred"),
                gssapi_enabled,
                false,
                |form| {
                    form.gssapi_enabled = !form.gssapi_enabled;
                },
                cx,
            ))
            .when(gssapi_enabled, |sec| {
                sec.child(
                    div()
                        .pl(px(14.0))
                        .pb(px(4.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(self.render_connection_hint(self.i18n.t("ssh.form.gssapi_desc")))
                        .child(self.render_connection_field(
                            self.i18n.t("ssh.form.gssapi_server_identity"),
                            &gssapi_server_identity,
                            self.i18n.t("ssh.form.gssapi_server_identity_placeholder"),
                            NewConnectionField::GssapiServerIdentity,
                            false,
                            cx,
                        ))
                        .child(
                            self.render_kerberos_credentials_status(gssapi_credentials_available),
                        )
                        .child(self.render_connection_switch_row_with_warning(
                            "gssapi_delegate_credentials",
                            "bootstrap-kerberos-delegation-help",
                            "bootstrap-kerberos-delegation-tooltip",
                            "ssh.form.gssapi_delegate_credentials",
                            "ssh.form.gssapi_delegation_warning",
                            gssapi_delegate_credentials,
                            false,
                            |form| {
                                form.gssapi_delegate_credentials =
                                    !form.gssapi_delegate_credentials;
                            },
                            cx,
                        )),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_mosh_advanced_fields(
        &self,
        server_executable: &str,
        udp_host: &str,
        udp_port: &str,
        locale: &str,
        default_project_directory: &str,
        layout: composer::StudioLayoutMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (ip_family, prediction) = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .map(|form| (form.mosh_ip_family, form.mosh_prediction))
            .unwrap_or_default();
        let ip_family_options = [
            (MoshIpFamily::Auto, "mosh.form.ip_auto"),
            (MoshIpFamily::Ipv4, "mosh.form.ipv4"),
            (MoshIpFamily::Ipv6, "mosh.form.ipv6"),
        ];
        let prediction_options = [
            (
                MoshPredictionMode::Adaptive,
                "mosh.form.prediction_adaptive",
            ),
            (MoshPredictionMode::Always, "mosh.form.prediction_always"),
            (MoshPredictionMode::Never, "mosh.form.prediction_never"),
        ];
        let udp_host_field = self.render_connection_field(
            self.i18n.t("mosh.form.udp_host"),
            udp_host,
            self.i18n.t("mosh.form.udp_host_placeholder"),
            NewConnectionField::MoshUdpHost,
            false,
            cx,
        );
        let udp_port_field = self.render_connection_field(
            self.i18n.t("mosh.form.udp_port"),
            udp_port,
            self.i18n.t("mosh.form.udp_port_placeholder"),
            NewConnectionField::MoshUdpPort,
            false,
            cx,
        );
        let udp_row = if layout.narrow_content {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(udp_host_field)
                .child(udp_port_field)
        } else {
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(div().flex_1().min_w_0().child(udp_host_field))
                .child(div().flex_1().min_w_0().child(udp_port_field))
        };

        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_connection_field(
                self.i18n.t("mosh.form.server_executable"),
                server_executable,
                "mosh-server".to_string(),
                NewConnectionField::MoshServerExecutable,
                false,
                cx,
            ))
            .child(udp_row)
            .child(self.render_connection_hint(self.i18n.t("mosh.form.udp_port_hint")))
            .child(self.render_connection_field(
                self.i18n.t("mosh.form.locale"),
                locale,
                self.i18n.t("mosh.form.locale_placeholder"),
                NewConnectionField::MoshLocale,
                false,
                cx,
            ))
            .child(self.form_hairline())
            .child(form_field(
                &self.tokens,
                self.batch_segmented_label(
                    "mosh_ip_family",
                    self.i18n.t("mosh.form.ip_family"),
                    cx,
                ),
                self.render_sunken_segmented_track().children(
                    ip_family_options
                        .into_iter()
                        .enumerate()
                        .map(|(index, (value, label_key))| {
                            self.render_sunken_segmented_tab(
                                SharedString::from(format!("mosh-ip-family-{index}")),
                                self.i18n.t(label_key),
                                !self.mixed("mosh_ip_family", cx) && ip_family == value,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, _window, cx| {
                                    this.update_connection_form_state(cx, |state| {
                                        if let Some(form) = state.form.as_mut() {
                                            form.assign("mosh_ip_family");
                                            form.mosh_ip_family = value;
                                        }
                                    });
                                    cx.notify();
                                }),
                            )
                        }),
                ),
            ))
            .child(form_field(
                &self.tokens,
                self.batch_segmented_label(
                    "mosh_prediction",
                    self.i18n.t("mosh.form.prediction"),
                    cx,
                ),
                self.render_sunken_segmented_track().children(
                    prediction_options.into_iter().enumerate().map(
                        |(index, (value, label_key))| {
                            self.render_sunken_segmented_tab(
                                SharedString::from(format!("mosh-prediction-{index}")),
                                self.i18n.t(label_key),
                                !self.mixed("mosh_prediction", cx) && prediction == value,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, _window, cx| {
                                    this.update_connection_form_state(cx, |state| {
                                        if let Some(form) = state.form.as_mut() {
                                            form.assign("mosh_prediction");
                                            form.mosh_prediction = value;
                                        }
                                    });
                                    cx.notify();
                                }),
                            )
                        },
                    ),
                ),
            ))
            .child(self.form_hairline())
            .child(self.render_bootstrap_kerberos(cx))
            .child(self.form_hairline())
            .child(
                self.render_connection_field(
                    self.i18n.t("ssh.form.default_project_directory"),
                    default_project_directory,
                    self.i18n
                        .t("ssh.form.default_project_directory_placeholder"),
                    NewConnectionField::DefaultProjectDirectory,
                    false,
                    cx,
                ),
            )
            .child(self.render_connection_pre_connect_command(cx))
            .into_any_element()
    }

    pub(super) fn render_remote_desktop_form_branch(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
        active_drawer: Option<crate::form_state::ConnectionFormDrawer>,
        layout: composer::StudioLayoutMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((
            name,
            host,
            port,
            username,
            rdp_domain,
            keeps_saved_password,
            save_password,
            empty_password,
            group,
            notes,
            ssh_gateway_connection_id,
            upstream_proxy_policy,
            pre_connect_command,
            appearance_customized,
            read_only,
            vnc_options,
            session_options,
        )) = self.connection_form_state(cx).form.as_ref().map(|form| {
            (
                form.name.clone(),
                form.host.clone(),
                form.port.clone(),
                form.username.clone(),
                form.rdp_domain.clone(),
                form.remote_desktop_profile_id.is_some()
                    && form.saved_password_keychain_id.is_some(),
                form.save_password,
                form.empty_password,
                form.group.clone(),
                form.notes.clone(),
                form.remote_desktop_ssh_gateway_connection_id.clone(),
                form.upstream_proxy_policy,
                form.pre_connect_command.clone(),
                !form.icon.trim().is_empty()
                    || !form.color.trim().is_empty()
                    || !form.icon_background_color.trim().is_empty(),
                form.remote_desktop_read_only,
                form.remote_desktop_session_options.vnc.clone(),
                form.remote_desktop_session_options.clone(),
            )
        })
        else {
            return div().into_any_element();
        };
        let port_placeholder = protocol.default_port();
        let port_invalid =
            !port.trim().is_empty() && !port.trim().parse::<u16>().is_ok_and(|port| port > 0);
        let capabilities = self.environment.remote_desktop_capabilities(protocol);
        let basic = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(self.render_identity_row(
                self.i18n.t("ssh.form.name"),
                &name,
                self.i18n.t("ssh.form.name_placeholder"),
                NewConnectionField::Name,
                Some((self.i18n.t("ssh.form.group"), &group)),
                true,
                layout,
                cx,
            ))
            .child(self.render_unified_host_port_bar(
                self.i18n.t("ssh.form.host"),
                NewConnectionField::Host,
                &host,
                self.i18n.t("ssh.form.host_placeholder"),
                self.i18n.t("ssh.form.port"),
                NewConnectionField::Port,
                &port,
                port_placeholder.to_string(),
                layout.content_width,
                cx,
            ))
            .when(port_invalid, |section| {
                section.child(
                    self.render_connection_hint_with_color(
                        self.i18n
                            .t("modals.new_connection.remote_desktop_invalid_port"),
                        self.tokens.ui.error,
                    ),
                )
            })
            .into_any_element();
        #[cfg(not(target_family = "wasm"))]
        let basic = if protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp {
            let allow_import = self.connection_form_state(cx).mode()
                == crate::form_state::NewConnectionFormMode::NewConnection
                && self
                    .connection_form_state(cx)
                    .form
                    .as_ref()
                    .is_some_and(|f| f.remote_desktop_profile_id.is_none());
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(basic)
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .when(allow_import, |row| {
                            row.child(self.workspace_toolbar_action_button(
                                self.i18n.t("modals.new_connection.rdp_import"),
                                None,
                                ToolbarButtonOptions::default(),
                                cx.listener(|this, _, _, cx| this.import_rdp_file(cx)),
                            ))
                        })
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("modals.new_connection.rdp_export"),
                            None,
                            ToolbarButtonOptions::default(),
                            cx.listener(|this, _, _, cx| this.export_rdp_file(cx)),
                        )),
                )
                .into_any_element()
        } else if protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Spice {
            let allow_import = self.connection_form_state(cx).mode()
                == crate::form_state::NewConnectionFormMode::NewConnection
                && self
                    .connection_form_state(cx)
                    .form
                    .as_ref()
                    .is_some_and(|f| f.remote_desktop_profile_id.is_none());
            if allow_import {
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(basic)
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.workspace_toolbar_action_button(
                                self.i18n.t("modals.new_connection.spice_import_vv"),
                                None,
                                ToolbarButtonOptions::default(),
                                cx.listener(|this, _, _, cx| this.import_spice_vv_file(cx)),
                            )),
                    )
                    .into_any_element()
            } else {
                basic
            }
        } else {
            basic
        };
        let username_placeholder =
            if protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp {
                "Administrator".to_string()
            } else {
                self.i18n.t("modals.new_connection.remote_desktop_username")
            };
        let username_field = self.render_connection_field(
            self.i18n.t("modals.new_connection.remote_desktop_username"),
            &username,
            username_placeholder,
            NewConnectionField::Username,
            false,
            cx,
        );
        let password_field = self.render_connection_secret_field(
            self.i18n.t("ssh.form.password"),
            if empty_password {
                String::new()
            } else if keeps_saved_password {
                self.i18n
                    .t("modals.new_connection.remote_desktop_password_keep_placeholder")
            } else if protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp {
                self.i18n
                    .t("modals.new_connection.remote_desktop_password_placeholder")
            } else {
                self.i18n.t("ssh.form.password")
            },
            NewConnectionField::Password,
            cx,
        );
        let credentials_row = if protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Spice
        {
            div().w_full().child(password_field)
        } else if layout.narrow_content {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(username_field)
                .child(password_field)
        } else {
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(div().flex_1().min_w_0().child(username_field))
                .child(div().flex_1().min_w_0().child(password_field))
        };
        let empty_switch = self.render_connection_switch_row(
            "empty_password",
            "remote-desktop-empty-password",
            self.i18n.t("ssh.form.use_empty_password"),
            empty_password,
            false,
            |form| {
                form.empty_password = !form.empty_password;
                if form.empty_password {
                    form.field_focused = false;
                    form.password.zeroize();
                }
            },
            cx,
        );
        let password_switches = if !empty_password && !layout.compact_content {
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(18.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(self.render_connection_switch_row(
                            "save_password",
                            "remote-desktop-save-password",
                            self.i18n.t("ssh.form.save_password"),
                            save_password,
                            false,
                            |form| form.save_password = !form.save_password,
                            cx,
                        )),
                )
                .child(div().flex_1().min_w_0().child(empty_switch))
        } else {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .when(!empty_password, |col| {
                    col.child(self.render_connection_switch_row(
                        "save_password",
                        "remote-desktop-save-password",
                        self.i18n.t("ssh.form.save_password"),
                        save_password,
                        false,
                        |form| form.save_password = !form.save_password,
                        cx,
                    ))
                    .child(self.form_hairline())
                })
                .child(empty_switch)
        };
        let authentication = div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(credentials_row)
            .when(
                protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp,
                |col| {
                    col.child(self.render_connection_field(
                        self.i18n.t("modals.new_connection.rdp_domain"),
                        &rdp_domain,
                        String::new(),
                        NewConnectionField::RdpDomain,
                        false,
                        cx,
                    ))
                },
            )
            .child(password_switches)
            .into_any_element();

        let gateway_name = ssh_gateway_connection_id.as_deref().and_then(|id| {
            self.environment
                .connections
                .iter()
                .find(|connection| connection.id == id)
                .map(|connection| connection.name.clone())
        });
        let supports_proxy = matches!(
            protocol,
            oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp
                | oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc
        );
        let route_highlighted = ssh_gateway_connection_id.is_some()
            || (supports_proxy
                && upstream_proxy_policy != NewConnectionUpstreamProxyPolicy::Direct);
        let route_summary = if let Some(name) = gateway_name {
            name
        } else if ssh_gateway_connection_id.is_some() {
            self.i18n
                .t("modals.new_connection.remote_desktop_ssh_gateway_missing")
        } else if supports_proxy
            && upstream_proxy_policy != NewConnectionUpstreamProxyPolicy::Direct
        {
            match upstream_proxy_policy {
                NewConnectionUpstreamProxyPolicy::UseGlobal => {
                    self.i18n.t("modals.upstream_proxy.use_global")
                }
                NewConnectionUpstreamProxyPolicy::Custom => {
                    self.i18n.t("modals.upstream_proxy.custom")
                }
                NewConnectionUpstreamProxyPolicy::Direct => self
                    .i18n
                    .t("modals.new_connection.remote_desktop_ssh_gateway_direct"),
            }
        } else {
            self.i18n
                .t("modals.new_connection.remote_desktop_ssh_gateway_direct")
        };
        let vnc_preferences_only = oxideterm_remote_desktop::RemoteDesktopVncOptions {
            disable_extended_clipboard: false,
            ..vnc_options
        };
        let vnc_customized = vnc_preferences_only != Default::default();
        let vnc_summary = if vnc_customized {
            self.i18n.t("ssh.form.ssh_algorithms_custom")
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_default")
        };
        let features_customized = session_options
            != oxideterm_remote_desktop::RemoteDesktopSessionOptions {
                vnc: vnc_preferences_only,
                ..Default::default()
            };
        let features_summary = if features_customized {
            self.i18n.t("ssh.form.ssh_algorithms_custom")
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_default")
        };
        let pre_connect_customized = !pre_connect_command.trim().is_empty();
        let terminal_summary = if pre_connect_customized {
            self.i18n.t("ssh.form.ssh_algorithms_custom")
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_default")
        };
        let notes_trimmed = notes.trim();
        let notes_highlighted = !notes_trimmed.is_empty() || appearance_customized;
        let notes_summary = if !notes_trimmed.is_empty() {
            notes_trimmed
                .lines()
                .next()
                .unwrap_or(notes_trimmed)
                .to_string()
        } else if appearance_customized {
            self.i18n.t("ssh.form.ssh_algorithms_custom")
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_default")
        };

        let plugin_unavailable_banner = active_drawer
            .is_none()
            .then(|| {
                let status = match protocol {
                    oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp => {
                        self.environment.rdp_plugin_status
                    }
                    oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc => {
                        self.environment.vnc_plugin_status
                    }
                    oxideterm_remote_desktop::RemoteDesktopProtocol::Spice => {
                        self.environment.spice_plugin_status
                    }
                };
                let protocol_name = protocol.provider_id().to_uppercase();
                let (badge_label, message, button_label) = match status {
                    RemoteDesktopPluginStatus::Ready => return None,
                    RemoteDesktopPluginStatus::NotInstalled => (
                        self.i18n.t("remote_desktop.plugin_status_not_installed"),
                        self.i18n
                            .t("plugin.install_required")
                            .replace("{{name}}", &protocol_name),
                        self.i18n.t("remote_desktop.install_plugin"),
                    ),
                    RemoteDesktopPluginStatus::Disabled => (
                        self.i18n.t("remote_desktop.plugin_status_disabled"),
                        self.i18n
                            .t("remote_desktop.plugin_disabled")
                            .replace("{{name}}", &protocol_name),
                        self.i18n.t("remote_desktop.enable_plugin"),
                    ),
                    RemoteDesktopPluginStatus::Unavailable => (
                        self.i18n.t("remote_desktop.plugin_status_unavailable"),
                        self.i18n
                            .t("plugin.enable_required")
                            .replace("{{name}}", &protocol_name),
                        self.i18n.t("remote_desktop.manage_plugin"),
                    ),
                };
                Some(self.render_plugin_unavailable_banner(
                    badge_label,
                    message,
                    button_label,
                    move || FormAction::OpenRemoteDesktopPlugin(protocol),
                    cx,
                ))
            })
            .flatten();

        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .when_some(plugin_unavailable_banner, |col, banner| col.child(banner))
            .child({
                use crate::form_state::ConnectionFormDrawer;
                match active_drawer {
                    Some(ConnectionFormDrawer::Route) => {
                        let mut gateway = div().flex().flex_col().gap_4().child(
                            self.render_remote_desktop_ssh_gateway_select(
                                ssh_gateway_connection_id.as_deref(),
                                cx,
                            ),
                        );
                        if supports_proxy {
                            gateway = gateway.child(
                                self.render_connection_hint(
                                    self.i18n
                                        .t("modals.new_connection.remote_desktop_proxy_route_hint"),
                                ),
                            );
                            gateway = gateway
                                .child(self.form_hairline())
                                .child(self.render_upstream_proxy_policy_section(false, cx));
                        }
                        gateway.into_any_element()
                    }
                    Some(ConnectionFormDrawer::VncPreferences)
                        if protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc =>
                    {
                        self.render_vnc_connection_preferences(cx)
                    }
                    Some(ConnectionFormDrawer::RemoteFeatures) => {
                        self.render_remote_desktop_features(protocol, &capabilities, cx)
                    }
                    Some(ConnectionFormDrawer::Terminal) => {
                        self.render_connection_pre_connect_command(cx)
                    }
                    Some(ConnectionFormDrawer::Notes) => div()
                        .flex()
                        .flex_col()
                        .gap(px(self.tokens.metrics.modal_section_gap))
                        .child(self.render_connection_appearance_options(cx))
                        .child(self.form_hairline())
                        .child(self.render_connection_notes_fields(&notes, cx))
                        .into_any_element(),
                    _ => {
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(basic)
                            .child(self.form_hairline())
                            .child(authentication)
                            .when(
                                protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Spice,
                                |section| {
                                    section.child(self.form_hairline()).child(
                                        self.render_connection_switch_row_with_help(
                                            "remote_desktop_read_only",
                                            "spice-view-only",
                                            "spice-view-only-help",
                                            "modals.new_connection.spice_view_only",
                                            "modals.new_connection.spice_view_only_hint",
                                            read_only,
                                            false,
                                            |form| {
                                                form.remote_desktop_read_only =
                                                    !form.remote_desktop_read_only
                                            },
                                            cx,
                                        ),
                                    )
                                },
                            )
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(self.form_hairline())
                                    .child(
                                        self.render_connection_disclosure_row(
                                            "rdp-summary-Route",
                                            LucideIcon::Network,
                                            self.i18n.t(
                                                "modals.new_connection.remote_desktop_ssh_gateway",
                                            ),
                                            route_summary,
                                            route_highlighted,
                                            ConnectionFormDrawer::Route,
                                            cx,
                                        ),
                                    )
                                    .when(
                                        protocol
                                            == oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc,
                                        |rows| {
                                            rows.child(self.form_hairline())
                                                .child(self.render_connection_disclosure_row(
                                                "rdp-summary-VncPreferences",
                                                LucideIcon::Settings,
                                                self.i18n.t(
                                                    "modals.new_connection.vnc_preferences_title",
                                                ),
                                                vnc_summary,
                                                vnc_customized,
                                                ConnectionFormDrawer::VncPreferences,
                                                cx,
                                            ))
                                        },
                                    )
                                    .child(self.form_hairline())
                                    .child(self.render_connection_disclosure_row(
                                        "rdp-summary-RemoteFeatures",
                                        LucideIcon::Shield,
                                        self.i18n.t(
                                            "modals.new_connection.remote_desktop_features_title",
                                        ),
                                        features_summary,
                                        features_customized,
                                        ConnectionFormDrawer::RemoteFeatures,
                                        cx,
                                    ))
                                    .child(self.form_hairline())
                                    .child(self.render_connection_disclosure_row(
                                        "rdp-summary-Terminal",
                                        LucideIcon::Terminal,
                                        self.i18n.t("ssh.form.terminal_options"),
                                        terminal_summary,
                                        pre_connect_customized,
                                        ConnectionFormDrawer::Terminal,
                                        cx,
                                    ))
                                    .child(self.form_hairline())
                                    .child(self.render_connection_disclosure_row(
                                        "rdp-summary-Notes",
                                        LucideIcon::Sparkles,
                                        self.i18n.t("ssh.form.appearance"),
                                        notes_summary,
                                        notes_highlighted,
                                        ConnectionFormDrawer::Notes,
                                        cx,
                                    )),
                            )
                            .into_any_element()
                    }
                }
            })
            .into_any_element()
    }

    fn render_vnc_connection_preferences(&self, cx: &mut Context<Self>) -> AnyElement {
        use RemoteDesktopVncPreference::{Depth, Route};
        use oxideterm_remote_desktop::{VncDepth, VncRoute};
        let vnc = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .map(|f| f.remote_desktop_session_options.vnc.clone())
            .unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_vnc_preference_group(
                "modals.new_connection.vnc_security_policy",
                "modals.new_connection.vnc_security_policy_hint",
                VNC_SECURITY_PREFERENCES,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_vnc_preference_group(
                "modals.new_connection.vnc_session_mode",
                "modals.new_connection.vnc_session_mode_hint",
                VNC_SESSION_MODE_PREFERENCES,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_vnc_preference_group(
                "modals.new_connection.vnc_image_quality",
                "modals.new_connection.vnc_image_quality_hint",
                VNC_IMAGE_QUALITY_PREFERENCES,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_vnc_preference_group(
                "modals.new_connection.vnc_compression",
                "modals.new_connection.vnc_compression_hint",
                VNC_COMPRESSION_PREFERENCES,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_vnc_preference_group(
                "modals.new_connection.vnc_depth",
                "",
                &[
                    (
                        Depth(VncDepth::Full),
                        "modals.new_connection.vnc_depth_full",
                    ),
                    (
                        Depth(VncDepth::Rgb565),
                        "modals.new_connection.vnc_depth_16",
                    ),
                    (Depth(VncDepth::Rgb332), "modals.new_connection.vnc_depth_8"),
                ],
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_vnc_preference_group(
                "modals.new_connection.vnc_route",
                "",
                &[
                    (Route(VncRoute::Direct), "modals.upstream_proxy.direct"),
                    (
                        Route(VncRoute::Repeater),
                        "modals.new_connection.vnc_repeater",
                    ),
                    (
                        Route(VncRoute::Reverse),
                        "modals.new_connection.vnc_reverse",
                    ),
                ],
                cx,
            ))
            .when(vnc.route != VncRoute::Direct, |col| {
                col.child(
                    self.render_connection_field(
                        if vnc.route == VncRoute::Reverse {
                            self.i18n.t("modals.new_connection.vnc_listener")
                        } else {
                            self.i18n.t("modals.new_connection.vnc_repeater")
                        },
                        &vnc.route_address,
                        if vnc.route == VncRoute::Reverse {
                            "127.0.0.1:5500"
                        } else {
                            "repeater:5900"
                        }
                        .into(),
                        NewConnectionField::VncRouteAddress,
                        false,
                        cx,
                    ),
                )
                .when(vnc.route == VncRoute::Repeater, |col| {
                    col.child(self.render_connection_field(
                        self.i18n.t("modals.new_connection.vnc_repeater_id"),
                        &vnc.repeater_id,
                        String::new(),
                        NewConnectionField::VncRepeaterId,
                        false,
                        cx,
                    ))
                })
            })
            .into_any_element()
    }

    fn render_vnc_preference_group(
        &self,
        title_key: &'static str,
        hint_key: &'static str,
        preferences: &'static [(RemoteDesktopVncPreference, &str)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let current = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .map(|form| form.remote_desktop_session_options.vnc.clone())
            .unwrap_or_default();
        let key = match preferences[0].0 {
            RemoteDesktopVncPreference::Route(_) => "remote_desktop_session_options.vnc.route",
            RemoteDesktopVncPreference::Depth(_) => "remote_desktop_session_options.vnc.depth",
            RemoteDesktopVncPreference::Security(_) => {
                "remote_desktop_session_options.vnc.security_policy"
            }
            RemoteDesktopVncPreference::SessionMode(_) => {
                "remote_desktop_session_options.vnc.session_mode"
            }
            RemoteDesktopVncPreference::ImageQuality(_) => {
                "remote_desktop_session_options.vnc.image_quality"
            }
            RemoteDesktopVncPreference::Compression(_) => {
                "remote_desktop_session_options.vnc.compression"
            }
        };
        let mixed = self.mixed(key, cx);
        let options = preferences
            .iter()
            .enumerate()
            .map(|(index, (preference, label_key))| {
                let preference = *preference;
                self.render_sunken_segmented_tab(
                    SharedString::from(format!("vnc-preference-{title_key}-{index}")),
                    self.i18n.t(label_key),
                    !mixed && remote_desktop_vnc_preference_selected(&current, preference),
                )
                .whitespace_normal()
                .text_align(gpui::TextAlign::Center)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.update_connection_form_state(cx, |state| {
                            if let Some(form) = state.form.as_mut() {
                                form.assign(key);
                                apply_remote_desktop_vnc_preference(
                                    &mut form.remote_desktop_session_options.vnc,
                                    preference,
                                );
                            }
                        });
                        cx.notify();
                    }),
                )
            });

        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.one))
            .child(form_field(
                &self.tokens,
                self.i18n.t(title_key),
                self.render_sunken_segmented_track().children(options),
            ))
            .children(self.batch_reset(key, false, cx))
            .when(!hint_key.is_empty(), |col| {
                col.child(self.render_connection_hint(self.i18n.t(hint_key)))
            })
            .into_any_element()
    }

    fn render_remote_desktop_features(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
        capabilities: &oxideterm_remote_desktop::RemoteDesktopProviderCapabilities,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(not(target_family = "wasm"))]
        let folder_control = ((protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp
            && capabilities.rdp_shared_folder)
            || (protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Spice
                && capabilities.spice_webdav))
            .then(|| {
                let (selected, writable) = self
                    .connection_form_state(cx)
                    .form
                    .as_ref()
                    .map(|f| (f.rdp_shared_folder.clone(), f.rdp_shared_folder_writable))
                    .unwrap_or((None, false));
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("modals.new_connection.rdp_share_folder"),
                        None,
                        ToolbarButtonOptions::default(),
                        cx.listener(|this, _, _, cx| this.pick_rdp_shared_folder(cx)),
                    ))
                    .when_some(selected, |col, path| {
                        col.child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(self.render_connection_hint(path.display().to_string()))
                                .child(self.workspace_toolbar_action_button(
                                    self.i18n.t("common.actions.cancel"),
                                    None,
                                    ToolbarButtonOptions::default(),
                                    cx.listener(|this, _, _, cx| {
                                        this.update_connection_form_state(cx, |state| {
                                            if let Some(f) = state.form.as_mut() {
                                                f.rdp_shared_folder = None;
                                                f.rdp_shared_folder_writable = false;
                                            }
                                        });
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            self.render_connection_checkbox(
                                "rdp-shared-folder-writable",
                                self.i18n
                                    .t("modals.new_connection.rdp_share_folder_writable"),
                                writable,
                                |form| {
                                    form.rdp_shared_folder_writable =
                                        !form.rdp_shared_folder_writable
                                },
                                cx,
                            ),
                        )
                    })
            });
        #[cfg(target_family = "wasm")]
        let folder_control: Option<gpui::Div> = None;
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_remote_desktop_feature_group(
                "modals.new_connection.remote_desktop_clipboard_group",
                REMOTE_DESKTOP_CLIPBOARD_FEATURES,
                capabilities,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_remote_desktop_feature_group(
                "modals.new_connection.remote_desktop_audio_group",
                REMOTE_DESKTOP_AUDIO_FEATURES,
                capabilities,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_remote_desktop_feature_group(
                "modals.new_connection.remote_desktop_display_group",
                REMOTE_DESKTOP_DISPLAY_FEATURES,
                capabilities,
                cx,
            ))
            .child({
                    let modern = self.tokens.is_modern_shell();
                    let theme = self.tokens.ui;
                    let (selected, use_all_monitors) = self
                        .connection_form_state(cx)
                        .form
                        .as_ref()
                        .map(|form| {
                            (
                                form.remote_desktop_session_options.display.default_resolution,
                                form.remote_desktop_session_options.display.use_all_monitors,
                            )
                        })
                        .unwrap_or((None, false));
                    let mixed = self.mixed(NewConnectionForm::DEFAULT_RESOLUTION, cx);
                    let chip_radius = if modern {
                        self.tokens.radii.modern_row()
                    } else {
                        self.tokens.radii.md
                    };
                    let idle_border = if modern {
                        oxideterm_gpui_ui::control_border_color(&self.tokens)
                    } else {
                        rgb(theme.border)
                    };
                    let idle_bg = if modern {
                        oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                    } else {
                        rgb(theme.bg_secondary)
                    };
                    let hover_bg = if modern {
                        oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
                    } else {
                        rgb(theme.bg_hover)
                    };
                    let active_border = if modern {
                        rgba((theme.accent << 8) | 0x66)
                    } else {
                        rgb(theme.accent)
                    };
                    let active_bg = rgba(
                        (theme.accent << 8)
                            | if modern && !theme.is_light() {
                                0x26
                            } else {
                                0x1a
                            },
                    );
                    let choices: Vec<(Option<oxideterm_remote_desktop::RemoteDesktopSize>, String)> =
                        std::iter::once((
                            None,
                            self.i18n
                                .t("modals.new_connection.remote_desktop_default_resolution_auto"),
                        ))
                        .chain(
                            oxideterm_remote_desktop::REMOTE_DESKTOP_COMMON_RESOLUTIONS
                                .into_iter()
                                .map(|size| (Some(size), format!("{} × {}", size.width, size.height))),
                        )
                        .collect();

                    let mut options = div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .when(use_all_monitors, |row| row.opacity(0.55));
                    for (choice, label) in choices {
                        let active = !mixed && selected == choice;
                        options = options.child(
                            div()
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(px(chip_radius))
                                .border_1()
                                .border_color(if active { active_border } else { idle_border })
                                .bg(if active { active_bg } else { idle_bg })
                                .flex()
                                .items_center()
                                .justify_center()
                                .whitespace_nowrap()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .font_weight(if active {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::MEDIUM
                                })
                                .text_color(if active {
                                    rgb(theme.accent)
                                } else {
                                    rgb(theme.text_secondary)
                                })
                                .cursor_pointer()
                                .when(!active, |chip| {
                                    chip.hover(move |style| {
                                        style.bg(hover_bg).text_color(rgb(theme.text))
                                    })
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.update_connection_form_state(cx, |state| {
                                            if let Some(form) = state.form.as_mut() {
                                                form.select_default_resolution(choice);
                                            }
                                        });
                                        cx.notify();
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(label),
                        );
                    }
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(self.tokens.spacing.one))
                        .child(form_field(
                            &self.tokens,
                            self.batch_segmented_label(
                                NewConnectionForm::DEFAULT_RESOLUTION,
                                self.i18n.t(
                                    "modals.new_connection.remote_desktop_default_resolution",
                                ),
                                cx,
                            ),
                            options,
                        ))
                        .children(self.batch_reset(
                            NewConnectionForm::DEFAULT_RESOLUTION,
                            false,
                            cx,
                        ))
                        .when(use_all_monitors, |section| {
                            section.child(self.render_connection_hint(self.i18n.t(
                                "modals.new_connection.remote_desktop_default_resolution_multimon_hint",
                            )))
                        })
            })
            .child(self.form_hairline())
            .child({
                let selected = self
                    .connection_form_state(cx)
                    .form
                    .as_ref()
                    .and_then(|form| form.remote_desktop_session_options.video_decode);
                let mixed = self.mixed(NewConnectionForm::VIDEO_DECODE, cx);
                let choices: Vec<Option<oxideterm_remote_desktop::VideoDecodePreference>> =
                    std::iter::once(None)
                        .chain(oxideterm_remote_desktop::VideoDecodePreference::ALL.map(Some))
                        .collect();
                let active_index = choices.iter().position(|choice| !mixed && *choice == selected);
                let control = oxideterm_gpui_ui::tabs::spring_tabs_list_fill(
                    &self.tokens,
                    "connection-form-remote-desktop-decode",
                    active_index,
                    choices
                        .into_iter()
                        .map(|choice| {
                            let key = choice
                                .map_or("remote_desktop.decode_inherit", |mode| mode.label_key());
                            oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                                &self.tokens,
                                self.i18n.t(key),
                                !mixed && selected == choice,
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.update_connection_form_state(cx, |state| {
                                        if let Some(form) = state.form.as_mut() {
                                            form.select_video_decode(choice);
                                        }
                                    });
                                    cx.notify();
                                    cx.stop_propagation();
                                }),
                            )
                            .into_any_element()
                        })
                        .collect(),
                );
                form_field(
                    &self.tokens,
                    self.batch_segmented_label(NewConnectionForm::VIDEO_DECODE, self.i18n.t("remote_desktop.decode_mode"), cx),
                    control,
                )
            })
            .child(self.form_hairline())
            .child({
                use oxideterm_remote_desktop::RemoteDesktopModifierPreset;
                let modern = self.tokens.is_modern_shell();
                let theme = self.tokens.ui;
                let selected = self
                    .connection_form_state(cx)
                    .form
                    .as_ref()
                    .and_then(|f| f.remote_desktop_session_options.keyboard.modifier_preset);
                let mixed = self.mixed(NewConnectionForm::MODIFIER_PRESET, cx);
                let chip_radius = if modern {
                    self.tokens.radii.modern_row()
                } else {
                    self.tokens.radii.md
                };
                let idle_border = if modern {
                    oxideterm_gpui_ui::control_border_color(&self.tokens)
                } else {
                    rgb(theme.border)
                };
                let idle_bg = if modern {
                    oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                } else {
                    rgb(theme.bg_secondary)
                };
                let hover_bg = if modern {
                    oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
                } else {
                    rgb(theme.bg_hover)
                };
                let active_border = if modern {
                    rgba((theme.accent << 8) | 0x66)
                } else {
                    rgb(theme.accent)
                };
                let active_bg = rgba(
                    (theme.accent << 8)
                        | if modern && !theme.is_light() {
                            0x26
                        } else {
                            0x1a
                        },
                );
                let mut options = div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0));
                for (choice, label_key) in [
                    (None, "remote_desktop.keys_mapping_inherit"),
                    (
                        Some(RemoteDesktopModifierPreset::Passthrough),
                        "remote_desktop.keys_mapping_passthrough",
                    ),
                    (
                        Some(RemoteDesktopModifierPreset::MacCommandToControl),
                        "remote_desktop.keys_mapping_cmd_to_ctrl",
                    ),
                    (
                        Some(RemoteDesktopModifierPreset::SwapCommandControl),
                        "remote_desktop.keys_mapping_swap_cmd_ctrl",
                    ),
                    (
                        Some(RemoteDesktopModifierPreset::SwapAltMeta),
                        "remote_desktop.keys_mapping_swap_alt_meta",
                    ),
                ] {
                    let active = !mixed && selected == choice;
                    options = options.child(
                        div()
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded(px(chip_radius))
                            .border_1()
                            .border_color(if active { active_border } else { idle_border })
                            .bg(if active { active_bg } else { idle_bg })
                            .flex()
                            .items_center()
                            .justify_center()
                            .whitespace_nowrap()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(if active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                            .text_color(if active {
                                rgb(theme.accent)
                            } else {
                                rgb(theme.text_secondary)
                            })
                            .cursor_pointer()
                            .when(!active, |chip| {
                                chip.hover(move |style| {
                                    style.bg(hover_bg).text_color(rgb(theme.text))
                                })
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, _window, cx| {
                                    this.update_connection_form_state(cx, |state| {
                                        if let Some(form) = state.form.as_mut() {
                                            form.select_modifier_preset(choice);
                                        }
                                    });
                                    cx.notify();
                                    cx.stop_propagation();
                                }),
                            )
                            .child(self.i18n.t(label_key)),
                    );
                }
                form_field(
                    &self.tokens,
                    self.batch_segmented_label(NewConnectionForm::MODIFIER_PRESET, self.i18n.t("remote_desktop.keys_mapping_title"), cx),
                    options,
                )
            })
            .children(folder_control)
            .when(
                protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp,
                |features| {
                    features
                        .child(self.form_hairline())
                        .child(self.render_rdp_network_profile(cx))
                        .child(self.form_hairline())
                        .child({
                            let opt = self
                                .connection_form_state(cx)
                                .form
                                .as_ref()
                                .map(|f| f.remote_desktop_session_options.rdp.clone())
                                .unwrap_or_default();
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(self.render_connection_switch_row(
                                    "remote_desktop_session_options.rdp.negotiate_kerberos", "rdp-negotiate-kerberos",
                                    self.i18n.t("modals.new_connection.rdp_kerberos"),
                                    opt.negotiate_kerberos,
                                    false,
                                    |f| {
                                        f.remote_desktop_session_options.rdp.negotiate_kerberos ^=
                                            true
                                    },
                                    cx,
                                ))
                                .child(self.render_connection_field(
                                    self.i18n.t("modals.new_connection.rdp_start_program"),
                                    &opt.alternate_shell,
                                    String::new(),
                                    NewConnectionField::RdpAlternateShell,
                                    false,
                                    cx,
                                ))
                                .child(self.render_connection_field(
                                    self.i18n.t("modals.new_connection.rdp_work_dir"),
                                    &opt.work_dir,
                                    String::new(),
                                    NewConnectionField::RdpWorkDir,
                                    false,
                                    cx,
                                ))
                                .when(capabilities.rdp_printer || opt.redirect_printer, |col| {
                                    col.child(self.render_connection_switch_row(
                                        "remote_desktop_session_options.rdp.redirect_printer", "rdp-local-printer",
                                        self.i18n.t("modals.new_connection.rdp_printer"),
                                        opt.redirect_printer,
                                        false,
                                        |f| {
                                            f.remote_desktop_session_options.rdp.redirect_printer ^=
                                                true
                                        },
                                        cx,
                                    ))
                                })
                        })
                        .child(self.form_hairline())
                        .child(self.render_remote_desktop_feature_group(
                            "modals.new_connection.remote_desktop_compatibility_group",
                            RDP_COMPATIBILITY_FEATURES,
                            capabilities,
                            cx,
                        ))
                },
            )
            .when(
                protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc,
                |features| {
                    features.child(self.form_hairline()).child(
                        self.render_remote_desktop_feature_group(
                            "modals.new_connection.remote_desktop_compatibility_group",
                            VNC_COMPATIBILITY_FEATURES,
                            capabilities,
                            cx,
                        ),
                    )
                },
            )
            .when(
                protocol == oxideterm_remote_desktop::RemoteDesktopProtocol::Spice,
                |features| {
                    let (spice, tls_port_text) = self
                        .connection_form_state(cx)
                        .form
                        .as_ref()
                        .map(|f| {
                            (
                                f.remote_desktop_session_options.spice.clone(),
                                f.spice_tls_port_text.clone(),
                            )
                        })
                        .unwrap_or_default();
                    let compressions = [
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceCompression::Auto,
                            "Auto",
                        ),
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceCompression::Off,
                            "Off",
                        ),
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceCompression::Glz,
                            "GLZ",
                        ),
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceCompression::Lz,
                            "LZ",
                        ),
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceCompression::Quic,
                            "QUIC",
                        ),
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceCompression::Lz4,
                            "LZ4",
                        ),
                    ];
                    let codecs = [
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceVideoCodec::Auto,
                            "Auto",
                        ),
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceVideoCodec::Mjpeg,
                            "MJPEG",
                        ),
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceVideoCodec::Vp8,
                            "VP8",
                        ),
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceVideoCodec::H264,
                            "H.264",
                        ),
                        (
                            oxideterm_remote_desktop::RemoteDesktopSpiceVideoCodec::Vp9,
                            "VP9",
                        ),
                    ];
                    features
                        .child(self.form_hairline())
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(self.render_connection_field(
                                    self.i18n.t("modals.new_connection.spice_tls_port"),
                                    &tls_port_text,
                                    "5901".to_string(),
                                    NewConnectionField::SpiceTlsPort,
                                    false,
                                    cx,
                                ))
                                .child(self.render_connection_field(
                                    self.i18n.t("modals.new_connection.spice_host_subject"),
                                    &spice.host_subject,
                                    String::new(),
                                    NewConnectionField::SpiceHostSubject,
                                    false,
                                    cx,
                                ))
                                .child(self.render_connection_field(
                                    self.i18n.t("modals.new_connection.spice_tls_ciphers"),
                                    &spice.tls_ciphers,
                                    String::new(),
                                    NewConnectionField::SpiceTlsCiphers,
                                    false,
                                    cx,
                                ))
                                .child(self.render_connection_field(
                                    self.i18n.t("modals.new_connection.spice_proxy"),
                                    &spice.proxy,
                                    "http://proxy:3128".to_string(),
                                    NewConnectionField::SpiceProxy,
                                    false,
                                    cx,
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .map(|row| {
                                            #[cfg(not(target_family = "wasm"))]
                                            let row = row.child(
                                                self.workspace_toolbar_action_button(
                                                    self.i18n
                                                        .t("modals.new_connection.spice_load_ca"),
                                                    None,
                                                    ToolbarButtonOptions::default(),
                                                    cx.listener(|this, _, _, cx| {
                                                        this.pick_spice_ca_cert(cx)
                                                    }),
                                                ),
                                            );
                                            row
                                        })
                                        .when(!spice.ca_cert_pem.is_empty(), |row| {
                                            row.child(
                                                self.render_connection_hint(
                                                    self.i18n
                                                        .t("modals.new_connection.spice_ca_loaded"),
                                                ),
                                            )
                                            .child(
                                                self.workspace_toolbar_action_button(
                                                    self.i18n.t("common.actions.cancel"),
                                                    None,
                                                    ToolbarButtonOptions::default(),
                                                    cx.listener(|this, _, _, cx| {
                                                        this.update_connection_form_state(
                                                            cx,
                                                            |state| {
                                                                if let Some(f) = state.form.as_mut()
                                                                {
                                                                    f.remote_desktop_session_options
                                                                .spice
                                                                .ca_cert_pem
                                                                .clear();
                                                                }
                                                            },
                                                        );
                                                        cx.notify();
                                                    }),
                                                ),
                                            )
                                        }),
                                ),
                        )
                        .child(self.form_hairline())
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(form_field(
                                    &self.tokens,
                                    self.batch_segmented_label("remote_desktop_session_options.spice.image_compression", self.i18n.t("modals.new_connection.spice_image_compression"), cx),
                                    div().flex().flex_wrap().gap_1().children(
                                        compressions.into_iter().enumerate().map(
                                            |(idx, (choice, label))| {
                                                self.render_sunken_segmented_tab(
                                                    SharedString::from(format!(
                                                        "spice-compression-{idx}"
                                                    )),
                                                    label.to_string(),
                                                    !self.mixed("remote_desktop_session_options.spice.image_compression",cx) && spice.image_compression == choice,
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.update_connection_form_state(
                                                            cx,
                                                            |state| {
                                                                if let Some(f) = state.form.as_mut()
                                                                {
                                                                    f.assign("remote_desktop_session_options.spice.image_compression");f.remote_desktop_session_options
                                                                        .spice
                                                                        .image_compression = choice;
                                                                }
                                                            },
                                                        );
                                                        cx.notify();
                                                    }),
                                                )
                                            },
                                        ),
                                    ),
                                ))
                                .child(form_field(
                                    &self.tokens,
                                    self.batch_segmented_label("remote_desktop_session_options.spice.video_codec", self.i18n.t("modals.new_connection.spice_video_codec"), cx),
                                    div().flex().flex_wrap().gap_1().children(
                                        codecs.into_iter().enumerate().map(
                                            |(idx, (choice, label))| {
                                                self.render_sunken_segmented_tab(
                                                    SharedString::from(format!(
                                                        "spice-video-codec-{idx}"
                                                    )),
                                                    label.to_string(),
                                                    !self.mixed("remote_desktop_session_options.spice.video_codec",cx) && spice.video_codec == choice,
                                                )
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.update_connection_form_state(
                                                            cx,
                                                            |state| {
                                                                if let Some(f) = state.form.as_mut()
                                                                {
                                                                    f.assign("remote_desktop_session_options.spice.video_codec");f.remote_desktop_session_options
                                                                        .spice
                                                                        .video_codec = choice;
                                                                }
                                                            },
                                                        );
                                                        cx.notify();
                                                    }),
                                                )
                                            },
                                        ),
                                    ),
                                ))
                                .child(self.render_connection_switch_row(
                                    "remote_desktop_session_options.spice.usb_redirection", "spice-usb-redirection",
                                    self.i18n.t("modals.new_connection.spice_usb_redirection"),
                                    spice.usb_redirection,
                                    false,
                                    |f| {
                                        f.remote_desktop_session_options.spice.usb_redirection ^=
                                            true
                                    },
                                    cx,
                                ))
                                .child(self.render_connection_switch_row(
                                    "remote_desktop_session_options.spice.smartcard", "spice-smartcard",
                                    self.i18n.t("modals.new_connection.spice_smartcard"),
                                    spice.smartcard,
                                    false,
                                    |f| f.remote_desktop_session_options.spice.smartcard ^= true,
                                    cx,
                                ))
                                .child(self.render_connection_switch_row(
                                    "remote_desktop_session_options.spice.disable_wallpaper", "spice-disable-wallpaper",
                                    self.i18n.t("modals.new_connection.spice_disable_wallpaper"),
                                    spice.disable_wallpaper,
                                    false,
                                    |f| {
                                        f.remote_desktop_session_options.spice.disable_wallpaper ^=
                                            true
                                    },
                                    cx,
                                ))
                                .child(
                                    self.render_connection_switch_row(
                                        "remote_desktop_session_options.spice.disable_font_smooth", "spice-disable-font-smooth",
                                        self.i18n
                                            .t("modals.new_connection.spice_disable_font_smooth"),
                                        spice.disable_font_smooth,
                                        false,
                                        |f| {
                                            f.remote_desktop_session_options
                                                .spice
                                                .disable_font_smooth ^= true
                                        },
                                        cx,
                                    ),
                                )
                                .child(self.render_connection_switch_row(
                                    "remote_desktop_session_options.spice.disable_animation", "spice-disable-animation",
                                    self.i18n.t("modals.new_connection.spice_disable_animation"),
                                    spice.disable_animation,
                                    false,
                                    |f| {
                                        f.remote_desktop_session_options.spice.disable_animation ^=
                                            true
                                    },
                                    cx,
                                )),
                        )
                },
            )
            .into_any_element()
    }

    fn render_rdp_network_profile(&self, cx: &mut Context<Self>) -> AnyElement {
        let selected_profile = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .map(|form| form.remote_desktop_session_options.rdp.network_profile)
            .unwrap_or_default();
        let options =
            RDP_NETWORK_PROFILES
                .iter()
                .enumerate()
                .map(|(index, (network_profile, label_key))| {
                    let network_profile = *network_profile;
                    self.render_sunken_segmented_tab(
                        SharedString::from(format!("rdp-network-profile-{index}")),
                        self.i18n.t(label_key),
                        !self.mixed("remote_desktop_session_options.rdp.network_profile", cx)
                            && selected_profile == network_profile,
                    )
                    .whitespace_normal()
                    .text_align(gpui::TextAlign::Center)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.update_connection_form_state(cx, |state| {
                                if let Some(form) = state.form.as_mut() {
                                    form.assign(
                                        "remote_desktop_session_options.rdp.network_profile",
                                    );
                                    form.remote_desktop_session_options.rdp.network_profile =
                                        network_profile;
                                }
                            });
                            cx.notify();
                        }),
                    )
                });

        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.one))
            .child(form_field(
                &self.tokens,
                self.batch_segmented_label(
                    "remote_desktop_session_options.rdp.network_profile",
                    self.i18n
                        .t("modals.new_connection.remote_desktop_rdp_network_profile"),
                    cx,
                ),
                self.render_sunken_segmented_track().children(options),
            ))
            .child(
                self.render_connection_hint(
                    self.i18n
                        .t("modals.new_connection.remote_desktop_rdp_network_profile_hint"),
                ),
            )
            .into_any_element()
    }

    fn render_remote_desktop_feature_group(
        &self,
        title_key: &str,
        features: &[(RemoteDesktopSessionFeature, &str, &str)],
        capabilities: &oxideterm_remote_desktop::RemoteDesktopProviderCapabilities,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut list = div().flex().flex_col().gap(px(2.0));
        for (index, (feature, label_key, hint_key)) in features.iter().enumerate() {
            if index > 0 {
                list = list.child(self.form_hairline());
            }
            list = list.child(self.render_remote_desktop_feature_row(
                self.i18n.t(label_key),
                self.i18n.t(hint_key),
                remote_desktop_feature_supported(capabilities, *feature),
                *feature,
                cx,
            ));
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .px(px(2.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t(title_key)),
            )
            .child(list)
            .into_any_element()
    }

    fn render_remote_desktop_feature_row(
        &self,
        label: String,
        hint: String,
        supported: bool,
        feature: RemoteDesktopSessionFeature,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let selected = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .is_some_and(|form| {
                supported
                    && remote_desktop_feature_selected(
                        &form.remote_desktop_session_options,
                        feature,
                    )
            });
        let hint = if supported {
            hint
        } else {
            format!(
                "{hint} · {}",
                self.i18n
                    .t("modals.new_connection.remote_desktop_feature_unsupported")
            )
        };
        let key = match feature {
            RemoteDesktopSessionFeature::ClipboardText => {
                "remote_desktop_session_options.clipboard.text"
            }
            RemoteDesktopSessionFeature::ClipboardImages => {
                "remote_desktop_session_options.clipboard.images"
            }
            RemoteDesktopSessionFeature::ClipboardFiles => {
                "remote_desktop_session_options.clipboard.files"
            }
            RemoteDesktopSessionFeature::AudioPlayback => {
                "remote_desktop_session_options.audio.playback"
            }
            RemoteDesktopSessionFeature::AudioCapture => {
                "remote_desktop_session_options.audio.capture"
            }
            RemoteDesktopSessionFeature::MultiMonitor => {
                "remote_desktop_session_options.display.use_all_monitors"
            }
            RemoteDesktopSessionFeature::DisableRdpGraphicsPipeline => {
                "remote_desktop_session_options.rdp.disable_graphics_pipeline"
            }
            RemoteDesktopSessionFeature::DisableVncExtendedClipboard => {
                "remote_desktop_session_options.vnc.disable_extended_clipboard"
            }
        };
        let mixed = self.mixed(key, cx);
        let disabled = !supported;
        let row_id = SharedString::from(format!("remote-desktop-feature-{feature:?}"));
        let switch_id = SharedString::from(format!("track-remote-desktop-feature-{feature:?}"));

        div()
            .id(row_id)
            .w_full()
            .py(px(6.0))
            .px(px(2.0))
            .rounded(px(self.tokens.radii.sm))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .cursor(if supported {
                CursorStyle::PointingHand
            } else {
                CursorStyle::Arrow
            })
            .when(supported, |row| {
                row.hover(|el| el.bg(rgba((theme.bg_hover << 8) | 0x45)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .text_color(rgb(if supported {
                                theme.text
                            } else {
                                theme.text_muted
                            }))
                            .child(label),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(if supported {
                                theme.text_muted
                            } else {
                                theme.warning
                            }))
                            .child(hint),
                    ),
            )
            .children(self.batch_reset(key, false, cx))
            .child(if mixed {
                oxideterm_gpui_ui::checkbox_with_state(
                    &self.tokens,
                    switch_id,
                    String::new(),
                    oxideterm_gpui_ui::CheckboxState::Indeterminate,
                    oxideterm_gpui_ui::CheckboxOptions {
                        disabled,
                        ..Default::default()
                    },
                )
                .into_any_element()
            } else {
                switch_with(
                    &self.tokens,
                    switch_id,
                    "",
                    selected,
                    SwitchOptions {
                        disabled: !supported,
                        ..SwitchOptions::default()
                    },
                )
                .into_any_element()
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    if supported {
                        this.update_connection_form_state(cx, |state| {
                            if let Some(form) = state.form.as_mut() {
                                form.assign(key);
                                if selected && mixed {
                                    return;
                                }
                                // Session feature choices are immutable once the helper starts.
                                toggle_remote_desktop_feature(
                                    &mut form.remote_desktop_session_options,
                                    feature,
                                );
                            }
                        });
                    }
                    this.close_new_connection_select(cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    pub(super) fn render_telnet_form_branch(
        &self,
        active_drawer: Option<crate::form_state::ConnectionFormDrawer>,
        layout: composer::StudioLayoutMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((
            host,
            port,
            profile_name,
            notes,
            upstream_proxy_policy,
            terminal_customized,
            appearance_customized,
        )) = self.connection_form_state(cx).form.as_ref().map(|form| {
            (
                form.host.clone(),
                form.port.clone(),
                form.telnet_profile_name.clone(),
                form.notes.clone(),
                form.upstream_proxy_policy,
                form.terminal != Default::default() || !form.pre_connect_command.trim().is_empty(),
                !form.icon.trim().is_empty()
                    || !form.color.trim().is_empty()
                    || !form.icon_background_color.trim().is_empty(),
            )
        })
        else {
            return div().into_any_element();
        };
        let telnet_port_invalid = !port.trim().is_empty() && port.trim().parse::<u16>().is_err();
        let route_highlighted = upstream_proxy_policy != NewConnectionUpstreamProxyPolicy::Direct;
        let route_summary = match upstream_proxy_policy {
            NewConnectionUpstreamProxyPolicy::UseGlobal => {
                self.i18n.t("modals.upstream_proxy.use_global")
            }
            NewConnectionUpstreamProxyPolicy::Direct => self.i18n.t("modals.upstream_proxy.direct"),
            NewConnectionUpstreamProxyPolicy::Custom => self.i18n.t("modals.upstream_proxy.custom"),
        };
        let terminal_summary = if terminal_customized {
            self.i18n.t("ssh.form.ssh_algorithms_custom")
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_default")
        };
        let notes_trimmed = notes.trim();
        let notes_highlighted = !notes_trimmed.is_empty() || appearance_customized;
        let notes_summary = if !notes_trimmed.is_empty() {
            notes_trimmed
                .lines()
                .next()
                .unwrap_or(notes_trimmed)
                .to_string()
        } else if appearance_customized {
            self.i18n.t("ssh.form.ssh_algorithms_custom")
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_default")
        };

        use crate::form_state::ConnectionFormDrawer;
        let basic = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                self.render_identity_row(
                    self.i18n.t("modals.new_connection.telnet_profile_name"),
                    &profile_name,
                    self.i18n
                        .t("modals.new_connection.telnet_profile_name_placeholder"),
                    NewConnectionField::TelnetProfileName,
                    None,
                    true,
                    layout,
                    cx,
                ),
            )
            .child(self.render_unified_host_port_bar(
                self.i18n.t("modals.new_connection.telnet_host"),
                NewConnectionField::Host,
                &host,
                self.i18n.t("modals.new_connection.telnet_host_placeholder"),
                self.i18n.t("modals.new_connection.telnet_port"),
                NewConnectionField::Port,
                &port,
                TELNET_DEFAULT_PORT_TEXT.to_string(),
                layout.content_width,
                cx,
            ))
            .when(telnet_port_invalid, |section| {
                section.child(self.render_connection_hint_with_color(
                    self.i18n.t("modals.new_connection.telnet_invalid_port"),
                    self.tokens.ui.error,
                ))
            })
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(self.form_hairline())
                    .child(self.render_connection_disclosure_row(
                        "telnet-summary-Route",
                        LucideIcon::Network,
                        self.i18n.t("ssh.form.connection_route"),
                        route_summary,
                        route_highlighted,
                        ConnectionFormDrawer::Route,
                        cx,
                    ))
                    .child(self.form_hairline())
                    .child(self.render_connection_disclosure_row(
                        "telnet-summary-Terminal",
                        LucideIcon::Terminal,
                        self.i18n.t("ssh.form.terminal_options"),
                        terminal_summary,
                        terminal_customized,
                        ConnectionFormDrawer::Terminal,
                        cx,
                    ))
                    .child(self.form_hairline())
                    .child(self.render_connection_disclosure_row(
                        "telnet-summary-Notes",
                        LucideIcon::Sparkles,
                        self.i18n.t("ssh.form.appearance"),
                        notes_summary,
                        notes_highlighted,
                        ConnectionFormDrawer::Notes,
                        cx,
                    )),
            )
            .into_any_element();
        match active_drawer {
            Some(ConnectionFormDrawer::Route) => {
                self.render_upstream_proxy_policy_section(false, cx)
            }
            Some(ConnectionFormDrawer::Terminal) => div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.metrics.modal_section_gap))
                .child(self.render_connection_terminal_options(layout.narrow_content, cx))
                .child(self.form_hairline())
                .child(self.render_connection_pre_connect_command(cx))
                .into_any_element(),
            Some(ConnectionFormDrawer::Notes) => div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.metrics.modal_section_gap))
                .child(self.render_connection_appearance_options(cx))
                .child(self.form_hairline())
                .child(self.render_connection_notes_fields(&notes, cx))
                .into_any_element(),
            _ => basic,
        }
    }

    pub(in crate::views) fn refresh_serial_ports(&mut self, cx: &mut Context<Self>) {
        let scan = std::sync::Arc::new(());
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.serial_scan = Some(scan.clone());
                form.serial_ports_loading = true;
                form.error = None;
            }
        });
        cx.notify();

        let ports = self.serial_ports.clone();
        let task = cx.background_executor().spawn(async move { ports() });
        cx.spawn(async move |weak, cx| {
            let result = task.await;
            let _ = weak.update(cx, |this, cx| this.finish_serial_scan(scan, result, cx));
        })
        .detach();
    }

    fn finish_serial_scan(
        &self,
        scan: std::sync::Arc<()>,
        result: Result<Vec<crate::form_model::SerialPortInfo>, String>,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut()
                && form
                    .serial_scan
                    .as_ref()
                    .is_some_and(|active| std::sync::Arc::ptr_eq(active, &scan))
            {
                form.serial_scan = None;
                form.serial_ports_loading = false;
                match result {
                    Ok(ports) => form.apply_serial_ports(ports),
                    Err(error) => {
                        form.error = Some(format!(
                            "{}: {error}",
                            self.i18n
                                .t("modals.new_connection.serial_load_ports_failed")
                        ));
                    }
                }
            }
        });
        cx.notify();
    }

    pub(super) fn render_serial_form_branch(
        &self,
        active_drawer: Option<crate::form_state::ConnectionFormDrawer>,
        layout: composer::StudioLayoutMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((
            ports,
            baud_rate,
            data_bits,
            stop_bits,
            parity,
            flow_control,
            profile_name,
            notes,
            terminal_customized,
            appearance_customized,
        )) = self.connection_form_state(cx).form.as_ref().map(|form| {
            (
                form.serial_ports.clone(),
                form.serial_baud_rate.clone(),
                form.serial_data_bits,
                form.serial_stop_bits,
                form.serial_parity,
                form.serial_flow_control,
                form.serial_profile_name.clone(),
                form.notes.clone(),
                form.terminal != Default::default() || !form.pre_connect_command.trim().is_empty(),
                !form.icon.trim().is_empty()
                    || !form.color.trim().is_empty()
                    || !form.icon_background_color.trim().is_empty(),
            )
        })
        else {
            return div().into_any_element();
        };
        let serial_baud_rate_invalid = !baud_rate.trim().is_empty()
            && !baud_rate.trim().parse::<u32>().is_ok_and(|baud| baud > 0);
        let baud_field = div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(self.render_connection_field(
                self.i18n.t("modals.new_connection.serial_baud_rate"),
                &baud_rate,
                "115200".to_string(),
                NewConnectionField::SerialBaudRate,
                false,
                cx,
            ))
            .when(serial_baud_rate_invalid, |section| {
                section.child(
                    self.render_connection_hint_with_color(
                        self.i18n
                            .t("modals.new_connection.serial_invalid_baud_rate"),
                        self.tokens.ui.error,
                    ),
                )
            });
        let data_bits_field = self.render_serial_u8_select(
            self.i18n.t("modals.new_connection.serial_data_bits"),
            NewConnectionSelect::SerialDataBits,
            &[(5, "5"), (6, "6"), (7, "7"), (8, "8")],
            data_bits,
            cx,
        );
        let stop_bits_field = self.render_serial_u8_select(
            self.i18n.t("modals.new_connection.serial_stop_bits"),
            NewConnectionSelect::SerialStopBits,
            &[(1, "1"), (2, "2")],
            stop_bits,
            cx,
        );
        let parity_field = self.render_serial_parity_select(parity, cx);
        let flow_field = self.render_serial_flow_select(flow_control, cx);

        let baud_row = if layout.narrow_content {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(baud_field)
                .child(data_bits_field)
        } else {
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(div().flex_1().min_w_0().child(baud_field))
                .child(div().flex_1().min_w_0().child(data_bits_field))
        };
        let framing_row = if layout.narrow_content {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(stop_bits_field)
                .child(parity_field)
                .child(flow_field)
        } else {
            div()
                .w_full()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(div().flex_1().min_w_0().child(stop_bits_field))
                .child(div().flex_1().min_w_0().child(parity_field))
                .child(div().flex_1().min_w_0().child(flow_field))
        };
        let parameters = div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_serial_port_field(&ports, cx))
            .child(baud_row)
            .child(framing_row)
            .into_any_element();
        let terminal_summary = if terminal_customized {
            self.i18n.t("ssh.form.ssh_algorithms_custom")
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_default")
        };
        let notes_trimmed = notes.trim();
        let notes_highlighted = !notes_trimmed.is_empty() || appearance_customized;
        let notes_summary = if !notes_trimmed.is_empty() {
            notes_trimmed
                .lines()
                .next()
                .unwrap_or(notes_trimmed)
                .to_string()
        } else if appearance_customized {
            self.i18n.t("ssh.form.ssh_algorithms_custom")
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_default")
        };

        use crate::form_state::ConnectionFormDrawer;
        match active_drawer {
            Some(ConnectionFormDrawer::Terminal) => div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.metrics.modal_section_gap))
                .child(self.render_connection_terminal_options(layout.narrow_content, cx))
                .child(self.form_hairline())
                .child(self.render_connection_pre_connect_command(cx))
                .into_any_element(),
            Some(ConnectionFormDrawer::Notes) => div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.metrics.modal_section_gap))
                .child(self.render_connection_appearance_options(cx))
                .child(self.form_hairline())
                .child(self.render_connection_notes_fields(&notes, cx))
                .into_any_element(),
            _ => div()
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    self.render_identity_row(
                        self.i18n.t("modals.new_connection.serial_profile_name"),
                        &profile_name,
                        self.i18n
                            .t("modals.new_connection.serial_profile_name_placeholder"),
                        NewConnectionField::SerialProfileName,
                        None,
                        true,
                        layout,
                        cx,
                    ),
                )
                .child(self.form_hairline())
                .child(parameters)
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(self.form_hairline())
                        .child(self.render_connection_disclosure_row(
                            "serial-summary-Terminal",
                            LucideIcon::Terminal,
                            self.i18n.t("ssh.form.terminal_options"),
                            terminal_summary,
                            terminal_customized,
                            ConnectionFormDrawer::Terminal,
                            cx,
                        ))
                        .child(self.form_hairline())
                        .child(self.render_connection_disclosure_row(
                            "serial-summary-Notes",
                            LucideIcon::Sparkles,
                            self.i18n.t("ssh.form.appearance"),
                            notes_summary,
                            notes_highlighted,
                            ConnectionFormDrawer::Notes,
                            cx,
                        )),
                )
                .into_any_element(),
        }
    }

    fn render_serial_port_field(
        &self,
        ports: &[crate::form_model::SerialPortInfo],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(form) = self.connection_form_state(cx).form.as_ref() else {
            return div().into_any_element();
        };
        let loading = form.serial_ports_loading;
        let selected_port = form.serial_port_path.clone();
        let port_selector = if ports.is_empty() {
            self.render_connection_hint(if loading {
                self.i18n.t("modals.new_connection.serial_loading_ports")
            } else {
                self.i18n.t("modals.new_connection.serial_no_ports")
            })
        } else {
            let selected_label = ports
                .iter()
                .find(|port| port.port_path == selected_port)
                .map(serial_port_display_label)
                .unwrap_or_else(|| {
                    if selected_port.trim().is_empty() {
                        self.i18n
                            .t("modals.new_connection.serial_select_detected_port")
                    } else {
                        selected_port.clone()
                    }
                });
            // Tauri renders detected serial ports as a Radix Select below the
            // editable path input; keep manual entry and detected-choice paths separate.
            self.render_new_connection_select_control(
                NewConnectionSelect::SerialPort,
                selected_label,
                selected_port.trim().is_empty(),
                false,
                cx,
            )
        };

        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(self.tokens.spacing.three))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text))
                            .child(format!(
                                "{} *",
                                self.i18n.t("modals.new_connection.serial_port")
                            )),
                    )
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("modals.new_connection.serial_refresh_ports"),
                        Some(if loading {
                            self.render_loading_icon(
                                "serial-ports-loading",
                                14.0,
                                rgb(self.tokens.ui.text),
                            )
                        } else {
                            Self::render_lucide_icon(
                                LucideIcon::RefreshCw,
                                14.0,
                                rgb(self.tokens.ui.text),
                            )
                        }),
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Outline,
                                size: ButtonSize::Sm,
                                disabled: loading,
                                ..ButtonOptions::default()
                            },
                            ..ToolbarButtonOptions::default()
                        },
                        cx.listener(|this, _event, _window, cx| {
                            this.refresh_serial_ports(cx);
                            cx.stop_propagation();
                        }),
                    )),
            )
            .child(self.render_connection_input(
                &selected_port,
                self.i18n.t("modals.new_connection.serial_port_placeholder"),
                NewConnectionField::SerialPortPath,
                false,
                cx,
            ))
            .child(port_selector)
            .into_any_element()
    }
}

// Browser forms share text fields, but have no local engine or Kubernetes runtime.
#[cfg(not(target_family = "wasm"))]
impl ConnectionFormView {
    /// Lists reachable container engines. Socket probing is filesystem-only
    /// but still touches `/var/run`, and kubeconfig inference awaits config
    /// loading, so both run on the background runtime like BLE discovery.
    pub(in crate::views) fn refresh_container_engines(
        &mut self,
        reset_selection: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((engines_generation, previous_target, owner)) =
            self.update_connection_form_state(cx, |state| {
                state.form.as_mut().and_then(|form| {
                    // A discovery already in flight returns the same fresh
                    // list; starting another would cancel the pending reply
                    // together with the catalog backfill (engine and container
                    // name) it carries.
                    if !reset_selection && form.container.engines_loading {
                        return None;
                    }
                    // Discovery guards on its own token: a container list
                    // reload during discovery bumps only the shared
                    // generation, and dropping the engine reply on it would
                    // leave `engines_loading` set forever.
                    form.container.engines_generation += 1;
                    form.container.engines_loading = true;
                    if reset_selection {
                        form.container.jobs = Default::default();
                        form.container.starting_container = false;
                        form.container.kube_namespaces_generation += 1;
                        form.container.kube_namespaces_loading = false;
                        // A reset replaces the selection, so it invalidates any
                        // in-flight container list too. Popup rediscovery keeps
                        // the selection and must not cancel that list: a dropped
                        // reply would leave `containers_loading` set forever.
                        form.container.generation += 1;
                        form.container.install_rows(Vec::new());
                        form.container.jobs.listing = None;
                        form.container.invalidate_details();
                        form.container.jobs.start = None;
                        form.container.starting_container = false;
                        form.container.containers_loading = false;
                        form.container.selected_container_index = None;
                        form.container.pod_container = None;
                        // An in-flight inspect describes the previous engine's
                        // container; drop its reply instead of letting it land
                        // on the next selection.
                        form.container.details_generation += 1;
                        form.container.details = None;
                        form.container.details_loading = false;
                        form.container.selected_engine_index = None;
                    }
                    form.error = None;
                    let previous_target = form
                        .container
                        .selected_engine_index
                        .and_then(|i| form.container.engines.get(i))
                        .map(container_listing_target);
                    Some((
                        form.container.engines_generation,
                        previous_target,
                        form.container.jobs.owner.clone(),
                    ))
                })
            })
        else {
            return;
        };
        cx.notify();

        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let task = cx.spawn(async move |weak, cx| {
            let engines = tokio_util::task::AbortOnDropHandle::new(runtime.spawn_blocking(|| {
                let mut engines = oxideterm_docker::discover_engines();
                // One kube entry per kubeconfig context so multi-cluster
                // setups can pick their target; discovery is config-only.
                engines.extend(oxideterm_docker::discover_kube_engines());
                engines
            }))
            .await
            .unwrap_or_default();
            let _ = weak.update(cx, |this, cx| {
                let mut listing_target = None;
                let mut kube_namespace_context = None;
                this.update_connection_form_state(cx, |state| {
                    let Some(form) = state.form.as_mut() else {
                        return;
                    };
                    if !std::rc::Rc::ptr_eq(&owner, &form.container.jobs.owner)
                        || form.container.engines_generation != engines_generation
                    {
                        return;
                    }
                    form.container.engines_loading = false;
                    form.container.engines = engines.into();
                    if reset_selection {
                        // Catalog edit backfill: re-select the profile's engine
                        // once discovery returns; fall back to the first entry.
                        if let Some(pending_engine) = form.container.pending_engine.take() {
                            let matched = form.container.engines.iter().position(|engine| {
                                // Kube profiles persist the pod namespace in
                                // the target, so identity compares the
                                // transport only (socket path or context).
                                same_container_engine_transport(
                                    &container_listing_target(engine),
                                    &pending_engine,
                                )
                            });
                            form.container.selected_engine_index = matched;
                            if matched.is_some() {
                                listing_target = Some(pending_engine);
                            }
                        } else if form.container.profile_id.is_none() {
                            form.container.selected_engine_index =
                                (!form.container.engines.is_empty()).then_some(0);
                        }
                        if let Some(engine) = form
                            .container
                            .selected_engine_index
                            .and_then(|i| form.container.engines.get(i))
                        {
                            listing_target.get_or_insert_with(|| container_listing_target(engine));
                        }
                        if let Some(oxideterm_docker::EngineTarget::Kube { context, namespace }) =
                            listing_target.as_ref()
                        {
                            form.container.kube_namespace = if namespace.is_empty() {
                                "default".to_string()
                            } else {
                                namespace.clone()
                            };
                            form.container.kube_namespaces.clear();
                            form.container.jobs.namespaces = None;
                            form.container.jobs.round = None;
                            kube_namespace_context = Some(context.clone());
                        } else {
                            form.container.kube_namespace.clear();
                            form.container.kube_namespaces.clear();
                            form.container.jobs.namespaces = None;
                            form.container.jobs.round = None;
                        }
                    } else {
                        // Popup-triggered rediscovery keeps the user's engine
                        // selection; only a vanished engine falls back to the
                        // first entry and reloads its container list.
                        let selected_target = form
                            .container
                            .selected_engine_index
                            .and_then(|i| form.container.engines.get(i))
                            .map(container_listing_target);
                        if selected_target.as_ref() != previous_target.as_ref() {
                            let kept = previous_target.as_ref().and_then(|target| {
                                form.container
                                    .engines
                                    .iter()
                                    .position(|engine| &container_listing_target(engine) == target)
                            });
                            match kept {
                                Some(index) => form.container.selected_engine_index = Some(index),
                                None => {
                                    form.container.selected_engine_index = None;
                                    form.container.generation += 1;
                                    form.container.details_generation += 1;
                                    form.container.kube_namespaces_generation += 1;
                                    form.container.containers_loading = false;
                                    form.container.details_loading = false;
                                    form.container.kube_namespaces_loading = false;
                                    form.container.install_rows(Vec::new());
                                    form.container.jobs.listing = None;
                                    form.container.invalidate_details();
                                    form.container.jobs.start = None;
                                    form.container.starting_container = false;
                                    form.container.kube_namespaces.clear();
                                    form.container.jobs.namespaces = None;
                                    form.container.jobs.round = None;
                                    form.container.kube_namespace.clear();
                                    form.container.selected_container_index = None;
                                    form.container.pod_container = None;
                                    form.container.details = None;
                                    if form.container.profile_id.is_none()
                                        && let Some(engine) = form.container.engines.first()
                                    {
                                        form.container.selected_engine_index = Some(0);
                                        let target = container_listing_target(engine);
                                        if let oxideterm_docker::EngineTarget::Kube {
                                            context,
                                            namespace,
                                        } = &target
                                        {
                                            form.container.kube_namespace = if namespace.is_empty()
                                            {
                                                "default".to_string()
                                            } else {
                                                namespace.clone()
                                            };
                                            kube_namespace_context = Some(context.clone());
                                        }
                                        listing_target = Some(target);
                                    }
                                }
                            }
                        }
                    }
                });
                if let Some(context) = kube_namespace_context {
                    this.load_kube_namespaces(context, cx);
                }
                if let Some(target) = listing_target {
                    this.load_container_list(target, true, cx);
                } else {
                    cx.notify();
                }
            });
        });
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.container.jobs.engines = Some(task);
            }
        });
    }

    /// Loads cluster namespaces for the selected Kubernetes context. RBAC errors
    /// stay silent because many users have pod permissions in one namespace
    /// without cluster-wide namespace listing privileges.
    pub(super) fn load_kube_namespaces(&mut self, context: Option<String>, cx: &mut Context<Self>) {
        let round = oxideterm_docker::list::ListingRound::default();
        let Some((generation, owner)) = self.update_connection_form_state(cx, |state| {
            state.form.as_mut().map(|form| {
                form.container.jobs.round = Some(round.clone());
                form.container.kube_namespaces_generation += 1;
                form.container.kube_namespaces_loading = true;
                (
                    form.container.kube_namespaces_generation,
                    form.container.jobs.owner.clone(),
                )
            })
        }) else {
            return;
        };
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let task = cx.spawn(async move |weak, cx| {
            let result = tokio_util::task::AbortOnDropHandle::new(
                runtime.spawn(async move { round.namespaces(context.as_deref()).await }),
            )
            .await
            .unwrap_or_else(|error| {
                Err(oxideterm_docker::ContainerError::Engine(error.to_string()))
            });
            let _ = weak.update(cx, |this, cx| {
                let applied = this.update_connection_form_state(cx, |state| {
                    let Some(form) = state.form.as_mut() else {
                        return false;
                    };
                    if !std::rc::Rc::ptr_eq(&owner, &form.container.jobs.owner)
                        || form.container.kube_namespaces_generation != generation
                    {
                        return false;
                    }
                    form.container.kube_namespaces_loading = false;
                    if let Ok(namespaces) = result {
                        form.container.kube_namespaces = namespaces;
                    }
                    true
                });
                if applied {
                    cx.notify();
                }
            });
        });
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.container.jobs.namespaces = Some(task);
            }
        });
    }

    /// Reloads the container list for the selected engine; the engine-row
    /// refresh button uses this instead of a full rediscovery.
    pub(super) fn refresh_selected_engine_container_list(&mut self, cx: &mut Context<Self>) {
        let Some((target, reload_namespaces)) = self.update_connection_form_state(cx, |state| {
            state.form.as_mut().and_then(|form| {
                if form.container.containers_loading {
                    return None;
                }
                let engine = form
                    .container
                    .selected_engine_index
                    .and_then(|i| form.container.engines.get(i))?;
                let target = container_listing_target_with_namespace(
                    engine,
                    Some(&form.container.kube_namespace),
                );
                let reload_namespaces = (engine.kind == oxideterm_docker::EngineKind::Kube
                    && form.container.kube_namespaces.is_empty()
                    && !form.container.kube_namespaces_loading)
                    .then(|| engine.kube_context.clone());
                Some((target, reload_namespaces))
            })
        }) else {
            return;
        };
        if let Some(context) = reload_namespaces {
            self.load_kube_namespaces(context, cx);
        }
        self.load_container_list(target, false, cx);
    }

    /// Loads the container/pod list for one engine. An engine switch resets
    /// the selection; a list refresh keeps the old rows mounted until the
    /// reply arrives so the table does not collapse and jump mid-reload.
    pub(super) fn load_container_list(
        &mut self,
        target: oxideterm_docker::EngineTarget,
        reset: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((generation, round, owner)) = self.update_connection_form_state(cx, |state| {
            state.form.as_mut().map(|form| {
                form.container.generation += 1;
                if reset {
                    form.container.install_rows(Vec::new());
                    form.container.jobs.listing = None;
                    form.container.invalidate_details();
                    form.container.jobs.start = None;
                    form.container.starting_container = false;
                    form.container.selected_container_index = None;
                }
                form.container.containers_loading = true;
                (
                    form.container.generation,
                    form.container.jobs.round.take().unwrap_or_default(),
                    form.container.jobs.owner.clone(),
                )
            })
        }) else {
            return;
        };
        cx.notify();

        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let task = cx.spawn(async move |weak, cx| {
            let result = tokio_util::task::AbortOnDropHandle::new(
                runtime.spawn(async move { round.containers(&target).await }),
            )
            .await
            .unwrap_or_else(|error| {
                Err(oxideterm_docker::ContainerError::Engine(error.to_string()))
            });
            let _ = weak.update(cx, |this, cx| {
                // Only a reply that actually landed on the form repaints it;
                // a generation-guarded stale reply changed nothing.
                let mut hydrate = false;
                let applied = this.update_connection_form_state(cx, |state| {
                    let Some(form) = state.form.as_mut() else {
                        return false;
                    };
                    if !std::rc::Rc::ptr_eq(&owner, &form.container.jobs.owner)
                        || form.container.generation != generation
                    {
                        return false;
                    }
                    form.container.containers_loading = false;
                    match result {
                        Ok(containers) => {
                            if reset {
                                form.container.reset_listing(containers);
                                hydrate = form.container.selected_container_index.is_some();
                            } else {
                                hydrate = form.container.refresh_rows(containers);
                            }
                        }
                        Err(oxideterm_docker::ContainerError::AccessDenied) => {
                            form.error =
                                Some(this.i18n.t("modals.new_connection.container_access_denied"));
                        }
                        Err(error) => {
                            form.error = Some(format!(
                                "{}: {error}",
                                this.i18n.t("modals.new_connection.container_load_failed")
                            ));
                        }
                    }
                    true
                });
                if applied {
                    cx.notify();
                    // Backfill and the single-container auto-select restore a
                    // selection without a row click, so hydrate the details
                    // here instead of waiting for the user to re-pick the row.
                    if hydrate {
                        this.refresh_container_details(cx);
                    }
                }
            });
        });
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.container.jobs.listing = Some(task);
            }
        });
    }

    pub(super) fn set_new_connection_container_engine(
        &mut self,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        let Some((target, kube_context)) = self.update_connection_form_state(cx, |state| {
            let form = state.form.as_mut()?;
            if index >= form.container.engines.len() {
                return None;
            }
            // Popup-triggered rediscovery reflows indexes, so identity is the
            // engine transport, not the row position; re-picking the current
            // engine must not re-pay a container list round trip.
            let target = container_listing_target(&form.container.engines[index]);
            if form
                .container
                .selected_engine_index
                .and_then(|i| form.container.engines.get(i))
                .map(container_listing_target)
                .as_ref()
                .is_some_and(|current| same_container_engine_transport(current, &target))
            {
                return None;
            }
            form.container.selected_engine_index = Some(index);
            form.container.selected_container_index = None;
            form.container.pod_container = None;
            // Invalidate any in-flight inspect and namespace queries: their
            // replies describe the previous engine and must not land here.
            form.container.details_generation += 1;
            form.container.details = None;
            form.container.details_loading = false;
            form.container.kube_namespaces_generation += 1;
            form.container.kube_namespaces.clear();
            form.container.jobs.namespaces = None;
            form.container.jobs.round = None;
            form.container.kube_namespaces_loading = false;
            let kube_context = match &target {
                oxideterm_docker::EngineTarget::Kube { context, namespace } => {
                    form.container.kube_namespace = if namespace.is_empty() {
                        "default".to_string()
                    } else {
                        namespace.clone()
                    };
                    Some(context.clone())
                }
                oxideterm_docker::EngineTarget::DockerSocket { .. } => {
                    form.container.kube_namespace.clear();
                    if form.container.launch_mode
                        == crate::form_state::ContainerFormLaunchMode::Debug
                    {
                        form.container.launch_mode =
                            crate::form_state::ContainerFormLaunchMode::Shell;
                    }
                    None
                }
            };
            // An explicit engine switch abandons the catalog backfill; leaving
            // these set would let a dropped edit-open reply apply the saved
            // name to this engine's list later.
            form.container.pending_engine = None;
            form.container.pending_container_name = None;
            form.container.pending_pod_container = None;
            form.field_focused = false;
            clear_connection_selection(form);
            form.error = None;
            Some((target, kube_context))
        }) else {
            return;
        };
        if let Some(context) = kube_context {
            self.load_kube_namespaces(context, cx);
        }
        self.load_container_list(target, true, cx);
    }

    pub(super) fn set_new_connection_container_namespace(
        &mut self,
        namespace: String,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.update_connection_form_state(cx, |state| {
            let form = state.form.as_mut()?;
            let engine = form
                .container
                .selected_engine_index
                .and_then(|i| form.container.engines.get(i))?;
            if engine.kind != oxideterm_docker::EngineKind::Kube {
                return None;
            }
            let target = container_listing_target_with_namespace(engine, Some(&namespace));
            let current = if form.container.kube_namespace.is_empty() {
                "default"
            } else {
                form.container.kube_namespace.as_str()
            };
            if current == namespace {
                return None;
            }
            form.container.kube_namespace = namespace;
            form.container.selected_container_index = None;
            form.container.pod_container = None;
            form.container.details_generation += 1;
            form.container.details = None;
            form.container.details_loading = false;
            form.container.pending_container_name = None;
            form.container.pending_pod_container = None;
            form.field_focused = false;
            clear_connection_selection(form);
            form.error = None;
            Some(target)
        }) else {
            return;
        };
        self.load_container_list(target, true, cx);
    }

    pub(super) fn start_selected_container(&mut self, cx: &mut Context<Self>) {
        let Some((target, container_id, owner)) = self.update_connection_form_state(cx, |state| {
            let form = state.form.as_mut()?;
            if form.container.starting_container {
                return None;
            }
            let entry = form
                .container
                .selected_container_index
                .and_then(|i| form.container.containers.get(i))?;
            if entry.engine.kind == oxideterm_docker::EngineKind::Kube
                || entry.state.eq_ignore_ascii_case("running")
            {
                return None;
            }
            let target = entry.launch_target();
            let id = entry.id.clone();
            let owner = std::rc::Rc::new(());
            form.container.jobs.start = Some(owner.clone());
            form.container.starting_container = true;
            form.error = None;
            Some((target, id, owner))
        }) else {
            return;
        };
        cx.notify();

        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let result = runtime
                .spawn(
                    async move { oxideterm_docker::start_container(&target, &container_id).await },
                )
                .await
                .unwrap_or_else(|error| {
                    Err(oxideterm_docker::ContainerError::Engine(error.to_string()))
                });
            let _ = weak.update(cx, |this, cx| {
                let mut should_refresh = false;
                this.update_connection_form_state(cx, |state| {
                    let Some(form) = state.form.as_mut() else {
                        return;
                    };
                    if !form
                        .container
                        .jobs
                        .start
                        .as_ref()
                        .is_some_and(|current| std::rc::Rc::ptr_eq(current, &owner))
                    {
                        return;
                    }
                    form.container.jobs.start = None;
                    form.container.starting_container = false;
                    match result {
                        Ok(()) => should_refresh = true,
                        Err(error) => {
                            form.error = Some(format!(
                                "{}: {error}",
                                this.i18n.t("modals.new_connection.container_start_failed")
                            ));
                        }
                    }
                });
                if should_refresh {
                    this.refresh_selected_engine_container_list(cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn set_new_connection_container(&mut self, index: usize, cx: &mut Context<Self>) {
        let refetch_details = self.update_connection_form_state(cx, |state| {
            let Some(form) = state.form.as_mut() else {
                return false;
            };
            if index >= form.container.containers.len() {
                return false;
            }
            // A different pod invalidates the pin and the details of the
            // previous one; re-clicking the selected row keeps the pin the
            // picker chose instead of snapping back to the first container.
            // The normalized rule keeps multi-container pods pinned and
            // single-container pods unpinned, matching the saved-profile
            // resolve.
            let same_entry = form.container.selected_container_index == Some(index);
            let pin = if same_entry {
                form.container.pod_container.clone()
            } else {
                None
            };
            let pod_container =
                form.container.containers[index].normalize_pod_container(pin.as_deref());
            // Re-clicking the selected row with details on screen shows the
            // same data; only a failed or absent fetch retries, so a stray
            // click costs no inspect round trip.
            let refetch = !same_entry
                || (form.container.details.is_none() && !form.container.details_loading);
            if !same_entry {
                form.container.jobs.start = None;
                form.container.starting_container = false;
                form.container.invalidate_details();
            }
            form.assign("container.selection");
            form.container.selected_container_index = Some(index);
            form.container.pod_container = pod_container;
            form.field_focused = false;
            clear_connection_selection(form);
            form.error = None;
            refetch
        });
        if refetch_details {
            self.refresh_container_details(cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn set_new_connection_pod_container(
        &mut self,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let refetch_details = self.update_connection_form_state(cx, |state| {
            let Some(form) = state.form.as_mut() else {
                return false;
            };
            // Details are pin-scoped, so switching to another container of
            // the same pod must refetch instead of reusing the previous
            // container's mounts and ports; re-picking the same container
            // only retries a failed or absent fetch.
            let changed = form.container.pod_container.as_deref() != Some(name.as_str());
            if changed {
                form.container.details = None;
            }
            form.assign("container.pod_container");
            form.container.pod_container = Some(name);
            form.field_focused = false;
            changed || (form.container.details.is_none() && !form.container.details_loading)
        });
        if refetch_details {
            self.refresh_container_details(cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn set_new_connection_container_launch_mode(
        &mut self,
        mode: crate::form_state::ContainerFormLaunchMode,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.assign("container.launch_mode");
                form.container.launch_mode = mode;
            }
        });
        cx.notify();
    }

    pub(super) fn toggle_kube_pod_port_forward(
        &mut self,
        key: crate::entity::KubePortForwardKey,
        cx: &mut Context<Self>,
    ) {
        let FormOwner::Desktop(flow) = &self.flow else {
            return;
        };
        let stopped = flow.update(cx, |flow, cx| {
            let stopped = flow.stop_kube_port_forward(&key);
            if stopped {
                cx.notify();
            }
            stopped
        });
        if stopped {
            cx.notify();
            return;
        }
        let started = flow.update(cx, |flow, cx| {
            let started = flow.begin_kube_port_forward(key.clone());
            if started {
                if let Some(form) = flow.form.form.as_mut() {
                    form.error = None;
                }
                cx.notify();
            }
            started
        });
        if !started {
            return;
        }
        cx.notify();

        let Some(runtime) = self.runtime.clone() else {
            flow.update(cx, |flow, cx| {
                flow.finish_kube_port_forward(&key, None);
                cx.notify();
            });
            cx.notify();
            return;
        };
        let spec = oxideterm_docker::KubePortForwardSpec {
            context: key.context.clone(),
            namespace: key.namespace.clone(),
            pod_name: key.pod_name.clone(),
            local_bind: "127.0.0.1".to_string(),
            local_port: 0,
            remote_port: key.remote_port,
        };
        cx.spawn(async move |weak, cx| {
            let result = runtime
                .spawn(async move { oxideterm_docker::start_kube_port_forward(spec).await })
                .await
                .unwrap_or_else(|error| {
                    Err(oxideterm_docker::ContainerError::Engine(error.to_string()))
                });
            let _ = weak.update(cx, |this, cx| {
                if let FormOwner::Desktop(flow) = &this.flow {
                    let error_prefix = this
                        .i18n
                        .t("modals.new_connection.container_port_forward_failed");
                    flow.update(cx, |flow, cx| {
                        match result {
                            Ok(handle) => {
                                flow.finish_kube_port_forward(&key, Some(handle));
                            }
                            Err(error) => {
                                flow.finish_kube_port_forward(&key, None);
                                if let Some(form) = flow.form.form.as_mut() {
                                    form.error = Some(format!("{error_prefix}: {error}"));
                                }
                            }
                        }
                        cx.notify();
                    });
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Fetches the selected container's feature parameters on the background
    /// runtime; the generation guard keeps a slow reply from reaching a
    /// replaced selection or engine.
    pub(super) fn refresh_container_details(&mut self, cx: &mut Context<Self>) {
        let Some((generation, target, container_id, pod_container, owner)) = self
            .update_connection_form_state(cx, |state| {
                let form = state.form.as_mut()?;
                let index = form.container.selected_container_index?;
                let entry = form.container.containers.get(index)?;
                // Keep the previous details on screen while loading so the
                // section never collapses into a placeholder and jitters.
                form.container.details_loading = true;
                form.container.details_generation += 1;
                let target = entry.launch_target();
                Some((
                    form.container.details_generation,
                    target,
                    entry.id.clone(),
                    form.container.pod_container.clone(),
                    form.container.jobs.owner.clone(),
                ))
            })
        else {
            return;
        };
        cx.notify();

        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        let task = cx.spawn(async move |weak, cx| {
            let result = tokio_util::task::AbortOnDropHandle::new(runtime.spawn(async move {
                oxideterm_docker::inspect_container(
                    &target,
                    &container_id,
                    pod_container.as_deref(),
                )
                .await
            }))
            .await
            .unwrap_or_else(|error| {
                Err(oxideterm_docker::ContainerError::Engine(error.to_string()))
            });
            let _ = weak.update(cx, |this, cx| {
                // A generation-guarded stale reply changed nothing; only an
                // applied details swap repaints the form.
                let applied = this.update_connection_form_state(cx, |state| {
                    let Some(form) = state.form.as_mut() else {
                        return false;
                    };
                    if !std::rc::Rc::ptr_eq(&owner, &form.container.jobs.owner)
                        || form.container.details_generation != generation
                    {
                        return false;
                    }
                    form.container.details_loading = false;
                    match result {
                        Ok(details) => form.container.details = Some(details.into()),
                        Err(_) => {
                            // Detail failures never block opening a terminal;
                            // the section shows the empty state instead.
                            form.container.details = None;
                        }
                    }
                    true
                });
                if applied {
                    cx.notify();
                }
            });
        });
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.container.jobs.details = Some(task);
            }
        });
    }

    pub(super) fn render_container_form_branch(
        &self,
        active_drawer: Option<crate::form_state::ConnectionFormDrawer>,
        layout: super::composer::StudioLayoutMetrics,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((
            profile_name,
            group,
            engines,
            engines_loading,
            selected_engine_index,
            containers,
            containers_loading,
            selected_container_index,
            running_only,
            shell,
            launch_mode,
            custom_command,
            debug_image,
            details,
            details_loading,
            is_kube,
            selected_kube_pod,
            notes,
        )) = self.connection_form_state(cx).form.as_ref().map(|form| {
            let selected_entry = form
                .container
                .selected_container_index
                .and_then(|index| form.container.containers.get(index));
            let selected_kube_pod = selected_entry.and_then(|entry| match entry.launch_target() {
                oxideterm_docker::EngineTarget::Kube { context, namespace } => {
                    Some((context, namespace, entry.id.clone()))
                }
                oxideterm_docker::EngineTarget::DockerSocket { .. } => None,
            });
            (
                form.serial_profile_name.clone(),
                form.group.clone(),
                form.container.engines.clone(),
                form.container.engines_loading,
                form.container.selected_engine_index,
                form.container.containers.clone(),
                form.container.containers_loading,
                form.container.selected_container_index,
                form.container.running_only,
                form.container.shell.clone(),
                form.container.launch_mode,
                form.container.custom_command.clone(),
                form.container.debug_image.clone(),
                form.container.details.clone(),
                form.container.details_loading,
                selected_entry
                    .map(|entry| entry.engine.kind == oxideterm_docker::EngineKind::Kube)
                    .unwrap_or(false),
                selected_kube_pod,
                form.notes.clone(),
            )
        })
        else {
            return div().into_any_element();
        };
        // The title follows the selected engine (not the rows): an empty or
        // loading kube list must already say "Pods", and switching engines
        // flips the label with the next render.
        let engine_is_kube = selected_engine_index
            .and_then(|i| engines.get(i))
            .map(|engine| engine.kind == oxideterm_docker::EngineKind::Kube)
            .unwrap_or(false);
        let kube_namespace_field = engine_is_kube
            .then(|| self.render_container_namespace_field(cx))
            .flatten();
        let engine_field = self.render_container_engine_field(
            &engines,
            engines_loading,
            selected_engine_index,
            kube_namespace_field,
            layout.narrow_content,
            cx,
        );
        let container_field = self.render_container_list_field(
            &containers,
            containers_loading,
            running_only,
            selected_container_index,
            engine_is_kube,
            engines_loading && engines.is_empty(),
            window,
            cx,
        );
        // Multi-container pods must name the exec/attach target; a
        // single-container pod keeps the API default and no picker shows.
        let pod_container_field = self.render_container_pod_container_field(cx);
        let mut parameters = div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.metrics.modal_section_gap))
            .child(engine_field)
            .child(container_field)
            .children(self.batch_reset("container.selection", false, cx))
            .when_some(pod_container_field, |section, field| section.child(field))
            .child(self.render_container_launch_mode_field(
                launch_mode,
                engine_is_kube,
                layout.narrow_content,
                cx,
            ));
        parameters = match launch_mode {
            crate::form_state::ContainerFormLaunchMode::Shell => parameters.child(
                self.render_connection_field(
                    self.i18n.t("modals.new_connection.container_shell"),
                    &shell,
                    self.i18n
                        .t("modals.new_connection.container_shell_placeholder"),
                    NewConnectionField::ContainerShell,
                    false,
                    cx,
                ),
            ),
            crate::form_state::ContainerFormLaunchMode::Command => parameters.child(
                self.render_connection_field(
                    self.i18n.t("modals.new_connection.container_command"),
                    &custom_command,
                    self.i18n
                        .t("modals.new_connection.container_command_placeholder"),
                    NewConnectionField::ContainerCommand,
                    false,
                    cx,
                ),
            ),
            crate::form_state::ContainerFormLaunchMode::Attach => {
                parameters.child(self.render_connection_hint(
                    self.i18n.t("modals.new_connection.container_attach_hint"),
                ))
            }
            crate::form_state::ContainerFormLaunchMode::Logs => {
                parameters.child(self.render_connection_hint(
                    self.i18n.t("modals.new_connection.container_logs_hint"),
                ))
            }
            crate::form_state::ContainerFormLaunchMode::Files => {
                parameters.child(self.render_connection_hint(
                    self.i18n.t("modals.new_connection.container_files_hint"),
                ))
            }
            crate::form_state::ContainerFormLaunchMode::Debug => {
                parameters.child(self.render_connection_field(
                    self.i18n.t("modals.new_connection.container_debug_image"),
                    &debug_image,
                    oxideterm_docker::DEFAULT_KUBE_DEBUG_IMAGE.to_string(),
                    NewConnectionField::ContainerDebugImage,
                    false,
                    cx,
                ))
            }
        };
        if !engine_is_kube
            && matches!(
                launch_mode,
                crate::form_state::ContainerFormLaunchMode::Shell
                    | crate::form_state::ContainerFormLaunchMode::Command
            )
            && let Some(exec_options) =
                self.render_container_exec_options_row(layout.narrow_content, cx)
        {
            parameters = parameters.child(exec_options);
        }
        let active_kube_forwards = engine_is_kube
            .then(|| {
                self.render_active_kube_port_forwards(
                    selected_kube_pod.as_ref(),
                    details.as_deref(),
                    cx,
                )
            })
            .flatten();
        let parameters = parameters
            .when_some(selected_container_index, |section, _| {
                section.child(self.render_container_details_field(
                    is_kube,
                    selected_kube_pod,
                    details,
                    details_loading,
                    cx,
                ))
            })
            .when_some(active_kube_forwards, |section, forwards| {
                section.child(forwards)
            })
            .into_any_element();
        let name_field = self.render_connection_field(
            self.i18n.t("modals.new_connection.container_profile_name"),
            &profile_name,
            self.i18n
                .t("modals.new_connection.container_profile_name_placeholder"),
            NewConnectionField::SerialProfileName,
            false,
            cx,
        );
        let group_field =
            self.render_connection_group_select(self.i18n.t("ssh.form.group"), &group, cx);
        // Name and group reuse the BLE profile row: one flex row with a
        // flex-1 name input and a fixed-width group select on wide layouts,
        // stacking cleanly on narrow panes.
        let basic = if layout.narrow_content {
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(name_field)
                .child(group_field)
        } else {
            div()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(div().flex_1().min_w_0().child(name_field))
                .child(div().w(px(196.0)).flex_none().child(group_field))
        };
        use crate::form_state::ConnectionFormDrawer;
        match active_drawer {
            Some(ConnectionFormDrawer::Terminal) => div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.metrics.modal_section_gap))
                .child(self.render_connection_terminal_options(layout.narrow_content, cx))
                .child(self.render_connection_pre_connect_command(cx))
                .into_any_element(),
            Some(ConnectionFormDrawer::Notes) => div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.metrics.modal_section_gap))
                .child(self.render_connection_appearance_options(cx))
                .child(self.form_hairline())
                .child(self.render_connection_notes_fields(&notes, cx))
                .into_any_element(),
            _ => div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.metrics.modal_section_gap))
                .child(basic)
                .child(self.form_hairline())
                .child(parameters)
                .into_any_element(),
        }
    }

    /// Docker/Podman optional exec overrides (`-u` user and `-w` working directory).
    fn render_container_exec_options_row(
        &self,
        narrow_content: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (exec_user, exec_workdir) =
            self.connection_form_state(cx).form.as_ref().map(|form| {
                (
                    form.container.exec_user.clone(),
                    form.container.exec_workdir.clone(),
                )
            })?;
        let user_field = self.render_connection_field(
            self.i18n.t("modals.new_connection.container_exec_user"),
            &exec_user,
            self.i18n
                .t("modals.new_connection.container_exec_user_placeholder"),
            NewConnectionField::ContainerUser,
            false,
            cx,
        );
        let workdir_field = self.render_connection_field(
            self.i18n.t("modals.new_connection.container_exec_workdir"),
            &exec_workdir,
            self.i18n
                .t("modals.new_connection.container_exec_workdir_placeholder"),
            NewConnectionField::ContainerWorkdir,
            false,
            cx,
        );
        let row = if narrow_content {
            div()
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(user_field)
                .child(workdir_field)
        } else {
            div()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(div().flex_1().min_w_0().child(user_field))
                .child(div().flex_1().min_w_0().child(workdir_field))
        };
        Some(row.into_any_element())
    }

    /// Launch mode selector reusing the segmented tab primitives.
    /// Splits cleanly into two balanced rows on narrow panes so 5–6 localized
    /// labels never clip or crowd each other.
    fn render_container_launch_mode_field(
        &self,
        active_mode: crate::form_state::ContainerFormLaunchMode,
        engine_is_kube: bool,
        narrow_content: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut choices = vec![
            (
                crate::form_state::ContainerFormLaunchMode::Shell,
                "modals.new_connection.container_launch_mode_shell",
            ),
            (
                crate::form_state::ContainerFormLaunchMode::Command,
                "modals.new_connection.container_launch_mode_command",
            ),
            (
                crate::form_state::ContainerFormLaunchMode::Attach,
                "modals.new_connection.container_launch_mode_attach",
            ),
            (
                crate::form_state::ContainerFormLaunchMode::Logs,
                "modals.new_connection.container_launch_mode_logs",
            ),
            (
                crate::form_state::ContainerFormLaunchMode::Files,
                "modals.new_connection.container_launch_mode_files",
            ),
        ];
        if engine_is_kube {
            choices.push((
                crate::form_state::ContainerFormLaunchMode::Debug,
                "modals.new_connection.container_launch_mode_debug",
            ));
        }
        let build_row = |row_id: &'static str,
                         items: &[(crate::form_state::ContainerFormLaunchMode, &str)],
                         cx: &mut Context<Self>| {
            let mixed = self.mixed("container.launch_mode", cx);
            let active_index = items
                .iter()
                .position(|&(mode, _)| !mixed && mode == active_mode);
            oxideterm_gpui_ui::tabs::spring_tabs_list_fill(
                &self.tokens,
                row_id,
                active_index,
                items
                    .iter()
                    .map(|&(mode, label_key)| {
                        oxideterm_gpui_ui::tabs::spring_tabs_trigger(
                            &self.tokens,
                            self.i18n.t(label_key),
                            !mixed && mode == active_mode,
                        )
                        .min_w_0()
                        .overflow_hidden()
                        .px(px(6.0))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                this.set_new_connection_container_launch_mode(mode, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .into_any_element()
                    })
                    .collect(),
            )
        };
        let selector: AnyElement = if narrow_content && choices.len() > 4 {
            let split = choices.len().div_ceil(2);
            let top = build_row("container-launch-mode-top-tabs", &choices[..split], cx);
            let bottom = build_row("container-launch-mode-bottom-tabs", &choices[split..], cx);
            div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.one))
                .child(top)
                .child(bottom)
                .into_any_element()
        } else {
            build_row("container-launch-mode-tabs", &choices, cx).into_any_element()
        };
        form_field(
            &self.tokens,
            self.batch_segmented_label(
                "container.launch_mode",
                self.i18n.t("modals.new_connection.container_launch_mode"),
                cx,
            ),
            selector,
        )
        .into_any_element()
    }

    fn render_kube_port_forward_action(
        &self,
        key: crate::entity::KubePortForwardKey,
        active: bool,
        pending: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = if active {
            self.i18n
                .t("modals.new_connection.container_port_forward_stop")
        } else {
            self.i18n
                .t("modals.new_connection.container_port_forward_start")
        };
        let options = ActionChipOptions::new()
            .active(active)
            .disabled(pending)
            .height(22.0)
            .padding_x(8.0)
            .font_size(self.tokens.metrics.ui_text_xs)
            .radius(ButtonRadius::Sm)
            .icon_gap(4.0)
            .idle_text_tone(ActionChipTextTone::Primary)
            .hover_border_accent(true);
        let icon_color = action_chip_foreground(&self.tokens, options);
        let icon = if pending {
            self.render_loading_icon("kube-port-forward-loading", 11.0, icon_color)
        } else if active {
            Self::render_lucide_icon(LucideIcon::Square, 9.0, icon_color)
        } else {
            Self::render_lucide_icon(LucideIcon::Cable, 11.0, icon_color)
        };
        action_chip(&self.tokens, label, Some(icon), options)
            .when(!pending, |chip| {
                chip.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.toggle_kube_pod_port_forward(key.clone(), cx);
                        cx.stop_propagation();
                    }),
                )
            })
            .into_any_element()
    }

    fn render_copyable_forward_addr(
        &self,
        addr: std::net::SocketAddr,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let addr_text = addr.to_string();
        let copy_value = addr_text.clone();
        let hover_bg = rgb(self.tokens.ui.bg_hover);
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.one))
            .px(px(self.tokens.spacing.one))
            .py(px(1.0))
            .rounded(px(self.tokens.radii.xs))
            .cursor_pointer()
            .hover(move |item| item.bg(hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |_this, _event, _window, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_value.clone()));
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .size(px(6.0))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(self.tokens.ui.success)),
            )
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text))
                    .child(addr_text),
            )
            .child(Self::render_lucide_icon(
                LucideIcon::Copy,
                10.0,
                rgb(self.tokens.ui.text_muted),
            ))
            .into_any_element()
    }

    fn render_active_kube_port_forwards(
        &self,
        selected_kube_pod: Option<&(Option<String>, String, String)>,
        details: Option<&oxideterm_docker::ContainerDetails>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let FormOwner::Desktop(flow) = &self.flow else {
            return None;
        };
        let active: Vec<_> = flow
            .read(cx)
            .active_kube_port_forwards()
            .into_iter()
            .filter(|(key, _)| {
                // Skip forwards already surfaced inline inside the selected
                // pod's Details card to avoid duplicate rows and layout shift.
                let rendered_inline = selected_kube_pod.is_some_and(|(ctx, ns, pod)| {
                    &key.context == ctx
                        && &key.namespace == ns
                        && &key.pod_name == pod
                        && details.is_some_and(|d| {
                            d.ports.iter().any(|p| {
                                p.protocol.eq_ignore_ascii_case("tcp")
                                    && p.container_port == key.remote_port
                            })
                        })
                });
                !rendered_inline
            })
            .collect();
        if active.is_empty() {
            return None;
        }
        let rows = active.into_iter().map(|(key, addr)| {
            let target_label = format!("{}/{}:{}", key.namespace, key.pod_name, key.remote_port);
            let stop_action = self.render_kube_port_forward_action(key, true, false, cx);
            let addr_badge = self.render_copyable_forward_addr(addr, cx);
            div()
                .min_h(px(22.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(self.tokens.spacing.two))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(self.tokens.spacing.one))
                        .child(addr_badge)
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(self.tokens.ui.text_muted))
                                .child(format!("→ {target_label}")),
                        ),
                )
                .child(stop_action)
        });
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.two))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(self.tokens.ui.text))
                        .child(
                            self.i18n
                                .t("modals.new_connection.container_active_port_forwards"),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(rgba((self.tokens.ui.border << 8) | 0x66))
                        .bg(rgb(self.tokens.ui.bg_sunken))
                        .px(px(self.tokens.spacing.three))
                        .py(px(self.tokens.spacing.two))
                        .flex()
                        .flex_col()
                        .gap(px(self.tokens.spacing.one))
                        .children(rows),
                )
                .into_any_element(),
        )
    }

    /// Feature parameters of the selected container (mounts, ports, networks,
    /// pod IP) laid out as compact label/value rows.
    fn render_container_details_field(
        &self,
        is_kube: bool,
        selected_kube_pod: Option<(Option<String>, String, String)>,
        details: Option<std::sync::Arc<oxideterm_docker::ContainerDetails>>,
        loading: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let dash = "—";
        // Rows are grouped: each category shows its label only on the first
        // row of that group while the fixed label column keeps every value
        // column aligned. Order: networks (with the kube pod IP) → ports →
        // mounts.
        let mut rows: Vec<(String, AnyElement, Option<AnyElement>)> = Vec::new();
        let make_text_value = |value: String| {
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.tokens.ui.text))
                .child(value)
                .into_any_element()
        };
        if let Some(details) = details.as_ref() {
            let networks_label = self
                .i18n
                .t("modals.new_connection.container_details_networks");
            for (index, network) in details.networks.iter().enumerate() {
                rows.push((
                    if index == 0 {
                        networks_label.clone()
                    } else {
                        String::new()
                    },
                    make_text_value(match &network.ip {
                        Some(ip) => format!("{} ({ip})", network.name),
                        None => network.name.clone(),
                    }),
                    None,
                ));
            }
            if is_kube {
                let pod_ip = details.main_ip.clone().unwrap_or_else(|| dash.to_string());
                rows.push((
                    if rows.is_empty() {
                        self.i18n
                            .t("modals.new_connection.container_details_pod_ip")
                    } else {
                        String::new()
                    },
                    make_text_value(pod_ip),
                    None,
                ));
            }
            let ports_label = self.i18n.t("modals.new_connection.container_details_ports");
            for (index, port) in details.ports.iter().enumerate() {
                let host = match (&port.host_ip, &port.host_port) {
                    (Some(host_ip), Some(host_port)) => format!("{host_ip}:{host_port}"),
                    // A kube hostPort may omit the host IP; a bare ":8080"
                    // would read like a typo.
                    (None, Some(host_port)) => host_port.clone(),
                    (Some(host_ip), None) => host_ip.clone(),
                    (None, None) => dash.to_string(),
                };
                let remote_port = port.container_port;
                let mut active_forward_addr = None;
                let forward_action = if is_kube
                    && port.protocol.eq_ignore_ascii_case("tcp")
                    && remote_port > 0
                    && let Some((context, namespace, pod_name)) = selected_kube_pod.as_ref()
                    && let FormOwner::Desktop(flow) = &self.flow
                {
                    let key = crate::entity::KubePortForwardKey {
                        context: context.clone(),
                        namespace: namespace.clone(),
                        pod_name: pod_name.clone(),
                        remote_port,
                    };
                    let flow_ref = flow.read(cx);
                    active_forward_addr = flow_ref.kube_port_forward_addr(&key);
                    let pending = flow_ref.is_kube_port_forward_pending(&key);
                    Some(self.render_kube_port_forward_action(
                        key,
                        active_forward_addr.is_some(),
                        pending,
                        cx,
                    ))
                } else {
                    None
                };
                // When a native Kube port forward is live, surface its bound
                // loopback address inline instead of a bare dash so data stays
                // in the value column and the right button stays compact.
                let value_el = if let Some(addr) = active_forward_addr {
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(self.tokens.spacing.one))
                        .child(self.render_copyable_forward_addr(addr, cx))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(self.tokens.ui.text_muted))
                                .child(format!("→ {}/{}", port.container_port, port.protocol)),
                        )
                        .into_any_element()
                } else {
                    make_text_value(format!(
                        "{} → {}/{}",
                        host, port.container_port, port.protocol
                    ))
                };
                rows.push((
                    if index == 0 {
                        ports_label.clone()
                    } else {
                        String::new()
                    },
                    value_el,
                    forward_action,
                ));
            }
            let mounts_label = self
                .i18n
                .t("modals.new_connection.container_details_mounts");
            for (index, mount) in details.mounts.iter().enumerate() {
                rows.push((
                    if index == 0 {
                        mounts_label.clone()
                    } else {
                        String::new()
                    },
                    make_text_value(format!("{} → {}", mount.source, mount.destination)),
                    None,
                ));
            }
        }
        let details_content: AnyElement = if !rows.is_empty() {
            div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.one))
                .children(rows.into_iter().map(|(label, value, action)| {
                    div()
                        .min_h(px(22.0))
                        .flex()
                        .items_center()
                        .gap(px(self.tokens.spacing.two))
                        .child(
                            div()
                                .w(px(88.0))
                                .flex_none()
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(self.tokens.ui.text_muted))
                                .child(label),
                        )
                        .child(value)
                        .when_some(action, |row, action| row.child(action))
                }))
                .into_any_element()
        } else if loading {
            div()
                .flex()
                .items_center()
                .gap(px(self.tokens.spacing.two))
                .child(self.render_loading_icon(
                    "container-details-loading",
                    13.0,
                    rgb(self.tokens.ui.text_muted),
                ))
                .child(
                    self.render_connection_hint(
                        self.i18n
                            .t("modals.new_connection.container_details_loading"),
                    ),
                )
                .into_any_element()
        } else {
            self.render_connection_hint(self.i18n.t("modals.new_connection.container_details_none"))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text))
                    .child(self.i18n.t("modals.new_connection.container_details_title")),
            )
            // Existing rows stay visible during a refresh; the subtle surface
            // frames technical inspection metadata consistently across states.
            .child(
                div()
                    .w_full()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((self.tokens.ui.border << 8) | 0x66))
                    .bg(rgb(self.tokens.ui.bg_sunken))
                    .px(px(self.tokens.spacing.three))
                    .py(px(self.tokens.spacing.two))
                    .child(details_content),
            )
            .into_any_element()
    }

    fn render_container_refresh_button(
        &self,
        label: String,
        loading: bool,
        loading_key: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        self.workspace_toolbar_action_button(
            label,
            Some(if loading {
                self.render_loading_icon(loading_key, 14.0, rgb(self.tokens.ui.text))
            } else {
                Self::render_lucide_icon(LucideIcon::RefreshCw, 14.0, rgb(self.tokens.ui.text))
            }),
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    disabled: loading,
                    ..ButtonOptions::default()
                },
                ..ToolbarButtonOptions::default()
            },
            cx.listener(|this, _event, _window, cx| {
                this.refresh_selected_engine_container_list(cx);
                cx.stop_propagation();
            }),
        )
    }

    /// Engine row: a narrowed select paired with the optional Kubernetes
    /// namespace picker and the container-list refresh button. Opening the
    /// engine select re-runs discovery, so the refresh button reloads targets.
    fn render_container_engine_field(
        &self,
        engines: &[oxideterm_docker::EngineInfo],
        loading: bool,
        selected_index: Option<usize>,
        namespace_field: Option<AnyElement>,
        narrow_content: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if engines.is_empty() {
            return div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.two))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(self.tokens.ui.text))
                        .child(self.i18n.t("modals.new_connection.container_engine")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(self.tokens.spacing.two))
                        .child(self.render_connection_hint(if loading {
                            self.i18n
                                .t("modals.new_connection.container_loading_engines")
                        } else {
                            self.i18n.t("modals.new_connection.container_no_engines")
                        }))
                        // With no dropdown to reopen, rediscovery needs its own
                        // affordance; keep the engine-refresh button for this edge.
                        .child(
                            self.workspace_toolbar_action_button(
                                self.i18n
                                    .t("modals.new_connection.container_refresh_engines"),
                                Some(if loading {
                                    self.render_loading_icon(
                                        "container-engines-loading",
                                        14.0,
                                        rgb(self.tokens.ui.text),
                                    )
                                } else {
                                    Self::render_lucide_icon(
                                        LucideIcon::RefreshCw,
                                        14.0,
                                        rgb(self.tokens.ui.text),
                                    )
                                }),
                                ToolbarButtonOptions {
                                    button: ButtonOptions {
                                        variant: ButtonVariant::Outline,
                                        size: ButtonSize::Sm,
                                        disabled: loading,
                                        ..ButtonOptions::default()
                                    },
                                    ..ToolbarButtonOptions::default()
                                },
                                cx.listener(|this, _event, _window, cx| {
                                    this.refresh_container_engines(false, cx);
                                    cx.stop_propagation();
                                }),
                            ),
                        ),
                )
                .into_any_element();
        }
        let selected_label = selected_index
            .and_then(|i| engines.get(i))
            .map(|engine| engine.label.clone())
            .unwrap_or_else(|| self.i18n.t("modals.new_connection.container_select_engine"));
        let refresh_button = self.render_container_refresh_button(
            self.i18n
                .t("modals.new_connection.container_refresh_containers"),
            self.containers_loading_state(cx),
            "container-list-loading",
            cx,
        );
        let engine_select = self.render_new_connection_select_control(
            NewConnectionSelect::ContainerEngine,
            selected_label,
            false,
            false,
            cx,
        );
        match (namespace_field, narrow_content) {
            // Pair Engine + Namespace on one horizontal row on wide panes so
            // Kubernetes contexts never push the pod table below the fold.
            (Some(namespace_field), false) => div()
                .flex()
                .flex_row()
                .items_end()
                .gap(px(self.tokens.spacing.three))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .gap(px(self.tokens.spacing.two))
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(self.tokens.ui.text))
                                .child(self.i18n.t("modals.new_connection.container_engine")),
                        )
                        .child(engine_select),
                )
                .child(div().w(px(176.0)).flex_none().child(namespace_field))
                .child(
                    div()
                        .flex_none()
                        .h(px(self.tokens.metrics.ui_control_height))
                        .flex()
                        .items_center()
                        .child(refresh_button),
                )
                .into_any_element(),
            (namespace_field, _) => div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.three))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(self.tokens.spacing.two))
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_sm))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(self.tokens.ui.text))
                                .child(self.i18n.t("modals.new_connection.container_engine")),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(self.tokens.spacing.two))
                                .child(div().min_w_0().flex_1().child(engine_select))
                                .child(refresh_button),
                        ),
                )
                .when_some(namespace_field, |container, field| container.child(field))
                .into_any_element(),
        }
    }

    /// Namespace selector shown only when a Kubernetes context is active.
    fn render_container_namespace_field(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let form = self.connection_form_state(cx).form.as_ref()?;
        let engine = form
            .container
            .selected_engine_index
            .and_then(|i| form.container.engines.get(i))?;
        if engine.kind != oxideterm_docker::EngineKind::Kube {
            return None;
        }
        let label = match form.container.kube_namespace.as_str() {
            oxideterm_docker::KUBE_ALL_NAMESPACES => self
                .i18n
                .t("modals.new_connection.container_all_namespaces"),
            "" => "default".to_string(),
            namespace => namespace.to_string(),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.two))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(self.tokens.ui.text))
                        .child(self.i18n.t("modals.new_connection.container_namespace")),
                )
                .child(self.render_new_connection_select_control(
                    NewConnectionSelect::ContainerNamespace,
                    label,
                    false,
                    false,
                    cx,
                ))
                .into_any_element(),
        )
    }

    /// Pod container picker shown only for multi-container pods. The value
    /// mirrors the form state that submission forwards into the launch config.
    fn render_container_pod_container_field(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let form = self.connection_form_state(cx).form.as_ref()?;
        let entry = form
            .container
            .selected_container_index
            .and_then(|index| form.container.containers.get(index))?;
        if entry.containers.len() <= 1 {
            return None;
        }
        // The pin is normalized whenever a container of a multi-container pod
        // is selected, so the state value is the only source for this label.
        let value = form.container.pod_container.clone().unwrap_or_default();
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(self.tokens.spacing.two))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(self.tokens.ui.text))
                        .child(self.i18n.t("modals.new_connection.container_pod_container")),
                )
                .child(self.render_new_connection_select_control(
                    NewConnectionSelect::ContainerPodContainer,
                    value,
                    false,
                    false,
                    cx,
                ))
                .into_any_element(),
        )
    }

    fn containers_loading_state(&self, cx: &mut Context<Self>) -> bool {
        self.connection_form_state(cx)
            .form
            .as_ref()
            .is_some_and(|form| form.container.containers_loading)
    }

    /// Container selection is an inline table instead of a dropdown: the rows
    /// reuse the select-option chrome (hover, selected check) while staying
    /// visible in the form, sized to five rows so reloads never jump. The
    /// running-only checkbox filters the view without touching list indexes.
    fn render_container_list_field(
        &self,
        containers: &std::sync::Arc<[oxideterm_docker::ContainerEntry]>,
        loading: bool,
        running_only: bool,
        selected_index: Option<usize>,
        engine_is_kube: bool,
        discovery_pending: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let running_rows = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .unwrap()
            .container
            .running_rows
            .clone();
        let count = if running_only {
            running_rows.len()
        } else {
            containers.len()
        };
        // Kube listings carry a namespace per pod; also pin the namespace column
        // while a kube engine is active so the header never shifts on load.
        let show_namespace = engine_is_kube
            || containers
                .first()
                .is_some_and(|entry| entry.namespace.is_some());
        let _ = window;
        let ui_font_family = oxideterm_gpui_ui::tauri_ui_font_family(&self.environment.ui_font);
        let mono_font_family = SharedString::from(self.tokens.metrics.font_family);
        let colors = oxideterm_gpui_ui::TauriTableColors {
            header_border: rgb(self.tokens.ui.border),
            header_bg: rgb(self.tokens.ui.bg_sunken),
            row_border: rgb(self.tokens.ui.border),
            row_hover_bg: rgb(self.tokens.ui.bg_hover),
            row_selected_bg: rgb(self.tokens.ui.bg_active),
        };
        let table_metrics = oxideterm_gpui_ui::TauriTableMetrics::from_tokens(&self.tokens);
        let (name_track, namespace_track, state_track, gaps) = if show_namespace {
            (
                CONTAINER_NAME_TRACK_KUBE,
                CONTAINER_NAMESPACE_TRACK,
                CONTAINER_STATE_TRACK_KUBE,
                4.0,
            )
        } else {
            (
                CONTAINER_NAME_TRACK_DOCKER,
                0.0,
                CONTAINER_STATE_TRACK_DOCKER,
                3.0,
            )
        };
        // Both header and rows share `tauri_table_header`/`tauri_table_row`
        // padding (`padding_x`) inside the 1px-bordered frame; `relative(...)`
        // tracks resolve against that inner row width.
        let row_content = self
            .connection_form_state(cx)
            .container_table_width
            .map(|width| (width - 2.0 - 2.0 * table_metrics.padding_x).max(0.0));
        let metrics = ContainerCellMetrics {
            name: row_content.map(|content| content * name_track),
            image: row_content.map(|content| {
                (content * (1.0 - name_track - namespace_track - state_track)
                    - CONTAINER_CHECK_SLOT_WIDTH
                    - gaps * self.tokens.spacing.two)
                    .max(0.0)
            }),
            namespace: row_content.map(|content| content * namespace_track),
            state: row_content.map(|content| {
                (content * state_track - container_state_dot_overhead(&self.tokens)).max(0.0)
            }),
            base_size: self.tokens.metrics.ui_text_sm,
            small_size: self.tokens.metrics.ui_text_xs,
        };
        let mut header = oxideterm_gpui_ui::tauri_table_header(&self.tokens, colors, table_metrics)
            .gap(px(self.tokens.spacing.two))
            .child(
                div()
                    .w(gpui::relative(name_track))
                    .flex_none()
                    .truncate()
                    .child(self.i18n.t("modals.new_connection.container_column_name")),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(self.i18n.t("modals.new_connection.container_column_image")),
            );
        if show_namespace {
            header = header.child(
                div()
                    .w(gpui::relative(CONTAINER_NAMESPACE_TRACK))
                    .flex_none()
                    .truncate()
                    .child(
                        self.i18n
                            .t("modals.new_connection.container_column_namespace"),
                    ),
            );
        }
        let header = header
            .child(
                div()
                    .w(gpui::relative(state_track))
                    .flex_none()
                    .truncate()
                    .child(self.i18n.t("modals.new_connection.container_column_state")),
            )
            .child(oxideterm_gpui_ui::tauri_table_spacer_cell(
                CONTAINER_CHECK_SLOT_WIDTH,
            ));
        // Keep the five-row body height fixed across loading, empty, and
        // populated states so toggles and engine switches never jump the form.
        let table_body_height = self.tokens.metrics.ui_control_height * 5.0;
        let body: AnyElement = if count == 0 {
            let empty_icon = if loading || discovery_pending {
                self.render_loading_icon(
                    "container-table-loading",
                    14.0,
                    rgb(self.tokens.ui.text_muted),
                )
            } else {
                Self::render_lucide_icon(
                    if running_only {
                        LucideIcon::ListFilter
                    } else {
                        LucideIcon::Package
                    },
                    16.0,
                    rgb(self.tokens.ui.text_muted),
                )
            };
            let empty_label = if loading {
                self.i18n.t("modals.new_connection.container_loading_list")
            } else if discovery_pending {
                self.i18n
                    .t("modals.new_connection.container_loading_engines")
            } else if running_only {
                self.i18n
                    .t("modals.new_connection.container_no_running_containers")
            } else {
                self.i18n.t("modals.new_connection.container_no_containers")
            };
            div()
                .w_full()
                .h(px(table_body_height))
                .bg(rgb(self.tokens.ui.bg_panel))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(self.tokens.spacing.two))
                .px(px(self.tokens.spacing.three))
                .child(empty_icon)
                .child(self.render_connection_hint(empty_label))
                .into_any_element()
        } else {
            let owner = cx.weak_entity();
            let tokens = self.tokens;
            let containers = containers.clone();
            gpui::uniform_list("container-select-table", count, move |range, window, _| {
                let text_system = window.text_system();
                let fits =
                    |text: &str, size: f32, bold: bool, mono: bool, available: Option<f32>| {
                        available.is_none_or(|available| {
                            let font = gpui::Font {
                                weight: if bold {
                                    gpui::FontWeight::MEDIUM
                                } else {
                                    gpui::FontWeight::NORMAL
                                },
                                ..gpui::font(if mono {
                                    mono_font_family.clone()
                                } else {
                                    ui_font_family.clone()
                                })
                            };
                            oxideterm_gpui_ui::shaped_text_width(text, font, size, text_system)
                                <= available
                        })
                    };

                range
                    .map(|row| {
                        let index = if running_only { running_rows[row] } else { row };
                        let entry = &containers[index];
                        let owner = owner.clone();
                        let listing = std::sync::Arc::downgrade(&containers);
                        container_table_row(
                            &tokens,
                            colors,
                            table_metrics,
                            entry,
                            Some(index) == selected_index,
                            entry.state.eq_ignore_ascii_case("running"),
                            show_namespace,
                            &metrics,
                            &fits,
                        )
                        .id(("container-row", index))
                        .on_mouse_down(
                            MouseButton::Left,
                            move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    if this.connection_form_state(cx).form.as_ref().is_some_and(
                                        |f| {
                                            std::sync::Weak::ptr_eq(
                                                &listing,
                                                &std::sync::Arc::downgrade(&f.container.containers),
                                            )
                                        },
                                    ) {
                                        this.set_new_connection_container(index, cx);
                                    }
                                });
                                cx.stop_propagation();
                            },
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .w_full()
            .h(px(table_body_height))
            .bg(rgb(self.tokens.ui.bg_panel))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .into_any_element()
        };
        // Wrap the persistent table card in BoundsProbe across every state so
        // `container_table_width` stays warm across loading/filter transitions.
        let workspace = cx.entity();
        let table = oxideterm_gpui_ui::BoundsProbe::new(
            div()
                .id("container-select-table-frame")
                .w_full()
                .flex()
                .flex_col()
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(rgb(self.tokens.ui.border))
                .bg(rgb(self.tokens.ui.bg_sunken))
                .overflow_hidden()
                .when(self.tokens.radii.md > 0.0, |el| el.clip_rounded())
                .child(header)
                .child(body),
            move |bounds, _window, cx| {
                let width = f32::from(bounds.size.width);
                // The probe fires every frame; only real geometry changes
                // may notify, or rendering would loop.
                let _ = workspace.update(cx, |this, cx| {
                    let changed = {
                        let FormOwner::Desktop(flow) = &this.flow else {
                            return;
                        };
                        flow.update(cx, |flow, _flow_cx| {
                            if flow.form.container_table_width != Some(width) {
                                flow.form.container_table_width = Some(width);
                                true
                            } else {
                                false
                            }
                        })
                    };
                    if changed {
                        cx.notify();
                    }
                });
            },
        )
        .into_any_element();
        let selected_stopped_docker = !engine_is_kube
            && selected_index
                .and_then(|i| containers.get(i))
                .is_some_and(|entry| !entry.state.eq_ignore_ascii_case("running"));
        let starting_container = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .is_some_and(|form| form.container.starting_container);
        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(
                div()
                    .min_h(px(24.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(self.tokens.spacing.three))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text))
                            .child(self.i18n.t(if engine_is_kube {
                                // Kube listings are pods; the label follows the
                                // selected engine so it updates on switch and
                                // on the first engine auto-selection.
                                "modals.new_connection.container_pods"
                            } else {
                                "modals.new_connection.container_container"
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(self.tokens.spacing.three))
                            .when(selected_stopped_docker, |controls| {
                                let disabled = starting_container || loading;
                                let options = ActionChipOptions::new()
                                    .disabled(disabled)
                                    .height(22.0)
                                    .padding_x(8.0)
                                    .font_size(self.tokens.metrics.ui_text_xs)
                                    .radius(ButtonRadius::Sm)
                                    .icon_gap(4.0)
                                    .idle_text_tone(ActionChipTextTone::Primary)
                                    .hover_border_accent(true);
                                let icon_color = action_chip_foreground(&self.tokens, options);
                                let icon = if starting_container {
                                    self.render_loading_icon(
                                        "container-start-loading",
                                        11.0,
                                        icon_color,
                                    )
                                } else {
                                    Self::render_lucide_icon(LucideIcon::Play, 11.0, icon_color)
                                };
                                controls.child(
                                    action_chip(
                                        &self.tokens,
                                        self.i18n.t("modals.new_connection.container_start_action"),
                                        Some(icon),
                                        options,
                                    )
                                    .when(!disabled, |chip| {
                                        chip.on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _event, _window, cx| {
                                                this.start_selected_container(cx);
                                                cx.stop_propagation();
                                            }),
                                        )
                                    }),
                                )
                            })
                            .child(
                                // The filter is a plain toggle: it re-renders the rows
                                // in place and never resets the selection.
                                div()
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _event, _window, cx| {
                                            this.update_connection_form_state(cx, |state| {
                                                if let Some(form) = state.form.as_mut() {
                                                    form.container.running_only =
                                                        !form.container.running_only;
                                                }
                                            });
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    )
                                    .child(checkbox_with(
                                        &self.tokens,
                                        "container-running-filter",
                                        self.i18n
                                            .t("modals.new_connection.container_running_filter"),
                                        running_only,
                                        CheckboxOptions::default(),
                                    )),
                            ),
                    ),
            )
            .child(table)
            .into_any_element()
    }
}

impl ConnectionFormView {
    pub(super) fn render_new_connection_select_control(
        &self,
        select_id: NewConnectionSelect,
        value: String,
        placeholder: bool,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let trigger = self
            .new_connection_select_trigger(select_id, value, placeholder, disabled, cx)
            .when(!disabled, |trigger| {
                trigger.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, window, cx| {
                        this.update_connection_form_state(cx, |state| {
                            if let Some(form) = state.form.as_mut() {
                                form.field_focused = false;
                                form.selected_field = None;
                            }
                        });
                        this.request(FormAction::ClearComposition, None, cx);
                        // Opening the engine picker re-runs the cheap
                        // filesystem discovery; the popup rows re-render from
                        // the refreshed list while it stays open.
                        #[cfg(not(target_family = "wasm"))]
                        if matches!(select_id, NewConnectionSelect::ContainerEngine) {
                            this.refresh_container_engines(false, cx);
                        }
                        this.open_new_connection_select_from_pointer(select_id, cx);
                        this.request(FormAction::FocusForm, Some(window), cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                )
            });

        self.track_new_connection_select_anchor(select_id, trigger, cx)
    }

    pub(super) fn render_connection_checkbox_with_warning(
        &self,
        trigger_id: &'static str,
        tooltip_id: &'static str,
        label_key: &'static str,
        hint_key: &'static str,
        checked: bool,
        toggle: fn(&mut NewConnectionForm),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.two))
            .child(self.render_connection_checkbox(
                trigger_id,
                self.i18n.t(label_key),
                checked,
                toggle,
                cx,
            ))
            .child(self.render_connection_help_icon_with_icon(
                trigger_id,
                tooltip_id,
                hint_key,
                LucideIcon::AlertCircle,
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn render_connection_label_with_help(
        &self,
        trigger_id: &'static str,
        tooltip_id: &'static str,
        label_key: &'static str,
        hint_key: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .items_center()
            .gap(px(self.tokens.spacing.two))
            .child(self.i18n.t(label_key))
            .child(self.render_connection_help_icon(trigger_id, tooltip_id, hint_key, cx))
            .into_any_element()
    }

    fn render_connection_help_icon(
        &self,
        trigger_id: &'static str,
        tooltip_id: &'static str,
        hint_key: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_connection_help_icon_with_icon(
            trigger_id,
            tooltip_id,
            hint_key,
            LucideIcon::Info,
            cx,
        )
    }

    fn render_connection_help_icon_with_icon(
        &self,
        trigger_id: &'static str,
        tooltip_id: &'static str,
        hint_key: &'static str,
        icon: LucideIcon,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let icon_color = match icon {
            LucideIcon::AlertCircle => theme.warning,
            _ => theme.text_muted,
        };
        // All advanced SSH explanations share one existing tooltip interaction
        // so dense forms do not alternate between inline and hidden help text.
        div()
            .id(trigger_id)
            .size(px(18.0))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|el| el.bg(rgba((theme.bg_hover << 8) | 0x80)))
            .child(Self::render_lucide_icon(icon, 13.0, rgb(icon_color)))
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                    this.queue_workspace_tooltip(
                        tooltip_id,
                        this.i18n.t(hint_key),
                        f32::from(event.position.x) + 12.0,
                        f32::from(event.position.y) + 16.0,
                        cx,
                    );
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.clear_workspace_tooltip(tooltip_id, cx);
                    cx.stop_propagation();
                }),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if !*hovered {
                    // Tooltip content is portalled, so the trigger clears ownership.
                    this.clear_workspace_tooltip(tooltip_id, cx);
                }
            }))
            .into_any_element()
    }

    /// Renders the local gate shared by every connection type. The value is
    /// optional and runs on this machine, so one label and one hint are enough.
    pub(super) fn render_connection_pre_connect_command(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(command) = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .map(|form| form.pre_connect_command.clone())
        else {
            return div().into_any_element();
        };
        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(self.render_connection_field(
                self.i18n.t("ssh.form.pre_connect_command"),
                &command,
                self.i18n.t("ssh.form.pre_connect_command_placeholder"),
                NewConnectionField::PreConnectCommand,
                false,
                cx,
            ))
            .child(self.render_connection_hint(self.i18n.t("ssh.form.pre_connect_command_hint")))
            .into_any_element()
    }

    pub(super) fn render_connection_terminal_options(
        &self,
        single_column: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Saved host controls are optional overrides so application defaults
        // continue to govern legacy records and temporary local terminals.
        let Some((transport, terminal, terminal_term_custom)) =
            self.connection_form_state(cx).form.as_ref().map(|form| {
                (
                    form.transport,
                    form.terminal.clone(),
                    form.terminal_term_custom,
                )
            })
        else {
            return div().into_any_element();
        };
        let supports_term_type = match transport {
            NewConnectionTransport::Ssh
            | NewConnectionTransport::LocalTerminal
            | NewConnectionTransport::Telnet
            | NewConnectionTransport::Et => true,
            #[cfg(not(target_family = "wasm"))]
            NewConnectionTransport::Container => true,
            _ => false,
        };
        let supports_emulation_mode = transport != NewConnectionTransport::Mosh;
        let telnet_line_endings = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .filter(|form| form.transport == NewConnectionTransport::Telnet)
            .map(|form| {
                (
                    form.telnet_input_line_ending,
                    form.telnet_output_line_ending,
                )
            });
        // BLE keeps its byte-stream runtime controls (send/display modes,
        // line endings, local echo) inside the shared terminal behavior
        // section; only MTU and the write mode stay in transport options.
        let ble_runtime_controls = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .filter(|form| form.transport == NewConnectionTransport::Ble)
            .map(|form| {
                (
                    form.ble.input_line_ending,
                    form.ble.output_line_ending,
                    form.ble.send_mode,
                    form.ble.display_mode,
                    form.ble.local_echo,
                )
            });
        let application_defaults = &self.environment.terminal;
        let default_encoding = terminal_encoding_label(application_defaults.terminal_encoding);
        let default_backspace =
            terminal_backspace_sequence_label(application_defaults.backspace_sequence);
        let default_delete = terminal_delete_sequence_label(application_defaults.delete_sequence);
        let default_scheme = application_defaults
            .active_custom_semantic_scheme()
            .map(|scheme| scheme.name.clone())
            .unwrap_or_else(|| match application_defaults.semantic_scheme {
                oxideterm_settings::TerminalSemanticScheme::Balanced => self
                    .i18n
                    .t("settings_view.terminal.highlight_rules.semantic_scheme_balanced"),
                oxideterm_settings::TerminalSemanticScheme::Conservative => self
                    .i18n
                    .t("settings_view.terminal.highlight_rules.semantic_scheme_conservative"),
            });
        let inherited_label = |value: &str| {
            self.i18n
                .t("ssh.form.terminal_use_application_default")
                .replace("{{value}}", value)
        };
        let encoding_label = terminal
            .encoding
            .map(connection_terminal_encoding_label)
            .map(str::to_string)
            .unwrap_or_else(|| inherited_label(&default_encoding));
        let backspace_label = terminal
            .backspace_sequence
            .map(connection_terminal_backspace_sequence_label)
            .map(str::to_string)
            .unwrap_or_else(|| inherited_label(default_backspace));
        let delete_label = terminal
            .delete_sequence
            .map(connection_terminal_delete_sequence_label)
            .map(str::to_string)
            .unwrap_or_else(|| inherited_label(default_delete));
        let scheme_label = terminal
            .semantic_scheme
            .as_deref()
            .map(|id| match id {
                "balanced" => self
                    .i18n
                    .t("settings_view.terminal.highlight_rules.semantic_scheme_balanced"),
                "conservative" => self
                    .i18n
                    .t("settings_view.terminal.highlight_rules.semantic_scheme_conservative"),
                custom_id => application_defaults
                    .custom_semantic_schemes
                    .iter()
                    .find(|scheme| scheme.id == custom_id)
                    .map(|scheme| scheme.name.clone())
                    .unwrap_or_else(|| custom_id.to_string()),
            })
            .unwrap_or_else(|| inherited_label(&default_scheme));
        let default_highlight_rule_set = application_defaults
            .default_highlight_rule_set_name()
            .map(str::to_string)
            .unwrap_or_else(|| {
                self.i18n
                    .t("settings_view.terminal.highlight_rules.rule_set_global_base")
            });
        let highlight_rule_set_label = terminal
            .highlight_rule_set
            .as_deref()
            .and_then(|id| application_defaults.highlight_rule_set(id))
            .map(|rule_set| rule_set.name.clone())
            .unwrap_or_else(|| inherited_label(&default_highlight_rule_set));
        let inherited_session_log_policy_label = if application_defaults.session_log.automatic {
            self.i18n.t("ssh.form.terminal_session_log_automatic")
        } else {
            self.i18n.t("ssh.form.terminal_session_log_manual")
        };
        let session_log_policy_label = match terminal.session_log_policy {
            ConnectionTerminalSessionLogPolicy::Inherit => {
                inherited_label(&inherited_session_log_policy_label)
            }
            ConnectionTerminalSessionLogPolicy::Automatic => {
                self.i18n.t("ssh.form.terminal_session_log_automatic")
            }
            ConnectionTerminalSessionLogPolicy::Manual => {
                self.i18n.t("ssh.form.terminal_session_log_manual")
            }
            ConnectionTerminalSessionLogPolicy::Disabled => {
                self.i18n.t("ssh.form.terminal_session_log_disabled")
            }
        };
        let inherited_bell_style_label = match application_defaults.bell_style {
            oxideterm_settings::TerminalBellStyle::Off => {
                self.i18n.t("settings_view.terminal.bell_style_off")
            }
            oxideterm_settings::TerminalBellStyle::SoftFlash => {
                self.i18n.t("settings_view.terminal.bell_style_soft_flash")
            }
            oxideterm_settings::TerminalBellStyle::EdgeGlow => {
                self.i18n.t("settings_view.terminal.bell_style_edge_glow")
            }
            oxideterm_settings::TerminalBellStyle::CursorPulse => self
                .i18n
                .t("settings_view.terminal.bell_style_cursor_pulse"),
            oxideterm_settings::TerminalBellStyle::HeaderStrip => self
                .i18n
                .t("settings_view.terminal.bell_style_header_strip"),
        };
        let bell_policy_label = match terminal.bell_policy {
            ConnectionTerminalBellPolicy::Inherit => inherited_label(&inherited_bell_style_label),
            ConnectionTerminalBellPolicy::Silent => self.i18n.t("ssh.form.terminal_bell_silent"),
            ConnectionTerminalBellPolicy::TabHighlight => {
                self.i18n.t("ssh.form.terminal_bell_tab_highlight")
            }
            ConnectionTerminalBellPolicy::SoftFlash => {
                self.i18n.t("settings_view.terminal.bell_style_soft_flash")
            }
            ConnectionTerminalBellPolicy::EdgeGlow => {
                self.i18n.t("settings_view.terminal.bell_style_edge_glow")
            }
            ConnectionTerminalBellPolicy::CursorPulse => self
                .i18n
                .t("settings_view.terminal.bell_style_cursor_pulse"),
            ConnectionTerminalBellPolicy::HeaderStrip => self
                .i18n
                .t("settings_view.terminal.bell_style_header_strip"),
        };

        let term_trimmed = terminal
            .term_type
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let custom_term_open = supports_term_type
            && (terminal_term_custom
                || term_trimmed.is_some_and(|value| !TERMINAL_TYPE_PRESETS.contains(&value)));
        let term_select_label = if custom_term_open {
            self.i18n.t("ssh.form.term_type_custom_option")
        } else if let Some(value) = term_trimmed {
            value.to_string()
        } else {
            inherited_label(DEFAULT_TERMINAL_TYPE)
        };
        let emulation_mode_label = match terminal.emulation_mode {
            None => inherited_label(&self.i18n.t("ssh.form.emulation_mode_auto")),
            Some(ConnectionTerminalEmulationMode::Xterm) => {
                self.i18n.t("ssh.form.emulation_mode_xterm")
            }
            Some(ConnectionTerminalEmulationMode::Vt320) => {
                self.i18n.t("ssh.form.emulation_mode_vt320")
            }
            Some(ConnectionTerminalEmulationMode::Vt220) => {
                self.i18n.t("ssh.form.emulation_mode_vt220")
            }
            Some(ConnectionTerminalEmulationMode::Vt100) => {
                self.i18n.t("ssh.form.emulation_mode_vt100")
            }
            Some(ConnectionTerminalEmulationMode::Vt52) => {
                self.i18n.t("ssh.form.emulation_mode_vt52")
            }
        };

        let mut controls: Vec<AnyElement> = vec![form_field(
            &self.tokens,
            self.i18n.t("settings_view.terminal.encoding"),
            self.render_new_connection_select_control(
                NewConnectionSelect::TerminalEncoding,
                encoding_label,
                false,
                false,
                cx,
            ),
        )];
        if supports_term_type {
            controls.push(form_field(
                &self.tokens,
                self.render_connection_label_with_help(
                    "connection-terminal-term-type-help",
                    "connection-terminal-term-type-help",
                    "ssh.form.term_type",
                    "ssh.form.term_type_hint",
                    cx,
                ),
                self.render_new_connection_select_control(
                    NewConnectionSelect::SshTerm,
                    term_select_label,
                    false,
                    false,
                    cx,
                ),
            ));
        }
        if supports_emulation_mode {
            controls.push(form_field(
                &self.tokens,
                self.render_connection_label_with_help(
                    "connection-terminal-emulation-mode-help",
                    "connection-terminal-emulation-mode-help",
                    "ssh.form.emulation_mode",
                    "ssh.form.emulation_mode_hint",
                    cx,
                ),
                self.render_new_connection_select_control(
                    NewConnectionSelect::TerminalEmulationMode,
                    emulation_mode_label,
                    false,
                    false,
                    cx,
                ),
            ));
        }
        controls.extend([
            form_field(
                &self.tokens,
                self.i18n.t("settings_view.terminal.backspace_sequence"),
                self.render_new_connection_select_control(
                    NewConnectionSelect::TerminalBackspaceSequence,
                    backspace_label,
                    false,
                    false,
                    cx,
                ),
            ),
            form_field(
                &self.tokens,
                self.i18n.t("settings_view.terminal.delete_sequence"),
                self.render_new_connection_select_control(
                    NewConnectionSelect::TerminalDeleteSequence,
                    delete_label,
                    false,
                    false,
                    cx,
                ),
            ),
        ]);
        if let Some((input, output)) = telnet_line_endings {
            for (select, label, value) in [
                (
                    NewConnectionSelect::TelnetInputLineEnding,
                    "terminal.serial_control.line_ending",
                    input,
                ),
                (
                    NewConnectionSelect::TelnetOutputLineEnding,
                    "terminal.serial_control.output_line_ending",
                    output,
                ),
            ] {
                controls.push(form_field(
                    &self.tokens,
                    self.i18n.t(label),
                    self.render_new_connection_select_control(
                        select,
                        self.connection_line_ending_label(value),
                        false,
                        false,
                        cx,
                    ),
                ));
            }
        }
        controls.extend([
            form_field(
                &self.tokens,
                self.i18n
                    .t("settings_view.terminal.highlight_rules.semantic_scheme"),
                self.render_new_connection_select_control(
                    NewConnectionSelect::TerminalSemanticScheme,
                    scheme_label,
                    false,
                    false,
                    cx,
                ),
            ),
            form_field(
                &self.tokens,
                self.i18n
                    .t("settings_view.terminal.highlight_rules.rule_set"),
                self.render_new_connection_select_control(
                    NewConnectionSelect::TerminalHighlightRuleSet,
                    highlight_rule_set_label,
                    false,
                    false,
                    cx,
                ),
            ),
            form_field(
                &self.tokens,
                self.i18n.t("ssh.form.terminal_session_log"),
                self.render_new_connection_select_control(
                    NewConnectionSelect::TerminalSessionLogPolicy,
                    session_log_policy_label,
                    false,
                    false,
                    cx,
                ),
            ),
            form_field(
                &self.tokens,
                self.i18n.t("ssh.form.terminal_bell_policy"),
                self.render_new_connection_select_control(
                    NewConnectionSelect::TerminalBellPolicy,
                    bell_policy_label,
                    false,
                    false,
                    cx,
                ),
            ),
        ]);
        let mut ble_local_echo_row: Option<AnyElement> = None;
        if let Some((input, output, send_mode, display_mode, local_echo)) = ble_runtime_controls {
            controls.extend([
                form_field(
                    &self.tokens,
                    self.i18n.t("terminal.serial_control.send_mode"),
                    self.render_new_connection_select_control(
                        NewConnectionSelect::BleSendMode,
                        self.connection_send_mode_label(send_mode),
                        false,
                        false,
                        cx,
                    ),
                ),
                form_field(
                    &self.tokens,
                    self.i18n.t("terminal.serial_control.display_mode"),
                    self.render_new_connection_select_control(
                        NewConnectionSelect::BleDisplayMode,
                        self.connection_display_mode_label(display_mode),
                        false,
                        false,
                        cx,
                    ),
                ),
                form_field(
                    &self.tokens,
                    self.i18n.t("terminal.serial_control.line_ending"),
                    self.render_new_connection_select_control(
                        NewConnectionSelect::BleInputLineEnding,
                        self.connection_line_ending_label(input),
                        false,
                        false,
                        cx,
                    ),
                ),
                form_field(
                    &self.tokens,
                    self.i18n.t("terminal.serial_control.output_line_ending"),
                    self.render_new_connection_select_control(
                        NewConnectionSelect::BleOutputLineEnding,
                        self.connection_line_ending_label(output),
                        false,
                        false,
                        cx,
                    ),
                ),
            ]);
            ble_local_echo_row = Some(self.render_connection_switch_row(
                "ble.local_echo",
                "ble-local-echo",
                self.i18n.t("terminal.serial_control.local_echo"),
                local_echo,
                false,
                |form| form.ble.local_echo = !form.ble.local_echo,
                cx,
            ));
        }

        // Lay out select controls in balanced 3-column rows on desktop and fold
        // cleanly to a single column on narrow viewports so values never clip.
        let mut grid = div().flex().flex_col().gap(px(12.0));
        if single_column {
            for control in controls {
                grid = grid.child(div().w_full().min_w_0().child(control));
            }
        } else {
            let mut iter = controls.into_iter();
            while let Some(first) = iter.next() {
                let second = iter.next();
                let third = iter.next();
                grid = grid.child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .gap(px(12.0))
                        .child(div().flex_1().min_w_0().child(first))
                        .child(if let Some(second) = second {
                            div().flex_1().min_w_0().child(second)
                        } else {
                            div().flex_1().min_w_0()
                        })
                        .child(if let Some(third) = third {
                            div().flex_1().min_w_0().child(third)
                        } else {
                            div().flex_1().min_w_0()
                        }),
                );
            }
        }
        if custom_term_open {
            let raw_term = terminal.term_type.as_deref().unwrap_or("");
            let trimmed = raw_term.trim();
            let invalid = !trimmed.is_empty() && !is_valid_terminal_type(trimmed);
            let mut custom_block =
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(self.render_connection_field(
                        self.i18n.t("ssh.form.term_type_custom"),
                        raw_term,
                        DEFAULT_TERMINAL_TYPE.into(),
                        NewConnectionField::SshTerm,
                        false,
                        cx,
                    ));
            if invalid {
                custom_block = custom_block.child(
                    div()
                        .text_size(px(11.0))
                        .text_color(rgb(self.tokens.ui.error))
                        .child(self.i18n.t("ssh.form.term_type_invalid")),
                );
            }
            grid = grid.child(custom_block);
        }
        if supports_term_type && term_trimmed == Some("oxideterm") {
            grid = grid.child(
                self.render_connection_hint(self.i18n.t("ssh.form.term_type_oxideterm_hint")),
            );
        }
        if let Some(row) = ble_local_echo_row {
            grid = grid.child(self.form_hairline()).child(row);
        }
        grid.into_any_element()
    }

    pub(super) fn render_connection_appearance_options(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Session asset appearance is shared by every form that can persist a
        // connection.
        let Some((icon, color, icon_background_color, icon_picker_expanded, transport)) =
            self.connection_form_state(cx).form.as_ref().map(|form| {
                (
                    form.icon.clone(),
                    form.color.clone(),
                    form.icon_background_color.clone(),
                    form.icon_picker_expanded,
                    form.transport,
                )
            })
        else {
            return div().into_any_element();
        };
        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.metrics.modal_section_gap))
            .child(self.render_edit_icon_field(
                &icon,
                &color,
                &icon_background_color,
                icon_picker_expanded,
                transport == NewConnectionTransport::Ssh,
                default_icon_for_transport(transport),
                cx,
            ))
            .child(
                // The two asset colors form one responsive pair: share a row
                // when the modal has room and wrap together without compressing
                // either input below a usable width.
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .gap(px(self.tokens.spacing.three))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(CONNECTION_ICON_COLOR_CONTROL_MIN_WIDTH))
                            .child(self.render_edit_color_field(
                                self.i18n.t("sessionManager.edit_properties.icon_color"),
                                &color,
                                NewConnectionField::Color,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(CONNECTION_ICON_COLOR_CONTROL_MIN_WIDTH))
                            .child(
                                self.render_edit_color_field(
                                    self.i18n
                                        .t("sessionManager.edit_properties.icon_background_color"),
                                    &icon_background_color,
                                    NewConnectionField::IconBackgroundColor,
                                    cx,
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn sftp_on_connect_label(&self, policy: ConnectionSftpOnConnectPolicy) -> String {
        self.i18n.t(match policy {
            ConnectionSftpOnConnectPolicy::Inherit => "ssh.form.open_sftp_on_connect_inherit",
            ConnectionSftpOnConnectPolicy::Enabled => "ssh.form.open_sftp_on_connect_always",
            ConnectionSftpOnConnectPolicy::Disabled => "ssh.form.open_sftp_on_connect_never",
        })
    }

    fn render_sftp_on_connect_select(
        &self,
        disabled: bool,
        content_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let policy = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .map(|form| form.sftp_on_connect_policy)
            .unwrap_or_default();
        let theme = self.tokens.ui;
        let stacked_select = content_width < 440.0;
        let inline_select_width = (content_width * 0.36).clamp(152.0, 220.0).round();
        let label = div()
            .flex_1()
            .min_w_0()
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .text_color(rgb(if disabled {
                theme.text_muted
            } else {
                theme.text
            }))
            .child(self.render_connection_label_with_help(
                "new-connection-open-sftp-help",
                "new-connection-open-sftp-tooltip",
                "ssh.form.open_sftp_on_connect",
                "ssh.form.open_sftp_on_connect_hint",
                cx,
            ));
        let select = self.render_new_connection_select_control(
            NewConnectionSelect::SftpOnConnect,
            self.sftp_on_connect_label(policy),
            false,
            disabled,
            cx,
        );
        if stacked_select {
            div()
                .w_full()
                .py(px(6.0))
                .px(px(2.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(label)
                .child(div().w_full().child(select))
                .into_any_element()
        } else {
            div()
                .w_full()
                .min_h(px(44.0))
                .py(px(6.0))
                .px(px(2.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(label)
                .child(div().w(px(inline_select_width)).flex_none().child(select))
                .into_any_element()
        }
    }

    fn render_ssh_tools_section(
        &self,
        ssh_tools: crate::form_model::ConnectionSshTools,
        single_channel_mode: bool,
        include_drill_down: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(self.render_connection_switch_row_with_help(
                "ssh_tools.sftp",
                "new-connection-tool-sftp-help",
                "new-connection-tool-sftp",
                "ssh.form.tool_sftp",
                "ssh.form.tool_sftp_hint",
                ssh_tools.sftp,
                false,
                |form| form.ssh_tools.sftp = !form.ssh_tools.sftp,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_connection_switch_row_with_help(
                "ssh_tools.ide",
                "new-connection-tool-ide-help",
                "new-connection-tool-ide",
                "ssh.form.tool_ide",
                "ssh.form.tool_ide_hint",
                ssh_tools.ide,
                single_channel_mode,
                |form| form.ssh_tools.ide = !form.ssh_tools.ide,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_connection_switch_row_with_help(
                "ssh_tools.port_forwarding",
                "new-connection-tool-port-forwarding-help",
                "new-connection-tool-port-forwarding",
                "ssh.form.tool_port_forwarding",
                "ssh.form.tool_port_forwarding_hint",
                ssh_tools.port_forwarding,
                single_channel_mode,
                |form| form.ssh_tools.port_forwarding = !form.ssh_tools.port_forwarding,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_connection_switch_row_with_help(
                "ssh_tools.host_tools",
                "new-connection-tool-host-tools-help",
                "new-connection-tool-host-tools",
                "ssh.form.tool_host_tools",
                "ssh.form.tool_host_tools_hint",
                ssh_tools.host_tools,
                single_channel_mode,
                |form| form.ssh_tools.host_tools = !form.ssh_tools.host_tools,
                cx,
            ))
            .when(include_drill_down, |content| {
                content.child(self.form_hairline()).child(
                    self.render_connection_switch_row_with_help(
                        "ssh_tools.drill_down",
                        "new-connection-tool-drill-down-help",
                        "new-connection-tool-drill-down",
                        "ssh.form.tool_drill_down",
                        "ssh.form.tool_drill_down_hint",
                        ssh_tools.drill_down,
                        false,
                        |form| form.ssh_tools.drill_down = !form.ssh_tools.drill_down,
                        cx,
                    ),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_connection_ssh_options(
        &self,
        agent_forwarding: bool,
        legacy_ssh_compatibility: bool,
        ssh_tools: crate::form_model::ConnectionSshTools,
        content_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.environment.browser.is_some() {
            return div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(self.render_ssh_tools_section(ssh_tools, false, false, cx))
                .child(self.form_hairline())
                .child(self.render_sftp_on_connect_select(!ssh_tools.sftp, content_width, cx))
                .into_any_element();
        }
        let guomi_preset = self.capabilities.guomi_preset.clone();
        let has_guomi_preset = guomi_preset != Default::default();
        let Some((
            connect_timeout_seconds_text,
            keep_alive_interval_seconds_text,
            keep_alive_count_max_text,
            x11_forwarding,
            macos_xquartz_status,
            macos_xquartz_check_pending,
            macos_xquartz_brew_copied,
            windows_x11_status,
            windows_x11_check_pending,
            ssh_channel_strategy,
            dedicated_new_terminal_connection,
            remote_env_detection,
            gssapi_enabled,
            gssapi_server_identity,
            gssapi_delegate_credentials,
            gssapi_credentials_available,
            ssh_algorithms_custom_count,
            guomi_preset_active,
        )) = self.connection_form_state(cx).form.as_ref().map(|form| {
            (
                form.connect_timeout_seconds_text.clone(),
                form.keep_alive_interval_seconds_text.clone(),
                form.keep_alive_count_max_text.clone(),
                form.x11_forwarding,
                form.macos_xquartz_status,
                form.macos_xquartz_check_pending,
                form.macos_xquartz_brew_copied,
                form.windows_x11_status,
                form.windows_x11_check_pending,
                form.ssh_channel_strategy,
                form.dedicated_new_terminal_connection,
                form.remote_env_detection,
                form.gssapi_enabled,
                form.gssapi_server_identity.clone(),
                form.gssapi_delegate_credentials,
                form.gssapi_credentials_available,
                [
                    !form.ssh_algorithms.kex.is_empty(),
                    !form.ssh_algorithms.host_key.is_empty(),
                    !form.ssh_algorithms.cipher.is_empty(),
                    !form.ssh_algorithms.mac.is_empty(),
                    !form.ssh_algorithms.compression.is_empty(),
                ]
                .into_iter()
                .filter(|customized| *customized)
                .count(),
                has_guomi_preset && form.ssh_algorithms == guomi_preset,
            )
        })
        else {
            return div().into_any_element();
        };
        if cfg!(target_os = "macos")
            && x11_forwarding.enabled
            && !ssh_channel_strategy.requires_dedicated_consumers()
            && macos_xquartz_status.is_none()
            && !macos_xquartz_check_pending
        {
            self.ensure_macos_xquartz_status(false, cx);
        }
        if cfg!(target_os = "windows")
            && x11_forwarding.enabled
            && !ssh_channel_strategy.requires_dedicated_consumers()
            && !windows_x11_check_pending
        {
            let plugin_installed = self
                .environment
                .installed_plugins
                .contains("com.oxideterm.x11.vcxsrv");
            let plugin_approved = self.environment.x11_vcxsrv_available;
            if windows_x11_status.is_none_or(|status| {
                status.plugin_installed != plugin_installed
                    || status.plugin_approved != plugin_approved
            }) {
                self.ensure_windows_x11_status(false, cx);
            }
        }
        let theme = self.tokens.ui;
        let x11_mode_label = match x11_forwarding.mode {
            ConnectionX11ForwardingMode::Untrusted => self.i18n.t("ssh.form.x11_mode_untrusted"),
            ConnectionX11ForwardingMode::Trusted => self.i18n.t("ssh.form.x11_mode_trusted"),
        };
        let x11_timeout_label = match x11_forwarding.untrusted_timeout_seconds {
            300 => self.i18n.t("ssh.form.x11_timeout_5_minutes"),
            1_200 => self.i18n.t("ssh.form.x11_timeout_20_minutes"),
            3_600 => self.i18n.t("ssh.form.x11_timeout_1_hour"),
            _ => self.i18n.t("ssh.form.x11_timeout_none"),
        };
        let stacked_select = content_width < 440.0;
        let inline_select_width = (content_width * 0.36).clamp(152.0, 220.0).round();
        let render_inline_select_row =
            |select_id: NewConnectionSelect,
             trigger_id: &'static str,
             tooltip_id: &'static str,
             label_key: &'static str,
             hint_key: &'static str,
             value: String,
             cx: &mut Context<Self>| {
                let trigger = self
                    .new_connection_select_trigger(select_id, value, false, false, cx)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, window, cx| {
                            this.update_connection_form_state(cx, |state| {
                                if let Some(form) = state.form.as_mut() {
                                    form.field_focused = false;
                                    form.selected_field = None;
                                }
                            });
                            this.request(FormAction::ClearComposition, None, cx);
                            this.open_new_connection_select_from_pointer(select_id, cx);
                            this.request(FormAction::FocusForm, Some(window), cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    );
                let label = div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(theme.text))
                    .child(self.render_connection_label_with_help(
                        trigger_id, tooltip_id, label_key, hint_key, cx,
                    ));
                let select = self.track_new_connection_select_anchor(select_id, trigger, cx);
                if stacked_select {
                    div()
                        .w_full()
                        .py(px(6.0))
                        .pl(px(14.0))
                        .pr(px(2.0))
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(label)
                        .child(div().w_full().child(select))
                } else {
                    div()
                        .w_full()
                        .min_h(px(44.0))
                        .py(px(6.0))
                        .pl(px(14.0))
                        .pr(px(2.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(12.0))
                        .child(label)
                        .child(div().w(px(inline_select_width)).flex_none().child(select))
                }
            };

        let timeout_row = div()
            .w_full()
            .min_h(px(44.0))
            .py(px(6.0))
            .px(px(2.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(theme.text))
                    .child(self.render_connection_label_with_help(
                        "new-connection-connect-timeout-help",
                        "new-connection-connect-timeout",
                        "ssh.form.connect_timeout",
                        "ssh.form.connect_timeout_hint",
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(84.0))
                            .child(self.render_connection_centered_mono_input(
                                &connect_timeout_seconds_text,
                                crate::form_model::DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS.to_string(),
                                NewConnectionField::ConnectTimeoutSeconds,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .w(px(12.0))
                            .font_family(SharedString::from(
                                self.tokens.metrics.markdown_code_font_family,
                            ))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child("s"),
                    ),
            );

        let keep_alive_interval_row =
            div()
                .w_full()
                .min_h(px(44.0))
                .py(px(6.0))
                .px(px(2.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .text_color(rgb(theme.text))
                        .child(self.render_connection_label_with_help(
                            "new-connection-keep-alive-interval-help",
                            "new-connection-keep-alive-interval",
                            "ssh.form.keep_alive_interval",
                            "ssh.form.keep_alive_interval_hint",
                            cx,
                        )),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div().w(px(84.0)).child(
                                self.render_connection_centered_mono_input(
                                    &keep_alive_interval_seconds_text,
                                    crate::form_model::DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS
                                        .to_string(),
                                    NewConnectionField::KeepAliveIntervalSeconds,
                                    cx,
                                ),
                            ),
                        )
                        .child(
                            div()
                                .w(px(12.0))
                                .font_family(SharedString::from(
                                    self.tokens.metrics.markdown_code_font_family,
                                ))
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child("s"),
                        ),
                );

        let keep_alive_count_max_row = div()
            .w_full()
            .min_h(px(44.0))
            .py(px(6.0))
            .px(px(2.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(theme.text))
                    .child(self.render_connection_label_with_help(
                        "new-connection-keep-alive-count-max-help",
                        "new-connection-keep-alive-count-max",
                        "ssh.form.keep_alive_count_max",
                        "ssh.form.keep_alive_count_max_hint",
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(84.0))
                            .child(self.render_connection_centered_mono_input(
                                &keep_alive_count_max_text,
                                crate::form_model::DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX.to_string(),
                                NewConnectionField::KeepAliveCountMax,
                                cx,
                            )),
                    )
                    // Reserve the same trailing unit slot as the timeout/interval rows above.
                    .child(div().w(px(12.0))),
            );

        let algorithms_summary = if ssh_algorithms_custom_count > 0 {
            self.i18n.t_count(
                "ssh.form.ssh_algorithms_custom_count",
                ssh_algorithms_custom_count as u64,
            )
        } else {
            self.i18n.t("ssh.form.ssh_algorithms_follow_preset")
        };

        div()
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(timeout_row)
            .child(self.form_hairline())
            .child(keep_alive_interval_row)
            .child(self.form_hairline())
            .child(keep_alive_count_max_row)
            .child(self.form_hairline())
            .child(self.render_connection_switch_row_with_help(
                "ssh_channel_strategy",
                "new-connection-single-channel-help",
                "new-connection-single-channel",
                "ssh.form.single_channel_mode",
                "ssh.form.single_channel_mode_hint",
                ssh_channel_strategy.requires_dedicated_consumers(),
                false,
                NewConnectionForm::toggle_ssh_channel_strategy,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_connection_switch_row_with_help(
                "dedicated_new_terminal_connection",
                "new-connection-dedicated-terminal-help",
                "new-connection-dedicated-terminal",
                "ssh.form.dedicated_new_terminal_connection",
                "ssh.form.dedicated_new_terminal_connection_hint",
                dedicated_new_terminal_connection
                    || ssh_channel_strategy.requires_dedicated_consumers(),
                ssh_channel_strategy.requires_dedicated_consumers(),
                |form| {
                    form.dedicated_new_terminal_connection =
                        !form.dedicated_new_terminal_connection;
                },
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_connection_switch_row_with_help(
                "remote_env_detection",
                "new-connection-remote-env-detection-help",
                "new-connection-remote-env-detection",
                "ssh.form.remote_env_detection",
                "ssh.form.remote_env_detection_hint",
                remote_env_detection,
                false,
                |form| form.remote_env_detection = !form.remote_env_detection,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_ssh_tools_section(
                ssh_tools,
                ssh_channel_strategy.requires_dedicated_consumers(),
                true,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_sftp_on_connect_select(!ssh_tools.sftp, content_width, cx))
            .child(self.form_hairline())
            .child(self.render_connection_switch_row_with_help(
                "agent_forwarding",
                "new-connection-agent-forwarding-help",
                "new-connection-agent-forwarding",
                "ssh.form.agent_forwarding",
                "ssh.form.agent_forwarding_hint",
                agent_forwarding && !ssh_channel_strategy.requires_dedicated_consumers(),
                ssh_channel_strategy.requires_dedicated_consumers(),
                |form| form.agent_forwarding = !form.agent_forwarding,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_connection_switch_row_with_help(
                "x11_forwarding.enabled",
                "new-connection-x11-forwarding-help",
                "new-connection-x11-forwarding",
                "ssh.form.x11_forwarding",
                "ssh.form.x11_forwarding_hint",
                x11_forwarding.enabled && !ssh_channel_strategy.requires_dedicated_consumers(),
                ssh_channel_strategy.requires_dedicated_consumers(),
                |form| {
                    form.x11_forwarding.enabled = !form.x11_forwarding.enabled;
                    if !form.x11_forwarding.enabled {
                        form.macos_xquartz_brew_copied = false;
                    }
                },
                cx,
            ))
            .when(
                cfg!(target_os = "windows")
                    && x11_forwarding.enabled
                    && !ssh_channel_strategy.requires_dedicated_consumers(),
                |content| {
                    #[cfg(target_family = "wasm")]
                    {
                        let _ = (windows_x11_status, windows_x11_check_pending);
                        content
                    }
                    #[cfg(not(target_family = "wasm"))]
                    content.child(self.render_windows_x11_status(
                        windows_x11_status,
                        windows_x11_check_pending,
                        cx,
                    ))
                },
            )
            .when(
                cfg!(target_os = "macos")
                    && x11_forwarding.enabled
                    && !ssh_channel_strategy.requires_dedicated_consumers(),
                |content| {
                    #[cfg(target_family = "wasm")]
                    {
                        let _ = (
                            macos_xquartz_status,
                            macos_xquartz_check_pending,
                            macos_xquartz_brew_copied,
                        );
                        content
                    }
                    #[cfg(not(target_family = "wasm"))]
                    content.child(self.render_macos_xquartz_status(
                        macos_xquartz_status,
                        macos_xquartz_check_pending,
                        macos_xquartz_brew_copied,
                        cx,
                    ))
                },
            )
            .when(
                x11_forwarding.enabled && !ssh_channel_strategy.requires_dedicated_consumers(),
                |content| {
                    content.child(render_inline_select_row(
                        NewConnectionSelect::X11ForwardingMode,
                        "new-connection-x11-mode-help",
                        "new-connection-x11-mode",
                        "ssh.form.x11_mode",
                        "ssh.form.x11_mode_hint",
                        x11_mode_label,
                        cx,
                    ))
                },
            )
            .when(
                x11_forwarding.enabled
                    && !ssh_channel_strategy.requires_dedicated_consumers()
                    && x11_forwarding.mode == ConnectionX11ForwardingMode::Untrusted,
                |content| {
                    content.child(render_inline_select_row(
                        NewConnectionSelect::X11UntrustedTimeout,
                        "new-connection-x11-timeout-help",
                        "new-connection-x11-timeout",
                        "ssh.form.x11_timeout",
                        "ssh.form.x11_timeout_hint",
                        x11_timeout_label,
                        cx,
                    ))
                },
            )
            .child(self.form_hairline())
            .child(self.render_connection_switch_row(
                "gssapi_enabled",
                "ssh-kerberos",
                self.i18n.t("ssh.form.kerberos_preferred"),
                gssapi_enabled,
                false,
                |form| {
                    form.gssapi_enabled = !form.gssapi_enabled;
                },
                cx,
            ))
            .when(gssapi_enabled, |sec| {
                sec.child(
                    div()
                        .pl(px(14.0))
                        .pb(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(self.render_connection_hint(self.i18n.t("ssh.form.gssapi_desc")))
                        .child(self.render_connection_field(
                            self.i18n.t("ssh.form.gssapi_server_identity"),
                            &gssapi_server_identity,
                            self.i18n.t("ssh.form.gssapi_server_identity_placeholder"),
                            NewConnectionField::GssapiServerIdentity,
                            false,
                            cx,
                        ))
                        .child(
                            self.render_kerberos_credentials_status(gssapi_credentials_available),
                        )
                        .child(self.render_connection_switch_row_with_warning(
                            "gssapi_delegate_credentials",
                            "kerberos-delegation-help",
                            "kerberos-delegation-tooltip",
                            "ssh.form.gssapi_delegate_credentials",
                            "ssh.form.gssapi_delegation_warning",
                            gssapi_delegate_credentials,
                            false,
                            |form| {
                                form.gssapi_delegate_credentials =
                                    !form.gssapi_delegate_credentials;
                            },
                            cx,
                        )),
                )
            })
            .child(self.form_hairline())
            .child({
                let legacy_clear_guomi = guomi_preset.clone();
                self.render_connection_switch_row_with_help(
                    "legacy_ssh_compatibility",
                    "new-connection-legacy-ssh-compatibility-help",
                    "new-connection-legacy-ssh-compatibility",
                    "ssh.form.legacy_ssh_compatibility",
                    "ssh.form.legacy_ssh_compatibility_hint",
                    legacy_ssh_compatibility,
                    false,
                    move |form| {
                        form.legacy_ssh_compatibility = !form.legacy_ssh_compatibility;
                        if form.legacy_ssh_compatibility
                            && form.ssh_algorithms == legacy_clear_guomi
                        {
                            form.ssh_algorithms = Default::default();
                        }
                    },
                    cx,
                )
            })
            .when(has_guomi_preset, |el| {
                let guomi_preset = guomi_preset.clone();
                el.child(self.form_hairline())
                    .child(self.render_connection_switch_row(
                        "",
                        "new-connection-guomi-ssh-suite",
                        self.i18n.t("ssh.form.ssh_algorithms_apply_guomi"),
                        guomi_preset_active,
                        false,
                        move |form| {
                            if form.ssh_algorithms == guomi_preset {
                                form.ssh_algorithms = Default::default();
                            } else {
                                form.legacy_ssh_compatibility = false;
                                form.ssh_algorithms = guomi_preset.clone();
                            }
                        },
                        cx,
                    ))
            })
            .child(self.form_hairline())
            .child(self.render_connection_disclosure_row(
                "ssh-summary-SshAlgorithms",
                LucideIcon::Lock,
                self.i18n.t("ssh.form.ssh_algorithms"),
                algorithms_summary,
                ssh_algorithms_custom_count > 0,
                crate::form_state::ConnectionFormDrawer::SshAlgorithms,
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn render_standalone_sftp_options(
        &self,
        initial_remote_path: &str,
        connect_timeout_seconds_text: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_standalone_sftp_endpoint_options(
            initial_remote_path,
            connect_timeout_seconds_text,
            false,
            cx,
        )
    }

    pub(super) fn render_standalone_sftp_secondary_options(
        &self,
        initial_remote_path: &str,
        connect_timeout_seconds_text: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_standalone_sftp_endpoint_options(
            initial_remote_path,
            connect_timeout_seconds_text,
            true,
            cx,
        )
    }

    fn render_standalone_sftp_endpoint_options(
        &self,
        initial_remote_path: &str,
        connect_timeout_seconds_text: &str,
        secondary: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let timeout_row = div()
            .w_full()
            .min_h(px(44.0))
            .py(px(6.0))
            .px(px(2.0))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .text_color(rgb(theme.text))
                    .child(self.render_connection_label_with_help(
                        if secondary {
                            "sftp-secondary-timeout-help"
                        } else {
                            "sftp-primary-timeout-help"
                        },
                        if secondary {
                            "sftp-secondary-timeout"
                        } else {
                            "sftp-primary-timeout"
                        },
                        "ssh.form.connect_timeout",
                        "ssh.form.connect_timeout_hint",
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(84.0))
                            .child(self.render_connection_centered_mono_input(
                                connect_timeout_seconds_text,
                                crate::form_model::DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS.to_string(),
                                if secondary {
                                    NewConnectionField::StandaloneSftpSecondaryConnectTimeoutSeconds
                                } else {
                                    NewConnectionField::ConnectTimeoutSeconds
                                },
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .font_family(SharedString::from(
                                self.tokens.metrics.markdown_code_font_family,
                            ))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child("s"),
                    ),
            );
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(self.render_connection_field(
                self.i18n.t("sftp.standalone.initial_path"),
                initial_remote_path,
                self.i18n.t("sftp.standalone.initial_path_placeholder"),
                if secondary {
                    NewConnectionField::StandaloneSftpSecondaryInitialRemotePath
                } else {
                    NewConnectionField::InitialRemotePath
                },
                false,
                cx,
            ))
            .child(self.render_connection_hint(self.i18n.t("sftp.standalone.initial_path_hint")))
            .when(self.environment.browser.is_none(), |col| {
                col.child(self.form_hairline()).child(timeout_row)
            })
            .into_any_element()
    }

    pub(super) fn connection_line_ending_label(
        &self,
        value: crate::form_model::SerialLineEnding,
    ) -> String {
        use crate::form_model::SerialLineEnding;
        self.i18n.t(match value {
            SerialLineEnding::None => "terminal.serial_control.line_ending_none",
            SerialLineEnding::Lf => "terminal.serial_control.line_ending_lf",
            SerialLineEnding::CrLf => "terminal.serial_control.line_ending_crlf",
            SerialLineEnding::Cr => "terminal.serial_control.line_ending_cr",
        })
    }

    pub(super) fn connection_send_mode_label(
        &self,
        value: crate::form_model::SerialSendMode,
    ) -> String {
        use crate::form_model::SerialSendMode;
        self.i18n.t(match value {
            SerialSendMode::Text => "terminal.serial_control.text_mode",
            SerialSendMode::Hex => "terminal.serial_control.hex_mode",
        })
    }

    pub(super) fn connection_display_mode_label(
        &self,
        value: crate::form_model::SerialDisplayMode,
    ) -> String {
        use crate::form_model::SerialDisplayMode;
        self.i18n.t(match value {
            SerialDisplayMode::Text => "terminal.serial_control.text_mode",
            SerialDisplayMode::Hex => "terminal.serial_control.hex_mode",
            SerialDisplayMode::Mixed => "terminal.serial_control.mixed_mode",
        })
    }

    pub(super) fn select_terminal_term(&mut self, term: Option<&str>, cx: &mut Context<Self>) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.terminal_term_custom = false;
                form.terminal.term_type = term.map(str::to_owned);
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn select_custom_terminal_term(&mut self, cx: &mut Context<Self>) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.terminal_term_custom = true;
                form.focused_field = NewConnectionField::SshTerm;
                form.field_focused = true;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_terminal_emulation_mode(
        &mut self,
        mode: Option<ConnectionTerminalEmulationMode>,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.terminal.emulation_mode = mode;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_terminal_encoding(
        &mut self,
        encoding: Option<ConnectionTerminalEncoding>,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.terminal.encoding = encoding;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_terminal_backspace_sequence(
        &mut self,
        sequence: Option<ConnectionTerminalBackspaceSequence>,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.terminal.backspace_sequence = sequence;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_terminal_delete_sequence(
        &mut self,
        sequence: Option<ConnectionTerminalDeleteSequence>,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.terminal.delete_sequence = sequence;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_terminal_semantic_scheme(
        &mut self,
        scheme_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.terminal.semantic_scheme = scheme_id;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_terminal_highlight_rule_set(
        &mut self,
        rule_set_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.terminal.highlight_rule_set = rule_set_id;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_terminal_session_log_policy(
        &mut self,
        policy: ConnectionTerminalSessionLogPolicy,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.terminal.session_log_policy = policy;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_terminal_bell_policy(
        &mut self,
        policy: ConnectionTerminalBellPolicy,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.terminal.bell_policy = policy;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    fn render_serial_u8_select(
        &self,
        label: String,
        select_id: NewConnectionSelect,
        choices: &[(u8, &'static str)],
        selected: u8,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected_label = choices
            .iter()
            .find(|(value, _)| *value == selected)
            .map(|(_, option_label)| (*option_label).to_string())
            .unwrap_or_else(|| selected.to_string());
        // Tauri serial numeric choices are Select controls, not segmented tabs.
        form_field(
            &self.tokens,
            label,
            self.render_new_connection_select_control(select_id, selected_label, false, false, cx),
        )
        .into_any_element()
    }

    fn render_serial_parity_select(
        &self,
        selected: crate::form_model::SerialParity,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        form_field(
            &self.tokens,
            self.i18n.t("modals.new_connection.serial_parity"),
            self.render_new_connection_select_control(
                NewConnectionSelect::SerialParity,
                self.serial_parity_label(selected),
                false,
                false,
                cx,
            ),
        )
        .into_any_element()
    }

    fn render_serial_flow_select(
        &self,
        selected: crate::form_model::SerialFlowControl,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        form_field(
            &self.tokens,
            self.i18n.t("modals.new_connection.serial_flow_control"),
            self.render_new_connection_select_control(
                NewConnectionSelect::SerialFlowControl,
                self.serial_flow_control_label(selected),
                false,
                false,
                cx,
            ),
        )
        .into_any_element()
    }

    fn upstream_proxy_policy_label(&self, policy: NewConnectionUpstreamProxyPolicy) -> String {
        let key = match policy {
            NewConnectionUpstreamProxyPolicy::UseGlobal => "modals.upstream_proxy.use_global",
            NewConnectionUpstreamProxyPolicy::Direct => "modals.upstream_proxy.direct",
            NewConnectionUpstreamProxyPolicy::Custom => "modals.upstream_proxy.custom",
        };
        self.i18n.t(key)
    }

    fn upstream_proxy_protocol_label(&self, protocol: SavedUpstreamProxyProtocol) -> String {
        let key = match protocol {
            SavedUpstreamProxyProtocol::Socks5 => "settings_view.network.protocol_socks5",
            SavedUpstreamProxyProtocol::HttpConnect => {
                "settings_view.network.protocol_http_connect"
            }
        };
        self.i18n.t(key)
    }

    fn upstream_proxy_auth_label(&self, auth: NewConnectionUpstreamProxyAuth) -> String {
        let key = match auth {
            NewConnectionUpstreamProxyAuth::None => "settings_view.network.auth_none",
            NewConnectionUpstreamProxyAuth::Password => "settings_view.network.auth_password",
        };
        self.i18n.t(key)
    }

    pub(super) fn render_upstream_proxy_policy_section(
        &self,
        secondary: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((policy, protocol, host, port, no_proxy, remote_dns, auth, username)) =
            self.connection_form_state(cx).form.as_ref().map(|form| {
                if secondary {
                    let route = &form.standalone_sftp_secondary;
                    (
                        route.upstream_proxy_policy,
                        route.upstream_proxy_protocol,
                        route.upstream_proxy_host.clone(),
                        route.upstream_proxy_port.clone(),
                        route.upstream_proxy_no_proxy.clone(),
                        route.upstream_proxy_remote_dns,
                        route.upstream_proxy_auth,
                        route.upstream_proxy_username.clone(),
                    )
                } else {
                    (
                        form.upstream_proxy_policy,
                        form.upstream_proxy_protocol,
                        form.upstream_proxy_host.clone(),
                        form.upstream_proxy_port.clone(),
                        form.upstream_proxy_no_proxy.clone(),
                        form.upstream_proxy_remote_dns,
                        form.upstream_proxy_auth,
                        form.upstream_proxy_username.clone(),
                    )
                }
            })
        else {
            return div().into_any_element();
        };
        let custom = policy == NewConnectionUpstreamProxyPolicy::Custom
            && !self.mixed(
                if secondary {
                    "standalone_sftp_secondary.upstream_proxy_policy"
                } else {
                    "upstream_proxy_policy"
                },
                cx,
            );
        div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .border_t_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x55))
            .pt(px(14.0))
            .child(form_field(
                &self.tokens,
                self.i18n.t("modals.upstream_proxy.policy"),
                self.render_new_connection_select_control(
                    if secondary {
                        NewConnectionSelect::StandaloneSftpSecondaryUpstreamProxyPolicy
                    } else {
                        NewConnectionSelect::UpstreamProxyPolicy
                    },
                    self.upstream_proxy_policy_label(policy),
                    false,
                    false,
                    cx,
                ),
            ))
            .child(self.render_connection_hint(self.i18n.t("modals.upstream_proxy.policy_hint")))
            .when(custom, |content| {
                content
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .child(div().flex_1().child(form_field(
                                &self.tokens,
                                self.i18n.t("settings_view.network.protocol"),
                                self.render_new_connection_select_control(
                                    if secondary {
                                        NewConnectionSelect::StandaloneSftpSecondaryUpstreamProxyProtocol
                                    } else {
                                        NewConnectionSelect::UpstreamProxyProtocol
                                    },
                                    self.upstream_proxy_protocol_label(protocol),
                                    false,
                                    false,
                                    cx,
                                ),
                            )))
                            .child(div().w(px(self.tokens.metrics.form_port_width)).child(
                                self.render_connection_field(
                                    self.i18n.t("settings_view.network.port"),
                                    &port,
                                    "1080".to_string(),
                                    if secondary {
                                        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyPort
                                    } else {
                                        NewConnectionField::UpstreamProxyPort
                                    },
                                    false,
                                    cx,
                                ),
                            )),
                    )
                    .child(self.render_connection_field(
                        self.i18n.t("settings_view.network.host"),
                        &host,
                        "127.0.0.1".to_string(),
                        if secondary {
                            NewConnectionField::StandaloneSftpSecondaryUpstreamProxyHost
                        } else {
                            NewConnectionField::UpstreamProxyHost
                        },
                        false,
                        cx,
                    ))
                    .child(self.render_connection_field(
                        self.i18n.t("settings_view.network.no_proxy"),
                        &no_proxy,
                        "localhost,127.0.0.1,*.internal".to_string(),
                        if secondary {
                            NewConnectionField::StandaloneSftpSecondaryUpstreamProxyNoProxy
                        } else {
                            NewConnectionField::UpstreamProxyNoProxy
                        },
                        false,
                        cx,
                    ))
                    .child(self.render_connection_switch_row(
                        if secondary{"standalone_sftp_secondary.upstream_proxy_remote_dns"}else{"upstream_proxy_remote_dns"}, format!("remote-dns-{secondary}"),
                        self.i18n.t("settings_view.network.remote_dns"),
                        remote_dns,
                        false,
                        move |form| {
                            if secondary {
                                let route = &mut form.standalone_sftp_secondary;
                                route.upstream_proxy_remote_dns =
                                    !route.upstream_proxy_remote_dns;
                            } else {
                                form.upstream_proxy_remote_dns = !form.upstream_proxy_remote_dns;
                            }
                        },
                        cx,
                    ))
                    .child(form_field(
                        &self.tokens,
                        self.i18n.t("settings_view.network.auth"),
                        self.render_new_connection_select_control(
                            if secondary {
                                NewConnectionSelect::StandaloneSftpSecondaryUpstreamProxyAuth
                            } else {
                                NewConnectionSelect::UpstreamProxyAuth
                            },
                            self.upstream_proxy_auth_label(auth),
                            false,
                            false,
                            cx,
                        ),
                    ))
                    .when(
                        !self.mixed(if secondary{"standalone_sftp_secondary.upstream_proxy_auth"}else{"upstream_proxy_auth"},cx) && auth == NewConnectionUpstreamProxyAuth::Password,
                        |content| {
                            content
                                .child(self.render_connection_field(
                                    self.i18n.t("settings_view.network.username"),
                                    &username,
                                    String::new(),
                                    if secondary {
                                        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyUsername
                                    } else {
                                        NewConnectionField::UpstreamProxyUsername
                                    },
                                    false,
                                    cx,
                                ))
                                .child(self.render_connection_secret_field(
                                    self.i18n.t("settings_view.network.password"),
                                    String::new(),
                                    if secondary {
                                        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyPassword
                                    } else {
                                        NewConnectionField::UpstreamProxyPassword
                                    },
                                    cx,
                                ))
                                .child(self.render_connection_hint(
                                    self.i18n.t("settings_view.network.password_hint"),
                                ))
                        },
                    )
            })
            .into_any_element()
    }

    pub(super) fn serial_parity_label(&self, parity: crate::form_model::SerialParity) -> String {
        match parity {
            crate::form_model::SerialParity::None => {
                self.i18n.t("modals.new_connection.serial_parity_none")
            }
            crate::form_model::SerialParity::Odd => {
                self.i18n.t("modals.new_connection.serial_parity_odd")
            }
            crate::form_model::SerialParity::Even => {
                self.i18n.t("modals.new_connection.serial_parity_even")
            }
        }
    }

    pub(super) fn serial_flow_control_label(
        &self,
        flow: crate::form_model::SerialFlowControl,
    ) -> String {
        match flow {
            crate::form_model::SerialFlowControl::None => {
                self.i18n.t("modals.new_connection.serial_flow_none")
            }
            crate::form_model::SerialFlowControl::Software => {
                self.i18n.t("modals.new_connection.serial_flow_software")
            }
            crate::form_model::SerialFlowControl::Hardware => {
                self.i18n.t("modals.new_connection.serial_flow_hardware")
            }
        }
    }

    pub(super) fn set_new_connection_serial_port(
        &mut self,
        port_path: String,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.serial_port_path = port_path;
                form.focused_field = NewConnectionField::SerialPortPath;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_serial_u8(
        &mut self,
        select_id: NewConnectionSelect,
        value: u8,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                match select_id {
                    NewConnectionSelect::SerialDataBits => form.serial_data_bits = value,
                    NewConnectionSelect::SerialStopBits => form.serial_stop_bits = value,
                    _ => return,
                }
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_serial_parity(
        &mut self,
        parity: crate::form_model::SerialParity,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.serial_parity = parity;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_serial_flow_control(
        &mut self,
        flow: crate::form_model::SerialFlowControl,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                form.serial_flow_control = flow;
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_upstream_proxy_policy(
        &mut self,
        policy: NewConnectionUpstreamProxyPolicy,
        secondary: bool,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                #[cfg(not(target_family = "wasm"))]
                if form.batch_edit.is_some() && policy != NewConnectionUpstreamProxyPolicy::Custom {
                    if secondary {
                        form.standalone_sftp_secondary
                            .upstream_proxy_password
                            .zeroize();
                    } else {
                        form.upstream_proxy_password.zeroize();
                    }
                }
                if secondary {
                    form.standalone_sftp_secondary.upstream_proxy_policy = policy;
                } else {
                    form.upstream_proxy_policy = policy;
                }
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_upstream_proxy_protocol(
        &mut self,
        protocol: SavedUpstreamProxyProtocol,
        secondary: bool,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                if secondary {
                    form.standalone_sftp_secondary.upstream_proxy_protocol = protocol;
                } else {
                    form.upstream_proxy_protocol = protocol;
                }
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn set_new_connection_upstream_proxy_auth(
        &mut self,
        auth: NewConnectionUpstreamProxyAuth,
        secondary: bool,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if let Some(form) = state.form.as_mut() {
                if secondary {
                    let route = &mut form.standalone_sftp_secondary;
                    if auth == NewConnectionUpstreamProxyAuth::None {
                        // Hidden password drafts remain owned by this endpoint and are scrubbed.
                        zeroize::Zeroize::zeroize(&mut route.upstream_proxy_password);
                        route.upstream_proxy_password_keychain_id = None;
                    }
                    route.upstream_proxy_auth = auth;
                } else {
                    if auth == NewConnectionUpstreamProxyAuth::None {
                        // Hidden password fields should not retain a draft secret after
                        // switching the custom proxy back to unauthenticated mode.
                        zeroize::Zeroize::zeroize(&mut form.upstream_proxy_password);
                        form.upstream_proxy_password_keychain_id = None;
                    }
                    form.upstream_proxy_auth = auth;
                }
                form.field_focused = false;
                clear_connection_selection(form);
                form.error = None;
            }
        });
        self.request(FormAction::ClearComposition, None, cx);
        cx.notify();
    }

    pub(super) fn form_hairline(&self) -> Div {
        div()
            .w_full()
            .h(px(1.0))
            .bg(rgba((self.tokens.ui.border << 8) | 0x55))
    }

    /// Flat hairline-list disclosure row that pushes into a dedicated form subpage
    /// while summarizing its current non-default state inline.
    pub(super) fn render_connection_disclosure_row(
        &self,
        debug_id: &'static str,
        icon: LucideIcon,
        title: String,
        summary: String,
        highlighted: bool,
        target: crate::form_state::ConnectionFormDrawer,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let login = target == crate::form_state::ConnectionFormDrawer::LoginActions;
        if login && self.mixed("login_editor", cx) {
            return self.replace_group("login_editor", title, cx);
        }
        #[cfg(not(target_family = "wasm"))]
        let summary = if login
            && self
                .connection_form_state(cx)
                .form
                .as_ref()
                .is_some_and(|f| f.batch_changed("login_editor") && f.login_editor.is_empty_draft())
        {
            self.i18n.t("sessionManager.batch.remove_login")
        } else {
            summary
        };
        div()
            .id(SharedString::from(debug_id))
            .debug_selector(move || debug_id.to_string())
            .w_full()
            .min_h(px(36.0))
            .px(px(6.0))
            .py(px(5.0))
            .rounded(px(self.tokens.radii.sm))
            .cursor_pointer()
            .hover(|el| el.bg(rgba((theme.bg_hover << 8) | 0x80)))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(9.0))
                    .child(Self::render_lucide_icon(
                        icon,
                        14.0,
                        rgb(if highlighted {
                            theme.accent
                        } else {
                            theme.text_muted
                        }),
                    ))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(title),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap(px(6.0))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(if highlighted {
                                theme.text
                            } else {
                                theme.text_muted
                            }))
                            .child(summary),
                    )
                    .when(login, |r| {
                        r.children(self.batch_reset("login_editor", false, cx))
                    })
                    .child(Self::render_lucide_icon(
                        LucideIcon::ChevronRight,
                        14.0,
                        rgb(theme.text_muted),
                    )),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.close_new_connection_select(cx);
                    this.reset_studio_form_scroll();
                    this.update_connection_form_state(cx, |state| {
                        if let Some(form) = state.form.as_mut() {
                            form.active_drawer = Some(target);
                            form.ssh_algorithm_menu = None;
                            form.field_focused = false;
                            clear_connection_selection(form);
                        }
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    pub(super) fn render_connection_switch_row(
        &self,
        key: &'static str,
        id: impl Into<gpui::ElementId>,
        label: String,
        checked: bool,
        disabled: bool,
        toggle: impl Fn(&mut NewConnectionForm) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_connection_switch_row_content(
            key, id, label, None, checked, disabled, toggle, cx,
        )
    }

    pub(super) fn render_connection_switch_row_with_help(
        &self,
        key: &'static str,
        trigger_id: &'static str,
        tooltip_id: &'static str,
        label_key: &'static str,
        hint_key: &'static str,
        checked: bool,
        disabled: bool,
        toggle: impl Fn(&mut NewConnectionForm) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let help = self.render_connection_help_icon(trigger_id, tooltip_id, hint_key, cx);
        self.render_connection_switch_row_content(
            key,
            format!("switch-{trigger_id}"),
            self.i18n.t(label_key),
            Some(help),
            checked,
            disabled,
            toggle,
            cx,
        )
    }

    pub(super) fn render_connection_switch_row_with_warning(
        &self,
        key: &'static str,
        trigger_id: &'static str,
        tooltip_id: &'static str,
        label_key: &'static str,
        hint_key: &'static str,
        checked: bool,
        disabled: bool,
        toggle: impl Fn(&mut NewConnectionForm) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let warning = self.render_connection_help_icon_with_icon(
            trigger_id,
            tooltip_id,
            hint_key,
            LucideIcon::AlertCircle,
            cx,
        );
        self.render_connection_switch_row_content(
            key,
            format!("switch-{trigger_id}"),
            self.i18n.t(label_key),
            Some(warning),
            checked,
            disabled,
            toggle,
            cx,
        )
    }

    fn render_connection_switch_row_content(
        &self,
        key: &'static str,
        id: impl Into<gpui::ElementId>,
        label: String,
        help_icon: Option<AnyElement>,
        checked: bool,
        disabled: bool,
        toggle: impl Fn(&mut NewConnectionForm) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let mixed = self.mixed(key, cx);
        let row_id = id.into();
        let switch_id = SharedString::from(format!("track-{row_id:?}"));
        let row = div()
            .id(row_id)
            .w_full()
            .min_h(px(34.0))
            .py(px(4.0))
            .px(px(2.0))
            .rounded(px(self.tokens.radii.sm))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .cursor(if disabled {
                CursorStyle::Arrow
            } else {
                CursorStyle::PointingHand
            })
            .when(!disabled, |row| {
                row.hover(|el| el.bg(rgba((theme.bg_hover << 8) | 0x45)))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .text_color(rgb(if disabled {
                                theme.text_muted
                            } else {
                                theme.text
                            }))
                            .child(label),
                    )
                    .when_some(help_icon, |row, icon| row.child(icon)),
            )
            .children(self.batch_reset(key, false, cx))
            .child(if mixed {
                oxideterm_gpui_ui::checkbox_with_state(
                    &self.tokens,
                    switch_id,
                    String::new(),
                    oxideterm_gpui_ui::CheckboxState::Indeterminate,
                    oxideterm_gpui_ui::CheckboxOptions {
                        disabled,
                        ..Default::default()
                    },
                )
                .into_any_element()
            } else {
                switch_with(
                    &self.tokens,
                    switch_id,
                    "",
                    checked,
                    SwitchOptions::default().disabled(disabled),
                )
                .into_any_element()
            });

        if disabled {
            row.into_any_element()
        } else {
            row.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.update_connection_form_state(cx, |state| {
                        if let Some(form) = state.form.as_mut() {
                            form.assign(key);
                            if !mixed || !checked {
                                toggle(form);
                            }
                        }
                    });
                    this.close_new_connection_select(cx);
                    cx.notify();
                }),
            )
            .into_any_element()
        }
    }

    pub(super) fn render_connection_checkbox(
        &self,
        id: impl Into<gpui::ElementId>,
        label: String,
        checked: bool,
        toggle: impl Fn(&mut NewConnectionForm) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        checkbox(&self.tokens, id, label, checked)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.update_connection_form_state(cx, |state| {
                        if let Some(form) = state.form.as_mut() {
                            toggle(form);
                        }
                    });
                    this.close_new_connection_select(cx);
                    cx.notify();
                }),
            )
            .into_any_element()
    }

    pub(super) fn render_connection_button(
        &self,
        label: String,
        primary: bool,
        action: ConnectionButtonAction,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // NewConnectionModal footer uses shadcn Button variants. Route native
        // footer buttons through the shared toolbar primitive while keeping the
        // existing form action dispatch unchanged.
        self.workspace_toolbar_action_button(
            label,
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: if primary {
                        ButtonVariant::Default
                    } else {
                        ButtonVariant::Secondary
                    },
                    disabled,
                    ..ButtonOptions::default()
                },
                ..ToolbarButtonOptions::default()
            },
            cx.listener(move |this, _event, window, cx| match action {
                ConnectionButtonAction::Cancel => {
                    this.close_new_connection_form(window, cx);
                }
                ConnectionButtonAction::Test => {
                    let standalone_sftp =
                        this.connection_form_state(cx)
                            .form
                            .as_ref()
                            .is_some_and(|form| {
                                form.transport == NewConnectionTransport::StandaloneSftp
                            });
                    this.start_new_connection_flow(standalone_sftp, window, cx);
                }
                ConnectionButtonAction::Connect => {
                    this.submit_new_connection_form_with_action(
                        NewConnectionSubmitAction::Connect,
                        window,
                        cx,
                    );
                }
                ConnectionButtonAction::Save => {
                    this.submit_new_connection_form_with_action(
                        NewConnectionSubmitAction::Save,
                        window,
                        cx,
                    );
                }
                ConnectionButtonAction::SaveAndConnect => {
                    this.submit_new_connection_form_with_action(
                        NewConnectionSubmitAction::SaveAndConnect,
                        window,
                        cx,
                    );
                }
            }),
        )
        .into_any_element()
    }

    /// Split primary action button (`Save & Connect | ▾`) that keeps one-off
    /// `Connect` reachable without crowding the footer with four equal buttons.
    pub(super) fn render_split_primary_action_button(
        &self,
        primary_label: String,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let height = self.tokens.metrics.ui_control_height;
        let bg = if disabled {
            rgba((theme.accent << 8) | 0x66)
        } else {
            rgb(theme.accent)
        };
        let fg = rgb(theme.accent_text);
        let divider_color = rgba((theme.accent_text << 8) | 0x38);
        let hover_overlay = rgba((theme.accent_text << 8) | 0x16);

        let group = div()
            .h(px(height))
            .rounded(px(self.tokens.radii.md))
            .bg(bg)
            .overflow_hidden()
            .when(self.tokens.radii.md > 0.0, |el| el.clip_rounded())
            .flex()
            .flex_row()
            .items_center()
            .when(disabled, |el| el.opacity(0.65))
            .child(
                div()
                    .id("connection-primary-save-and-connect")
                    .h_full()
                    .px(px(14.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(fg)
                    .whitespace_nowrap()
                    .when(!disabled, |el| {
                        el.cursor_pointer().hover(|h| h.bg(hover_overlay))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, window, cx| {
                            if disabled {
                                return;
                            }
                            this.close_new_connection_select(cx);
                            this.submit_new_connection_form_with_action(
                                NewConnectionSubmitAction::SaveAndConnect,
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    )
                    .child(primary_label),
            )
            .child(div().w(px(1.0)).h(px(16.0)).bg(divider_color))
            .child(
                div()
                    .id("connection-primary-action-menu")
                    .debug_selector(|| "connection-primary-action-menu".to_string())
                    .h_full()
                    .w(px(28.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(!disabled, |el| {
                        el.cursor_pointer().hover(|h| h.bg(hover_overlay))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, window, cx| {
                            if disabled {
                                return;
                            }
                            this.update_connection_form_state(cx, |state| {
                                if let Some(form) = state.form.as_mut() {
                                    form.field_focused = false;
                                    form.selected_field = None;
                                }
                            });
                            this.request(FormAction::ClearComposition, None, cx);
                            this.open_new_connection_select_from_pointer(
                                NewConnectionSelect::PrimaryActionMenu,
                                cx,
                            );
                            this.request(FormAction::FocusForm, Some(window), cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(Self::render_lucide_icon(LucideIcon::ChevronDown, 13.0, fg)),
            );

        self.track_new_connection_select_anchor(NewConnectionSelect::PrimaryActionMenu, group, cx)
    }
}

pub(super) fn serial_port_display_label(port: &crate::form_model::SerialPortInfo) -> String {
    if port.display_name.trim().is_empty() {
        port.port_path.clone()
    } else {
        port.display_name.clone()
    }
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn secret_field_render_values_borrow_entity_owned_allocations() {
        let mut form = NewConnectionForm::default();
        form.password = "primary-password".to_string();
        form.passphrase = "primary-passphrase".to_string();
        form.upstream_proxy_password = "proxy-password".to_string();
        let mut jump_form = NewConnectionProxyHop::new();
        jump_form.password = "jump-password".to_string();
        jump_form.passphrase = "jump-passphrase".to_string();
        form.jump_server_form = Some(jump_form);

        let password_pointer = form.password.as_ptr();
        let passphrase_pointer = form.passphrase.as_ptr();
        let proxy_password_pointer = form.upstream_proxy_password.as_ptr();
        let jump_password_pointer = form
            .jump_server_form
            .as_ref()
            .expect("jump form should exist")
            .password
            .as_ptr();
        let jump_passphrase_pointer = form
            .jump_server_form
            .as_ref()
            .expect("jump form should exist")
            .passphrase
            .as_ptr();

        assert_eq!(
            connection_secret_field_value(&form, NewConnectionField::Password)
                .expect("password should be rendered")
                .as_ptr(),
            password_pointer,
        );
        assert_eq!(
            connection_secret_field_value(&form, NewConnectionField::Passphrase)
                .expect("passphrase should be rendered")
                .as_ptr(),
            passphrase_pointer,
        );
        assert_eq!(
            connection_secret_field_value(&form, NewConnectionField::UpstreamProxyPassword)
                .expect("proxy password should be rendered")
                .as_ptr(),
            proxy_password_pointer,
        );
        assert_eq!(
            connection_secret_field_value(&form, NewConnectionField::JumpPassword)
                .expect("jump password should be rendered")
                .as_ptr(),
            jump_password_pointer,
        );
        assert_eq!(
            connection_secret_field_value(&form, NewConnectionField::JumpPassphrase)
                .expect("jump passphrase should be rendered")
                .as_ptr(),
            jump_passphrase_pointer,
        );
    }
}
