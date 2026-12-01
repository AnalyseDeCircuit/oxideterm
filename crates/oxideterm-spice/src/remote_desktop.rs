// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::PathBuf;

use oxide_spice_helper_protocol::{
    HelperButtonState, HelperClipboardFormat, HelperClipboardSelection, HelperEvent,
    HelperFileTransferState, HelperKeyState, HelperMonitor, HelperMouseButton, HelperMouseMode,
    HelperRequest,
};
use oxideterm_remote_desktop::{
    RemoteDesktopClipboardData, RemoteDesktopClipboardFormat, RemoteDesktopFileTransferFailureKind,
    RemoteDesktopHelperEvent, RemoteDesktopHelperRequest, RemoteDesktopKey, RemoteDesktopKeyState,
    RemoteDesktopLockKeys, RemoteDesktopMonitorLayout, RemoteDesktopMouseButton,
    RemoteDesktopMouseButtonState, RemoteDesktopSize,
};
use zeroize::{Zeroize, Zeroizing};

const SPICE_DISPLAY_DEPTH: u32 = 32;
const SPICE_SCROLL_LOCK_BIT: u16 = 1 << 0;
const SPICE_NUM_LOCK_BIT: u16 = 1 << 1;
const SPICE_CAPS_LOCK_BIT: u16 = 1 << 2;
/// Bytes handed to the helper per `FileTransferData` command. The helper forwards
/// each chunk to the guest agent, so the chunk size trades IPC overhead against
/// how much a slow guest link has to buffer.
const SPICE_FILE_TRANSFER_CHUNK: usize = 256 * 1024;
/// Chunks the adapter keeps ahead of the guest's acknowledged byte count. The
/// helper's command queue is bounded, so pacing on acknowledgements keeps a
/// large paste from flooding it.
const SPICE_FILE_TRANSFER_WINDOW_CHUNKS: u64 = 4;

pub struct SpiceRemoteDesktopEventActions {
    pub shared_event: Option<RemoteDesktopHelperEvent>,
    pub response: Option<HelperRequest>,
    pub event: Option<HelperEvent>,
}

/// One file queued by a `ClipboardFiles` request while it streams to the guest.
struct SpiceUpload {
    /// Neutral transfer id from the app, echoed back on progress events.
    transfer_id: String,
    path: PathBuf,
    size: u64,
    /// Bytes already written as `FileTransferData`.
    sent: u64,
    file: File,
}

/// Adapts the common remote-desktop controls without hiding SPICE-only events.
pub struct SpiceRemoteDesktopAdapter {
    pressed_buttons: u16,
    pressed_keys: HashSet<u32>,
    mouse_mode: Option<HelperMouseMode>,
    read_only: bool,
    local_clipboard: HashMap<HelperClipboardFormat, Zeroizing<Vec<u8>>>,
    monitor_layout: Vec<HelperMonitor>,
    layout: crate::SpiceDisplayLayout,
    fallback_size: RemoteDesktopSize,
    /// Active uploads keyed by the helper's numeric transfer id.
    uploads: HashMap<u64, SpiceUpload>,
    next_upload_id: u64,
}

impl SpiceRemoteDesktopAdapter {
    pub fn new(
        initial_size: RemoteDesktopSize,
        monitor_layout: RemoteDesktopMonitorLayout,
        read_only: bool,
    ) -> Self {
        let monitor_layout = spice_monitors(monitor_layout, initial_size);
        Self {
            pressed_buttons: 0,
            pressed_keys: HashSet::new(),
            mouse_mode: None,
            read_only,
            local_clipboard: HashMap::new(),
            monitor_layout,
            layout: crate::SpiceDisplayLayout::default(),
            fallback_size: initial_size,
            uploads: HashMap::new(),
            next_upload_id: 1,
        }
    }

