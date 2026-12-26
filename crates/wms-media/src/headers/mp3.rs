// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! MP3: the ID3v2 tag, then the first frame (and the Xing, Info or VBRI header in it, for the length).

use std::collections::BTreeMap;

use super::flac::{cover_stream, id3_len};
use super::{Src, image_size};
use crate::describe::normalize_language;
use crate::info::{AudioFacts, MediaInfo, StreamInfo, StreamKind};

struct Frame {
    version: u8, // 1, 2, or 25
    bitrate: u32,
    rate: u32,
    channels: u32,
    len: usize,
    crc: bool,
}

impl Frame {
    fn samples(&self) -> u32 {
        if self.version == 1 { 1152 } else { 576 }
    }
}

fn frame_at(b: &[u8]) -> Option<Frame> {
    if b.len() < 4 || b[0] != 0xFF || b[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = match (b[1] >> 3) & 3 {
        3 => 1,
        2 => 2,
        0 => 25,
        _ => return None,
    };
    if (b[1] >> 1) & 3 != 1 {
        return None; // layer III only
    }
    let bi = (b[2] >> 4) as usize;
    let si = ((b[2] >> 2) & 3) as usize;
    if bi == 0 || bi == 15 || si == 3 {
        return None;
    }
    const V1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const V2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let bitrate = if version == 1 { V1[bi] } else { V2[bi] } * 1000;
    let rate = [[44100, 48000, 32000], [22050, 24000, 16000], [11025, 12000, 8000]][match version {
        1 => 0,
        2 => 1,
        _ => 2,
    }][si];
    let pad = ((b[2] >> 1) & 1) as usize;
    let len = (if version == 1 { 144 } else { 72 }) * bitrate as usize / rate as usize + pad;
    Some(Frame { version, bitrate, rate, channels: if b[3] >> 6 == 3 { 1 } else { 2 }, len, crc: b[1] & 1 == 0 })
}

fn synchsafe(b: &[u8]) -> usize {
    b.iter().fold(0usize, |a, &x| (a << 7) | (x & 0x7F) as usize)
}

pub(super) fn read(src: &mut Src) -> Option<MediaInfo> {
    let mut tags = BTreeMap::new();
    let mut cover = None;
    let mut audio_at = 0;
    if let Some(n) = id3_len(&src.read_upto(0, 10)?) {
        let head = src.read_at(0, 10)?;
        if head[5] & 0xC0 != 0 {
            return None; // unsynchronised or with an extended header: not read
        }
        let body = src.read_at(10, n.checked_sub(10)?.min(src.len.saturating_sub(10)))?;
        id3(&body, head[3], &mut tags, &mut cover)?;
        audio_at = n;
    }
    // The first frame, which two in a row must confirm.
    let chunk = src.read_upto(audio_at, 64 << 10)?;
    let mut i = 0;
    let (frame, first) = loop {
        let f = chunk.get(i..).and_then(frame_at);
        if let Some(f) = f {
            let next = chunk.get(i + f.len..).and_then(frame_at);
            if next.is_some_and(|n| n.rate == f.rate && n.version == f.version) {
                break (f, i);
            }
        }
        i += 1;
        if i + 4 > chunk.len() {
            return None;
        }
    };
    // Xing or Info after the side information, VBRI always 32 bytes in.
    let side = match (frame.version == 1, frame.channels == 1) {
        (true, true) => 17,
        (true, false) => 32,
        (false, true) => 9,
        (false, false) => 17,
    };
    let at = first + 4 + if frame.crc { 2 } else { 0 } + side;
    let tag = chunk.get(at..at + 8);
    let mut frames = None;
    let mut vbr = false;
    if let Some(t) = tag.filter(|t| &t[..4] == b"Xing" || &t[..4] == b"Info") {
        vbr = &t[..4] == b"Xing";
        if t[7] & 1 != 0 {
            frames = chunk.get(at + 8..at + 12).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as u64);
        }
    } else if let Some(t) = chunk.get(first + 36..first + 54).filter(|t| &t[..4] == b"VBRI") {
        vbr = true;
        frames = Some(u32::from_be_bytes([t[14], t[15], t[16], t[17]]) as u64);
    }
    let duration_ms = match frames {
        Some(n) if n > 0 => (n as f64 * frame.samples() as f64 * 1000.0 / frame.rate as f64).round() as i64,
        _ if vbr => return None,
        _ => {
            // A constant bit rate: the sound's bytes over its rate, leaving out an ID3v1 tag at the end.
            let end = if src.len >= 128 && src.read_at(src.len - 128, 3)? == b"TAG" { src.len - 128 } else { src.len };
            ((end.checked_sub(audio_at + first as u64)? as f64) * 8000.0 / frame.bitrate as f64).round() as i64
        }
    };
    let mut streams = vec![StreamInfo {
        index: 0,
        kind: StreamKind::Audio,
        codec: "mp3".into(),
        codec_tag: "[0][0][0][0]".into(),
        profile: None,
        level: None,
        bitrate: (!vbr).then_some(frame.bitrate as i64),
        language: None,
        title: None,
        default: false,
        forced: false,
        accessibility: false,
        hearing_impaired: false,
        commentary: false,
        video: None,
        audio: Some(AudioFacts {
            channels: frame.channels,
            layout: super::simple_layout(frame.channels),
            sample_rate: Some(frame.rate),
            ..AudioFacts::default()
        }),
        filename: None,
    }];
    if let Some((codec, w, h)) = cover {
        streams.push(cover_stream(1, codec, w, h));
    }
    let _ = normalize_language;
    Some(MediaInfo {
        container: "mp3".into(),
        duration_ms: Some(duration_ms),
        bitrate: None,
        size: None,
        tags,
        streams,
        chapters: Vec::new(),
        encrypted: false,
    })
}

