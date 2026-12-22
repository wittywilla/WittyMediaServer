// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which codec a playlist's picture is in, so that a change of it while the stream plays is noticed: what reads the
//! stream has to start over. A master playlist says it in `CODECS`; a segment says it in its own tables.

use std::collections::HashMap;

use wms_mpegts::{PacketProcessor, Steady};

/// A picture codec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codec {
    Mpeg2,
    H264,
    Hevc,
    Av1,
}

/// The fourccs that name a picture's codec, in `CODECS` and in an MP4's sample entries.
const NAMED: [(&str, Codec); 5] =
    [("avc1", Codec::H264), ("avc3", Codec::H264), ("hvc1", Codec::Hevc), ("hev1", Codec::Hevc), ("av01", Codec::Av1)];

/// The codec a `CODECS` value names for the picture; None when it names none, or more than one.
pub(crate) fn of_codecs(codecs: &str) -> Option<Codec> {
    let mut found = codecs.split(',').filter_map(|c| {
        let kind = c.trim().split('.').next().unwrap_or_default();
        NAMED.iter().find(|(name, _)| *name == kind).map(|(_, codec)| *codec)
    });
    let first = found.next()?;
    found.all(|c| c == first).then_some(first)
}

/// The codec of the picture of a segment that begins with `head`: from a transport stream's tables, or from an MP4's
/// initialization segment. None when it doesn't say.
pub(crate) fn of_head(head: &[u8]) -> Option<Codec> {
    if head.first() == Some(&0x47) {
        let mut tables = Steady::new();
        tables.push(head, &mut Vec::with_capacity(head.len()));
        return match tables.picture_type()? {
            0x01 | 0x02 => Some(Codec::Mpeg2),
            0x1b => Some(Codec::H264),
            0x24 => Some(Codec::Hevc),
            _ => None,
        };
    }
    let has = |word: &[u8]| head.windows(4).any(|w| w == word);
    if !has(b"moov") {
        return None;
    }
    NAMED.iter().find(|(name, _)| has(name.as_bytes())).map(|(_, codec)| *codec)
}

/// What each media playlist has said of its picture. Playlists are kept apart: the variants of a master may differ.
#[derive(Debug, Default)]
pub(crate) struct Pictures(HashMap<String, (Option<Codec>, Option<Codec>)>);

impl Pictures {
    /// The master names `codec` for `playlist`. True when it named another before.
    pub(crate) fn declared(&mut self, playlist: &str, codec: Codec) -> bool {
        let was = self.0.entry(playlist.to_owned()).or_default().0.replace(codec);
        self.changed(was, codec)
    }

    /// A segment of `playlist` is in `codec`. True when an earlier one was in another.
    pub(crate) fn seen(&mut self, playlist: &str, codec: Codec) -> bool {
        let was = self.0.entry(playlist.to_owned()).or_default().1.replace(codec);
        self.changed(was, codec)
    }

    /// Told once: all that was known is forgotten, as whoever reads starts over.
    fn changed(&mut self, was: Option<Codec>, now: Codec) -> bool {
        let changed = was.is_some_and(|was| was != now);
        if changed {
            self.0.clear();
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_of_codec_is_noticed_once() {
        assert_eq!(of_codecs("avc1.640028,mp4a.40.2"), Some(Codec::H264));
        assert_eq!(of_codecs("mp4a.40.2"), None);
        assert_eq!(of_codecs("avc1.640028,hvc1.1.6.L120"), None);
        assert_eq!(of_head(b"\0\0\0\x08ftyp\0\0\0\x10moov....hvc1"), Some(Codec::Hevc));
        assert_eq!(of_head(b"\0\0\0\x10moofhvc1"), None, "a fragment has no sample entry");
        let mut p = Pictures::default();
        assert!(!p.seen("a", Codec::H264) && !p.seen("b", Codec::Hevc), "playlists are apart");
        assert!(!p.declared("a", Codec::H264));
        assert!(p.seen("a", Codec::Hevc));
        assert!(!p.seen("a", Codec::Hevc), "told once");
        assert!(!p.declared("b", Codec::Hevc) && p.declared("b", Codec::Av1));
    }
}
