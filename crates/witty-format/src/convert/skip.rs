// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! `<file>.skip.json`: `{"intro": {"start": 62, "end": 151.5}, "credits": {"start": 1290}, "commercials": [...]}`.

use serde_json::{Map, Value};

use super::{Lost, add_segment, clean, decode, lose, usable};
use crate::info::segments;
use crate::time;
use crate::{Error, Package, json};

/// The most adverts read from one file.
const MAX_RANGES: usize = 200;

fn range(v: &Value, open_end: bool) -> Option<(f64, Option<f64>, String)> {
    let get = |a: &str, b: &str| v.get(a).or_else(|| v.get(b)).filter(|v| !v.is_null());
    let start = match get("start", "startSec") {
        Some(s) => usable(s.as_f64()?)?,
        None => 0.0,
    };
    let end = match get("end", "endSec") {
        Some(e) => Some(usable(e.as_f64()?)?),
        None if open_end => None,
        None => return None,
    };
    if end.is_some_and(|e| e <= start) {
        return None;
    }
    Some((start, end, v.get("label").and_then(Value::as_str).unwrap_or("").to_owned()))
}

/// Reads a skip file into the segments.
pub fn import(p: &mut Package, data: &[u8]) -> Result<Lost, Error> {
    p.batch(|p| read_into(p, data))
}

fn read_into(p: &mut Package, data: &[u8]) -> Result<Lost, Error> {
    let mut lost = Lost::new();
    let text = decode(data, &mut lost)?;
    let value = json::parse(text.as_bytes()).map_err(|e| Error::one("skip.json", e))?;
    let Some(o) = value.as_object() else { return Err(Error::one("skip.json", "it has to be one JSON object")) };
    for key in o.keys() {
        if !["intro", "recap", "credits", "commercials"].contains(&key.as_str()) {
            lose(&mut lost, format!("\"{}\"", clean(key, 40, &mut Lost::new())));
        }
    }
    let ones = ["recap", "intro", "credits"].into_iter().filter_map(|k| Some((k, o.get(k)?)));
    let adverts = o.get("commercials").and_then(Value::as_array).into_iter().flatten().take(MAX_RANGES);
    for (kind, v) in ones.chain(adverts.map(|v| ("commercial", v))) {
        match range(v, kind == "credits") {
            Some((start, end, label)) => add_segment(p, kind, start, end, &label, "", &mut lost)?,
            None => lose(&mut lost, format!("a {kind} with times that make no sense")),
        }
    }
    Ok(lost)
}

/// The skip file of what the segments say.
pub fn export(p: &Package) -> (String, Lost) {
    let mut lost = Lost::new();
    let mut out = Map::new();
    let mut adverts = Vec::new();
    for s in segments(&p.doc) {
        let mut r = Map::new();
        r.insert("start".into(), time::number(s.start));
        if let Some(end) = s.end {
            r.insert("end".into(), time::number(end));
        }
        if let Some(label) = s.label {
            r.insert("label".into(), label.into());
        }
        match s.kind.as_str() {
            "intro" | "recap" | "credits" if s.end.is_some() || s.kind == "credits" => {
                out.insert(s.kind, r.into());
            }
            "commercial" if s.end.is_some() => adverts.push(Value::Object(r)),
            other => lose(&mut lost, format!("parts of type {other}")),
        }
    }
    if !adverts.is_empty() {
        out.insert("commercials".into(), adverts.into());
    }
    for entry in super::raw(p, "segments") {
        for key in ["action", "note", "origin"] {
            if entry.get(key).is_some() {
                lose(&mut lost, format!("{key} of a segment"));
            }
        }
    }
    let text = serde_json::to_string_pretty(&Value::Object(out)).unwrap_or_default();
    (text + "\n", lost)
}
