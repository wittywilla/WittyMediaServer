// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! FLAC: the stream info block, the Vorbis comments and the cover.

use std::collections::BTreeMap;

use super::{Src, image_size, simple_layout};
use crate::info::{AudioFacts, MediaInfo, StreamInfo, StreamKind, VideoFacts};

pub(crate) struct FlacInfo {
    pub rate: u32,
    pub channels: u32,
    pub bits: u8,
    pub samples: u64,
}

/// The 34 bytes of the stream info block.
pub(crate) fn stream_info(b: &[u8]) -> Option<FlacInfo> {
    let b = b.get(..34)?;
    let packed = u64::from_be_bytes(b[10..18].try_into().ok()?);
    let rate = (packed >> 44) as u32;
    let channels = ((packed >> 41) & 7) as u32 + 1;
    let bits = ((packed >> 36) & 31) as u8 + 1;
    let samples = packed & 0xF_FFFF_FFFF;
    (rate > 0).then_some(FlacInfo { rate, channels, bits, samples })
}

/// The length of an ID3v2 tag at the start, with its 10-byte header.
pub(crate) fn id3_len(head: &[u8]) -> Option<u64> {
    if head.len() < 10 || &head[..3] != b"ID3" || head[6..10].iter().any(|b| b & 0x80 != 0) {
        return None;
    }
    let size = head[6..10].iter().fold(0u64, |a, &b| (a << 7) | b as u64);
    let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
    Some(10 + size + footer)
}

pub(super) fn after_id3_is_flac(src: &mut Src) -> bool {
    let Some(head) = src.read_upto(0, 10) else { return false };
    id3_len(&head).and_then(|n| src.read_upto(n, 4)).is_some_and(|b| b == b"fLaC")
}

pub(super) fn read(src: &mut Src) -> Option<MediaInfo> {
    let mut pos = 0;
    if let Some(n) = id3_len(&src.read_upto(0, 10)?) {
        pos = n;
    }
    if src.read_at(pos, 4)? != b"fLaC" {
        return None;
    }
    pos += 4;
    let (mut info, mut tags, mut cover) = (None, BTreeMap::new(), None);
    for _ in 0..64 {
        let h = src.read_at(pos, 4)?;
        let last = h[0] & 0x80 != 0;
        let kind = h[0] & 0x7F;
        let len = u32::from_be_bytes([0, h[1], h[2], h[3]]) as u64;
        let body = pos + 4;
        match kind {
            0 => info = Some(stream_info(&src.read_at(body, len)?)?),
            4 => comments(&src.read_at(body, len)?, &mut tags)?,
            6 => {
                if cover.is_some() {
                    return None;
                }
                cover = Some(picture(&src.read_at(body, len)?)?);
            }
            _ => {}
        }
        pos = body + len;
        if last {
            break;
        }
    }
    let f = info?;
    if f.samples == 0 {
        return None;
    }
    let mut streams = vec![StreamInfo {
        index: 0,
        kind: StreamKind::Audio,
        codec: "flac".into(),
        codec_tag: "[0][0][0][0]".into(),
        profile: None,
        level: None,
        bitrate: None,
        language: None,
        title: None,
        default: false,
        forced: false,
        accessibility: false,
        hearing_impaired: false,
        commentary: false,
        video: None,
        audio: Some(AudioFacts {
            channels: f.channels,
            layout: simple_layout(f.channels),
            sample_rate: Some(f.rate),
            bit_depth: Some(f.bits),
            ..AudioFacts::default()
        }),
        filename: None,
    }];
    if let Some((codec, w, h)) = cover {
        streams.push(cover_stream(1, codec, w, h));
    }
    Some(MediaInfo {
        container: "flac".into(),
        duration_ms: Some((f.samples as f64 * 1000.0 / f.rate as f64).round() as i64),
        bitrate: None,
        size: None,
        tags,
        streams,
        chapters: Vec::new(),
        encrypted: false,
    })
}

/// A cover as a still picture stream.
pub(crate) fn cover_stream(index: u32, codec: &str, w: u32, h: u32) -> StreamInfo {
    StreamInfo {
        index,
        kind: StreamKind::Video,
        codec: codec.into(),
        codec_tag: "[0][0][0][0]".into(),
        profile: None,
        level: None,
        bitrate: None,
        language: None,
        title: None,
        default: false,
        forced: false,
        accessibility: false,
        hearing_impaired: false,
        commentary: false,
        video: Some(VideoFacts { width: w, height: h, bit_depth: Some(8), still: true, ..VideoFacts::default() }),
        audio: None,
        filename: None,
    }
}

fn comments(b: &[u8], tags: &mut BTreeMap<String, String>) -> Option<()> {
    let mut at = 0usize;
    let u32le = |at: &mut usize| -> Option<usize> {
        let v = u32::from_le_bytes(b.get(*at..*at + 4)?.try_into().ok()?) as usize;
        *at += 4;
        Some(v)
    };
    let vendor = u32le(&mut at)?;
    at = at.checked_add(vendor)?;
    let n = u32le(&mut at)?;
    for _ in 0..n.min(4096) {
        let len = u32le(&mut at)?;
        let entry = std::str::from_utf8(b.get(at..at.checked_add(len)?)?).ok()?;
        at += len;
        if let Some((k, v)) = entry.split_once('=') {
            tags.entry(k.to_ascii_lowercase()).or_insert_with(|| v.to_string());
        }
    }
    Some(())
}

fn picture(b: &[u8]) -> Option<(&'static str, u32, u32)> {
    let u32at = |at: usize| -> Option<usize> { Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize) };
    let mime_len = u32at(4)?;
    let mut at = 8 + mime_len;
    let desc_len = u32at(at)?;
    at += 4 + desc_len + 16;
    let data_len = u32at(at)?;
    let data = b.get(at + 4..at + 4 + data_len)?;
    let (w, h, codec) = image_size(data)?;
    Some((codec, w, h))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn stream_info_fields() {
        let mut b = [0u8; 34];
        // 44100 Hz, 2 channels, 16 bits, 88200 samples.
        let packed: u64 = (44100u64 << 44) | (1 << 41) | (15 << 36) | 88200;
        b[10..18].copy_from_slice(&packed.to_be_bytes());
        let f = stream_info(&b).unwrap();
        assert_eq!((f.rate, f.channels, f.bits, f.samples), (44100, 2, 16, 88200));
        assert!(stream_info(&b[..20]).is_none());
    }

    #[test]
    fn id3_sizes_are_syncsafe() {
        assert_eq!(id3_len(b"ID3\x04\x00\x00\x00\x00\x02\x01"), Some(10 + 257));
        assert_eq!(id3_len(b"ID3\x04\x00\x00\x00\x00\x80\x01"), None);
    }
}
