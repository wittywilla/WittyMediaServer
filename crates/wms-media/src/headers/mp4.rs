// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! MP4 and QuickTime: the `moov` box (movie header, tracks, sample descriptions, tags). Samples are never read.

use std::collections::BTreeMap;

use super::{Src, gcd, h264, pixel_format, primaries_name, simple_layout, transfer_name};
use crate::describe::normalize_language;
use crate::info::{AudioFacts, MediaInfo, StreamInfo, StreamKind, VideoFacts};

const MAX_MOOV: u64 = 24 << 20;

/// One box in memory: its type and what's inside.
struct Boxed<'a> {
    kind: [u8; 4],
    body: &'a [u8],
}

fn boxes(mut b: &[u8]) -> Option<Vec<Boxed<'_>>> {
    let mut out = Vec::new();
    while !b.is_empty() {
        if b.len() < 8 {
            return None;
        }
        let size = u32::from_be_bytes(b[..4].try_into().ok()?) as usize;
        let kind: [u8; 4] = b[4..8].try_into().ok()?;
        let (hl, size) = match size {
            0 => (8, b.len()),
            1 => (16, u64::from_be_bytes(b.get(8..16)?.try_into().ok()?) as usize),
            n => (8, n),
        };
        if size < hl || size > b.len() {
            return None;
        }
        out.push(Boxed { kind, body: &b[hl..size] });
        b = &b[size..];
    }
    Some(out)
}

