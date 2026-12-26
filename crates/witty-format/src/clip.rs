// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The clips of a file: short silent videos (docs/formats/container-2.md, parts 4 and 5). MP4 with H.264, WebM with
//! VP9 or AV1. A clip is held to its length, its picture size and having no sound, and what a camera or a program
//! wrote beside the picture (place, time, names) is taken out.
//!
//! Only what is known to be needed is let through. Nothing moves: what goes is overwritten where it lies (an MP4 `free`
//! box, a WebM `Void` element, zeros), so the places a video names inside itself stay right. A video that can't be
//! followed exactly is refused.

use std::ops::Range;

use crate::limits::{MAX_CLIP_SECONDS, MAX_CLIP_SIDE};

/// Boxes, elements and frames one clip may have: far more than 20 seconds need.
const MAX_PARTS: usize = 100_000;

const DAMAGED: &str = "not a video that can be read";

type Res<T> = Result<T, String>;

/// One change to the file. None of them moves a byte.
enum Edit {
    Zero(Range<usize>),
    Put(usize, Vec<u8>),
    Cut(usize),
}

#[derive(Default)]
struct Edits {
    list: Vec<Edit>,
    parts: usize,
}

impl Edits {
    fn zero(&mut self, r: Range<usize>) {
        if !r.is_empty() {
            self.list.push(Edit::Zero(r));
        }
    }

    fn put(&mut self, at: usize, bytes: &[u8]) {
        self.list.push(Edit::Put(at, bytes.to_vec()));
    }

    fn count(&mut self, n: usize) -> Res<()> {
        self.parts = self.parts.saturating_add(n);
        if self.parts > MAX_PARTS { Err("the video is made of too many parts".into()) } else { Ok(()) }
    }

    fn apply(&self, data: &mut Vec<u8>) {
        for e in &self.list {
            match e {
                Edit::Zero(r) => {
                    if let Some(s) = data.get_mut(r.clone()) {
                        s.fill(0);
                    }
                }
                Edit::Put(at, bytes) => {
                    if let Some(s) = data.get_mut(*at..*at + bytes.len()) {
                        s.copy_from_slice(bytes);
                    }
                }
                Edit::Cut(len) => data.truncate(*len),
            }
        }
    }
}

fn read(ext: &str, data: &[u8]) -> Res<Edits> {
    match ext {
        "mp4" if data.get(4..8) == Some(b"ftyp") => mp4(data),
        "webm" if data.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) => webm(data),
        _ => Err("clips have to be MP4 or WebM videos".into()),
    }
}

/// Whether a clip keeps to the limits. `ext` is its name's ending in small letters.
pub fn check(ext: &str, data: &[u8]) -> Result<(), String> {
    read(ext, data).map(drop)
}

/// The clip with everything that isn't the moving picture taken out. One that has none of it keeps its bytes.
pub fn clean(ext: &str, mut data: Vec<u8>) -> Result<Vec<u8>, String> {
    read(ext, &data)?.apply(&mut data);
    Ok(data)
}

fn get(data: &[u8], at: usize, len: usize) -> Res<&[u8]> {
    at.checked_add(len).and_then(|end| data.get(at..end)).ok_or_else(|| DAMAGED.into())
}

/// A big-endian number of up to eight bytes.
fn num(data: &[u8], at: usize, len: usize) -> Res<u64> {
    Ok(get(data, at, len)?.iter().fold(0, |n, &b| (n << 8) | u64::from(b)))
}

fn size(n: u64) -> Res<usize> {
    usize::try_from(n).map_err(|_| DAMAGED.into())
}

fn too_long() -> String {
    format!("clips can be {MAX_CLIP_SECONDS} seconds long")
}

fn seconds(units: u64, per_second: u64) -> Res<()> {
    if per_second == 0 {
        return Err(DAMAGED.into());
    }
    if u128::from(units) > u128::from(MAX_CLIP_SECONDS) * u128::from(per_second) { Err(too_long()) } else { Ok(()) }
}

fn side(w: u64, h: u64) -> Res<()> {
    if w == 0 || h == 0 {
        return Err(DAMAGED.into());
    }
    let max = u64::from(MAX_CLIP_SIDE);
    if w > max || h > max { Err(format!("clips can be {MAX_CLIP_SIDE} pixels a side")) } else { Ok(()) }
}

fn no_sound() -> String {
    "clips can't have a sound track".into()
}

// Bits of a video stream.

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    fn u(&mut self, n: u32) -> Res<u64> {
        let mut out = 0;
        for _ in 0..n {
            let byte = *self.data.get(self.at / 8).ok_or(DAMAGED)?;
            out = (out << 1) | u64::from((byte >> (7 - self.at % 8)) & 1);
            self.at += 1;
        }
        Ok(out)
    }

    fn flag(&mut self) -> Res<bool> {
        Ok(self.u(1)? == 1)
    }

    /// An Exp-Golomb number.
    fn ue(&mut self) -> Res<u64> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return Err(DAMAGED.into());
            }
        }
        Ok((1u64 << zeros) - 1 + self.u(zeros)?)
    }

    fn se(&mut self) -> Res<i64> {
        let n = self.ue()?;
        let half = i64::try_from(n.div_ceil(2)).map_err(|_| DAMAGED)?;
        Ok(if n % 2 == 1 { half } else { -half })
    }
}