    pub fn map_request(&mut self, request: RemoteDesktopHelperRequest) -> Vec<HelperRequest> {
        if self.read_only
            && !matches!(
                request,
                RemoteDesktopHelperRequest::Close
                    | RemoteDesktopHelperRequest::ReleaseAllInputs
                    | RemoteDesktopHelperRequest::RequestFrame
            )
        {
            return Vec::new();
        }
        match request {
            RemoteDesktopHelperRequest::Resize { size, .. } => {
                self.fallback_size = size;
                self.monitor_layout = vec![single_monitor(size)];
                vec![HelperRequest::MonitorLayout {
                    monitors: self.monitor_layout.clone(),
                }]
            }
            RemoteDesktopHelperRequest::UpdateDisplayLayout { layout } => {
                self.monitor_layout = spice_monitors(layout, self.fallback_size);
                vec![HelperRequest::MonitorLayout {
                    monitors: self.monitor_layout.clone(),
                }]
            }
            RemoteDesktopHelperRequest::MouseMove { x, y } => {
                if self.mouse_mode == Some(HelperMouseMode::Client) {
                    let Some((x, y, display_id)) = self.layout.pointer_target(x, y) else {
                        return Vec::new();
                    };
                    vec![HelperRequest::PointerPosition {
                        x,
                        y,
                        buttons: self.pressed_buttons,
                        display_id,
                    }]
                } else {
                    Vec::new()
                }
            }
            RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy } => {
                // Only a server-mode session keeps the pointer position, so the
                // helper rejects deltas in absolute mode; dropping them here
                // keeps the bridge from surfacing that error for every event.
                if self.mouse_mode != Some(HelperMouseMode::Server) {
                    return Vec::new();
                }
                vec![HelperRequest::PointerMotion {
                    dx: dx.round() as i32,
                    dy: dy.round() as i32,
                    buttons: self.pressed_buttons,
                }]
            }
            RemoteDesktopHelperRequest::MouseButton { button, state } => {
                let (button, bit) = spice_mouse_button(button);
                match state {
                    RemoteDesktopMouseButtonState::Pressed => self.pressed_buttons |= bit,
                    RemoteDesktopMouseButtonState::Released => self.pressed_buttons &= !bit,
                }
                vec![HelperRequest::MouseButton {
                    button,
                    state: match state {
                        RemoteDesktopMouseButtonState::Pressed => HelperButtonState::Pressed,
                        RemoteDesktopMouseButtonState::Released => HelperButtonState::Released,
                    },
                    buttons: self.pressed_buttons,
                }]
            }
            RemoteDesktopHelperRequest::Wheel { delta } => {
                if delta.y == 0.0 {
                    return Vec::new();
                }
                let button = if delta.y > 0.0 {
                    HelperMouseButton::WheelUp
                } else {
                    HelperMouseButton::WheelDown
                };
                let bit = spice_mouse_button_bit(button);
                vec![
                    HelperRequest::MouseButton {
                        button,
                        state: HelperButtonState::Pressed,
                        buttons: self.pressed_buttons | bit,
                    },
                    HelperRequest::MouseButton {
                        button,
                        state: HelperButtonState::Released,
                        buttons: self.pressed_buttons,
                    },
                ]
            }
            RemoteDesktopHelperRequest::Key { key, state } => {
                let Some(code) = spice_set1_scancode(&key) else {
                    return Vec::new();
                };
                match state {
                    RemoteDesktopKeyState::Pressed => {
                        self.pressed_keys.insert(code);
                    }
                    RemoteDesktopKeyState::Released => {
                        self.pressed_keys.remove(&code);
                    }
                }
                vec![HelperRequest::KeyCode {
                    code,
                    state: match state {
                        RemoteDesktopKeyState::Pressed => HelperKeyState::Pressed,
                        RemoteDesktopKeyState::Released => HelperKeyState::Released,
                    },
                }]
            }
            RemoteDesktopHelperRequest::ClipboardText { text } => {
                self.local_clipboard.clear();
                self.local_clipboard.insert(
                    HelperClipboardFormat::Utf8Text,
                    Zeroizing::new(text.into_bytes()),
                );
                vec![HelperRequest::ClipboardOffer {
                    selection: HelperClipboardSelection::Clipboard,
                    formats: vec![HelperClipboardFormat::Utf8Text],
                }]
            }
            RemoteDesktopHelperRequest::PasteText { text } => {
                self.paste_text(text.expose_secret().to_owned())
            }
            RemoteDesktopHelperRequest::Text { text } => self.paste_text(text),
            RemoteDesktopHelperRequest::ClipboardData { data } => {
                let Some(format) = spice_clipboard_format(data.format) else {
                    return Vec::new();
                };
                self.local_clipboard.clear();
                self.local_clipboard
                    .insert(format, Zeroizing::new(data.bytes));
                vec![HelperRequest::ClipboardOffer {
                    selection: HelperClipboardSelection::Clipboard,
                    formats: vec![format],
                }]
            }
            RemoteDesktopHelperRequest::SynchronizeLockKeys { keys } => {
                vec![HelperRequest::Modifiers {
                    bits: spice_lock_key_bits(keys),
                }]
            }
            RemoteDesktopHelperRequest::ReleaseAllInputs => self.release_all_inputs(),
            // The reader publishes complete desktop snapshots, including after a hidden frame.
            RemoteDesktopHelperRequest::RequestFrame => Vec::new(),
            RemoteDesktopHelperRequest::Close => vec![HelperRequest::Close],
            RemoteDesktopHelperRequest::ClipboardFiles { transfer_id, paths } => {
                self.start_uploads(transfer_id, paths)
            }
            RemoteDesktopHelperRequest::SpiceUploadLocalFiles {
                transfer_id,
                local_paths,
            } => self.start_uploads(transfer_id, local_paths),
            RemoteDesktopHelperRequest::SpiceCancelFileTransfer { transfer_id } => {
                // The helper streams each upload under a numeric id; cancel by
                // dropping every upload that carries the neutral transfer id.
                let helper_ids: Vec<u64> = self
                    .uploads
                    .iter()
                    .filter(|(_, upload)| upload.transfer_id == transfer_id)
                    .map(|(helper_id, _)| *helper_id)
                    .collect();
                let mut requests = Vec::new();
                for helper_id in helper_ids {
                    requests.push(HelperRequest::FileTransferCancel {
                        transfer_id: helper_id,
                    });
                    self.fail_upload(helper_id, RemoteDesktopFileTransferFailureKind::Canceled);
                }
                requests
            }

            // The engine has no USB redirection, ISO mounting, or display-tuning
            // path yet, so the neutral requests the host may send for those
            // features are acknowledged by being ignored instead of failing the
            // session. Local file uploads still travel as clipboard files.
            RemoteDesktopHelperRequest::VncListRemoteFiles { .. }
            | RemoteDesktopHelperRequest::VncUploadLocalFiles { .. }
            | RemoteDesktopHelperRequest::VncDownloadRemoteFiles { .. }
            | RemoteDesktopHelperRequest::CancelVncFileTransfer { .. }
            | RemoteDesktopHelperRequest::CancelClipboardTransfer { .. }
            | RemoteDesktopHelperRequest::SpiceMountIso { .. }
            | RemoteDesktopHelperRequest::SpiceEjectIso
            | RemoteDesktopHelperRequest::SpiceSetUsbDeviceRedirected { .. }
            | RemoteDesktopHelperRequest::SpiceUploadLocalFiles { .. }
            | RemoteDesktopHelperRequest::SpiceCancelFileTransfer { .. }
            | RemoteDesktopHelperRequest::SpiceSetDisplayTuning { .. }
            | RemoteDesktopHelperRequest::AudioRoutingReady { .. }
            | RemoteDesktopHelperRequest::StartConnect { .. }
            | RemoteDesktopHelperRequest::Connect { .. }
            | RemoteDesktopHelperRequest::Authenticate { .. }
            | RemoteDesktopHelperRequest::Reconnect => Vec::new(),
        }
    }

    /// Opens every regular file in `paths` and starts streaming it to the guest.
    ///
    /// Each opened file gets its own numeric transfer id because the helper
    /// tracks transfers by number while the app reports progress by its own id.
    /// Directories and unreadable paths are skipped instead of failing the whole
    /// paste: the clipboard can legitimately contain entries we cannot upload.
    fn start_uploads(&mut self, transfer_id: String, paths: Vec<PathBuf>) -> Vec<HelperRequest> {
        let mut requests = Vec::new();
        for path in paths {
            let Ok(file) = File::open(&path) else {
                continue;
            };
            let Ok(metadata) = file.metadata() else {
                continue;
            };
            if !metadata.is_file() {
                continue;
            }
            let size = metadata.len();
            let helper_id = self.next_upload_id;
            self.next_upload_id += 1;
            let file_name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "download".to_owned());
            requests.push(HelperRequest::FileTransferStart {
                transfer_id: helper_id,
                file_name,
                size,
            });
            self.uploads.insert(
                helper_id,
                SpiceUpload {
                    transfer_id: transfer_id.clone(),
                    path,
                    size,
                    sent: 0,
                    file,
                },
            );
            // The guest acknowledges bytes per transfer, so the first chunk goes
            // out immediately and the rest follow on each acknowledgement.
            if let Some(data) = self.next_chunk(helper_id) {
                requests.push(data);
            }
        }
        requests
    }

    /// Reads the next chunk of an upload, or `None` when it is fully written.
    fn next_chunk(&mut self, helper_id: u64) -> Option<HelperRequest> {
        let upload = self.uploads.get_mut(&helper_id)?;
        if upload.sent >= upload.size {
            return None;
        }
        let remaining = upload.size - upload.sent;
        let length = remaining.min(SPICE_FILE_TRANSFER_CHUNK as u64) as usize;
        let mut data = vec![0u8; length];
        upload.file.read_exact(&mut data).ok()?;
        upload.sent += length as u64;
        Some(HelperRequest::FileTransferData {
            transfer_id: helper_id,
            data,
        })
    }

    fn upload_progress(&self, helper_id: u64) -> Option<RemoteDesktopHelperEvent> {
        let upload = self.uploads.get(&helper_id)?;
        Some(RemoteDesktopHelperEvent::VncFileTransferProgress {
            transfer_id: upload.transfer_id.clone(),
            file_name: upload
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            transferred_bytes: upload.sent,
            total_bytes: upload.size,
            completed_files: 0,
            total_files: 1,
        })
    }

    /// Advances one upload on a guest acknowledgement and reports its progress.
    fn advance_upload(
        &mut self,
        helper_id: u64,
        accepted_bytes: u64,
    ) -> (Option<HelperRequest>, Option<RemoteDesktopHelperEvent>) {
        let Some(upload) = self.uploads.get(&helper_id) else {
            return (None, None);
        };
        let window = accepted_bytes
            .saturating_add(SPICE_FILE_TRANSFER_WINDOW_CHUNKS * SPICE_FILE_TRANSFER_CHUNK as u64);
        // Stay inside the helper's bounded command queue: never run more than a
        // window ahead of what the guest has already accepted.
        if upload.sent >= upload.size || upload.sent > window {
            return (None, None);
        }
        let request = self.next_chunk(helper_id);
        let progress = self.upload_progress(helper_id);
        (request, progress)
    }

    fn finish_upload(
        &mut self,
        helper_id: u64,
    ) -> (Option<HelperRequest>, Option<RemoteDesktopHelperEvent>) {
        let Some(upload) = self.uploads.remove(&helper_id) else {
            return (None, None);
        };
        let completed = RemoteDesktopHelperEvent::VncFileTransferCompleted {
            transfer_id: upload.transfer_id,
            paths: vec![upload.path],
            skipped_files: 0,
        };
        (
            Some(HelperRequest::FileTransferFinish {
                transfer_id: helper_id,
            }),
            Some(completed),
        )
    }

    fn fail_upload(
        &mut self,
        helper_id: u64,
        kind: RemoteDesktopFileTransferFailureKind,
    ) -> Option<RemoteDesktopHelperEvent> {
        let upload = self.uploads.remove(&helper_id)?;
        Some(RemoteDesktopHelperEvent::VncFileTransferFailed {
            transfer_id: upload.transfer_id,
            kind,
        })
    }

    pub fn map_event(&mut self, event: HelperEvent) -> SpiceRemoteDesktopEventActions {
        match event {
            HelperEvent::MouseMode { mode } => {
                self.mouse_mode = Some(mode);
                SpiceRemoteDesktopEventActions {
                    shared_event: None,
                    response: None,
                    event: Some(HelperEvent::MouseMode { mode }),
                }
            }
            HelperEvent::Topology {
                connection_generation,
                graphics_epoch,
                display_channel_id,
                maximum_allowed,
                monitors,
            } => SpiceRemoteDesktopEventActions {
                shared_event: None,
                response: None,
                event: Some(HelperEvent::Topology {
                    connection_generation,
                    graphics_epoch,
                    display_channel_id,
                    maximum_allowed,
                    monitors,
                }),
            },
            HelperEvent::ClipboardRequest {
                request_id,
                selection,
                format,
            } => {
                let response =
                    self.local_clipboard
                        .get(&format)
                        .map(|data| HelperRequest::ClipboardProvide {
                            request_id,
                            data: data.to_vec(),
                        });
                SpiceRemoteDesktopEventActions {
                    shared_event: None,
                    response,
                    event: Some(HelperEvent::ClipboardRequest {
                        request_id,
                        selection,
                        format,
                    }),
                }
            }
            HelperEvent::ClipboardOffer {
                selection,
                revision,
                formats,
            } => {
                let response = (selection == HelperClipboardSelection::Clipboard)
                    .then(|| preferred_clipboard_format(&formats))
                    .flatten()
                    .map(|format| HelperRequest::ClipboardRequest { selection, format });
                SpiceRemoteDesktopEventActions {
                    shared_event: None,
                    response,
                    event: Some(HelperEvent::ClipboardOffer {
                        selection,
                        revision,
                        formats,
                    }),
                }
            }
            HelperEvent::ClipboardData {
                selection,
                format,
                mut data,
            } => {
                let shared_event = (selection == HelperClipboardSelection::Clipboard)
                    .then(|| remote_clipboard_event(format, &data))
                    .flatten();
                // The shared clipboard event becomes the sole owner after this adapter boundary.
                data.zeroize();
                SpiceRemoteDesktopEventActions {
                    shared_event,
                    response: None,
                    event: None,
                }
            }
            HelperEvent::FileTransferState {
                transfer_id,
                state,
                accepted_bytes,
                failure,
            } => {
                let (response, shared_event) = match state {
                    HelperFileTransferState::WaitingForGuest => (None, None),
                    HelperFileTransferState::Sending
                    | HelperFileTransferState::AwaitingCompletion => {
                        self.advance_upload(transfer_id, accepted_bytes)
                    }
                    HelperFileTransferState::Completed => self.finish_upload(transfer_id),
                    HelperFileTransferState::Cancelled => (
                        None,
                        self.fail_upload(
                            transfer_id,
                            RemoteDesktopFileTransferFailureKind::Canceled,
                        ),
                    ),
                    HelperFileTransferState::Failed => {
                        let kind = match failure {
                            // A guest-side refusal is still a remote decision; only a
                            // missing failure description means we cannot classify it.
                            Some(_) => RemoteDesktopFileTransferFailureKind::Remote,
                            None => RemoteDesktopFileTransferFailureKind::Protocol,
                        };
                        (None, self.fail_upload(transfer_id, kind))
                    }
                    HelperFileTransferState::AgentDisconnected => (
                        None,
                        self.fail_upload(transfer_id, RemoteDesktopFileTransferFailureKind::Remote),
                    ),
                };
                SpiceRemoteDesktopEventActions {
                    shared_event,
                    response,
                    event: None,
                }
            }
            event => SpiceRemoteDesktopEventActions {
                shared_event: None,
                response: None,
                event: Some(event),
            },
        }
    }

    fn release_all_inputs(&mut self) -> Vec<HelperRequest> {
        let mut requests = self
            .pressed_keys
            .drain()
            .map(|code| HelperRequest::KeyCode {
                code,
                state: HelperKeyState::Released,
            })
            .collect::<Vec<_>>();
        for button in [
            HelperMouseButton::Left,
            HelperMouseButton::Middle,
            HelperMouseButton::Right,
            HelperMouseButton::Side,
            HelperMouseButton::Extra,
        ] {
            let bit = spice_mouse_button_bit(button);
            if self.pressed_buttons & bit == 0 {
                continue;
            }
            self.pressed_buttons &= !bit;
            requests.push(HelperRequest::MouseButton {
                button,
                state: HelperButtonState::Released,
                buttons: self.pressed_buttons,
            });
        }
        requests
    }

    pub fn set_display_layout(&mut self, layout: crate::SpiceDisplayLayout) {
        self.layout = layout;
    }

    pub fn map_tool_request(&self, mut request: HelperRequest) -> Option<HelperRequest> {
        if self.read_only {
            return None;
        }
        if let HelperRequest::PointerMotion { buttons, .. } = &mut request {
            if self.mouse_mode != Some(HelperMouseMode::Server) {
                return None;
            }
            *buttons = self.pressed_buttons;
        }
        Some(request)
    }

    fn paste_text(&mut self, text: String) -> Vec<HelperRequest> {
        let mut requests = self.map_request(RemoteDesktopHelperRequest::ClipboardText { text });
        requests.extend([
            HelperRequest::KeyCode {
                code: 0x1d,
                state: HelperKeyState::Pressed,
            },
            HelperRequest::KeyCode {
                code: 0x2f,
                state: HelperKeyState::Pressed,
            },
            HelperRequest::KeyCode {
                code: 0x2f,
                state: HelperKeyState::Released,
            },
            HelperRequest::KeyCode {
                code: 0x1d,
                state: HelperKeyState::Released,
            },
        ]);
        requests
    }
}

