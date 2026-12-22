// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The original of a shared picture as a stranger gets it: the picture itself untouched, bit for bit, without what the
//! camera and other programs noted beside it, the place it was taken above all.
//!
//! JPEG, PNG and WebP are put together again from the parts a picture needs and nothing else. HEIF and TIFF can't be
//! taken apart like that: the place is blanked where it stands, and the file is only sent when nothing in it names one
//! any more. Everything else (a camera's RAW file, what can't be read) isn't sent.

use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use exif::{Context, In, Reader, Tag};
use wms_pictures::{PictureKind, Slots, small_copy_name, sniff, write_atomic};

use crate::Error;

/// The largest picture that is cleaned: it is held in memory, one at a time.
const LARGEST: u64 = 256 << 20;

/// Words that mean notes about a place in a file that is sent whole. All long enough not to turn up in a picture's own
/// bytes by chance.
const PLACE_WORDS: [&[u8]; 6] = [b"adobe:ns:meta", b"latitude", b"longitude", b"location", b"iso6709", b"geotag"];

/// The cleaned copy of a picture, made once and kept in `images`, and its size. A picture that can't be cleaned is not
/// found. Call from a thread that may block.
pub(crate) fn cleaned(source: &Path, images: &Path, slots: &Slots) -> Result<(PathBuf, u64), Error> {
    let meta = fs::metadata(source).ok().filter(fs::Metadata::is_file).ok_or(Error::NotFound)?;
    let key = format!("original:{}|{}", source.display(), meta.len());
    let out = images.join(small_copy_name(&key, meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), 0));
    let kept = || fs::metadata(&out).ok().filter(|m| m.is_file() && m.len() > 0).map(|m| m.len());
    if let Some(size) = kept() {
        return Ok((out, size));
    }
    if meta.len() > LARGEST {
        return Err(Error::NotFound);
    }
    let _turn = slots.take();
    if let Some(size) = kept() {
        return Ok((out, size));
    }
    let bytes = fs::read(source).map_err(|_| Error::NotFound)?;
    let clean = clean(bytes).ok_or(Error::NotFound)?;
    write_atomic(&out, &clean).map_err(|e| Error::Broken(e.to_string()))?;
    Ok((out, clean.len() as u64))
}

/// A picture without its notes. None when that can't be made sure of.
fn clean(bytes: Vec<u8>) -> Option<Vec<u8>> {
    match sniff(&bytes) {
        Some(PictureKind::Jpeg) => jpeg(&bytes),
        Some(PictureKind::Png) => png(&bytes),
        Some(PictureKind::Webp) => webp(&bytes),
        Some(PictureKind::Gif | PictureKind::Bmp) => Some(bytes).filter(|b| !names_a_place(b)),
        _ if bytes.get(4..8) == Some(b"ftyp") || plain_tiff(&bytes) => blanked(bytes),
        _ => None,
    }
}

fn names_a_place(bytes: &[u8]) -> bool {
    PLACE_WORDS.iter().any(|word| bytes.windows(word.len()).any(|w| w.eq_ignore_ascii_case(word)))
}

/// Notes that say only which way up the picture was held, or none when it is upright.
fn upright(tiff: &[u8]) -> Option<Vec<u8>> {
    let mut reader = Reader::new();
    reader.continue_on_error(true);
    let notes = reader.read_raw(tiff.to_vec()).or_else(|e| e.distill_partial_result(|_| {})).ok()?;
    let way = notes.get_field(Tag::Orientation, In::PRIMARY)?.value.get_uint(0)?;
    let way = u8::try_from(way).ok().filter(|w| (2..=8).contains(w))?;
    let mut out = b"II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
    out.extend_from_slice(&[way, 0, 0, 0, 0, 0, 0, 0]);
    Some(out)
}

