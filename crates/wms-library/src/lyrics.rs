// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A song's words: reading a timed (.lrc) or plain text, and what is needed to look a song up. Where the words are found
//! (a file beside the song, its tags, a lyrics service) is the server's to do; this is what they are and which song.

use serde_json::Value;
use wms_core::Viewer;
use wms_db::rusqlite::OptionalExtension;

use crate::items::{self, ItemKind};
use crate::{Error, Library};

/// The most bytes of words that are read or kept.
pub const MAX_BYTES: usize = 256 * 1024;

/// One line of words and when it starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Milliseconds from the start of the song.
    pub start_ms: i64,
    /// The words.
    pub text: String,
}

/// A song's words, timed or plain.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Words {
    /// Each line with its time. Empty when the words have no times.
    pub timed: Vec<Line>,
    /// The words without times, when there are no timed lines.
    pub plain: String,
}

impl Words {
    /// Whether there are no words at all.
    pub fn is_empty(&self) -> bool {
        self.timed.is_empty() && self.plain.trim().is_empty()
    }
}

/// Text from bytes: UTF-8 (with or without a byte order mark), UTF-16 with a mark, or else Latin-1.
pub fn decode(bytes: &[u8]) -> String {
    let bytes = &bytes[..bytes.len().min(MAX_BYTES)];
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], big: bool| {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|p| if big { u16::from_be_bytes([p[0], p[1]]) } else { u16::from_le_bytes([p[0], p[1]]) })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, false);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, true);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|b| char::from(*b)).collect(),
    }
}

/// A time such as `01:23.45` or `1:02` in milliseconds.
fn stamp(s: &str) -> Option<i64> {
    let (minutes, rest) = s.split_once(':')?;
    let minutes: i64 = minutes.trim().parse().ok().filter(|m| *m >= 0)?;
    let (seconds, fraction) = match rest.split_once(['.', ':']) {
        Some((s, f)) => (s, f),
        None => (rest, ""),
    };
    let seconds: i64 = seconds.trim().parse().ok().filter(|s| (0..60).contains(s))?;
    let millis = if fraction.is_empty() {
        0
    } else if fraction.chars().all(|c| c.is_ascii_digit()) {
        let digits: String = fraction.chars().take(3).collect();
        digits.parse::<i64>().ok()? * 10_i64.pow(3 - digits.len() as u32)
    } else {
        return None;
    };
    Some((minutes * 60 + seconds) * 1000 + millis)
}

/// Takes the `<mm:ss.xx>` stamps of words timed one by one out of a line.
fn without_word_stamps(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        let Some(close) = rest[open..].find('>') else { break };
        if stamp(&rest[open + 1..open + close]).is_some() {
            out.push_str(&rest[..open]);
            rest = &rest[open + close + 1..];
        } else {
            out.push_str(&rest[..=open]);
            rest = &rest[open + 1..];
        }
    }
    out.push_str(rest);
    out.trim().to_owned()
}

/// Reads words: lines that start with `[mm:ss.xx]` are timed (a line may have several stamps), `[offset:ms]` moves
/// them, and other `[tag:value]` lines (artist, title) are left out. Without any stamp it is plain text.
pub fn parse(text: &str) -> Words {
    let mut timed = Vec::new();
    let mut plain = Vec::new();
    let mut offset = 0_i64;
    for line in text.lines() {
        let mut rest = line.trim();
        let mut stamps = Vec::new();
        let mut tag_only = false;
        while let Some(inner) = rest.strip_prefix('[').and_then(|r| r.split_once(']')) {
            let (inside, after) = inner;
            if let Some(ms) = stamp(inside) {
                stamps.push(ms);
            } else if let Some(value) = inside.strip_prefix("offset:") {
                offset = value.trim().parse().unwrap_or(0);
                tag_only = true;
            } else if inside.split_once(':').is_some_and(|(k, _)| k.chars().all(|c| c.is_ascii_alphabetic())) {
                tag_only = true;
            } else {
                break;
            }
            rest = after.trim_start();
        }
        if stamps.is_empty() {
            if !tag_only {
                plain.push(line.trim().to_owned());
            }
            continue;
        }
        let words = without_word_stamps(rest);
        for ms in stamps {
            timed.push(Line { start_ms: ms, text: words.clone() });
        }
    }
    if timed.is_empty() {
        return Words { timed, plain: plain.join("\n").trim().to_owned() };
    }
    for line in &mut timed {
        line.start_ms = (line.start_ms - offset).max(0);
    }
    timed.sort_by_key(|l| l.start_ms);
    Words { timed, plain: String::new() }
}

/// One answer of the lyrics service.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// The song's name there.
    pub title: String,
    /// Its length in seconds, when it says.
    pub duration_sec: f64,
    /// The timed words as an .lrc text.
    pub synced: String,
    /// The words without times.
    pub plain: String,
    /// A song with no words.
    pub instrumental: bool,
}

