// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which media a file was made for, and how sure that is (docs/formats/container-2.md, part 2). This reads the first
//! cut, the fingerprint of the file and the length. `pieces` and the sound and disc fingerprints come later.

use std::io::{self, Read, Seek, SeekFrom};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::Document;
use crate::time;

/// SHA-256 of the file's size in decimal, a newline, its first MiB and its last MiB.
pub const HEADTAIL: &str = "sha256-headtail-v1";
const CHUNK: u64 = 1 << 20;

/// The fingerprint of an open file, and its size.
pub fn fingerprint<R: Read + Seek>(mut f: R) -> io::Result<(String, u64)> {
    let size = f.seek(SeekFrom::End(0))?;
    f.rewind()?;
    let mut hash = Sha256::new();
    hash.update(format!("{size}\n"));
    let head = size.min(CHUNK);
    let mut buf = Vec::new();
    f.by_ref().take(head).read_to_end(&mut buf)?;
    hash.update(&buf);
    let tail = size.saturating_sub(CHUNK).max(head);
    f.seek(SeekFrom::Start(tail))?;
    buf.clear();
    f.take(size - tail).read_to_end(&mut buf)?;
    hash.update(&buf);
    Ok((hash.finalize().iter().map(|b| format!("{b:02x}")).collect(), size))
}

/// Video or sound: how far a length may differ depends on it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Medium {
    /// Two seconds or 0.12 %, whichever is more.
    #[default]
    Video,
    /// A second and a half.
    Sound,
}

/// The media as it is now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Media {
    /// Video or sound.
    pub medium: Medium,
    /// Its length in seconds; 0 when not known.
    pub duration: f64,
    /// Its `sha256-headtail-v1`; none for a disc folder.
    pub fingerprint: Option<String>,
    /// Whether the file lies beside the media under its name.
    pub beside: bool,
    /// What is known of the work: (system, id), as in `work.ids`.
    pub ids: Vec<(String, String)>,
}

/// What the comparison came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The fingerprint is the same.
    Exact,
    /// A game's file: an id of the same system agrees.
    SameId,
    /// The length fits, and an id agrees or the file lies beside the media.
    SameLength,
    /// The length fits, nothing else is known.
    LengthOnly,
    /// The length fits after a usual change of rate.
    OtherRate,
    /// A season's, show's, album's or artist's file: it holds no cut.
    Defaults,
    /// No cut in the file, or no length known.
    Unchecked,
    /// Nothing fits, or the ids differ.
    NotThis,
}

/// Whether to use a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Use it.
    Yes,
    /// Only when a person says so.
    Ask,
    /// Don't.
    No,
}

/// How a file fits media. A moment `t` of the file is at `t * rate + offset` in the media.
#[derive(Debug, Clone, PartialEq)]
pub struct Fit {
    /// What it came to.
    pub outcome: Outcome,
    /// From 0 to 1.
    pub certainty: f64,
    /// Seconds added to every time.
    pub offset: f64,
    /// Seconds of the media for each second of the file.
    pub rate: f64,
    /// Whether to use it.
    pub usable: Use,
}

impl Fit {
    /// A time of the file on the media.
    pub fn time(&self, t: f64) -> f64 {
        t * self.rate + self.offset
    }
}

/// How far a length may differ and still be the same cut.
pub fn tolerance(medium: Medium, duration: f64) -> f64 {
    match medium {
        Medium::Video => (duration * 0.0012).max(2.0),
        Medium::Sound => 1.5,
    }
}

/// The base cut: the first one, if it can be read.
pub fn base_cut(doc: &Document) -> Option<&Map<String, Value>> {
    doc.get(&format!("/{}/0", doc.format.version_list)).and_then(Value::as_object)
}

/// Whether a mark's times are on the base cut, the only clock this can place yet. Marks for another cut are left out.
pub fn on_base_cut(doc: &Document, mark: &Map<String, Value>) -> bool {
    match mark.get("cut").and_then(Value::as_str) {
        None => true,
        Some(cut) => base_cut(doc).and_then(|c| c.get("id")).and_then(Value::as_str) == Some(cut),
    }
}

