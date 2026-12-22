// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Subtitle text to WebVTT, the form players show beside a video: SRT, SBV, timed lyrics (LRC), TTML and DFXP are
//! converted, VTT is given its header. Every input is limited, so a hostile file can't hang the server or make a huge
//! answer.

use std::fmt::Write as _;

use super::text::normalize_as;
use super::xml::{Token, tokenize};

/// The most of a subtitle file that is read. A film's subtitles are a few hundred kilobytes.
pub const MAX_INPUT: usize = 32 << 20;
/// The most cues one file gives.
pub const MAX_CUES: usize = 1 << 20;
/// How much WebVTT timed lyrics can come to. The words of any song are far less.
pub const MAX_LRC_OUTPUT: usize = 64 << 20;
/// The most tokens read of one TTML file.
const MAX_XML_TOKENS: usize = 8 << 20;

/// Why a file could not be converted.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SubtitleError {
    /// Over [`MAX_INPUT`].
    #[error("this subtitle file is too large")]
    TooLarge,
    /// A format [`reads_itself`] does not list.
    #[error("no converter for {0:?}")]
    UnknownFormat(String),
}

/// Says [`convert`] handles this format with no help.
pub fn reads_itself(format: &str) -> bool {
    matches!(format, "vtt" | "sbv" | "ttml" | "dfxp" | "lrc" | "srt")
}

/// Makes WebVTT from a format [`reads_itself`] says it can read.
pub fn convert(format: &str, bytes: &[u8]) -> Result<String, SubtitleError> {
    convert_as(format, bytes, None)
}

/// As [`convert`], reading bytes that are not UTF-8 and name no charset in the given one (see
/// [`super::text::charset_for_language`]).
pub fn convert_as(format: &str, bytes: &[u8], charset: Option<&str>) -> Result<String, SubtitleError> {
    if bytes.len() > MAX_INPUT {
        return Err(SubtitleError::TooLarge);
    }
    let text = normalize_as(bytes, charset);
    match format {
        "vtt" => Ok(if text.starts_with("WEBVTT") { text } else { format!("WEBVTT\n\n{text}") }),
        "srt" => Ok(from_srt(&text)),
        "sbv" => Ok(from_sbv(&text)),
        "lrc" => Ok(from_lrc(&text)),
        "ttml" | "dfxp" => Ok(from_ttml(&text)),
        other => Err(SubtitleError::UnknownFormat(other.to_owned())),
    }
}

// ---- small scanners standing in for regular expressions

/// Digits at `i`, between `min` and `max` of them; the index after them.
fn digits(b: &[u8], i: usize, min: usize, max: usize) -> Option<usize> {
    let n = b[i.min(b.len())..].iter().take(max).take_while(|c| c.is_ascii_digit()).count();
    (n >= min).then_some(i + n)
}

fn byte_is(b: &[u8], i: usize, c: u8) -> bool {
    b.get(i) == Some(&c)
}

/// `\d{1,3}:\d{1,2}:\d{1,2}[,.]\d{1,3}` at `i`: (hms text, ms text, end).
fn srt_stamp(b: &[u8], i: usize, hmax: usize) -> Option<(usize, usize, usize, usize)> {
    let h = digits(b, i, 1, hmax)?;
    if !byte_is(b, h, b':') {
        return None;
    }
    let m = digits(b, h + 1, 1, 2)?;
    if !byte_is(b, m, b':') {
        return None;
    }
    let s = digits(b, m + 1, 1, 2)?;
    if !(byte_is(b, s, b',') || byte_is(b, s, b'.')) {
        return None;
    }
    let ms = digits(b, s + 1, 1, 3)?;
    Some((i, s, s + 1, ms))
}

