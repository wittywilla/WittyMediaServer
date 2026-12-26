// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A copy to give to others, and what a person is told is in it (docs/formats/container-2.md, part 4).

use std::collections::HashSet;

use serde_json::{Map, Value};

use crate::archive::{Kind, kind_of};
use crate::file::strings;
use crate::{Document, Error, MANIFEST, Package, picture, record};

/// What goes along although it is left out unless someone says so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Along {
    /// Pictures, clips, subtitles, lyrics and texts without a free licence: they may belong to someone else.
    pub unlicensed: bool,
    /// The file's own `notes`.
    pub notes: bool,
    /// The names of the people who made it.
    pub names: bool,
}

/// The lists whose entries usually belong to someone else, and what one of them is called, and many.
const THEIRS: [(&str, &str, &str); 7] = [
    ("/pictures", "picture", "pictures"),
    ("/clips", "clip", "clips"),
    ("/subtitles", "subtitle file", "subtitle files"),
    ("/lyrics", "text of a song", "texts of a song"),
    ("/texts", "text", "texts"),
    ("/commentaries", "commentary", "commentaries"),
    ("/access/scripts", "description script", "description scripts"),
];

/// Lists of marks and facts, counted together.
const MARKS: [&str; 10] =
    ["segments", "chapters", "filters", "safety", "appearances", "trivia", "skips", "narration", "cheats", "patches"];

/// Whether a licence lets anyone pass a thing on, by its SPDX id. One that isn't known counts as none.
fn free(license: &str) -> bool {
    let l = license.trim().to_ascii_uppercase();
    let creative = l.strip_prefix("CC-BY-").is_some_and(|rest| {
        // Also with "no commercial use" or "no changes": passing it on as it is stays allowed.
        rest.trim_start_matches(|c: char| c.is_ascii_uppercase() || c == '-').starts_with(|c: char| c.is_ascii_digit())
    });
    creative || matches!(l.as_str(), "CC0-1.0" | "PDDL-1.0" | "CC-PDDC" | "PUBLIC DOMAIN" | "0BSD" | "MIT" | "OFL-1.1")
}

impl Package {
    /// A copy to give to others: without tools' own data, and without what `along` doesn't let through. Notes that a
    /// camera left in pictures are taken out too. The file itself stays as it is.
    pub fn to_share(&self, along: Along) -> Result<Package, Error> {
        let mut out = Package::new(self.doc.format);
        let mut m = self.doc.manifest.clone();
        m.shift_remove("extensions");
        if !along.notes {
            m.shift_remove("notes");
        }
        let mut gone = HashSet::new();
        if !along.unlicensed {
            for (list, ..) in THEIRS {
                let mut keys = list[1..].split('/');
                let first = keys.next().and_then(|k| m.get_mut(k));
                let Some(list) = keys.fold(first, |v, k| v?.get_mut(k)).and_then(Value::as_array_mut) else { continue };
                list.retain(|e| {
                    let goes = e.get("license").and_then(Value::as_str).is_some_and(free);
                    if !goes && let Some(id) = e.get("id").and_then(Value::as_str) {
                        gone.insert(id.to_owned());
                    }
                    goes
                });
            }
        }
        // Their words in other languages go with them.
        for t in m.get_mut("translations").and_then(Value::as_object_mut).into_iter().flat_map(Map::values_mut) {
            if let Some(entries) = t.get_mut("entries").and_then(Value::as_object_mut) {
                entries.retain(|id, _| !gone.contains(id));
            }
        }
        if let Some(record) = record::record_of(&mut m) {
            // It names a file nobody else has.
            record.shift_remove("basedOn");
            let makers = record.get_mut("makers").and_then(Value::as_array_mut).filter(|_| !along.names);
            for maker in makers.into_iter().flatten().filter_map(Value::as_object_mut) {
                if maker.get("kind").and_then(Value::as_str) != Some("program") {
                    maker.shift_remove("name");
                }
            }
        }
        let mut named = HashSet::new();
        m.values().for_each(|v| strings(v, &mut named));
        for (name, data) in &self.files {
            match kind_of(name) {
                Kind::Other | Kind::Signature | Kind::Manifest => {}
                _ if !named.contains(name.as_str()) => {}
                Kind::Image => {
                    let clean = picture::clean(data.clone()).map_err(|what| Error::one(name.clone(), what))?;
                    out.files.insert(name.clone(), clean);
                }
                _ => {
                    out.files.insert(name.clone(), data.clone());
                }
            }
        }
        // What was set aside before is set aside again; nothing new is wrong, for things were only taken out.
        out.doc.report = out.recheck(&m)?;
        out.doc.manifest = m;
        out.doc.members = std::iter::once(MANIFEST.to_owned()).chain(out.files.keys().cloned()).collect();
        Ok(out)
    }
}

/// The value at a JSON Pointer of the manifest, set aside or not: it goes out either way.
fn at<'a>(m: &'a Map<String, Value>, place: &str) -> Option<&'a Value> {
    let mut keys = place[1..].split('/');
    let first = keys.next().and_then(|k| m.get(k));
    keys.fold(first, |v, k| v?.get(k))
}

fn many(n: usize, one: &str, more: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {more}") }
}

/// Every plain name of a file beside the media that the manifest says.
fn besides(v: &Value) -> usize {
    match v {
        Value::Object(o) => o
            .iter()
            .map(|(k, v)| {
                usize::from(v.is_string() && ["beside", "vocals", "instrumental"].contains(&k.as_str())) + besides(v)
            })
            .sum(),
        Value::Array(a) => a.iter().map(besides).sum(),
        _ => 0,
    }
}

/// What is inside, in a sentence or two: what a person reads before giving a file away.
pub fn summary(doc: &Document) -> String {
    let count = |place: &str| at(&doc.manifest, place).and_then(Value::as_array).map_or(0, Vec::len);
    let mut parts = Vec::new();
    let marks: usize = MARKS.iter().map(|l| count(&format!("/{l}"))).sum();
    if marks > 0 {
        parts.push(many(marks, "mark", "marks"));
    }
    if doc.manifest.get("details").and_then(Value::as_object).is_some_and(|d| !d.is_empty()) {
        parts.push("details".to_owned());
    }
    for (list, one, more) in THEIRS {
        let n = count(list);
        if n > 0 {
            parts.push(many(n, one, more));
        }
    }
    let saves = count("/saves");
    if saves > 0 {
        parts.push(many(saves, "saved game", "saved games"));
    }
    let languages = doc.manifest.get("translations").and_then(Value::as_object).map_or(0, Map::len);
    if languages > 0 {
        parts.push(format!("words in {}", many(languages, "more language", "more languages")));
    }
    let makers: Vec<String> = doc
        .entries("/record/makers")
        .iter()
        .filter(|(_, o)| o.get("kind").and_then(Value::as_str) != Some("program"))
        .filter_map(|(_, o)| crate::info::text(o, "name"))
        .map(|n| format!("\"{n}\""))
        .collect();
    if !makers.is_empty() {
        parts.push(format!("made by {}", makers.join(" and ")));
    }
    let mut out = if parts.is_empty() { "Nothing but what it is for".to_owned() } else { parts.join(", ") };
    out[..1].make_ascii_uppercase();
    out.push('.');
    if doc.manifest.contains_key("notes") {
        out.push_str(" It has notes.");
    }
    let beside: usize = doc.manifest.iter().filter(|(k, _)| *k != "extensions").map(|(_, v)| besides(v)).sum();
    if beside > 0 {
        out.push_str(&format!(" It names {} beside it.", many(beside, "file", "files")));
    }
    out
}
