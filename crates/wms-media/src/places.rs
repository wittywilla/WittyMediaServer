// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where a video or sound file says it was recorded, and what is sent instead to someone who may not see that: the
//! same file, byte for byte and as long, with the place written over. Only the file's structure is read, never its
//! picture or sound, and what was found is remembered until the file changes. A file that keeps places beside the
//! sound and picture as they play, or that can't be read, isn't sent as it is at all.

use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, PoisonError},
    time::SystemTime,
};

/// What a file says of where it was recorded.
#[derive(Debug, Clone)]
pub enum Found {
    /// Nothing: it is sent as it is.
    Nowhere,
    /// Written in it: it is sent with these bytes in place of its own.
    Written(Arc<Patches>),
    /// Kept as it plays, or not to be told: the file isn't handed over.
    Withheld,
}

/// The bytes that stand in for some of a file's own.
#[derive(Debug, Default)]
pub struct Patches(Vec<(u64, Vec<u8>)>);

impl Patches {
    /// Puts them into a piece of the file that begins `at` bytes in.
    pub fn apply(&self, at: u64, piece: &mut [u8]) {
        let end = at + piece.len() as u64;
        for (from, bytes) in &self.0 {
            let to = from + bytes.len() as u64;
            let (a, b) = ((*from).max(at), to.min(end));
            if a < b {
                piece[(a - at) as usize..(b - at) as usize]
                    .copy_from_slice(&bytes[(a - from) as usize..(b - from) as usize]);
            }
        }
    }
}

type Key = (PathBuf, u64);
type Kept = (u64, Option<SystemTime>, Found);

static SEEN: LazyLock<Mutex<HashMap<Key, Kept>>> = LazyLock::new(Mutex::default);
const MOST_SEEN: usize = 20_000;

/// Looks at the file at `path`, or at the `length` bytes of it from `start` (a file inside a disc image). Blocks.
pub fn find(path: &Path, start: u64, length: Option<u64>) -> Found {
    let Ok(file) = File::open(path) else { return Found::Withheld };
    let Ok(about) = file.metadata() else { return Found::Withheld };
    let (size, modified) = (about.len(), about.modified().ok());
    let key = (path.to_owned(), start);
    if let Some((s, m, found)) = SEEN.lock().unwrap_or_else(PoisonError::into_inner).get(&key)
        && (*s, *m) == (size, modified)
    {
        return found.clone();
    }
    let len = size.saturating_sub(start);
    let mut scan = Scan { file, start, len: length.map_or(len, |l| l.min(len)), patches: Vec::new(), steps: 0 };
    let found = match scan.look() {
        Some(()) if scan.patches.is_empty() => Found::Nowhere,
        Some(()) => Found::Written(Arc::new(Patches(scan.patches))),
        None => Found::Withheld,
    };
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if seen.len() >= MOST_SEEN {
        seen.clear();
    }
    seen.insert(key, (size, modified, found.clone()));
    found
}

const PLACE_WORDS: [&str; 6] = ["location", "gps", "latitude", "longitude", "geotag", "iso6709"];
/// The most of one part that is read at a time.
const MOST: u64 = 32 * 1024 * 1024;
/// The most parts a file is walked through.
const MOST_STEPS: u32 = 500_000;

fn names_place(text: &[u8]) -> bool {
    // Text in two-byte letters reads the same once its empty halves are gone.
    let text: Vec<u8> = text.iter().filter(|b| **b != 0).map(u8::to_ascii_lowercase).collect();
    PLACE_WORDS.iter().any(|w| text.windows(w.len()).any(|at| at == w.as_bytes()))
}

fn be(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |n, b| (n << 8) | u64::from(*b))
}

fn le(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0, |n, b| (n << 8) | u64::from(*b))
}

/// An MP4 box: its kind, where it starts, how long its header is and where it ends.
#[derive(Clone, Copy)]
struct Boxed {
    kind: [u8; 4],
    at: u64,
    body: u64,
    end: u64,
}

struct Scan {
    file: File,
    start: u64,
    len: u64,
    patches: Vec<(u64, Vec<u8>)>,
    steps: u32,
}

