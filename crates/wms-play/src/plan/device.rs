// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a device can play: Rust mirror of the contract's `PlaybackDevice` (api/client/playback.yaml), field names exactly
//! as the contract has them. A few optional extensions (marked "extension") carry what the Go profiles knew and the
//! contract does not say yet; they default to the safe value and the contract should adopt them.

use serde::{Deserialize, Serialize};

/// HDR formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum HdrFormat {
    /// HDR10.
    #[serde(rename = "hdr10")]
    Hdr10,
    /// HDR10+.
    #[serde(rename = "hdr10plus")]
    Hdr10Plus,
    /// Hybrid log-gamma.
    #[serde(rename = "hlg")]
    Hlg,
    /// Dolby Vision.
    #[serde(rename = "dolbyVision")]
    DolbyVision,
}

/// Dolby Vision profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DolbyVisionProfile {
    /// Profile 5.
    #[serde(rename = "p5")]
    P5,
    /// Profile 7.
    #[serde(rename = "p7")]
    P7,
    /// Profile 8.1.
    #[serde(rename = "p8.1")]
    P81,
    /// Profile 8.2.
    #[serde(rename = "p8.2")]
    P82,
    /// Profile 8.4.
    #[serde(rename = "p8.4")]
    P84,
    /// Profile 10.
    #[serde(rename = "p10")]
    P10,
}

/// A container, and which of the device's codecs it plays in it. A list left out means all of them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContainerSupport {
    /// Such as mp4, mov, matroska, webm or mpegts.
    pub name: String,
    /// Video codecs it plays in this container; None means all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_codecs: Option<Vec<String>>,
    /// Sound codecs it plays in this container; None means all.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_codecs: Option<Vec<String>>,
}

/// One size the decoder takes, with its highest frame rate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoMode {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Highest frame rate; None means any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames_per_second: Option<u32>,
}

/// A video codec the device decodes. A limit left out means there is none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoSupport {
    /// FFmpeg's name: h264, hevc, vp9, av1...
    pub codec: String,
    /// FFmpeg profile names it plays; left out means every profile.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<String>,
    /// Highest level, as FFmpeg numbers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_level: Option<u32>,
    /// Highest bit depth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bit_depth: Option<u8>,
    /// The largest pictures it takes. A stream plays if one mode covers it. Empty means no limit.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<VideoMode>,
    /// Whether it deinterlaces itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interlaced: Option<bool>,
    /// HDR it decodes and shows. Empty means SDR only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hdr: Vec<HdrFormat>,
    /// With dolbyVision in `hdr`, the profiles it plays. Empty means none: the base layer is used.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dolby_vision_profiles: Vec<DolbyVisionProfile>,
    /// Extension: codec tags the device needs (Apple players need `hvc1` for HEVC). Empty means any tag.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub codec_tags: Vec<String>,
}

/// A sound codec. A limit left out means there is none.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSupport {
    /// FFmpeg's name.
    pub codec: String,
    /// Whether it decodes this codec itself. Left out means yes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decodes: Option<bool>,
    /// Whether it can hand this codec on to a receiver untouched.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passthrough: Option<bool>,
    /// The most channels it takes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_channels: Option<u32>,
    /// Highest sample rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_sample_rate: Option<u32>,
    /// Highest bit depth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bit_depth: Option<u8>,
    /// Whether object sound reaches the receiver whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub objects: Option<bool>,
}

impl AudioSupport {
    /// Whether the device can play this codec as it is: decode it (the default) or pass it through.
    pub fn plays(&self) -> bool {
        self.decodes.unwrap_or(true) || self.passthrough.unwrap_or(false)
    }
}

/// A subtitle format the device draws itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleSupport {
    /// Such as subrip, ass, webvtt, hdmv_pgs_subtitle.
    pub format: String,
    /// For ass: whether it keeps the styling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub styled: Option<bool>,
    /// Extension: draws this format from inside a directly played file. Left out means yes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedded: Option<bool>,
    /// Extension: draws a separate text file of this format beside the picture. Left out means yes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidecar: Option<bool>,
    /// Extension: draws this format as a rendition of an HLS master playlist. Left out means no.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hls: Option<bool>,
}

