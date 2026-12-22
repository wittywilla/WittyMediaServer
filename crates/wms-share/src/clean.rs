// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Whether a video file can be sent to a stranger as it is: whether anything in it could say where it was made.
//!
//! A file sent unchanged is sent whole, so this looks at the file itself and lets through only what is known to hold
//! no place: the parts a player needs, and tags with nothing about a location. Anything not known, or not readable,
//! is a no.

use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::SystemTime,
};

/// The most of one part that is read to look inside it.
const MOST: u64 = 32 << 20;

/// How many files' answers are remembered.
const ROOM: usize = 256;

/// Words that mean a place, in a tag's name or in text where a name can't be told apart.
const PLACE_WORDS: [&str; 6] = ["location", "gps", "latitude", "longitude", "geotag", "iso6709"];

type Seen = (u64, Option<SystemTime>, Option<&'static str>);

/// The answers for files already looked at, so asking for a video piece by piece doesn't read it over each time.
#[derive(Debug, Default)]
pub(crate) struct Checked(Mutex<HashMap<PathBuf, Seen>>);

impl Checked {
    /// The type to send the file as, when it says nothing about where it was made. Reads the file; call from a thread
    /// that may block.
    pub(crate) fn content_type(&self, path: &Path) -> Option<&'static str> {
        let meta = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
        let (size, modified) = (meta.len(), meta.modified().ok());
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner).get(path).copied();
        if let Some((s, m, answer)) = known
            && (s, m) == (size, modified)
        {
            return answer;
        }
        // Not under the lock: a slow disk would hold up everyone else's videos too.
        let answer = File::open(path).ok().and_then(|mut file| look(&mut file, size));
        let mut seen = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if seen.len() >= ROOM {
            seen.clear();
        }
        seen.insert(path.to_owned(), (size, modified, answer));
        answer
    }
}

fn look<R: Read + Seek>(file: &mut R, size: u64) -> Option<&'static str> {
    let mut start = [0; 8];
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_exact(&mut start).ok()?;
    if start[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        matroska(file, size).then_some("video/webm")
    } else if &start[4..] == b"ftyp" {
        mp4(file, size).then_some("video/mp4")
    } else {
        None
    }
}

fn read_part<R: Read + Seek>(file: &mut R, at: u64, length: u64) -> Option<Vec<u8>> {
    if length > MOST {
        return None;
    }
    let mut part = vec![0; usize::try_from(length).ok()?];
    file.seek(SeekFrom::Start(at)).ok()?;
    file.read_exact(&mut part).ok()?;
    Some(part)
}

fn names_a_place(bytes: &[u8]) -> bool {
    let lower = bytes.to_ascii_lowercase();
    PLACE_WORDS.iter().any(|word| lower.windows(word.len()).any(|w| w == word.as_bytes()))
}

// MP4 and QuickTime.

fn mp4<R: Read + Seek>(file: &mut R, size: u64) -> bool {
    let (mut at, mut movie) = (0, false);
    while at < size {
        let Some(head) = read_part(file, at, 8.min(size - at)) else { return false };
        if head.len() < 8 {
            return false;
        }
        let mut length = u64::from(u32::from_be_bytes([head[0], head[1], head[2], head[3]]));
        let mut header = 8;
        if length == 1 {
            let Some(long) = read_part(file, at + 8, 8) else { return false };
            length = long.iter().fold(0, |n, b| n << 8 | u64::from(*b));
            header = 16;
        } else if length == 0 {
            length = size - at;
        }
        if length < header || length > size - at {
            return false;
        }
        match &head[4..8] {
            b"ftyp" | b"mdat" | b"free" | b"skip" | b"wide" | b"pdin" | b"styp" | b"sidx" | b"mfra" | b"moof" => {}
            b"moov" => {
                let Some(body) = read_part(file, at + header, length - header) else { return false };
                if !moov(&body) {
                    return false;
                }
                movie = true;
            }
            // Anything else, such as a block of camera notes, could say anything.
            _ => return false,
        }
        at += length;
    }
    movie
}

/// The boxes inside one, or None when they don't add up.
fn boxes(mut body: &[u8]) -> Option<Vec<([u8; 4], &[u8])>> {
    let mut out = Vec::new();
    while !body.is_empty() {
        // QuickTime ends some lists with four zeros.
        if body.len() < 8 {
            return body.iter().all(|b| *b == 0).then_some(out);
        }
        let length = u32::from_be_bytes(body[..4].try_into().ok()?);
        let kind: [u8; 4] = body[4..8].try_into().ok()?;
        let (header, length) = match length {
            0 => (8, body.len()),
            1 => (16, usize::try_from(u64::from_be_bytes(body.get(8..16)?.try_into().ok()?)).ok()?),
            n => (8, usize::try_from(n).ok()?),
        };
        if length < header || length > body.len() {
            return None;
        }
        out.push((kind, &body[header..length]));
        body = &body[length..];
    }
    Some(out)
}

