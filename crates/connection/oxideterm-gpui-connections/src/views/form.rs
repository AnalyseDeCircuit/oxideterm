#[cfg(not(target_family = "wasm"))]
use super::ConnectionsViewBindings;
use super::algorithms::{FormAlgorithmCapabilities, SshAlgorithmEditor};
use crate::form_state::restore_saved_password_placeholder_if_empty;
use crate::icons::{
    DISTRO_ICONS, SERVICE_ICONS, SESSION_ICON_CHOICES, SessionIcon, is_dark_surface,
    readable_unlit_icon_color, session_icon_from_id,
};
use gpui::{
    AnchoredPositionMode, AnyElement, App, ClipboardItem, Context, Corner, Div, Entity,
    KeyDownEvent, MouseButton, MouseMoveEvent, ParentElement, Render, Rgba, ScrollHandle,
    SharedString, Styled, Subscription, Window, anchored, deferred, div, point, prelude::*, px,
    rgb, rgba,
};
use zeroize::Zeroize;

use crate::{
    ConnectionFormState,
    form_state::{
        CONNECTION_NOTES_LINE_HEIGHT, CONNECTION_NOTES_MIN_HEIGHT,
        CONNECTION_NOTES_VERTICAL_PADDING, ConnectionRouteTarget, NewConnectionField,
        NewConnectionForm, NewConnectionFormMode, NewConnectionProxyHop, NewConnectionSelect,
        NewConnectionSubmitAction, NewConnectionTransport, NewConnectionUpstreamProxyAuth,
        NewConnectionUpstreamProxyPolicy, RemoteDesktopSessionFeature, RemoteDesktopVncPreference,
        SSH_DEFAULT_PORT_TEXT, SavedConnectionPromptAction, SshAuthFamily, SshAuthTab,
        SshKeyAuthSource, TELNET_DEFAULT_PORT_TEXT, apply_remote_desktop_vnc_preference,
        apply_transport_default_port, apply_transport_default_username, auth_family_from_tab,
        auth_tab_from_key_source, backspace_current_connection_field, clear_connection_selection,
        clear_current_connection_field, connection_field_is_selected,
        connection_icon_field_visible, connection_secret_field_visible, current_connection_field,
        default_auth_tab_for_family, insert_text_into_current_connection_field,
        key_source_from_tab, new_connection_form_mode, next_connection_field,
        next_jump_connection_field, next_standalone_sftp_field, remote_desktop_feature_selected,
        remote_desktop_feature_supported, remote_desktop_vnc_preference_selected,
        select_current_connection_field, text_from_keystroke,
        toggle_connection_secret_field_visibility, toggle_remote_desktop_feature,
    },
};

