// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The file formats and codecs the server knows: what each is called, which libraries take it, how it reaches the
//! viewer and what it needs. The list is `data/media-types.json`.

use std::sync::LazyLock;

use serde::Deserialize;

use crate::hw::NameList;

/// The whole list.
#[derive(Debug, Deserialize)]
pub struct Catalogue {
    /// Goes up when a field changes meaning.
    pub version: i32,
    /// The formats; order matters only within a category.
    pub formats: Vec<Format>,
    /// What can be inside them.
    pub codecs: Vec<Codec>,
}

/// One file type.
#[derive(Debug, Deserialize)]
pub struct Format {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// video, audio, subtitle, photo, book, comic, disc, playlist or sidecar.
    pub category: String,
    /// File name endings, with the dot.
    pub extensions: Vec<String>,
    /// The type it's sent as.
    pub mime: String,
    /// The kinds of library that take it.
    pub libraries: Vec<String>,
    /// How it reaches the viewer.
    pub plays: String,
    /// What has to be there, in words.
    pub needs: String,
    /// What has to be there: `nothing`, `ffmpeg`, `ffmpeg:<its first version>`, `demuxer:<name>`, `djvu` or `midi`.
    requires: String,
    /// Anything more to say.
    pub notes: Option<String>,
    /// A folder laid out in a known way rather than a file.
    #[serde(default)]
    pub folder: bool,
}

/// One way of storing picture, sound or subtitles.
#[derive(Debug, Deserialize)]
pub struct Codec {
    /// FFmpeg's name.
    pub id: String,
    /// Its name.
    pub name: String,
    /// video, audio or subtitle.
    pub kind: String,
    /// Anything more to say.
    pub notes: Option<String>,
    /// A subtitle made of text.
    pub text: bool,
    /// Whether common browsers decode it by themselves.
    pub browser: bool,
}

impl Format {
    /// How it reaches the viewer, in words.
    pub fn plays_text(&self) -> &'static str {
        match self.plays.as_str() {
            "native" => "As it is, when the codecs inside allow",
            "rewrap" => "Rewrapped, or converted if it has to be",
            "convert" => "Converted as it plays",
            "image" => "As it is",
            "picture" => "As a JPEG",
            "reader" => "In the reader",
            "disc" => "With its menus",
            "track" => "As text",
            "burn" => "Drawn into the picture",
            "sheet" => "Read by the scan",
            _ => "",
        }
    }

    /// Whether this computer has what it needs. `ffmpeg` is what FFmpeg says it is and its list of demuxers, `None` when
    /// there is no FFmpeg; `djvu` says whether the DjVu tools are there. MIDI needs a synthesiser, which the server
    /// doesn't have.
    pub fn available(&self, ffmpeg: Option<(&str, &NameList)>, djvu: bool) -> bool {
        match self.requires.as_str() {
            "nothing" => true,
            "ffmpeg" => ffmpeg.is_some(),
            "djvu" => djvu,
            other => ffmpeg.is_some_and(|(version, demuxers)| match other.split_once(':') {
                Some(("demuxer", name)) => demuxers.has(name),
                Some(("ffmpeg", first)) => first.parse().is_ok_and(|first| at_least(version, first)),
                _ => false,
            }),
        }
    }
}

/// Whether FFmpeg's own line about itself ("ffmpeg version 7.1 ...", or "n7.1" as some systems name it) says version
/// `first` or later. A build straight from its source has no such number, and counts as new.
fn at_least(line: &str, first: u32) -> bool {
    let version = line.split_whitespace().nth(2).unwrap_or_default();
    let digits = version.trim_start_matches('n');
    let major = digits.split(|c: char| !c.is_ascii_digit()).next().unwrap_or_default();
    major.parse().map_or(!version.is_empty(), |m: u32| m >= first)
}

static CATALOGUE: LazyLock<Catalogue> =
    LazyLock::new(|| serde_json::from_str(include_str!("../data/media-types.json")).expect("data/media-types.json"));

/// The list.
pub fn get() -> &'static Catalogue {
    &CATALOGUE
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::hw::parse_demuxers;

    const V7: &str = "ffmpeg version 7.1.1 Copyright (c) 2000-2025 the FFmpeg developers";

    #[test]
    fn every_entry_says_what_it_is() {
        let list = get();
        let mut ids = BTreeSet::new();
        for f in &list.formats {
            assert!(ids.insert(&f.id), "two formats called {}", f.id);
            assert!(!f.name.is_empty() && !f.plays_text().is_empty() && !f.needs.is_empty(), "{}", f.id);
            assert!(f.folder == f.extensions.is_empty(), "{}", f.id);
            assert!(f.extensions.iter().all(|e| e.starts_with('.') && *e == e.to_lowercase()), "{}", f.id);
            let known = ["nothing", "ffmpeg", "djvu", "midi"].contains(&f.requires.as_str());
            let first = f.requires.strip_prefix("ffmpeg:").is_some_and(|v| v.parse::<u32>().is_ok());
            assert!(known || first || f.requires.starts_with("demuxer:"), "{}", f.id);
        }
        assert!(list.codecs.iter().all(|c| ["video", "audio", "subtitle"].contains(&c.kind.as_str())));
    }

    #[test]
    fn availability_follows_what_is_there() {
        let of = |id: &str| get().formats.iter().find(|f| f.id == id).unwrap();
        let plain = parse_demuxers(" D  matroska,webm    Matroska\n");
        let tracker = parse_demuxers(" D  libopenmpt    Tracker formats\n");
        assert!(of("mkv").available(Some((V7, &plain)), false) && !of("mkv").available(None, true));
        assert!(!of("xm").available(Some((V7, &plain)), false) && of("xm").available(Some((V7, &tracker)), false));
        assert!(of("epub").available(None, false) && !of("djvu").available(Some((V7, &plain)), false));
        let heic = |version| of("heic").available(Some((version, &plain)), false);
        assert!(heic(V7) && heic("ffmpeg version n8.0") && heic("ffmpeg version N-118000-g1234567"), "7 or later");
        assert!(!heic("ffmpeg version 6.1.1-3ubuntu5 Copyright") && !heic("") && !of("heic").available(None, false));
        assert!(of("djvu").available(None, true) && !of("midi").available(Some((V7, &plain)), true));
    }
}