fn jpeg(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b.get(..2)?.to_vec();
    let (mut at, mut turned) = (2, false);
    loop {
        // Any number of 0xFF may stand before a marker.
        if *b.get(at)? != 0xFF {
            return None;
        }
        while *b.get(at)? == 0xFF {
            at += 1;
        }
        let marker = b[at];
        at += 1;
        if marker == 0xD9 {
            out.extend_from_slice(&[0xFF, 0xD9]);
            // What lies behind the end is not the picture's: a second picture with notes of its own, or a video.
            return Some(out);
        }
        let length = usize::from(u16::from_be_bytes([*b.get(at)?, *b.get(at + 1)?]));
        let body = b.get(at + 2..at + length)?;
        let keep = match marker {
            0xE0 => body.starts_with(b"JFIF\0"),
            0xE2 => body.starts_with(b"ICC_PROFILE\0"),
            0xEE => body.starts_with(b"Adobe"),
            0xE1..=0xEF | 0xFE => false,
            _ => true,
        };
        if keep {
            out.extend_from_slice(&[0xFF, marker]);
            out.extend_from_slice(&b[at..at + length]);
        } else if marker == 0xE1
            && !turned
            && let Some(notes) = body.strip_prefix(b"Exif\0\0").and_then(upright)
        {
            turned = true;
            out.extend_from_slice(&[0xFF, 0xE1]);
            out.extend_from_slice(&u16::try_from(notes.len() + 8).ok()?.to_be_bytes());
            out.extend_from_slice(b"Exif\0\0");
            out.extend_from_slice(&notes);
        }
        at += length;
        if marker == 0xDA {
            // The pixels, up to the next marker that isn't part of them.
            let from = at;
            while !(*b.get(at)? == 0xFF && !matches!(*b.get(at + 1)?, 0 | 0xD0..=0xD7)) {
                at += 1;
            }
            out.extend_from_slice(&b[from..at]);
        }
    }
}

fn png(b: &[u8]) -> Option<Vec<u8>> {
    const KEPT: [&[u8; 4]; 20] = [
        b"IHDR", b"PLTE", b"IDAT", b"IEND", b"tRNS", b"cHRM", b"gAMA", b"iCCP", b"sBIT", b"sRGB", b"bKGD", b"hIST",
        b"pHYs", b"sPLT", b"cICP", b"mDCV", b"cLLI", b"acTL", b"fcTL", b"fdAT",
    ];
    let mut out = b.get(..8)?.to_vec();
    let mut at = 8;
    loop {
        let length = usize::try_from(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?)).ok()?;
        let end = at.checked_add(length)?.checked_add(12)?;
        let chunk = b.get(at..end)?;
        if KEPT.iter().any(|k| chunk[4..8] == k[..]) {
            out.extend_from_slice(chunk);
        }
        if &chunk[4..8] == b"IEND" {
            return Some(out);
        }
        at = end;
    }
}

fn webp(b: &[u8]) -> Option<Vec<u8>> {
    const KEPT: [&[u8; 4]; 7] = [b"VP8X", b"VP8 ", b"VP8L", b"ALPH", b"ANIM", b"ANMF", b"ICCP"];
    /// In the first byte of VP8X: there are camera notes, and notes as XMP.
    const NOTES: u8 = 0x08;
    const XMP: u8 = 0x04;
    let mut out = b.get(..12)?.to_vec();
    let size = usize::try_from(u32::from_le_bytes(b[4..8].try_into().ok()?)).ok()?;
    let all = b.get(..size.checked_add(8)?)?;
    let (mut at, mut flags) = (12, None);
    while at < all.len() {
        let length = usize::try_from(u32::from_le_bytes(all.get(at + 4..at + 8)?.try_into().ok()?)).ok()?;
        let body = all.get(at + 8..(at + 8).checked_add(length)?)?;
        let name = &all[at..at + 4];
        if KEPT.iter().any(|k| name == &k[..]) {
            if name == b"VP8X" {
                flags = Some(out.len() + 8);
            }
            out.extend_from_slice(&all[at..at + 8]);
            out.extend_from_slice(body);
            if length % 2 == 1 {
                out.push(0);
            }
            if name == b"VP8X" {
                *out.get_mut(flags?)? &= !(NOTES | XMP);
            }
        } else if name == b"EXIF"
            && let Some(notes) = upright(body.strip_prefix(b"Exif\0\0").unwrap_or(body))
            && let Some(flags) = flags
            && out[flags] & NOTES == 0
        {
            out[flags] |= NOTES;
            out.extend_from_slice(b"EXIF");
            out.extend_from_slice(&u32::try_from(notes.len()).ok()?.to_le_bytes());
            out.extend_from_slice(&notes);
        }
        at += 8 + length + length % 2;
    }
    let size = u32::try_from(out.len() - 8).ok()?.to_le_bytes();
    out[4..8].copy_from_slice(&size);
    Some(out)
}

