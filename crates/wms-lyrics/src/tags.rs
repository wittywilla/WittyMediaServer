// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The lyrics a song carries inside it.
//!
//! An MP3, WAV or AIFF's ID3v2 tag is read with the `id3` crate, for its timed (SYLT) and plain (USLT) frames;
//! FFmpeg passes on only the plain ones. Every other format's lyrics tag (FLAC, Ogg, Opus, M4A, WMA, APE) comes
//! from ffprobe.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use id3::frame::{SynchronisedLyrics, SynchronisedLyricsType, TimestampFormat};
use wms_media::{RunOptions, Tools, file_input, proc};

use crate::lrc::{self, Doc, Line, Word};
use crate::{MAX_BYTES, MAX_LINES};

/// No real tag is larger; a file that says so is left alone.
const MAX_TAG_BYTES: u32 = 64 << 20;
/// How long ffprobe may take over one song.
const PROBE_TIME: Duration = Duration::from_secs(15);

/// The lyrics in the ID3 tag of an open file; empty when there are none or the tag is damaged.
pub fn from_id3<R: Read + Seek>(mut file: R) -> Doc {
    let mut head = [0u8; 10];
    if file.read_exact(&mut head).is_err() || file.seek(SeekFrom::Start(0)).is_err() {
        return Doc::default();
    }
    if head.starts_with(b"ID3") {
        let size = head[6..10].iter().fold(0u32, |n, b| (n << 7) | u32::from(b & 0x7f));
        if size > MAX_TAG_BYTES {
            return Doc::default();
        }
    }
    // Never more than the largest tag and a little of what's around it, however the file lies about itself.
    let Ok(tag) = id3::Tag::read_from2(Bounded { file, left: u64::from(MAX_TAG_BYTES) * 2 }) else {
        return Doc::default();
    };
    let timed = tag.synchronised_lyrics().map(from_sylt).find(Doc::synced);
    if let Some(doc) = timed {
        return doc;
    }
    // USLT sometimes holds a whole LRC file.
    tag.lyrics().map(|l| lrc::parse(&l.text)).find(|d| !d.is_empty()).unwrap_or_default()
}

/// A reader that gives up after `left` bytes.
struct Bounded<R> {
    file: R,
    left: u64,
}

impl<R: Read> Read for Bounded<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let most = buf.len().min(usize::try_from(self.left).unwrap_or(usize::MAX));
        let n = self.file.read(&mut buf[..most])?;
        self.left -= n as u64;
        Ok(n)
    }
}

impl<R: Seek> Seek for Bounded<R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.file.seek(to)
    }
}

