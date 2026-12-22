// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading, moving and writing lyrics: LRC with line times, word times and its `[offset:]` tag, and plain text.

use serde::{Deserialize, Serialize};

use crate::{MAX_BYTES, MAX_LINES};

/// A line can be sung at several moments, and each copy holds its words. So what comes out could be far larger than
/// what went in, unless these hold it.
const MAX_STAMPS_PER_LINE: usize = 32;
const MAX_TIMED_WORDS: usize = 20_000;
/// No time is later than this (a day), which also keeps the arithmetic from wrapping.
pub const MAX_TIME_MS: i64 = 24 * 60 * 60 * 1000;

/// One timed word of a line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Word {
    /// Milliseconds from the start of the song.
    pub at_ms: i64,
    /// The word, with the space after it if it has one, so that the words join up as sung.
    pub text: String,
}

/// One timed line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Line {
    /// Milliseconds from the start of the song.
    pub at_ms: i64,
    /// When the next line starts; `None` for the last.
    pub end_ms: Option<i64>,
    /// The line's words.
    pub text: String,
    /// Word times, where the file has them.
    pub words: Vec<Word>,
}

/// Lyrics, read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Doc {
    /// The lines, when they have times.
    pub lines: Vec<Line>,
    /// The words alone, always.
    pub plain: String,
}

impl Doc {
    /// Whether there are times to follow.
    pub fn synced(&self) -> bool {
        !self.lines.is_empty()
    }

    /// Whether there are no words at all.
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty() && self.plain.trim().is_empty()
    }

    /// Timed lines put in order, each ending where the next starts, with the plain words made from them.
    pub(crate) fn timed(mut lines: Vec<Line>) -> Doc {
        lines.sort_by_key(|l| l.at_ms);
        for i in 0..lines.len() {
            lines[i].end_ms = lines.get(i + 1).map(|n| n.at_ms);
        }
        let plain = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join("\n").trim().to_string();
        Doc { lines, plain }
    }

    /// The lyrics with every time moved `by_ms` later (earlier when negative). Times stay within the song's day:
    /// nothing goes before the start.
    pub fn shifted(&self, by_ms: i64) -> Doc {
        let by = by_ms.clamp(-MAX_TIME_MS, MAX_TIME_MS);
        let moved = |t: i64| t.saturating_add(by).clamp(0, MAX_TIME_MS);
        let mut lines = self.lines.clone();
        for l in &mut lines {
            l.at_ms = moved(l.at_ms);
            l.end_ms = l.end_ms.map(moved);
            for w in &mut l.words {
                w.at_ms = moved(w.at_ms);
            }
        }
        Doc { lines, plain: self.plain.clone() }
    }
}

