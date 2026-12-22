// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which video a file was made for, so that times made for one cut are not used on another.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::info::Info;
use crate::time;

/// The fingerprint this makes: SHA-256 of the file's size in decimal, a newline, its first MiB and its last MiB.
pub const FINGERPRINT_KIND: &str = "sha256-headtail-v1";
const CHUNK: u64 = 1 << 20;

/// Works out a file's fingerprint, and gives its size.
pub fn fingerprint(path: &Path) -> io::Result<(String, u64)> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    let mut hash = Sha256::new();
    hash.update(format!("{size}\n"));
    let head = size.min(CHUNK);
    let mut buf = Vec::new();
    (&mut f).take(head).read_to_end(&mut buf)?;
    hash.update(&buf);
    let tail = size.saturating_sub(CHUNK).max(head);
    f.seek(SeekFrom::Start(tail))?;
    buf.clear();
    f.take(size - tail).read_to_end(&mut buf)?;
    hash.update(&buf);
    let value = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    Ok((value, size))
}

/// A video as it is now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Video {
    /// Its file or folder name.
    pub name: String,
    /// Its length in seconds; 0 when not known.
    pub duration: f64,
    /// Its size in bytes; 0 for a disc folder.
    pub size: u64,
    /// Its fingerprint; none for a disc folder.
    pub fingerprint: Option<String>,
}

impl Video {
    /// Looks at a video file or disc folder. The length is the caller's to give.
    pub fn look(path: &Path) -> io::Result<Video> {
        let meta = std::fs::metadata(path)?;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut v = Video { name, ..Video::default() };
        if meta.is_file() {
            let (value, size) = fingerprint(path)?;
            (v.fingerprint, v.size) = (Some(value), size);
        } else if !meta.is_dir() {
            return Err(io::Error::other("not a file or a folder"));
        }
        Ok(v)
    }

    /// The `identity` of a file made for this video; none while the length isn't known (it is required).
    pub fn identity(&self) -> Option<Map<String, Value>> {
        if self.duration <= 0.0 {
            return None;
        }
        let mut id = Map::new();
        id.insert("durationSec".into(), time::number(self.duration));
        // A name the format would refuse is left out: it is only for people.
        if self.name.chars().count() <= 255 && !self.name.chars().any(char::is_control) {
            id.insert("fileName".into(), self.name.clone().into());
        }
        if let Some(fp) = &self.fingerprint {
            id.insert("fileSize".into(), self.size.into());
            let mut f = Map::new();
            f.insert("kind".into(), FINGERPRINT_KIND.into());
            f.insert("value".into(), fp.clone().into());
            id.insert("fingerprint".into(), f.into());
        }
        Some(id)
    }
}

/// Whether a file made for one video fits another.
#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    /// exact, same-cut, unchecked, other-cut or defaults.
    pub result: &'static str,
    /// The file's times can be used on this video.
    pub usable: bool,
    /// Said in words.
    pub message: String,
}

/// How far a length may differ and still be the same cut: two seconds, or half a percent when that is more.
pub fn default_tolerance(duration: f64) -> f64 {
    (duration * 0.005).max(2.0)
}

/// Compares a file with the video it is about to be used on.
pub fn match_video(x: &Info, video: &Video) -> Match {
    let is = |result, message: &str| Match { result, usable: true, message: message.to_owned() };
    if !x.single() {
        return is("defaults", "");
    }
    let id = x.object("identity");
    let made_for = id.and_then(|i| i.get("durationSec")).and_then(time::seconds).unwrap_or(0.0);
    let Some(id) = id.filter(|_| made_for > 0.0) else {
        return is("unchecked", "The file doesn't say which cut it was made for.");
    };
    if let (Some(fp), Some(have)) = (id.get("fingerprint"), &video.fingerprint)
        && fp.get("kind").and_then(Value::as_str) == Some(FINGERPRINT_KIND)
        && fp.get("value").and_then(Value::as_str) == Some(have)
    {
        return is("exact", "");
    }
    if video.duration <= 0.0 {
        return is("unchecked", "The video's length isn't known, so the cut wasn't checked.");
    }
    let tolerance = id.get("toleranceSec").and_then(Value::as_f64).unwrap_or_else(|| default_tolerance(made_for));
    if (video.duration - made_for).abs() <= tolerance {
        return is("same-cut", "");
    }
    Match {
        result: "other-cut",
        usable: false,
        message: format!(
            "Made for a {} cut; this video is {} long.",
            time::clock(made_for.round()),
            time::clock(video.duration.round())
        ),
    }
}
