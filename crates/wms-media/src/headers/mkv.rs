// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Matroska and WebM: the segment's info, tracks, chapters and tags. Clusters are never read.

use std::collections::BTreeMap;

use super::{MAX_BLOCK, Src, gcd, h264, pixel_format, primaries_name, simple_layout, transfer_name};
use crate::describe::normalize_language;
use crate::info::{AudioFacts, Chapter, MediaInfo, Stereo3d, StreamInfo, StreamKind, VideoFacts};

const ID_SEGMENT: u32 = 0x1853_8067;
const ID_SEEKHEAD: u32 = 0x114D_9B74;
const ID_INFO: u32 = 0x1549_A966;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_CHAPTERS: u32 = 0x1043_A770;
const ID_TAGS: u32 = 0x1254_C367;
const ID_ATTACHMENTS: u32 = 0x1941_A469;
const ID_CLUSTER: u32 = 0x1F43_B675;

/// An element's id (with its length marker, as the specification writes it) and its size; `None` size is unknown.
fn header(b: &[u8]) -> Option<(u32, Option<u64>, usize)> {
    let first = *b.first()?;
    let idlen = first.leading_zeros() as usize + 1;
    if idlen > 4 || b.len() < idlen + 1 {
        return None;
    }
    let id = b[..idlen].iter().fold(0u32, |a, &x| (a << 8) | x as u32);
    let s0 = b[idlen];
    let slen = s0.leading_zeros() as usize + 1;
    if slen > 8 || b.len() < idlen + slen {
        return None;
    }
    let mut size = (s0 as u64) & (0xFFu64 >> slen);
    let mut all_ones = size == (0xFFu64 >> slen);
    for &x in &b[idlen + 1..idlen + slen] {
        size = (size << 8) | x as u64;
        all_ones &= x == 0xFF;
    }
    Some((id, if all_ones { None } else { Some(size) }, idlen + slen))
}

/// The children of a master element held in memory. `None` if one is cut off or of unknown size.
fn children(mut b: &[u8]) -> Option<Vec<(u32, &[u8])>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        let (id, size, hl) = header(b)?;
        let end = hl.checked_add(usize::try_from(size?).ok()?)?;
        out.push((id, b.get(hl..end)?));
        b = &b[end..];
    }
    Some(out)
}

fn uint(b: &[u8]) -> Option<u64> {
    (b.len() <= 8).then(|| b.iter().fold(0u64, |a, &x| (a << 8) | x as u64))
}

fn float(b: &[u8]) -> Option<f64> {
    match b.len() {
        4 => Some(f32::from_be_bytes(b.try_into().ok()?) as f64),
        8 => Some(f64::from_be_bytes(b.try_into().ok()?)),
        0 => Some(0.0),
        _ => None,
    }
}

fn text(b: &[u8]) -> Option<String> {
    Some(std::str::from_utf8(b).ok()?.trim_end_matches('\0').to_string())
}

