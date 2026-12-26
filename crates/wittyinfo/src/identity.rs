// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which video a file was made for, so that times made for one cut are not used on another. The rules are
//! `witty_format::fit`'s.

use std::fs::File;
use std::io;
use std::path::Path;

use serde_json::Value;
use witty_format::Document;
use witty_format::fit::{self, Media, Medium, Outcome, Use};
use witty_format::time;

/// A video as it is now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Video {
    /// Its file or folder name.
    pub name: String,
    /// Its length in seconds; 0 when not known.
    pub duration: f64,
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
            v.fingerprint = Some(fit::fingerprint(File::open(path)?)?.0);
        } else if !meta.is_dir() {
            return Err(io::Error::other("not a file or a folder"));
        }
        Ok(v)
    }

    /// The `cuts` entry of a file made for this video; none while the length isn't known (it is required).
    pub fn cut(&self) -> Option<Value> {
        (self.duration > 0.0).then(|| witty_format::edit::cut("main", self.duration, self.fingerprint.as_deref()))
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

/// What a file with several cuts calls one of them; none when it has only one.
fn cut_name(doc: &Document, id: Option<&str>) -> Option<String> {
    let cuts = doc.entries("/cuts");
    let cut =
        cuts.iter().map(|(_, c)| *c).filter(|_| cuts.len() > 1).find(|c| c.get("id").and_then(Value::as_str) == id)?;
    ["label", "kind", "id"].iter().find_map(|k| cut.get(*k).and_then(Value::as_str)).map(str::to_owned)
}

/// Compares a file with the video it is about to be used on.
pub fn match_video(doc: &Document, video: &Video) -> Match {
    let media = Media {
        medium: if doc.is_audio() { Medium::Sound } else { Medium::Video },
        duration: video.duration,
        fingerprint: video.fingerprint.clone(),
        beside: true,
        ids: Vec::new(),
    };
    let found = fit::fit(doc, &media);
    let made_for = found.made_for;
    let result = match found.outcome {
        Outcome::Exact => "exact",
        Outcome::SameId | Outcome::SameLength | Outcome::LengthOnly => "same-cut",
        Outcome::Unchecked => "unchecked",
        Outcome::Defaults => "defaults",
        Outcome::OtherRate | Outcome::NotThis => "other-cut",
    };
    let message = match (result, made_for) {
        ("other-cut", Some(m)) => format!(
            "Made for a {} cut; this video is {} long.",
            time::clock(m.round()),
            time::clock(video.duration.round())
        ),
        ("unchecked", None) => "The file doesn't say which cut it was made for.".to_owned(),
        ("unchecked", Some(_)) => "The video's length isn't known, so the cut wasn't checked.".to_owned(),
        _ => cut_name(doc, found.cut.as_deref()).map(|n| format!("Its cut \"{n}\".")).unwrap_or_default(),
    };
    Match { result, usable: found.usable == Use::Yes, message }
}