fn id3(
    body: &[u8],
    major: u8,
    tags: &mut BTreeMap<String, String>,
    cover: &mut Option<(&'static str, u32, u32)>,
) -> Option<()> {
    let (idlen, hdr) = match major {
        2 => (3, 6),
        3 | 4 => (4, 10),
        _ => return None,
    };
    let mut at = 0;
    while at + hdr <= body.len() && body[at] != 0 {
        let id = std::str::from_utf8(&body[at..at + idlen]).ok()?;
        let size = match major {
            2 => (body[at + 3] as usize) << 16 | (body[at + 4] as usize) << 8 | body[at + 5] as usize,
            3 => u32::from_be_bytes(body[at + 4..at + 8].try_into().ok()?) as usize,
            _ => synchsafe(&body[at + 4..at + 8]),
        };
        if major != 2 && body[at + 9] & 0x0F != 0 {
            return None; // compressed, encrypted, grouped or unsynchronised frame
        }
        let data = body.get(at + hdr..at.checked_add(hdr)?.checked_add(size)?)?;
        at += hdr + size;
        let key = match id {
            "TIT2" | "TT2" => "title",
            "TPE1" | "TP1" => "artist",
            "TALB" | "TAL" => "album",
            "TPE2" | "TP2" => "album_artist",
            "TDRC" | "TYER" | "TYE" => "date",
            "TRCK" | "TRK" => "track",
            "TPOS" | "TPA" => "disc",
            "TCON" | "TCO" => "genre",
            "TCOM" | "TCM" => "composer",
            "TSSE" | "TSS" => "encoder",
            "TCOP" | "TCR" => "copyright",
            "TPUB" | "TPB" => "publisher",
            "APIC" | "PIC" => {
                if cover.is_some() {
                    return None;
                }
                *cover = Some(apic(data, major)?);
                continue;
            }
            "COMM" | "COM" => {
                let t = comment(data)?;
                if !t.is_empty() {
                    tags.entry("comment".into()).or_insert(t);
                }
                continue;
            }
            _ => continue,
        };
        let t = decode(data)?;
        if !t.is_empty() {
            tags.entry(key.into()).or_insert(t);
        }
    }
    Some(())
}

fn text_bytes(enc: u8, b: &[u8]) -> Option<String> {
    let s = match enc {
        0 => b.iter().map(|&c| c as char).collect::<String>(),
        3 => String::from_utf8(b.to_vec()).ok()?,
        1 | 2 => {
            let (big, rest) = match (enc, b) {
                (1, [0xFF, 0xFE, r @ ..]) => (false, r),
                (1, [0xFE, 0xFF, r @ ..]) => (true, r),
                (2, r) => (true, r),
                _ => return None,
            };
            let units: Vec<u16> = rest
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| if big { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) })
                .collect();
            String::from_utf16(&units).ok()?
        }
        _ => return None,
    };
    let s = s.trim_end_matches('\0');
    // Several values in one frame are joined by FFmpeg in its own way: left to ffprobe.
    (!s.contains('\0')).then(|| s.to_string())
}

fn decode(data: &[u8]) -> Option<String> {
    let (&enc, rest) = data.split_first()?;
    text_bytes(enc, rest)
}

/// The end of a string in the encoding, and where the next thing starts.
fn terminator(enc: u8, b: &[u8]) -> Option<(usize, usize)> {
    if enc == 1 || enc == 2 {
        let i = b.as_chunks::<2>().0.iter().position(|c| *c == [0, 0])?;
        Some((i * 2, i * 2 + 2))
    } else {
        let i = b.iter().position(|&c| c == 0)?;
        Some((i, i + 1))
    }
}

fn comment(data: &[u8]) -> Option<String> {
    let (&enc, rest) = data.split_first()?;
    let rest = rest.get(3..)?; // the language
    let (_, next) = terminator(enc, rest)?; // the short description
    text_bytes(enc, &rest[next..])
}

fn apic(data: &[u8], major: u8) -> Option<(&'static str, u32, u32)> {
    let (&enc, rest) = data.split_first()?;
    let rest = if major == 2 {
        rest.get(3..)? // a three-letter image format
    } else {
        let end = rest.iter().position(|&c| c == 0)?;
        &rest[end + 1..]
    };
    let rest = rest.get(1..)?; // picture type
    let (_, next) = terminator(enc, rest)?;
    let (w, h, codec) = image_size(&rest[next..])?;
    Some((codec, w, h))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn frame_header_of_a_64k_mono_file() {
        // MPEG-1 layer III, 64 kbit/s, 44.1 kHz, mono.
        let f = frame_at(&[0xFF, 0xFB, 0x50, 0xC4]).unwrap();
        assert_eq!((f.bitrate, f.rate, f.channels, f.len), (64000, 44100, 1, 208));
        assert!(frame_at(&[0xFF, 0xFD, 0x50, 0xC4]).is_none(), "layer II");
        assert!(frame_at(&[0xFF, 0xFB, 0xF8, 0xC4]).is_none());
    }

    #[test]
    fn text_frames() {
        assert_eq!(decode(b"\x00Song\0").as_deref(), Some("Song"));
        assert_eq!(decode(b"\x03Caf\xC3\xA9").as_deref(), Some("Caf\u{e9}"));
        assert_eq!(decode(b"\x01\xFF\xFEA\0B\0").as_deref(), Some("AB"));
        assert_eq!(decode(b"\x03a\0b"), None);
    }
}
