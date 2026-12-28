// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_remote_desktop::{
    VideoCodec, VideoDecodeBackend as Backend, VideoDecodePreference as Mode,
    VideoDecodeState as State, VideoDecodeStatus as Status,
};

#[derive(Default)]
pub(super) struct DecodeSession {
    default: Mode,
    temporary: Option<Mode>,
    request: u64,
    pub(super) status: Status,
    pub(super) menu_open: bool,
    pub(super) anchor: Option<oxideterm_gpui_ui::select::OverlayAnchor>,
}

pub(super) struct DecodeDiagnostic {
    pub(super) state_label: String,
    pub(super) tone: oxideterm_gpui_ui::StatusTone,
    pub(super) backend_codec: Option<String>,
    pub(super) counters: Option<String>,
}

impl DecodeSession {
    pub(super) fn accept(&mut self, status: Status) -> bool {
        if status.request_id != self.request
            || status.preference != self.status.preference
            || status == self.status
        {
            return false;
        }
        self.status = status;
        self.menu_open
    }

    pub(super) fn choice(&self) -> Option<Mode> {
        self.temporary
    }

    pub(super) fn needs_attention(&self) -> bool {
        matches!(
            self.status.state,
            State::Unavailable | State::ResourceLimit | State::Failed | State::ReconnectRequired
        )
    }

    pub(super) fn diagnostic(&self, i18n: &oxideterm_i18n::I18n) -> DecodeDiagnostic {
        let s = self.status;
        let (state_key, tone) = match s.state {
            State::Idle => (
                "remote_desktop.decode_idle",
                oxideterm_gpui_ui::StatusTone::Neutral,
            ),
            State::WaitingForKeyframe => (
                "remote_desktop.decode_wait",
                oxideterm_gpui_ui::StatusTone::Warning,
            ),
            State::Unavailable => (
                "remote_desktop.decode_unavailable",
                oxideterm_gpui_ui::StatusTone::Error,
            ),
            State::ResourceLimit => (
                "remote_desktop.decode_limit",
                oxideterm_gpui_ui::StatusTone::Error,
            ),
            State::Failed => (
                "remote_desktop.decode_failed",
                oxideterm_gpui_ui::StatusTone::Error,
            ),
            State::ReconnectRequired => (
                "remote_desktop.decode_reconnect",
                oxideterm_gpui_ui::StatusTone::Warning,
            ),
            State::Active => (
                "remote_desktop.decode_active",
                oxideterm_gpui_ui::StatusTone::Success,
            ),
        };
        let (backend_codec, counters) = if s.backend != Backend::Idle {
            // Use the actual decoder engine name (matching VideoToolbox/D3D11/VA-API)
            // rather than the "Software only" policy label, since CPU decoding can also
            // be active as a fallback under Automatic or Prefer hardware policies.
            let backend = match s.backend {
                Backend::VideoToolbox => "VideoToolbox".to_owned(),
                Backend::D3d11 => "D3D11".to_owned(),
                Backend::Vaapi => "VA-API".to_owned(),
                Backend::Nvdec => "NVDEC".to_owned(),
                Backend::V4l2 => "V4L2".to_owned(),
                Backend::Software => "CPU".to_owned(),
                Backend::Mixed => i18n.t("remote_desktop.decode_mixed"),
                Backend::Idle => unreachable!(),
            };
            let codec = match s.codec {
                Some(VideoCodec::H264) => Some("H.264"),
                Some(VideoCodec::Mjpeg) => Some("MJPEG"),
                Some(VideoCodec::Vp8) => Some("VP8"),
                Some(VideoCodec::Vp9) => Some("VP9"),
                Some(VideoCodec::H265) => Some("H.265"),
                None => None,
            };
            let backend_codec = match codec {
                Some(codec) => format!("{backend} · {codec}"),
                None => backend,
            };
            let counters = format!(
                "GPU {} · CPU {} · {} {}",
                s.hardware_frames,
                s.software_frames,
                i18n.t("remote_desktop.decode_fallbacks"),
                s.fallbacks
            );
            (Some(backend_codec), Some(counters))
        } else {
            (None, None)
        };
        DecodeDiagnostic {
            state_label: i18n.t(state_key),
            tone,
            backend_codec,
            counters,
        }
    }
}

impl RemoteDesktopSessionEntity {
    fn effective_decode_preference(&self) -> Mode {
        self.decode
            .temporary
            .or(self.profile.session_options.video_decode)
            .unwrap_or(self.decode.default)
    }

    pub(super) fn worker_profile(&mut self) -> RemoteDesktopConnectionProfile {
        let mut profile = self.profile.clone();
        let preference = self.effective_decode_preference();
        self.decode.request = 0;
        self.decode.status = Status {
            preference,
            ..Default::default()
        };
        profile.session_options.video_decode = Some(preference);
        profile
    }

    pub(super) fn decode_available(&self) -> bool {
        self.provider.capabilities.hardware_video_decode
            && self.state.status() == RemoteDesktopSessionStatus::Connected
    }

    pub fn set_default_decode_preference(&mut self, value: Mode, cx: &mut Context<Self>) {
        self.decode.default = value;
        self.update_decode_policy(cx);
    }

    pub(super) fn choose_decode(&mut self, value: Option<Mode>, cx: &mut Context<Self>) {
        self.decode.temporary = value;
        self.update_decode_policy(cx);
        cx.notify();
    }

    fn update_decode_policy(&mut self, cx: &mut Context<Self>) {
        let preference = self.effective_decode_preference();
        if self.worker.is_none()
            || !self.provider.capabilities.hardware_video_decode
            || self.decode.status.preference == preference
        {
            return;
        }
        self.decode.request = self.decode.request.saturating_add(1);
        let request_id = self.decode.request;
        let accepted = self.provider.capabilities.dynamic_video_decode
            && self.try_send_request(RemoteDesktopHelperRequest::SetVideoDecodePreference {
                request_id,
                preference,
            });
        self.decode.status.preference = preference;
        self.decode.status.state = if accepted {
            State::WaitingForKeyframe
        } else {
            State::ReconnectRequired
        };
        cx.notify();
    }
}

impl RemoteDesktopWorkspaceEntity {
    pub fn sync_decode_preference(&self, mode: Mode, cx: &mut App) {
        for session in self.sessions.values() {
            session.update(cx, |session, cx| {
                session.set_default_decode_preference(mode, cx)
            });
        }
    }
}
