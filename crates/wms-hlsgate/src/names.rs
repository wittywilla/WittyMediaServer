// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The names the gate gives the addresses of one stream.

use std::collections::HashMap;

use url::Url;

use crate::hls::path_ext;

/// How many addresses of one stream are remembered: minutes of a live stream, and a playlist can't
/// grow memory past it.
pub const MAX_GATE_NAMES: usize = 4096;

/// What an address at the gate is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Segment,
    /// Read and rewritten.
    Playlist,
    /// What the channel names: a playlist if it reads as one, else a stream.
    Entry,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    pub addr: String,
    pub kind: Kind,
    /// The media playlist that listed it, for a segment.
    pub from: Option<String>,
}

#[derive(Debug, Default)]
pub(crate) struct Names {
    pub names: HashMap<String, Address>,
    pub by_addr: HashMap<String, String>,
    pub order: Vec<String>,
    serial: u64,
}

impl Names {
    /// Gives an address its name at the gate. The same address keeps its name, so FFmpeg sees a live
    /// playlist as the same playlist each time it reads it.
    pub fn name(&mut self, addr: &str, kind: Kind) -> String {
        if let Some(n) = self.by_addr.get(addr).cloned() {
            if kind != Kind::Segment
                && let Some(a) = self.names.get_mut(&n)
                && a.kind == Kind::Segment
            {
                a.kind = kind;
            }
            return n;
        }
        self.serial += 1;
        let n = format!("{}{}", self.serial, gate_ext(addr, kind));
        self.names.insert(n.clone(), Address { addr: addr.to_owned(), kind, from: None });
        self.by_addr.insert(addr.to_owned(), n.clone());
        self.order.push(n.clone());
        // The oldest go first, and only segments: a live stream's old segments are never asked for again.
        if self.order.len() > MAX_GATE_NAMES {
            let old = self.order.iter().position(|o| self.names.get(o).is_some_and(|a| a.kind == Kind::Segment));
            if let Some(i) = old {
                let old = self.order.remove(i);
                if let Some(a) = self.names.remove(&old) {
                    self.by_addr.remove(&a.addr);
                }
            }
        }
        n
    }

    /// Notes the playlist that lists a name.
    pub fn listed(&mut self, name: &str, by: &str) {
        if let Some(a) = self.names.get_mut(name) {
            a.from = Some(by.to_owned());
        }
    }

    /// Changes a segment's ending, for a stream whose segments are fragments of an MP4 whatever their
    /// server calls them.
    pub fn rename(&mut self, name: &str, ext: &str) -> String {
        let Some(a) = self.names.remove(name) else {
            return name.to_owned();
        };
        let stem = name.strip_suffix(path_ext(name)).unwrap_or(name);
        let n = format!("{stem}{ext}");
        self.by_addr.insert(a.addr.clone(), n.clone());
        self.names.insert(n.clone(), a);
        if let Some(slot) = self.order.iter_mut().find(|o| o.as_str() == name) {
            *slot = n.clone();
        }
        n
    }

    pub fn lookup(&self, name: &str) -> Option<Address> {
        self.names.get(name).cloned()
    }
}

/// Keeps a name's usual ending, as FFmpeg looks at it, and only ever one from this list.
pub(crate) fn gate_ext(addr: &str, kind: Kind) -> &'static str {
    let ext = Url::parse(addr).map(|u| path_ext(u.path()).to_lowercase()).unwrap_or_default();
    for known in [
        ".m3u8", ".ts", ".m4s", ".mp4", ".m4a", ".m4v", ".aac", ".ac3", ".eac3", ".mp3", ".mkv", ".mpg", ".mpeg",
        ".vtt", ".webvtt", ".ogg", ".wav", ".flac",
    ] {
        if ext == known {
            return known;
        }
    }
    match kind {
        Kind::Segment => ".ts",
        Kind::Playlist => ".m3u8",
        Kind::Entry => "",
    }
}
