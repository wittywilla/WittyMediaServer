// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! From and to other formats. Every import and export gives a list of what was lost, which the UI shows. An import
//! never replaces what the file already says.

pub mod chapters;
pub mod edl;
pub mod lrc;
pub mod nfo;
pub mod replaygain;
pub mod skip;
mod xml;

use serde_json::{Map, Value};

use crate::time;
use crate::{Error, Package};

/// The most read of a text file beside the media.
pub const MAX_TEXT: usize = 4 << 20;

/// What was left behind, each thing once.
pub type Lost = Vec<String>;

pub(crate) fn lose(lost: &mut Lost, what: impl Into<String>) {
    let what = what.into();
    if lost.len() < 100 && !lost.contains(&what) {
        lost.push(what);
    }
}

/// The text of a file, within [`MAX_TEXT`]; bytes that are not UTF-8 are replaced.
pub(crate) fn decode(data: &[u8], lost: &mut Lost) -> Result<String, Error> {
    if data.len() > MAX_TEXT {
        return Err(Error::one("", "the file is too big to import"));
    }
    let text = String::from_utf8_lossy(data);
    if text.contains('\u{FFFD}') {
        lose(lost, "letters that are not UTF-8");
    }
    Ok(text.trim_start_matches('\u{FEFF}').to_owned())
}

/// Text fit for a field: no control characters, and no longer than `max` characters.
pub(crate) fn clean(s: &str, max: usize, lost: &mut Lost) -> String {
    let s: String = s.replace("\r\n", "\n").chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
    let s = s.trim();
    if s.chars().nth(max).is_some() {
        lose(lost, format!("the end of a text longer than {max} characters"));
        return s.chars().take(max).collect();
    }
    s.to_owned()
}

/// A time read from another format, if it is one a file can hold.
pub(crate) fn usable(s: f64) -> Option<f64> {
    (s.is_finite() && (0.0..=crate::limits::MAX_TIME).contains(&s)).then_some(s)
}

pub(crate) fn map<const N: usize>(fields: [(&str, Value); N]) -> Map<String, Value> {
    fields.into_iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.to_owned(), v)).collect()
}

/// The entries of a list of the manifest, set aside or not.
pub(crate) fn raw<'a>(p: &'a Package, list: &str) -> impl Iterator<Item = &'a Value> {
    p.doc.manifest.get(list).and_then(Value::as_array).into_iter().flatten()
}

fn kind_is(v: &Value, key: &str, kind: &str) -> bool {
    v.get(key).and_then(Value::as_str) == Some(kind)
}

fn near(v: &Value, key: &str, t: Option<f64>) -> bool {
    match (v.get(key).and_then(time::seconds), t) {
        (Some(a), Some(b)) => (a - b).abs() < 1.0,
        (None, None) => true,
        _ => false,
    }
}

/// Adds a segment, unless the file has it already: one of its kind for those of which there is one, a same range for
/// the others, or `absent` saying there is none.
pub(crate) fn add_segment(
    p: &mut Package,
    kind: &str,
    start: f64,
    end: Option<f64>,
    label: &str,
    note: &str,
    lost: &mut Lost,
) -> Result<(), Error> {
    let absent = raw(p, "absent").any(|v| v.as_str() == Some(kind));
    let has = if crate::info::ONE_OF_EACH.contains(&kind) {
        raw(p, "segments").any(|s| kind_is(s, "type", kind))
    } else {
        raw(p, "segments").any(|s| kind_is(s, "type", kind) && near(s, "start", Some(start)) && near(s, "end", end))
    };
    if absent || has {
        lose(lost, format!("a {kind} the file already says something about"));
        return Ok(());
    }
    let label = clean(label, 200, lost);
    let mut entry = map([("type", kind.into()), ("start", time::number(start))]);
    if let Some(end) = end {
        entry.insert("end".into(), time::number(end));
    }
    for (key, v) in [("label", label.as_str()), ("note", note)] {
        if !v.is_empty() {
            entry.insert(key.into(), v.into());
        }
    }
    p.add(&["segments"], entry).map(|_| ())
}
