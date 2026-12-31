use std::rc::Rc;

use gpui::{AnyElement, App};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

pub(crate) mod dialog;
mod host_key;
mod keyboard_interactive;
mod select;

pub use crate::session_manager::{PortableCatalogData, PortableCatalogEvent, PortableCatalogView};
pub use host_key::{HostKeyDecision, HostKeyFrame, HostKeyPresentation, PortableHostKeyDialog};
pub use keyboard_interactive::{
    KeyboardInteractiveDecision, KeyboardInteractiveFrame, KeyboardInteractivePrompt,
    PortableKeyboardInteractiveDialog,
};
pub use select::{NewConnectionSelect, select_anchor_id};

/// Render a host-key label (true) or its value (false) with the host's text selection.
pub type ConnectionsSelectableText = Rc<dyn Fn(&str, &str, bool, u32, &mut App) -> AnyElement>;

#[derive(Clone)]
pub struct ConnectionsEnvironment {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
}

#[cfg(not(target_family = "wasm"))]
mod desktop;
mod form_input;
#[cfg(not(target_family = "wasm"))]
pub use desktop::*;
pub use form_input::{
    ConnectionImeFrame, ConnectionImeSource, ConnectionsEnvironmentSource, ConnectionsInput,
};
use form_input::{FormAction, FormDispatch, bind_connection_input, form_text_input};

pub mod algorithms;
#[cfg(not(target_family = "wasm"))]
mod authentication;
#[cfg(not(target_family = "wasm"))]
mod deploy_key_dialog;
#[cfg(not(target_family = "wasm"))]
pub use deploy_key_dialog::{DeployPublicKeyDialog, DeployPublicKeyDialogTarget};
#[cfg(not(target_family = "wasm"))]
mod delivery;
#[cfg(not(target_family = "wasm"))]
pub use delivery::{SftpConnected, SftpConnectedEndpoint};
mod form;
pub mod portable_form;
pub use form::{
    BrowserConnectionCapabilities, ConnectionFormEnvironment, FormCredentialOption, FormKeyAction,
    FormPluginType, NEW_CONNECTION_TYPE_SIDEBAR_WIDTH, PluginFormEnvironment,
    RemoteDesktopPluginStatus, TunnelFormEnvironment, TunnelKind,
};
pub use portable_form::{
    PortableConnectionDraft, PortableConnectionFormEnvironment, PortableConnectionFormEvent,
    PortableConnectionFormView,
};
#[cfg(not(target_family = "wasm"))]
pub(crate) mod ftp;
#[cfg(not(target_family = "wasm"))]
pub use ftp::{ConnectedFtp, ftp_connection_error};
