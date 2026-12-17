// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Built-in devices: what a client that says nothing more about itself is assumed to play. They are plain
//! [`PlaybackDevice`] values: clients and tests start from one and lay what they found out over it
//! ([`PlaybackDevice::with_overrides`]).
//!
//! Apple TV follows Apple's HLS authoring rules (HEVC tagged hvc1, AAC, AC-3 and E-AC-3 sound, WebVTT renditions in the
//! master playlist); Android TV follows what every such device must decode.

use super::device::*;

/// A built-in device.
#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    /// Stable id: web, appletv, appletv-hd, androidtv.
    pub id: &'static str,
    /// Name to show.
    pub name: &'static str,
    /// What it plays.
    pub device: PlaybackDevice,
}

fn s(list: &[&str]) -> Vec<String> {
    list.iter().map(|x| x.to_string()).collect()
}

fn container(name: &str, video: Option<&[&str]>, audio: Option<&[&str]>) -> ContainerSupport {
    ContainerSupport { name: name.to_string(), video_codecs: video.map(s), audio_codecs: audio.map(s) }
}

fn video(codec: &str, depth: u8) -> VideoSupport {
    VideoSupport { codec: codec.to_string(), max_bit_depth: Some(depth), ..VideoSupport::default() }
}

fn audio(codec: &str, max_channels: u32) -> AudioSupport {
    AudioSupport { codec: codec.to_string(), max_channels: Some(max_channels), ..AudioSupport::default() }
}

fn passthrough(codec: &str, max_channels: u32) -> AudioSupport {
    AudioSupport { passthrough: Some(true), ..audio(codec, max_channels) }
}

fn subtitle(format: &str, embedded: bool, sidecar: bool, hls: bool) -> SubtitleSupport {
    SubtitleSupport {
        format: format.to_string(),
        styled: None,
        embedded: Some(embedded),
        sidecar: Some(sidecar),
        hls: Some(hls),
    }
}

fn up_to(width: u32, height: u32) -> Vec<VideoMode> {
    vec![VideoMode { width, height, frames_per_second: None }]
}

/// A browser that says nothing about itself. The web app says more: HEVC, Dolby sound and HDR depend on the browser, the
/// machine and the screen. It folds surround down itself, so converted sound is stereo.
pub fn web_browser() -> PlaybackDevice {
    let sound = ["aac", "mp3", "opus", "flac", "pcm_s16le", "pcm_s24le", "pcm_u8", "pcm_f32le"];
    PlaybackDevice {
        containers: vec![
            container("mp4", Some(&["h264", "vp9", "av1"]), Some(&sound)),
            container("mov", Some(&["h264", "vp9", "av1"]), Some(&sound)),
            container("webm", Some(&["vp8", "vp9", "av1"]), Some(&["opus", "vorbis"])),
        ],
        video: vec![video("h264", 8), video("vp8", 8), video("vp9", 10), video("av1", 10)],
        audio: ["aac", "mp3", "opus", "vorbis", "flac", "pcm_s16le", "pcm_s24le", "pcm_u8", "pcm_f32le"]
            .iter()
            .map(|c| audio(c, 8))
            .collect(),
        subtitles: vec![subtitle("webvtt", false, true, false)],
        hls: true,
        display: None,
        surround: false,
        switch_audio: false,
    }
}

/// Apple TV 4K: HEVC only with the hvc1 tag; up to 2160; HDR10, HLG and Dolby Vision profile 5; mov_text inside files; WebVTT
/// renditions in HLS; surround output.
pub fn apple_tv_4k() -> PlaybackDevice {
    let sound = ["aac", "ac3", "eac3", "alac", "mp3"];
    let mut hevc = video("hevc", 10);
    hevc.hdr = vec![HdrFormat::Hdr10, HdrFormat::Hlg, HdrFormat::DolbyVision];
    hevc.dolby_vision_profiles = vec![DolbyVisionProfile::P5];
    hevc.codec_tags = s(&["hvc1"]);
    hevc.modes = up_to(4096, 2160);
    let mut h264 = video("h264", 8);
    h264.modes = up_to(4096, 2160);
    PlaybackDevice {
        containers: vec![
            container("mp4", Some(&["h264", "hevc"]), Some(&sound)),
            container("mov", Some(&["h264", "hevc"]), Some(&sound)),
        ],
        video: vec![h264, hevc],
        audio: vec![audio("aac", 8), passthrough("ac3", 6), passthrough("eac3", 8), audio("alac", 8), audio("mp3", 2)],
        subtitles: vec![subtitle("mov_text", true, false, false), subtitle("webvtt", false, false, true)],
        hls: true,
        display: None,
        surround: true,
        switch_audio: true,
    }
}

/// Apple TV HD: H.264 only; up to 1080; no HDR; surround output.
pub fn apple_tv_hd() -> PlaybackDevice {
    let sound = ["aac", "ac3", "eac3", "alac", "mp3"];
    let mut h264 = video("h264", 8);
    h264.modes = up_to(1920, 1080);
    PlaybackDevice {
        containers: vec![
            container("mp4", Some(&["h264"]), Some(&sound)),
            container("mov", Some(&["h264"]), Some(&sound)),
        ],
        video: vec![h264],
        audio: vec![audio("aac", 8), passthrough("ac3", 6), passthrough("eac3", 8), audio("alac", 8), audio("mp3", 2)],
        subtitles: vec![subtitle("mov_text", true, false, false), subtitle("webvtt", false, false, true)],
        hls: true,
        display: None,
        surround: true,
        switch_audio: true,
    }
}

/// Android TV: mp4, mov, Matroska, WebM and MPEG-TS; H.264, HEVC and VP9 (10-bit apart from H.264); up to 2160; many
/// subtitle formats inside files; surround output. The app adds what MediaCodecList reports (Dolby sound, AV1, HDR).
pub fn android_tv() -> PlaybackDevice {
    let modes = |c: &str, d: u8| {
        let mut v = video(c, d);
        v.modes = up_to(4096, 2160);
        v
    };
    let mut subs: Vec<SubtitleSupport> =
        ["subrip", "ass", "ssa", "mov_text", "hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"]
            .iter()
            .map(|f| subtitle(f, true, false, false))
            .collect();
    subs.push(subtitle("webvtt", true, true, true));
    PlaybackDevice {
        containers: ["mp4", "mov", "matroska", "webm", "mpegts"].iter().map(|n| container(n, None, None)).collect(),
        video: vec![modes("h264", 8), modes("hevc", 10), modes("vp9", 10)],
        audio: ["aac", "mp3", "flac", "opus", "vorbis"].iter().map(|c| audio(c, 8)).collect(),
        subtitles: subs,
        hls: true,
        display: None,
        surround: true,
        switch_audio: true,
    }
}

/// Every built-in device.
pub fn presets() -> Vec<Preset> {
    vec![
        Preset { id: "web", name: "Web browser", device: web_browser() },
        Preset { id: "appletv", name: "Apple TV 4K", device: apple_tv_4k() },
        Preset { id: "appletv-hd", name: "Apple TV HD", device: apple_tv_hd() },
        Preset { id: "androidtv", name: "Android TV", device: android_tv() },
    ]
}

/// A built-in device by id.
pub fn preset(id: &str) -> Option<PlaybackDevice> {
    presets().into_iter().find(|p| p.id == id).map(|p| p.device)
}