fn find<'a>(list: &'a [Boxed<'a>], kind: &[u8; 4]) -> Option<&'a [u8]> {
    list.iter().find(|b| &b.kind == kind).map(|b| b.body)
}

fn be32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn be16(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn be64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

pub(super) fn read(src: &mut Src) -> Option<MediaInfo> {
    let mut pos = 0u64;
    let mut moov = None;
    let mut ftyp = None;
    for _ in 0..10_000 {
        if pos + 8 > src.len {
            break;
        }
        let h = src.read_at(pos, 16.min(src.len - pos))?;
        let size32 = be32(&h, 0)? as u64;
        let kind: [u8; 4] = h[4..8].try_into().ok()?;
        let (hl, size) = match size32 {
            0 => (8, src.len - pos),
            1 => (16, be64(&h, 8)?),
            n => (8, n),
        };
        if size < hl || pos + size > src.len {
            return None;
        }
        match &kind {
            b"ftyp" if ftyp.is_none() => ftyp = Some(src.read_at(pos + hl, size - hl)?),
            b"moov" => {
                if size > MAX_MOOV || moov.is_some() {
                    return None;
                }
                moov = Some(src.read_at(pos + hl, size - hl)?);
            }
            b"moof" | b"sidx" => return None, // fragmented
            _ => {}
        }
        pos += size;
    }
    let moov = moov?;
    let top = boxes(&moov)?;
    let mvhd = find(&top, b"mvhd")?;
    let (timescale, duration, creation) = match *mvhd.first()? {
        0 => (be32(mvhd, 12)? as u64, be32(mvhd, 16)? as u64, be32(mvhd, 4)? as u64),
        1 => (be32(mvhd, 20)? as u64, be64(mvhd, 24)?, be64(mvhd, 4)?),
        _ => return None,
    };
    if timescale == 0 || duration == 0 || duration == u32::MAX as u64 {
        return None;
    }
    let mut tags = BTreeMap::new();
    if let Some(f) = ftyp.as_deref() {
        if f.len() < 8 {
            return None;
        }
        tags.insert("major_brand".to_string(), String::from_utf8_lossy(&f[..4]).into_owned());
        tags.insert("minor_version".to_string(), be32(f, 4)?.to_string());
        let brands: String =
            f[8..].as_chunks::<4>().0.iter().map(|c| String::from_utf8_lossy(c).into_owned()).collect();
        tags.insert("compatible_brands".to_string(), brands);
    }
    if creation > 0 {
        tags.insert("creation_time".to_string(), time_text(creation)?);
    }
    let mut streams = Vec::new();
    for b in &top {
        match &b.kind {
            b"mvex" => return None,
            b"trak" => streams.push(trak(b.body, streams.len() as u32)?),
            b"udta" => user_data(b.body, &mut tags)?,
            b"meta" => meta(b.body, &mut tags)?,
            _ => {}
        }
    }
    if streams.is_empty() {
        return None;
    }
    Some(MediaInfo {
        container: "mov,mp4,m4a,3gp,3g2,mj2".into(),
        duration_ms: Some((duration as f64 * 1000.0 / timescale as f64).round() as i64),
        bitrate: None,
        size: None,
        tags,
        streams,
        chapters: Vec::new(),
        encrypted: false,
    })
}

/// Seconds since 1904 as FFmpeg shows them: 2024-01-01T00:00:00.000000Z.
fn time_text(secs_1904: u64) -> Option<String> {
    let unix = secs_1904 as i64 - 2_082_844_800;
    let (days, rem) = (unix.div_euclid(86400), unix.rem_euclid(86400));
    // Days to a calendar date (civil from days).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    Some(format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000000Z", rem / 3600, rem % 3600 / 60, rem % 60))
}

fn user_data(b: &[u8], tags: &mut BTreeMap<String, String>) -> Option<()> {
    for x in boxes(b)? {
        match &x.kind {
            b"meta" => meta(x.body, tags)?,
            b"chpl" | b"kind" => return None, // chapters, and what a track is for: ffprobe's
            _ => {}
        }
    }
    Some(())
}

fn meta(b: &[u8], tags: &mut BTreeMap<String, String>) -> Option<()> {
    // QuickTime's meta has no version and flags; the ISO one has four bytes of them.
    let inner = if b.get(4..8).is_some_and(|k| k == b"hdlr") { b.get(..)? } else { b.get(4..)? };
    let list = boxes(inner)?;
    let Some(ilst) = find(&list, b"ilst") else { return Some(()) };
    for item in boxes(ilst)? {
        let kind = &item.kind;
        if kind == b"covr" {
            return None;
        }
        let key = match kind {
            [0xA9, b'n', b'a', b'm'] => "title",
            [0xA9, b'A', b'R', b'T'] => "artist",
            b"aART" => "album_artist",
            [0xA9, b'a', b'l', b'b'] => "album",
            [0xA9, b'd', b'a', b'y'] => "date",
            [0xA9, b'g', b'e', b'n'] => "genre",
            [0xA9, b't', b'o', b'o'] => "encoder",
            [0xA9, b'c', b'm', b't'] => "comment",
            [0xA9, b'w', b'r', b't'] => "composer",
            [0xA9, b'g', b'r', b'p'] => "grouping",
            b"desc" => "description",
            b"cprt" => "copyright",
            b"trkn" | b"disk" => {
                let data = find(&boxes(item.body)?, b"data").map(<[u8]>::to_vec)?;
                let (n, of) = (be16(&data, 10)?, be16(&data, 12)?);
                let name = if kind == b"trkn" { "track" } else { "disc" };
                tags.entry(name.into()).or_insert(if of > 0 { format!("{n}/{of}") } else { n.to_string() });
                continue;
            }
            _ => continue,
        };
        let inner = boxes(item.body)?;
        let data = find(&inner, b"data")?;
        if be32(data, 0)? & 0xFF_FFFF != 1 {
            return None; // not UTF-8 text
        }
        let value = std::str::from_utf8(data.get(8..)?).ok()?.to_string();
        tags.entry(key.into()).or_insert(value);
    }
    Some(())
}

fn trak(b: &[u8], index: u32) -> Option<StreamInfo> {
    let list = boxes(b)?;
    if find(&list, b"tref").is_some() {
        return None; // chapter tracks and the like
    }
    let tkhd = find(&list, b"tkhd")?;
    let (flags, matrix_at) = (be32(tkhd, 0)? & 0xFF_FFFF, if tkhd[0] == 1 { 52 } else { 40 });
    let matrix: Vec<i32> = (0..9).map(|i| be32(tkhd, matrix_at + i * 4).map(|v| v as i32)).collect::<Option<_>>()?;
    let mdia = boxes(find(&list, b"mdia")?)?;
    let mdhd = find(&mdia, b"mdhd")?;
    let (timescale, lang_at) = if mdhd[0] == 1 { (be32(mdhd, 20)?, 32) } else { (be32(mdhd, 12)?, 20) };
    let lang = be16(mdhd, lang_at)?;
    let language = if lang < 0x400 || lang == 0x7FFF {
        None // a Macintosh language code
    } else {
        let c = |shift: u16| char::from(((lang >> shift) & 0x1F) as u8 + 0x60);
        normalize_language(&[c(10), c(5), c(0)].iter().collect::<String>())
    };
    let hdlr = find(&mdia, b"hdlr")?;
    let handler: [u8; 4] = hdlr.get(8..12)?.try_into().ok()?;
    let minf = boxes(find(&mdia, b"minf")?)?;
    let stbl = boxes(find(&minf, b"stbl")?)?;
    let stsd = find(&stbl, b"stsd")?;
    if be32(stsd, 4)? != 1 {
        return None;
    }
    let entries = boxes(stsd.get(8..)?)?;
    let entry = entries.first()?;
    let mut s = StreamInfo {
        index,
        kind: StreamKind::Data,
        codec: String::new(),
        codec_tag: String::from_utf8_lossy(&entry.kind).to_ascii_lowercase(),
        profile: None,
        level: None,
        bitrate: None,
        language,
        title: None,
        default: flags & 1 != 0,
        forced: false,
        accessibility: false,
        hearing_impaired: false,
        commentary: false,
        video: None,
        audio: None,
        filename: None,
    };
    match &handler {
        b"vide" => {
            s.kind = StreamKind::Video;
            video(entry, find(&stbl, b"stts"), timescale, &matrix, &mut s)?;
        }
        b"soun" => {
            s.kind = StreamKind::Audio;
            audio(entry, &mut s)?;
        }
        b"text" | b"sbtl" | b"subt" => {
            s.kind = StreamKind::Subtitle;
            if &entry.kind != b"tx3g" || be32(entry.body, 8)? & 0xC000_0000 != 0 {
                return None;
            }
            s.codec = "mov_text".into();
        }
        _ => return None,
    }
    Some(s)
}

/// Rotation as FFmpeg reads it from a display matrix, in whole degrees.
fn rotation(m: &[i32]) -> i32 {
    let f = |i: usize| m[i] as f64 / 65536.0;
    let (s0, s1) = (f(0).hypot(f(3)), f(1).hypot(f(4)));
    if s0 == 0.0 || s1 == 0.0 {
        return 0;
    }
    let r = -(f(1) / s1).atan2(f(0) / s0).to_degrees();
    let r = r.round() as i32;
    if r == -0 { 0 } else { r }
}

fn video(entry: &Boxed, stts: Option<&[u8]>, timescale: u32, matrix: &[i32], s: &mut StreamInfo) -> Option<()> {
    let b = entry.body;
    let (w, h) = (be16(b, 24)? as u32, be16(b, 26)? as u32);
    if w == 0 || h == 0 {
        return None;
    }
    let kids = boxes(b.get(78..)?)?;
    if kids.iter().any(|k| matches!(&k.kind, b"dvcC" | b"dvvC" | b"dvwC" | b"sinf" | b"clap" | b"fiel")) {
        return None;
    }
    let mut facts = VideoFacts { width: w, height: h, rotation: rotation(matrix), ..VideoFacts::default() };
    if let Some(p) = find(&kids, b"pasp") {
        let (a, c) = (be32(p, 0)? as u64, be32(p, 4)? as u64);
        if a == 0 || c == 0 {
            return None;
        }
        if a != c {
            let g = gcd(a, c);
            facts.sample_aspect = Some(format!("{}:{}", a / g, c / g));
        }
    }
    let colr = find(&kids, b"colr");
    let (mut transfer, mut primaries) = (None, None);
    if let Some(c) = colr {
        if c.get(..4) != Some(b"nclx") {
            return None;
        }
        let (p, t, full) = (be16(c, 4)? as u8, be16(c, 8)? as u8, c.get(12)? & 0x80 != 0);
        if full || matches!(t, 16 | 18) {
            return None;
        }
        primaries = primaries_name(p).map(str::to_string);
        transfer = transfer_name(t).map(str::to_string);
        if (primaries.is_none() && p != 2) || (transfer.is_none() && t != 2) {
            return None;
        }
    }
    match &entry.kind {
        b"avc1" | b"avc3" => {
            let avcc = find(&kids, b"avcC")?;
            let sps = h264::parse_sps(h264::avcc_sps(avcc)?)?;
            if !sps.frame_mbs_only || sps.full_range {
                return None;
            }
            let (st, sp) = (sps.transfer.and_then(transfer_name), sps.primaries.and_then(primaries_name));
            if matches!(sps.transfer, Some(16 | 18))
                || (transfer.is_some() && st.is_some() && transfer.as_deref() != st)
            {
                return None;
            }
            transfer = transfer.or(st.map(str::to_string));
            primaries = primaries.or(sp.map(str::to_string));
            if let Some((a, c)) = sps.sar.filter(|(a, c)| a != c) {
                let g = gcd(a as u64, c as u64);
                let own = format!("{}:{}", a as u64 / g, c as u64 / g);
                match &facts.sample_aspect {
                    None => facts.sample_aspect = Some(own),
                    Some(c) if *c == own => {}
                    Some(_) => return None,
                }
            }
            s.codec = "h264".into();
            s.profile = Some(sps.profile_name()?.to_string());
            s.level = Some(sps.level_idc as i32);
            facts.bit_depth = Some(sps.bit_depth);
            facts.pixel_format = Some(pixel_format(sps.chroma_format_idc, sps.bit_depth)?);
        }
        b"hvc1" | b"hev1" => {
            let c = find(&kids, b"hvcC")?;
            // The colour of HEVC is in the stream's own parameter sets unless the container says it.
            if colr.is_none() || c.len() < 23 || c[0] != 1 {
                return None;
            }
            let (idc, chroma, depth) = (c[1] & 0x1F, (c[16] & 3) as u32, (c[17] & 7) + 8);
            if (c[18] & 7) + 8 != depth {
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
            s.level = Some(c[12] as i32);
            facts.bit_depth = Some(depth);
            facts.pixel_format = Some(pixel_format(chroma, depth)?);
        }
        _ => return None,
    }
    facts.color_transfer = transfer;
    facts.color_primaries = primaries;
    facts.color_range = Some("tv".into());
    // The average frame rate: the samples over the time they take.
    let stts = stts?;
    let n = be32(stts, 4)? as usize;
    let (mut count, mut time) = (0u64, 0u64);
    for i in 0..n.min(1 << 16) {
        let (c, d) = (be32(stts, 8 + i * 8)? as u64, be32(stts, 12 + i * 8)? as u64);
        count += c;
        time += c * d;
    }
    if count == 0 || time == 0 || timescale == 0 {
        return None;
    }
    let (num, den) = (count * timescale as u64, time);
    let g = gcd(num, den);
    facts.frame_rate = Some((u32::try_from(num / g).ok()?, u32::try_from(den / g).ok()?));
    s.video = Some(facts);
    Some(())
}

/// An AAC audio specific config: the profile name, the channels, the sample rate. Implicit SBR can't be seen here, and
/// explicit SBR or a channel map is left to ffprobe.
pub(crate) fn aac_config(asc: &[u8]) -> Option<(&'static str, u32, u32)> {
    let word = u32::from_be_bytes([*asc.first()?, *asc.get(1)?, *asc.get(2).unwrap_or(&0), *asc.get(3).unwrap_or(&0)]);
    let aot = word >> 27;
    let freq = (word >> 23) & 0xF;
    let cfg = (word >> 19) & 0xF;
    const RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];
    let profile = match aot {
        1 => "Main",
        2 => "LC",
        3 => "SSR",
        4 => "LTP",
        _ => return None,
    };
    let channels = match cfg {
        1..=6 => cfg,
        7 => 8,
        _ => return None,
    };
    Some((profile, channels, *RATES.get(freq as usize)?))
}

/// The length in an MPEG-4 descriptor, and where its body starts.
fn descriptor(b: &[u8], tag: u8) -> Option<&[u8]> {
    if *b.first()? != tag {
        return None;
    }
    let (mut len, mut i) = (0usize, 1);
    for _ in 0..4 {
        let x = *b.get(i)?;
        i += 1;
        len = (len << 7) | (x & 0x7F) as usize;
        if x & 0x80 == 0 {
            break;
        }
    }
    b.get(i..i + len)
}

fn audio(entry: &Boxed, s: &mut StreamInfo) -> Option<()> {
    let b = entry.body;
    if be16(b, 8)? != 0 {
        return None; // QuickTime's richer sound descriptions
    }
    let kids = boxes(b.get(28..)?)?;
    let (channels, rate);
    match &entry.kind {
        b"mp4a" => {
            let esds = find(&kids, b"esds")?;
            let es = descriptor(esds.get(4..)?, 0x03)?;
            let flags = *es.get(2)?;
            let mut at = 3;
            if flags & 0x80 != 0 {
                at += 2;
            }
            if flags & 0x40 != 0 {
                at += 1 + *es.get(at)? as usize;
            }
            if flags & 0x20 != 0 {
                at += 2;
            }
            let dec = descriptor(es.get(at..)?, 0x04)?;
            let object = *dec.first()?;
            let spec = descriptor(dec.get(13..)?, 0x05)?;
            match object {
                0x40 => {
                    let (profile, c, r) = aac_config(spec)?;
                    s.profile = Some(profile.to_string());
                    s.codec = "aac".into();
                    (channels, rate) = (c, r);
                }
                _ => return None,
            }
        }
        b"ac-3" => {
            let d = find(&kids, b"dac3")?;
            let bits = u32::from_be_bytes([0, *d.first()?, *d.get(1)?, *d.get(2)?]);
            let fscod = (bits >> 22) & 3;
            let acmod = ((bits >> 11) & 7) as usize;
            let lfe = (bits >> 10) & 1;
            rate = *[48000, 44100, 32000].get(fscod as usize)?;
            channels = [2, 1, 2, 3, 3, 4, 4, 5][acmod] + lfe;
            s.codec = "ac3".into();
        }
        b"Opus" => {
            let d = find(&kids, b"dOps")?;
            if *d.first()? != 0 {
                return None;
            }
            if d.get(10).copied().unwrap_or(0) != 0 {
                return None;
            }
            channels = *d.get(1)? as u32;
            rate = 48000;
            s.codec = "opus".into();
        }
        _ => return None,
    }
    s.audio = Some(AudioFacts {
        channels,
        layout: simple_layout(channels),
        sample_rate: Some(rate),
        ..AudioFacts::default()
    });
    Some(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(time_text(2_082_844_800).as_deref(), Some("1970-01-01T00:00:00.000000Z"));
        assert_eq!(time_text(2_082_844_800 + 1_704_067_200).as_deref(), Some("2024-01-01T00:00:00.000000Z"));
        assert_eq!(time_text(2_082_844_800 + 1_709_210_096).as_deref(), Some("2024-02-29T12:34:56.000000Z"));
    }

    #[test]
    fn rotations() {
        let m = |a: i32, b: i32, c: i32, d: i32| [a << 16, b << 16, 0, c << 16, d << 16, 0, 0, 0, 1 << 30];
        assert_eq!(rotation(&m(1, 0, 0, 1)), 0);
        assert_eq!(rotation(&m(0, 1, -1, 0)), -90);
        assert_eq!(rotation(&m(0, -1, 1, 0)), 90);
        assert_eq!(rotation(&m(-1, 0, 0, -1)).abs(), 180);
    }

    #[test]
    fn aac_configs() {
        assert_eq!(aac_config(&[0x12, 0x10]), Some(("LC", 2, 44100)));
        assert_eq!(aac_config(&[0x12, 0x08]), Some(("LC", 1, 44100)));
        assert_eq!(aac_config(&[0x2A, 0x10]), None, "SBR");
    }

    #[test]
    fn box_lists_must_fit() {
        assert!(boxes(&[0, 0, 0, 9, b'f', b'r', b'e', b'e', 0]).is_some());
        assert!(boxes(&[0, 0, 0, 20, b'f', b'r', b'e', b'e']).is_none());
        assert!(boxes(&[0, 0, 0]).is_none());
    }
}