/// The screen it is showing on now.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DisplaySupport {
    /// Width in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    /// Height in pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// Refresh rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frames_per_second: Option<u32>,
    /// HDR the screen shows. Empty means SDR.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hdr: Vec<HdrFormat>,
}

/// What the device can play. Only what is listed is ever sent to it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackDevice {
    /// Files it can open over HTTP.
    #[serde(default)]
    pub containers: Vec<ContainerSupport>,
    /// Video codecs it decodes.
    #[serde(default)]
    pub video: Vec<VideoSupport>,
    /// Sound codecs.
    #[serde(default)]
    pub audio: Vec<AudioSupport>,
    /// Subtitles it draws itself. Others are burned in.
    #[serde(default)]
    pub subtitles: Vec<SubtitleSupport>,
    /// Whether it plays HLS with fragmented MP4.
    #[serde(default)]
    pub hls: bool,
    /// The screen it shows on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<DisplaySupport>,
    /// Extension: converted sound stays 5.1 instead of becoming stereo (TVs and receivers). Default false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub surround: bool,
    /// Extension: the player can pick another sound track inside a file, so choosing one needs no new stream.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub switch_audio: bool,
}

/// What a device says about itself on top of a preset. A field that is `Some` replaces the preset's whole list or value.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceOverrides {
    /// Replaces the containers.
    #[serde(default)]
    pub containers: Option<Vec<ContainerSupport>>,
    /// Replaces the video codecs.
    #[serde(default)]
    pub video: Option<Vec<VideoSupport>>,
    /// Replaces the sound codecs.
    #[serde(default)]
    pub audio: Option<Vec<AudioSupport>>,
    /// Replaces the subtitle formats.
    #[serde(default)]
    pub subtitles: Option<Vec<SubtitleSupport>>,
    /// Replaces the HLS flag.
    #[serde(default)]
    pub hls: Option<bool>,
    /// Replaces the display.
    #[serde(default)]
    pub display: Option<DisplaySupport>,
    /// Replaces the surround flag.
    #[serde(default)]
    pub surround: Option<bool>,
    /// Replaces the audio switching flag.
    #[serde(default)]
    pub switch_audio: Option<bool>,
}

/// Most names kept per list.
const MAX_NAMES: usize = 32;
/// Biggest picture side, and most channels, a device may claim.
const MAX_SIDE: u32 = 8640;
const MAX_CHANNELS: u32 = 16;
const MAX_LEVEL: u32 = 1000;

/// Lower-case, trimmed; None when it isn't a plausible name (so `../../etc` and `<script>` vanish).
fn clean_name(s: &str, max: usize, spaces: bool) -> Option<String> {
    let s = s.trim().to_lowercase();
    if s.is_empty() || s.len() > max {
        return None;
    }
    let ok = s.chars().all(|c| {
        c.is_ascii_lowercase()
            || c.is_ascii_digit()
            || matches!(c, '_' | '-' | '.' | '+')
            || (spaces && matches!(c, ' ' | ':'))
    });
    if !ok || s.contains("..") {
        return None;
    }
    Some(s)
}

fn clean_list(list: &[String], max: usize, spaces: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in list {
        if out.len() == MAX_NAMES {
            break;
        }
        if let Some(n) = clean_name(s, max, spaces)
            && !out.contains(&n)
        {
            out.push(n);
        }
    }
    out
}

fn side(v: u32) -> u32 {
    v.clamp(1, MAX_SIDE)
}