/// The coded size an H.264 sequence parameter set says, held to the limit. `nal` starts with its header byte.
fn h264_sps(nal: &[u8]) -> Res<()> {
    let mut raw = Vec::new();
    let mut zeros = 0;
    for &b in nal.get(1..).unwrap_or_default().iter().take(4096) {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        raw.push(b);
    }
    let mut r = Bits { data: &raw, at: 0 };
    let profile = r.u(8)?;
    r.u(16)?;
    r.ue()?;
    if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&profile) {
        let chroma = r.ue()?;
        if chroma == 3 {
            r.u(1)?;
        }
        r.ue()?;
        r.ue()?;
        r.u(1)?;
        if r.flag()? {
            for i in 0..if chroma == 3 { 12 } else { 8 } {
                if !r.flag()? {
                    continue;
                }
                let (mut last, mut next) = (8i64, 8i64);
                for _ in 0..if i < 6 { 16 } else { 64 } {
                    if next != 0 {
                        next = (last + r.se()?).rem_euclid(256);
                    }
                    if next != 0 {
                        last = next;
                    }
                }
            }
        }
    }
    r.ue()?;
    match r.ue()? {
        0 => {
            r.ue()?;
        }
        1 => {
            r.u(1)?;
            r.se()?;
            r.se()?;
            let n = r.ue()?;
            if n > 255 {
                return Err(DAMAGED.into());
            }
            for _ in 0..n {
                r.se()?;
            }
        }
        _ => {}
    }
    r.ue()?;
    r.u(1)?;
    let w = r.ue()? + 1;
    let h = r.ue()? + 1;
    let frames_only = r.u(1)?;
    side(w * 16, h * 16 * (2 - frames_only))
}

/// One length-prefixed H.264 NAL unit inside a sample. Sequence sets are held to the size limit; notes a program or
/// camera wrote (SEI user data, unspecified kinds) become filler of the same length.
fn h264_nal(data: &[u8], at: usize, len: usize, edits: &mut Edits) -> Res<()> {
    let nal = get(data, at, len)?;
    let Some(&head) = nal.first() else { return Ok(()) };
    let drop = match head & 0x1F {
        7 => {
            h264_sps(nal)?;
            false
        }
        6 => sei_has_user_data(&nal[1..]),
        1..=5 | 8..=13 | 19 => false,
        // Kinds for layers and views are not for clips; the rest is anyone's to fill.
        _ => true,
    };
    if drop {
        edits.put(at, &filler(len));
    }
    Ok(())
}

/// A unit of `len` bytes that says nothing: an SEI filler message, which may stand anywhere; a filler data unit where
/// no such message comes out at that length.
fn filler(len: usize) -> Vec<u8> {
    let mut out = vec![0xFF; len];
    // The header, the kind, the length in bytes of 255 and a rest, that many bytes, the stop bit.
    let inner = len.saturating_sub(3);
    let longs = inner.saturating_sub(1) / 256;
    let rest = inner.saturating_sub(1 + longs * 256);
    if len >= 4 && rest < 255 {
        out[0] = 0x06;
        out[1] = 3;
        out[2 + longs] = rest as u8;
    } else if len > 0 {
        out[0] = 0x0C;
    }
    if len > 1 {
        out[len - 1] = 0x80;
    }
    out
}

/// Whether any message of an SEI unit is user data (types 4 and 5). One that can't be followed counts as such.
fn sei_has_user_data(mut p: &[u8]) -> bool {
    fn value(p: &mut &[u8]) -> Option<usize> {
        let mut n = 0usize;
        loop {
            let (&b, rest) = p.split_first()?;
            *p = rest;
            n = n.checked_add(usize::from(b))?;
            if b != 0xFF {
                return Some(n);
            }
        }
    }
    while p.len() > 1 {
        let (Some(kind), Some(len)) = (value(&mut p), value(&mut p)) else { return true };
        if kind == 4 || kind == 5 {
            return true;
        }
        // The length counts bytes without the ones put in against start codes, so skip those too.
        let (mut left, mut zeros) = (len, 0);
        while left > 0 {
            let Some((&b, rest)) = p.split_first() else { return true };
            p = rest;
            if zeros >= 2 && b == 3 {
                zeros = 0;
                continue;
            }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            left -= 1;
        }
    }
    false
}

/// The size a VP9 frame says, when it says one.
fn vp9_frame(frame: &[u8]) -> Res<()> {
    let mut r = Bits { data: frame, at: 0 };
    if r.u(2)? != 2 {
        return Err(DAMAGED.into());
    }
    let low = r.u(1)?;
    let profile = low + 2 * r.u(1)?;
    if profile == 3 {
        r.u(1)?;
    }
    if r.flag()? {
        return Ok(()); // shows a frame again
    }
    let key = !r.flag()?;
    let show = r.flag()?;
    let resilient = r.flag()?;
    let intra_only = !key && !show && r.flag()?;
    if !key && !resilient {
        r.u(2)?;
    }
    if key || intra_only {
        if r.u(24)? != 0x49_83_42 {
            return Err(DAMAGED.into());
        }
        if key || profile > 0 {
            if profile >= 2 {
                r.u(1)?;
            }
            if r.u(3)? != 7 {
                r.u(1)?;
                if profile == 1 || profile == 3 {
                    r.u(3)?;
                }
            } else if profile == 1 || profile == 3 {
                r.u(1)?;
            }
        }
        if intra_only {
            r.u(8)?;
        }
    } else {
        r.u(8)?;
        r.u(12)?;
        for _ in 0..3 {
            if r.flag()? {
                return Ok(()); // the size of an earlier frame, which was held to the limit
            }
        }
    }
    let w = r.u(16)? + 1;
    let h = r.u(16)? + 1;
    side(w, h)
}

