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
    /// What has to be there: `nothing`, `ffmpeg`, `demuxer:<name>`, `djvu` or `midi`.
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

    /// Whether this computer has what it needs. `demuxers` is FFmpeg's list, `None` when there is no FFmpeg; `djvu`
    /// says whether the DjVu tools are there. MIDI needs a synthesiser, which the server doesn't have.
    pub fn available(&self, demuxers: Option<&NameList>, djvu: bool) -> bool {
        match self.requires.as_str() {
            "nothing" => true,
            "ffmpeg" => demuxers.is_some(),
            "djvu" => djvu,
            other => other.strip_prefix("demuxer:").is_some_and(|name| demuxers.is_some_and(|d| d.has(name))),
        }
    }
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
            assert!(known || f.requires.starts_with("demuxer:"), "{}", f.id);
        }
        assert!(list.codecs.iter().all(|c| ["video", "audio", "subtitle"].contains(&c.kind.as_str())));
    }

    #[test]
    fn availability_follows_what_is_there() {
        let of = |id: &str| get().formats.iter().find(|f| f.id == id).unwrap();
        let plain = parse_demuxers(" D  matroska,webm    Matroska\n");
        let tracker = parse_demuxers(" D  libopenmpt    Tracker formats\n");
        assert!(of("mkv").available(Some(&plain), false) && !of("mkv").available(None, true));
        assert!(!of("xm").available(Some(&plain), false) && of("xm").available(Some(&tracker), false));
        assert!(of("epub").available(None, false) && !of("djvu").available(Some(&plain), false));
        assert!(of("djvu").available(None, true) && !of("midi").available(Some(&plain), true));
    }
}