fn spice_monitors(
    layout: RemoteDesktopMonitorLayout,
    fallback: RemoteDesktopSize,
) -> Vec<HelperMonitor> {
    if layout.monitors.is_empty() {
        return vec![single_monitor(fallback)];
    }
    layout
        .monitors
        .into_iter()
        .map(|monitor| HelperMonitor {
            width: monitor.width,
            height: monitor.height,
            depth: SPICE_DISPLAY_DEPTH,
            x: monitor.left,
            y: monitor.top,
            width_mm: monitor
                .physical_width_mm
                .and_then(|width| u16::try_from(width).ok()),
            height_mm: monitor
                .physical_height_mm
                .and_then(|height| u16::try_from(height).ok()),
        })
        .collect()
}

fn single_monitor(size: RemoteDesktopSize) -> HelperMonitor {
    HelperMonitor {
        width: size.width,
        height: size.height,
        depth: SPICE_DISPLAY_DEPTH,
        x: 0,
        y: 0,
        width_mm: None,
        height_mm: None,
    }
}

fn spice_mouse_button(button: RemoteDesktopMouseButton) -> (HelperMouseButton, u16) {
    let button = match button {
        RemoteDesktopMouseButton::Left => HelperMouseButton::Left,
        RemoteDesktopMouseButton::Middle => HelperMouseButton::Middle,
        RemoteDesktopMouseButton::Right => HelperMouseButton::Right,
        RemoteDesktopMouseButton::Back => HelperMouseButton::Side,
        RemoteDesktopMouseButton::Forward => HelperMouseButton::Extra,
    };
    (button, spice_mouse_button_bit(button))
}