/// A VP9 packet: one frame, or several with an index at the end.
fn vp9(packet: &[u8]) -> Res<()> {
    let Some(&marker) = packet.last() else { return Ok(()) };
    if marker & 0xE0 == 0xC0 {
        let width = usize::from((marker >> 3) & 3) + 1;
        let frames = usize::from(marker & 7) + 1;
        let index = 2 + width * frames;
        if packet.len() >= index && packet[packet.len() - index] == marker {
            let body = &packet[..packet.len() - index];
            let mut at = 0;
            for i in 0..frames {
                let from = packet.len() - index + 1 + i * width;
                let len = packet[from..from + width].iter().rev().fold(0usize, |n, &b| (n << 8) | usize::from(b));
                vp9_frame(get(body, at, len)?)?;
                at += len;
            }
            return if at == body.len() { Ok(()) } else { Err(DAMAGED.into()) };
        }
    }
    vp9_frame(packet)
}

fn av1_sequence(payload: &[u8]) -> Res<()> {
    let mut r = Bits { data: payload, at: 0 };
    r.u(4)?; // profile, still picture
    if r.flag()? {
        r.u(5)?;
    } else {
        let mut delay_bits = None;
        if r.flag()? {
            r.u(32)?;
            r.u(32)?;
            if r.flag()? {
                r.ue()?;
            }
            if r.flag()? {
                delay_bits = Some(u32::try_from(r.u(5)?).map_err(|_| DAMAGED)? + 1);
                r.u(32)?;
                r.u(10)?;
            }
        }
        let initial = r.flag()?;
        for _ in 0..=r.u(5)? {
            r.u(12)?;
            if r.u(5)? > 7 {
                r.u(1)?;
            }
            if let Some(n) = delay_bits
                && r.flag()?
            {
                r.u(n)?;
                r.u(n)?;
                r.u(1)?;
            }
            if initial && r.flag()? {
                r.u(4)?;
            }
        }
    }
    let wb = u32::try_from(r.u(4)?).map_err(|_| DAMAGED)? + 1;
    let hb = u32::try_from(r.u(4)?).map_err(|_| DAMAGED)? + 1;
    let w = r.u(wb)? + 1;
    let h = r.u(hb)? + 1;
    side(w, h)
}

/// The units of an AV1 packet, at `at` in the file. Sizes are held to the limit; metadata becomes padding.
fn av1(data: &[u8], at: usize, len: usize, edits: &mut Edits) -> Res<()> {
    let packet = get(data, at, len)?;
    let mut p = 0;
    while p < packet.len() {
        edits.count(1)?;
        let head = packet[p];
        if head & 0x80 != 0 || head & 2 == 0 {
            return Err(DAMAGED.into());
        }
        let mut body = p + 1 + usize::from(head & 4 != 0);
        let mut n = 0u64;
        for i in 0..8 {
            let b = *packet.get(body).ok_or(DAMAGED)?;
            body += 1;
            n |= u64::from(b & 0x7F) << (7 * i);
            if b & 0x80 == 0 {
                break;
            }
        }
        let n = size(n)?;
        let payload = get(packet, body, n)?;
        match (head >> 3) & 15 {
            1 => av1_sequence(payload)?,
            // Metadata (5): padding (15) in its place. Padding itself may hold anything.
            kind @ (5 | 15) => {
                if kind == 5 {
                    edits.put(at + p, &[(head & !0x78) | (15 << 3)]);
                }
                edits.zero(at + body..at + body + n);
            }
            2..=4 | 6..=8 => {}
            _ => return Err(DAMAGED.into()),
        }
        p = body + n;
    }
    Ok(())
}

// MP4.

struct Boxed {
    kind: [u8; 4],
    /// Where the box starts, where its content starts and where it ends.
    at: usize,
    body: usize,
    end: usize,
}

/// The boxes that fill a stretch of the file exactly.
fn boxes(data: &[u8], range: Range<usize>, edits: &mut Edits) -> Res<Vec<Boxed>> {
    let mut out = Vec::new();
    let mut at = range.start;
    while at < range.end {
        edits.count(1)?;
        let mut len = num(data, at, 4)?;
        let kind: [u8; 4] = get(data, at + 4, 4)?.try_into().map_err(|_| DAMAGED)?;
        let mut head = 8;
        if len == 1 {
            len = num(data, at + 8, 8)?;
            head = 16;
        }
        let len = size(len)?;
        let end = at.checked_add(len).filter(|&e| len >= head && e <= range.end).ok_or(DAMAGED)?;
        out.push(Boxed { kind, at, body: at + head, end });
        at = end;
    }
    Ok(out)
}

/// Turns a box into empty room of the same size.
fn free(b: &Boxed, edits: &mut Edits) {
    edits.put(b.at + 4, b"free");
    edits.zero(b.body..b.end);
}

