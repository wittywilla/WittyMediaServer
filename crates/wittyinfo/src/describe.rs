// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a file holds, in words.

use std::collections::BTreeMap;
use std::fmt::Write;

use serde_json::Value;
use witty_format::edit::PICTURE_ROLES;
use witty_format::{Package, VERSION, info, time};

/// The description `wittyinfo show` prints.
pub fn describe(x: &Package) -> String {
    let mut out = String::new();
    // Writing to a string can't fail.
    let _ = write_to(x, &mut out);
    // What a file says is shown as text: nothing in it may drive the terminal.
    out.chars().filter(|&c| c == '\n' || !(c.is_control() && c != '\t')).collect()
}

fn write_to(x: &Package, w: &mut String) -> std::fmt::Result {
    let doc = &x.doc;
    let version = doc.manifest.get("version").and_then(Value::as_u64).unwrap_or(0);
    write!(w, "Format: {}, version {version}", doc.format.extension)?;
    if doc.newer() {
        write!(w, " (newer than this program's {VERSION}: what it doesn't know is kept as it is)")?;
    }
    writeln!(w)?;
    match doc.scope() {
        "show" => writeln!(w, "Defaults for every episode of a show")?,
        "season" => {
            let n = doc.manifest.get("season").and_then(Value::as_u64).unwrap_or(0);
            writeln!(w, "Defaults for every episode of season {n}")?;
        }
        "item" => writeln!(w, "For one video")?,
        "song" => writeln!(w, "For one song")?,
        "album" => writeln!(w, "For every song of an album")?,
        other => writeln!(w, "For: {other}")?,
    }
    if let Some(made) = witty_format::fit::base_cut(doc).and_then(|c| c.get("duration")).and_then(time::seconds) {
        writeln!(w, "Made for: {} long", time::clock(made))?;
    }
    for (_, cut) in doc.entries("/cuts").iter().skip(1) {
        let name = ["label", "kind", "id"].iter().find_map(|k| cut.get(*k).and_then(Value::as_str)).unwrap_or("?");
        let long = cut.get("duration").and_then(time::seconds).unwrap_or_default();
        writeln!(w, "Also for: {name}, {} long", time::clock(long))?;
    }
    for maker in doc.entries("/record/makers") {
        if let Some(name) = maker.1.get("name").and_then(Value::as_str) {
            writeln!(w, "By: {name}")?;
        }
    }
    let segments = info::segments(doc);
    if !segments.is_empty() {
        writeln!(w, "\nSegments")?;
        for s in segments {
            let action = match s.action {
                info::Action::Button => "button",
                info::Action::Auto => "auto",
                info::Action::Mark => "mark",
            };
            writeln!(
                w,
                "  {:<11} {:>9} – {:<9} {action:<6} {}",
                s.kind,
                time::clock(s.start),
                s.end.map_or_else(|| "the end".into(), time::clock),
                s.label.unwrap_or_default()
            )?;
        }
    }
    let absent = info::absent(doc);
    if !absent.is_empty() {
        writeln!(w, "Has no: {}", absent.join(", "))?;
    }
    let chapters = info::chapters(doc);
    if !chapters.is_empty() {
        writeln!(w, "\nChapters")?;
        for c in chapters {
            writeln!(w, "  {:>9}  {}", time::clock(c.start), c.title)?;
        }
    }
    let filters = info::filters(doc);
    if !filters.is_empty() {
        writeln!(w, "\nContent filters: {}", filters.len())?;
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for f in filters {
            *count.entry(f.category).or_default() += 1;
        }
        for (k, n) in count {
            writeln!(w, "  {k}: {n}")?;
        }
    }
    let details = info::details(doc);
    if let Some(title) = details.title {
        writeln!(w, "\nTitle: {title}")?;
    }
    if PICTURE_ROLES.iter().any(|r| !x.pictures_of(r).is_empty()) {
        writeln!(w, "\nPictures")?;
        for role in PICTURE_ROLES {
            for (i, name) in x.pictures_of(role).iter().enumerate() {
                let label = if i == 0 { role } else { "" };
                writeln!(w, "  {label:<9} {name} ({} KB)", x.files.get(name).map_or(0, Vec::len) / 1024)?;
            }
        }
    }
    let subtitles = info::subtitles(doc).len();
    if subtitles > 0 {
        writeln!(w, "\nSubtitles: {subtitles}")?;
    }
    if let Some(notes) = doc.get("/notes").and_then(Value::as_str) {
        writeln!(w, "\nNotes: {notes}")?;
    }
    Ok(())
}
