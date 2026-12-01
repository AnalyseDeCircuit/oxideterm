// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::Image;

pub(super) const CLIPBOARD_KIND_FILES: u8 = 1;
pub(super) const CLIPBOARD_KIND_IMAGE: u8 = 2;
pub(super) const CLIPBOARD_KIND_TEXT: u8 = 3;

impl RemoteDesktopSessionEntity {
    fn local_file_clipboard_sync_enabled(&self) -> bool {
        // Only RDP supports passive file clipboard advertisement without starting a transfer.
        self.profile.protocol == RemoteDesktopProtocol::Rdp
            && self.profile.session_options.clipboard.files
            && self.provider.capabilities.clipboard_files
    }

    fn local_image_clipboard_sync_enabled(&self) -> bool {
        self.profile.session_options.clipboard.images
            && self.provider.capabilities.clipboard_data
            && (self.profile.protocol != RemoteDesktopProtocol::Vnc
                || self
                    .state
                    .snapshot()
                    .negotiated_capabilities
                    .as_ref()
                    .is_some_and(|capabilities| {
                        capabilities.extended_clipboard == NegotiatedCapabilityStatus::Supported
                            && capabilities
                                .extended_clipboard_formats
                                .iter()
                                .any(|format| format == "dib-v5")
                    }))
    }

    fn local_text_clipboard_sync_enabled(&self) -> bool {
        self.profile.session_options.clipboard.text && self.provider.capabilities.clipboard_text
    }

    fn local_clipboard_sync_enabled(&self) -> bool {
        !self.profile.read_only
            && (self.local_file_clipboard_sync_enabled()
                || self.local_image_clipboard_sync_enabled()
                || self.local_text_clipboard_sync_enabled())
    }

    pub(super) fn bind_local_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.local_clipboard_sync_enabled() || self.clipboard_activation.is_some() {
            return;
        }
        self.clipboard_activation =
            Some(cx.observe_window_activation(window, |session, window, cx| {
                if window.is_window_active() {
                    session.sync_local_clipboard(cx);
                }
            }));
        if window.is_window_active() {
            self.sync_local_clipboard(cx);
        }
    }

    /// Forgets the position the local pointer was last seen at. The next move
    /// after re-entering the surface must not produce a jump-sized delta.
    pub(super) fn reset_local_pointer(&mut self) {
        self.local_pointer_position = None;
    }

    pub(super) fn sync_local_clipboard(&mut self, cx: &App) {
        if !self.local_clipboard_sync_enabled()
            || !self.ui_frame_visible
            || self.worker.is_none()
            || self.state.snapshot().status != RemoteDesktopSessionStatus::Connected
        {
            return;
        }
        let revision = cx.clipboard_sequence_number();
        let Some(item) = cx.read_from_clipboard() else {
            self.last_synced_clipboard = None;
            return;
        };

        if let Some(paths) = remote_desktop_clipboard_paths_from_item(&item) {
            if self.local_file_clipboard_sync_enabled() {
                let fingerprint = (CLIPBOARD_KIND_FILES, gpui::hash(&paths), revision);
                if self.last_synced_clipboard == Some(fingerprint) {
                    return;
                }
                // Advertise files before the remote context menu opens, without injecting a paste key.
                // Recopying a path is a new offer; revisiting the same clipboard revision is not.
                self.last_synced_clipboard = Some(fingerprint);
                self.send_request(RemoteDesktopHelperRequest::ClipboardFiles {
                    transfer_id: uuid::Uuid::new_v4().to_string(),
                    paths,
                });
            }
            // External paths must not fall through to text synchronization.
            return;
        }

        if let Some(data) = remote_desktop_clipboard_data_from_item(&item) {
            if self.local_image_clipboard_sync_enabled() {
                let fingerprint = (
                    CLIPBOARD_KIND_IMAGE,
                    gpui::hash(&(data.format, &data.bytes)),
                    revision,
                );
                if self.last_synced_clipboard == Some(fingerprint) {
                    return;
                }
                self.last_synced_clipboard = Some(fingerprint);
                self.send_request(RemoteDesktopHelperRequest::ClipboardData { data });
            }
            return;
        }

        if self.local_text_clipboard_sync_enabled()
            && let Some(text) = item.text()
            && !text.is_empty()
        {
            let fingerprint = (CLIPBOARD_KIND_TEXT, gpui::hash(&text), revision);
            if self.last_synced_clipboard == Some(fingerprint) {
                return;
            }
            self.last_synced_clipboard = Some(fingerprint);
            self.send_request(RemoteDesktopHelperRequest::ClipboardText { text });
            return;
        }

        self.last_synced_clipboard = None;
    }
}