/// The one box of a kind.
fn only<'a>(list: &'a [Boxed], kind: &[u8; 4]) -> Res<&'a Boxed> {
    let mut found = list.iter().filter(|b| &b.kind == kind);
    match (found.next(), found.next()) {
        (Some(b), None) => Ok(b),
        _ => Err(DAMAGED.into()),
    }
}

/// Every box but the named ones becomes empty room.
fn keep(list: &[Boxed], kinds: &[&[u8; 4]], edits: &mut Edits) {
    list.iter().filter(|b| !kinds.contains(&&b.kind)).for_each(|b| free(b, edits));
}

/// A full box whose version is 0 or 1: its version, after holding its content to the length that version has.
fn timed(data: &[u8], b: &Boxed, v0: usize, v1: usize) -> Res<u8> {
    let version = *data.get(b.body).ok_or(DAMAGED)?;
    let want = match version {
        0 => v0,
        1 => v1,
        _ => return Err(DAMAGED.into()),
    };
    if b.end - b.body == want { Ok(version) } else { Err(DAMAGED.into()) }
}

/// The entries of a table box: `head` bytes, the last four of them the number of entries of `each` bytes. Gives where
/// the entries start and how many there are.
fn table(data: &[u8], b: &Boxed, head: usize, each: usize) -> Res<(usize, usize)> {
    let n = size(num(data, b.body + head - 4, 4)?)?;
    let len = n.checked_mul(each).and_then(|l| l.checked_add(head));
    if len != Some(b.end - b.body) {
        return Err(DAMAGED.into());
    }
    Ok((b.body + head, n))
}

fn mp4(data: &[u8]) -> Res<Edits> {
    let mut edits = Edits::default();
    let top = boxes(data, 0..data.len(), &mut edits)?;
    let ftyp = only(&top, b"ftyp")?;
    if ftyp.at != 0 || ftyp.end > 256 {
        return Err(DAMAGED.into());
    }
    if top.iter().any(|b| &b.kind == b"moof") {
        return Err("clips in fragments can't be checked: save the video as an ordinary MP4".into());
    }
    keep(&top, &[b"ftyp", b"moov", b"mdat"], &mut edits);
    let moov = only(&top, b"moov")?;
    let inner = boxes(data, moov.body..moov.end, &mut edits)?;
    if inner.iter().any(|b| &b.kind == b"mvex") {
        return Err("clips in fragments can't be checked: save the video as an ordinary MP4".into());
    }
    keep(&inner, &[b"mvhd", b"trak"], &mut edits);

    let mvhd = only(&inner, b"mvhd")?;
    let (times, scale, duration) = if timed(data, mvhd, 100, 112)? == 0 {
        (8, num(data, mvhd.body + 12, 4)?, num(data, mvhd.body + 16, 4)?)
    } else {
        (16, num(data, mvhd.body + 20, 4)?, num(data, mvhd.body + 24, 8)?)
    };
    seconds(duration, scale)?;
    edits.zero(mvhd.body + 4..mvhd.body + 4 + times);

    let mut used = Vec::new();
    let mut pictures = 0;
    for trak in inner.iter().filter(|b| &b.kind == b"trak") {
        let parts = boxes(data, trak.body..trak.end, &mut edits)?;
        let mdia = only(&parts, b"mdia")?;
        let media = boxes(data, mdia.body..mdia.end, &mut edits)?;
        let hdlr = only(&media, b"hdlr")?;
        match get(data, hdlr.body + 8, 4)? {
            b"soun" => return Err(no_sound()),
            b"vide" => pictures += 1,
            // Where a phone keeps the places it was at while filming, among other things.
            _ => {
                free(trak, &mut edits);
                continue;
            }
        }
        // The handler's name is free text.
        if hdlr.end - hdlr.body < 24 {
            return Err(DAMAGED.into());
        }
        edits.zero(hdlr.body + 12..hdlr.end);
        keep(&parts, &[b"tkhd", b"mdia", b"edts"], &mut edits);
        keep(&media, &[b"mdhd", b"hdlr", b"minf"], &mut edits);

        let tkhd = only(&parts, b"tkhd")?;
        let times = if timed(data, tkhd, 84, 96)? == 0 { 8 } else { 16 };
        edits.zero(tkhd.body + 4..tkhd.body + 4 + times);
        // The size it is shown at, in 65536ths.
        side((num(data, tkhd.end - 8, 4)? + 0xFFFF) >> 16, (num(data, tkhd.end - 4, 4)? + 0xFFFF) >> 16)?;

        let mdhd = only(&media, b"mdhd")?;
        let (times, rate) = if timed(data, mdhd, 24, 36)? == 0 {
            (8, num(data, mdhd.body + 12, 4)?)
        } else {
            (16, num(data, mdhd.body + 20, 4)?)
        };
        edits.zero(mdhd.body + 4..mdhd.body + 4 + times);

        for edts in parts.iter().filter(|b| &b.kind == b"edts") {
            let list = boxes(data, edts.body..edts.end, &mut edits)?;
            keep(&list, &[b"elst"], &mut edits);
            for elst in list.iter().filter(|b| &b.kind == b"elst") {
                let width = match data.get(elst.body) {
                    Some(0) => 4,
                    Some(1) => 8,
                    _ => return Err(DAMAGED.into()),
                };
                let (from, n) = table(data, elst, 8, 2 * width + 4)?;
                let mut total = 0u64;
                for i in 0..n {
                    total = total.saturating_add(num(data, from + i * (2 * width + 4), width)?);
                    seconds(total, scale)?;
                }
            }
        }

        let minf = only(&media, b"minf")?;
        let info = boxes(data, minf.body..minf.end, &mut edits)?;
        keep(&info, &[b"vmhd", b"dinf", b"stbl"], &mut edits);
        for dinf in info.iter().filter(|b| &b.kind == b"dinf") {
            own_data_only(data, dinf, &mut edits)?;
        }
        video_samples(data, only(&info, b"stbl")?, rate, &mut used, &mut edits)?;
    }
    if pictures != 1 {
        return Err("a clip has to have one video track".into());
    }

    // What no frame uses is emptied: left-out tracks, and anything put between or after the frames.
    used.sort_unstable_by_key(|r: &Range<usize>| r.start);
    let mut next = used.iter().peekable();
    for mdat in top.iter().filter(|b| &b.kind == b"mdat") {
        let mut at = mdat.body;
        while let Some(r) = next.peek().filter(|r| r.start < mdat.end) {
            if r.start < at || r.end > mdat.end {
                return Err(DAMAGED.into());
            }
            edits.zero(at..r.start);
            at = r.end;
            next.next();
        }
        edits.zero(at..mdat.end);
    }
    // Frames outside every mdat.
    if next.next().is_some() {
        return Err(DAMAGED.into());
    }
    Ok(edits)
}

