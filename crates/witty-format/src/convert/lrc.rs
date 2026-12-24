// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! LRC lyrics, with line times, word times (`<mm:ss.xx>`), speaker marks and `[offset:]`; and plain text.

use std::fmt::Write as _;

use serde_json::{Map, Value};

use super::{Lost, clean, decode, lose, map, raw, usable};
use crate::audio::{self, Line};
use crate::{Error, Package, WITTYAUDIO, time};

const MAX_LINES: usize = 5000;
const MAX_WORDS: usize = 400;
const MAX_ALL_WORDS: usize = 20_000;
const MAX_STAMPS: usize = 32;
/// From this many lines the text lies in `data/`, so that a scan stays quick.
const LINES_IN_MANIFEST: usize = 200;

/// A time such as `[01:02.50]` at the start of `s`: its milliseconds and its length.
fn stamp(s: &str, open: u8, close: u8) -> Option<(i64, usize)> {
    let b = s.as_bytes();
    let digits = |from: usize, most: usize| -> Option<(i64, usize)> {
        let n = b.get(from..)?.iter().take(most).take_while(|c| c.is_ascii_digit()).count();
        (n > 0).then(|| (b[from..from + n].iter().fold(0i64, |v, c| v * 10 + i64::from(c - b'0')), n))
    };
    if b.first() != Some(&open) {
        return None;
    }
    let (min, n) = digits(1, 3)?;
    let mut at = 1 + n;
    if b.get(at) != Some(&b':') {
        return None;
    }
    let (sec, n) = digits(at + 1, 2)?;
    at += 1 + n;
    let mut ms = min * 60_000 + sec * 1000;
    if matches!(b.get(at), Some(b'.' | b':')) {
        let (frac, n) = digits(at + 1, 3)?;
        ms += frac * [100, 10, 1][n - 1];
        at += 1 + n;
    }
    (b.get(at) == Some(&close)).then_some((ms, at + 1))
}

fn tag(line: &str) -> Option<(&str, &str)> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    let (name, value) = inner.split_once(':')?;
    (!name.is_empty() && name.bytes().all(|c| c.is_ascii_alphabetic())).then_some((name, value.trim()))
}

/// The speaker mark in front of a line, and what is left.
fn speaker(s: &str) -> (Option<&str>, &str) {
    let n = match s.as_bytes() {
        [b'v', d, b':', ..] if d.is_ascii_digit() => 3,
        [b'F' | b'M' | b'D', b':', ..] => 2,
        _ => return (None, s),
    };
    (Some(&s[..n - 1]), s[n..].trim_start())
}

struct Word {
    at: i64,
    end: Option<i64>,
    text: String,
}

struct Read {
    at: i64,
    end: Option<i64>,
    text: String,
    words: Vec<Word>,
    voice: Option<String>,
}

/// `<00:01.00> one <00:01.50> two` as timed words. A mark with nothing after it ends the word before. Words before the
/// first mark are sung from the line's time.
fn words_of(s: &str, line_at: i64) -> (Vec<Word>, String) {
    let marks: Vec<(usize, usize, i64)> = s
        .match_indices('<')
        .filter_map(|(i, _)| stamp(&s[i..], b'<', b'>').map(|(ms, len)| (i, i + len, ms)))
        .collect();
    let squeeze = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some(first) = marks.first() else { return (Vec::new(), squeeze(s)) };
    let mut pieces = vec![(line_at, &s[..first.0])];
    for (i, &(_, from, at)) in marks.iter().enumerate() {
        pieces.push((at, &s[from..marks.get(i + 1).map_or(s.len(), |m| m.0)]));
    }
    let mut words: Vec<Word> = Vec::new();
    for (i, (at, text)) in pieces.into_iter().enumerate() {
        let word = squeeze(text);
        if word.is_empty() {
            if i > 0
                && let Some(last) = words.last_mut()
            {
                last.end = last.end.or((at > last.at).then_some(at));
            }
            continue;
        }
        if text.starts_with(char::is_whitespace)
            && let Some(last) = words.last_mut()
            && !last.text.ends_with(' ')
        {
            last.text.push(' ');
        }
        let space = if text.ends_with(char::is_whitespace) { " " } else { "" };
        words.push(Word { at, end: None, text: format!("{word}{space}") });
    }
    if let Some(last) = words.last_mut() {
        last.text.truncate(last.text.trim_end().len());
    }
    let shown = words.iter().map(|w| w.text.as_str()).collect();
    (words, shown)
}

fn seconds(ms: i64) -> Value {
    time::number(ms as f64 / 1000.0)
}

