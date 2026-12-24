// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The sound tracks and subtitles a live stream offers: each is a playlist of its own beside the picture's, which a
//! player takes up or leaves without the stream being made again.
//!
//! What a stream offers is what its first source with a choice has, and stays so: a later piece gives each the track of
//! the same language, or else the one in the same place, or else what it plays anyway.

use std::{fmt::Write, path::Path};

use wms_media::{MediaInfo, StreamInfo, StreamKind};

/// The most of each that are offered.
const MOST: usize = 8;
/// Subtitles made of words; ones made of pictures can't be offered this way.
const WORDS: [&str; 6] = ["subrip", "ass", "ssa", "mov_text", "webvtt", "text"];

/// One track of a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Track {
    /// Its place among the source's streams of its kind.
    at: u32,
    language: String,
    title: String,
    default: bool,
}

/// The sound tracks and the subtitles of words in a source, or those a stream offers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Tracks {
    pub audio: Vec<Track>,
    pub subtitles: Vec<Track>,
}

/// What a run makes for each track offered: the source's stream of that kind to take, or none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Picks {
    pub audio: Vec<Option<u32>>,
    pub subtitles: Vec<Option<u32>>,
}

/// Letters, digits and dashes only: it goes into a playlist.
fn code(s: &str) -> String {
    let s: String = s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(20).collect();
    if s.eq_ignore_ascii_case("und") { String::new() } else { s }
}

/// A name for a playlist's quoted text.
fn plain(s: &str) -> String {
    s.chars().filter(|c| *c != '"' && !c.is_control()).take(80).collect::<String>().trim().to_owned()
}

fn of_kind(info: &MediaInfo, kind: StreamKind, keep: impl Fn(&StreamInfo) -> bool) -> Vec<Track> {
    info.streams
        .iter()
        .filter(|s| s.kind == kind)
        .zip(0u32..)
        .filter(|(s, _)| keep(s))
        .take(MOST)
        .map(|(s, at)| Track {
            at,
            language: code(s.language.as_deref().unwrap_or_default()),
            title: plain(s.title.as_deref().unwrap_or_default()),
            default: s.default,
        })
        .collect()
}

/// The source's track for one that is offered: of its language, or else in its place.
fn matching(have: &[Track], want: &Track, place: usize) -> Option<u32> {
    let same = |t: &&Track| !want.language.is_empty() && t.language == want.language;
    let in_place = have.get(place).filter(same);
    in_place.or_else(|| have.iter().find(same)).or_else(|| have.get(place)).map(|t| t.at)
}

impl Tracks {
    pub(crate) fn of(info: &MediaInfo) -> Tracks {
        Tracks {
            audio: of_kind(info, StreamKind::Audio, |_| true),
            subtitles: of_kind(info, StreamKind::Subtitle, |s| WORDS.contains(&s.codec.as_str())),
        }
    }

    /// Whether there is anything to choose: two sounds, or a subtitle.
    pub(crate) fn choice(&self) -> bool {
        self.audio.len() > 1 || !self.subtitles.is_empty()
    }

    /// What is offered of a source with these: one sound alone is no choice, and stays in the picture's playlist only.
    pub(crate) fn offered(mut self) -> Tracks {
        if self.audio.len() < 2 {
            self.audio.clear();
        }
        self
    }

    /// What a run of a source that has `have` makes for these.
    pub(crate) fn picks(&self, have: &Tracks) -> Picks {
        Picks {
            audio: self.audio.iter().enumerate().map(|(n, t)| matching(&have.audio, t, n)).collect(),
            // A subtitle of another language would mislead: the same language, or an unnamed one in the same place.
            subtitles: self
                .subtitles
                .iter()
                .enumerate()
                .map(|(n, t)| {
                    let at = matching(&have.subtitles, t, n)?;
                    let got = have.subtitles.iter().find(|h| h.at == at)?;
                    (t.language.is_empty() || got.language.is_empty() || got.language == t.language).then_some(at)
                })
                .collect(),
        }
    }

