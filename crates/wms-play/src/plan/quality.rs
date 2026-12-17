// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A viewer's choice of picture size and data rate, for every kind of video. The player's quality menu sends it with the
//! request (`h720-b4000`); what an administrator allows always wins.

use serde::{Deserialize, Serialize};

const MIN_HEIGHT: u32 = 144;
const MAX_HEIGHT: u32 = 4320;
const MIN_KBPS: u32 = 200;
const MAX_KBPS: u32 = 400_000;

/// Video codecs a viewer may prefer. Conversions are H.264, which every device plays.
pub const VIDEO_CODECS: [&str; 1] = ["h264"];
/// Converted sound rates a viewer may pick, kbit/s.
pub const AUDIO_RATES: [u32; 7] = [96, 128, 160, 192, 256, 320, 384];

/// What the viewer asked for. Zero values mean "no limit of my own".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    /// The viewer chose something, even if that is Original. An unset choice falls back to the saved default.
    #[serde(skip)]
    pub set: bool,
    /// Lines, e.g. 720; 0 = the source's own.
    pub max_height: u32,
    /// Picture and sound together; 0 = no limit.
    pub max_kbps: u32,
    /// "" keeps any codec the device plays; "h264" converts anything else to H.264.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub video_codec: String,
    /// Converted sound rate; 0 = the server's setting.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub audio_kbps: u32,
    /// 2 = stereo, 6 = 5.1; 0 = as the source.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub audio_channels: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// What an administrator allows a device, or viewers away from home. 0 = none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// Most lines.
    pub max_height: u32,
    /// Most kbit/s.
    pub max_kbps: u32,
}

/// The lower of two limits, where 0 means no limit.
pub fn smallest(a: u32, b: u32) -> u32 {
    match (a, b) {
        (0, b) => b,
        (a, 0) => a,
        (a, b) => a.min(b),
    }
}

impl Choice {
    /// Reads a choice from a header or query value: fields of a letter and a number, split by `,` `-` `;` or space:
    /// h720 (height), b4000 (kbit/s), a128 (sound kbit/s), c2 (channels), vh264 (codec). "original" is a choice with no
    /// limits; "" or "auto" is no choice. Anything out of range is dropped, never an error.
    pub fn parse(s: &str) -> Choice {
        let s = s.trim().to_lowercase();
        if s.is_empty() || s == "auto" {
            return Choice::default();
        }
        if s == "original" || s == "o" {
            return Choice { set: true, ..Choice::default() };
        }
        let mut c = Choice::default();
        for f in s.split([',', '-', ';', ' ']) {
            if f.len() < 2 || f.len() > 12 || !f.is_ascii() {
                continue;
            }
            let (k, rest) = f.split_at(1);
            if k == "v" {
                if VIDEO_CODECS.contains(&rest) {
                    c.video_codec = rest.to_string();
                }
                continue;
            }
            let Ok(n) = rest.parse::<u32>() else { continue };
            match k {
                "h" => c.max_height = n,
                "b" => c.max_kbps = n,
                "a" => c.audio_kbps = n,
                "c" => c.audio_channels = n,
                _ => {}
            }
        }
        let mut c = c.cleaned();
        c.set = c != Choice::default();
        c
    }

    /// Drops values outside sane ranges.
    pub fn cleaned(mut self) -> Choice {
        if self.max_height != 0 && !(MIN_HEIGHT..=MAX_HEIGHT).contains(&self.max_height) {
            self.max_height = 0;
        }
        if self.max_kbps != 0 && !(MIN_KBPS..=MAX_KBPS).contains(&self.max_kbps) {
            self.max_kbps = 0;
        }
        if !AUDIO_RATES.contains(&self.audio_kbps) {
            self.audio_kbps = 0;
        }
        if self.audio_channels != 2 && self.audio_channels != 6 {
            self.audio_channels = 0;
        }
        if !self.video_codec.is_empty() && !VIDEO_CODECS.contains(&self.video_codec.as_str()) {
            self.video_codec.clear();
        }
        self
    }

    /// The choice in `parse`'s form, the same for the same choice: "" for no choice, "original" for one with no limits.
    /// It also names streams made for it.
    pub fn short(&self) -> String {
        if !self.set {
            return String::new();
        }
        let mut f = Vec::new();
        let mut add = |k: &str, v: u32| {
            if v > 0 {
                f.push(format!("{k}{v}"));
            }
        };
        add("h", self.max_height);
        add("b", self.max_kbps);
        if !self.video_codec.is_empty() {
            f.push(format!("v{}", self.video_codec));
        }
        let mut add = |k: &str, v: u32| {
            if v > 0 {
                f.push(format!("{k}{v}"));
            }
        };
        add("a", self.audio_kbps);
        add("c", self.audio_channels);
        if f.is_empty() {
            "original".to_string()
        } else {
            f.join("-")
        }
    }

