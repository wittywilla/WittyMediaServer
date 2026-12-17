// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Streaming modes: how a stream is sent, as opposed to what is in it.
//!
//! Standard is one stream, made as good as the settings allow, in four-second segments. Robust favours staying smooth on
//! a poor connection: a ladder of steady bitrates chosen from what the connection was measured to carry, two-second
//! segments that each start with a keyframe, and players told to keep a bigger buffer and keep trying.

use serde::{Deserialize, Serialize};

use super::quality::smallest;

/// How a stream is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamMode {
    /// One stream, four-second segments.
    Standard,
    /// A ladder, two-second segments, patient players.
    Robust,
}

impl StreamMode {
    /// Reads "standard" or "robust"; anything else is no mode.
    pub fn parse(s: &str) -> Option<StreamMode> {
        match s {
            "standard" => Some(StreamMode::Standard),
            "robust" => Some(StreamMode::Robust),
            _ => None,
        }
    }
}

/// Whether a word is one of the two modes.
pub fn valid_stream_mode(s: &str) -> bool {
    StreamMode::parse(s).is_some()
}

/// Where a stream's mode came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamFrom {
    /// Nothing chose robust.
    Default,
    /// The server's setting, for viewers away from home.
    Server,
    /// This device asked.
    Device,
}

/// A device's own choice wins wherever it is; otherwise the server's setting applies to viewers away from home.
pub fn choose_stream_mode(
    server: Option<StreamMode>,
    device: Option<StreamMode>,
    away: bool,
) -> (StreamMode, StreamFrom) {
    if let Some(d) = device {
        return (d, StreamFrom::Device);
    }
    if server == Some(StreamMode::Robust) && away {
        return (StreamMode::Robust, StreamFrom::Server);
    }
    (StreamMode::Standard, StreamFrom::Default)
}

/// Standard segment length, seconds.
pub const STANDARD_SEGMENT_SEC: u32 = 4;
/// Robust segment length, seconds.
pub const ROBUST_SEGMENT_SEC: u32 = 2;

/// One step of a robust ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rung {
    /// Picture height.
    pub height: u32,
    /// Bitrate of the whole stream (picture and sound).
    pub kbps: u32,
}

const ROBUST_RUNGS: [Rung; 5] = [
    Rung { height: 1080, kbps: 5000 },
    Rung { height: 720, kbps: 2800 },
    Rung { height: 480, kbps: 1400 },
    Rung { height: 360, kbps: 800 },
    Rung { height: 240, kbps: 400 },
];
/// Part of a measured connection a robust stream may plan to use.
const ROBUST_SHARE_PCT: u32 = 60;
/// What an unmeasured connection is taken to carry.
const UNMEASURED_KBPS: u32 = 2400;
/// Most rungs a ladder offers.
const MAX_RUNGS: usize = 4;

/// The rungs a robust stream offers, best first, and the one to start at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ladder {
    /// Best first.
    pub rungs: Vec<Rung>,
    /// Index into `rungs`.
    pub start: usize,
}

/// Chooses the rungs for a picture `src_height` lines tall. `max_height` and `cap_kbps` are limits (0 = none);
/// `measured_kbps` is what the connection carried in the player's test (0 = not measured). It starts at the best rung that
/// fits in part of the measured speed, and offers one above (a player may climb once) and every one below.
pub fn robust_ladder(src_height: u32, max_height: u32, cap_kbps: u32, measured_kbps: u32) -> Ladder {
    let ceiling = smallest(src_height, max_height);
    let lowest = ROBUST_RUNGS[ROBUST_RUNGS.len() - 1];
    let mut rungs: Vec<Rung> = ROBUST_RUNGS
        .iter()
        .copied()
        .filter(|r| !(ceiling > 0 && r.height > ceiling && r.height != lowest.height))
        .filter(|r| !(cap_kbps > 0 && r.kbps > cap_kbps))
        .collect();
    if rungs.is_empty() {
        let mut low = lowest;
        if cap_kbps > 0 {
            low.kbps = low.kbps.min(cap_kbps);
        }
        rungs = vec![low];
    }
    if let Some(last) = rungs.last_mut()
        && ceiling > 0
        && ceiling < last.height
    {
        last.height = ceiling;
    }
    let budget = if measured_kbps > 0 { measured_kbps * ROBUST_SHARE_PCT / 100 } else { UNMEASURED_KBPS };
    let start = rungs.iter().position(|r| r.kbps <= budget).unwrap_or(rungs.len() - 1);
    let from = start.saturating_sub(1);
    let to = rungs.len().min(from + MAX_RUNGS);
    Ladder { rungs: rungs[from..to].to_vec(), start: start - from }
}