/// The data references: each has to say "in this file", or the video would fetch from elsewhere.
fn own_data_only(data: &[u8], dinf: &Boxed, edits: &mut Edits) -> Res<()> {
    let list = boxes(data, dinf.body..dinf.end, edits)?;
    keep(&list, &[b"dref"], edits);
    for dref in list.iter().filter(|b| &b.kind == b"dref") {
        let entries = boxes(data, dref.body + 8..dref.end, edits)?;
        let here = |b: &Boxed| &b.kind == b"url " && b.end - b.at == 12 && num(data, b.body, 4).is_ok_and(|f| f == 1);
        if !entries.iter().all(here) {
            return Err("the video points at another file".into());
        }
    }
    Ok(())
}

/// The sample tables of the video track: what the frames are, how long they last and where they lie.
fn video_samples(data: &[u8], stbl: &Boxed, rate: u64, used: &mut Vec<Range<usize>>, edits: &mut Edits) -> Res<()> {
    let parts = boxes(data, stbl.body..stbl.end, edits)?;
    keep(&parts, &[b"stsd", b"stts", b"ctts", b"stsc", b"stsz", b"stco", b"co64", b"stss", b"cslg", b"sdtp"], edits);
    let prefix = sample_entry(data, only(&parts, b"stsd")?, edits)?;

    // Sizes.
    let stsz = only(&parts, b"stsz")?;
    let fixed = size(num(data, stsz.body + 4, 4)?)?;
    let count = size(num(data, stsz.body + 8, 4)?)?;
    edits.count(count)?;
    let (from, _) = table(data, stsz, 12, if fixed == 0 { 4 } else { 0 })?;
    let size_of = |i: usize| if fixed == 0 { num(data, from + i * 4, 4).and_then(size) } else { Ok(fixed) };

    // Times: when each frame is shown, the reordering of `ctts` included.
    let stts = only(&parts, b"stts")?;
    let (from, n) = table(data, stts, 8, 8)?;
    let mut times = Vec::new();
    let mut clock = 0u64;
    for i in 0..n {
        let (run, delta) = (size(num(data, from + i * 8, 4)?)?, num(data, from + i * 8 + 4, 4)?);
        if run > count - times.len() {
            return Err(DAMAGED.into());
        }
        for _ in 0..run {
            times.push((clock, delta));
            clock = clock.saturating_add(delta);
        }
        seconds(clock, rate)?;
    }
    if times.len() != count {
        return Err(DAMAGED.into());
    }
    if let Some(ctts) = parts.iter().find(|b| &b.kind == b"ctts") {
        let (from, n) = table(data, ctts, 8, 8)?;
        let mut shown = Vec::with_capacity(count);
        for i in 0..n {
            let run = size(num(data, from + i * 8, 4)?)?;
            // Signed in version 1, and by habit in version 0 too.
            let offset = i64::from(u32::try_from(num(data, from + i * 8 + 4, 4)?).map_err(|_| DAMAGED)? as i32);
            if run > count - shown.len() {
                return Err(DAMAGED.into());
            }
            for &(at, delta) in &times[shown.len()..shown.len() + run] {
                let at = i64::try_from(at).map_err(|_| DAMAGED)?.saturating_add(offset);
                shown.push((at, delta));
            }
        }
        let first = shown.iter().map(|s| s.0).min().unwrap_or(0);
        let last = shown.iter().map(|s| s.0.saturating_add_unsigned(s.1)).max().unwrap_or(0);
        seconds(last.saturating_sub(first).unsigned_abs(), rate)?;
    }

    // Places.
    let (chunks, width) = match parts.iter().find(|b| &b.kind == b"co64") {
        Some(b) => (b, 8),
        None => (only(&parts, b"stco")?, 4),
    };
    let (places, chunk_count) = table(data, chunks, 8, width)?;
    let stsc = only(&parts, b"stsc")?;
    let (runs, run_count) = table(data, stsc, 8, 12)?;
    let mut sample = 0;
    for r in 0..run_count {
        let at = runs + r * 12;
        let first = size(num(data, at, 4)?)?;
        let per = size(num(data, at + 4, 4)?)?;
        if num(data, at + 8, 4)? != 1 {
            return Err(DAMAGED.into());
        }
        let after = if r + 1 < run_count { size(num(data, at + 12, 4)?)? } else { chunk_count.saturating_add(1) };
        // Runs cover the chunks in order, from the first one on.
        if (r == 0 && first != 1) || first == 0 || after <= first || after > chunk_count.saturating_add(1) {
            return Err(DAMAGED.into());
        }
        for chunk in first..after {
            edits.count(1)?;
            let mut place = size(num(data, places + (chunk - 1) * width, width)?)?;
            if per > count - sample {
                return Err(DAMAGED.into());
            }
            for _ in 0..per {
                let len = size_of(sample)?;
                sample += 1;
                let end = place.checked_add(len).filter(|&e| e <= data.len()).ok_or(DAMAGED)?;
                // The frame is made of units, each after its length.
                let mut unit = place;
                while unit < end {
                    edits.count(1)?;
                    let n = size(num(data, unit, prefix)?)?;
                    unit += prefix;
                    if unit > end || n > end - unit {
                        return Err(DAMAGED.into());
                    }
                    h264_nal(data, unit, n, edits)?;
                    unit += n;
                }
                used.push(place..end);
                place = end;
            }
        }
    }
    if sample == count { Ok(()) } else { Err(DAMAGED.into()) }
}

