// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::PathPromptOptions;
use oxideterm_remote_desktop::{
    RemoteDesktopFileTransferFailureKind, RemoteDesktopHelperEvent, RemoteDesktopHelperRequest,
    RemoteDesktopProtocol, RemoteDesktopSessionStatus, RemoteDesktopSpiceCompression,
    RemoteDesktopSpiceUsbDevice, RemoteDesktopSpiceVideoCodec,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct RemoteDesktopSpiceRuntimeState {
    pub(super) mounted_iso_name: Option<String>,
    pub(super) usb_devices: Vec<RemoteDesktopSpiceUsbDevice>,
    pub(super) active_upload_id: Option<String>,
    pub(super) image_compression: RemoteDesktopSpiceCompression,
    pub(super) video_codec: RemoteDesktopSpiceVideoCodec,
    pub(super) usb_menu_open: bool,
    pub(super) display_menu_open: bool,
    pub(super) usb_anchor: Option<oxideterm_gpui_ui::select::OverlayAnchor>,
    pub(super) display_anchor: Option<oxideterm_gpui_ui::select::OverlayAnchor>,
}

impl RemoteDesktopSessionEntity {
    pub(super) fn spice_usb_cdrom_available(&self) -> bool {
        self.profile.protocol == RemoteDesktopProtocol::Spice
            && self.state.status() == RemoteDesktopSessionStatus::Connected
            && (self.provider.capabilities.spice_usb_cdrom
                || self
                    .state
                    .snapshot()
                    .negotiated_capabilities
                    .as_ref()
                    .is_some_and(|c| c.spice_usb_cdrom.is_supported()))
    }

    pub(super) fn spice_usb_redirection_available(&self) -> bool {
        self.profile.protocol == RemoteDesktopProtocol::Spice
            && self.state.status() == RemoteDesktopSessionStatus::Connected
            && (self.provider.capabilities.spice_usb_redirection
                || self
                    .state
                    .snapshot()
                    .negotiated_capabilities
                    .as_ref()
                    .is_some_and(|c| c.spice_usb_redirection.is_supported()))
    }

    pub(super) fn spice_display_tuning_available(&self) -> bool {
        self.profile.protocol == RemoteDesktopProtocol::Spice
            && self.state.status() == RemoteDesktopSessionStatus::Connected
            && self.provider.capabilities.spice_display_tuning
    }

    pub(super) fn toggle_spice_usb_menu(&mut self, cx: &mut Context<Self>) {
        self.spice.usb_menu_open = !self.spice.usb_menu_open;
        if self.spice.usb_menu_open {
            self.spice.display_menu_open = false;
            self.keys_menu.close();
        }
        cx.notify();
    }

    pub(super) fn toggle_spice_display_menu(&mut self, cx: &mut Context<Self>) {
        self.spice.display_menu_open = !self.spice.display_menu_open;
        if self.spice.display_menu_open {
            self.spice.usb_menu_open = false;
            self.keys_menu.close();
        }
        cx.notify();
    }

    pub(super) fn close_spice_menus(&mut self, cx: &mut Context<Self>) {
        if self.spice.usb_menu_open || self.spice.display_menu_open {
            self.spice.usb_menu_open = false;
            self.spice.display_menu_open = false;
            cx.notify();
        }
    }

    pub(super) fn spice_file_upload_available(&self) -> bool {
        self.profile.protocol == RemoteDesktopProtocol::Spice
            && !self.profile.read_only
            && self.state.status() == RemoteDesktopSessionStatus::Connected
            && (self.provider.capabilities.spice_file_upload
                || self
                    .state
                    .snapshot()
                    .negotiated_capabilities
                    .as_ref()
                    .is_some_and(|c| c.spice_file_upload.is_supported()))
    }

    pub(super) fn pick_and_mount_spice_iso(&mut self, cx: &mut Context<Self>) {
        if !self.spice_usb_cdrom_available() {
            return;
        }
        let generation = self.worker_generation;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update(cx, |session, cx| {
                if session.worker_generation != generation {
                    return;
                }
                session.send_request(RemoteDesktopHelperRequest::SpiceMountIso { path });
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn eject_spice_iso(&mut self, cx: &mut Context<Self>) {
        if !self.spice_usb_cdrom_available() {
            return;
        }
        self.send_request(RemoteDesktopHelperRequest::SpiceEjectIso);
        cx.notify();
    }

    pub(super) fn pick_and_upload_spice_files(&mut self, cx: &mut Context<Self>) {
        if !self.spice_file_upload_available() {
            return;
        }
        let generation = self.worker_generation;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let _ = this.update(cx, |session, cx| {
                if session.worker_generation != generation {
                    return;
                }
                let transfer_id = format!("spice-upload-{}", uuid::Uuid::new_v4());
                session.spice.active_upload_id = Some(transfer_id.clone());
                session.send_request(RemoteDesktopHelperRequest::SpiceUploadLocalFiles {
                    transfer_id,
                    local_paths: paths,
                });
                cx.notify();
            });
        })
        .detach();
    }

    pub fn set_spice_usb_redirected(
        &mut self,
        device_id: String,
        redirected: bool,
        cx: &mut Context<Self>,
    ) {
        if self.profile.protocol != RemoteDesktopProtocol::Spice
            || self.state.status() != RemoteDesktopSessionStatus::Connected
        {
            return;
        }
        self.send_request(RemoteDesktopHelperRequest::SpiceSetUsbDeviceRedirected {
            device_id,
            redirected,
        });
        cx.notify();
    }

    pub fn set_spice_display_tuning(
        &mut self,
        image_compression: RemoteDesktopSpiceCompression,
        video_codec: RemoteDesktopSpiceVideoCodec,
        cx: &mut Context<Self>,
    ) {
        if self.profile.protocol != RemoteDesktopProtocol::Spice
            || self.state.status() != RemoteDesktopSessionStatus::Connected
        {
            return;
        }
        self.spice.image_compression = image_compression;
        self.spice.video_codec = video_codec;
        self.send_request(RemoteDesktopHelperRequest::SpiceSetDisplayTuning {
            image_compression,
            video_codec,
        });
        cx.notify();
    }

    pub(super) fn handle_spice_event(
        &mut self,
        event: RemoteDesktopHelperEvent,
    ) -> Option<RemoteDesktopDeliveryIntent> {
        match event {
            RemoteDesktopHelperEvent::SpiceIsoStateChanged { mounted_name } => {
                self.spice.mounted_iso_name = mounted_name;
                None
            }
            RemoteDesktopHelperEvent::SpiceUsbDevicesUpdated { devices } => {
                self.spice.usb_devices = devices;
                None
            }
            RemoteDesktopHelperEvent::SpiceFileTransferProgress { transfer_id, .. } => {
                self.spice.active_upload_id = Some(transfer_id);
                None
            }
            RemoteDesktopHelperEvent::SpiceFileTransferCompleted {
                transfer_id,
                file_count,
            } => {
                if self.spice.active_upload_id.as_deref() == Some(transfer_id.as_str()) {
                    self.spice.active_upload_id = None;
                }
                if let Some(mut audit) = self.file_audits.remove(&transfer_id) {
                    audit.summary(&format!("local_to_remote files={file_count}"));
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Succeeded,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                }
                Some(RemoteDesktopDeliveryIntent::VncFileTransferCompleted)
            }
            RemoteDesktopHelperEvent::SpiceFileTransferFailed { transfer_id, kind } => {
                if self.spice.active_upload_id.as_deref() == Some(transfer_id.as_str()) {
                    self.spice.active_upload_id = None;
                }
                if let Some(audit) = self.file_audits.remove(&transfer_id) {
                    let outcome = if kind == RemoteDesktopFileTransferFailureKind::Canceled {
                        oxideterm_audit::AuditOutcome::Cancelled
                    } else {
                        oxideterm_audit::AuditOutcome::Failed
                    };
                    audit.finish(
                        outcome,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                }
                Some(RemoteDesktopDeliveryIntent::VncFileTransferFailed(kind))
            }
            _ => None,
        }
    }
}
