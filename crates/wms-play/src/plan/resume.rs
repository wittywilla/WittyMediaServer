// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The resume rule: where a title starts, and when it counts as watched.

use serde::{Deserialize, Serialize};

/// Something started less than this long ago starts over (milliseconds).
pub const RESUME_MIN_MS: u64 = 60_000;
/// Past this share of the runtime a title counts as watched.
pub const WATCHED_RATIO: f64 = 0.92;

/// What kind of title it is, for the resume rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ResumeKind {
    /// Films, episodes, clips: under a minute starts over.
    Video,
    /// Books count pages or chapters: any position is kept.
    Book,
    /// A CD: the place may be early in a track that is still playing, so any position is kept.
    Disc,
    /// Audiobooks and podcasts carry on from any position.
    Spoken,
    /// Songs always start over.
    Song,
}

/// What an account has saved for a title.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedProgress {
    /// Where it got to.
    pub position_ms: u64,
    /// The runtime, 0 when not known.
    pub duration_ms: u64,
    /// Marked watched.
    pub watched: bool,
}

/// Whether a title counts as watched: marked so, or past 92 percent of its runtime.
pub fn is_watched(p: &SavedProgress) -> bool {
    p.watched || (p.duration_ms > 0 && p.position_ms as f64 / p.duration_ms as f64 > WATCHED_RATIO)
}

/// Where to pick up, in milliseconds; 0 means from the start. Anything under a minute or finished starts over; books,
/// discs and spoken word keep any position (unless finished); songs always start over.
pub fn resume_point(kind: ResumeKind, p: &SavedProgress) -> u64 {
    if kind == ResumeKind::Song || is_watched(p) || p.position_ms == 0 {
        return 0;
    }
    match kind {
        ResumeKind::Video if p.position_ms <= RESUME_MIN_MS => 0,
        _ => p.position_ms,
    }
}