pub(super) fn read(src: &mut Src) -> Option<MediaInfo> {
    // The EBML header: only Matroska and WebM.
    let head = src.read_upto(0, 64)?;
    let (id, size, hl) = header(&head)?;
    if id != 0x1A45_DFA3 {
        return None;
    }
    let ebml = src.read_at(hl as u64, size?)?;
    let doc = children(&ebml)?.into_iter().find(|(i, _)| *i == 0x4282).and_then(|(_, b)| text(b))?;
    if doc != "matroska" && doc != "webm" {
        return None;
    }
    let seg_at = hl as u64 + size?;
    let h = src.read_upto(seg_at, 16)?;
    let (id, seg_size, hl) = header(&h)?;
    if id != ID_SEGMENT {
        return None;
    }
    let data = seg_at + hl as u64;
    let seg_end = seg_size.map_or(src.len, |s| (data + s).min(src.len));

    // Walk the top-level elements up to the first cluster, noting where the ones that matter are.
    let mut at: BTreeMap<u32, (u64, u64)> = BTreeMap::new(); // id -> (body offset, size)
    let mut seeks: BTreeMap<u32, u64> = BTreeMap::new();
    let mut pos = data;
    for _ in 0..200 {
        if pos >= seg_end {
            break;
        }
        let Some(h) = src.read_upto(pos, 16) else { break };
        let (id, size, hl) = header(&h)?;
        if id == ID_CLUSTER {
            break;
        }
        let size = size?;
        let body = pos + hl as u64;
        match id {
            ID_SEEKHEAD => {
                let b = src.read_at(body, size.min(MAX_BLOCK))?;
                for (sid, sb) in children(&b)? {
                    if sid != 0x4DBB {
                        continue;
                    }
                    let (mut target, mut p) = (None, None);
                    for (k, v) in children(sb)? {
                        match k {
                            0x53AB => target = uint(v).map(|v| v as u32),
                            0x53AC => p = uint(v),
                            _ => {}
                        }
                    }
                    if let (Some(t), Some(p)) = (target, p) {
                        seeks.insert(t, data + p);
                    }
                }
            }
            ID_INFO | ID_TRACKS | ID_CHAPTERS | ID_TAGS | ID_ATTACHMENTS => {
                at.insert(id, (body, size));
            }
            _ => {}
        }
        pos = body.checked_add(size)?;
    }
    // Elements the cluster side of the file holds (tags and chapters are often last): find them by the seek head.
    for id in [ID_INFO, ID_TRACKS, ID_CHAPTERS, ID_TAGS, ID_ATTACHMENTS] {
        if let std::collections::btree_map::Entry::Vacant(slot) = at.entry(id)
            && let Some(&p) = seeks.get(&id)
        {
            let h = src.read_upto(p, 16)?;
            let (got, size, hl) = header(&h)?;
            if got != id {
                return None;
            }
            slot.insert((p + hl as u64, size?));
        }
    }
    if at.contains_key(&ID_ATTACHMENTS) {
        return None; // fonts, covers: ffprobe turns them into streams
    }
    let (info_at, info_size) = *at.get(&ID_INFO)?;
    let (tracks_at, tracks_size) = *at.get(&ID_TRACKS)?;
    if info_size > 1 << 16 {
        return None;
    }

    let info_b = src.read_at(info_at, info_size)?;
    let (mut scale, mut duration, mut title) = (1_000_000u64, None, None);
    for (id, b) in children(&info_b)? {
        match id {
            0x2AD7B1 => scale = uint(b)?,
            0x4489 => duration = float(b),
            0x7BA9 => title = text(b),
            _ => {}
        }
    }
    let duration_ms = (duration? * scale as f64 / 1e6).round();
    if !(duration_ms.is_finite() && duration_ms > 0.0) {
        return None;
    }

    let tracks_b = src.read_at(tracks_at, tracks_size)?;
    let mut streams = Vec::new();
    for (id, b) in children(&tracks_b)? {
        if id == 0xAE {
            streams.push(track(b, streams.len() as u32)?);
        }
    }
    if streams.is_empty() {
        return None;
    }

    let mut tags = BTreeMap::new();
    if let Some(t) = title.filter(|t| !t.is_empty()) {
        tags.insert("title".to_string(), t);
    }
    if let Some(&(p, s)) = at.get(&ID_TAGS) {
        global_tags(&src.read_at(p, s)?, &mut tags)?;
    }
    let mut chapters = Vec::new();
    if let Some(&(p, s)) = at.get(&ID_CHAPTERS) {
        chapters = read_chapters(&src.read_at(p, s)?)?;
    }
    Some(MediaInfo {
        container: "matroska,webm".into(),
        duration_ms: Some(duration_ms as i64),
        bitrate: None,
        size: None,
        tags,
        streams,
        chapters,
        encrypted: false,
    })
}

fn global_tags(b: &[u8], out: &mut BTreeMap<String, String>) -> Option<()> {
    for (id, tag) in children(b)? {
        if id != 0x7373 {
            continue;
        }
        let parts = children(tag)?;
        // A tag about one track, chapter or file is not about the whole.
        let targets = match parts.iter().find(|(i, _)| *i == 0x63C0) {
            Some((_, t)) => Some(children(t)?),
            None => None,
        };
        if targets.is_some_and(|t| t.iter().any(|(i, _)| matches!(*i, 0x63C5 | 0x63C4 | 0x63C9 | 0x63C6))) {
            continue;
        }
        for (id, simple) in parts {
            if id != 0x67C8 {
                continue;
            }
            let (mut name, mut value) = (None, None);
            for (k, v) in children(simple)? {
                match k {
                    0x45A3 => name = text(v),
                    0x4487 => value = text(v),
                    0x67C8 => return None, // nested tags are named by their parents: not read
                    _ => {}
                }
            }
            if let (Some(n), Some(v)) = (name, value) {
                out.entry(n.to_ascii_lowercase()).or_insert(v);
            }
        }
    }
    Some(())
}