/// Whether a file can be sent as it is in robust mode: its bitrate within half of what the connection was measured to
/// carry. A file nobody measured the connection for is converted, since a file sent as it is can't step down.
pub fn fits_robust(src_kbps: u32, measured_kbps: u32) -> bool {
    src_kbps > 0 && measured_kbps > 0 && src_kbps.saturating_mul(2) <= measured_kbps
}

/// What a player should do in a mode, so that every app behaves alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerHints {
    /// How far ahead the player tries to keep.
    pub buffer_sec: u32,
    /// The most it may.
    pub max_buffer_sec: u32,
    /// How often a failed segment or playlist is asked for again.
    pub retries: u32,
    /// The first wait, doubled each time.
    pub first_retry_ms: u32,
    /// The longest wait.
    pub max_retry_ms: u32,
    /// How long to wait for a segment to start arriving.
    pub segment_timeout_ms: u32,
    /// Keep the position when the connection drops and pick up again.
    pub resume_on_drop: bool,
    /// Step to a lower rung at once when the picture stalls.
    pub step_down_on_stall: bool,
}

/// The player hints for a mode.
pub fn hints(mode: StreamMode) -> PlayerHints {
    match mode {
        StreamMode::Robust => PlayerHints {
            buffer_sec: 60,
            max_buffer_sec: 120,
            retries: 8,
            first_retry_ms: 500,
            max_retry_ms: 8000,
            segment_timeout_ms: 30_000,
            resume_on_drop: true,
            step_down_on_stall: true,
        },
        StreamMode::Standard => PlayerHints {
            buffer_sec: 30,
            max_buffer_sec: 90,
            retries: 6,
            first_retry_ms: 1000,
            max_retry_ms: 8000,
            segment_timeout_ms: 60_000,
            resume_on_drop: false,
            step_down_on_stall: false,
        },
    }
}

/// How a stream is sent, as part of the plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamPlan {
    /// The mode.
    pub mode: StreamMode,
    /// Who chose it.
    pub from: StreamFrom,
    /// Segment length, seconds.
    pub segment_sec: u32,
    /// The ladder, for a robust stream that is converted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ladder: Option<Ladder>,
    /// What the player should do.
    pub hints: PlayerHints,
}

fn mbps(kbps: u32) -> String {
    if kbps < 1000 {
        return format!("{kbps} kb/s");
    }
    let s = format!("{:.1}", kbps as f64 / 1000.0);
    format!("{} Mb/s", s.strip_suffix(".0").unwrap_or(&s))
}

/// Words a stream's mode for the player's information: "" for standard. `ladder` is in the order of the master playlist.
pub fn explain_streaming(mode: StreamMode, from: StreamFrom, ladder: &[Rung], measured_kbps: u32) -> String {
    if mode != StreamMode::Robust {
        return String::new();
    }
    let who = if from == StreamFrom::Device {
        "Robust streaming, chosen on this device"
    } else {
        "Robust streaming, the server's choice for viewers away from home"
    };
    let speed = if measured_kbps > 0 {
        format!("this connection measured {}", mbps(measured_kbps))
    } else {
        "nobody measured this connection".to_string()
    };
    let Some(first) = ladder.first() else {
        return format!(
            "{who}: {speed}, and the file fits it comfortably, so it's sent as it is, with a larger buffer and patient retries."
        );
    };
    let low = ladder.iter().min_by_key(|r| r.height).copied().unwrap_or(*first);
    let mut text =
        format!("{who}: {speed}, so it starts at {}p ({}) in two-second segments", first.height, mbps(first.kbps));
    if low.height < first.height {
        text.push_str(&format!(", and steps down as far as {}p rather than stall", low.height));
    }
    text.push('.');
    text
}
