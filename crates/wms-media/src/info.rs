// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a media file holds, in the server's own words. Every reader (ffprobe, the Rust header readers) fills this, and
//! everything after the probe (scanning, the guard, the playback plan) reads only this. It is stored as JSON in
//! `media_files.probe`, so a field may be added but never renamed without a migration.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// A probed file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaInfo {
    /// FFmpeg's container names, as ffprobe gives them: "matroska,webm", "mov,mp4,m4a,3gp,3g2,mj2", "mpegts".
    pub container: String,
    /// Length. None when the file doesn't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<i64>,
    /// Bits per second of the whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<i64>,
    /// Size in bytes, as the probe saw it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<i64>,
    /// The file's own tags (title, artist, album...), with lower-case keys.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tags: BTreeMap<String, String>,
    /// In file order.
    #[serde(default)]
    pub streams: Vec<StreamInfo>,
    /// In time order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<Chapter>,
    /// Whether any stream or the container says it's encrypted (the guard refuses it).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub encrypted: bool,
}

/// What a stream carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StreamKind {
    /// Pictures.
    Video,
    /// Sound.
    Audio,
    /// Subtitles, text or pictures.
    Subtitle,
    /// Fonts and other attachments.
    Attachment,
    /// Anything else.
    Data,
}

/// HDR formats, as the playback contract names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hdr {
    /// SMPTE ST 2084 with static metadata.
    Hdr10,
    /// HDR10 with dynamic metadata.
    Hdr10Plus,
    /// Hybrid log-gamma.
    Hlg,
    /// Dolby Vision, with its profile and whether a compatible base layer is there.
    DolbyVision,
}

/// How a stereo 3D picture is packed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stereo3d {
    /// Left and right side by side.
    SideBySide,
    /// Left above right.
    TopBottom,
    /// Multi-view (MV-HEVC, MVC).
    MultiView,
}

/// One stream of a file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamInfo {
    /// FFmpeg's index of it in the file.
    pub index: u32,
    /// What it carries.
    pub kind: StreamKind,
    /// FFmpeg's codec name, lower case: h264, hevc, aac, subrip, hdmv_pgs_subtitle.
    pub codec: String,
    /// The codec tag (hvc1, hev1, avc1), lower case. Empty when none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub codec_tag: String,
    /// FFmpeg's profile name (Main 10, High).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// FFmpeg's level number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<i32>,
    /// Bits per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<i64>,
    /// BCP 47 or ISO 639-2 as the file has it; normalised by the reader to ISO 639-2/B when it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The stream's own title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Marked default.
    #[serde(default)]
    pub default: bool,
    /// Marked forced.
    #[serde(default)]
    pub forced: bool,
    /// For the hard of hearing (SDH), or audio description for sound.
    #[serde(default)]
    pub accessibility: bool,
    /// Marked for the hard of hearing.
    #[serde(default)]
    pub hearing_impaired: bool,
    /// Marked as commentary.
    #[serde(default)]
    pub commentary: bool,
    /// Picture facts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video: Option<VideoFacts>,
    /// Sound facts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioFacts>,
    /// For attachments: its file name and type.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
}

/// Facts about a picture stream.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoFacts {
    /// Coded size.
    pub width: u32,
    /// Coded size.
    pub height: u32,
    /// Sample aspect ratio, as "num:den". None means square.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_aspect: Option<String>,
    /// Frames per second as a fraction (num, den).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<(u32, u32)>,
    /// FFmpeg pixel format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_format: Option<String>,
    /// Bits per sample: 8, 10, 12.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit_depth: Option<u8>,
    /// Interlaced, from the field order.
    #[serde(default)]
    pub interlaced: bool,
    /// Colour transfer (smpte2084, arib-std-b67, bt709).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_transfer: Option<String>,
    /// Colour primaries (bt2020, bt709).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_primaries: Option<String>,
    /// Colour range: tv or pc.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color_range: Option<String>,
    /// HDR formats present; Dolby Vision can sit beside HDR10.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hdr: Vec<Hdr>,
    /// Dolby Vision profile (5, 7, 8, 10) and compatibility id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dolby_vision: Option<(u8, u8)>,
    /// Stereo 3D packing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stereo: Option<Stereo3d>,
    /// A cover picture (attached_pic), not a video.
    #[serde(default)]
    pub still: bool,
    /// Closed captions carried inside the picture.
    #[serde(default)]
    pub closed_captions: bool,
    /// Rotation in degrees from the display matrix.
    #[serde(default)]
    pub rotation: i32,
    /// The average frame rate differs from the nominal one by more than 1 percent (a variable frame rate).
    #[serde(default)]
    pub variable_frame_rate: bool,
    /// Mastering display colours and luminance in the form an x265 encoder asks for (`G(..)B(..)R(..)WP(..)L(..)`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mastering_display: Option<String>,
    /// Content light level as `max_content,max_average`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_light: Option<String>,
}

/// Facts about a sound stream.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioFacts {
    /// Channel count.
    pub channels: u32,
    /// FFmpeg's layout name (5.1(side)).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// Samples per second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
    /// Bits per sample.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bit_depth: Option<u8>,
    /// Object sound (Atmos in E-AC-3 or TrueHD, DTS:X).
    #[serde(default)]
    pub objects: bool,
    /// The file marks this track as a commentary.
    #[serde(default)]
    pub commentary: bool,
    /// The file marks this track as the original language.
    #[serde(default)]
    pub original: bool,
}

/// A chapter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    /// Start.
    pub start_ms: i64,
    /// End.
    pub end_ms: i64,
    /// Its title, if it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

impl MediaInfo {
    /// The main picture: the first video stream that isn't a cover.
    pub fn video(&self) -> Option<&StreamInfo> {
        self.streams.iter().find(|s| s.kind == StreamKind::Video && !s.video.as_ref().is_some_and(|v| v.still))
    }

    /// Sound streams, in file order.
    pub fn audio(&self) -> impl Iterator<Item = &StreamInfo> {
        self.streams.iter().filter(|s| s.kind == StreamKind::Audio)
    }

    /// Subtitle streams, in file order.
    pub fn subtitles(&self) -> impl Iterator<Item = &StreamInfo> {
        self.streams.iter().filter(|s| s.kind == StreamKind::Subtitle)
    }

    /// The embedded cover picture, if any.
    pub fn cover(&self) -> Option<&StreamInfo> {
        self.streams.iter().find(|s| s.video.as_ref().is_some_and(|v| v.still))
    }
}