    /// The playlist that names the picture's and each track's. With a choice of sound the picture's is `v.m3u8`, and
    /// this one is served as `index.m3u8` too, so whoever asks for that has a sound.
    pub(crate) fn master(&self) -> String {
        let mut s = String::from("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n");
        let mut names: Vec<String> = Vec::new();
        let default = self.audio.iter().position(|t| t.default).unwrap_or(0);
        for (kind, list) in [("AUDIO", &self.audio), ("SUBTITLES", &self.subtitles)] {
            let prefix = if kind == "AUDIO" { 'a' } else { 's' };
            names.clear();
            for (n, t) in list.iter().enumerate() {
                let mut name = [t.title.as_str(), t.language.as_str()]
                    .into_iter()
                    .find(|s| !s.is_empty())
                    .map_or_else(|| format!("{}", n + 1), str::to_owned);
                // A player tells them apart by name.
                if names.contains(&name) {
                    let _ = write!(name, " ({})", n + 1);
                }
                let _ = write!(s, "#EXT-X-MEDIA:TYPE={kind},GROUP-ID=\"{prefix}\",NAME=\"{name}\"");
                names.push(name);
                if !t.language.is_empty() {
                    let _ = write!(s, ",LANGUAGE=\"{}\"", t.language);
                }
                let on = if kind == "AUDIO" && n == default { "YES" } else { "NO" };
                let _ = write!(s, ",DEFAULT={on},AUTOSELECT=YES,URI=\"{prefix}{n}.m3u8\"\n");
            }
        }
        s.push_str("#EXT-X-STREAM-INF:BANDWIDTH=8000000");
        if !self.audio.is_empty() {
            s.push_str(",AUDIO=\"a\"");
        }
        if !self.subtitles.is_empty() {
            s.push_str(",SUBTITLES=\"s\"");
        }
        s.push_str(if self.audio.is_empty() { "\nindex.m3u8\n" } else { "\nv.m3u8\n" });
        s
    }
}

/// The seconds of a WebVTT time, `[hh:]mm:ss.ttt`.
fn seconds(t: &str) -> Option<f64> {
    t.split(':').try_fold(0.0, |sum, part| Some(sum * 60.0 + part.trim().parse::<f64>().ok()?))
}

/// The cues of a run's WebVTT file that are on between `from` and `to` on the stream's clock, as one segment of its
/// own. The file is still being written: a cue without its end of line is left for the next look.
pub(crate) fn cues(file: &Path, from: f64, to: f64) -> String {
    let all = std::fs::read_to_string(file).unwrap_or_default();
    within(&all, from, to)
}

fn within(all: &str, from: f64, to: f64) -> String {
    let mut out = String::from("WEBVTT\nX-TIMESTAMP-MAP=MPEGTS:0,LOCAL:00:00:00.000\n\n");
    let all = all.replace('\r', "");
    for block in all.split("\n\n") {
        let Some(line) = block.lines().find(|l| l.contains("-->")) else { continue };
        let Some((a, b)) = line.split_once("-->") else { continue };
        let (Some(a), Some(b)) = (seconds(a), seconds(b.split_whitespace().next().unwrap_or_default())) else {
            continue;
        };
        if b > from && a < to {
            out.push_str(block.trim_matches('\n'));
            out.push_str("\n\n");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(at: u32, language: &str) -> Track {
        Track { at, language: language.into(), title: String::new(), default: at == 0 }
    }

    #[test]
    fn each_piece_gives_the_same_language_or_the_same_place() {
        let offered = Tracks { audio: vec![track(0, "eng"), track(1, "fre")], subtitles: vec![track(0, "eng")] };
        let swapped = Tracks { audio: vec![track(0, "fre"), track(1, "eng")], subtitles: vec![track(0, "fre")] };
        let p = offered.picks(&swapped);
        assert_eq!((p.audio, p.subtitles), (vec![Some(1), Some(0)], vec![None]));
        assert_eq!(offered.picks(&Tracks::default()).audio, [None, None]);
        let m = offered.master();
        assert!(m.contains("URI=\"a1.m3u8\"") && m.contains("URI=\"s0.m3u8\"") && m.ends_with("v.m3u8\n"), "{m}");
    }

    #[test]
    fn a_segment_has_the_cues_that_are_on_in_it() {
        let all = "WEBVTT\n\n00:01.000 --> 00:03.000\none\n\n00:05.000 --> 00:07.000\ntwo\n\n";
        let got = within(all, 2.0, 4.0);
        assert!(got.contains("one") && !got.contains("two"), "{got}");
    }
}