fn skip_ws(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

/// A timing line "a --> b" anywhere in `line`: the two (hms, ms) pairs.
fn srt_timing(line: &str) -> Option<[(&str, &str); 2]> {
    let b = line.as_bytes();
    for start in 0..b.len() {
        let Some((a0, a1, m0, m1)) = srt_stamp(b, start, 3) else { continue };
        let arrow = skip_ws(b, m1);
        if !b[arrow.min(b.len())..].starts_with(b"-->") {
            continue;
        }
        let second = skip_ws(b, arrow + 3);
        if let Some((c0, c1, n0, n1)) = srt_stamp(b, second, 3) {
            return Some([(&line[a0..a1], &line[m0..m1]), (&line[c0..c1], &line[n0..n1])]);
        }
    }
    None
}

fn pad(t: &str) -> String {
    t.split(':').map(|p| if p.len() < 2 { format!("0{p}") } else { p.to_owned() }).collect::<Vec<_>>().join(":")
}

fn pad_ms(s: &str) -> String {
    format!("{s:0<3}")
}

/// Removes the tags WebVTT would not show as they are: font, span, div, p, a, br and `{\an8}` style overrides.
fn strip_srt_tags(line: &str) -> String {
    let b = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            let name_at = if byte_is(b, i + 1, b'/') { i + 2 } else { i + 1 };
            let name_len =
                b[name_at.min(b.len())..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count();
            let name = line[name_at.min(b.len())..name_at.min(b.len()) + name_len].to_ascii_lowercase();
            if matches!(name.as_str(), "font" | "span" | "div" | "p" | "a" | "br")
                && let Some(close) = line[name_at + name_len..].find('>')
            {
                i = name_at + name_len + close + 1;
                continue;
            }
        } else if b[i] == b'{'
            && byte_is(b, i + 1, b'\\')
            && let Some(close) = line[i..].find('}')
        {
            i += close + 1;
            continue;
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Keeps a line of a cue from being read as the end of it: "-->" in text would start a new cue.
fn cue_text(s: &str) -> String {
    s.trim_end_matches(' ').replace("-->", "-&gt;")
}

/// A line of text with no tags of its own, with what WebVTT would read as markup written out.
fn plain_cue(s: &str) -> String {
    cue_text(&s.replace('&', "&amp;").replace('<', "&lt;"))
}

const HEADER: &str = "WEBVTT\n\n";

fn from_srt(text: &str) -> String {
    let mut out = String::from(HEADER);
    let mut cues = 0;
    for block in text.split("\n\n") {
        let lines: Vec<&str> = block.trim().split('\n').collect();
        for (i, l) in lines.iter().enumerate() {
            let Some([(a, ams), (b, bms)]) = srt_timing(l) else { continue };
            if cues >= MAX_CUES {
                return out;
            }
            cues += 1;
            let _ = writeln!(out, "{}.{} --> {}.{}", pad(a), pad_ms(ams), pad(b), pad_ms(bms));
            for t in &lines[i + 1..] {
                out.push_str(&cue_text(&strip_srt_tags(t)));
                out.push('\n');
            }
            out.push('\n');
            break;
        }
    }
    out
}

/// `\d{1,2}:\d{1,2}:\d{1,2}\.\d{1,3}` whole string.
fn sbv_stamp(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let h = digits(b, 0, 1, 2)?;
    if !byte_is(b, h, b':') {
        return None;
    }
    let m = digits(b, h + 1, 1, 2)?;
    if !byte_is(b, m, b':') {
        return None;
    }
    let sec = digits(b, m + 1, 1, 2)?;
    if !byte_is(b, sec, b'.') {
        return None;
    }
    let ms = digits(b, sec + 1, 1, 3)?;
    (ms == b.len()).then(|| format!("{}.{}", pad(&s[..sec]), pad_ms(&s[sec + 1..])))
}

fn from_sbv(text: &str) -> String {
    let mut out = String::from(HEADER);
    let lines: Vec<&str> = text.split('\n').collect();
    let mut cues = 0;
    let mut i = 0;
    while i < lines.len() {
        let t = lines[i].trim();
        i += 1;
        let Some((a, b)) = t.split_once(',') else { continue };
        let (Some(a), Some(b)) = (sbv_stamp(a), sbv_stamp(b.trim_end())) else { continue };
        if cues >= MAX_CUES {
            break;
        }
        cues += 1;
        let _ = writeln!(out, "{a} --> {b}");
        while i < lines.len() && !lines[i].trim().is_empty() {
            out.push_str(&plain_cue(&lines[i].replace("[br]", "\n")));
            out.push('\n');
            i += 1;
        }
        out.push('\n');
    }
    out
}

struct LrcLine {
    at: f64,
    text: String,
}

/// `[mm:ss]`, `[mm:ss.xx]` or `[mm:ss:xx]` stamps in `line`: (start, end, seconds). At most `limit`.
fn lrc_stamps(line: &str, limit: usize) -> Vec<(usize, usize, f64)> {
    let b = line.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < b.len() && found.len() < limit {
        if b[i] == b'['
            && let Some(m) = digits(b, i + 1, 1, 3)
            && byte_is(b, m, b':')
            && let Some(s) = digits(b, m + 1, 1, 2)
        {
            let mut end = s;
            let mut frac = 0.0;
            if (byte_is(b, s, b'.') || byte_is(b, s, b':'))
                && let Some(f) = digits(b, s + 1, 1, 3)
            {
                let v: f64 = line[s + 1..f].parse().unwrap_or(0.0);
                frac = v / 10f64.powi((f - s - 1) as i32);
                end = f;
            }
            if byte_is(b, end, b']') {
                let min: f64 = line[i + 1..m].parse().unwrap_or(0.0);
                let sec: f64 = line[m + 1..s].parse().unwrap_or(0.0);
                found.push((i, end + 1, min * 60.0 + sec + frac));
                i = end + 1;
                continue;
            }
        }
        i += 1;
    }
    found
}

/// The word-by-word timing `<mm:ss.xx>` some lyrics carry inside a line, taken out.
fn strip_lrc_words(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<'
            && let Some(m) = digits(b, i + 1, 1, 3)
            && byte_is(b, m, b':')
            && let Some(sec) = digits(b, m + 1, 1, 2)
        {
            let mut end = sec;
            if (byte_is(b, sec, b'.') || byte_is(b, sec, b':'))
                && let Some(f) = digits(b, sec + 1, 1, 3)
            {
                end = f;
            }
            if byte_is(b, end, b'>') {
                i = end + 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn from_lrc(text: &str) -> String {
    let mut cues: Vec<LrcLine> = Vec::new();
    let mut offset = 0.0;
    for raw in text.split('\n') {
        let line = raw.trim();
        if line.len() >= 8 && line.is_char_boundary(8) && line[..8].eq_ignore_ascii_case("[offset:") {
            let v = line[8..].trim().trim_end_matches(']');
            if let Ok(ms) = v.trim().parse::<f64>()
                && ms.abs() < 1e7
            {
                offset = ms / 1000.0;
            }
            continue;
        }
        let stamps = lrc_stamps(line, 64);
        if stamps.is_empty() || cues.len() >= MAX_CUES {
            continue;
        }
        // The line with every stamp (not just the first 64) taken out.
        let mut bare = String::with_capacity(line.len());
        let mut last = 0;
        for (s, e, _) in lrc_stamps(line, usize::MAX) {
            bare.push_str(&line[last..s]);
            last = e;
        }
        bare.push_str(&line[last..]);
        let body = strip_lrc_words(&bare).trim().to_owned();
        for (_, _, at) in stamps {
            if cues.len() >= MAX_CUES {
                break;
            }
            cues.push(LrcLine { at, text: body.clone() });
        }
    }
    cues.sort_by(|a, b| a.at.total_cmp(&b.at));
    let mut out = String::from(HEADER);
    for (i, c) in cues.iter().enumerate() {
        if c.text.is_empty() {
            continue;
        }
        if out.len() > MAX_LRC_OUTPUT {
            break; // one line can have many stamps, each saying all of it again
        }
        let end = cues.get(i + 1).map_or(c.at + 6.0, |n| n.at);
        let _ = write!(
            out,
            "{} --> {}\n{}\n\n",
            clock((c.at - offset).max(0.0)),
            clock((end - offset).max(0.0)),
            plain_cue(&c.text)
        );
    }
    out
}

/// `hh:mm:ss.mmm`.
fn clock(sec: f64) -> String {
    let ms = if sec.is_finite() { (sec * 1000.0).round() as i64 } else { 0 };
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

fn from_ttml(text: &str) -> String {
    let mut out = String::from(HEADER);
    let (mut frame_rate, mut tick_rate) = (30.0f64, 10_000_000.0f64);
    let mut in_p = 0usize;
    let mut cue = String::new();
    let (mut begin, mut end, mut have) = (0.0, 0.0, false);
    let mut cues = 0;
    for tok in tokenize(text, MAX_XML_TOKENS) {
        match tok {
            Token::Start { name, attrs } => match name.as_str() {
                "tt" => {
                    for (k, v) in &attrs {
                        match k.as_str() {
                            "frameRate" => {
                                if let Ok(f) = v.trim().parse::<f64>()
                                    && f > 0.0
                                    && f < 1000.0
                                {
                                    frame_rate = f;
                                }
                            }
                            "tickRate" => {
                                if let Ok(f) = v.trim().parse::<f64>()
                                    && f > 0.0
                                    && f.is_finite()
                                {
                                    tick_rate = f;
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "p" => {
                    in_p += 1;
                    if in_p == 1 {
                        cue.clear();
                        let get = |n: &str| attrs.iter().find(|(k, _)| k == n).map(|(_, v)| v.as_str()).unwrap_or("");
                        let b = ttml_time(get("begin"), frame_rate, tick_rate);
                        let mut e = ttml_time(get("end"), frame_rate, tick_rate);
                        if e.is_none()
                            && !get("dur").is_empty()
                            && let (Some(bv), Some(dv)) = (b, ttml_time(get("dur"), frame_rate, tick_rate))
                        {
                            e = Some(bv + dv);
                        }
                        have = b.is_some() && e.is_some();
                        begin = b.unwrap_or(0.0);
                        end = e.unwrap_or(0.0);
                    }
                }
                "br" if in_p > 0 => cue.push('\n'),
                _ => {}
            },
            Token::End { name } => {
                if name == "p" && in_p > 0 {
                    in_p -= 1;
                    if in_p == 0 && have && !cue.trim().is_empty() && cues < MAX_CUES {
                        cues += 1;
                        let _ = writeln!(out, "{} --> {}", clock(begin), clock(end));
                        for l in cue.trim().split('\n') {
                            out.push_str(&plain_cue(l.trim()));
                            out.push('\n');
                        }
                        out.push('\n');
                    }
                }
            }
            Token::Text(t) => {
                if in_p > 0 && cue.len() < 1 << 16 {
                    // Runs of white space are one space; the cue's ends are trimmed later.
                    let mut space = cue.ends_with(' ');
                    for ch in t.chars() {
                        if ch.is_whitespace() {
                            if !space {
                                cue.push(' ');
                            }
                            space = true;
                        } else {
                            cue.push(ch);
                            space = false;
                        }
                    }
                }
            }
        }
    }
    out
}

/// A TTML time: clock time (`h:m:s`, `h:m:s.fraction`, `h:m:s:frames`) or an offset (`1.5s`, `4000ms`, `2m`, `1h`,
/// `12f` frames, `100t` ticks).
fn ttml_time(s: &str, frame_rate: f64, tick_rate: f64) -> Option<f64> {
    let s = s.trim();
    let parts: Vec<&str> = s.split(':').collect();
    let all_digits =
        |p: &str, lo: usize, hi: usize| (lo..=hi).contains(&p.len()) && p.bytes().all(|c| c.is_ascii_digit());
    if (parts.len() == 3 || parts.len() == 4) && all_digits(parts[0], 1, 3) && all_digits(parts[1], 1, 2) {
        let (sec, frac) = match parts[2].split_once(['.', ',']) {
            Some((a, f)) if all_digits(f, 1, 9) => (a, Some(f)),
            Some(_) => return None,
            None => (parts[2], None),
        };
        if !all_digits(sec, 1, 2) {
            return None;
        }
        let mut v =
            parts[0].parse::<f64>().ok()? * 3600.0 + parts[1].parse::<f64>().ok()? * 60.0 + sec.parse::<f64>().ok()?;
        if let Some(f) = frac {
            v += format!("0.{f}").parse::<f64>().ok()?;
        }
        if parts.len() == 4 {
            if !all_digits(parts[3], 1, 3) {
                return None;
            }
            v += parts[3].parse::<f64>().ok()? / frame_rate;
        }
        return Some(v);
    }
    let split = s.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let (num, unit) = s.split_at(split);
    let well_formed = !num.is_empty() && !num.starts_with('.') && !num.ends_with('.') && num.matches('.').count() <= 1;
    if !well_formed {
        return None;
    }
    let v: f64 = num.parse().ok()?;
    Some(match unit {
        "h" => v * 3600.0,
        "m" => v * 60.0,
        "s" => v,
        "ms" => v / 1000.0,
        "f" => v / frame_rate,
        "t" => v / tick_rate,
        _ => return None,
    })
}

/// `[hh:]mm:ss.mmm` at the start of `s`: seconds and the length used.
fn vtt_stamp(s: &str) -> Option<(f64, usize)> {
    let b = s.as_bytes();
    let tail = |i: usize| -> Option<(usize, f64)> {
        // mm:ss.mmm at i
        if b.len() >= i + 9
            && b[i..i + 2].iter().all(u8::is_ascii_digit)
            && b[i + 2] == b':'
            && b[i + 3..i + 5].iter().all(u8::is_ascii_digit)
            && b[i + 5] == b'.'
            && b[i + 6..i + 9].iter().all(u8::is_ascii_digit)
        {
            let m: f64 = s[i..i + 2].parse().ok()?;
            let sec: f64 = s[i + 3..i + 9].parse().ok()?;
            Some((i + 9, m * 60.0 + sec))
        } else {
            None
        }
    };
    if let Some(h) = digits(b, 0, 1, 3)
        && byte_is(b, h, b':')
        && let Some((end, rest)) = tail(h + 1)
    {
        return Some((s[..h].parse::<f64>().ok()? * 3600.0 + rest, end));
    }
    tail(0).map(|(end, v)| (v, end))
}

/// A cue timing line "start --> end settings": the two times, where the settings begin.
fn vtt_timing(line: &str) -> Option<(f64, f64, usize)> {
    let (a, alen) = vtt_stamp(line)?;
    let rest = line[alen..].strip_prefix(" --> ")?;
    let (b, blen) = vtt_stamp(rest)?;
    Some((a, b, alen + 5 + blen))
}

/// Moves every cue earlier by this many seconds, for a player whose clock starts that far into the film. Cues that have
/// ended by then go; one that spans the start begins at zero. Notes and style blocks after the header are dropped.
pub fn shift(vtt: &str, by: f64) -> String {
    if by <= 0.0 || by.is_nan() {
        return vtt.to_owned();
    }
    let text = vtt.replace("\r\n", "\n");
    let mut out = String::with_capacity(text.len());
    for (i, block) in text.split("\n\n").enumerate() {
        let mut offset = 0;
        let mut found = None;
        for line in block.split('\n') {
            if let Some(t) = vtt_timing(line) {
                found = Some((offset, line.len(), t));
                break;
            }
            offset += line.len() + 1;
        }
        let Some((at, len, (start, end, settings_at))) = found else {
            if i == 0 {
                out.push_str(block);
                out.push_str("\n\n");
            }
            continue;
        };
        if end <= by {
            continue;
        }
        out.push_str(&block[..at]);
        let line = &block[at..at + len];
        let _ = write!(out, "{} --> {}{}", clock((start - by).max(0.0)), clock(end - by), &line[settings_at..]);
        out.push_str(&block[at + len..]);
        out.push_str("\n\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn check(format: &str, input: &str, want: &[&str]) {
        let got = convert(format, input.as_bytes()).expect("converts");
        for w in want {
            assert!(got.contains(w), "{format}: no {w:?} in:\n{got}");
        }
    }

    #[test]
    fn convert_formats() {
        check(
            "srt",
            "1\n00:00:01,500 --> 00:00:02,000\nHi <i>there</i> <font color=\"red\">red</font>\nSecond line\n\n2\n0:0:3,5 --> 0:0:4,0\nNext\n",
            &[
                "WEBVTT",
                "00:00:01.500 --> 00:00:02.000",
                "Hi <i>there</i> red",
                "Second line",
                "00:00:03.500 --> 00:00:04.000",
                "Next",
            ],
        );
        check("srt", "\u{FEFF}1\r\n00:00:01,000 --> 00:00:02,000\r\nCaf\u{E9}\r\n", &["Café"]);
        check("srt", "1\n00:00:01,000 --> 00:00:02,000\nnot --> a cue\n", &["not -&gt; a cue"]);
        check("srt", "1\n00:00:01,000 --> 00:00:02,000\n{\\an8}Up<br/>there\n", &["Upthere"]);
        check(
            "sbv",
            "0:00:01.000,0:00:02.500\nHello\nthere\n\n0:00:03.000,0:00:04.000\nAgain[br]and\n",
            &["00:00:01.000 --> 00:00:02.500", "Hello", "there", "00:00:03.000 --> 00:00:04.000", "Again\nand"],
        );
        check(
            "lrc",
            "[ti:Song]\n[offset:500]\n[00:01.00]One\n[00:03.50][00:10.00]Two\n[00:05.00]\n[00:12.00]<00:12.00>Word <00:13.00>by word\n",
            &["00:00:00.500 --> 00:00:03.000", "One", "Two", "00:00:09.500 --> 00:00:11.500", "Word by word"],
        );
        check(
            "ttml",
            r#"<?xml version="1.0"?><tt xmlns="http://www.w3.org/ns/ttml" xmlns:ttp="p" ttp:frameRate="25"><body><div><p begin="00:00:01.000" end="00:00:02:12">Hello<br/>there</p><p begin="3s" dur="1.5s"><span>Next</span> one</p><p begin="4000ms" end="5s">Ms</p></div></body></tt>"#,
            &[
                "00:00:01.000 --> 00:00:02.480",
                "Hello\nthere",
                "00:00:03.000 --> 00:00:04.500",
                "Next one",
                "00:00:04.000 --> 00:00:05.000",
            ],
        );
        check(
            "dfxp",
            r#"<tt xmlns="http://www.w3.org/2006/04/ttaf1" ><body><div><p begin="00:00:01.00" end="00:00:02.00">A &amp; B</p></div></body></tt>"#,
            &["A &amp; B"],
        );
        check(
            "ttml",
            r#"<tt tickRate="1000"><body><p begin="1000t" end="2500t">Ticks</p><p begin="25f" end="50f">Frames</p></body></tt>"#,
            &["00:00:01.000 --> 00:00:02.500", "00:00:00.833 --> 00:00:01.667"],
        );
        check("vtt", "WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n", &["WEBVTT", "Hi"]);
        check("vtt", "00:01.000 --> 00:02.000\nNo header\n", &["WEBVTT", "No header"]);
        check("srt", "1\n00:00:01,000 --> 00:00:02,000\ncaf\u{E9}\n", &["café"]);
        assert_eq!(convert("nonsense", b"x"), Err(SubtitleError::UnknownFormat("nonsense".into())));
        assert!(reads_itself("srt") && !reads_itself("ass"));
    }

    #[test]
    fn hour_and_minute_offsets_and_the_last_lyric() {
        check("ttml", r#"<tt><body><p begin="1m" end="1h">Long</p></body></tt>"#, &["00:01:00.000 --> 01:00:00.000"]);
        check("lrc", "[00:20.00]Last\n", &["00:00:20.000 --> 00:00:26.000"]);
        assert!(["vtt", "sbv", "ttml", "dfxp", "lrc", "srt"].into_iter().all(reads_itself));
        assert!(!["ass", "ssa", "sub", "smi"].into_iter().any(reads_itself));
    }

    #[test]
    fn legacy_bytes_are_decoded() {
        let got = convert("srt", b"1\n00:00:01,000 --> 00:00:02,000\nCaf\xE9\n").expect("converts");
        assert!(got.contains("Café"));
        let mut utf16 = vec![0xFF, 0xFE];
        for u in "1\n00:00:01,000 --> 00:00:02,000\nHi\n".encode_utf16() {
            utf16.extend(u.to_le_bytes());
        }
        assert!(convert("srt", &utf16).expect("converts").contains("00:00:01.000 --> 00:00:02.000"));
    }

    #[test]
    fn legacy_codepages_are_decoded_with_a_hint() {
        // Windows-1250: a Czech line.
        let cz = convert_as(
            "srt",
            b"1\n00:00:01,000 --> 00:00:02,000\nP\xF8\xED\x9Aern\xE1 \x9Eelva\n",
            Some("windows-1250"),
        )
        .expect("converts");
        assert!(cz.contains("Příšerná želva"), "{cz}");
        // Shift_JIS.
        let ja = convert_as(
            "srt",
            b"1\n00:00:01,000 --> 00:00:02,000\n\x82\xB1\x82\xF1\x82\xC9\x82\xBF\x82\xCD\n",
            Some("shift_jis"),
        )
        .expect("converts");
        assert!(ja.contains("こんにちは"), "{ja}");
        // A TTML file that declares its own charset needs no hint.
        let mut x = b"<?xml version=\"1.0\" encoding=\"Shift_JIS\"?><tt><body><p begin=\"1s\" end=\"2s\">".to_vec();
        x.extend(b"\x82\xB1\x82\xF1");
        x.extend(b"</p></body></tt>");
        assert!(convert("ttml", &x).expect("converts").contains("こん"));
    }

    #[test]
    fn shift_moves_cues() {
        let input = "WEBVTT\n\n00:00:05.000 --> 00:00:06.000\nGone\n\n00:00:09.000 --> 00:00:11.000 align:left\nSpans\n\n00:00:20.000 --> 00:00:21.000\nLater\n";
        let got = shift(input, 10.0);
        assert!(!got.contains("Gone"), "{got}");
        for w in
            ["WEBVTT", "00:00:00.000 --> 00:00:01.000 align:left", "Spans", "00:00:10.000 --> 00:00:11.000", "Later"]
        {
            assert!(got.contains(w), "no {w:?} in:\n{got}");
        }
        assert_eq!(shift(input, 0.0), input);
    }

    #[test]
    fn lyrics_in_reverse_cannot_tie_up_the_server() {
        let mut b = String::new();
        for i in (1..=200_000).rev() {
            let _ = writeln!(b, "[{}:{:02}.00]x", i / 60 % 999, i % 60);
        }
        let start = Instant::now();
        let out = convert("lrc", b.as_bytes()).expect("converts");
        assert!(start.elapsed().as_secs() < 20, "took {:?}", start.elapsed());
        assert!(out.contains("-->"));
    }

    #[test]
    fn lyrics_cannot_make_a_huge_answer() {
        let input = format!("{}{}", "[00:01.00]".repeat(64), "word ".repeat(4 << 20));
        let out = convert("lrc", input.as_bytes()).expect("converts");
        assert!(out.len() < 96 << 20, "{} MB", out.len() >> 20);
    }

    #[test]
    fn too_large_is_refused() {
        assert_eq!(convert("srt", &vec![b'a'; MAX_INPUT + 1]), Err(SubtitleError::TooLarge));
    }

    #[test]
    fn junk_never_panics() {
        let samples = [
            "",
            "[",
            "[99:99.99][",
            "<p begin=",
            "0:00:01.000,",
            "-->",
            "1\n00:00:01,000 --> ",
            "<tt><p begin=\"1s\" end=\"2s\">x",
        ];
        for f in ["srt", "sbv", "lrc", "ttml", "vtt"] {
            for s in samples {
                let out = convert(f, s.as_bytes()).expect("converts");
                let _ = shift(&out, 1.5);
            }
        }
    }
}