fn read_chapters(b: &[u8]) -> Option<Vec<Chapter>> {
    let editions: Vec<_> = children(b)?.into_iter().filter(|(i, _)| *i == 0x45B9).collect();
    if editions.len() > 1 {
        return None;
    }
    let mut out = Vec::new();
    let Some((_, edition)) = editions.first() else { return Some(out) };
    for (id, atom) in children(edition)? {
        if id != 0xB6 {
            continue;
        }
        let (mut start, mut end, mut title) = (None, None, None);
        for (k, v) in children(atom)? {
            match k {
                0x91 => start = uint(v),
                0x92 => end = uint(v),
                0x80 => title = children(v)?.into_iter().find(|(i, _)| *i == 0x85).and_then(|(_, t)| text(t)),
                0xB6 => return None, // nested chapters
                _ => {}
            }
        }
        out.push(Chapter {
            start_ms: (start? as f64 / 1e6).round() as i64,
            end_ms: (end? as f64 / 1e6).round() as i64,
            title: title.filter(|t| !t.is_empty()),
        });
    }
    out.sort_by_key(|c| c.start_ms);
    Some(out)
}

fn track(b: &[u8], index: u32) -> Option<StreamInfo> {
    let (mut kind, mut codec_id, mut private) = (None, None, None::<&[u8]>);
    let (mut language, mut ietf, mut name) = (None::<String>, None::<String>, None::<String>);
    let (mut flag_default, mut forced, mut hearing, mut visual, mut descriptions) = (true, false, false, false, false);
    let mut commented = false;
    let (mut video, mut audio) = (None::<&[u8]>, None::<&[u8]>);
    for (id, v) in children(b)? {
        match id {
            0x83 => kind = uint(v),
            0x86 => codec_id = text(v),
            0x63A2 => private = Some(v),
            0x22B59C => language = text(v),
            0x22B59D => ietf = text(v),
            0x536E => name = text(v),
            0x88 => flag_default = uint(v)? != 0,
            0x55AA => forced = uint(v)? != 0,
            0x55AB => hearing = uint(v)? != 0,
            0x55AC => visual = uint(v)? != 0,
            0x55AD => descriptions = uint(v)? != 0,
            0x55AF => commented = uint(v)? != 0,
            0xE0 => video = Some(v),
            0xE1 => audio = Some(v),
            // Compression or encryption of the data, block additions (Dolby Vision): ffprobe knows.
            0x6D80 | 0x41E4 => return None,
            _ => {}
        }
    }
    let codec_id = codec_id?;
    // The language: the IETF tag when there is one (as FFmpeg does), else the old one, else Matroska's default.
    let lang = ietf.or(language).unwrap_or_else(|| "eng".to_string());
    let mut s = StreamInfo {
        index,
        kind: StreamKind::Data,
        codec: String::new(),
        codec_tag: "[0][0][0][0]".into(), // as ffprobe writes a stream with no tag
        profile: None,
        level: None,
        bitrate: None,
        language: normalize_language(&lang),
        title: name.filter(|n| !n.is_empty()),
        default: flag_default,
        forced,
        accessibility: hearing || visual || descriptions,
        hearing_impaired: hearing,
        commentary: commented,
        video: None,
        audio: None,
        filename: None,
    };
    match kind? {
        1 => {
            s.kind = StreamKind::Video;
            video_track(&codec_id, private?, video?, &mut s)?;
        }
        2 => {
            s.kind = StreamKind::Audio;
            audio_track(&codec_id, private, audio?, &mut s)?;
        }
        17 => {
            s.kind = StreamKind::Subtitle;
            s.codec = match codec_id.as_str() {
                "S_TEXT/UTF8" => "subrip",
                "S_TEXT/ASS" | "S_TEXT/SSA" => "ass",
                "S_TEXT/WEBVTT" => "webvtt",
                "S_HDMV/PGS" => "hdmv_pgs_subtitle",
                "S_VOBSUB" => "dvd_subtitle",
                _ => return None,
            }
            .to_string();
        }
        _ => return None,
    }
    Some(s)
}