impl Scan {
    fn read(&mut self, at: u64, n: u64) -> Option<Vec<u8>> {
        if n > MOST || at.checked_add(n)? > self.len {
            return None;
        }
        self.file.seek(SeekFrom::Start(self.start + at)).ok()?;
        let mut out = vec![0; usize::try_from(n).ok()?];
        self.file.read_exact(&mut out).ok()?;
        Some(out)
    }

    fn step(&mut self) -> Option<()> {
        self.steps += 1;
        (self.steps < MOST_STEPS).then_some(())
    }

    fn look(&mut self) -> Option<()> {
        let head = self.read(0, self.len.min(12))?;
        if head.len() < 4 {
            return None;
        }
        if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
            return self.matroska();
        }
        if head.len() >= 8 && matches!(&head[4..8], b"ftyp" | b"moov" | b"mdat" | b"wide") {
            return self.mp4();
        }
        match &head[..4] {
            b"fLaC" => self.flac(0),
            b"OggS" => self.ogg(),
            b"RIFF" => self.chunks(false),
            b"FORM" => self.chunks(true),
            b"DSD " => {
                let at = le(&self.read(20, 8)?);
                if at == 0 { Some(()) } else { self.id3(at).map(|_| ()) }
            }
            // MIDI says nothing of places.
            b"MThd" => Some(()),
            b"wvpk" | b"MAC " | b"MPCK" | [0x7F, 0xFE, 0x80, 0x01] => self.ape(),
            [b'I', b'D', b'3', _] => {
                let after = self.id3(0)?;
                if self.read(after, 4).is_some_and(|m| m == b"fLaC") {
                    return self.flac(after);
                }
                self.ape()
            }
            // MPEG sound (MP3, AAC) and AC-3, which begin with a frame.
            [0xFF, second, ..] if second & 0xE0 == 0xE0 => self.ape(),
            [0x0B, 0x77, ..] => self.ape(),
            _ => None,
        }
    }

    fn boxed(&mut self, at: u64, end: u64) -> Option<Boxed> {
        self.step()?;
        let head = self.read(at, 8)?;
        let kind: [u8; 4] = head[4..8].try_into().ok()?;
        let (size, header) = match be(&head[..4]) {
            0 => (end - at, 8),
            1 => (be(&self.read(at + 8, 8)?), 16),
            n => (n, 8),
        };
        let stop = at.checked_add(size)?;
        (size >= header && stop <= end).then_some(Boxed { kind, at, body: at + header, end: stop })
    }

    fn inside(&mut self, mut at: u64, end: u64) -> Option<Vec<Boxed>> {
        let mut all = Vec::new();
        while at + 8 <= end {
            // Padding at the end.
            if self.read(at, 8)?.iter().all(|b| *b == 0) {
                break;
            }
            let found = self.boxed(at, end)?;
            at = found.end;
            all.push(found);
        }
        Some(all)
    }

    /// Makes a box into empty space of the same length.
    fn empty(&mut self, b: Boxed) -> Option<()> {
        let length = b.end - b.body;
        if length > MOST {
            return None;
        }
        self.patches.push((b.at + 4, b"free".to_vec()));
        self.patches.push((b.body, vec![0; usize::try_from(length).ok()?]));
        Some(())
    }

    fn mp4(&mut self) -> Option<()> {
        let top = self.inside(0, self.len)?;
        let mut movie = false;
        for b in top {
            match &b.kind {
                b"moov" => {
                    movie = true;
                    self.holder(b, 0)?;
                }
                b"meta" => self.meta(b)?,
                b"udta" => self.holder(b, 0)?,
                b"uuid" => self.xmp(b)?,
                _ => {}
            }
        }
        movie.then_some(())
    }

    fn holder(&mut self, of: Boxed, depth: u8) -> Option<()> {
        if depth > 8 {
            return None;
        }
        for b in self.inside(of.body, of.end)? {
            match &b.kind {
                b"trak" => {
                    self.track(b)?;
                    self.holder(b, depth + 1)?;
                }
                b"udta" | b"mdia" => self.holder(b, depth + 1)?,
                b"meta" => self.meta(b)?,
                [0xA9, b'x', b'y', b'z'] | b"loci" => self.empty(b)?,
                // Camera makers' own lists of places.
                b"GPS " | b"gps " => return None,
                b"XMP_" | b"uuid" => self.xmp(b)?,
                _ => {}
            }
        }
        Some(())
    }

    fn xmp(&mut self, b: Boxed) -> Option<()> {
        let length = b.end - b.body;
        // Other things kept in a uuid box can be large; a description is not.
        if length > MOST {
            return Some(());
        }
        let body = self.read(b.body, length)?;
        let described = &b.kind == b"XMP_" || body.windows(9).any(|w| w == b"<x:xmpmet" || w == b"<?xpacket");
        if described && names_place(&body) {
            self.empty(b)?;
        }
        Some(())
    }

    /// Named values: Apple's by key, and iTunes' by their own boxes.
    fn meta(&mut self, of: Boxed) -> Option<()> {
        // QuickTime's has no version before what it holds; MP4's has.
        let plain = self.read(of.body, 8).is_some_and(|h| &h[4..8] == b"hdlr");
        let parts = self.inside(of.body + if plain { 0 } else { 4 }, of.end)?;
        let mut keys = Vec::new();
        if let Some(b) = parts.iter().find(|b| &b.kind == b"keys") {
            let body = self.read(b.body, b.end - b.body)?;
            let mut at = 8;
            while at + 8 <= body.len() {
                let size = usize::try_from(be(&body[at..at + 4])).ok()?;
                if size < 8 || at + size > body.len() {
                    return None;
                }
                keys.push(names_place(&body[at + 8..at + size]));
                at += size;
            }
        }
        for list in parts.iter().filter(|b| &b.kind == b"ilst") {
            for item in self.inside(list.body, list.end)? {
                let number = usize::try_from(u32::from_be_bytes(item.kind)).ok()?;
                let place = match &item.kind {
                    [0xA9, b'x', b'y', b'z'] => true,
                    // A value of a program's own, named inside it.
                    b"----" => names_place(&self.read(item.body, (item.end - item.body).min(256))?),
                    _ => number >= 1 && keys.get(number - 1) == Some(&true),
                };
                if place {
                    self.empty(item)?;
                }
            }
        }
        for b in parts.iter().filter(|b| matches!(&b.kind, b"XMP_" | b"uuid")) {
            self.xmp(*b)?;
        }
        Some(())
    }

    /// Refuses a track that keeps places as the file plays.
    fn track(&mut self, of: Boxed) -> Option<()> {
        let parts = self.inside(of.body, of.end)?;
        let mdia = *parts.iter().find(|b| &b.kind == b"mdia")?;
        let parts = self.inside(mdia.body, mdia.end)?;
        let handler = *parts.iter().find(|b| &b.kind == b"hdlr")?;
        let described = self.read(handler.body + 8, 4)? == b"meta";
        let Some(minf) = parts.iter().find(|b| &b.kind == b"minf").copied() else { return (!described).then_some(()) };
        let stbl = self.inside(minf.body, minf.end)?.into_iter().find(|b| &b.kind == b"stbl");
        let Some(stbl) = stbl else { return (!described).then_some(()) };
        let stsd = self.inside(stbl.body, stbl.end)?.into_iter().find(|b| &b.kind == b"stsd")?;
        for entry in self.inside(stsd.body + 8, stsd.end)? {
            match &entry.kind {
                b"gpmd" | b"camm" | b"rtmd" | b"djmd" | b"dbgi" => return None,
                // Apple's timed values name what they hold: most are about the picture, some are places.
                b"mebx" => {
                    let body = self.read(entry.body, entry.end - entry.body)?;
                    if names_place(&body) {
                        return None;
                    }
                }
                _ if described => return None,
                _ => {}
            }
        }
        Some(())
    }

    /// An EBML element: its number, where its body starts and how long it is (none: not said).
    fn element(&mut self, at: u64, end: u64) -> Option<(u64, u64, Option<u64>)> {
        self.step()?;
        let head = self.read(at, (end - at).min(12))?;
        let (id, size, header) = ebml(&head)?;
        Some((id, at + header as u64, size))
    }

    fn matroska(&mut self) -> Option<()> {
        let (_, body, size) = self.element(0, self.len)?;
        let at = body.checked_add(size?)?;
        let (id, mut at, size) = self.element(at, self.len)?;
        if id != 0x1853_8067 {
            return None;
        }
        let end = size.map_or(Some(self.len), |s| at.checked_add(s))?.min(self.len);
        let mut tracks = false;
        while at + 2 <= end {
            let (id, body, size) = self.element(at, end)?;
            let next = body.checked_add(size?)?;
            if next > end {
                return None;
            }
            match id {
                0x1654_AE6B => {
                    let held = self.read(body, next - body)?;
                    for (id, entry, _) in elements(&held)? {
                        // TrackEntry, then its TrackType: 0x21 is timed values.
                        if id == 0xAE && elements(entry)?.iter().any(|(id, v, _)| *id == 0x83 && be(v) == 0x21) {
                            return None;
                        }
                    }
                    tracks = true;
                }
                0x1254_C367 => {
                    let held = self.read(body, next - body)?;
                    self.tags(&held, body, false, 0)?;
                }
                _ => {}
            }
            at = next;
        }
        tracks.then_some(())
    }

    /// Writes over the values of tags named for places, and the checksums that covered them.
    fn tags(&mut self, held: &[u8], base: u64, place: bool, depth: u8) -> Option<bool> {
        if depth > 8 {
            return None;
        }
        let all = elements(held)?;
        // A SimpleTag's name, or that of one it is inside.
        let place = place || all.iter().any(|(id, v, _)| *id == 0x45A3 && names_place(v));
        let mut wrote = false;
        for (id, value, at) in &all {
            match id {
                0x7373 | 0x67C8 => wrote |= self.tags(value, base + *at as u64, place, depth + 1)?,
                0x4487 | 0x4485 if place => {
                    self.patches.push((base + *at as u64, vec![0; value.len()]));
                    wrote = true;
                }
                _ => {}
            }
        }
        if wrote {
            // A checksum (CRC-32, four bytes) no longer fits: it becomes empty space (Void) of the same length.
            for (id, value, at) in &all {
                if *id == 0xBF && value.len() == 4 {
                    self.patches.push((base + *at as u64 - 2, vec![0xEC, 0x84, 0, 0, 0, 0]));
                }
            }
        }
        Some(wrote)
    }

    /// An ID3v2 tag at `at`; answers where it ends.
    fn id3(&mut self, at: u64) -> Option<u64> {
        let head = self.read(at, 10)?;
        let (version, flags) = (head[3], head[5]);
        let synch = |b: &[u8]| b.iter().fold(0u64, |n, b| (n << 7) | u64::from(b & 0x7F));
        let size = synch(&head[6..10]);
        let end = at + 10 + size;
        // Tags written with their bytes reshuffled aren't read.
        if &head[..3] != b"ID3" || !(2..=4).contains(&version) || flags & 0x80 != 0 {
            return None;
        }
        let mut from = at + 10;
        if flags & 0x40 != 0 {
            let extended = self.read(from, 4)?;
            from += if version == 4 { synch(&extended) } else { be(&extended) + 4 };
        }
        let (name, header) = if version == 2 { (3, 6) } else { (4, 10) };
        while from + header <= end {
            self.step()?;
            let frame = self.read(from, header)?;
            if frame[0] == 0 {
                break;
            }
            let length = match version {
                2 => be(&frame[3..6]),
                3 => be(&frame[4..8]),
                _ => synch(&frame[4..8]),
            };
            let body = from + header;
            let next = body.checked_add(length).filter(|n| *n <= end)?;
            let id = &frame[..name];
            if matches!(id, b"TXXX" | b"TXX" | b"GEOB" | b"GEO" | b"PRIV") {
                let held = self.read(body, length)?;
                // Compressed or coded frames can't be read.
                if version > 2 && frame[9] & if version == 3 { 0xC0 } else { 0x0C } != 0 {
                    return None;
                }
                let described = match id {
                    b"TXXX" | b"TXX" => &held[..described(&held)],
                    _ => &held[..],
                };
                if names_place(described) {
                    self.patches.push((body, vec![0; held.len()]));
                }
            }
            from = next;
        }
        Some(end + if flags & 0x10 != 0 { 10 } else { 0 })
    }

    /// An APEv2 tag at the end of the file, before an old ID3 tag if there is one.
    fn ape(&mut self) -> Option<()> {
        let mut end = self.len;
        if end >= 128 && self.read(end - 128, 3)? == b"TAG" {
            end -= 128;
        }
        if end < 32 {
            return Some(());
        }
        let foot = self.read(end - 32, 32)?;
        if &foot[..8] != b"APETAGEX" {
            return Some(());
        }
        let (size, count) = (le(&foot[12..16]), le(&foot[16..20]));
        let from = end.checked_sub(size).filter(|_| size >= 32)?;
        let held = self.read(from, size - 32)?;
        let mut at = 0;
        for _ in 0..count {
            let length = usize::try_from(le(held.get(at..at + 4)?)).ok()?;
            let key = held.get(at + 8..)?.iter().position(|b| *b == 0)?;
            let value = at + 8 + key + 1;
            let next = value.checked_add(length).filter(|n| *n <= held.len())?;
            if names_place(&held[at + 8..at + 8 + key]) {
                self.patches.push((from + value as u64, vec![0; length]));
            }
            at = next;
        }
        Some(())
    }

    fn flac(&mut self, from: u64) -> Option<()> {
        let mut at = from + 4;
        loop {
            self.step()?;
            let head = self.read(at, 4)?;
            let length = be(&head[1..4]);
            if head[0] & 0x7F == 4 {
                let held = self.read(at + 4, length)?;
                for (start, new) in comments(&held)? {
                    self.patches.push((at + 4 + start as u64, new));
                }
            }
            at += 4 + length;
            if head[0] & 0x80 != 0 {
                return (at <= self.len).then_some(());
            }
        }
    }

    /// The comments are in the second packet of each stream, which may run over several pages.
    fn ogg(&mut self) -> Option<()> {
        struct Stream {
            packet: u32,
            // The second packet, and where each piece of it lies: (in the packet, in a page, page number, length).
            held: Vec<u8>,
            lies: Vec<(usize, usize, usize, usize)>,
        }
        let mut streams: HashMap<u64, Stream> = HashMap::new();
        let mut pages: Vec<(u64, Vec<u8>)> = Vec::new();
        let mut at = 0;
        let mut read = 0u64;
        while at + 27 <= self.len && (streams.is_empty() || streams.values().any(|s| s.packet < 2)) {
            self.step()?;
            let head = self.read(at, 27)?;
            if &head[..4] != b"OggS" {
                return None;
            }
            let lacing = self.read(at + 27, u64::from(head[26]))?;
            let header = 27 + lacing.len();
            let length = header as u64 + lacing.iter().map(|n| u64::from(*n)).sum::<u64>();
            read += length;
            if read > MOST {
                return None;
            }
            let page = self.read(at, length)?;
            let stream = streams.entry(le(&head[14..18])).or_insert_with(|| Stream {
                packet: 0,
                held: Vec::new(),
                lies: Vec::new(),
            });
            let mut from = header;
            for size in &lacing {
                let size = usize::from(*size);
                if stream.packet == 1 {
                    stream.lies.push((stream.held.len(), from, pages.len(), size));
                    stream.held.extend_from_slice(&page[from..from + size]);
                }
                from += size;
                if size < 255 {
                    stream.packet += 1;
                }
            }
            pages.push((at, page));
            at += length;
        }
        let mut wrote = vec![false; pages.len()];
        for stream in streams.values() {
            if stream.packet < 2 {
                return None;
            }
            let held = &stream.held;
            let skip = if held.starts_with(b"OpusTags") {
                8
            } else if held.starts_with(b"\x03vorbis") || held.starts_with(b"\x81theora") {
                7
            } else if held.first().is_some_and(|b| b & 0x7F == 4) {
                4
            } else if names_place(held) {
                return None;
            } else {
                continue;
            };
            for (start, new) in comments(held.get(skip..)?)? {
                let start = skip + start;
                for &(in_packet, in_page, page, length) in &stream.lies {
                    let (a, b) = (start.max(in_packet), (start + new.len()).min(in_packet + length));
                    if a < b {
                        let to = in_page + a - in_packet;
                        pages[page].1[to..to + b - a].copy_from_slice(&new[a - start..b - start]);
                        wrote[page] = true;
                    }
                }
            }
        }
        for ((at, mut page), wrote) in pages.into_iter().zip(wrote) {
            if wrote {
                page[22..26].fill(0);
                let sum = ogg_sum(&page);
                page[22..26].copy_from_slice(&sum.to_le_bytes());
                self.patches.push((at, page));
            }
        }
        Some(())
    }

    /// WAV and AVI (`RIFF`) and AIFF (`FORM`).
    fn chunks(&mut self, big: bool) -> Option<()> {
        let mut at = 12;
        let mut ends = Vec::new();
        while at + 8 <= self.len {
            self.step()?;
            let head = self.read(at, 8)?;
            let size = if big { be(&head[4..8]) } else { le(&head[4..8]) };
            let body = at + 8;
            let next = body.checked_add(size + (size & 1))?;
            match &head[..4] {
                // Another part of a long AVI, and the lists that say what its streams are.
                b"RIFF" => {
                    at += 12;
                    continue;
                }
                b"LIST" => {
                    let kind = self.read(body, 4)?;
                    if kind == b"hdrl" || kind == b"strl" {
                        ends.push(next);
                        at += 12;
                        continue;
                    }
                }
                // A stream of text or data beside the picture: cameras keep places in one.
                b"strh" if matches!(self.read(body, 4)?.as_slice(), b"txts" | b"dats") => return None,
                b"id3 " | b"ID3 " => {
                    self.id3(body)?;
                }
                b"_PMX" => {
                    let held = self.read(body, size)?;
                    if names_place(&held) {
                        self.patches.push((body, vec![b' '; held.len()]));
                    }
                }
                _ => {}
            }
            // A recording cut short ends inside its sound.
            at = next;
        }
        Some(())
    }
}