/// Reads an LRC or a plain text of words into `lyrics`, if the file has no words yet. `[ti:]`, `[ar:]` and `[al:]` go
/// into empty details.
pub fn import(p: &mut Package, data: &[u8]) -> Result<Lost, Error> {
    let mut lost = Lost::new();
    if p.doc.format != &WITTYAUDIO {
        return Err(Error::one("", "lyrics go into a .wittyaudio"));
    }
    let text = decode(data, &mut lost)?;
    if raw(p, "lyrics").any(|l| l.get("kind").and_then(Value::as_str) == Some("words")) {
        lose(&mut lost, "all of it, for the file has words");
        return Ok(lost);
    }
    let (mut lines, mut plain, mut tags) = (Vec::<Read>::new(), Vec::new(), Vec::new());
    let (mut offset, mut words_left) = (0i64, MAX_ALL_WORDS);
    for line in text.split(['\n', '\r']).map(str::trim) {
        let mut rest = line;
        let mut stamps = Vec::new();
        while let Some((ms, len)) = stamp(rest, b'[', b']') {
            if stamps.len() < MAX_STAMPS {
                stamps.push(ms);
            }
            rest = rest[len..].trim_start();
        }
        if stamps.is_empty() {
            match tag(rest) {
                Some((name, value)) => tags.push((name.to_ascii_lowercase(), value)),
                None => plain.push(rest),
            }
            continue;
        }
        let (voice, rest) = speaker(rest);
        for at in stamps {
            if lines.len() >= MAX_LINES {
                lose(&mut lost, format!("lines after the first {MAX_LINES}"));
                break;
            }
            let (mut words, shown) = words_of(rest, at);
            if words.len() > MAX_WORDS.min(words_left) {
                lose(&mut lost, "word times of very long texts");
                words.clear();
            }
            words_left -= words.len();
            let shown = clean(&shown, 1000, &mut lost);
            // A word time that doesn't match the cut text would be wrong.
            if words.iter().map(|w| w.text.as_str()).collect::<String>() != shown {
                words.clear();
            }
            lines.push(Read { at, end: None, text: shown, words, voice: voice.map(str::to_owned) });
        }
    }
    let mut details = Map::new();
    let mut by = None;
    for (name, value) in tags {
        let value = clean(value, 200, &mut lost);
        if value.is_empty() {
            continue;
        }
        match name.as_str() {
            "offset" => offset = value.parse().ok().filter(|v: &i64| v.unsigned_abs() <= 86_400_000).unwrap_or(0),
            "ti" => drop(details.insert("title".into(), value.into())),
            "ar" => drop(details.insert("artists".into(), vec![Value::from(value)].into())),
            "al" => drop(details.insert("album".into(), value.into())),
            "by" => by = Some(value),
            "length" => lose(&mut lost, "[length:]"),
            other => lose(&mut lost, format!("[{}:]", clean(other, 20, &mut Lost::new()))),
        }
    }
    // LRC's offset moves lyrics earlier when positive.
    let moved = |t: i64| (t - offset).max(0);
    for l in &mut lines {
        l.at = moved(l.at);
        for w in &mut l.words {
            w.at = moved(w.at);
            w.end = w.end.map(moved);
        }
    }
    lines.sort_by_key(|l| l.at);
    // A time with nothing after it ends the line before it.
    let mut sung: Vec<Read> = Vec::new();
    for l in lines {
        if !l.text.is_empty() {
            sung.push(l);
        } else if let Some(before) = sung.last_mut()
            && l.at > before.at
        {
            before.end = before.end.or(Some(l.at));
        }
    }
    let joined = plain.join("\n").trim().to_owned();
    if !sung.is_empty() && !joined.is_empty() {
        lose(&mut lost, "lines without a time");
    }
    if sung.is_empty() && joined.is_empty() {
        lose(&mut lost, "there were no words in it");
        return Ok(lost);
    }

    // Who sings: "v1", "v2" stand left and right in turn.
    let mut voices: Vec<(String, Map<String, Value>)> = Vec::new();
    for l in &sung {
        let Some(mark) = &l.voice else { continue };
        if voices.iter().any(|(m, _)| m == mark) {
            continue;
        }
        let id = format!("voice-{}", voices.len() + 1);
        let mut v = map([("id", id.into())]);
        match mark.as_str() {
            "F" => drop(v.insert("label".into(), "Female".into())),
            "M" => drop(v.insert("label".into(), "Male".into())),
            "D" => drop(v.insert("label".into(), "Duet".into())),
            _ => {
                let side = if voices.len().is_multiple_of(2) { "left" } else { "right" };
                v.insert("side".into(), side.into());
            }
        }
        voices.push((mark.clone(), v));
    }
    let lines: Vec<Value> = sung
        .iter()
        .enumerate()
        .filter(|(_, l)| usable(l.at as f64 / 1000.0).is_some())
        .map(|(i, l)| {
            let mut line = map([("id", format!("line-{}", i + 1).into()), ("start", seconds(l.at))]);
            if let Some(end) = l.end {
                line.insert("end".into(), seconds(end));
            }
            line.insert("text".into(), l.text.clone().into());
            if let Some(mark) = &l.voice
                && let Some((_, v)) = voices.iter().find(|(m, _)| m == mark)
            {
                line.insert("voices".into(), vec![v.get("id").cloned().unwrap_or_default()].into());
            }
            if !l.words.is_empty() {
                let syllables: Vec<Value> = l
                    .words
                    .iter()
                    .map(|w| {
                        let mut s = map([("start", seconds(w.at))]);
                        if let Some(end) = w.end.filter(|e| *e > w.at) {
                            s.insert("end".into(), seconds(end));
                        }
                        s.insert("text".into(), w.text.clone().into());
                        s.into()
                    })
                    .collect();
                line.insert("syllables".into(), syllables.into());
            }
            line.into()
        })
        .collect();

    let mut entry = map([("id", p.free_id("words").into()), ("kind", "words".into())]);
    if !voices.is_empty() {
        entry.insert("voices".into(), voices.into_iter().map(|(_, v)| Value::Object(v)).collect::<Vec<_>>().into());
    }
    if lines.is_empty() {
        entry.insert("plain".into(), clean(&joined, 100_000, &mut lost).into());
    } else if lines.len() < LINES_IN_MANIFEST {
        entry.insert("lines".into(), lines.into());
    } else {
        let name = "data/lyrics.json";
        let data = serde_json::to_vec(&map([("lines", lines.into())])).map_err(|e| Error::one(name, e.to_string()))?;
        p.add_file(name, data)?;
        entry.insert("file".into(), name.into());
    }
    p.change(|m| {
        if !details.is_empty()
            && let Some(mine) = m.entry("details").or_insert_with(|| Value::Object(Map::new())).as_object_mut()
        {
            for (k, v) in details {
                if !mine.contains_key(&k) {
                    mine.insert(k, v);
                }
            }
        }
        if let Some(by) = by {
            let record = m.entry("record").or_insert_with(|| Value::Object(Map::new()));
            if let Some(sources) = record
                .as_object_mut()
                .and_then(|r| r.entry("sources").or_insert_with(|| Value::Array(Vec::new())).as_array_mut())
            {
                sources.push(map([("id", "lrc-by".into()), ("kind", "person".into()), ("label", by.into())]).into());
            }
        }
    })?;
    p.add(&["lyrics"], entry)?;
    Ok(lost)
}