/// The one description of the frames: H.264 of a size within the limit. Gives the bytes of a unit's length.
fn sample_entry(data: &[u8], stsd: &Boxed, edits: &mut Edits) -> Res<usize> {
    let entries = boxes(data, stsd.body + 8..stsd.end, edits)?;
    let [entry] = entries.as_slice() else { return Err(DAMAGED.into()) };
    if num(data, stsd.body + 4, 4)? != 1 || !matches!(&entry.kind, b"avc1" | b"avc3") {
        return Err("MP4 clips have to hold H.264 video".into());
    }
    side(num(data, entry.body + 24, 2)?, num(data, entry.body + 26, 2)?)?;
    // The compressor's name is free text.
    get(data, entry.body, 78)?;
    edits.zero(entry.body + 42..entry.body + 74);
    let parts = boxes(data, entry.body + 78..entry.end, edits)?;
    keep(&parts, &[b"avcC", b"colr", b"pasp", b"clap", b"btrt"], edits);
    let config = only(&parts, b"avcC")?;
    let c = get(data, config.body, config.end - config.body)?;
    let prefix = usize::from(c.get(4).ok_or(DAMAGED)? & 3) + 1;
    let mut at = 5;
    for (mask, kind) in [(31u8, 7u8), (255, 8)] {
        let n = c.get(at).ok_or(DAMAGED)? & mask;
        at += 1;
        for _ in 0..n {
            let len = size(num(c, at, 2)?)?;
            let nal = get(c, at + 2, len)?;
            if nal.first().is_none_or(|h| h & 0x1F != kind) {
                return Err(DAMAGED.into());
            }
            if kind == 7 {
                h264_sps(nal)?;
            }
            at += 2 + len;
        }
    }
    // The high profiles may say their sample depths here; anything else after the sets is not the picture's.
    let rest = c.len() - at;
    if rest != 0 && !(rest == 4 && c[at + 3] == 0) {
        edits.zero(config.body + at..config.end);
    }
    Ok(prefix)
}

// WebM.

const SEGMENT: u64 = 0x1853_8067;
const INFO: u64 = 0x1549_A966;
const TRACKS: u64 = 0x1654_AE6B;
const CLUSTER: u64 = 0x1F43_B675;
const CUES: u64 = 0x1C53_BB6B;
const BLOCK_GROUP: u64 = 0xA0;

struct Element {
    id: u64,
    at: usize,
    body: usize,
    end: usize,
}

/// A variable-length number at `at`: its value without the marker, the value with it, and its length. All ones is
/// "size not said", given as none.
fn vint(data: &[u8], at: usize) -> Res<(Option<u64>, u64, usize)> {
    let first = *data.get(at).ok_or(DAMAGED)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return Err(DAMAGED.into());
    }
    let whole = num(data, at, len)?;
    let max = (1u64 << (7 * len)) - 1;
    let value = whole & max;
    Ok(((value != max).then_some(value), whole, len))
}

fn elements(data: &[u8], range: Range<usize>, edits: &mut Edits) -> Res<Vec<Element>> {
    let mut out = Vec::new();
    let mut at = range.start;
    while at < range.end {
        edits.count(1)?;
        let (_, id, id_len) = vint(data, at)?;
        let (len, _, len_len) = vint(data, at + id_len)?;
        if id_len > 4 {
            return Err(DAMAGED.into());
        }
        let body = at + id_len + len_len;
        let end = match len {
            Some(len) => body.checked_add(size(len)?).filter(|&e| e <= range.end).ok_or(DAMAGED)?,
            // Only the whole video may run to the end without saying how long it is.
            None if id == SEGMENT && body <= range.end => range.end,
            None => return Err("a WebM clip has to say the size of its parts".into()),
        };
        out.push(Element { id, at, body, end });
        at = end;
    }
    Ok(out)
}

