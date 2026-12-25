// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Chapters from a video's own list, FFmpeg metadata or Matroska XML.

use super::xml::{self, Element};
use super::{Lost, clean, decode, lose, map, raw, usable};
use crate::time;
use crate::{Error, Package};

/// The most chapters taken.
const MAX_CHAPTERS: usize = 2000;

/// A chapter as another format has it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Chapter {
    /// Its name.
    pub title: String,
    /// Where it starts, in seconds.
    pub start: f64,
    /// Where it ends.
    pub end: Option<f64>,
}

/// Puts chapters into the file, if it has none.
pub fn import(p: &mut Package, chapters: &[Chapter]) -> Result<Lost, Error> {
    p.batch(|p| read_into(p, chapters))
}

fn read_into(p: &mut Package, chapters: &[Chapter]) -> Result<Lost, Error> {
    let mut lost = Lost::new();
    if raw(p, "chapters").next().is_some() {
        lose(&mut lost, "every chapter, for the file has its own");
        return Ok(lost);
    }
    if chapters.len() > MAX_CHAPTERS {
        lose(&mut lost, format!("chapters after the first {MAX_CHAPTERS}"));
    }
    let mut entries = Vec::new();
    for (i, c) in chapters.iter().take(MAX_CHAPTERS).enumerate() {
        let Some(start) = usable(c.start) else {
            lose(&mut lost, "chapters with times that make no sense");
            continue;
        };
        let mut title = clean(&c.title, 200, &mut lost);
        if title.is_empty() {
            title = format!("Chapter {}", i + 1);
        }
        let mut entry =
            map([("id", format!("chapter-{}", i + 1).into()), ("title", title.into()), ("start", time::number(start))]);
        // To the millisecond, as it is written.
        if let Some(end) = c.end.and_then(usable).filter(|e| *e - start >= 0.001) {
            entry.insert("end".into(), time::number(end));
        }
        entries.push(serde_json::Value::Object(entry));
    }
    if !entries.is_empty() {
        p.change(|m| {
            m.insert("chapters".into(), entries.into());
        })?;
    }
    Ok(lost)
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.extend(chars.next()),
            c => out.push(c),
        }
    }
    out
}

/// Reads the `[CHAPTER]` parts of FFmpeg's metadata format.
pub fn ffmetadata(data: &[u8]) -> Result<(Vec<Chapter>, Lost), Error> {
    struct Part {
        base: f64,
        start: Option<f64>,
        end: Option<f64>,
        title: String,
    }
    let mut lost = Lost::new();
    let text = decode(data, &mut lost)?;
    if !text.starts_with(";FFMETADATA") {
        return Err(Error::one("", "this isn't FFmpeg metadata"));
    }
    let mut parts: Vec<Part> = Vec::new();
    let mut inside = false;
    for line in text.lines() {
        if line.starts_with('[') {
            inside = line.trim() == "[CHAPTER]" && parts.len() <= MAX_CHAPTERS;
            if inside {
                parts.push(Part { base: 1e-9, start: None, end: None, title: String::new() });
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=').filter(|_| inside) else { continue };
        let Some(part) = parts.last_mut() else { continue };
        match key.trim() {
            "TIMEBASE" => {
                let base = value
                    .split_once('/')
                    .and_then(|(a, b)| Some(a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?));
                part.base = base.filter(|b| b.is_finite() && *b > 0.0).unwrap_or(part.base);
            }
            "START" => part.start = value.trim().parse().ok(),
            "END" => part.end = value.trim().parse().ok(),
            "title" => part.title = unescape(value),
            _ => lose(&mut lost, "other facts about a chapter"),
        }
    }
    let out = parts
        .into_iter()
        .filter_map(|p| Some(Chapter { start: p.start? * p.base, end: p.end.map(|e| e * p.base), title: p.title }))
        .collect();
    Ok((out, lost))
}

fn atoms(e: &Element, depth: usize, out: &mut Vec<Chapter>, lost: &mut Lost) {
    for atom in e.all("ChapterAtom") {
        if depth > 0 {
            lose(lost, "which chapters lay inside which");
        }
        if let Some(start) = time::parse_clock(atom.child_text("ChapterTimeStart")) {
            out.push(Chapter {
                start,
                end: time::parse_clock(atom.child_text("ChapterTimeEnd")),
                title: atom.child("ChapterDisplay").map_or("", |d| d.child_text("ChapterString")).to_owned(),
            });
        }
        if atom.all("ChapterDisplay").count() > 1 {
            lose(lost, "names of chapters in other languages");
        }
        atoms(atom, depth + 1, out, lost);
    }
}

/// Reads Matroska's chapter XML: the first edition.
pub fn matroska(data: &[u8]) -> Result<(Vec<Chapter>, Lost), Error> {
    // Matroska's own tools put a DOCTYPE that names their DTD on the second line; we take nothing declared.
    let mut lost = Lost::new();
    let text = decode(data, &mut lost)?;
    let text: String = text
        .lines()
        .filter(|l| !(l.starts_with("<!DOCTYPE Chapters SYSTEM") && l.trim_end().ends_with('>') && !l.contains('[')))
        .collect::<Vec<_>>()
        .join("\n");
    let root = xml::parse(text.as_bytes()).map_err(|e| Error::one("", e))?;
    if root.name != "Chapters" {
        return Err(Error::one("", "this isn't a Matroska chapter file"));
    }
    if root.all("EditionEntry").count() > 1 {
        lose(&mut lost, "other editions");
    }
    let mut out = Vec::new();
    if let Some(edition) = root.child("EditionEntry") {
        if edition.child_text("EditionFlagOrdered") == "1" {
            lose(&mut lost, "the order of an ordered edition");
        }
        atoms(edition, 0, &mut out, &mut lost);
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok((out, lost))
}
