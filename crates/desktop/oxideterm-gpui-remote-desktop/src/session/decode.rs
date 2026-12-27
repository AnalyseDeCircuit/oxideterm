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

    pub(super) fn diagnostic(&self, i18n: &oxideterm_i18n::I18n) -> Vec<String> {
        let s = self.status;
        let state = match s.state {
            State::Idle => "remote_desktop.decode_idle",
            State::WaitingForKeyframe => "remote_desktop.decode_wait",
            State::Unavailable => "remote_desktop.decode_unavailable",
            State::ResourceLimit => "remote_desktop.decode_limit",
            State::Failed => "remote_desktop.decode_failed",
            State::ReconnectRequired => "remote_desktop.decode_reconnect",
            State::Active => "remote_desktop.decode_active",
        };
        let mut labels = vec![i18n.t(state)];
        if s.backend != Backend::Idle {
            let backend = match s.backend {
                Backend::VideoToolbox => "VideoToolbox".to_owned(),
                Backend::D3d11 => "D3D11".to_owned(),
                Backend::Vaapi => "VA-API".to_owned(),
                Backend::Nvdec => "NVDEC".to_owned(),
                Backend::V4l2 => "V4L2".to_owned(),
                Backend::Software => i18n.t("remote_desktop.decode_software"),
                Backend::Mixed => i18n.t("remote_desktop.decode_mixed"),
                Backend::Idle => unreachable!(),
            };
            let codec = match s.codec {
                Some(VideoCodec::H264) => "H.264",
                Some(VideoCodec::Mjpeg) => "MJPEG",
                Some(VideoCodec::Vp8) => "VP8",
                Some(VideoCodec::Vp9) => "VP9",
                Some(VideoCodec::H265) => "H.265",
                None => "",
            };
            labels.push(format!("{backend}  {codec}"));
            labels.push(format!(
                "GPU {}  ·  CPU {}  ·  {} {}",
                s.hardware_frames,
                s.software_frames,
                i18n.t("remote_desktop.decode_fallbacks"),
                s.fallbacks
            ));
        }
        labels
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