fn each(body: &[u8], ok: impl Fn(&[u8; 4], &[u8]) -> bool) -> bool {
    boxes(body).is_some_and(|list| list.iter().all(|(kind, inner)| ok(kind, inner)))
}

fn moov(body: &[u8]) -> bool {
    each(body, |kind, inner| match kind {
        b"mvhd" | b"iods" | b"mvex" | b"free" | b"skip" => true,
        b"trak" => trak(inner),
        b"udta" => user_data(inner),
        b"meta" => meta(inner),
        _ => false,
    })
}

fn trak(body: &[u8]) -> bool {
    each(body, |kind, inner| match kind {
        b"tkhd" | b"edts" | b"tref" | b"free" | b"skip" => true,
        b"mdia" => boxes(inner).is_some_and(|list| {
            // Pictures, sound and time codes. A track of text or data can hold where each moment was filmed.
            list.iter().any(|(kind, h)| kind == b"hdlr" && matches!(h.get(8..12), Some(b"vide" | b"soun" | b"tmcd")))
                && list.iter().all(|(kind, _)| matches!(kind, b"mdhd" | b"hdlr" | b"minf" | b"elng" | b"free"))
        }),
        b"udta" => user_data(inner),
        b"meta" => meta(inner),
        _ => false,
    })
}

fn user_data(body: &[u8]) -> bool {
    each(body, |kind, inner| match kind {
        b"free" | b"skip" => true,
        b"name" => !names_a_place(inner),
        b"meta" => meta(inner),
        // The place a phone notes (©xyz, loci) is here, and so are a maker's own notes.
        _ => false,
    })
}

fn meta(body: &[u8]) -> bool {
    // QuickTime's has no version and flags; the other has four bytes of them.
    let inner = if body.get(4..8) == Some(b"hdlr") { Some(body) } else { body.get(4..) };
    inner.is_some_and(|inner| {
        each(inner, |kind, inner| match kind {
            b"hdlr" | b"free" | b"skip" => true,
            // The names of the tags below, as phones write them.
            b"keys" => !names_a_place(inner),
            b"ilst" => tags(inner),
            _ => false,
        })
    })
}

fn tags(body: &[u8]) -> bool {
    each(body, |kind, inner| match kind {
        [0xA9, b'x', b'y', b'z'] | b"loci" => false,
        // A cover picture can carry a camera's notes of its own.
        b"covr" => !inner.windows(4).any(|w| w == b"Exif") && !names_a_place(inner),
        b"----" => !names_a_place(inner),
        _ => true,
    })
}

// WebM and Matroska.

/// A variable length number: its value and how many bytes it took. `marker` keeps the length bit, as ids are written.
/// A size of all ones means unknown.
fn number<R: Read>(file: &mut R, marker: bool) -> Option<(Option<u64>, u64)> {
    let mut first = [0; 1];
    file.read_exact(&mut first).ok()?;
    let length = first[0].leading_zeros() + 1;
    if length > 8 {
        return None;
    }
    let mask = if marker { 0xFF } else { 0xFF_u8.checked_shr(length).unwrap_or(0) };
    let mut value = u64::from(first[0] & mask);
    for _ in 1..length {
        let mut next = [0; 1];
        file.read_exact(&mut next).ok()?;
        value = value << 8 | u64::from(next[0]);
    }
    let unknown = !marker && value == (1 << (7 * length)) - 1;
    Some(((!unknown).then_some(value), u64::from(length)))
}

/// The next element: its id, its size when known, and how long its header is.
fn element<R: Read>(file: &mut R) -> Option<(u64, Option<u64>, u64)> {
    let (id, a) = number(file, true)?;
    let (size, b) = number(file, false)?;
    Some((id?, size, a + b))
}

fn matroska<R: Read + Seek>(file: &mut R, size: u64) -> bool {
    walk_matroska(file, size).is_some()
}

/// Some when the whole file was walked and nothing in it could hold a place.
fn walk_matroska<R: Read + Seek>(file: &mut R, size: u64) -> Option<()> {
    file.seek(SeekFrom::Start(0)).ok()?;
    let (_, Some(head), head_header) = element(file)? else { return None };
    let mut at = head_header.checked_add(head)?;
    file.seek(SeekFrom::Start(at)).ok()?;
    let (0x1853_8067, segment, header) = element(file)? else { return None };
    at += header;
    let end = match segment {
        Some(n) => at.checked_add(n).filter(|end| *end == size)?,
        None => size,
    };
    let mut tracks = false;
    while at < end {
        file.seek(SeekFrom::Start(at)).ok()?;
        let (id, length, header) = element(file)?;
        // A part of unknown length can't be stepped over, so what follows it can't be seen.
        let (body, length) = (at + header, length?);
        at = body.checked_add(length).filter(|next| *next <= end)?;
        match id {
            // Index, facts about the whole, frames, cues, chapters, padding and checksums.
            0x114D_9B74 | 0x1549_A966 | 0x1F43_B675 | 0x1C53_BB6B | 0x1043_A770 | 0xEC | 0xBF => {}
            0x1654_AE6B => {
                only_picture_and_sound(&read_part(file, body, length)?)?;
                tracks = true;
            }
            0x1254_C367 => {
                if names_a_place(&read_part(file, body, length)?) {
                    return None;
                }
            }
            // Attached files and anything unknown.
            _ => return None,
        }
    }
    tracks.then_some(())
}