pub(super) fn remote_desktop_clipboard_data_from_item(
    item: &ClipboardItem,
) -> Option<RemoteDesktopClipboardData> {
    item.entries().iter().find_map(|entry| {
        let ClipboardEntry::Image(image) = entry else {
            return None;
        };
        if image.bytes.is_empty() {
            return None;
        }
        let format = remote_desktop_clipboard_format_from_gpui(image.format)?;
        Some(RemoteDesktopClipboardData::new(format, image.bytes.clone()))
    })
}

pub(super) fn remote_desktop_clipboard_paths_from_item(
    item: &ClipboardItem,
) -> Option<Vec<std::path::PathBuf>> {
    let paths = item.entries().iter().find_map(|entry| {
        let ClipboardEntry::ExternalPaths(paths) = entry else {
            return None;
        };
        Some(paths.paths().to_vec())
    })?;
    (!paths.is_empty()).then_some(paths)
}

pub(super) fn remote_desktop_clipboard_item_from_data(
    data: RemoteDesktopClipboardData,
) -> Option<ClipboardItem> {
    if data.bytes.is_empty() {
        return None;
    }
    let format = gpui_image_format_from_remote_desktop(data.format)?;
    Some(ClipboardItem::new_image(&Image::from_bytes(
        format, data.bytes,
    )))
}

pub(super) fn remote_desktop_clipboard_format_from_gpui(
    format: ImageFormat,
) -> Option<RemoteDesktopClipboardFormat> {
    Some(match format {
        ImageFormat::Png => RemoteDesktopClipboardFormat::ImagePng,
        ImageFormat::Jpeg => RemoteDesktopClipboardFormat::ImageJpeg,
        ImageFormat::Webp => RemoteDesktopClipboardFormat::ImageWebp,
        ImageFormat::Gif => RemoteDesktopClipboardFormat::ImageGif,
        ImageFormat::Svg => RemoteDesktopClipboardFormat::ImageSvg,
        ImageFormat::Bmp => RemoteDesktopClipboardFormat::ImageBmp,
        ImageFormat::Tiff => RemoteDesktopClipboardFormat::ImageTiff,
        // The remote-desktop protocol model does not currently advertise ICO or Netpbm.
        ImageFormat::Ico | ImageFormat::Pnm => return None,
    })
}

pub(super) fn gpui_image_format_from_remote_desktop(
    format: RemoteDesktopClipboardFormat,
) -> Option<ImageFormat> {
    Some(match format {
        RemoteDesktopClipboardFormat::ImagePng => ImageFormat::Png,
        RemoteDesktopClipboardFormat::ImageJpeg => ImageFormat::Jpeg,
        RemoteDesktopClipboardFormat::ImageWebp => ImageFormat::Webp,
        RemoteDesktopClipboardFormat::ImageGif => ImageFormat::Gif,
        RemoteDesktopClipboardFormat::ImageSvg => ImageFormat::Svg,
        RemoteDesktopClipboardFormat::ImageBmp => ImageFormat::Bmp,
        RemoteDesktopClipboardFormat::ImageTiff => ImageFormat::Tiff,
    })
}

pub(super) fn remote_desktop_protocol_chip(
    tokens: &ThemeTokens,
    protocol: RemoteDesktopProtocol,
) -> gpui::Div {
    let label = match protocol {
        RemoteDesktopProtocol::Rdp => "RDP",
        RemoteDesktopProtocol::Vnc => "VNC",
        RemoteDesktopProtocol::Spice => "SPICE",
    };

    div()
        .h(px(20.0))
        .px(px(tokens.spacing.two))
        .flex()
        .items_center()
        .rounded(px(tokens.radii.sm))
        .bg(rgba((tokens.ui.accent << 8) | 0x1f))
        .text_size(px(tokens.metrics.ui_text_xs))
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(rgb(tokens.ui.accent))
        .child(label)
}

pub(super) fn remote_desktop_view_only_chip(
    tokens: &ThemeTokens,
    label: impl Into<String>,
    icon: gpui::AnyElement,
) -> gpui::Div {
    div()
        .flex_none()
        .h(px(20.0))
        .px(px(tokens.spacing.one + 2.0))
        .flex()
        .items_center()
        .gap(px(4.0))
        .rounded(px(tokens.radii.sm))
        .border_1()
        .border_color(rgba((tokens.ui.warning << 8) | 0x4d))
        .bg(rgba((tokens.ui.warning << 8) | 0x1a))
        .text_size(px(tokens.metrics.ui_text_xs))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(rgb(tokens.ui.warning))
        .child(icon)
        .child(label.into())
}

pub(super) fn remote_desktop_footer_status_label(
    tokens: &ThemeTokens,
    label: impl Into<String>,
) -> gpui::Div {
    div()
        .min_w(px(0.0))
        .flex_shrink_1()
        .h(px(24.0))
        .px(px(tokens.spacing.one))
        .flex()
        .items_center()
        .text_size(px(tokens.metrics.ui_text_xs))
        .text_color(rgb(tokens.ui.text_muted))
        .child(div().min_w(px(0.0)).truncate().child(label.into()))
}
