// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Scanning photos: the files and how they pair up (LIB-095, LIB-152). A RAW and the
//! JPEG beside it are one item with a second file, and so are a live photo's clip and its picture. What the
//! camera noted in them is read by `photo_facts`; dates from names are the photo module's.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::json;
use wms_scan::names::kinds::FileClass;
use wms_scan::walk::WalkItem;

use super::index::{Cand, Job};
use super::job::{R, Runner};
use super::store::Draft;

/// Camera RAW files.
const RAW: &[&str] = &[
    "dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "orf", "raf", "rw2", "pef", "raw", "rwl", "3fr",
    "erf", "mef", "mos", "mrw", "kdc", "dcr", "x3f", "srw", "iiq",
];

fn ext(c: &Cand) -> String {
    c.name().rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// What a file is to its stem's group.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    Picture,
    Raw,
    Clip,
}

fn part_of(c: &Cand) -> Part {
    let e = ext(c);
    if RAW.contains(&e.as_str()) {
        Part::Raw
    } else if c.class == FileClass::Video {
        Part::Clip
    } else {
        Part::Picture
    }
}

/// One folder of photos.
pub(crate) async fn group(r: &mut Runner, dir: &Path, items: Vec<WalkItem>) -> R<()> {
    let _ = dir;
    let cands = Box::pin(r.candidates(items)).await?;
    let mut by_stem: BTreeMap<String, Vec<Cand>> = BTreeMap::new();
    for c in cands {
        if c.name().starts_with('.') {
            continue;
        }
        let stem = c.path.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        by_stem.entry(stem).or_default().push(c);
    }
    let all: Vec<Cand> = by_stem.values().flatten().cloned().collect();
    let known = Box::pin(r.known(&all)).await?;
    let mut same = Vec::new();
    let mut jobs = Vec::new();
    r.done += all.len() as u64;
    for (_, mut files) in by_stem {
        files.sort_by_key(|c| (part_of(c) != Part::Picture, part_of(c) != Part::Raw, c.name()));
        // The picture first, then its RAW, then its clip; each kind pairs with at most one other file.
        let mut unit: Vec<Cand> = Vec::new();
        let mut seen = Vec::new();
        for c in files {
            let p = part_of(&c);
            if seen.contains(&p) {
                // A second picture of the same stem is its own item.
                jobs.push((vec![c], None));
                continue;
            }
            seen.push(p);
            unit.push(c);
        }
        let pair = if unit.len() > 1 {
            Some(if unit.iter().any(|c| part_of(c) == Part::Raw) { "raw" } else { "motion" })
        } else {
            None
        };
        jobs.push((unit, pair));
    }
    let mut todo = Vec::new();
    for (unit, pair) in jobs {
        let unchanged = unit
            .iter()
            .all(|c| known.get(&c.key()).is_some_and(|k| super::store::unchanged(k, c.size, c.mtime_ns, &r.run)));
        if unchanged {
            same.extend(unit.iter().map(Cand::key));
            continue;
        }
        let first = &unit[0];
        let title = first.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let kind = if part_of(first) == Part::Clip { "video" } else { "photo" };
        let mut d = Draft::new(kind, first.key(), title);
        d.describe = true;
        d.files = unit.iter().map(|c| c.file_row(None)).collect();
        d.extra.insert("pair".into(), pair.map_or(serde_json::Value::Null, |p| json!(p)));
        let roles: Vec<&str> = unit
            .iter()
            .map(|c| match part_of(c) {
                Part::Picture => "picture",
                Part::Raw => "raw",
                Part::Clip => "clip",
            })
            .collect();
        d.extra.insert("parts".into(), json!(roles));
        todo.push(Job::of(d));
    }
    Box::pin(r.commit(todo, same)).await?;
    Box::pin(super::photo_facts::read_new(r, all.iter().map(Cand::key).collect())).await
}
