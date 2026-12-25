// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Edit decision lists in the MPlayer and Kodi form: `start end type`, one range a line.

use super::{Lost, add_segment, clean, decode, lose, map, raw, usable};
use crate::time;
use crate::{Error, Package};

/// The most lines read.
const MAX_RANGES: usize = 1000;

fn moment(s: &str) -> Option<f64> {
    if s.contains(':') { time::parse_clock(s) } else { s.parse().ok() }.and_then(usable)
}

/// A word naming a range.
fn word(s: &str) -> Option<&'static str> {
    Some(match s.trim().to_lowercase().as_str() {
        "intro" | "opening" | "op" => "intro",
        "recap" | "previously" => "recap",
        "credits" | "outro" | "ending" | "ed" | "end" => "credits",
        "commercial" | "commercials" | "ad" | "ads" | "advert" | "adverts" | "advertisement" | "break" | "cut" => {
            "commercial"
        }
        _ => return None,
    })
}

/// Reads a list: 0 (cut) and 3 (advert) become commercials, 1 (mute) a filter, 2 (scene) a chapter at its second time,
/// and words segments.
pub fn import(p: &mut Package, data: &[u8]) -> Result<Lost, Error> {
    p.batch(|p| read_into(p, data))
}

fn read_into(p: &mut Package, data: &[u8]) -> Result<Lost, Error> {
    let mut lost = Lost::new();
    let text = decode(data, &mut lost)?;
    let had_chapters = raw(p, "chapters").next().is_some();
    let mut read = 0;
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with("//") || line.starts_with(';') || line.starts_with('#') {
            // A line that starts with a frame number is one too.
            if line.strip_prefix('#').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())) {
                lose(&mut lost, "lines with frame numbers, without a known frame rate");
            }
            continue;
        }
        let f: Vec<&str> = line.split_whitespace().collect();
        let (Some(start), Some(end)) = (f.first().and_then(|s| moment(s)), f.get(1).and_then(|s| moment(s))) else {
            lose(&mut lost, "lines that can't be read");
            continue;
        };
        read += 1;
        if read > MAX_RANGES {
            lose(&mut lost, format!("lines after the first {MAX_RANGES}"));
            break;
        }
        let kind = f.get(2).map_or_else(|| "3".to_owned(), |t| t.to_lowercase());
        let label = f.get(3..).map_or_else(String::new, |r| r.join(" "));
        if kind == "2" {
            if had_chapters {
                lose(&mut lost, "scene marks, for the file has chapters");
                continue;
            }
            let n = raw(p, "chapters").count() + 1;
            let title = if label.is_empty() { format!("Scene {n}") } else { clean(&label, 200, &mut lost) };
            p.add(&["chapters"], map([("title", title.into()), ("start", time::number(end))]))?;
            continue;
        }
        if end <= start {
            lose(&mut lost, "ranges that end before they start");
        } else if kind == "1" {
            let (s, e) = (time::number(start), time::number(end));
            if raw(p, "filters").any(|f| f.get("start") == Some(&s) && f.get("end") == Some(&e)) {
                continue;
            }
            let mut entry = map([("start", s), ("end", e), ("category", "other".into()), ("action", "mute".into())]);
            if !label.is_empty() {
                entry.insert("label".into(), clean(&label, 200, &mut lost).into());
            }
            p.add(&["filters"], entry)?;
        } else {
            let named = word(&label);
            let numbered = matches!(kind.as_str(), "0" | "3").then_some("commercial");
            let Some(segment) = named.or(numbered).or_else(|| word(&kind)) else {
                lose(&mut lost, "lines of an unknown type");
                continue;
            };
            let note = match (kind.as_str(), segment) {
                ("0", "commercial") => "EDL type 0: a cut",
                ("3", "commercial") => "EDL type 3: an advert break",
                _ => "",
            };
            add_segment(p, segment, start, Some(end), &label, note, &mut lost)?;
        }
    }
    Ok(lost)
}