/// What an LRC is to hold beyond the lines.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// Write `v1:` and so on before a line.
    pub voices: bool,
    /// Write the end of a syllable before a pause as an empty time mark.
    pub ends: bool,
}

fn clock(sec: f64) -> String {
    let ms = ((sec.max(0.0) * 1000.0).round() as i64).min(999 * 60_000 + 59_999);
    let (min, sec, frac) = (ms / 60_000, ms / 1000 % 60, ms % 1000);
    if frac % 10 == 0 { format!("{min:02}:{sec:02}.{:02}", frac / 10) } else { format!("{min:02}:{sec:02}.{frac:03}") }
}

/// The words as LRC, or as plain text when they have no times.
pub fn export(p: &Package, options: Options) -> (String, Lost) {
    let mut lost = Lost::new();
    let texts = audio::lyrics(&p.doc, |name| p.files.get(name).cloned());
    if texts.iter().any(|t| t.kind != "words") {
        lose(&mut lost, "translations and pronunciations");
    }
    for (key, what) in [("music", "chords and sections"), ("chapters", "the chapters")] {
        if p.doc.manifest.contains_key(key) {
            lose(&mut lost, what);
        }
    }
    let Some(words) = texts.iter().find(|t| t.kind == "words") else { return (String::new(), lost) };
    let mut timed: Vec<&Line> = words.lines.iter().filter(|l| l.start.is_some()).collect();
    if timed.is_empty() {
        return (words.plain.clone().unwrap_or_default(), lost);
    }
    if timed.len() < words.lines.len() {
        lose(&mut lost, "lines without a time");
    }
    timed.sort_by(|a, b| a.start.unwrap_or(0.0).total_cmp(&b.start.unwrap_or(0.0)));
    let one_line = |s: &str| s.replace('\n', " ");
    let mut out = String::new();
    for l in timed {
        let _ = write!(out, "[{}]", clock(l.start.unwrap_or(0.0)));
        if l.background {
            lose(&mut lost, "which lines are in the background");
        }
        if l.end.is_some() {
            lose(&mut lost, "the ends of lines");
        }
        if let Some(voice) = l.voices.first() {
            match words.voices.iter().position(|v| &v.id == voice) {
                Some(n) if options.voices && n < 9 => {
                    let _ = write!(out, "v{}: ", n + 1);
                }
                _ => lose(&mut lost, "who sings which line"),
            }
        }
        if l.syllables.is_empty() {
            out.push_str(&one_line(&l.text));
        }
        for (i, s) in l.syllables.iter().enumerate() {
            let _ = write!(out, "<{}>{}", clock(s.start), one_line(&s.text));
            let next = l.syllables.get(i + 1).map(|n| n.start);
            if let Some(end) = s.end.filter(|e| next.is_none_or(|n| *e < n)) {
                if options.ends {
                    let _ = write!(out, "<{}>", clock(end));
                } else {
                    lose(&mut lost, "where a syllable ends before a pause");
                }
            }
        }
        out.push('\n');
    }
    if !words.voices.iter().all(|v| v.side.is_none()) {
        lose(&mut lost, "the sides of the voices");
    }
    (out, lost)
}
