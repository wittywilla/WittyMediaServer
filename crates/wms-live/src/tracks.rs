// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The sound tracks and subtitles a live stream offers: each is a playlist of its own beside the picture's, which a
//! player takes up or leaves without the stream being made again.
//!
//! What a stream offers is what its first source with a choice has, and stays so: a later piece gives each the track of
//! the same language, or else the one in the same place, or else what it plays anyway.

use std::{fmt::Write, path::Path};

use wms_media::{MediaInfo, StreamInfo, StreamKind};
use wms_play::plan::same_language;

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
    /// Every subtitle of words the source has: each is written beside the picture, as `s0.vtt` and on.
    pub subtitles: Vec<u32>,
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
            subtitles: have.subtitles.iter().map(|t| t.at).collect(),
        }
    }

    /// The languages of the subtitles here, in the order [`Tracks::picks`] writes them.
    pub(crate) fn languages(&self) -> impl Iterator<Item = &str> {
        self.subtitles.iter().map(|t| t.language.as_str())
    }

    /// The playlist that names the picture's and each track's. With a choice of sound the picture's is `v.m3u8`, and
    /// this one is served as `index.m3u8` too, so whoever asks for that has a sound.
    ///
    /// Subtitles are offered by language, not by what one programme has: a player keeps its choice while what is on
    /// changes, and each segment's words are the programme's own, or none. `words` are the languages to name.
    pub(crate) fn master(&self, words: &[String]) -> String {
        let mut s = String::from("#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-INDEPENDENT-SEGMENTS\n");
        let mut names: Vec<String> = Vec::new();
        let default = self.audio.iter().position(|t| t.default).unwrap_or(0);
        for (n, t) in self.audio.iter().enumerate() {
            let mut name = [t.title.as_str(), t.language.as_str()]
                .into_iter()
                .find(|s| !s.is_empty())
                .map_or_else(|| format!("{}", n + 1), str::to_owned);
            // A player tells them apart by name.
            if names.contains(&name) {
                let _ = write!(name, " ({})", n + 1);
            }
            let _ = write!(s, "#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"{name}\"");
            names.push(name);
            if !t.language.is_empty() {
                let _ = write!(s, ",LANGUAGE=\"{}\"", t.language);
            }
            let on = if n == default { "YES" } else { "NO" };
            let _ = write!(s, ",DEFAULT={on},AUTOSELECT=YES,URI=\"a{n}.m3u8\"\n");
        }
        // With no language known there is still one to choose, which takes whatever a programme has.
        let unnamed = [String::new()];
        for language in if words.is_empty() { &unnamed[..] } else { words } {
            let (name, key) = if language.is_empty() { ("Subtitles", ANY) } else { (&language[..], &language[..]) };
            let _ = write!(s, "#EXT-X-MEDIA:TYPE=SUBTITLES,GROUP-ID=\"s\",NAME=\"{name}\"");
            if !language.is_empty() {
                let _ = write!(s, ",LANGUAGE=\"{language}\"");
            }
            let _ = write!(s, ",DEFAULT=NO,AUTOSELECT=NO,URI=\"s-{key}.m3u8\"\n");
        }
        s.push_str("#EXT-X-STREAM-INF:BANDWIDTH=8000000");
        if !self.audio.is_empty() {
            s.push_str(",AUDIO=\"a\"");
        }
        s.push_str(",SUBTITLES=\"s\"");
        s.push_str(if self.audio.is_empty() { "\nindex.m3u8\n" } else { "\nv.m3u8\n" });
        s
    }
}

/// The name of the track for subtitles of no named language.
pub(crate) const ANY: &str = "x";

/// Which of a run's subtitle files has the words for `language`: that language's, or else one that names none. The
/// unnamed track takes whatever there is.
pub(crate) fn words_of(have: &[String], language: &str) -> Option<usize> {
    let unnamed = || have.iter().position(String::is_empty);
    if language == ANY {
        return unnamed().or_else(|| (!have.is_empty()).then_some(0));
    }
    have.iter().position(|h| same_language(h, language)).or_else(unnamed)
}

