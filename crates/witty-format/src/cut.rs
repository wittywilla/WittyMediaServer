// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Playing another cut than the base one: its marks moved over through `pieces` (docs/formats/container-2.md, part 2).

use std::borrow::Cow;

use serde_json::{Map, Value};

use crate::info::{moment, number, text};
use crate::{Document, fit, time};

/// The lists whose marks [`on_cut`] moves: those the views of [`crate::info`] read.
const MOVED: [&str; 3] = ["segments", "chapters", "filters"];

/// A stretch of a cut that is also in the base cut.
struct Piece {
    start: f64,
    end: f64,
    base: f64,
    rate: f64,
}

impl Piece {
    fn base_end(&self) -> f64 {
        self.base + (self.end - self.start) * self.rate
    }

    /// A moment of the base cut in this one, for a moment that is in the piece.
    fn here(&self, t: f64) -> f64 {
        self.start + (t - self.base) / self.rate
    }
}

fn pieces(cut: &Map<String, Value>) -> Vec<Piece> {
    let list = cut.get("pieces").and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(|p| {
            let p = p.as_object()?;
            Some(Piece {
                start: moment(p, "start")?,
                end: moment(p, "end")?,
                base: moment(p, "baseStart")?,
                rate: number(p, "rate").filter(|r| *r > 0.0).unwrap_or(1.0),
            })
        })
        .collect()
}

/// A stretch of the base cut, from its first to its last moment that is in this one.
fn stretch(pieces: &[Piece], start: f64, end: f64) -> Option<(f64, f64)> {
    pieces
        .iter()
        .filter_map(|p| {
            let (from, to) = (start.max(p.base), end.min(p.base_end()));
            (to > from).then(|| (p.here(from), p.here(to)))
        })
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

fn point(pieces: &[Piece], t: f64) -> Option<f64> {
    pieces.iter().find(|p| (p.base..p.base_end()).contains(&t)).map(|p| p.here(t))
}

/// Moves a single moment, or takes it out when this cut doesn't have it.
fn move_point(o: &mut Map<String, Value>, key: &str, pieces: &[Piece]) {
    if let Some(t) = moment(o, key) {
        match point(pieces, t) {
            Some(t) => o.insert(key.to_owned(), time::number(t)),
            None => o.shift_remove(key),
        };
    }
}

/// The file as the cut with this id has it, for the views of [`crate::info`]: its marks on that cut's clock, and those
/// of other cuts out of sight. Only for playing, never for saving. The base cut, or one the file doesn't have, gives
/// the file as it is.
pub fn on_cut<'a>(doc: &'a Document, id: &str) -> Cow<'a, Document> {
    let named = |c: &Map<String, Value>| c.get("id").and_then(Value::as_str) == Some(id);
    let base = fit::base_cut(doc);
    if base.is_some_and(named) {
        return Cow::Borrowed(doc);
    }
    let Some(cut) = doc.entries("/cuts").into_iter().map(|(_, c)| c).find(|c| named(c)) else {
        return Cow::Borrowed(doc);
    };
    let base = base.and_then(|c| text(c, "id"));
    let pieces = pieces(cut);
    let mut out = doc.clone();
    // This cut is the only one from here on: what names another is left out by the views.
    out.manifest.insert("cuts".into(), Value::Array(vec![Value::Object(cut.clone())]));
    out.report.set_aside.retain(|a| a != "/cuts" && !a.starts_with("/cuts/"));
    let on_base =
        |o: &Map<String, Value>| o.get("cut").and_then(Value::as_str).is_none_or(|c| Some(c) == base.as_deref());
    // A chapter without an end goes on to the next one.
    let mut starts: Vec<f64> =
        doc.entries("/chapters").iter().filter(|(_, o)| on_base(o)).filter_map(|(_, o)| moment(o, "start")).collect();
    starts.sort_by(f64::total_cmp);
    for list in MOVED {
        for (at, _) in doc.entries(&format!("/{list}")) {
            // The places are the same in the copy.
            let Some(o) = out.manifest.get_mut(list).and_then(Value::as_array_mut).and_then(|l| {
                let i: usize = at.rsplit('/').next()?.parse().ok()?;
                l.get_mut(i)?.as_object_mut()
            }) else {
                continue;
            };
            if !on_base(o) {
                continue;
            }
            let Some(start) = moment(o, "start") else { continue };
            let end = moment(o, "end");
            let until = end
                .or_else(|| (list == "chapters").then(|| starts.iter().copied().find(|s| *s > start)).flatten())
                .unwrap_or(f64::INFINITY);
            let Some((from, to)) = stretch(&pieces, start, until) else {
                // No cut has this name.
                o.insert("cut".into(), "".into());
                continue;
            };
            o.shift_remove("cut");
            o.insert("start".into(), time::number(from));
            if end.is_some() {
                o.insert("end".into(), time::number(to));
            }
            move_point(o, "thumbnailAt", &pieces);
        }
    }
    // Subtitles run through the whole film: those of another cut would drift.
    for s in out.manifest.get_mut("subtitles").and_then(Value::as_array_mut).into_iter().flatten() {
        if let Some(s) = s.as_object_mut().filter(|s| on_base(s)) {
            s.insert("cut".into(), "".into());
        }
    }
    if let Some(p) = out.manifest.get_mut("playback").and_then(Value::as_object_mut) {
        move_point(p, "startAt", &pieces);
    }
    Cow::Owned(out)
}