impl PlaybackDevice {
    /// The device with every name cleaned (lower case, plain characters, at most 32 per list) and every number held to a
    /// sane range (sides up to 8640, channels up to 16). Anything a client sends goes through this first.
    pub fn cleaned(&self) -> PlaybackDevice {
        let mut d = self.clone();
        d.containers = self
            .containers
            .iter()
            .filter_map(|c| {
                let name = clean_name(&c.name, 40, false)?;
                Some(ContainerSupport {
                    name,
                    video_codecs: c.video_codecs.as_ref().map(|l| clean_list(l, 40, false)),
                    audio_codecs: c.audio_codecs.as_ref().map(|l| clean_list(l, 40, false)),
                })
            })
            .take(MAX_NAMES)
            .collect();
        d.video = self
            .video
            .iter()
            .filter_map(|v| {
                let codec = clean_name(&v.codec, 40, false)?;
                let mut v = v.clone();
                v.codec = codec;
                v.profiles = clean_list(&v.profiles, 60, true);
                v.codec_tags = clean_list(&v.codec_tags, 12, false);
                v.max_level = v.max_level.map(|l| l.min(MAX_LEVEL));
                v.max_bit_depth = v.max_bit_depth.map(|b| b.clamp(8, 16));
                v.modes = v
                    .modes
                    .iter()
                    .take(20)
                    .map(|m| VideoMode {
                        width: side(m.width),
                        height: side(m.height),
                        frames_per_second: m.frames_per_second.map(|f| f.clamp(1, 1000)),
                    })
                    .collect();
                v.hdr.truncate(4);
                v.dolby_vision_profiles.truncate(10);
                Some(v)
            })
            .take(MAX_NAMES)
            .collect();
        d.audio = self
            .audio
            .iter()
            .filter_map(|a| {
                let codec = clean_name(&a.codec, 40, false)?;
                let mut a = a.clone();
                a.codec = codec;
                a.max_channels = a.max_channels.map(|c| c.clamp(1, MAX_CHANNELS));
                a.max_sample_rate = a.max_sample_rate.map(|r| r.clamp(8000, 768_000));
                a.max_bit_depth = a.max_bit_depth.map(|b| b.clamp(8, 32));
                Some(a)
            })
            .take(MAX_NAMES)
            .collect();
        d.subtitles = self
            .subtitles
            .iter()
            .filter_map(|s| {
                let mut s = s.clone();
                s.format = clean_name(&s.format, 40, false)?;
                Some(s)
            })
            .take(MAX_NAMES)
            .collect();
        d.display = self.display.as_ref().map(|x| {
            let mut x = x.clone();
            x.width = x.width.map(side);
            x.height = x.height.map(side);
            x.frames_per_second = x.frames_per_second.map(|f| f.clamp(1, 1000));
            x.hdr.truncate(4);
            x
        });
        d
    }

    /// This device (usually a preset) with what the client found out about itself laid over it, then cleaned.
    pub fn with_overrides(&self, o: &DeviceOverrides) -> PlaybackDevice {
        let mut d = self.clone();
        if let Some(v) = &o.containers {
            d.containers = v.clone();
        }
        if let Some(v) = &o.video {
            d.video = v.clone();
        }
        if let Some(v) = &o.audio {
            d.audio = v.clone();
        }
        if let Some(v) = &o.subtitles {
            d.subtitles = v.clone();
        }
        if let Some(v) = o.hls {
            d.hls = v;
        }
        if let Some(v) = &o.display {
            d.display = Some(v.clone());
        }
        if let Some(v) = o.surround {
            d.surround = v;
        }
        if let Some(v) = o.switch_audio {
            d.switch_audio = v;
        }
        d.cleaned()
    }

    /// The video support entry for a codec.
    pub fn video_support(&self, codec: &str) -> Option<&VideoSupport> {
        self.video.iter().find(|v| v.codec == codec)
    }

    /// The sound support entry for a codec. `pcm` stands for every kind of uncompressed sound.
    pub fn audio_support(&self, codec: &str) -> Option<&AudioSupport> {
        let named = |name: &str| self.audio.iter().find(|a| a.codec == name);
        named(codec).or_else(|| codec.starts_with("pcm_").then(|| named("pcm")).flatten())
    }
}