/// Adds a language to those named, once however it is written.
pub(crate) fn name_language(named: &mut Vec<String>, language: &str) {
    let language = code(language);
    if named.len() < MOST && !language.is_empty() && !named.iter().any(|n| same_language(n, &language)) {
        named.push(language);
    }
}

/// The words of a file beside a title, `words` being WebVTT on the file's own clock, moved to the stream's: what was
/// at `start` in the file is at `offset` in the stream, for `length` seconds.
pub(crate) fn moved(words: &str, start: f64, offset: f64, length: Option<f64>) -> String {
    let time = |t: f64| format!("{:02}:{:02}:{:06.3}", (t / 3600.0) as u64, (t / 60.0) as u64 % 60, t % 60.0);
    let mut out = String::from("WEBVTT\n\n");
    let words = words.replace('\r', "");
    for block in words.split("\n\n") {
        let mut lines = block.lines().skip_while(|l| !l.contains("-->"));
        let Some((a, b)) = lines.next().and_then(|l| l.split_once("-->")) else { continue };
        let (Some(a), Some(b)) = (seconds(a), seconds(b.split_whitespace().next().unwrap_or_default())) else {
            continue;
        };
        let (a, b) = (a - start, length.map_or(b - start, |l| (b - start).min(l)));
        if b <= 0.0 || b <= a {
            continue;
        }
        let _ = write!(out, "{} --> {}\n", time(a.max(0.0) + offset), time(b + offset));
        for line in lines {
            let _ = writeln!(out, "{line}");
        }
        out.push('\n');
    }
    out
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
    fn subtitles_are_offered_by_language_and_each_programme_gives_its_own() {
        let offered = Tracks { audio: vec![track(0, "eng"), track(1, "fre")], subtitles: vec![] };
        let swapped = Tracks { audio: vec![track(0, "fre"), track(1, "eng")], subtitles: vec![track(0, "fre")] };
        let p = offered.picks(&swapped);
        assert_eq!((p.audio, p.subtitles), (vec![Some(1), Some(0)], vec![0]));
        assert_eq!(offered.picks(&Tracks::default()).audio, [None, None]);
        let m = offered.master(&[]);
        assert!(m.contains("URI=\"a1.m3u8\"") && m.contains("URI=\"s-x.m3u8\"") && m.ends_with("v.m3u8\n"), "{m}");
        let mut named = Vec::new();
        ["en", "eng", "", "fre"].iter().for_each(|l| name_language(&mut named, l));
        assert_eq!(named, ["en", "fre"]);
        assert!(offered.master(&named).contains("URI=\"s-fre.m3u8\""));
        let run = ["fra".to_owned(), "eng".to_owned()];
        assert_eq!((words_of(&run, "en"), words_of(&run, "fre"), words_of(&run, "de")), (Some(1), Some(0), None));
        assert_eq!(
            (words_of(&run, ANY), words_of(&[String::new()], "de"), words_of(&[], ANY)),
            (Some(0), Some(0), None)
        );
    }

    #[test]
    fn words_beside_a_file_move_to_the_streams_clock() {
        let all = "WEBVTT\n\n1\n00:00:05.000 --> 00:00:07.000\ngone\n\n00:01:00.000 --> 00:01:02.000 line:0\nkept\n";
        let got = moved(all, 59.0, 100.0, Some(30.0));
        assert!(got.contains("00:01:41.000 --> 00:01:43.000\nkept") && !got.contains("gone"), "{got}");
    }

    #[test]
    fn a_segment_has_the_cues_that_are_on_in_it() {
        let all = "WEBVTT\n\n00:01.000 --> 00:03.000\none\n\n00:05.000 --> 00:07.000\ntwo\n\n";
        let got = within(all, 2.0, 4.0);
        assert!(got.contains("one") && !got.contains("two"), "{got}");
    }
}
