// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! The host negotiates policy and observes outcomes. No decoder implementation
//! or platform SDK is reachable through the wire types.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum VideoDecodePreference {
    #[default]
    Auto,
    PreferHardware,
    Software,
}

impl VideoDecodePreference {
    pub const ALL: [Self; 3] = [Self::Auto, Self::PreferHardware, Self::Software];

    pub fn label_key(self) -> &'static str {
        match self {
            Self::Auto => "remote_desktop.decode_auto",
            Self::PreferHardware => "remote_desktop.decode_hardware",
            Self::Software => "remote_desktop.decode_software",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum VideoDecodeBackend {
    #[default]
    Idle,
    Software,
    VideoToolbox,
    D3d11,
    Vaapi,
    Nvdec,
    V4l2,
    Mixed,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum VideoDecodeState {
    #[default]
    Idle,
    WaitingForKeyframe,
    Active,
    Unavailable,
    ResourceLimit,
    Failed,
    ReconnectRequired,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum VideoCodec {
    H264,
    Mjpeg,
    Vp8,
    Vp9,
    H265,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDecodeStatus {
    pub request_id: u64,
    pub preference: VideoDecodePreference,
    pub backend: VideoDecodeBackend,
    pub state: VideoDecodeState,
    pub codec: Option<VideoCodec>,
    pub hardware_frames: u64,
    pub software_frames: u64,
    pub fallbacks: u64,
}
