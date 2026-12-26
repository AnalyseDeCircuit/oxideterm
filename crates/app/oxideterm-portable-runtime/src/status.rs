// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use serde::Serialize;

use crate::{PortableActivationKind, PortableError, PortableHostKind, portable_info};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PortableBootstrapStatus {
    Disabled,
    NeedsSetup,
    Locked,
    Unlocked,
}

impl PortableBootstrapStatus {
    pub fn can_launch_full_app(self) -> bool {
        matches!(self, Self::Disabled | Self::Unlocked)
    }

    pub fn has_keystore(self) -> bool {
        matches!(self, Self::Locked | Self::Unlocked)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortableStatusSnapshot {
    pub is_portable: bool,
    pub activation: PortableActivationKind,
    pub host_kind: PortableHostKind,
    pub status: PortableBootstrapStatus,
    pub can_launch_app: bool,
    pub has_keystore: bool,
    pub is_unlocked: bool,
    pub auto_unlock_enabled: bool,
    pub portable_root_dir: String,
    pub marker_path: String,
    pub config_path: String,
    pub data_dir: String,
    pub instance_lock_path: Option<String>,
    pub keystore_path: Option<String>,
}

fn runtime_status(refresh: bool) -> Result<PortableBootstrapStatus, PortableError> {
    let info = portable_info()?;
    if !info.is_portable {
        return Ok(PortableBootstrapStatus::Disabled);
    }
    crate::keystore::bootstrap_status(&info.keystore_path, refresh)
}

pub fn initialize_portable_runtime() -> Result<PortableBootstrapStatus, PortableError> {
    runtime_status(true)
}

pub fn portable_bootstrap_status() -> Result<PortableBootstrapStatus, PortableError> {
    runtime_status(false)
}

pub fn portable_can_launch_full_app() -> Result<bool, PortableError> {
    Ok(portable_bootstrap_status()?.can_launch_full_app())
}

pub fn portable_status_snapshot() -> Result<PortableStatusSnapshot, PortableError> {
    let info = portable_info()?;
    let status = portable_bootstrap_status()?;
    Ok(PortableStatusSnapshot {
        is_portable: info.is_portable,
        activation: info.activation,
        host_kind: info.host_kind,
        status,
        can_launch_app: status.can_launch_full_app(),
        has_keystore: status.has_keystore(),
        is_unlocked: status == PortableBootstrapStatus::Unlocked,
        // Status inspection remains usable when the desktop credential manager
        // is temporarily unavailable; the toggle action will surface failure.
        auto_unlock_enabled: info.is_portable
            && status.has_keystore()
            && crate::keystore::portable_auto_unlock_enabled().unwrap_or(false),
        portable_root_dir: info.host_dir.display().to_string(),
        marker_path: info.marker_path.display().to_string(),
        config_path: info.config_path.display().to_string(),
        data_dir: info.data_dir.display().to_string(),
        instance_lock_path: info
            .is_portable
            .then(|| info.instance_lock_path.display().to_string()),
        keystore_path: info
            .is_portable
            .then(|| info.keystore_path.display().to_string()),
    })
}
