// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reason codes: why a title is remuxed or transcoded instead of played as it is. The codes are part of the contract
//! (`PlaybackReason.code`): apps may show them, logs quote them.

use serde::{Deserialize, Serialize};

/// Why a file can't play as it is. The wire name is the stable code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReasonCode {
    /// The client asked for a conversion.
    #[serde(rename = "forced")]
    Forced,
    /// The owner turned direct play off.
    #[serde(rename = "direct-play-off")]
    DirectPlayOff,
    /// The player can't open this kind of file (or this mix of codecs in it).
    #[serde(rename = "container")]
    Container,
    /// The player can't decode the picture.
    #[serde(rename = "video-codec")]
    VideoCodec,
    /// The picture's codec tag is not one the player takes (HEVC stored as hev1 for Apple players).
    #[serde(rename = "video-tag")]
    VideoTag,
    /// More lines than the device, the viewer's choice or the server allows.
    #[serde(rename = "video-height")]
    VideoHeight,
    /// More data than the connection or the limits allow.
    #[serde(rename = "video-bitrate")]
    VideoBitrate,
    /// A colour depth the decoder can't show.
    #[serde(rename = "video-depth")]
    VideoDepth,
    /// HDR the display can't show.
    #[serde(rename = "video-range")]
    VideoRange,
    /// The player doesn't deinterlace.
    #[serde(rename = "interlaced")]
    Interlaced,
    /// The player can't decode this sound.
    #[serde(rename = "audio-codec")]
    AudioCodec,
    /// More channels than the player takes.
    #[serde(rename = "audio-channels")]
    AudioChannels,
    /// The player can't switch sound tracks inside a file.
    #[serde(rename = "audio-track")]
    AudioTrack,
    /// This subtitle needs HLS or burning in.
    #[serde(rename = "subtitle")]
    Subtitle,
    /// A sound-only file: nothing to decide on.
    #[serde(rename = "no-video")]
    NoVideo,
    /// Burned-in subtitles were asked for.
    #[serde(rename = "burn-subtitle")]
    BurnSubtitle,
    /// The picture can't be carried in HLS for this device.
    #[serde(rename = "hls-video-codec")]
    HlsVideoCodec,
    /// The device doesn't take rewrapped (HLS) streams.
    #[serde(rename = "remux-unavailable")]
    RemuxUnavailable,
    /// A film in several files plays as one stream.
    #[serde(rename = "split-file")]
    SplitFile,
    /// Another video stream of the file was chosen.
    #[serde(rename = "video-track")]
    VideoTrack,
    /// A 3D picture shown as 2D.
    #[serde(rename = "flatten-3d")]
    Flatten3d,
    /// More data than viewers away from home are allowed.
    #[serde(rename = "remote-limit")]
    RemoteLimit,
    /// Robust streaming is on and the file holds more than the connection comfortably carries.
    #[serde(rename = "robust-stream")]
    RobustStream,
    /// The decoder doesn't play this codec profile. (New in the Rust server: the device now lists profiles.)
    #[serde(rename = "video-profile")]
    VideoProfile,
    /// The decoder's level is below the picture's. (New: the device now lists a highest level.)
    #[serde(rename = "video-level")]
    VideoLevel,
    /// The frame rate is above what the decoder takes at this size. (New: the device now lists modes.)
    #[serde(rename = "video-framerate")]
    VideoFramerate,
    /// A sample rate or bit depth of the sound the device can't take. (New: the device now lists them.)
    #[serde(rename = "audio-format")]
    AudioFormat,
}

impl ReasonCode {
    /// Every code, in the order the documentation lists them.
    pub const ALL: [ReasonCode; 27] = [
        ReasonCode::Forced,
        ReasonCode::DirectPlayOff,
        ReasonCode::Container,
        ReasonCode::VideoCodec,
        ReasonCode::VideoTag,
        ReasonCode::VideoHeight,
        ReasonCode::VideoBitrate,
        ReasonCode::VideoDepth,
        ReasonCode::VideoRange,
        ReasonCode::Interlaced,
        ReasonCode::AudioCodec,
        ReasonCode::AudioChannels,
        ReasonCode::AudioTrack,
        ReasonCode::Subtitle,
        ReasonCode::NoVideo,
        ReasonCode::BurnSubtitle,
        ReasonCode::HlsVideoCodec,
        ReasonCode::RemuxUnavailable,
        ReasonCode::SplitFile,
        ReasonCode::VideoTrack,
        ReasonCode::Flatten3d,
        ReasonCode::RemoteLimit,
        ReasonCode::RobustStream,
        ReasonCode::VideoProfile,
        ReasonCode::VideoLevel,
        ReasonCode::VideoFramerate,
        ReasonCode::AudioFormat,
    ];

    /// The stable name, as sent in `PlaybackReason.code`.
    pub fn as_str(self) -> &'static str {
        match self {
            ReasonCode::Forced => "forced",
            ReasonCode::DirectPlayOff => "direct-play-off",
            ReasonCode::Container => "container",
            ReasonCode::VideoCodec => "video-codec",
            ReasonCode::VideoTag => "video-tag",
            ReasonCode::VideoHeight => "video-height",
            ReasonCode::VideoBitrate => "video-bitrate",
            ReasonCode::VideoDepth => "video-depth",
            ReasonCode::VideoRange => "video-range",
            ReasonCode::Interlaced => "interlaced",
            ReasonCode::AudioCodec => "audio-codec",
            ReasonCode::AudioChannels => "audio-channels",
            ReasonCode::AudioTrack => "audio-track",
            ReasonCode::Subtitle => "subtitle",
            ReasonCode::NoVideo => "no-video",
            ReasonCode::BurnSubtitle => "burn-subtitle",
            ReasonCode::HlsVideoCodec => "hls-video-codec",
            ReasonCode::RemuxUnavailable => "remux-unavailable",
            ReasonCode::SplitFile => "split-file",
            ReasonCode::VideoTrack => "video-track",
            ReasonCode::Flatten3d => "flatten-3d",
            ReasonCode::RemoteLimit => "remote-limit",
            ReasonCode::RobustStream => "robust-stream",
            ReasonCode::VideoProfile => "video-profile",
            ReasonCode::VideoLevel => "video-level",
            ReasonCode::VideoFramerate => "video-framerate",
            ReasonCode::AudioFormat => "audio-format",
        }
    }
}

/// A reason as the contract sends it: a stable code and the same in plain words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanReason {
    /// A stable name, for programs.
    pub code: ReasonCode,
    /// The same in plain words, fit to show.
    pub detail: String,
}

impl PlanReason {
    /// A reason with its standard words.
    pub fn new(code: ReasonCode) -> Self {
        Self { code, detail: crate::plan::explain::reason_text(code).to_string() }
    }
}