fn video_track(codec_id: &str, private: &[u8], v: &[u8], s: &mut StreamInfo) -> Option<()> {
    let (mut w, mut h, mut dw, mut dh, mut unit) = (0u64, 0u64, None, None, 0u64);
    let (mut stereo, mut colour, mut interlaced, mut field_order) = (0u64, None::<&[u8]>, 0u64, 0u64);
    for (id, b) in children(v)? {
        match id {
            0xB0 => w = uint(b)?,
            0xBA => h = uint(b)?,
            0x54B0 => dw = uint(b),
            0x54BA => dh = uint(b),
            0x54B2 => unit = uint(b)?,
            0x53B8 => stereo = uint(b)?,
            0x55B0 => colour = Some(b),
            0x9A => interlaced = uint(b)?,
            0x9D => field_order = uint(b)?,
            0x53C0 | 0x53B9 | 0x53BB | 0x53B5 => {} // alpha mode and the like leave the picture as it is
            _ => {}
        }
    }
    if w == 0 || h == 0 || unit > 3 || interlaced == 1 || !matches!(field_order, 0 | 2) {
        return None;
    }
    let (mut transfer, mut primaries, mut range) = (None::<u8>, None::<u8>, None::<u64>);
    if let Some(c) = colour {
        for (id, b) in children(c)? {
            match id {
                0x55BA => transfer = Some(uint(b)? as u8),
                0x55BB => primaries = Some(uint(b)? as u8),
                0x55B9 => range = uint(b),
                0x55D0 | 0x55BC | 0x55BD => return None, // mastering display or light level: HDR, ffprobe's
                _ => {}
            }
        }
    }
    if matches!(transfer, Some(16 | 18)) || range == Some(2) {
        return None;
    }
    let stereo_mode = match stereo {
        0 => None,
        1 | 8 => Some(Stereo3d::SideBySide),
        2 | 3 => Some(Stereo3d::TopBottom),
        _ => return None,
    };
    let mut facts = VideoFacts { width: w as u32, height: h as u32, ..VideoFacts::default() };
    facts.stereo = stereo_mode;
    if let (Some(dw), Some(dh)) = (dw, dh) {
        let (a, b) = (dw * h, dh * w);
        if a != b && a > 0 && b > 0 {
            let g = gcd(a, b);
            facts.sample_aspect = Some(format!("{}:{}", a / g, b / g));
        }
    }
    let mut container_transfer = transfer.and_then(transfer_name).map(str::to_string);
    let mut container_primaries = primaries.and_then(primaries_name).map(str::to_string);
    if transfer.is_some_and(|t| t != 2) && container_transfer.is_none()
        || primaries.is_some_and(|p| p != 2) && container_primaries.is_none()
    {
        return None;
    }
    match codec_id {
        "V_MPEG4/ISO/AVC" => {
            let sps = h264::parse_sps(h264::avcc_sps(private)?)?;
            if !sps.frame_mbs_only || sps.full_range {
                return None;
            }
            s.codec = "h264".into();
            s.profile = Some(sps.profile_name()?.to_string());
            s.level = Some(sps.level_idc as i32);
            facts.bit_depth = Some(sps.bit_depth);
            facts.pixel_format = Some(pixel_format(sps.chroma_format_idc, sps.bit_depth)?);
            let st = sps.transfer.and_then(transfer_name).map(str::to_string);
            let pr = sps.primaries.and_then(primaries_name).map(str::to_string);
            if matches!(sps.transfer, Some(16 | 18))
                || (container_transfer.is_some() && st.is_some() && container_transfer != st)
            {
                return None;
            }
            container_transfer = container_transfer.or(st);
            container_primaries = container_primaries.or(pr);
            if let Some((a, b)) = sps.sar.filter(|(a, b)| a != b) {
                let g = gcd(a as u64, b as u64);
                let own = format!("{}:{}", a as u64 / g, b as u64 / g);
                match &facts.sample_aspect {
                    None => facts.sample_aspect = Some(own),
                    Some(c) if *c == own => {}
                    Some(_) => return None,
                }
            }
        }
        "V_MPEGH/ISO/HEVC" => {
            // Colour is in a part of the stream a header reader doesn't read: only when the container says it.
            if colour.is_none() || private.len() < 23 || private[0] != 1 {
                return None;
            }
            let (idc, chroma, depth) = (private[1] & 0x1F, (private[16] & 3) as u32, (private[17] & 7) + 8);
            if (private[18] & 7) + 8 != depth {
                return None;
            }
            s.codec = "hevc".into();
            s.profile = Some(
                match idc {
                    1 => "Main",
                    2 => "Main 10",
                    3 => "Main Still Picture",
                    4 => "Rext",
                    _ => return None,
                }
                .to_string(),
            );
            s.level = Some(private[12] as i32);
            facts.bit_depth = Some(depth);
            facts.pixel_format = Some(pixel_format(chroma, depth)?);
        }
        _ => return None,
    }
    facts.color_transfer = container_transfer;
    facts.color_primaries = container_primaries;
    facts.color_range = Some("tv".into());
    s.video = Some(facts);
    Some(())
}