    /// The choice held to the limits: the lower of each.
    pub fn within(mut self, limits: &[Limits]) -> Choice {
        for l in limits {
            self.max_height = smallest(self.max_height, l.max_height);
            self.max_kbps = smallest(self.max_kbps, l.max_kbps);
        }
        self
    }
}

/// One entry of the easy menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityPreset {
    /// "1080p".
    pub name: &'static str,
    /// Lines.
    pub height: u32,
    /// The rough total a stream at this size takes, and the limit it is converted to.
    pub kbps: u32,
}

/// The easy menu's sizes, largest first.
pub const QUALITY_PRESETS: [QualityPreset; 5] = [
    QualityPreset { name: "4K", height: 2160, kbps: 20000 },
    QualityPreset { name: "1080p", height: 1080, kbps: 8000 },
    QualityPreset { name: "720p", height: 720, kbps: 4000 },
    QualityPreset { name: "480p", height: 480, kbps: 1500 },
    QualityPreset { name: "360p", height: 360, kbps: 800 },
];

/// A picture's size as people name it: its height, or for a picture wider than 16:9 the height a 16:9 picture of the same
/// width would have. Upright (phone) videos count by their shorter side.
pub fn size_class(width: u32, height: u32) -> u32 {
    let (mut w, mut h) = (width as u64, height as u64);
    if w > 0 && h > 0 && w < h {
        std::mem::swap(&mut w, &mut h);
    }
    if w > 0 && h > 0 && w * 9 > h * 16 {
        return (w * 9 / 16) as u32;
    }
    h as u32
}

/// The presets at or below a picture's size (5 percent room: a 1072-line encode is a 1080p film). 0 (not known) offers all.
pub fn presets_for(width: u32, height: u32) -> Vec<QualityPreset> {
    let h = size_class(width, height);
    if h == 0 {
        return QUALITY_PRESETS.to_vec();
    }
    QUALITY_PRESETS.iter().copied().filter(|p| p.height <= h + h / 20).collect()
}

/// `presets_for` with the source's own rate too (0 = not known). A preset is never held to more than the original carries:
/// one at the original's size that would take as much or more is left out, and a smaller one is held to the original's rate.
pub fn presets_for_source(width: u32, height: u32, kbps: u32) -> Vec<QualityPreset> {
    let all = presets_for(width, height);
    if kbps == 0 {
        return all;
    }
    let h = size_class(width, height);
    let mut out = Vec::new();
    for mut p in all {
        if p.kbps >= kbps {
            if h > 0 && p.height >= h - h / 20 {
                continue;
            }
            p.kbps = kbps;
        }
        out.push(p);
    }
    out
}

/// The height to scale a picture to so that it fits the 16:9 box a `max_height` stands for: a wider picture comes out
/// shorter, so a "720p" 2.39:1 film is 1280 wide like any other 720p one. Even numbers. 0 when nothing needs doing.
pub fn fit_height(max_height: u32, width: u32, height: u32) -> u32 {
    if max_height == 0 {
        return 0;
    }
    if width > 0 && height > 0 && width > height && (width as u64) * 9 > (height as u64) * 16 {
        let h = (max_height as u64 * 16 * height as u64 / (9 * width as u64)) as u32;
        return (h / 2 * 2).max(2);
    }
    max_height
}

/// Splits a total rate (picture and sound together) into (picture kbps, sound kbps): sound stays within it, the picture
/// gets the rest. `chosen_audio` is the sound rate the viewer picked (0 = the default 192, or 384 for surround, held to
/// 192 under a cap). A rate the viewer chose stays if the picture still gets most of the total.
pub fn split_total_kbps(total: u32, chosen_audio: u32, default_audio: u32) -> (u32, u32) {
    let wanted = if chosen_audio > 0 { chosen_audio } else { default_audio };
    let mut audio = if wanted == 0 || wanted > 192 { 192 } else { wanted };
    if total <= 2000 {
        audio = audio.min(128);
    }
    let video = total.saturating_sub(audio).max(200);
    let shown = if chosen_audio > 0 && chosen_audio * 4 <= total { chosen_audio } else { audio };
    (video, shown)
}
