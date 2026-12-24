// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! ReplayGain tags, and Opus's R128 gains. The file keeps the measured loudness, not the gain.

use serde_json::{Map, Value};

use super::{Lost, lose, map};
use crate::{Error, Package};

fn value(s: &str) -> Option<f64> {
    s.trim()
        .trim_end_matches(|c: char| c.is_ascii_alphabetic() || c == ' ')
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

fn round(v: f64) -> Value {
    Value::from((v * 1_000_000.0).round() / 1_000_000.0)
}

/// Reads tags, by their names in any letters. Only what the file doesn't say yet is taken.
pub fn import<'a>(p: &mut Package, tags: impl IntoIterator<Item = (&'a str, &'a str)>) -> Result<Lost, Error> {
    let mut lost = Lost::new();
    let tags: Vec<(String, &str)> = tags.into_iter().map(|(k, v)| (k.to_ascii_lowercase(), v)).collect();
    let tag = |name: &str| tags.iter().find(|(k, _)| k == name).and_then(|(_, v)| value(v));
    let mut found = Vec::new();
    for which in ["track", "album"] {
        let mut level = Map::new();
        let gain = tag(&format!("replaygain_{which}_gain")).map(|g| -18.0 - g);
        // Opus keeps 256ths of a dB, aimed at -23 LUFS.
        let lufs = gain.or_else(|| tag(&format!("r128_{which}_gain")).map(|g| -23.0 - g / 256.0));
        if let Some(lufs) = lufs {
            if (-70.0..=10.0).contains(&lufs) {
                level.insert("integratedLufs".into(), round(lufs));
            } else {
                lose(&mut lost, "a gain that makes no sense");
            }
        }
        if let Some(peak) = tag(&format!("replaygain_{which}_peak")).filter(|v| (0.0..=10.0).contains(v)) {
            level.insert("samplePeak".into(), round(peak));
        }
        if !level.is_empty() {
            found.push((which, level));
        }
    }
    if found.is_empty() {
        return Ok(lost);
    }
    p.change(|m| {
        let mut said = Vec::new();
        if let Some(loudness) = m.entry("loudness").or_insert_with(|| Value::Object(Map::new())).as_object_mut() {
            for (which, level) in found {
                if !loudness.contains_key(which) {
                    loudness.insert(which.into(), level.into());
                    said.push(which);
                }
            }
        }
        if said.is_empty() {
            return;
        }
        if let Some(origins) = m.entry("origins").or_insert_with(|| Value::Object(Map::new())).as_object_mut() {
            for which in said {
                origins.insert(format!("/loudness/{which}"), map([("how", "program".into())]).into());
            }
        }
    })?;
    Ok(lost)
}