fn audio_track(codec_id: &str, private: Option<&[u8]>, a: &[u8], s: &mut StreamInfo) -> Option<()> {
    let (mut rate, mut channels, mut depth, mut output) = (8000.0, 1u64, None::<u64>, false);
    for (id, b) in children(a)? {
        match id {
            0xB5 => rate = float(b)?,
            0x78B5 => output = true,
            0x9F => channels = uint(b)?,
            0x6264 => depth = uint(b),
            _ => {}
        }
    }
    if output || channels == 0 || !(1.0..=768_000.0).contains(&rate) || rate.fract() != 0.0 {
        return None;
    }
    let mut facts = AudioFacts {
        channels: channels as u32,
        sample_rate: Some(rate as u32),
        layout: simple_layout(channels as u32),
        ..AudioFacts::default()
    };
    let codec = if let Some(pcm) = codec_id.strip_prefix("A_PCM/") {
        let d = depth?;
        facts.bit_depth = Some(d as u8);
        facts.layout = None; // FFmpeg names none for raw sound in Matroska
        match (pcm, d) {
            ("INT/LIT", 8) => "pcm_u8",
            ("INT/LIT", 16) => "pcm_s16le",
            ("INT/LIT", 24) => "pcm_s24le",
            ("INT/LIT", 32) => "pcm_s32le",
            ("FLOAT/IEEE", 32) => "pcm_f32le",
            _ => return None,
        }
    } else {
        match codec_id {
            id if id.starts_with("A_AAC") => {
                let (profile, _, _) = super::mp4::aac_config(private?)?;
                s.profile = Some(profile.to_string());
                "aac"
            }
            "A_AC3" => "ac3",
            "A_OPUS" => "opus",
            "A_VORBIS" => "vorbis",
            "A_MPEG/L3" => "mp3",
            "A_MPEG/L2" => "mp2",
            "A_FLAC" => {
                let p = private?;
                let info = super::flac::stream_info(p.strip_prefix(b"fLaC")?.get(4..)?)?;
                facts.bit_depth = Some(info.bits);
                "flac"
            }
            _ => return None, // E-AC-3, TrueHD, DTS (object sound), and the rest
        }
    };
    s.codec = codec.into();
    s.audio = Some(facts);
    Some(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn element_headers() {
        // Segment with an unknown size, an EBMLVoid of 3 bytes.
        assert_eq!(
            header(&[0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]),
            Some((ID_SEGMENT, None, 12))
        );
        assert_eq!(header(&[0xEC, 0x83]), Some((0xEC, Some(3), 2)));
        assert_eq!(header(&[0xEC]), None);
        assert_eq!(header(&[0x00, 0x00]), None);
    }

    #[test]
    fn cut_off_masters_are_none() {
        assert!(children(&[0xAE, 0x85, 1, 2]).is_none());
        assert!(children(&[0xAE, 0x81, 1]).is_some());
    }
}