/// How much of a `TXXX` frame's body is its description.
fn described(body: &[u8]) -> usize {
    let Some(&coding) = body.first() else { return 0 };
    let rest = &body[1..];
    let end = if coding == 1 || coding == 2 {
        rest.chunks_exact(2).position(|c| c == [0, 0]).map(|n| n * 2)
    } else {
        rest.iter().position(|b| *b == 0)
    };
    end.map_or(body.len(), |n| n + 1)
}

/// The Vorbis comments named for places, as (where, what to write there instead).
fn comments(held: &[u8]) -> Option<Vec<(usize, Vec<u8>)>> {
    let number = |at: usize| Some(usize::try_from(le(held.get(at..at + 4)?)).ok()?);
    let mut at = 4usize.checked_add(number(0)?)?;
    let count = number(at)?;
    at += 4;
    let mut out = Vec::new();
    for _ in 0..count {
        let length = number(at)?;
        at += 4;
        let text = held.get(at..at.checked_add(length)?)?;
        let name = text.split(|b| *b == b'=').next().unwrap_or_default();
        if names_place(name) && length >= 2 {
            let mut new = vec![b' '; length];
            new[..2].copy_from_slice(b"X=");
            out.push((at, new));
        }
        at += length;
    }
    Some(out)
}

/// An EBML element at the start of `bytes`: number, length of body (none: not said) and length of header.
fn ebml(bytes: &[u8]) -> Option<(u64, Option<u64>, usize)> {
    let width = |first: u8| (first != 0).then(|| first.leading_zeros() as usize + 1);
    let id_width = width(*bytes.first()?)?;
    let id = be(bytes.get(..id_width)?);
    let size_width = width(*bytes.get(id_width)?)?;
    let all = be(bytes.get(id_width..id_width + size_width)?);
    let mask = (1u64 << (7 * size_width)) - 1;
    let size = all & mask;
    Some((id, (size != mask).then_some(size), id_width + size_width))
}