use super::{
    ConnectionImeFrame, ConnectionsEnvironment, ConnectionsInput, FormAction, FormDispatch,
    form_text_input,
};
#[cfg(not(target_family = "wasm"))]
use crate::entity::ConnectionFlowEntity;
use crate::form_model::{
    ConnectionTerminalBackspaceSequence, ConnectionTerminalDeleteSequence,
    ConnectionTerminalEmulationMode, ConnectionTerminalEncoding, ConnectionX11ForwardingMode,
    DEFAULT_TERMINAL_TYPE, MoshIpFamily, MoshPredictionMode, SavedUpstreamProxyProtocol,
    StandaloneSftpTransferMode, TERMINAL_TYPE_PRESETS, is_valid_terminal_type,
};
#[cfg(not(target_family = "wasm"))]
use crate::form_state::ContainerFormLaunchMode;
use oxideterm_gpui_settings_view::{
    components::ssh_auth::{ssh_agent_status, ssh_two_factor_hints},
    terminal_backspace_sequence_label, terminal_delete_sequence_label, terminal_encoding_label,
};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_gpui_ui::select::BrowserFocusOrigin;
use oxideterm_gpui_ui::{
    ButtonTone, SwitchOptions, TextInputView, button,
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
        ToolbarButtonOptions,
    },
    checkbox, form_field,
    modal::{dismissible_dialog_backdrop, popover_backdrop},
    modal_container, modal_footer, segmented_tab,
    select::{
        SelectAnchorId, select_option, select_option_action, select_overlay_popup_with_max_height,
    },
    switch_with,
    text_input::{
        TextInputContentAlign, text_caret, text_input_value_segments,
        text_input_value_segments_with_marked_range, text_input_with_viewport_and_content_align,
    },
};
#[cfg(not(target_family = "wasm"))]
use oxideterm_gpui_ui::{
    CheckboxOptions,
    button::{ActionChipOptions, ActionChipTextTone, action_chip, action_chip_foreground},
    checkbox_with,
    select::select_option_element,
};
use oxideterm_remote_desktop::{
    RemoteDesktopVncCompression, RemoteDesktopVncImageQuality, RemoteDesktopVncSecurityPolicy,
    RemoteDesktopVncSessionMode,
};
use oxideterm_settings_model::{settings_multiline_line_ranges, settings_multiline_line_selection};
// Keep the modal, proxy-chain, and field-control implementations in explicit
// submodules so their dependencies and visibility remain locally auditable.
#[cfg(not(target_family = "wasm"))]
mod ble_fields;
#[cfg(target_family = "wasm")]
mod ble_portable;
#[cfg(not(target_family = "wasm"))]
mod desktop;
mod owner;
pub(super) use owner::FormOwner;
mod batch;
mod composer;
mod field_controls;
mod form_modal;
mod ftp;
mod login;
mod plugin;
mod proxy_chain_view;
mod standalone_sftp_modal;
mod tunnel;
pub use tunnel::{TunnelFormEnvironment, TunnelKind};

use field_controls::{AuthSelectorContext, serial_port_display_label};

const TAURI_EDIT_COLOR_FALLBACK: u32 = 0x22d3ee;
const TAURI_EDIT_COLOR_FALLBACK_TEXT: &str = "#22d3ee";
const TAURI_PROMPT_FEEDBACK_ALPHA: u32 = 0x1a;
const TAURI_PROMPT_FEEDBACK_BORDER_ALPHA: u32 = 0x80;
const SECRET_VISIBILITY_BUTTON_SIZE: f32 = 26.0;
const SECRET_VISIBILITY_BUTTON_OFFSET: f32 = 3.0;
const SECRET_VISIBILITY_ICON_SIZE: f32 = 16.0;
const JUMP_STUDIO_MODAL_WIDTH: f32 = 560.0;
const JUMP_STUDIO_MAX_HEIGHT: f32 = 620.0;
const PROXY_CHAIN_LIST_MAX_HEIGHT: f32 = 260.0;
pub const NEW_CONNECTION_TYPE_SIDEBAR_WIDTH: f32 = 160.0;
const CONNECTION_ICON_COLOR_CONTROL_MIN_WIDTH: f32 = 220.0;

// Persistence enums stay independent from the settings crate while sharing user-facing labels.
fn connection_terminal_encoding_label(encoding: ConnectionTerminalEncoding) -> &'static str {
    match encoding {
        ConnectionTerminalEncoding::Utf8 => "UTF-8",
        ConnectionTerminalEncoding::Gbk => "GBK",
        ConnectionTerminalEncoding::Gb18030 => "GB18030",
        ConnectionTerminalEncoding::Big5 => "Big5",
        ConnectionTerminalEncoding::ShiftJis => "Shift_JIS",
        ConnectionTerminalEncoding::EucJp => "EUC-JP",
        ConnectionTerminalEncoding::EucKr => "EUC-KR",
        ConnectionTerminalEncoding::Windows1252 => "Windows-1252",
    }
}

fn connection_terminal_backspace_sequence_label(
    sequence: ConnectionTerminalBackspaceSequence,
) -> &'static str {
    match sequence {
        ConnectionTerminalBackspaceSequence::Delete => "DEL (0x7F)",
        ConnectionTerminalBackspaceSequence::ControlH => "Ctrl+H (0x08)",
    }
}

