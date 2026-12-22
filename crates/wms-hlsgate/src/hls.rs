// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading the parts of an HLS playlist the gate cares about: tag attributes, keys, and what a body looks like.

/// One attribute of an HLS tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HlsAttr {
    /// The name, in capitals.
    pub key: String,
    /// The value, without its quotes.
    pub value: String,
    /// The attribute as written.
    pub raw: String,
}

/// Reads `KEY=value,KEY="value, with commas"`. A value can hold words that look like another
/// attribute, such as `IV="METHOD=NONE"`, so looking for those words in the line isn't enough.
pub fn parse_hls_attrs(mut s: &str) -> Vec<HlsAttr> {
    let mut out = Vec::new();
    loop {
        s = s.trim_start_matches([' ', '\t', ',']);
        if s.is_empty() {
            break;
        }
        let b = s.as_bytes();
        let mut i = 0;
        while i < b.len() && b[i] != b'=' && b[i] != b',' {
            i += 1;
        }
        let key = s[..i].trim().to_uppercase();
        if i == b.len() || b[i] == b',' {
            out.push(HlsAttr { key, value: String::new(), raw: s[..i].to_owned() });
            s = &s[i..];
            continue;
        }
        let mut j = i + 1;
        let value;
        if j < b.len() && b[j] == b'"' {
            match s[j + 1..].find('"') {
                None => {
                    value = &s[j + 1..];
                    j = b.len();
                }
                Some(end) => {
                    value = &s[j + 1..j + 1 + end];
                    j += end + 2;
                }
            }
        } else {
            let start = j;
            while j < b.len() && b[j] != b',' {
                j += 1;
            }
            value = &s[start..j];
        }
        out.push(HlsAttr { key, value: value.to_owned(), raw: s[..j].to_owned() });
        s = &s[j..];
    }
    out
}

/// Says why a key line means a stream can't be played, or `None`. Only `METHOD=NONE`, said plainly
/// and with nothing else claiming otherwise, means no key.
pub fn hls_key_protection(line: &str) -> Option<&'static str> {
    let rest = line.split_once(':').map_or("", |(_, r)| r);
    let (mut none, mut encrypted, mut drm) = (false, false, false);
    for a in parse_hls_attrs(rest) {
        match a.key.as_str() {
            "METHOD" => match a.value.to_uppercase().as_str() {
                "NONE" => none = true,
                "SAMPLE-AES" | "SAMPLE-AES-CTR" | "SAMPLE-AES-CENC" => {
                    encrypted = true;
                    drm = true;
                }
                _ => encrypted = true,
            },
            "KEYFORMAT" => drm = true,
            _ => {}
        }
    }
    if none && !encrypted {
        None
    } else if drm {
        Some("its HLS playlist uses DRM")
    } else {
        Some("its HLS playlist is encrypted")
    }
}

const BOM: &[u8] = b"\xef\xbb\xbf";

fn trim_start_ws(b: &[u8]) -> &[u8] {
    let n = b.iter().take_while(|c| matches!(c, b' ' | b'\t' | b'\r' | b'\n')).count();
    &b[n..]
}

fn without_bom(b: &[u8]) -> &[u8] {
    b.strip_prefix(BOM).unwrap_or(b)
}

/// Whether a body starts as an HLS playlist.
pub fn looks_like_hls(b: &[u8]) -> bool {
    trim_start_ws(without_bom(b)).starts_with(b"#EXTM3U")
}

/// Text a demuxer could follow to somewhere else, handed over as a segment.
pub fn looks_like_manifest(b: &[u8]) -> bool {
    let t = trim_start_ws(without_bom(b));
    [&b"#EXT"[..], b"ffconcat", b"<", b"[Script Info]", b"file ", b"file\t"].iter().any(|p| t.starts_with(p))
}

/// The tags a live stream needs that name no address. Whatever else a playlist holds stays out:
/// FFmpeg has no use for the others it knows, and what it doesn't know has no business in a
/// playlist it reads.
pub fn keeps_tag(line: &str) -> bool {
    let tag = line.split_once(':').map_or(line, |(t, _)| t);
    matches!(
        tag,
        "#EXTM3U"
            | "#EXTINF"
            | "#EXT-X-VERSION"
            | "#EXT-X-TARGETDURATION"
            | "#EXT-X-MEDIA-SEQUENCE"
            | "#EXT-X-DISCONTINUITY"
            | "#EXT-X-DISCONTINUITY-SEQUENCE"
            | "#EXT-X-ENDLIST"
            | "#EXT-X-PLAYLIST-TYPE"
            | "#EXT-X-PROGRAM-DATE-TIME"
            | "#EXT-X-INDEPENDENT-SEGMENTS"
            | "#EXT-X-START"
            | "#EXT-X-BYTERANGE"
            | "#EXT-X-ALLOW-CACHE"
    )
}

/// The ending of the final path element, with its dot, as Go's `path.Ext` has it.
pub(crate) fn path_ext(s: &str) -> &str {
    let last = s.rsplit('/').next().unwrap_or(s);
    last.rfind('.').map_or("", |i| &last[i..])
}

pub(crate) fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{feff}').unwrap_or(s)
}