// ---------------------------------------------------------------------------
// HEIF and TIFF
// ---------------------------------------------------------------------------

/// Whether this is a TIFF picture and not a camera's RAW file, which looks like one and keeps previews with notes of
/// their own inside: those have a maker's own tags or further pictures (SubIFDs) in them.
fn plain_tiff(b: &[u8]) -> bool {
    if !(b.starts_with(b"II*\0") || b.starts_with(b"MM\0*")) {
        return false;
    }
    let Some(tiff) = Tiff::at(b, 0) else { return false };
    let Some(first) = tiff.u32(b, 4) else { return false };
    let Some(entries) = tiff.entries(b, first) else { return false };
    // SubIFDs, and the version of a DNG. More than one picture behind each other is no plain one either.
    let alone = tiff.u32(b, first + 2 + entries.len() * 12) == Some(0);
    alone && !entries.iter().any(|e| matches!(tiff.u16(b, *e), Some(0x014A | 0xC612)))
}

/// The file with the place it names blanked. None when it still names one, or when that can't be told.
fn blanked(mut b: Vec<u8>) -> Option<Vec<u8>> {
    let mut starts: Vec<usize> = Vec::new();
    if b.starts_with(b"II*\0") || b.starts_with(b"MM\0*") {
        starts.push(0);
    } else {
        for head in [b"Exif\0\0II*\0", b"Exif\0\0MM\0*"] {
            starts.extend(b.windows(head.len()).enumerate().filter(|(_, w)| w == head).map(|(at, _)| at + 6));
        }
    }
    for start in starts {
        blank_place(&mut b, start);
    }
    blank_xmp(&mut b);
    let clean = !names_a_place(&b)
        && match Reader::new().read_from_container(&mut Cursor::new(&b)) {
            // The place, and the newsroom's notes (IPTC, and as an image editor keeps them), which can name a town.
            Ok(notes) => notes.fields().all(|f| {
                f.tag.context() != Context::Gps
                    && !(f.tag.context() == Context::Tiff && matches!(f.tag.number(), 33723 | 34377))
            }),
            Err(exif::Error::NotFound(_)) => true,
            Err(_) => false,
        };
    clean.then_some(b)
}

/// How to read the notes that start somewhere in a file.
struct Tiff {
    start: usize,
    little: bool,
}

impl Tiff {
    fn at(b: &[u8], start: usize) -> Option<Tiff> {
        Some(Tiff { start, little: *b.get(start)? == b'I' })
    }

    fn u16(&self, b: &[u8], at: usize) -> Option<u16> {
        let from = self.start.checked_add(at)?;
        let two = b.get(from..from.checked_add(2)?)?.try_into().ok()?;
        Some(if self.little { u16::from_le_bytes(two) } else { u16::from_be_bytes(two) })
    }

    fn u32(&self, b: &[u8], at: usize) -> Option<usize> {
        let from = self.start.checked_add(at)?;
        let four = b.get(from..from.checked_add(4)?)?.try_into().ok()?;
        usize::try_from(if self.little { u32::from_le_bytes(four) } else { u32::from_be_bytes(four) }).ok()
    }

    /// Where each entry of a list stands.
    fn entries(&self, b: &[u8], list: usize) -> Option<Vec<usize>> {
        let count = usize::from(self.u16(b, list)?);
        Some((0..count).map(|n| list + 2 + n * 12).collect())
    }
}