/// Some when every track is a picture or sound.
fn only_picture_and_sound(tracks: &[u8]) -> Option<()> {
    let mut rest = tracks;
    while !rest.is_empty() {
        let (id, length, _) = element(&mut rest)?;
        let (entry, after) = rest.split_at_checked(usize::try_from(length?).ok()?)?;
        rest = after;
        if id != 0xAE {
            continue;
        }
        let mut fields = entry;
        while !fields.is_empty() {
            let (id, length, _) = element(&mut fields)?;
            let (value, after) = fields.split_at_checked(usize::try_from(length?).ok()?)?;
            fields = after;
            // Track type: 1 is picture, 2 is sound.
            if id == 0x83 && !matches!(value, [1 | 2]) {
                return None;
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn boxed(kind: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(body.len() + 8).expect("small").to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        out
    }

    fn track(handler: &[u8]) -> Vec<u8> {
        let mut hdlr = vec![0; 8];
        hdlr.extend_from_slice(handler);
        boxed(b"trak", &boxed(b"mdia", &boxed(b"hdlr", &hdlr)))
    }

    fn movie(extra: &[u8], after: &[u8]) -> Vec<u8> {
        let mut moov = boxed(b"mvhd", &[0; 20]);
        moov.extend(track(b"vide"));
        moov.extend_from_slice(extra);
        let mut file = boxed(b"ftyp", b"isom");
        file.extend(boxed(b"mdat", &[1; 16]));
        file.extend(boxed(b"moov", &moov));
        file.extend_from_slice(after);
        file
    }

    fn says(file: &[u8]) -> Option<&'static str> {
        look(&mut Cursor::new(file), file.len() as u64)
    }

    fn keyed(name: &str) -> Vec<u8> {
        let mut meta = boxed(b"hdlr", &[0; 24]);
        meta.extend(boxed(b"keys", &boxed(b"mdta", name.as_bytes())));
        boxed(b"meta", &meta)
    }

    #[test]
    fn a_plain_movie_is_let_through() {
        assert_eq!(says(&movie(&[], &[])), Some("video/mp4"));
        assert_eq!(says(&movie(&keyed("com.apple.quicktime.model"), &[])), Some("video/mp4"));
        assert_eq!(says(&movie(&track(b"soun"), &[])), Some("video/mp4"));
    }

    #[test]
    fn every_way_of_noting_a_place_is_held_back() {
        let xyz = boxed(b"udta", &boxed(b"\xa9xyz", b"+52.0+004.0/"));
        let loci = boxed(b"udta", &boxed(b"loci", &[0; 12]));
        let phone = keyed("com.apple.quicktime.location.ISO6709");
        for extra in [xyz, loci, phone, track(b"meta"), track(b"text"), boxed(b"uuid", &[0; 20])] {
            assert_eq!(says(&movie(&extra, &[])), None, "{extra:?}");
        }
        assert_eq!(says(&movie(&[], &boxed(b"uuid", b"<x:xmpmeta/>"))), None);
        // Something stuck on the end, and a file cut short.
        assert_eq!(says(&movie(&[], b"more")), None);
        let whole = movie(&[], &[]);
        assert_eq!(says(&whole[..whole.len() - 4]), None);
        assert_eq!(says(b"not a video at all"), None);
    }

    fn ebml(id: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.push(0x80 | u8::try_from(body.len()).expect("short"));
        out.extend_from_slice(body);
        out
    }

    fn webm(kind: u8, extra: &[u8]) -> Vec<u8> {
        let tracks = ebml(&[0x16, 0x54, 0xAE, 0x6B], &ebml(&[0xAE], &ebml(&[0x83], &[kind])));
        let mut segment = tracks;
        segment.extend(ebml(&[0x1F, 0x43, 0xB6, 0x75], &[0; 8]));
        segment.extend_from_slice(extra);
        let mut file = ebml(&[0x1A, 0x45, 0xDF, 0xA3], &[0; 4]);
        file.extend(ebml(&[0x18, 0x53, 0x80, 0x67], &segment));
        file
    }

    #[test]
    fn a_webm_is_walked_to_its_end() {
        assert_eq!(says(&webm(1, &[])), Some("video/webm"));
        let tags = [0x12, 0x54, 0xC3, 0x67];
        assert_eq!(says(&webm(1, &ebml(&tags, b"ENCODER"))), Some("video/webm"));
        assert_eq!(says(&webm(1, &ebml(&tags, b"LOCATION"))), None);
        assert_eq!(says(&webm(0x11, &[])), None, "a track of text");
        assert_eq!(says(&webm(1, &ebml(&[0x19, 0x41, 0xA4, 0x69], b"file"))), None, "an attachment");
    }
}