/// Turns an element into empty room of the same size.
fn void(e: &Element, edits: &mut Edits) {
    let total = e.end - e.at;
    // Two bytes are the least an element takes.
    let width = if total >= 9 { 8 } else { 1 };
    let payload = (total - 1 - width) as u64;
    let size = (1u64 << (7 * width)) | payload;
    edits.put(e.at, &[0xEC]);
    edits.put(e.at + 1, &size.to_be_bytes()[8 - width..]);
    edits.zero(e.at + 1 + width..e.end);
}

/// The elements of a master; those not named become empty room. Gives the ones kept.
fn kept(data: &[u8], range: Range<usize>, ids: &[u64], edits: &mut Edits) -> Res<Vec<Element>> {
    let (keep, gone): (Vec<_>, Vec<_>) = elements(data, range, edits)?.into_iter().partition(|e| ids.contains(&e.id));
    gone.iter().for_each(|e| void(e, edits));
    Ok(keep)
}

fn uint(data: &[u8], e: &Element) -> Res<u64> {
    if e.end - e.body > 8 {
        return Err(DAMAGED.into());
    }
    num(data, e.body, e.end - e.body)
}

fn first<'a>(list: &'a [Element], id: u64) -> Option<&'a Element> {
    list.iter().find(|e| e.id == id)
}

#[derive(Clone, Copy, PartialEq)]
enum Codec {
    Vp9,
    Av1,
}

struct Video {
    track: u64,
    codec: Codec,
    /// Nanoseconds a frame lasts, when the track says.
    frame: u64,
}

fn webm(data: &[u8]) -> Res<Edits> {
    let mut edits = Edits::default();
    let mut at = 0;
    let (mut header, mut segment) = (None, None);
    // The header, the video, and nothing that counts after it.
    while segment.is_none() {
        let (_, id, id_len) = vint(data, at)?;
        let (len, _, len_len) = vint(data, at + id_len)?;
        let body = at + id_len + len_len;
        let end = match len {
            Some(len) => body.checked_add(size(len)?).filter(|&e| e <= data.len()).ok_or(DAMAGED)?,
            None if id == SEGMENT => data.len(),
            None => return Err(DAMAGED.into()),
        };
        let element = Element { id, at, body, end };
        match id {
            0x1A45_DFA3 if header.is_none() && at == 0 => header = Some(element),
            SEGMENT if header.is_some() => segment = Some(element),
            _ => return Err(DAMAGED.into()),
        }
        at = end;
    }
    let (Some(header), Some(segment)) = (header, segment) else { return Err(DAMAGED.into()) };
    if segment.end < data.len() {
        edits.list.push(Edit::Cut(segment.end));
    }
    // Version numbers and the kind of document.
    kept(data, header.body..header.end, &[0x4286, 0x42F7, 0x42F2, 0x42F3, 0x4282, 0x4287, 0x4285], &mut edits)?;

    // Seek heads, tags, chapters, attachments and checksums go.
    let parts = kept(data, segment.body..segment.end, &[INFO, TRACKS, CLUSTER, CUES], &mut edits)?;
    let mut scale = 1_000_000;
    let mut video = None;
    for e in &parts {
        match e.id {
            INFO => {
                // The writing programs have to be named: their texts are emptied.
                let info = kept(data, e.body..e.end, &[0x2AD7B1, 0x4489, 0x4D80, 0x5741], &mut edits)?;
                for f in info.iter().filter(|f| f.id == 0x4D80 || f.id == 0x5741) {
                    edits.zero(f.body..f.end);
                }
                if let Some(s) = first(&info, 0x2AD7B1) {
                    scale = uint(data, s)?;
                }
                if let Some(d) = first(&info, 0x4489) {
                    let bits = uint(data, d)?;
                    let length = match d.end - d.body {
                        4 => f64::from(f32::from_bits(u32::try_from(bits).map_err(|_| DAMAGED)?)),
                        8 => f64::from_bits(bits),
                        _ => return Err(DAMAGED.into()),
                    };
                    let nanos = length * scale as f64;
                    if !(nanos >= 0.0 && nanos <= f64::from(MAX_CLIP_SECONDS) * 1e9) {
                        return Err(too_long());
                    }
                }
            }
            TRACKS => {
                let tracks = kept(data, e.body..e.end, &[0xAE], &mut edits)?;
                let [track] = tracks.as_slice() else { return Err("a clip has to have one video track".into()) };
                if video.is_some() {
                    return Err(DAMAGED.into());
                }
                video = Some(webm_track(data, track, &mut edits)?);
            }
            CUES => cues(data, e, &mut edits)?,
            _ => {}
        }
    }
    let video = video.ok_or("a clip has to have one video track")?;
    if scale == 0 {
        return Err(DAMAGED.into());
    }
    let mut last = 0u64;
    for cluster in parts.iter().filter(|e| e.id == CLUSTER) {
        let inner = kept(data, cluster.body..cluster.end, &[0xE7, 0xA3, BLOCK_GROUP, 0xA7, 0xAB], &mut edits)?;
        let base = first(&inner, 0xE7).map_or(Ok(0), |t| uint(data, t))?;
        for e in &inner {
            match e.id {
                0xA3 => block(data, e, &video, base, None, scale, &mut last, &mut edits)?,
                BLOCK_GROUP => {
                    let group = kept(data, e.body..e.end, &[0xA1, 0x9B, 0xFB, 0x75A2], &mut edits)?;
                    let lasts = first(&group, 0x9B).map(|d| uint(data, d)).transpose()?;
                    for b in group.iter().filter(|b| b.id == 0xA1) {
                        block(data, b, &video, base, lasts, scale, &mut last, &mut edits)?;
                    }
                }
                _ => {}
            }
        }
    }
    Ok(edits)
}

