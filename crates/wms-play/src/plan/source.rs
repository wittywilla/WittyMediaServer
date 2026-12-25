// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The file as the plan sees it: facts pulled out of [`MediaInfo`] once.

use wms_media::{Hdr, MediaInfo, StreamInfo, StreamKind};

use super::device::HdrFormat;

/// The picture of the file.
#[derive(Debug, Clone)]
pub(super) struct VideoView {
    /// Which of the file's pictures it is, from 0, covers counted, as FFmpeg's `v:N` has it.
    pub position: u32,
    pub stream_index: u32,
    pub codec: String,
    pub tag: String,
    pub profile: Option<String>,
    pub level: Option<i32>,
    pub width: u32,
    pub height: u32,
    pub fps: Option<f64>,
    pub bit_depth: u8,
    /// The colour is kept in more detail than the usual 4:2:0, which few players decode.
    pub fine_colour: bool,
    pub interlaced: bool,
    pub stereo: bool,
    /// HDR formats present (not counting Dolby Vision).
    pub hdr: Vec<HdrFormat>,
    /// Dolby Vision profile and compatibility id.
    pub dolby_vision: Option<(u8, u8)>,
}

/// A sound track.
#[derive(Debug, Clone)]
pub(super) struct AudioView {
    pub stream_index: u32,
    pub codec: String,
    pub channels: u32,
    pub sample_rate: Option<u32>,
    pub bit_depth: Option<u8>,
    pub language: String,
    pub default: bool,
    pub commentary: bool,
}

/// A subtitle track.
#[derive(Debug, Clone)]
pub(super) struct SubtitleView {
    pub stream_index: u32,
    pub codec: String,
    pub language: String,
    pub forced: bool,
    pub sdh: bool,
}

/// Everything the plan reads from the file.
#[derive(Debug, Clone)]
pub(super) struct Source {
    pub container: String,
    pub video: Option<VideoView>,
    pub audio: Vec<AudioView>,
    pub subtitles: Vec<SubtitleView>,
    pub bitrate_kbps: u32,
    pub duration_ms: Option<i64>,
}

fn lower(s: &str) -> String {
    s.trim().to_lowercase()
}

fn video_view((position, s): (u32, &StreamInfo)) -> VideoView {
    let f = s.video.clone().unwrap_or_default();
    let mut hdr: Vec<HdrFormat> = Vec::new();
    for h in &f.hdr {
        let x = match h {
            Hdr::Hdr10 => HdrFormat::Hdr10,
            Hdr::Hdr10Plus => HdrFormat::Hdr10Plus,
            Hdr::Hlg => HdrFormat::Hlg,
            Hdr::DolbyVision => continue,
        };
        if !hdr.contains(&x) {
            hdr.push(x);
        }
    }
    if hdr.is_empty() {
        match f.color_transfer.as_deref() {
            Some("smpte2084") => hdr.push(HdrFormat::Hdr10),
            Some("arib-std-b67") => hdr.push(HdrFormat::Hlg),
            _ => {}
        }
    }
    let dolby_vision = f.dolby_vision.or(if f.hdr.contains(&Hdr::DolbyVision) { Some((0, 0)) } else { None });
    VideoView {
        position,
        stream_index: s.index,
        codec: lower(&s.codec),
        tag: lower(&s.codec_tag),
        profile: s.profile.as_deref().map(lower),
        level: s.level,
        width: f.width,
        height: f.height,
        // An old probe may have kept the ticks of the file's clock for its rate, which says nothing of it.
        fps: f.frame_rate.filter(|(n, d)| *d > 0 && n / d <= 1000).map(|(n, d)| n as f64 / d as f64),
        bit_depth: f.bit_depth.unwrap_or(8),
        fine_colour: f
            .pixel_format
            .as_deref()
            .is_some_and(|p| ["422", "444", "440", "rgb", "bgr", "gbr", "411"].iter().any(|k| p.contains(k))),
        interlaced: f.interlaced,
        stereo: f.stereo.is_some(),
        hdr,
        dolby_vision,
    }
}