/// The elements in a body held whole: number, body and where that body starts.
fn elements(held: &[u8]) -> Option<Vec<(u64, &[u8], usize)>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < held.len() {
        let (id, size, header) = ebml(&held[at..])?;
        let from = at + header;
        let to = from.checked_add(usize::try_from(size?).ok()?)?;
        out.push((id, held.get(from..to)?, from));
        at = to;
    }
    Some(out)
}

fn ogg_sum(page: &[u8]) -> u32 {
    page.iter().fold(0u32, |sum, byte| {
        let mut sum = sum ^ (u32::from(*byte) << 24);
        for _ in 0..8 {
            sum = if sum & 0x8000_0000 != 0 { (sum << 1) ^ 0x04C1_1DB7 } else { sum << 1 };
        }
        sum
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn boxed(kind: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(body.len() + 8).unwrap().to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    fn track(handler: &[u8], entry: &[u8]) -> Vec<u8> {
        let hdlr = boxed(b"hdlr", &[&[0; 8][..], handler, &[0; 13]].concat());
        let stsd = boxed(b"stsd", &[&[0; 4][..], &1u32.to_be_bytes(), entry].concat());
        let minf = boxed(b"minf", &boxed(b"stbl", &stsd));
        boxed(b"trak", &boxed(b"mdia", &[hdlr, minf].concat()))
    }

    fn movie(extra: &[u8]) -> Vec<u8> {
        let video = track(b"vide", &boxed(b"avc1", &[0; 20]));
        let moov = boxed(b"moov", &[&video[..], extra].concat());
        [boxed(b"ftyp", b"qt  "), boxed(b"mdat", b"sound and picture"), moov].concat()
    }

    fn sent(name: &str, file: &[u8]) -> (Found, Vec<u8>) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, file).unwrap();
        let found = find(&path, 0, None);
        let mut out = file.to_vec();
        if let Found::Written(p) = &found {
            // In pieces, as a range is sent.
            for (n, piece) in out.chunks_mut(7).enumerate() {
                p.apply(n as u64 * 7, piece);
            }
        }
        (found, out)
    }

    fn says(bytes: &[u8], what: &str) -> bool {
        bytes.windows(what.len()).any(|w| w == what.as_bytes())
    }

    const HERE: &str = "+52.1000+005.1000/";

    #[test]
    fn every_kind_of_place_in_an_mp4_is_written_over() {
        let udta = boxed(b"udta", &[boxed(b"\xa9xyz", HERE.as_bytes()), boxed(b"loci", HERE.as_bytes())].concat());
        let name = b"mdtacom.apple.quicktime.location.ISO6709";
        let key = boxed(&name[..4], &name[4..]);
        let keys = boxed(b"keys", &[&[0; 4][..], &1u32.to_be_bytes(), &key].concat());
        let ilst = boxed(b"ilst", &boxed(&1u32.to_be_bytes(), &boxed(b"data", HERE.as_bytes())));
        let hdlr = boxed(b"hdlr", &[0; 24]);
        let meta = boxed(b"meta", &[hdlr, keys, ilst].concat());
        let in_track = boxed(b"trak", &[&track(b"soun", &boxed(b"mp4a", &[0; 20]))[8..], &udta].concat());
        let file = movie(&[udta.clone(), meta, in_track].concat());
        let (found, out) = sent("a.mov", &file);
        assert!(matches!(found, Found::Written(_)));
        assert!(!says(&out, "+52.1000") && says(&out, "sound and picture"));
        assert_eq!(out.len(), file.len());
        // What is sent reads as a file with no place.
        assert!(matches!(sent("b.mov", &out).0, Found::Nowhere));
    }

    #[test]
    fn places_kept_as_it_plays_and_files_that_cannot_be_read_are_withheld() {
        for entry in [boxed(b"gpmd", &[0; 8]), boxed(b"camm", &[0; 8]), boxed(b"mebx", b"mdtalocation.ISO6709")] {
            assert!(matches!(sent("a.mp4", &movie(&track(b"meta", &entry))).0, Found::Withheld));
        }
        let turned = boxed(b"mebx", b"mdtavideo-orientation");
        assert!(matches!(sent("a.mp4", &movie(&track(b"meta", &turned))).0, Found::Nowhere));
        let mut cut = movie(&[]);
        cut.truncate(cut.len() - 5);
        assert!(matches!(sent("a.mp4", &cut).0, Found::Withheld));
        assert!(matches!(sent("a.wma", b"0&\xb2u\x8ef\xcf\x11 and more").0, Found::Withheld));
        assert!(matches!(sent("a.ts", &[0x47; 400]).0, Found::Withheld));
    }

    fn element(id: u32, body: &[u8]) -> Vec<u8> {
        let mut out: Vec<u8> = id.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
        out.extend_from_slice(&(0x1000_0000u32 | u32::try_from(body.len()).unwrap()).to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn matroska_location_tags_are_written_over_and_their_checksum_voided() {
        let simple = element(0x67C8, &[element(0x45A3, b"LOCATION"), element(0x4487, HERE.as_bytes())].concat());
        let sum = vec![0xBF, 0x84, 1, 2, 3, 4];
        let tags = element(0x1254_C367, &[sum, element(0x7373, &simple)].concat());
        let tracks = element(0x1654_AE6B, &element(0xAE, &element(0x83, &[1])));
        let segment = element(0x1853_8067, &[tracks, element(0x1F43_B675, b"cluster"), tags].concat());
        let file = [element(0x1A45_DFA3, &[]), segment].concat();
        let (found, out) = sent("a.mkv", &file);
        assert!(matches!(found, Found::Written(_)));
        assert!(!says(&out, "+52.1000") && says(&out, "cluster"));
        assert!(!out.windows(6).any(|w| w == [0xBF, 0x84, 1, 2, 3, 4]));
    }

    #[test]
    fn places_in_sound_tags_are_written_over() {
        let comment = |text: &str| [&u32::try_from(text.len()).unwrap().to_le_bytes()[..], text.as_bytes()].concat();
        let list = [comment("maker"), 2u32.to_le_bytes().to_vec(), comment("TITLE=Here"), comment("LOCATION=52.1")];
        let list = list.concat();
        let block = [&[0x84][..], &u32::try_from(list.len()).unwrap().to_be_bytes()[1..], &list].concat();
        let (_, out) = sent("a.flac", &[b"fLaC".to_vec(), block].concat());
        assert!(!says(&out, "52.1") && says(&out, "TITLE=Here"));

        let frame =
            |id: &[u8], body: &[u8]| [id, &u32::try_from(body.len()).unwrap().to_be_bytes(), &[0, 0], body].concat();
        let frames = [frame(b"TIT2", b"\0Location"), frame(b"TXXX", b"\0location\x0052.1")].concat();
        let size = u8::try_from(frames.len()).unwrap();
        let (_, out) = sent("a.mp3", &[&b"ID3\x03\0\0\0\0\0"[..], &[size], &frames, &[0xFF, 0xFB, 0, 0]].concat());
        assert!(!says(&out, "52.1") && says(&out, "Location"));

        // An Ogg page is given its checksum again.
        let page = |packet: &[u8], n: u32| {
            let mut page = [&b"OggS\0\0"[..], &[0; 8], &7u32.to_le_bytes(), &n.to_le_bytes(), &[0; 4]].concat();
            page.push(1);
            page.push(u8::try_from(packet.len()).unwrap());
            page.extend_from_slice(packet);
            let sum = ogg_sum(&page);
            page[22..26].copy_from_slice(&sum.to_le_bytes());
            page
        };
        let tags = [b"OpusTags".to_vec(), comment("maker"), 1u32.to_le_bytes().to_vec(), comment("LOCATION=52.1")];
        let file = [page(b"OpusHead", 0), page(&tags.concat(), 1)].concat();
        let (_, out) = sent("a.opus", &file);
        assert!(!says(&out, "52.1"));
        let mut second = out[page(b"OpusHead", 0).len()..].to_vec();
        let sum = second[22..26].to_vec();
        second[22..26].fill(0);
        assert_eq!(sum, ogg_sum(&second).to_le_bytes());
    }
}