fn spice_mouse_button_bit(button: HelperMouseButton) -> u16 {
    match button {
        HelperMouseButton::Left => 1 << 0,
        HelperMouseButton::Middle => 1 << 1,
        HelperMouseButton::Right => 1 << 2,
        HelperMouseButton::WheelUp => 1 << 3,
        HelperMouseButton::WheelDown => 1 << 4,
        HelperMouseButton::Side => 1 << 5,
        HelperMouseButton::Extra => 1 << 6,
    }
}

fn spice_lock_key_bits(keys: RemoteDesktopLockKeys) -> u16 {
    (u16::from(keys.scroll_lock) * SPICE_SCROLL_LOCK_BIT)
        | (u16::from(keys.num_lock) * SPICE_NUM_LOCK_BIT)
        | (u16::from(keys.caps_lock) * SPICE_CAPS_LOCK_BIT)
}

fn spice_clipboard_format(format: RemoteDesktopClipboardFormat) -> Option<HelperClipboardFormat> {
    match format {
        RemoteDesktopClipboardFormat::ImagePng => Some(HelperClipboardFormat::ImagePng),
        RemoteDesktopClipboardFormat::ImageJpeg => Some(HelperClipboardFormat::ImageJpeg),
        RemoteDesktopClipboardFormat::ImageBmp => Some(HelperClipboardFormat::ImageBmp),
        RemoteDesktopClipboardFormat::ImageTiff => Some(HelperClipboardFormat::ImageTiff),
        RemoteDesktopClipboardFormat::ImageWebp
        | RemoteDesktopClipboardFormat::ImageGif
        | RemoteDesktopClipboardFormat::ImageSvg => None,
    }
}