/// The index of places. It holds numbers only; anything else in it goes.
fn cues(data: &[u8], cues: &Element, edits: &mut Edits) -> Res<()> {
    for point in kept(data, cues.body..cues.end, &[0xBB], edits)? {
        for part in kept(data, point.body..point.end, &[0xB3, 0xB7], edits)? {
            if part.id == 0xB7 {
                kept(data, part.body..part.end, &[0xF7, 0xF1, 0xF0, 0xB2, 0x5378], edits)?;
            }
        }
    }
    Ok(())
}

fn webm_track(data: &[u8], track: &Element, edits: &mut Edits) -> Res<Video> {
    const KEPT: [u64; 16] = [
        0xD7, 0x73C5, 0x83, 0xB9, 0x88, 0x55AA, 0x9C, 0x23E383, 0x86, 0x63A2, 0xE0, 0x22B59C, 0x56AA, 0x56BB, 0x6DE7,
        0x6D80,
    ];
    let fields = kept(data, track.body..track.end, &KEPT, edits)?;
    match first(&fields, 0x83).map(|e| uint(data, e)).transpose()? {
        Some(1) => {}
        Some(2) => return Err(no_sound()),
        _ => return Err("a clip has to have one video track".into()),
    }
    if first(&fields, 0x6D80).is_some() {
        return Err("packed or locked video tracks are not allowed".into());
    }
    let codec = first(&fields, 0x86).map(|e| &data[e.body..e.end]);
    let codec = match codec {
        Some(b"V_VP9") => Codec::Vp9,
        Some(b"V_AV1") => Codec::Av1,
        _ => return Err("WebM clips have to hold VP9 or AV1 video".into()),
    };
    let picture = first(&fields, 0xE0).ok_or(DAMAGED)?;
    // Sizes, cropping, how it is shown and its colours.
    let picture = kept(
        data,
        picture.body..picture.end,
        &[0xB0, 0xBA, 0x54B0, 0x54BA, 0x54B2, 0x54AA, 0x54BB, 0x54CC, 0x54DD, 0x9A, 0x9D, 0x53B8, 0x53C0],
        edits,
    )?;
    let value = |id| first(&picture, id).map(|e| uint(data, e)).transpose();
    let (w, h) = (value(0xB0)?.ok_or(DAMAGED)?, value(0xBA)?.ok_or(DAMAGED)?);
    side(w, h)?;
    // A shown size in pixels (unit 0).
    if value(0x54B2)?.unwrap_or(0) == 0 {
        side(value(0x54B0)?.unwrap_or(w), value(0x54BA)?.unwrap_or(h))?;
    }
    if codec == Codec::Av1
        && let Some(private) = first(&fields, 0x63A2)
    {
        // Four bytes of the codec's settings, then its sequence header as in the stream.
        let from = private.body + 4;
        if from > private.end {
            return Err(DAMAGED.into());
        }
        av1(data, from, private.end - from, edits)?;
    } else if let Some(private) = first(&fields, 0x63A2) {
        // VP9 needs none; what is there is a few settings.
        if private.end - private.body > 32 {
            return Err(DAMAGED.into());
        }
    }
    let track = first(&fields, 0xD7).map(|e| uint(data, e)).transpose()?.ok_or(DAMAGED)?;
    let frame = first(&fields, 0x23E383).map(|e| uint(data, e)).transpose()?.unwrap_or(0);
    Ok(Video { track, codec, frame })
}

#[allow(clippy::too_many_arguments)]
fn block(
    data: &[u8],
    e: &Element,
    video: &Video,
    base: u64,
    lasts: Option<u64>,
    scale: u64,
    last: &mut u64,
    edits: &mut Edits,
) -> Res<()> {
    let (track, _, len) = vint(data, e.body)?;
    let head = e.body + len;
    let rel = i64::from(u16::try_from(num(data, head, 2)?).map_err(|_| DAMAGED)? as i16);
    let flags = *data.get(head + 2).ok_or(DAMAGED)?;
    let from = head + 3;
    if track != Some(video.track) || from > e.end || flags & 0x06 != 0 {
        return Err(DAMAGED.into());
    }
    let start = base.checked_add_signed(rel).ok_or(DAMAGED)?;
    // Where the frame ends, in nanoseconds: by what the block or the track says it lasts.
    let lasts = lasts.map_or(u128::from(video.frame), |l| u128::from(l) * u128::from(scale));
    let end = u128::from(start) * u128::from(scale) + lasts;
    *last = (*last).max(u64::try_from(end).unwrap_or(u64::MAX));
    seconds(*last, 1_000_000_000)?;
    match video.codec {
        Codec::Vp9 => vp9(get(data, from, e.end - from)?),
        Codec::Av1 => av1(data, from, e.end - from, edits),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
#[path = "clip_tests.rs"]
mod tests;