/// A SYLT frame's lines. Only times in milliseconds are read: the other kind counts MPEG frames. Where some pieces
/// start a new line (a leading line break) and some don't, the pieces are words.
fn from_sylt(s: &SynchronisedLyrics) -> Doc {
    use SynchronisedLyricsType as Kind;
    if s.timestamp_format != TimestampFormat::Ms
        || !matches!(s.content_type, Kind::Lyrics | Kind::Transcription | Kind::Other)
    {
        return Doc::default();
    }
    let pieces = &s.content[..s.content.len().min(MAX_LINES * 4)];
    let breaks = |t: &str| t.starts_with(['\n', '\r']);
    let by_word = pieces.iter().skip(1).any(|(_, t)| breaks(t)) && pieces.iter().skip(1).any(|(_, t)| !breaks(t));
    let mut lines: Vec<Line> = Vec::new();
    let mut bytes = 0;
    for (at, text) in pieces {
        bytes += text.len();
        if bytes > MAX_BYTES {
            break;
        }
        let at_ms = i64::from(*at).min(lrc::MAX_TIME_MS);
        let new_line = !by_word || lines.is_empty() || breaks(text);
        let word = text.trim_matches(['\n', '\r']);
        if word.trim().is_empty() {
            continue;
        }
        if new_line {
            if lines.len() >= MAX_LINES {
                break;
            }
            lines.push(Line { at_ms, end_ms: None, text: String::new(), words: Vec::new() });
        }
        if let Some(line) = lines.last_mut() {
            line.text.push_str(word);
            if by_word {
                line.words.push(Word { at_ms, text: word.trim_start().to_string() });
            }
        }
    }
    for l in &mut lines {
        l.text = l.text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    Doc::timed(lines)
}

/// Whether a tag of this name (lower case) holds lyrics.
fn is_lyrics_tag(name: &str) -> bool {
    matches!(name, "lyrics" | "unsyncedlyrics" | "unsynced lyrics" | "uslt" | "wm/lyrics")
        || name.starts_with("lyrics-")
}

/// The lyrics tag ffprobe finds in the file or in its sound stream.
pub async fn from_ffprobe(tools: &Tools, song: &Path) -> Doc {
    let mut args = proc::args(["-v", "error", "-show_entries", "format_tags:stream_tags", "-of", "json"]);
    args.extend(file_input(song));
    let opts = RunOptions { timeout: Some(PROBE_TIME), stdout_limit: 4 << 20, ..RunOptions::default() };
    let Ok(out) = proc::run(&tools.ffprobe, &args, &opts).await else { return Doc::default() };
    let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else { return Doc::default() };
    let format = std::iter::once(&json["format"]["tags"]);
    let streams = json["streams"].as_array().into_iter().flatten().map(|s| &s["tags"]);
    for tags in format.chain(streams).filter_map(|t| t.as_object()) {
        for (name, value) in tags {
            if is_lyrics_tag(&name.to_ascii_lowercase()) {
                let doc = lrc::parse(value.as_str().unwrap_or_default());
                if !doc.is_empty() {
                    return doc;
                }
            }
        }
    }
    Doc::default()
}

/// The lyrics inside a song: the ID3 tag first (it can be timed), then whatever ffprobe finds.
pub async fn embedded(tools: Option<&Tools>, song: &Path) -> Doc {
    let path = song.to_path_buf();
    let id3 = tokio::task::spawn_blocking(move || File::open(path).map(from_id3).unwrap_or_default()).await;
    match (id3.unwrap_or_default(), tools) {
        (doc, _) if !doc.is_empty() => doc,
        (_, Some(tools)) => from_ffprobe(tools, song).await,
        (doc, None) => doc,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use id3::frame::Lyrics as Uslt;
    use id3::{TagLike, Version};

    use super::*;

    fn sylt(content: &[(u32, &str)], timestamp_format: TimestampFormat) -> SynchronisedLyrics {
        SynchronisedLyrics {
            lang: "eng".into(),
            timestamp_format,
            content_type: SynchronisedLyricsType::Lyrics,
            description: String::new(),
            content: content.iter().map(|(t, s)| (*t, (*s).to_string())).collect(),
        }
    }

    fn written(tag: &id3::Tag, version: Version) -> Vec<u8> {
        let mut out = Vec::new();
        tag.write_to(&mut out, version).unwrap();
        out.extend_from_slice(b"\xff\xfbsound");
        out
    }

    #[test]
    fn plain_frame_in_both_versions() {
        for version in [Version::Id3v23, Version::Id3v24] {
            let mut tag = id3::Tag::new();
            tag.add_frame(Uslt { lang: "eng".into(), description: "d".into(), text: "one\ntwo \u{e9}".into() });
            let doc = from_id3(Cursor::new(written(&tag, version)));
            assert_eq!((doc.synced(), doc.plain.as_str()), (false, "one\ntwo \u{e9}"));
        }
        let mut tag = id3::Tag::new();
        tag.add_frame(Uslt { lang: "eng".into(), description: String::new(), text: "[00:02.00]timed inside".into() });
        assert_eq!(from_id3(Cursor::new(written(&tag, Version::Id3v24))).lines[0].at_ms, 2000);
    }

    #[test]
    fn timed_frame_wins_over_plain() {
        let mut tag = id3::Tag::new();
        tag.add_frame(Uslt { lang: "eng".into(), description: String::new(), text: "untimed".into() });
        tag.add_frame(sylt(&[(3000, "\nsecond"), (1000, "first")], TimestampFormat::Ms));
        let doc = from_id3(Cursor::new(written(&tag, Version::Id3v24)));
        let got: Vec<_> = doc.lines.iter().map(|l| (l.at_ms, l.text.as_str(), l.end_ms)).collect();
        assert_eq!(got, [(1000, "first", Some(3000)), (3000, "second", None)]);
        // Times counted in MPEG frames are not milliseconds.
        let mut tag = id3::Tag::new();
        tag.add_frame(sylt(&[(30, "frames")], TimestampFormat::Mpeg));
        assert!(from_id3(Cursor::new(written(&tag, Version::Id3v24))).is_empty());
    }

    #[test]
    fn timed_words() {
        let mut tag = id3::Tag::new();
        tag.add_frame(sylt(&[(100, "a "), (300, "lam"), (500, "p"), (900, "\nlit")], TimestampFormat::Ms));
        let doc = from_id3(Cursor::new(written(&tag, Version::Id3v24)));
        assert_eq!(doc.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["a lamp", "lit"]);
        assert_eq!(doc.lines[0].words.len(), 3);
        assert_eq!(doc.lines[0].words[1], Word { at_ms: 300, text: "lam".into() });
    }

    #[test]
    fn damaged_and_absent_tags_are_quietly_empty() {
        let mut tag = id3::Tag::new();
        tag.add_frame(sylt(&[(100, "word")], TimestampFormat::Ms));
        let good = written(&tag, Version::Id3v24);
        for cut in 0..good.len() - 5 {
            let _ = from_id3(Cursor::new(good[..cut].to_vec()));
        }
        assert!(from_id3(Cursor::new(b"RIFFnothing here at all".to_vec())).is_empty());
        // A tag that says it is bigger than any real one.
        assert!(from_id3(Cursor::new(b"ID3\x04\x00\x00\x7f\x7f\x7f\x7fSYLT".to_vec())).is_empty());
    }
}
