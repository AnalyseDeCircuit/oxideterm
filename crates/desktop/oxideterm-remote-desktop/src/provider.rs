// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::RemoteDesktopProtocol;

pub const REMOTE_DESKTOP_PROVIDER_MANIFEST: &str = "remote_desktop_provider.json";
pub const REMOTE_DESKTOP_PLUGIN_PROTOCOL_VERSION: u32 = 1;
const BUILTIN_RDP_PROVIDER_ID: &str = "builtin-rdp";
const BUILTIN_VNC_PROVIDER_ID: &str = "builtin-vnc";

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopProviderEntry {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    pub working_dir: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopProviderCapabilities {
    #[serde(default)]
    pub clipboard_text: bool,
    #[serde(default)]
    pub clipboard_data: bool,
    #[serde(default)]
    pub clipboard_files: bool,
    #[serde(default)]
    pub audio_playback: bool,
    #[serde(default)]
    pub audio_capture: bool,
    #[serde(default)]
    pub multi_monitor: bool,
    #[serde(default)]
    pub resize: bool,
    #[serde(default)]
    pub cursor: bool,
    #[serde(default)]
    pub binary_frames: bool,
    /// An optional local transport, independent of the remote server codecs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shared_frames: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub graphics_commands: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native_surfaces: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hardware_video_decode: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dynamic_video_decode: bool,
    #[serde(default)]
    pub rdp_launch_options: bool,
    #[serde(default)]
    pub rdp_printer: bool,
    #[serde(default)]
    pub rdp_shared_folder: bool,
    #[serde(default)]
    pub vnc_route_options: bool,
    #[serde(default)]
    pub spice_tls: bool,
    #[serde(default)]
    pub spice_webdav: bool,
    #[serde(default)]
    pub spice_usb_cdrom: bool,
    #[serde(default)]
    pub spice_usb_redirection: bool,
    #[serde(default)]
    pub spice_file_upload: bool,
    #[serde(default)]
    pub spice_display_tuning: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopProviderUi {
    pub default_port: Option<u16>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDesktopProviderManifest {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub version: String,
    pub protocol: RemoteDesktopProtocol,
    pub entry: RemoteDesktopProviderEntry,
    #[serde(default)]
    pub capabilities: RemoteDesktopProviderCapabilities,
    pub ui: Option<RemoteDesktopProviderUi>,
}

impl RemoteDesktopProviderManifest {
    pub fn validate(&self) -> Result<(), RemoteDesktopProviderError> {
        validate_provider_id(&self.id)?;
        require_non_empty("name", &self.name)?;
        require_non_empty("version", &self.version)?;
        require_non_empty("entry.command", &self.entry.command)?;

        if let Some(working_dir) = &self.entry.working_dir {
            require_non_empty("entry.workingDir", working_dir)?;
        }

        Ok(())
    }

    pub fn effective_default_port(&self) -> u16 {
        self.ui
            .as_ref()
            .and_then(|ui| ui.default_port)
            .unwrap_or_else(|| self.protocol.default_port())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RemoteDesktopProviderError {
    #[error("remote desktop provider directory is unavailable: {0}")]
    DirectoryUnavailable(PathBuf),
    #[error("remote desktop provider manifest is invalid: {0}")]
    InvalidManifest(String),
    #[error("remote desktop provider manifest could not be read: {0}")]
    ReadFailed(#[from] std::io::Error),
    #[error("remote desktop provider manifest JSON is invalid: {0}")]
    JsonFailed(#[from] serde_json::Error),
}

#[derive(Clone, Debug, Default)]
pub struct RemoteDesktopProviderRegistry {
    providers: BTreeMap<String, RemoteDesktopProviderManifest>,
}

impl RemoteDesktopProviderRegistry {
    pub fn from_manifests(
        manifests: impl IntoIterator<Item = RemoteDesktopProviderManifest>,
    ) -> Result<Self, RemoteDesktopProviderError> {
        let mut providers = BTreeMap::new();
        for manifest in manifests {
            manifest.validate()?;
            providers.insert(manifest.id.clone(), manifest);
        }
        Ok(Self { providers })
    }

    pub fn load_from_dir(path: impl AsRef<Path>) -> Result<Self, RemoteDesktopProviderError> {
        let path = path.as_ref();
        if !path.exists() {
            return Err(RemoteDesktopProviderError::DirectoryUnavailable(
                path.to_path_buf(),
            ));
        }

        let mut manifests = Vec::new();
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            if !entry.file_type()?.is_dir() {
                continue;
            }

            let manifest_path = entry.path().join(REMOTE_DESKTOP_PROVIDER_MANIFEST);
            if manifest_path.exists() {
                manifests.push(read_manifest(&manifest_path)?);
            }
        }

        Self::from_manifests(manifests)
    }

    pub fn get(&self, id: &str) -> Option<&RemoteDesktopProviderManifest> {
        self.providers.get(id)
    }

    pub fn get_for_protocol(
        &self,
        protocol: RemoteDesktopProtocol,
    ) -> Option<&RemoteDesktopProviderManifest> {
        self.providers
            .values()
            .find(|provider| provider.protocol == protocol)
    }

    pub fn providers(&self) -> impl Iterator<Item = &RemoteDesktopProviderManifest> {
        self.providers.values()
    }
}

pub fn read_manifest(
    path: impl AsRef<Path>,
) -> Result<RemoteDesktopProviderManifest, RemoteDesktopProviderError> {
    let manifest = serde_json::from_slice::<RemoteDesktopProviderManifest>(&fs::read(path)?)?;
    manifest.validate()?;
    Ok(manifest)
}

pub fn builtin_provider_manifest(
    protocol: RemoteDesktopProtocol,
) -> Option<RemoteDesktopProviderManifest> {
    builtin_provider_manifest_with_mode(protocol, false)
}

pub fn builtin_preview_provider_manifest(
    protocol: RemoteDesktopProtocol,
) -> Option<RemoteDesktopProviderManifest> {
    builtin_provider_manifest_with_mode(protocol, true)
}

fn builtin_provider_manifest_with_mode(
    protocol: RemoteDesktopProtocol,
    fake_preview: bool,
) -> Option<RemoteDesktopProviderManifest> {
    let (id, name, command) = match protocol {
        RemoteDesktopProtocol::Rdp => (
            BUILTIN_RDP_PROVIDER_ID,
            "Built-in RDP Helper",
            "oxideterm-rdp-helper",
        ),
        RemoteDesktopProtocol::Vnc => (
            BUILTIN_VNC_PROVIDER_ID,
            "Built-in VNC Helper",
            "oxideterm-vnc-helper",
        ),
        RemoteDesktopProtocol::Spice => return None,
    };
    let mut args = vec!["--stdio".to_string()];
    if fake_preview {
        args.push("--fake".to_string());
    }

    Some(RemoteDesktopProviderManifest {
        id: id.to_string(),
        name: name.to_string(),
        description: "Bundled OxideTerm remote desktop helper.".to_string(),
        version: oxideterm_environment::app_version().to_string(),
        protocol,
        entry: RemoteDesktopProviderEntry {
            command: command.to_string(),
            args,
            working_dir: None,
        },
        capabilities: builtin_provider_capabilities(protocol),
        ui: Some(RemoteDesktopProviderUi {
            default_port: Some(protocol.default_port()),
        }),
    })
}

fn builtin_provider_capabilities(
    protocol: RemoteDesktopProtocol,
) -> RemoteDesktopProviderCapabilities {
    RemoteDesktopProviderCapabilities {
        clipboard_text: true,
        // VNC requests remain gated by the server-negotiated runtime snapshot.
        clipboard_data: true,
        clipboard_files: true,
        // VNC exposes playback when the server confirms the QEMU Audio extension.
        audio_playback: true,
        audio_capture: matches!(protocol, RemoteDesktopProtocol::Rdp),
        // Both bundled clients can request dynamic size and monitor topology;
        // negotiated server support is reported separately per session.
        multi_monitor: true,
        resize: true,
        cursor: true,
        binary_frames: true,
        shared_frames: false,
        graphics_commands: false,
        native_surfaces: false,
        hardware_video_decode: false,
        dynamic_video_decode: false,
        rdp_launch_options: protocol == RemoteDesktopProtocol::Rdp,
        rdp_printer: protocol == RemoteDesktopProtocol::Rdp,
        rdp_shared_folder: protocol == RemoteDesktopProtocol::Rdp,
        vnc_route_options: protocol == RemoteDesktopProtocol::Vnc,
        spice_tls: false,
        spice_webdav: false,
        spice_usb_cdrom: false,
        spice_usb_redirection: false,
        spice_file_upload: false,
        spice_display_tuning: false,
    }
}

pub fn builtin_provider_registry()
-> Result<RemoteDesktopProviderRegistry, RemoteDesktopProviderError> {
    RemoteDesktopProviderRegistry::from_manifests(
        [RemoteDesktopProtocol::Rdp, RemoteDesktopProtocol::Vnc]
            .into_iter()
            .filter_map(builtin_provider_manifest),
    )
}

pub fn builtin_preview_provider_registry()
-> Result<RemoteDesktopProviderRegistry, RemoteDesktopProviderError> {
    RemoteDesktopProviderRegistry::from_manifests(
        [RemoteDesktopProtocol::Rdp, RemoteDesktopProtocol::Vnc]
            .into_iter()
            .filter_map(builtin_preview_provider_manifest),
    )
}

fn validate_provider_id(value: &str) -> Result<(), RemoteDesktopProviderError> {
    require_non_empty("id", value)?;
    if value.contains('/') || value.contains('\\') || value.contains("..") {
        return Err(RemoteDesktopProviderError::InvalidManifest(
            "id must not contain path separators or parent directory segments".to_string(),
        ));
    }
    Ok(())
}

fn require_non_empty(field: &str, value: &str) -> Result<(), RemoteDesktopProviderError> {
    if value.trim().is_empty() {
        return Err(RemoteDesktopProviderError::InvalidManifest(format!(
            "{field} must not be empty"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    const RDP_MANIFEST: &str = r#"{
        "id": "rdp",
        "name": "RDP provider",
        "version": "0.1.0",
        "protocol": "rdp",
        "entry": {"command": "rdp-helper", "args": ["--stdio"]}
    }"#;

    #[test]
    fn rejects_provider_id_with_path_segments() {
        let mut manifest: RemoteDesktopProviderManifest =
            serde_json::from_str(RDP_MANIFEST).unwrap();
        manifest.id = "../rdp".to_string();

        let error = manifest.validate().unwrap_err().to_string();

        assert!(error.contains("path"));
        manifest.id = "rdp".to_string();
        assert!(manifest.validate().is_ok());
    }

    #[test]
    fn registry_loads_manifests_from_provider_directories() {
        let root = tempfile::tempdir().unwrap();
        let provider_dir = root.path().join("rdp");
        fs::create_dir_all(&provider_dir).unwrap();
        fs::write(
            provider_dir.join(REMOTE_DESKTOP_PROVIDER_MANIFEST),
            RDP_MANIFEST,
        )
        .unwrap();

        let registry = RemoteDesktopProviderRegistry::load_from_dir(root.path()).unwrap();
        let provider = registry.get("rdp").unwrap();
        assert_eq!(provider.protocol, RemoteDesktopProtocol::Rdp);
        assert_eq!(provider.entry.command, "rdp-helper");
        assert_eq!(provider.entry.args, ["--stdio"]);
    }
}