fn connection_terminal_delete_sequence_label(
    sequence: ConnectionTerminalDeleteSequence,
) -> &'static str {
    match sequence {
        ConnectionTerminalDeleteSequence::Csi3Tilde => "CSI 3~",
        ConnectionTerminalDeleteSequence::Delete => "DEL (0x7F)",
        ConnectionTerminalDeleteSequence::ControlH => "Ctrl+H (0x08)",
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ConnectionButtonAction {
    Cancel,
    Test,
    Connect,
    Save,
    SaveAndConnect,
}

use crate::form_model::{ConnectionInfo, ManagedSshKeyInfo};
use crate::form_model::{NodeId, ShellInfo};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use std::{cell::RefCell, collections::HashMap, rc::Rc};

#[derive(Clone)]
pub struct FormPluginType {
    pub id: String,
    pub title: String,
    pub icon: String,
    pub category: Option<String>,
}

impl FormPluginType {
    pub fn is_database(&self) -> bool {
        self.category
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case("database"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginFormEnvironment {
    pub plugin_id: String,
    pub type_id: String,
    pub title: String,
    pub subtitle: String,
    pub batch_count: Option<usize>,
    pub dirty: bool,
    pub failed_target: Option<String>,
    pub editing: bool,
    pub available: bool,
    pub error: bool,
}

#[derive(Clone)]
pub struct FormCredentialOption {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy)]
pub struct BrowserConnectionCapabilities {
    pub simulated_profiles: bool,
    pub bluetooth: bool,
}

impl BrowserConnectionCapabilities {
    pub fn supports(self, transport: NewConnectionTransport) -> bool {
        match transport {
            NewConnectionTransport::Ssh | NewConnectionTransport::StandaloneSftp => {
                self.simulated_profiles
            }
            NewConnectionTransport::Ble => self.bluetooth,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RemoteDesktopPluginStatus {
    #[default]
    NotInstalled,
    Disabled,
    Unavailable,
    Ready,
}

#[derive(Clone, Default)]
pub struct ConnectionFormEnvironment {
    pub global_upstream_proxy_configured: bool,
    pub browser: Option<BrowserConnectionCapabilities>,
    pub connections: Rc<[ConnectionInfo]>,
    pub groups: Vec<String>,
    pub login_credentials: Vec<FormCredentialOption>,
    pub totp: Vec<FormCredentialOption>,
    pub keys: Vec<ManagedSshKeyInfo>,
    pub node_titles: HashMap<NodeId, String>,
    pub tunnel: Option<TunnelFormEnvironment>,
    pub plugin_form: Option<PluginFormEnvironment>,
    pub terminal: oxideterm_settings::TerminalSettings,
    pub ui_font: String,
    pub default_shell_id: Option<String>,
    pub local_shells: Vec<ShellInfo>,
    pub plugin_types: Vec<(String, FormPluginType)>,
    pub installed_plugins: std::collections::HashSet<String>,
    pub mosh_available: bool,
    pub et_available: bool,
    pub x11_vcxsrv_available: bool,
    pub rdp_plugin_status: RemoteDesktopPluginStatus,
    pub vnc_plugin_status: RemoteDesktopPluginStatus,
    pub spice_plugin_status: RemoteDesktopPluginStatus,
    pub rdp_capabilities: Option<oxideterm_remote_desktop::RemoteDesktopProviderCapabilities>,
    pub vnc_capabilities: Option<oxideterm_remote_desktop::RemoteDesktopProviderCapabilities>,
    pub spice_capabilities: Option<oxideterm_remote_desktop::RemoteDesktopProviderCapabilities>,
    pub panel_glass: bool,
}

impl ConnectionFormEnvironment {
    pub fn remote_desktop_capabilities(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    ) -> oxideterm_remote_desktop::RemoteDesktopProviderCapabilities {
        // Installed plugin capabilities take precedence over builtin fallback defaults
        // so features added by helper plugins (such as hardware video decode) are reflected.
        let installed = match protocol {
            oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp => self.rdp_capabilities.as_ref(),
            oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc => self.vnc_capabilities.as_ref(),
            oxideterm_remote_desktop::RemoteDesktopProtocol::Spice => {
                self.spice_capabilities.as_ref()
            }
        };
        installed
            .cloned()
            .or_else(|| {
                oxideterm_remote_desktop::builtin_provider_manifest(protocol)
                    .map(|provider| provider.capabilities)
            })
            .unwrap_or_default()
    }
    #[cfg(not(target_family = "wasm"))]
    pub fn from_store(
        store: &oxideterm_connections::ConnectionStore,
        settings: &oxideterm_settings::PersistedSettings,
    ) -> Self {
        Self::with_connections(store, settings, store.connection_infos().into())
    }

    #[cfg(not(target_family = "wasm"))]
    pub(super) fn with_connections(
        store: &oxideterm_connections::ConnectionStore,
        settings: &oxideterm_settings::PersistedSettings,
        connections: Rc<[ConnectionInfo]>,
    ) -> Self {
        Self {
            connections,
            global_upstream_proxy_configured: settings.network.upstream_proxy.is_some(),
            groups: store.groups().to_vec(),
            login_credentials: store
                .ssh_login_credentials()
                .iter()
                .map(|credential| FormCredentialOption {
                    id: credential.id.clone(),
                    name: credential.name.clone(),
                })
                .collect(),
            totp: store
                .totp_credentials()
                .iter()
                .map(|entry| FormCredentialOption {
                    id: entry.id.clone(),
                    name: entry.name.clone(),
                })
                .collect(),
            keys: store.managed_ssh_keys(),
            terminal: settings.terminal.clone(),
            ui_font: settings.appearance.ui_font_family.clone(),
            default_shell_id: settings.local_terminal.default_shell_id.clone(),
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum FormMount {
    Body,
    Overlays,
}

pub(super) struct ConnectionFormView {
    mount: FormMount,
    capabilities: Rc<FormAlgorithmCapabilities>,
    flow: FormOwner,
    _flow_changed: Subscription,
    tokens: ThemeTokens,
    i18n: I18n,
    theme: super::ConnectionsEnvironmentSource,
    environment_source: Rc<dyn Fn(&App) -> Option<Rc<ConnectionFormEnvironment>>>,
    environment: Rc<ConnectionFormEnvironment>,
    #[cfg(not(target_family = "wasm"))]
    runtime: Option<tokio::runtime::Handle>,
    ime: super::ConnectionImeSource,
    dispatch: FormDispatch,
    plugin_form_body: Rc<dyn Fn(&mut App) -> Option<AnyElement>>,
    selectable_text: Rc<dyn Fn(&str, (&str, &str), String, u32, &mut App) -> AnyElement>,
    pick_path: Rc<dyn Fn(NewConnectionField, &I18n, &mut App)>,
    serial_ports: std::sync::Arc<
        dyn Fn() -> Result<Vec<crate::form_model::SerialPortInfo>, String> + Send + Sync,
    >,
    scroll_handles: RefCell<HashMap<String, ScrollHandle>>,
    user_motion: oxideterm_gpui_ui::motion::UserSegmentedControlMotionState,
    #[cfg(not(target_family = "wasm"))]
    pub(super) quick_key_gen_target: Option<NewConnectionSelect>,
    #[cfg(not(target_family = "wasm"))]
    pub(super) quick_key_gen_algorithm: oxideterm_connections::SshKeyGenerationAlgorithm,
    #[cfg(not(target_family = "wasm"))]
    pub(super) quick_key_gen_pending: bool,
}

impl ConnectionFormView {
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn new(
        flow: Entity<ConnectionFlowEntity>,
        bindings: &ConnectionsViewBindings,
        theme: &ConnectionsEnvironment,
        runtime: tokio::runtime::Handle,
        mount: FormMount,
        cx: &mut Context<Self>,
    ) -> Self {
        let flow_changed = cx.observe(&flow, |_, _, cx| cx.notify());
        Self {
            mount,
            capabilities: Rc::new(FormAlgorithmCapabilities::desktop()),
            pick_path: Rc::new({
                let flow = flow.clone();
                move |field, i18n, cx| desktop::pick_path(&flow, field, i18n, cx)
            }),
            serial_ports: std::sync::Arc::new(desktop::serial_ports),
            flow: FormOwner::Desktop(flow),
            _flow_changed: flow_changed,
            tokens: theme.tokens,
            i18n: theme.i18n.clone(),
            theme: bindings.environment.clone(),
            environment_source: {
                let source = bindings.form_environment.clone();
                Rc::new(move |cx| source(cx).map(Rc::new))
            },
            environment: Default::default(),
            runtime: Some(runtime),
            ime: bindings.ime.clone(),
            dispatch: super::desktop::form_dispatch(&bindings.dispatch),
            plugin_form_body: bindings.plugin_form_body.clone(),
            selectable_text: bindings.form_selectable_text.clone(),
            scroll_handles: RefCell::new(HashMap::new()),
            user_motion: Default::default(),
            #[cfg(not(target_family = "wasm"))]
            quick_key_gen_target: None,
            #[cfg(not(target_family = "wasm"))]
            quick_key_gen_algorithm: oxideterm_connections::SshKeyGenerationAlgorithm::Ed25519,
            #[cfg(not(target_family = "wasm"))]
            quick_key_gen_pending: false,
        }
    }

    pub(super) fn portable(
        state: Entity<ConnectionFormState>,
        anchors: crate::form_entity::ConnectionSelectAnchorStore,
        mount: FormMount,
        theme: ConnectionsEnvironment,
        theme_source: super::ConnectionsEnvironmentSource,
        environment: Rc<RefCell<Rc<ConnectionFormEnvironment>>>,
        capabilities: Rc<FormAlgorithmCapabilities>,
        serial_ports: Vec<crate::form_model::SerialPortInfo>,
        ime: super::ConnectionImeSource,
        dispatch: FormDispatch,
        picker: Rc<dyn Fn(NewConnectionField, &I18n, &mut App)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let changed = cx.observe(&state, |_, _, cx| cx.notify());
        let tokens = theme.tokens;
        let i18n = theme.i18n;
        Self {
            mount,
            flow: FormOwner::Portable(state, anchors),
            _flow_changed: changed,
            tokens,
            i18n,
            capabilities,
            theme: theme_source,
            environment_source: Rc::new(move |_| Some(environment.borrow().clone())),
            environment: Default::default(),
            #[cfg(not(target_family = "wasm"))]
            runtime: None,
            ime,
            dispatch,
            plugin_form_body: Rc::new(|_| None),
            pick_path: picker,
            serial_ports: std::sync::Arc::new(move || Ok(serial_ports.clone())),
            selectable_text: Rc::new(|_, _, text, color, _| {
                div().text_color(rgb(color)).child(text).into_any_element()
            }),
            scroll_handles: Default::default(),
            user_motion: Default::default(),
            #[cfg(not(target_family = "wasm"))]
            quick_key_gen_target: None,
            #[cfg(not(target_family = "wasm"))]
            quick_key_gen_algorithm: oxideterm_connections::SshKeyGenerationAlgorithm::Ed25519,
            #[cfg(not(target_family = "wasm"))]
            quick_key_gen_pending: false,
        }
    }

    fn request(&self, request: FormAction, window: Option<&mut Window>, cx: &mut App) {
        (self.dispatch)(request, window, cx);
    }

    fn connection_form_state<'a>(&self, cx: &'a App) -> &'a ConnectionFormState {
        self.flow.state(cx)
    }

    fn update_connection_form_state<R>(
        &self,
        cx: &mut App,
        update: impl FnOnce(&mut ConnectionFormState) -> R,
    ) -> R {
        self.flow.update(cx, update)
    }

    pub(super) fn selectable_text_scroll_handle(&self, key: impl Into<String>) -> ScrollHandle {
        self.scroll_handles
            .borrow_mut()
            .entry(key.into())
            .or_default()
            .clone()
    }

    fn frame(&self, target: ConnectionsInput, cx: &App) -> Option<ConnectionImeFrame> {
        (self.ime)(target, cx)
    }

    fn render_selectable_text_scoped(
        &self,
        scope: &str,
        key: (&str, &str),
        value: String,
        color: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        (self.selectable_text)(scope, key, value, color, cx)
    }

    fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        gpui::svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    fn render_animated_chevron(
        &self,
        id: impl Into<gpui::ElementId>,
        expanded: bool,
        size: f32,
        color: Rgba,
    ) -> AnyElement {
        oxideterm_gpui_ui::motion::animated_chevron(
            &self.tokens,
            id,
            gpui::svg()
                .path(LucideIcon::ChevronRight.path())
                .size(px(size))
                .text_color(color),
            expanded,
        )
    }

    fn render_loading_icon(
        &self,
        id: impl Into<gpui::ElementId>,
        size: f32,
        color: Rgba,
    ) -> AnyElement {
        oxideterm_gpui_ui::motion::animated_spinner(
            &self.tokens,
            id,
            gpui::svg()
                .path(LucideIcon::LoaderCircle.path())
                .size(px(size))
                .text_color(color),
        )
    }

    fn workspace_toolbar_action_button(
        &self,
        label: String,
        icon: Option<AnyElement>,
        options: ToolbarButtonOptions,
        listener: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        oxideterm_gpui_ui::button::toolbar_action_button(
            &self.tokens,
            label,
            icon,
            options,
            listener,
        )
    }

    fn workspace_icon_action_button(
        &self,
        icon: LucideIcon,
        size: f32,
        color: Rgba,
        options: IconButtonOptions,
        listener: impl Fn(&mut Self, &gpui::MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let actionable = !(options.disabled || options.loading);
        oxideterm_gpui_ui::button::icon_button(
            &self.tokens,
            Self::render_lucide_icon(icon, size, color),
            options,
        )
        .when(actionable, |button| {
            button.on_mouse_down(MouseButton::Left, cx.listener(listener))
        })
        .when(!actionable, |button| {
            button.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
    }

    fn plugin_requirement_message(&self, id: &str, name: &str, _cx: &App) -> String {
        self.i18n
            .t(if self.environment.installed_plugins.contains(id) {
                "plugin.enable_required"
            } else {
                "plugin.install_required"
            })
            .replace("{{name}}", name)
    }

    fn algorithms(&self) -> SshAlgorithmEditor<'_> {
        SshAlgorithmEditor::new(
            self.flow.clone(),
            self.capabilities.clone(),
            &self.tokens,
            &self.i18n,
            self.dispatch.clone(),
        )
    }
    fn render_ssh_algorithms_page(&self, cx: &App) -> AnyElement {
        self.algorithms().render_ssh_algorithms_page(cx)
    }
}

impl Render for ConnectionFormView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.flow.state(cx).form.is_none() {
            return div().into_any_element();
        }
        let Some(theme) = (self.theme)(cx) else {
            return div().into_any_element();
        };
        let Some(environment) = (self.environment_source)(cx) else {
            return div().into_any_element();
        };
        self.tokens = theme.tokens;
        self.i18n = theme.i18n;
        self.environment = environment;
        match self.mount {
            FormMount::Body => div()
                .absolute()
                .inset_0()
                .child(self.render_studio_overlay(window, cx))
                .into_any_element(),
            FormMount::Overlays => {
                let jump_open = self
                    .connection_form_state(cx)
                    .form
                    .as_ref()
                    .is_some_and(|form| form.jump_server_form.is_some());
                let jump = jump_open.then(|| self.render_add_jump_server_modal(window, cx));
                div()
                    .absolute()
                    .inset_0()
                    .children(jump)
                    .children(self.render_composer_overlays(window, cx))
                    .children(self.render_new_connection_select_overlay(window, cx))
                    .children(self.algorithms().render_ssh_algorithm_context_menu(cx))
                    .into_any_element()
            }
        }
    }
}
const NEW_CONNECTION_AUTH_SELECTOR_ID: &str = "new-connection-auth-selector";
const EDIT_CONNECTION_AUTH_SELECTOR_ID: &str = "edit-connection-auth-selector";
const PROMPT_CONNECTION_AUTH_SELECTOR_ID: &str = "prompt-connection-auth-selector";
const DRILL_DOWN_AUTH_SELECTOR_ID: &str = "drill-down-auth-selector";
const JUMP_CONNECTION_AUTH_SELECTOR_ID: &str = "jump-connection-auth-selector";

impl ConnectionFormView {
    // Keep the backdrop and both springs mounted across every built-in protocol.
    // Replacing a draft must not restart the window-wide fade.
    fn render_studio_overlay(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let dialog = if self.environment.tunnel.is_some() {
            self.render_ssh_tunnel_form(window, cx)
        } else if self.environment.plugin_form.is_some() {
            self.render_plugin_connection_modal(window, cx)
        } else {
            self.render_new_connection_modal(window, cx)
        };
        let Some(dialog) = dialog else {
            return div().into_any_element();
        };
        let form_visible = self.connection_form_state(cx).presence.phase()
            == oxideterm_gpui_ui::motion::ExitPhase::Visible;
        oxideterm_gpui_ui::modal::staged_overlay_root()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.environment.tunnel.is_some() {
                        this.request(FormAction::CloseTunnel, Some(window), cx);
                    } else if this.environment.plugin_form.is_some() {
                        this.request(FormAction::ClosePluginForm, Some(window), cx);
                    } else {
                        this.close_new_connection_form(window, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .child(oxideterm_gpui_ui::modal::staged_overlay_scrim(
                &self.tokens,
                "new-connection-form-scrim",
                oxideterm_gpui_ui::modal::TauriBackdropRole::Dialog,
                true,
            ))
            .child(oxideterm_gpui_ui::motion::form_transition(
                &self.tokens,
                "new-connection-form-enter",
                dialog,
                form_visible,
            ))
            .when(!form_visible, |backdrop| {
                // The exiting payload remains mounted only for painting; this top
                // event shield prevents stale form actions during delayed cleanup.
                backdrop.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .occlude()
                        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                            cx.stop_propagation();
                        })
                        .on_scroll(|_event, _window, cx| cx.stop_propagation()),
                )
            })
            .into_any_element()
    }

    fn studio_dialog(&self, width: f32, height: Option<f32>, max_height: f32) -> Div {
        let theme = self.tokens.ui;
        let light = theme.is_light();
        let modal_shadows = vec![
            gpui::BoxShadow {
                color: rgba(if light { 0x00000018 } else { 0x00000066 }).into(),
                offset: point(px(0.0), px(20.0)),
                blur_radius: px(44.0),
                spread_radius: px(-8.0),
                inset: false,
            },
            gpui::BoxShadow {
                color: rgba(if light { 0x0000000c } else { 0x00000038 }).into(),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(12.0),
                spread_radius: px(-2.0),
                inset: false,
            },
        ];
        // An opaque surface keeps workspace text from bleeding through long forms.
        modal_container(&self.tokens)
            .bg(rgb(theme.bg_elevated))
            .shadow(modal_shadows)
            .overflow_hidden()
            .w(px(width))
            .when_some(height, |container, h| container.h(px(h)))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    }

    fn close_new_connection_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.request(FormAction::CloseForm, Some(window), cx);
    }

    fn show_active_input_caret(&self, cx: &mut Context<Self>) {
        self.request(FormAction::ShowCaret, None, cx);
    }

    fn submit_new_connection_form_with_action(
        &self,
        action: NewConnectionSubmitAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request(FormAction::SubmitForm(action), Some(window), cx);
    }

    fn start_new_connection_flow(
        &self,
        standalone_sftp: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.request(FormAction::TestForm { standalone_sftp }, Some(window), cx);
    }

    fn ensure_kerberos_credentials_availability(&self, _cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        if let (FormOwner::Desktop(flow), Some(runtime)) = (&self.flow, &self.runtime) {
            flow.update(_cx, |flow, cx| {
                flow.ensure_kerberos_credentials_availability(runtime.clone(), cx)
            });
        }
    }

    fn ensure_macos_xquartz_status(&self, _force: bool, _cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        if let (FormOwner::Desktop(flow), Some(runtime)) = (&self.flow, &self.runtime) {
            flow.update(_cx, |flow, cx| {
                flow.ensure_macos_xquartz_status(runtime.clone(), _force, cx)
            });
        }
    }

    fn ensure_windows_x11_status(&self, _force: bool, _cx: &mut Context<Self>) {
        #[cfg(not(target_family = "wasm"))]
        if let (FormOwner::Desktop(flow), Some(runtime)) = (&self.flow, &self.runtime) {
            let plugin_installed = self
                .environment
                .installed_plugins
                .contains("com.oxideterm.x11.vcxsrv");
            let plugin_approved = self.environment.x11_vcxsrv_available;
            flow.update(_cx, |flow, cx| {
                flow.ensure_windows_x11_status(
                    runtime.clone(),
                    plugin_installed,
                    plugin_approved,
                    _force,
                    cx,
                )
            });
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn copy_macos_xquartz_brew_command(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(
            crate::form_model::XQUARTZ_HOMEBREW_COMMAND.to_string(),
        ));
        let instance_id = self.update_connection_form_state(cx, |state| {
            state.form.as_mut().map(|form| {
                form.macos_xquartz_brew_copied = true;
                form.ble.instance_id
            })
        });
        cx.notify();
        let Some(instance_id) = instance_id else {
            return;
        };
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(2))
                .await;
            let _ = this.update(cx, |this, cx| {
                let cleared = this.update_connection_form_state(cx, |state| {
                    if let Some(form) = state.form.as_mut()
                        && form.ble.instance_id == instance_id
                        && form.macos_xquartz_brew_copied
                    {
                        form.macos_xquartz_brew_copied = false;
                        return true;
                    }
                    false
                });
                if cleared {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn queue_workspace_tooltip(
        &self,
        id: &str,
        label: String,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        self.request(
            FormAction::QueueTooltip {
                id: id.to_owned(),
                label,
                x,
                y,
            },
            None,
            cx,
        );
    }

    fn clear_workspace_tooltip(&self, id: &str, cx: &mut Context<Self>) {
        self.request(FormAction::ClearTooltip(id.to_owned()), None, cx);
    }

    fn settings_multiline_input_viewport(
        &self,
        target: ConnectionsInput,
        content: AnyElement,
        cx: &App,
    ) -> AnyElement {
        let Some(frame) = self.frame(target, cx) else {
            return content;
        };
        let scroll =
            self.selectable_text_scroll_handle(format!("multiline-input-{}", frame.anchor_id.0));
        oxideterm_gpui_settings_view::components::multiline_input_viewport(
            frame.anchor_id,
            content,
            false,
            &scroll,
        )
    }
}
impl ConnectionFormView {
    pub(super) fn begin_user_segmented_control_transition_from(
        &mut self,
        control_id: &'static str,
        previous_index: usize,
        target_index: usize,
        cx: &mut Context<Self>,
    ) {
        self.begin_user_segmented_control_transition_with_history(
            control_id,
            Some(previous_index),
            target_index,
            None,
            cx,
        );
    }

    fn begin_user_segmented_control_transition_with_history(
        &mut self,
        control_id: &'static str,
        previous_index: Option<usize>,
        target_index: usize,
        vertical_offset_y: Option<f32>,
        cx: &mut Context<Self>,
    ) {
        let Some(motion) = oxideterm_gpui_ui::segmented_control_motion(&self.tokens) else {
            self.user_motion.clear(control_id);
            return;
        };
        let generation = if previous_index.is_some() {
            self.user_motion.begin_with_previous_index(
                control_id,
                previous_index,
                target_index,
                vertical_offset_y,
            )
        } else {
            self.user_motion
                .begin_with_vertical_offset(control_id, target_index, vertical_offset_y)
        };
        // User intent outlives a virtual-list row only for the real transition,
        // then expires so remounts and programmatic navigation render settled.
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(motion.duration).await;
            let _ = weak.update(cx, |this, cx| {
                if this.user_motion.finish(control_id, generation) {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn segmented_control_user_transition(
        &self,
        control_id: &'static str,
        active_index: usize,
    ) -> Option<(u64, Option<f32>)> {
        self.user_motion.transition_for(control_id, active_index)
    }

    pub(super) fn segmented_control_user_previous_index(
        &self,
        control_id: &'static str,
        active_index: usize,
    ) -> Option<usize> {
        self.user_motion
            .previous_index_for(control_id, active_index)
    }
}

mod keys;
pub use keys::FormKeyAction;
