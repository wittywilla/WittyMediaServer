// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What this FFmpeg can decode, demux and filter. Builds differ (AC-4, for one, is in none we ship today); each list is asked
//! for once.

use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use crate::proc::{self, RunOptions};

/// One of FFmpeg's lists of names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NameList {
    names: BTreeSet<String>,
}

impl NameList {
    /// Whether this FFmpeg has it. When the list couldn't be read (an empty one) the answer is yes and FFmpeg itself has the
    /// last word.
    pub fn has_or_unknown(&self, name: &str) -> bool {
        self.names.is_empty() || self.names.contains(name)
    }

    /// Whether the list was read and has it.
    pub fn has(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// Whether the list was read.
    pub fn known(&self) -> bool {
        !self.names.is_empty()
    }
}

/// Reads `ffmpeg -decoders`: flags (six characters, the first V, A or S), a name, a description.
pub fn parse_decoders(out: &str) -> NameList {
    let mut names = BTreeSet::new();
    for line in out.lines() {
        let mut f = line.split_whitespace();
        if let (Some(flags), Some(name)) = (f.next(), f.next())
            && flags.len() == 6
            && flags.starts_with(['V', 'A', 'S'])
            && name != "="
        {
            names.insert(name.to_string());
        }
    }
    NameList { names }
}

/// Reads `ffmpeg -demuxers`: flags with a `D`, then a comma-separated list of names.
pub fn parse_demuxers(out: &str) -> NameList {
    let mut names = BTreeSet::new();
    for line in out.lines() {
        let mut f = line.split_whitespace();
        if let (Some(flags), Some(list)) = (f.next(), f.next())
            && flags.contains('D')
            && flags.len() <= 3
        {
            names.extend(list.split(',').map(str::to_string));
        }
    }
    NameList { names }
}

/// Reads `ffmpeg -filters`: ` T.C zscale  V->V  Apply resizing...`.
pub fn parse_filters(out: &str) -> NameList {
    let mut names = BTreeSet::new();
    for line in out.lines() {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() >= 3 && f[2].contains("->") {
            names.insert(f[1].to_string());
        }
    }
    NameList { names }
}

/// Asks FFmpeg for one of its lists. A machine too busy to answer in time hasn't said it has none: an empty list is "not
/// known", and nothing is remembered for it.
pub async fn ask(ffmpeg: &Path, flag: &str, parse: fn(&str) -> NameList) -> NameList {
    let opts = RunOptions { timeout: Some(Duration::from_secs(20)), low_priority: true, ..RunOptions::default() };
    match proc::run(ffmpeg, &proc::args(["-hide_banner", flag]), &opts).await {
        Ok(out) if out.success() => parse(&String::from_utf8_lossy(&out.stdout)),
        _ => NameList::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Port of TestParseDecoders.
    #[test]
    fn decoders_are_listed() {
        let got = parse_decoders(
            "Decoders:\n V..... = Video\n ------\n VFS..D hevc                 HEVC\n A....D ac3                  AC-3\n",
        );
        assert!(got.has("hevc") && got.has("ac3") && !got.has("ac4") && !got.has("="));
        assert!(got.has_or_unknown("hevc") && !got.has_or_unknown("ac4"));
        assert!(NameList::default().has_or_unknown("anything"), "unknown means yes");
        assert!(!NameList::default().known());
    }

    #[test]
    fn demuxers_and_filters_are_listed() {
        let d = parse_demuxers(
            "File formats:\n D. = Demuxing supported\n --\n D  matroska,webm     Matroska / WebM\n  E mp4               MP4\n DE mov,mp4,m4a      QuickTime\n",
        );
        assert!(d.has("matroska") && d.has("webm") && d.has("mov") && d.has("mp4"));
        assert!(d.has("m4a") && d.known());
        let f = parse_filters(
            "Filters:\n  T.. = Timeline support\n ... scale_cuda        V->V       GPU accelerated video resizer\n T.C zscale            V->V       Apply resizing\n ... anull            A->A       Pass audio\n",
        );
        assert!(f.has("scale_cuda") && f.has("zscale") && f.has("anull") && !f.has("libplacebo") && !f.has("T.."));
    }
}
