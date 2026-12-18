// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Choosing the sound and subtitle tracks when the viewer named none, the same way for every client.

use super::language::same_language;

/// A sound track, as far as choosing goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioCandidate {
    /// Language tag as the file has it.
    pub language: String,
    /// Marked default.
    pub default: bool,
    /// Commentary (or audio description): never chosen while another track exists.
    pub commentary: bool,
}

/// A subtitle track, as far as choosing goes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubtitleCandidate {
    /// Language tag as the file has it.
    pub language: String,
    /// Forced (foreign dialogue only).
    pub forced: bool,
    /// For the hard of hearing.
    pub sdh: bool,
}

/// The tracks that play, as positions in the lists given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChosenTracks {
    /// Sound track; 0 when there are none.
    pub audio: usize,
    /// Subtitle track; None for off.
    pub subtitle: Option<usize>,
}

/// Picks the default tracks:
/// - sound: the wanted language, else the track marked default, else the first; commentary only if nothing else;
/// - subtitles: the wanted language (regular before forced and SDH); else the forced track in the language heard; else off.
pub fn choose_tracks(
    audio: &[AudioCandidate],
    subs: &[SubtitleCandidate],
    audio_lang: &str,
    sub_lang: &str,
) -> ChosenTracks {
    let pick = |ok: &dyn Fn(&AudioCandidate) -> bool| audio.iter().position(|a| !a.commentary && ok(a));
    let mut chosen = None;
    if !audio_lang.is_empty() {
        chosen = pick(&|a| same_language(&a.language, audio_lang));
    }
    if chosen.is_none() {
        chosen = pick(&|a| a.default).or_else(|| pick(&|_| true));
    }
    let a = chosen.unwrap_or(0);
    let heard = audio.get(a).map(|x| x.language.as_str()).unwrap_or("");
    let mut out = ChosenTracks { audio: a, subtitle: None };
    if !sub_lang.is_empty() {
        if let Some(i) = subs.iter().position(|s| same_language(&s.language, sub_lang) && !s.forced && !s.sdh) {
            out.subtitle = Some(i);
            return out;
        }
        if let Some(i) = subs.iter().position(|s| same_language(&s.language, sub_lang)) {
            out.subtitle = Some(i);
            return out;
        }
    }
    out.subtitle = subs.iter().position(|s| s.forced && (heard.is_empty() || same_language(&s.language, heard)));
    out
}
