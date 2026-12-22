// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a file holds, in words.

use std::collections::BTreeMap;
use std::fmt::Write;

use serde_json::{Map, Value};

use crate::info::Info;
use crate::{ROLES, VERSION, time};

fn text<'a>(o: &'a Map<String, Value>, key: &str) -> &'a str {
    o.get(key).and_then(Value::as_str).unwrap_or("")
}

fn clock(o: &Map<String, Value>, key: &str) -> Option<String> {
    o.get(key).and_then(time::seconds).map(time::clock)
}

fn or_dash(s: &str) -> &str {
    if s.is_empty() { "–" } else { s }
}

/// The description `wittyinfo show` prints.
pub fn describe(x: &Info) -> String {
    let mut out = String::new();
    // Writing to a string can't fail.
    let _ = write_to(x, &mut out);
    // What a file says is shown as text: nothing in it may drive the terminal.
    out.chars().filter(|&c| c == '\n' || !(c.is_control() && c != '\t')).collect()
}

fn write_to(x: &Info, w: &mut String) -> std::fmt::Result {
    write!(w, "Format: .{}, version {}", x.text("format"), x.version())?;
    if x.version() > VERSION {
        write!(w, " (newer than this program's {VERSION}: what it doesn't know is kept as it is)")?;
    }
    writeln!(w)?;
    match x.scope() {
        "show" => writeln!(w, "Defaults for every episode of a show")?,
        "season" => {
            let n = x.manifest.get("season").and_then(Value::as_u64).unwrap_or(0);
            writeln!(w, "Defaults for every episode of season {n}")?;
        }
        "song" => writeln!(w, "For one song")?,
        "album" => writeln!(w, "For every song of an album")?,
        "artist" => writeln!(w, "For an artist")?,
        _ => writeln!(w, "For one video")?,
    }
    if let Some(id) = x.object("identity") {
        write!(
            w,
            "Made for: {}, {} long",
            or_dash(text(id, "fileName")),
            clock(id, "durationSec").unwrap_or_default()
        )?;
        if !text(id, "edition").is_empty() {
            write!(w, " ({})", text(id, "edition"))?;
        }
        writeln!(w)?;
    }
    if let Some(a) = x.object("authorship") {
        write!(w, "By: {}, {}", or_dash(text(a, "author")), or_dash(text(a, "updated")))?;
        if let Some(t) = a.get("tool").and_then(Value::as_object) {
            write!(w, ", with {} {}", text(t, "name"), text(t, "version"))?;
        }
        writeln!(w)?;
    }
    let segments = x.list("segments");
    if !segments.is_empty() {
        writeln!(w, "\nSegments")?;
        for s in segments {
            let kind = text(s, "type");
            let action = match text(s, "action") {
                "" if kind == "postcredits" => "mark",
                "" => "button",
                a => a,
            };
            writeln!(
                w,
                "  {kind:<11} {:>9} – {:<9} {action:<6} {}",
                clock(s, "start").unwrap_or_default(),
                clock(s, "end").unwrap_or_else(|| "the end".into()),
                text(s, "label")
            )?;
        }
    }
    let absent: Vec<&str> =
        x.manifest.get("absent").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
    if !absent.is_empty() {
        writeln!(w, "Has no: {}", absent.join(", "))?;
    }
    let scenes = x.list("scenes");
    if !scenes.is_empty() {
        writeln!(w, "\nScenes")?;
        for s in scenes {
            writeln!(w, "  {:>9}  {}", clock(s, "start").unwrap_or_default(), text(s, "title"))?;
        }
    }
    let filters = x.list("filters");
    if !filters.is_empty() {
        writeln!(w, "\nContent filters: {}", filters.len())?;
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for f in filters {
            *count.entry(text(f, "category")).or_default() += 1;
        }
        for (k, n) in count {
            writeln!(w, "  {k}: {n}")?;
        }
    }
    if let Some(m) = x.object("metadata")
        && !text(m, "title").is_empty()
    {
        writeln!(w, "\nTitle: {}", text(m, "title"))?;
    }
    if let Some(a) = x.object("audio") {
        let artists: Vec<&str> =
            a.get("artists").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
        writeln!(w, "\nMusic")?;
        if !artists.is_empty() {
            writeln!(w, "  Artists: {}", artists.join(", "))?;
        }
        if !text(a, "album").is_empty() {
            writeln!(w, "  Album: {}", text(a, "album"))?;
        }
        if let Some(lines) = a.get("lyrics").and_then(|l| l.get("lines")).and_then(Value::as_array) {
            writeln!(w, "  Lyric lines: {}", lines.len())?;
        }
    }
    if ROLES.iter().any(|r| !x.pictures(r).is_empty()) {
        writeln!(w, "\nPictures")?;
        let mut roles = ROLES;
        roles.sort_unstable();
        for role in roles {
            for (i, name) in x.pictures(role).iter().enumerate() {
                let label = if i == 0 { role } else { "" };
                writeln!(w, "  {label:<9} {name} ({} KB)", x.files.get(name).map_or(0, Vec::len) / 1024)?;
            }
        }
    }
    let subtitles = x.list("subtitles").len();
    if subtitles > 0 {
        writeln!(w, "\nSubtitles: {subtitles}")?;
    }
    if let Some(t) = x.object("translations") {
        writeln!(w, "\nTranslations: {}", t.keys().map(String::as_str).collect::<Vec<_>>().join(", "))?;
    }
    if !x.text("notes").is_empty() {
        writeln!(w, "\nNotes: {}", x.text("notes"))?;
    }
    Ok(())
}