/// `Some(true)` when an id of the same system agrees, `Some(false)` when one differs.
fn ids_agree(doc: &Document, ids: &[(String, String)]) -> Option<bool> {
    let work = crate::info::part(doc, "work");
    let theirs = work.get("ids")?.as_object()?;
    let mut agree = None;
    for (system, mine) in ids {
        let has = |v: &Value| v.as_str().is_some_and(|s| s.eq_ignore_ascii_case(mine));
        match theirs.get(system) {
            Some(Value::Array(a)) if a.iter().any(has) => agree = Some(true),
            Some(v) if has(v) => agree = Some(true),
            Some(_) => return Some(false),
            None => {}
        }
    }
    agree
}

/// A game has no length: one of its versions' files is the same, or an id says which game it is.
fn fit_game(doc: &Document, media: &Media) -> Fit {
    let versions = doc.get("/versions").and_then(Value::as_array);
    let same_file = media.fingerprint.as_deref().is_some_and(|have| {
        versions.into_iter().flatten().flat_map(|v| v.get("fingerprints").and_then(Value::as_array)).flatten().any(
            |p| {
                p.get("kind").and_then(Value::as_str) == Some(HEADTAIL)
                    && p.get("value").and_then(Value::as_str) == Some(have)
            },
        )
    });
    match (same_file, ids_agree(doc, &media.ids)) {
        (true, _) => of(Outcome::Exact, 1.0, 1.0, media.beside),
        (false, Some(true)) => of(Outcome::SameId, 0.8, 1.0, media.beside),
        (false, Some(false)) => of(Outcome::NotThis, 0.0, 1.0, media.beside),
        (false, None) => of(Outcome::Unchecked, 0.3, 1.0, media.beside),
    }
}

fn of(outcome: Outcome, certainty: f64, rate: f64, beside: bool) -> Fit {
    // A file beside the media under its name is used even when nothing could be checked.
    let usable = if certainty >= 0.8 || (outcome == Outcome::Unchecked && beside) {
        Use::Yes
    } else if certainty >= 0.3 {
        Use::Ask
    } else {
        Use::No
    };
    Fit { outcome, certainty, offset: 0.0, rate, usable }
}

/// Compares a file with the media it is about to be used on.
pub fn fit(doc: &Document, media: &Media) -> Fit {
    if doc.format.version_list == "versions" {
        return fit_game(doc, media);
    }
    let scope = doc.get("/scope").and_then(Value::as_str).unwrap_or("");
    let cut = base_cut(doc);
    if cut.is_none() && matches!(scope, "season" | "show" | "album" | "artist" | "podcast") {
        return of(Outcome::Defaults, 0.8, 1.0, media.beside);
    }
    let prints = cut.and_then(|c| c.get("fingerprints")).and_then(Value::as_array);
    let same_file = media.fingerprint.as_deref().is_some_and(|have| {
        prints.into_iter().flatten().any(|p| {
            p.get("kind").and_then(Value::as_str) == Some(HEADTAIL)
                && p.get("value").and_then(Value::as_str) == Some(have)
        })
    });
    if same_file {
        return of(Outcome::Exact, 1.0, 1.0, media.beside);
    }
    let agree = ids_agree(doc, &media.ids);
    if agree == Some(false) {
        return of(Outcome::NotThis, 0.0, 1.0, media.beside);
    }
    let made_for = cut.and_then(|c| c.get("duration")).and_then(time::seconds).filter(|d| *d > 0.0);
    let Some((cut, made_for)) = cut.zip(made_for).filter(|_| media.duration > 0.0) else {
        return of(Outcome::Unchecked, 0.3, 1.0, media.beside);
    };
    let near = cut.get("tolerance").and_then(Value::as_f64).unwrap_or_else(|| tolerance(media.medium, made_for));
    if (media.duration - made_for).abs() <= near {
        return if agree == Some(true) || media.beside {
            of(Outcome::SameLength, 0.8, 1.0, media.beside)
        } else {
            of(Outcome::LengthOnly, 0.5, 1.0, media.beside)
        };
    }
    // Film shown at 25 frames a second, the 1000/1001 of television, both together, and back.
    let (pal, ntsc) = (25.0 / 24.0, 1001.0 / 1000.0);
    let rates = [pal, ntsc, pal * ntsc, pal / ntsc].into_iter().flat_map(|r| [r, 1.0 / r]);
    let fits = rates
        .map(|r| ((media.duration - made_for * r).abs(), r))
        .filter(|(off, _)| *off <= near)
        .min_by(|a, b| a.0.total_cmp(&b.0));
    match fits {
        Some((_, rate)) => of(Outcome::OtherRate, 0.5, rate, media.beside),
        None => of(Outcome::NotThis, 0.0, 1.0, media.beside),
    }
}