fn preferred_clipboard_format(formats: &[HelperClipboardFormat]) -> Option<HelperClipboardFormat> {
    [
        HelperClipboardFormat::Utf8Text,
        HelperClipboardFormat::ImagePng,
        HelperClipboardFormat::ImageJpeg,
        HelperClipboardFormat::ImageBmp,
        HelperClipboardFormat::ImageTiff,
    ]
    .into_iter()
    .find(|format| formats.contains(format))
}

fn remote_clipboard_event(
    format: HelperClipboardFormat,
    data: &[u8],
) -> Option<RemoteDesktopHelperEvent> {
    if format == HelperClipboardFormat::Utf8Text {
        return std::str::from_utf8(data).ok().map(|text| {
            RemoteDesktopHelperEvent::ClipboardText {
                text: text.to_string(),
            }
        });
    }
    let format = match format {
        HelperClipboardFormat::ImagePng => RemoteDesktopClipboardFormat::ImagePng,
        HelperClipboardFormat::ImageJpeg => RemoteDesktopClipboardFormat::ImageJpeg,
        HelperClipboardFormat::ImageBmp => RemoteDesktopClipboardFormat::ImageBmp,
        HelperClipboardFormat::ImageTiff => RemoteDesktopClipboardFormat::ImageTiff,
        HelperClipboardFormat::Utf8Text | HelperClipboardFormat::FileList => return None,
    };
    Some(RemoteDesktopHelperEvent::ClipboardData {
        data: RemoteDesktopClipboardData::new(format, data.to_vec()),
    })
}