/// Text cut to at most [`MAX_BYTES`], on a character's edge.
pub(crate) fn capped(text: &str) -> &str {
    let mut end = text.len().min(MAX_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A time such as `[01:02.50]` at the start of `s`, between `open` and `close`: its milliseconds and its length.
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

/// A tag line such as `[ar:Somebody]`: its name and value.
fn tag(line: &str) -> Option<(&str, &str)> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?;
    let (name, value) = inner.split_once(':')?;
    (!name.is_empty() && name.bytes().all(|c| c.is_ascii_alphabetic())).then_some((name, value.trim()))
}

/// Takes off a speaker mark some word-timed files put in front of a line: `v1:`, `F:`, `M:` or `D:`.
fn without_speaker(s: &str) -> &str {
    let b = s.as_bytes();
    let n = match b {
        [b'v', d, b':', ..] if d.is_ascii_digit() => 3,
        [b'F' | b'M' | b'D', b':', ..] => 2,
        _ => 0,
    };
    s[n..].trim_start()
}

/// `<00:01.00> one <00:01.50> two` as timed words and the line without its marks. A line with no marks has no words.
/// Words before the first mark are sung from the line's own time.
fn words_of(s: &str, line_at: i64) -> (Vec<Word>, String) {
    let mut marks = Vec::new(); // (where the mark starts, where its text starts, time)
    for (i, _) in s.match_indices('<') {
        if let Some((ms, len)) = stamp(&s[i..], b'<', b'>') {
            marks.push((i, i + len, ms));
        }
    }
    if marks.is_empty() {
        return (Vec::new(), s.to_string());
    }
    let mut pieces = vec![(line_at, &s[..marks[0].0])];
    for (i, &(_, from, at)) in marks.iter().enumerate() {
        pieces.push((at, &s[from..marks.get(i + 1).map_or(s.len(), |m| m.0)]));
    }
    let mut shown = String::new();
    let mut words = Vec::new();
    for (at_ms, text) in pieces {
        shown.push_str(text);
        let word = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if word.is_empty() {
            continue;
        }
        let space = if text.ends_with(char::is_whitespace) { " " } else { "" };
        words.push(Word { at_ms, text: format!("{word}{space}") });
    }
    (words, shown.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Reads lyrics, timed or not. The file's own `[offset:]` tag is applied, so the times are always the song's.
pub fn parse(text: &str) -> Doc {
    let text = capped(text);
    let mut timed = Vec::new();
    let mut plain = Vec::new();
    let mut offset = 0i64;
    let mut words_left = MAX_TIMED_WORDS;
    for raw in text.split(['\n', '\r']).map(str::trim) {
        if timed.len() >= MAX_LINES || plain.len() >= MAX_LINES {
            break;
        }
        // "[00:12.00][00:45.50] words" is one line sung twice.
        let mut rest = raw.trim_start_matches('\u{feff}');
        let mut stamps = Vec::new();
        while let Some((ms, len)) = stamp(rest, b'[', b']') {
            if stamps.len() < MAX_STAMPS_PER_LINE {
                stamps.push(ms);
            }
            rest = rest[len..].trim_start();
        }
        if stamps.is_empty() {
            match tag(rest) {
                Some((name, value)) if name.eq_ignore_ascii_case("offset") => {
                    offset = value.parse().ok().filter(|v: &i64| v.unsigned_abs() <= MAX_TIME_MS as u64).unwrap_or(0);
                }
                Some(_) => {} // [ar:], [ti:], [length:] and the like
                // A Windows file's line ends give an empty piece between the two characters.
                None => plain.push(rest),
            }
            continue;
        }
        let rest = without_speaker(rest);
        for at_ms in stamps {
            if timed.len() >= MAX_LINES {
                break;
            }
            let (mut words, shown) = words_of(rest, at_ms);
            if words.len() > words_left {
                words.clear();
            }
            words_left -= words.len();
            timed.push(Line { at_ms, end_ms: None, text: shown, words });
        }
    }
    if timed.is_empty() {
        let joined = if text.contains("\r\n") { text.replace("\r\n", "\n") } else { text.replace('\r', "\n") };
        let plain = joined
            .lines()
            .map(str::trim)
            .filter(|l| tag(l.trim_start_matches('\u{feff}')).is_none())
            .take(MAX_LINES)
            .collect::<Vec<_>>()
            .join("\n");
        return Doc { lines: Vec::new(), plain: plain.trim().to_string() };
    }
    // LRC's offset moves lyrics earlier when positive: a line stamped 10.000 with offset 500 is sung at 9.500.
    let doc = Doc::timed(timed);
    if offset == 0 { doc } else { doc.shifted(-offset) }
}

fn clock(ms: i64) -> String {
    let ms = ms.clamp(0, MAX_TIME_MS);
    let (min, sec, frac) = (ms / 60_000, ms / 1000 % 60, ms % 1000);
    if frac % 10 == 0 { format!("{min:02}:{sec:02}.{:02}", frac / 10) } else { format!("{min:02}:{sec:02}.{frac:03}") }
}

/// Writes lyrics as LRC, with word times where there are any; plain lyrics stay plain text. What is written reads
/// back the same. A minute count over 999 can't be written, so times are held under it.
pub fn format(doc: &Doc) -> String {
    if !doc.synced() {
        return doc.plain.clone();
    }
    let one_line = |s: &str| s.replace(['\r', '\n'], " ");
    let cap = |t: i64| t.min(999 * 60_000 + 59_999);
    let mut out = String::new();
    for l in &doc.lines {
        out.push_str(&format!("[{}]", clock(cap(l.at_ms))));
        if l.words.is_empty() {
            out.push_str(&one_line(&l.text));
        } else {
            for w in &l.words {
                out.push_str(&format!("<{}>{}", clock(cap(w.at_ms)), one_line(&w.text)));
            }
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(doc: &Doc) -> Vec<(i64, &str)> {
        doc.lines.iter().map(|l| (l.at_ms, l.text.as_str())).collect()
    }

    #[test]
    fn reads_line_times_in_order_with_ends_and_repeats() {
        let d = parse("[ar:Nobody]\r\n[00:12.5]two\r\n[00:01.00][01:00.123]one\r\nnot timed\r\n");
        assert_eq!(at(&d), [(1000, "one"), (12_500, "two"), (60_123, "one")]);
        assert_eq!(d.lines[0].end_ms, Some(12_500));
        assert_eq!(d.lines[2].end_ms, None);
        assert_eq!(d.plain, "one\ntwo\none");
        assert!(d.lines.iter().all(|l| l.words.is_empty()));
    }

    #[test]
    fn reads_word_times_and_speaker_marks() {
        let d = parse("[00:01.00]v1: <00:01.00>a <00:01.40>lam<00:01.60>p\n[00:03.00]F: so <00:03.50>be it");
        assert_eq!(d.lines[0].text, "a lamp");
        let words: Vec<_> = d.lines[0].words.iter().map(|w| (w.at_ms, w.text.as_str())).collect();
        assert_eq!(words, [(1000, "a "), (1400, "lam"), (1600, "p")]);
        // Words before the first mark are sung from the line's time.
        assert_eq!(d.lines[1].words[0], Word { at_ms: 3000, text: "so ".into() });
        assert_eq!(d.lines[1].text, "so be it");
    }

    #[test]
    fn applies_the_files_own_offset_and_never_goes_before_the_start() {
        let d = parse("[offset: 500]\n[00:00.20]<00:00.20>first\n[00:10.00]second");
        assert_eq!(at(&d), [(0, "first"), (9500, "second")]);
        assert_eq!(d.lines[0].words[0].at_ms, 0);
        assert_eq!(parse("[offset:-500]\n[00:10.00]x").lines[0].at_ms, 10_500);
        assert_eq!(parse("[offset:99999999999999]\n[00:10.00]x").lines[0].at_ms, 10_000);
    }

    #[test]
    fn plain_words_are_kept_and_nothing_is_said_as_empty() {
        let d = parse("\u{feff}[ti:A title]\r\nfirst\r\n\r\nsecond\r\n");
        assert_eq!((d.synced(), d.plain.as_str()), (false, "first\n\nsecond"));
        for empty in ["", "   \n\n", "[ar:x]\n[ti:y]"] {
            assert!(parse(empty).is_empty(), "{empty:?}");
        }
    }

    #[test]
    fn shifting_moves_lines_and_words_and_cannot_wrap() {
        let d = parse("[00:01.00]<00:01.00>one\n[00:02.00]two");
        let later = d.shifted(1500);
        assert_eq!(at(&later), [(2500, "one"), (3500, "two")]);
        assert_eq!((later.lines[0].end_ms, later.lines[0].words[0].at_ms), (Some(3500), 2500));
        assert_eq!(at(&d.shifted(i64::MIN)), [(0, "one"), (0, "two")]);
        assert!(d.shifted(i64::MAX).lines.iter().all(|l| l.at_ms == MAX_TIME_MS));
    }

    #[test]
    fn what_is_written_reads_back_the_same() {
        let d =
            parse("[00:01.00]<00:01.00>a <00:01.45>bell\n[00:02.123]and \u{e9}t\u{e9}\n[100:00.00]late\n[00:03.00]");
        assert_eq!(parse(&format(&d)), d);
        let plain = parse("one\ntwo");
        assert_eq!(parse(&format(&plain)), plain);
    }

    #[test]
    fn lines_words_and_text_are_limited() {
        let many = "[00:01]x\n".repeat(MAX_LINES * 2);
        assert_eq!(parse(&many).lines.len(), MAX_LINES);
        assert_eq!(parse(&"plain\n".repeat(MAX_LINES * 2)).plain.lines().count(), MAX_LINES);
        // Many moments for many words can't multiply past the limits.
        let line = format!("{}{}", "[00:01]".repeat(2000), "<00:01>w ".repeat(2000));
        let d = parse(&line);
        assert!(d.lines.len() <= MAX_STAMPS_PER_LINE);
        assert!(d.lines.iter().map(|l| l.words.len()).sum::<usize>() <= MAX_TIMED_WORDS);
        // Cut at the size limit, in the middle of a character.
        let big = "\u{e9}".repeat(MAX_BYTES);
        assert!(parse(&big).plain.len() <= MAX_BYTES);
    }

    #[test]
    fn hostile_shapes_read_without_trouble() {
        for s in ["[", "[00:", "[00:00", "<00:01>", "[00:01]<", "[999:99.999]x", "[1:2]\u{1f600}<1:2>", "v1:", "F:"] {
            let _ = parse(s);
        }
    }
}