/// Overwrites the place in the notes that start at `start`, and what points at it. Whether it worked is judged after.
fn blank_place(b: &mut [u8], start: usize) -> Option<()> {
    let tiff = Tiff::at(b, start)?;
    let first = tiff.u32(b, 4)?;
    for entry in tiff.entries(b, first)? {
        if tiff.u16(b, entry)? != 0x8825 {
            continue;
        }
        let list = tiff.u32(b, entry + 8)?;
        for of in tiff.entries(b, list)? {
            let each = match tiff.u16(b, of + 2)? {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 => 4,
                _ => 8,
            };
            let length = tiff.u32(b, of + 4)?.checked_mul(each)?;
            if length > 4 {
                let from = start.checked_add(tiff.u32(b, of + 8)?)?;
                b.get_mut(from..from.checked_add(length)?)?.fill(0);
            }
            b.get_mut(start + of..start + of + 12)?.fill(0);
        }
        // What pointed at it becomes padding: four bytes of nothing.
        let (tag, kind, count) = (0xEA1C_u16, 7_u16, 4_u32);
        let mut nothing = Vec::with_capacity(12);
        if tiff.little {
            nothing.extend_from_slice(&tag.to_le_bytes());
            nothing.extend_from_slice(&kind.to_le_bytes());
            nothing.extend_from_slice(&count.to_le_bytes());
        } else {
            nothing.extend_from_slice(&tag.to_be_bytes());
            nothing.extend_from_slice(&kind.to_be_bytes());
            nothing.extend_from_slice(&count.to_be_bytes());
        }
        nothing.extend_from_slice(&[0; 4]);
        b.get_mut(start + entry..start + entry + 12)?.copy_from_slice(&nothing);
    }
    Some(())
}