fn spice_set1_scancode(key: &RemoteDesktopKey) -> Option<u32> {
    let normalized = normalize_key_code(&key.code);
    match normalized.as_str() {
        "escape" | "esc" => Some(0x01),
        "backspace" => Some(0x0e),
        "tab" => Some(0x0f),
        "enter" | "return" => Some(0x1c),
        "space" | " " => Some(0x39),
        "shift" | "shiftleft" => Some(0x2a),
        "shiftright" => Some(0x36),
        "control" | "ctrl" | "controlleft" | "ctrlleft" => Some(0x1d),
        "controlright" | "ctrlright" => Some(0xe01d),
        "alt" | "altleft" => Some(0x38),
        "altright" | "altgraph" | "altgr" => Some(0xe038),
        "command" | "cmd" | "meta" | "super" | "win" | "windows" | "metaleft" | "superleft"
        | "winleft" => Some(0xe05b),
        "metaright" | "superright" | "winright" => Some(0xe05c),
        "capslock" | "caps_lock" => Some(0x3a),
        "numlock" | "num_lock" => Some(0x45),
        "scrolllock" | "scroll_lock" => Some(0x46),
        "printscreen" | "print" | "snapshot" => Some(0xe037),
        "contextmenu" | "context_menu" | "menu" | "apps" => Some(0xe05d),
        "delete" => Some(0xe053),
        "insert" => Some(0xe052),
        "home" => Some(0xe047),
        "end" => Some(0xe04f),
        "pageup" | "page_up" => Some(0xe049),
        "pagedown" | "page_down" => Some(0xe051),
        "arrowup" | "up" => Some(0xe048),
        "arrowdown" | "down" => Some(0xe050),
        "arrowleft" | "left" => Some(0xe04b),
        "arrowright" | "right" => Some(0xe04d),
        "numpad0" | "numpadinsert" => Some(0x52),
        "numpad1" | "numpadend" => Some(0x4f),
        "numpad2" | "numpaddown" => Some(0x50),
        "numpad3" | "numpadpagedown" => Some(0x51),
        "numpad4" | "numpadleft" => Some(0x4b),
        "numpad5" | "numpadclear" => Some(0x4c),
        "numpad6" | "numpadright" => Some(0x4d),
        "numpad7" | "numpadhome" => Some(0x47),
        "numpad8" | "numpadup" => Some(0x48),
        "numpad9" | "numpadpageup" => Some(0x49),
        "numpaddecimal" | "numpaddelete" => Some(0x53),
        "numpadadd" => Some(0x4e),
        "numpadsubtract" => Some(0x4a),
        "numpadmultiply" => Some(0x37),
        "numpaddivide" => Some(0xe035),
        "numpadenter" => Some(0xe01c),
        "f1" => Some(0x3b),
        "f2" => Some(0x3c),
        "f3" => Some(0x3d),
        "f4" => Some(0x3e),
        "f5" => Some(0x3f),
        "f6" => Some(0x40),
        "f7" => Some(0x41),
        "f8" => Some(0x42),
        "f9" => Some(0x43),
        "f10" => Some(0x44),
        "f11" => Some(0x57),
        "f12" => Some(0x58),
        _ => ascii_set1_scancode(&normalized),
    }
}

fn normalize_key_code(code: &str) -> String {
    if matches!(code, "\n" | "\r") {
        return "enter".to_string();
    }
    let normalized = code.trim().to_ascii_lowercase();
    if let Some(letter) = normalized.strip_prefix("key")
        && letter.len() == 1
        && letter.as_bytes()[0].is_ascii_lowercase()
    {
        return letter.to_string();
    }
    if let Some(digit) = normalized.strip_prefix("digit")
        && digit.len() == 1
        && digit.as_bytes()[0].is_ascii_digit()
    {
        return digit.to_string();
    }
    match normalized.as_str() {
        "enterkey" | "returnkey" | "newline" | "linefeed" | "carriagereturn" => "enter".to_string(),
        "keypadenter" | "keypad_enter" | "kpenter" | "kp_enter" | "num_enter" | "numpad_enter" => {
            "numpadenter".to_string()
        }
        "del" => "delete".to_string(),
        "pgup" => "pageup".to_string(),
        "pgdn" => "pagedown".to_string(),
        "minus" => "-".to_string(),
        "equal" => "=".to_string(),
        "bracketleft" => "[".to_string(),
        "bracketright" => "]".to_string(),
        "backslash" | "intlbackslash" => "\\".to_string(),
        "semicolon" => ";".to_string(),
        "quote" => "'".to_string(),
        "backquote" | "backtick" => "`".to_string(),
        "comma" => ",".to_string(),
        "period" => ".".to_string(),
        "slash" => "/".to_string(),
        _ => normalized,
    }
}