impl Source {
    pub fn new(info: &MediaInfo, video_track: u32) -> Source {
        let video = info
            .streams
            .iter()
            .filter(|s| s.kind == StreamKind::Video)
            .zip(0u32..)
            .map(|(s, position)| (position, s))
            .filter(|(_, s)| !s.video.as_ref().is_some_and(|v| v.still))
            .nth(video_track as usize)
            .map(video_view);
        let audio = info
            .audio()
            .map(|s| {
                let title = s.title.as_deref().unwrap_or("").to_lowercase();
                let a = s.audio.clone().unwrap_or_default();
                AudioView {
                    stream_index: s.index,
                    codec: lower(&s.codec),
                    channels: if a.channels == 0 { 2 } else { a.channels },
                    sample_rate: a.sample_rate,
                    bit_depth: a.bit_depth,
                    language: s.language.clone().unwrap_or_default(),
                    default: s.default,
                    commentary: title.contains("commentary") || s.accessibility,
                }
            })
            .collect();
        let subtitles = info
            .subtitles()
            .map(|s| SubtitleView {
                stream_index: s.index,
                codec: lower(&s.codec),
                language: s.language.clone().unwrap_or_default(),
                forced: s.forced,
                sdh: s.accessibility,
            })
            .collect();
        let from_streams: i64 = info
            .streams
            .iter()
            .filter(|s| matches!(s.kind, StreamKind::Video | StreamKind::Audio))
            .filter_map(|s| s.bitrate)
            .sum();
        let bits = info
            .bitrate
            .filter(|b| *b > 0)
            .or_else(|| match (info.size, info.duration_ms) {
                (Some(sz), Some(ms)) if sz > 0 && ms > 0 => Some(sz * 8000 / ms),
                _ => None,
            })
            .unwrap_or(from_streams);
        Source {
            // Both of FFmpeg's names for it mean nobody looked which it is (wms_media::webm), so it isn't taken as WebM.
            container: info.container.to_lowercase().replace("matroska,webm", "matroska"),
            video,
            audio,
            subtitles,
            bitrate_kbps: (bits.max(0) / 1000) as u32,
            duration_ms: info.duration_ms,
        }
    }

    /// The names the container goes by ("mov,mp4,m4a" is three).
    pub fn container_names(&self) -> Vec<&str> {
        self.container.split(',').map(str::trim).collect()
    }
}

/// Whether a subtitle codec is text, which converts to WebVTT, rather than pictures.
pub(super) fn is_text_subtitle(codec: &str) -> bool {
    !matches!(codec, "hdmv_pgs_subtitle" | "dvd_subtitle" | "dvb_subtitle" | "xsub" | "dvb_teletext")
}

/// The device's name for a container, folded: mkv is matroska, ts is mpegts, m4v is mp4.
pub(super) fn canon_container(name: &str) -> &str {
    match name {
        "mkv" | "mka" => "matroska",
        "ts" | "m2ts" => "mpegts",
        "m4v" | "m4a" => "mp4",
        n => n,
    }
}

/// Whether a device container name covers a file's container. Matroska covers WebM too; mp4 and mov are one family.
pub(super) fn container_matches(device: &str, names: &[&str]) -> bool {
    let d = canon_container(device);
    names.iter().any(|n| {
        let n = canon_container(n);
        n == d || (matches!(d, "mp4" | "mov") && matches!(n, "mp4" | "mov")) || (d == "matroska" && n == "webm")
    })
}

/// A codec name in the device's spelling: h265 is hevc, srt is subrip.
pub(super) fn canon_codec(c: &str) -> &str {
    match c {
        "h265" => "hevc",
        "avc" | "avc1" => "h264",
        "srt" => "subrip",
        "ssa" => "ass",
        c => c,
    }
}