/// Overwrites notes written as XMP with spaces, which is how XMP is padded.
fn blank_xmp(b: &mut [u8]) {
    let (open, close) = (b"<x:xmpmeta", b"</x:xmpmeta>");
    let mut from = 0;
    while let Some(at) = b[from..].windows(open.len()).position(|w| w == open).map(|n| from + n) {
        let Some(end) = b[at..].windows(close.len()).position(|w| w == close).map(|n| at + n + close.len()) else {
            return;
        };
        b[at..end].fill(b' ');
        from = end;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const SECRET: &str = "Hidden Harbour";

    fn has(bytes: &[u8], words: &str) -> bool {
        bytes.windows(words.len()).any(|w| w == words.as_bytes())
    }

    /// Notes with an orientation and a place: 10 degrees north.
    fn notes(way: u8) -> Vec<u8> {
        let mut t = b"II*\0\x08\0\0\0\x02\0".to_vec();
        t.extend_from_slice(&[0x12, 0x01, 3, 0, 1, 0, 0, 0, way, 0, 0, 0]);
        t.extend_from_slice(&[0x25, 0x88, 4, 0, 1, 0, 0, 0, 38, 0, 0, 0]);
        t.extend_from_slice(&[0; 4]);
        // At 38: the place, with one value of its own size and one kept behind the list.
        t.extend_from_slice(&[2, 0]);
        t.extend_from_slice(&[1, 0, 2, 0, 2, 0, 0, 0, b'N', 0, 0, 0]);
        t.extend_from_slice(&[2, 0, 5, 0, 3, 0, 0, 0, 68, 0, 0, 0]);
        t.extend_from_slice(&[0; 4]);
        for n in [10u32, 1, 30, 1, 77, 1] {
            t.extend_from_slice(&n.to_le_bytes());
        }
        t
    }

    fn picture(kind: image::ImageFormat) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        image::RgbImage::from_fn(40, 24, |x, y| image::Rgb([x as u8 * 5, y as u8 * 9, 80]))
            .write_to(&mut out, kind)
            .unwrap();
        out.into_inner()
    }

    fn same_pixels(a: &[u8], b: &[u8]) {
        assert_eq!(image::load_from_memory(a).unwrap().to_rgb8(), image::load_from_memory(b).unwrap().to_rgb8());
    }

    fn way_of(bytes: &[u8]) -> Option<u32> {
        let notes = Reader::new().read_from_container(&mut Cursor::new(bytes)).ok()?;
        assert!(notes.fields().all(|f| f.tag == Tag::Orientation), "nothing but which way up it is");
        notes.get_field(Tag::Orientation, In::PRIMARY)?.value.get_uint(0)
    }

    #[test]
    fn a_jpeg_keeps_its_pixels_and_which_way_up_it_is_and_nothing_else() {
        let plain = picture(image::ImageFormat::Jpeg);
        let mut told = plain[..2].to_vec();
        for (marker, body) in [
            (0xE1, [&b"Exif\0\0"[..], &notes(6)].concat()),
            (0xE1, format!("http://ns.adobe.com/xap/1.0/\0{SECRET}").into_bytes()),
            (0xED, format!("Photoshop 3.0\0{SECRET}").into_bytes()),
            (0xFE, SECRET.as_bytes().to_vec()),
        ] {
            told.extend_from_slice(&[0xFF, marker]);
            told.extend_from_slice(&u16::try_from(body.len() + 2).unwrap().to_be_bytes());
            told.extend_from_slice(&body);
        }
        told.extend_from_slice(&plain[2..]);
        told.extend_from_slice(SECRET.as_bytes());
        let sent = clean(told).unwrap();
        assert!(!has(&sent, SECRET));
        assert_eq!(way_of(&sent), Some(6));
        same_pixels(&sent, &plain);
        assert_eq!(clean(plain[..plain.len() / 2].to_vec()), None, "half a picture");
    }

    #[test]
    fn a_png_and_a_webp_lose_their_notes() {
        let plain = picture(image::ImageFormat::Png);
        // Behind the header, which is 8 + 25 bytes. Nobody checks the sum of what is dropped.
        let mut told = plain[..33].to_vec();
        for (name, body) in [(b"tEXt", SECRET.as_bytes()), (b"eXIf", &notes(1)[..])] {
            told.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
            told.extend_from_slice(name);
            told.extend_from_slice(body);
            told.extend_from_slice(&[0; 4]);
        }
        told.extend_from_slice(&plain[33..]);
        told.extend_from_slice(SECRET.as_bytes());
        assert_eq!(clean(told).unwrap(), plain);

        let plain = picture(image::ImageFormat::WebP);
        let mut told = b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x0c\0\0\0\x27\0\0\x17\0\0".to_vec();
        told.extend_from_slice(&plain[12..]);
        for (name, body) in [(b"EXIF", notes(8)), (b"XMP ", SECRET.as_bytes().to_vec())] {
            told.extend_from_slice(name);
            told.extend_from_slice(&u32::try_from(body.len()).unwrap().to_le_bytes());
            told.extend_from_slice(&body);
            told.extend_from_slice(&vec![0; body.len() % 2]);
        }
        let size = u32::try_from(told.len() - 8).unwrap().to_le_bytes();
        told[4..8].copy_from_slice(&size);
        let sent = clean(told).unwrap();
        assert!(!has(&sent, SECRET));
        assert_eq!(way_of(&sent), Some(8));
        same_pixels(&sent, &plain);
    }

    #[test]
    fn a_place_is_blanked_where_it_can_not_be_cut_out() {
        let sent = clean(notes(6)).unwrap();
        assert_eq!(sent.len(), notes(6).len());
        let left = Reader::new().read_raw(sent.clone()).unwrap();
        assert!(left.fields().all(|f| f.tag.context() != Context::Gps));
        assert_eq!(left.get_field(Tag::Orientation, In::PRIMARY).unwrap().value.get_uint(0), Some(6));
        assert!(!sent.windows(4).any(|w| w == 77u32.to_le_bytes()), "the numbers are gone too");
        let told = [notes(1), b"<x:xmpmeta xmlns:x='adobe:ns:meta/'>Latitude</x:xmpmeta>".to_vec()].concat();
        assert!(!has(&clean(told).unwrap(), "Latitude"));
        // Notes that don't end can't be blanked.
        assert_eq!(clean([notes(1), b"<x:xmpmeta xmlns:x='adobe:ns:meta/'>".to_vec()].concat()), None);
    }

    #[test]
    fn what_is_not_known_is_not_sent() {
        assert_eq!(clean(b"junk".to_vec()), None);
        assert_eq!(clean(Vec::new()), None);
        // A RAW file has pictures inside pictures.
        let mut raw = notes(1);
        raw[10..12].copy_from_slice(&[0x4A, 0x01]);
        assert_eq!(clean(raw), None);
        let gif = picture(image::ImageFormat::Gif);
        assert_eq!(clean(gif.clone()).as_deref(), Some(gif.as_slice()));
        assert_eq!(clean([gif, b"Location: here".to_vec()].concat()), None);
    }
}