fn ascii_set1_scancode(code: &str) -> Option<u32> {
    Some(match code {
        "a" => 0x1e,
        "b" => 0x30,
        "c" => 0x2e,
        "d" => 0x20,
        "e" => 0x12,
        "f" => 0x21,
        "g" => 0x22,
        "h" => 0x23,
        "i" => 0x17,
        "j" => 0x24,
        "k" => 0x25,
        "l" => 0x26,
        "m" => 0x32,
        "n" => 0x31,
        "o" => 0x18,
        "p" => 0x19,
        "q" => 0x10,
        "r" => 0x13,
        "s" => 0x1f,
        "t" => 0x14,
        "u" => 0x16,
        "v" => 0x2f,
        "w" => 0x11,
        "x" => 0x2d,
        "y" => 0x15,
        "z" => 0x2c,
        "1" => 0x02,
        "2" => 0x03,
        "3" => 0x04,
        "4" => 0x05,
        "5" => 0x06,
        "6" => 0x07,
        "7" => 0x08,
        "8" => 0x09,
        "9" => 0x0a,
        "0" => 0x0b,
        "-" => 0x0c,
        "=" => 0x0d,
        "[" => 0x1a,
        "]" => 0x1b,
        "\\" => 0x2b,
        ";" => 0x27,
        "'" => 0x28,
        "`" => 0x29,
        "," => 0x33,
        "." => 0x34,
        "/" => 0x35,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_spice_helper_protocol::HelperTopologyMonitor;

    fn adapter(read_only: bool) -> SpiceRemoteDesktopAdapter {
        SpiceRemoteDesktopAdapter::new(
            RemoteDesktopSize {
                width: 800,
                height: 600,
            },
            RemoteDesktopMonitorLayout::default(),
            read_only,
        )
    }

    /// Writes a temporary file with `length` bytes of a fixed pattern.
    fn temp_file(name: &str, length: usize) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("oxideterm-spice-{name}-{}", std::process::id()));
        std::fs::write(&path, vec![0x5a_u8; length]).expect("temp file");
        path
    }

    #[test]
    fn pasted_files_stream_as_helper_transfers() {
        let mut adapter = adapter(false);
        let path = temp_file("upload", SPICE_FILE_TRANSFER_CHUNK + 1024);
        let requests = adapter.map_request(RemoteDesktopHelperRequest::ClipboardFiles {
            transfer_id: "t-1".into(),
            paths: vec![path],
        });
        assert!(matches!(
            requests.first(),
            Some(HelperRequest::FileTransferStart { size, .. }) if *size as usize == SPICE_FILE_TRANSFER_CHUNK + 1024
        ));
        let sent = requests
            .iter()
            .filter_map(|request| match request {
                HelperRequest::FileTransferData { data, .. } => Some(data.len()),
                _ => None,
            })
            .sum::<usize>();
        assert_eq!(sent, SPICE_FILE_TRANSFER_CHUNK);
        // The remaining bytes only follow once the guest accepts what it has.
        let (response, progress) = adapter.advance_upload(1, 0);
        assert!(matches!(
            response,
            Some(HelperRequest::FileTransferData { .. })
        ));
        assert!(matches!(
            progress,
            Some(RemoteDesktopHelperEvent::VncFileTransferProgress { .. })
        ));
    }

    #[test]
    fn completed_transfer_reports_finish_and_paths() {
        let mut adapter = adapter(false);
        let path = temp_file("complete", 8);
        adapter.map_request(RemoteDesktopHelperRequest::ClipboardFiles {
            transfer_id: "t-2".into(),
            paths: vec![path.clone()],
        });
        let actions = adapter.map_event(HelperEvent::FileTransferState {
            transfer_id: 1,
            state: HelperFileTransferState::Completed,
            accepted_bytes: 8,
            failure: None,
        });
        assert!(matches!(
            actions.response,
            Some(HelperRequest::FileTransferFinish { transfer_id: 1 })
        ));
        assert!(matches!(
            actions.shared_event,
            Some(RemoteDesktopHelperEvent::VncFileTransferCompleted { paths, .. }) if paths == vec![path]
        ));
    }

    #[test]
    fn refused_transfer_reports_remote_failure() {
        let mut adapter = adapter(false);
        let path = temp_file("refused", 8);
        adapter.map_request(RemoteDesktopHelperRequest::ClipboardFiles {
            transfer_id: "t-3".into(),
            paths: vec![path],
        });
        let actions = adapter.map_event(HelperEvent::FileTransferState {
            transfer_id: 1,
            state: HelperFileTransferState::Failed,
            accepted_bytes: 0,
            failure: None,
        });
        assert!(matches!(
            actions.shared_event,
            Some(RemoteDesktopHelperEvent::VncFileTransferFailed {
                kind: RemoteDesktopFileTransferFailureKind::Protocol,
                ..
            })
        ));
    }

    #[test]
    fn read_only_adapter_never_uploads_files() {
        let mut adapter = adapter(true);
        let path = temp_file("readonly", 8);
        assert!(
            adapter
                .map_request(RemoteDesktopHelperRequest::ClipboardFiles {
                    transfer_id: "t-4".into(),
                    paths: vec![path],
                })
                .is_empty()
        );
    }

    #[test]
    fn directories_are_skipped_without_failing_the_paste() {
        let mut adapter = adapter(false);
        let path = temp_file("mixed", 4);
        let requests = adapter.map_request(RemoteDesktopHelperRequest::ClipboardFiles {
            transfer_id: "t-5".into(),
            paths: vec![std::env::temp_dir(), path],
        });
        assert_eq!(
            requests
                .iter()
                .filter(|request| matches!(request, HelperRequest::FileTransferStart { .. }))
                .count(),
            1
        );
    }

    #[test]
    fn read_only_blocks_user_and_tool_writes() {
        let mut adapter = SpiceRemoteDesktopAdapter::new(
            RemoteDesktopSize {
                width: 800,
                height: 600,
            },
            RemoteDesktopMonitorLayout::default(),
            true,
        );
        assert!(
            adapter
                .map_request(RemoteDesktopHelperRequest::MouseButton {
                    button: RemoteDesktopMouseButton::Left,
                    state: RemoteDesktopMouseButtonState::Pressed
                })
                .is_empty()
        );
        assert!(
            adapter
                .map_request(RemoteDesktopHelperRequest::PasteText {
                    text: "private text".into()
                })
                .is_empty()
        );
        assert!(
            adapter
                .map_tool_request(HelperRequest::PointerMotion {
                    dx: 10,
                    dy: 20,
                    buttons: 0
                })
                .is_none()
        );
        assert!(matches!(
            adapter
                .map_request(RemoteDesktopHelperRequest::Close)
                .as_slice(),
            [HelperRequest::Close]
        ));
    }

    #[test]
    fn absolute_pointer_requests_need_the_negotiated_mode_and_layout() {
        let mut composer = crate::frame::SpiceFrameComposer::default();
        composer.observe_topology(&HelperEvent::Topology {
            connection_generation: 1,
            graphics_epoch: 1,
            display_channel_id: 0,
            maximum_allowed: 1,
            monitors: vec![HelperTopologyMonitor {
                id: 0,
                surface_id: 0,
                width: 1024,
                height: 768,
                x: 0,
                y: 0,
                flags: 0,
            }],
        });
        let mut adapter = SpiceRemoteDesktopAdapter::new(
            RemoteDesktopSize {
                width: 1024,
                height: 768,
            },
            RemoteDesktopMonitorLayout::default(),
            false,
        );
        assert!(
            adapter
                .map_request(RemoteDesktopHelperRequest::MouseMove { x: 400, y: 300 })
                .is_empty(),
            "an unnegotiated mode must not produce pointer requests"
        );
        adapter.map_event(HelperEvent::MouseMode {
            mode: HelperMouseMode::Client,
        });
        assert!(
            adapter
                .map_request(RemoteDesktopHelperRequest::MouseMove { x: 400, y: 300 })
                .is_empty(),
            "absolute coordinates are meaningless before the layout is known"
        );
        adapter.set_display_layout(composer.layout().clone());
        assert!(matches!(
            adapter
                .map_request(RemoteDesktopHelperRequest::MouseMove { x: 400, y: 300 })
                .as_slice(),
            [HelperRequest::PointerPosition {
                x: 400,
                y: 300,
                display_id: 0,
                ..
            }]
        ));
        assert!(
            adapter
                .map_request(RemoteDesktopHelperRequest::MouseMove { x: 2000, y: 300 })
                .is_empty(),
            "positions outside every display must not be sent"
        );
    }

    #[test]
    fn server_motion_uses_only_confirmed_relative_input_and_primary_selection_is_ignored() {
        let mut adapter = SpiceRemoteDesktopAdapter::new(
            RemoteDesktopSize {
                width: 800,
                height: 600,
            },
            RemoteDesktopMonitorLayout::default(),
            false,
        );
        assert!(
            adapter
                .map_tool_request(HelperRequest::PointerMotion {
                    dx: 10,
                    dy: 20,
                    buttons: 0
                })
                .is_none()
        );
        adapter.map_event(HelperEvent::MouseMode {
            mode: HelperMouseMode::Server,
        });
        assert!(
            adapter
                .map_request(RemoteDesktopHelperRequest::MouseMove { x: 200, y: 300 })
                .is_empty()
        );
        assert!(matches!(
            adapter.map_tool_request(HelperRequest::PointerMotion {
                dx: 10,
                dy: 20,
                buttons: 0
            }),
            Some(HelperRequest::PointerMotion {
                dx: 10,
                dy: 20,
                buttons: 0
            })
        ));
        let ignored = adapter.map_event(HelperEvent::ClipboardData {
            selection: HelperClipboardSelection::Primary,
            format: HelperClipboardFormat::Utf8Text,
            data: b"selection".to_vec(),
        });
        assert!(ignored.shared_event.is_none());
        let copied = adapter.map_event(HelperEvent::ClipboardData {
            selection: HelperClipboardSelection::Clipboard,
            format: HelperClipboardFormat::Utf8Text,
            data: b"copied".to_vec(),
        });
        assert!(
            matches!(copied.shared_event, Some(RemoteDesktopHelperEvent::ClipboardText { text }) if text == "copied")
        );
    }
}
