use std::{
    collections::{HashMap, HashSet},
    fmt, fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use chrono::{DateTime, Duration, Utc};
use oxideterm_atomic_file::{durable_remove, durable_write_with_before_replace};
use oxideterm_remote_desktop::{RemoteDesktopProtocol, RemoteDesktopSessionOptions};
use russh::keys::{PrivateKey, PublicKeyBase64};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const MANAGED_SSH_KEYCHAIN_SERVICE: &str = "com.oxideterm.managed-ssh-keys";
const PRIVILEGE_CREDENTIAL_KEYCHAIN_SERVICE: &str = "com.oxideterm.privilege-credentials";

// Store internals remain included at the crate-root store module so saved
// connection serialization and keychain helper visibility stay unchanged.
include!("store/types.rs");
include!("store/encrypted_config.rs");
include!("store/connection_store.rs");
include!("store/helpers.rs");
include!("store/sync.rs");
include!("store/ftp.rs");
include!("store/local_terminal.rs");
include!("store/plugin.rs");
include!("store/resolved_sync.rs");
include!("store/managed_sync.rs");
include!("store/privilege_sync.rs");
#[cfg(test)]
include!("store/tests.rs");

mod batch_edit;
pub use batch_edit::ProfileEdit;
mod credential_sync;
mod deletion;
pub use deletion::ProfileKind;
mod saved_identity;
mod ssh_login;
pub use ssh_login::SshLoginCredential;
mod login_route;
pub use login_route::{LoginProfileKind, SshLoginEndpoint};
mod vault_targets;
pub use saved_identity::SavedSshIdentity;
mod totp;
mod write_coordination;
pub use write_coordination::UsageWriter;

pub enum LaunchProfile<'a> {
    Ssh(&'a str),
    Mosh(&'a str),
    Et(&'a str),
    Sftp(&'a str),
    Desktop(&'a str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum UsageKind {
    Local,
    Serial,
    Telnet,
    Mosh,
    Et,
    Ble,
    Container,
    Sftp,
    Ftp,
    Desktop,
    Plugin,
    Sqlite,
}
pub use credential_sync::{
    CLEARED_PROFILE_CREDENTIAL_KIND, CredentialOwner, CredentialSlot, CredentialSyncSelection,
    CredentialTarget, PROFILE_CREDENTIAL_KIND, PreparedProfileCredentials,
    ProfileCredentialRestoreSummary, is_profile_credential,
};
pub use totp::{TotpBinding, TotpResolver};