impl Found {
    /// One record of the service's answer.
    pub fn from_record(v: &Value) -> Found {
        let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
        Found {
            title: text("trackName"),
            duration_sec: v["duration"].as_f64().unwrap_or(0.0),
            synced: text("syncedLyrics"),
            plain: text("plainLyrics"),
            instrumental: v["instrumental"].as_bool().unwrap_or(false),
        }
    }

    /// Its words, timed when they came timed.
    pub fn words(&self) -> Words {
        let timed = parse(&self.synced);
        if !timed.timed.is_empty() { timed } else { parse(&self.plain) }
    }
}

/// Which of a search's answers fits the song: the nearest in length that has words, timed ones before plain. Nothing
/// within a few seconds means nothing fits (a live version has the right words and the wrong timing).
pub fn best_match(list: Vec<Found>, duration_sec: f64) -> Option<Found> {
    let mut best: Option<(f64, Found)> = None;
    for f in list {
        if f.synced.trim().is_empty() && f.plain.trim().is_empty() {
            continue;
        }
        let mut d = 0.0;
        if duration_sec > 0.0 && f.duration_sec > 0.0 {
            d = (duration_sec - f.duration_sec).abs();
            if d > 4.0 {
                continue;
            }
        }
        if f.synced.trim().is_empty() {
            d += 100.0;
        }
        if best.as_ref().is_none_or(|(score, _)| d < *score) {
            best = Some((d, f));
        }
    }
    best.map(|(_, f)| f)
}

/// The song whose words are wanted.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    /// Its number.
    pub id: i64,
    /// Where its file is.
    pub path: String,
    /// What it is called.
    pub title: String,
    /// Who sings it.
    pub artist: String,
    /// The album.
    pub album: String,
    /// Its length in seconds, when known.
    pub duration_sec: f64,
}

impl Library {
    /// The song of this number if the viewer may see it, with where its file is. Nothing for a title that is not a
    /// song, or has no file.
    pub async fn lyrics_song(&self, viewer: &Viewer, id: i64) -> Result<Option<Song>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let item = items::get(c, &viewer, id)?;
                if item.kind != ItemKind::Track {
                    return Ok(None);
                }
                let path: Option<String> = c
                    .query_row(
                        "SELECT path FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part LIMIT 1",
                        [id],
                        |r| r.get(0),
                    )
                    .optional()?;
                let roots: Vec<String> = c
                    .prepare("SELECT path FROM library_folders WHERE library_id = ?1")?
                    .query_map([item.library_id], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                let Some(path) = path else { return Ok(None) };
                // Only a file inside the library's own folders is read for words.
                let inside = std::fs::canonicalize(&path).is_ok_and(|real| {
                    roots.iter().any(|root| std::fs::canonicalize(root).is_ok_and(|r| real.starts_with(r)))
                });
                if !inside {
                    return Ok(None);
                }
                Ok(Some(Song {
                    id,
                    path,
                    title: item.title,
                    artist: item.artist.filter(|a| !a.is_empty()).or(item.album_artist).unwrap_or_default(),
                    album: item.album.unwrap_or_default(),
                    duration_sec: item.runtime_ms.unwrap_or(0) as f64 / 1000.0,
                }))
            })
            .await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn timed_words_are_read_in_time_order_with_their_offset() {
        let w = parse(
            "[ar:Paper Birds]\n[offset:500]\n[00:12.50]Second\n[00:01.00][00:20.00]First and again\n[00:30]<00:30.00>Last",
        );
        let at: Vec<(i64, &str)> = w.timed.iter().map(|l| (l.start_ms, l.text.as_str())).collect();
        assert_eq!(at, [(500, "First and again"), (12_000, "Second"), (19_500, "First and again"), (29_500, "Last")]);
        assert!(w.plain.is_empty());
    }

    #[test]
    fn words_with_no_times_are_plain_and_tags_are_left_out() {
        let w = parse("[ti:Quiet Rooms]\nOne line\n\nAnother");
        assert!(w.timed.is_empty());
        assert_eq!(w.plain, "One line\n\nAnother");
        assert!(parse("   \n").is_empty());
    }

    #[test]
    fn bytes_are_read_as_utf8_utf16_or_latin1() {
        assert_eq!(decode(b"\xEF\xBB\xBFcaf\xC3\xA9"), "caf\u{e9}");
        assert_eq!(decode(b"caf\xE9"), "caf\u{e9}");
        assert_eq!(decode(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
    }

    #[test]
    fn the_nearest_in_length_that_has_words_wins_and_timed_beats_plain() {
        let f = |d: f64, synced: &str, plain: &str| Found {
            duration_sec: d,
            synced: synced.into(),
            plain: plain.into(),
            ..Found::default()
        };
        let picked =
            best_match(vec![f(200.0, "", "plain"), f(201.0, "[00:01]x", ""), f(240.0, "[00:01]live", "")], 200.0)
                .unwrap();
        assert_eq!(picked.synced, "[00:01]x");
        assert!(best_match(vec![f(240.0, "[00:01]live", "")], 200.0).is_none());
    }
}
