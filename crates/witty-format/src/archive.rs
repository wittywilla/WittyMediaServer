// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The ZIP archive: reading one within the limits, one member at a time, and writing one.
//!
//! The reading is our own so that what a stranger sends is held to the format's rules: the list at the end and the
//! header of each member have to agree, members must not overlap, there is no ZIP64, encryption, link or second disk,
//! and `manifest.json` comes first, stored.

use std::collections::BTreeSet;
use std::io::{self, Cursor, Read, Seek, SeekFrom, Write};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;

use crate::limits::*;
use crate::names::valid_member_name;
use crate::{Error, MANIFEST, json};

/// What a member is, by its folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// `manifest.json`.
    Manifest,
    /// `images/`.
    Image,
    /// `clips/`.
    Clip,
    /// `subtitles/`.
    Subtitle,
    /// `data/`.
    Data,
    /// `fingerprints/`.
    Fingerprint,
    /// `signature.json`.
    Signature,
    /// `saves/`.
    Save,
    /// A tool's own.
    Other,
}

/// The kind a member's name says.
pub fn kind_of(name: &str) -> Kind {
    let low = name.to_ascii_lowercase();
    match low.split_once('/').map(|(folder, _)| folder) {
        Some("images") => Kind::Image,
        Some("clips") => Kind::Clip,
        Some("subtitles") => Kind::Subtitle,
        Some("data") => Kind::Data,
        Some("fingerprints") => Kind::Fingerprint,
        Some("saves") => Kind::Save,
        _ if low == MANIFEST => Kind::Manifest,
        _ if low == "signature.json" => Kind::Signature,
        _ => Kind::Other,
    }
}

fn limit_of(kind: Kind) -> u64 {
    match kind {
        Kind::Manifest => MAX_MANIFEST,
        Kind::Image => MAX_IMAGE,
        Kind::Clip => MAX_CLIP,
        Kind::Subtitle => MAX_SUBTITLE,
        Kind::Data => MAX_DATA,
        Kind::Fingerprint => MAX_FINGERPRINT,
        Kind::Signature => MAX_SIGNATURE,
        Kind::Save => MAX_SAVE,
        Kind::Other => MAX_OTHER,
    }
}

fn mb(bytes: u64) -> String {
    if bytes >= 1 << 20 { format!("{} MB", bytes >> 20) } else { format!("{} KB", bytes >> 10) }
}

fn check_picture(ext: &str, data: &[u8]) -> Result<(), String> {
    use image::ImageFormat;
    let want = match ext {
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "png" => ImageFormat::Png,
        "webp" => ImageFormat::WebP,
        _ => return Err("pictures have to be .jpg, .png or .webp".into()),
    };
    let unreadable = || "not a picture that can be read".to_owned();
    let reader = image::ImageReader::new(Cursor::new(data)).with_guessed_format().map_err(|_| unreadable())?;
    if reader.format().is_none() {
        return Err(unreadable());
    }
    if reader.format() != Some(want) {
        return Err(format!("the name says {ext} but it is something else"));
    }
    // Only the header is read: the size is known without unpacking the pixels.
    let (w, h) = reader.into_dimensions().map_err(|_| unreadable())?;
    if w == 0 || h == 0 || w > MAX_SIDE || h > MAX_SIDE || u64::from(w) * u64::from(h) > MAX_PIXELS {
        return Err(format!("pictures can be {MAX_SIDE} pixels a side and {MAX_PIXELS} pixels in all"));
    }
    Ok(())
}

/// Checks one member other than the manifest: its name, its size and what its folder says it holds.
pub fn check_member(name: &str, data: &[u8]) -> Result<(), Error> {
    if !valid_member_name(name) {
        return Err(Error::one(name, "a member's name has to be a plain relative name"));
    }
    let kind = kind_of(name);
    if data.len() as u64 > limit_of(kind) {
        return Err(Error::one(name, format!("larger than {} unpacked", mb(limit_of(kind)))));
    }
    let ext = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
    match kind {
        Kind::Image => check_picture(&ext, data),
        Kind::Clip => match ext.as_str() {
            "mp4" if data.get(4..8) == Some(b"ftyp") => Ok(()),
            "webm" if data.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) => Ok(()),
            _ => Err("clips have to be MP4 or WebM videos".into()),
        },
        Kind::Subtitle if !["srt", "vtt", "ass", "ssa"].contains(&ext.as_str()) => {
            Err("subtitles have to be .srt, .vtt, .ass or .ssa".into())
        }
        Kind::Subtitle if std::str::from_utf8(data).is_err() => Err("subtitles have to be UTF-8 text".into()),
        // Lines carry syllables, so only the lines themselves are counted; the member's size bounds the rest.
        Kind::Data => json::parse_with(data, usize::MAX).and_then(|v| {
            let lists = v.as_object().ok_or("not a JSON object")?;
            if lists.values().any(|l| l.as_array().is_some_and(|l| l.len() > MAX_LINES)) {
                return Err(format!("more than {MAX_LINES} lines"));
            }
            Ok(())
        }),
        _ => Ok(()),
    }
    .map_err(|what| Error::one(name, what))
}

/// Checks a member that is being put in, and takes out of a picture what isn't the picture.
pub fn cleaned_member(name: &str, data: Vec<u8>) -> Result<Vec<u8>, Error> {
    check_member(name, &data)?;
    if kind_of(name) != Kind::Image {
        return Ok(data);
    }
    let data = crate::picture::clean(data).map_err(|what| Error::one(name, what))?;
    // A turned picture was packed again.
    check_member(name, &data)?;
    Ok(data)
}

/// One member as the archive's list has it.
#[derive(Debug, Clone)]
struct Entry {
    name: String,
    deflated: bool,
    crc: u32,
    packed: u64,
    size: u64,
    /// Where the bytes start.
    data: u64,
}

/// An archive whose list has been read and checked. Members are unpacked only when asked for.
#[derive(Debug)]
pub struct Archive<R> {
    reader: R,
    entries: Vec<Entry>,
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    b.get(at..at + 2).map_or(0, |s| u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    b.get(at..at + 4).map_or(0, |s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn broken(what: impl Into<String>) -> Error {
    Error::one("", format!("the archive can't be read: {}", what.into()))
}

fn read_at<R: Read + Seek>(r: &mut R, at: u64, len: u64) -> Result<Vec<u8>, Error> {
    let io = |e: io::Error| broken(e.to_string());
    r.seek(SeekFrom::Start(at)).map_err(io)?;
    let mut out = Vec::new();
    r.by_ref().take(len).read_to_end(&mut out).map_err(io)?;
    if out.len() as u64 != len {
        return Err(broken("it ends too soon"));
    }
    Ok(out)
}

/// Whether the extra fields hold ZIP64 sizes.
fn has_zip64(mut extra: &[u8]) -> bool {
    while extra.len() >= 4 {
        if u16_at(extra, 0) == 1 {
            return true;
        }
        extra = extra.get(4 + usize::from(u16_at(extra, 2))..).unwrap_or(&[]);
    }
    false
}

/// The end record: how many members, and where the list is.
fn end_of<R: Read + Seek>(r: &mut R, len: u64) -> Result<(usize, u64, u64), Error> {
    let tail_len = len.min(22 + 65_535);
    let tail = read_at(r, len - tail_len, tail_len)?;
    let at = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| tail[i..].starts_with(b"PK\x05\x06") && usize::from(u16_at(&tail, i + 20)) == tail.len() - i - 22)
        .ok_or_else(|| broken("no list at its end"))?;
    let end = &tail[at..];
    let (count, size, offset) = (u16_at(end, 10), u32_at(end, 12), u32_at(end, 16));
    if u16_at(end, 4) != 0 || u16_at(end, 6) != 0 || u16_at(end, 8) != count {
        return Err(broken("it is split over several disks"));
    }
    if count == u16::MAX || size == u32::MAX || offset == u32::MAX {
        return Err(broken("it uses ZIP64"));
    }
    if usize::from(count) > MAX_MEMBERS {
        return Err(Error::one("", format!("the archive has more than {MAX_MEMBERS} members")));
    }
    let end_at = len - tail_len + at as u64;
    if u64::from(offset) + u64::from(size) != end_at || size > 1 << 20 {
        return Err(broken("its list is not where it says"));
    }
    Ok((usize::from(count), u64::from(offset), u64::from(size)))
}

impl<R: Read + Seek> Archive<R> {
    /// Reads and checks the list and every member's header. Nothing is unpacked.
    pub fn open(mut reader: R) -> Result<Archive<R>, Error> {
        let len = reader.seek(SeekFrom::End(0)).map_err(|e| broken(e.to_string()))?;
        if len > MAX_FILE + MAX_SAVES {
            return Err(Error::one("", format!("the file is larger than {}", mb(MAX_FILE))));
        }
        let (count, list_at, list_len) = end_of(&mut reader, len)?;
        let list = read_at(&mut reader, list_at, list_len)?;
        let mut entries = Vec::with_capacity(count);
        let mut spans = Vec::with_capacity(count);
        let mut seen = BTreeSet::new();
        let (mut total, mut others, mut saves, mut saves_packed) = (0u64, 0u64, 0u64, 0u64);
        let mut manifest_first = false;
        let mut at = 0usize;
        for _ in 0..count {
            let head = list
                .get(at..at + 46)
                .filter(|h| h.starts_with(b"PK\x01\x02"))
                .ok_or_else(|| broken("its list is damaged"))?;
            let (made_by, flags, method) = (u16_at(head, 4), u16_at(head, 8), u16_at(head, 10));
            let (crc, packed, size) = (u32_at(head, 16), u32_at(head, 20), u32_at(head, 24));
            let (name_len, extra_len, note_len) =
                (usize::from(u16_at(head, 28)), usize::from(u16_at(head, 30)), usize::from(u16_at(head, 32)));
            let (disk, mode, local) = (u16_at(head, 34), u32_at(head, 38) >> 16, u32_at(head, 42));
            let name = list.get(at + 46..at + 46 + name_len).ok_or_else(|| broken("its list is damaged"))?;
            let extra = list
                .get(at + 46 + name_len..at + 46 + name_len + extra_len)
                .ok_or_else(|| broken("its list is damaged"))?;
            at += 46 + name_len + extra_len + note_len;
            let name = std::str::from_utf8(name).map_err(|_| broken("a member's name is not text"))?.to_owned();
            let refuse = |what: &str| Error::one(name.clone(), what);
            let folder = name.ends_with('/') && size == 0;
            if !valid_member_name(name.strip_suffix('/').filter(|_| folder).unwrap_or(&name)) {
                return Err(refuse(
                    "a member's name has to be a plain relative name (letters, digits, . _ - and space)",
                ));
            }
            if !seen.insert(name.to_ascii_lowercase()) {
                return Err(refuse("the archive holds this name twice"));
            }
            if flags & 0x41 != 0 {
                return Err(refuse("encrypted members are not allowed"));
            }
            if method != 0 && method != 8 {
                return Err(refuse("only stored and deflated members are allowed"));
            }
            if disk != 0 || packed == u32::MAX || size == u32::MAX || local == u32::MAX || has_zip64(extra) {
                return Err(refuse("ZIP64 and several disks are not allowed"));
            }
            let kind_bits = mode & 0o170_000;
            if made_by >> 8 == 3 && !(kind_bits == 0 || kind_bits == 0o100_000 || (folder && kind_bits == 0o040_000)) {
                return Err(refuse("only ordinary files are allowed (no links)"));
            }
            let (packed, size, local) = (u64::from(packed), u64::from(size), u64::from(local));
            if method == 0 && packed != size {
                return Err(refuse("its two sizes don't agree"));
            }

            // The member's own header has to say the same.
            let head = read_at(&mut reader, local, 30)?;
            let (lname_len, lextra_len) = (u64::from(u16_at(&head, 26)), u64::from(u16_at(&head, 28)));
            let rest = read_at(&mut reader, local + 30, lname_len + lextra_len)?;
            let (lflags, later) = (u16_at(&head, 6), u16_at(&head, 6) & 8 != 0);
            let same = |mine: u32, theirs: u64| u64::from(mine) == theirs || (later && mine == 0);
            if !head.starts_with(b"PK\x03\x04")
                || lflags & 0x41 != 0
                || u16_at(&head, 8) != method
                || !same(u32_at(&head, 14), u64::from(crc))
                || !same(u32_at(&head, 18), packed)
                || !same(u32_at(&head, 22), size)
                || rest.get(..lname_len as usize) != Some(name.as_bytes())
            {
                return Err(refuse("its header and the archive's list don't agree"));
            }
            let data = local + 30 + lname_len + lextra_len;
            if data + packed > list_at {
                return Err(refuse("it runs into the archive's list"));
            }
            spans.push((local, data + packed));
            if name == MANIFEST {
                manifest_first = local == 0 && method == 0 && !later && lextra_len == 0;
            }
            if folder {
                continue;
            }
            let kind = kind_of(&name);
            if size > limit_of(kind) {
                return Err(refuse(&format!("larger than {} unpacked", mb(limit_of(kind)))));
            }
            if size > 1 << 20 && size > packed.max(1).saturating_mul(MAX_RATIO) {
                return Err(refuse("packed too tightly to be ordinary content"));
            }
            total += size;
            match kind {
                Kind::Other => others += size,
                Kind::Save => {
                    saves += size;
                    saves_packed += packed;
                }
                _ => {}
            }
            entries.push(Entry { name, deflated: method == 8, crc, packed, size, data });
        }
        if at != list.len() {
            return Err(broken("its list holds more than it says"));
        }
        spans.sort_unstable();
        if spans.windows(2).any(|w| w[0].1 > w[1].0) {
            return Err(broken("its members overlap"));
        }
        if len.saturating_sub(saves_packed) > MAX_FILE {
            return Err(Error::one("", format!("the file is larger than {}", mb(MAX_FILE))));
        }
        if total > MAX_UNPACKED {
            return Err(Error::one("", format!("the archive unpacks to more than {}", mb(MAX_UNPACKED))));
        }
        if others > MAX_OTHERS {
            return Err(Error::one("", format!("the other members are more than {} together", mb(MAX_OTHERS))));
        }
        if saves > MAX_SAVES {
            return Err(Error::one("", format!("the saves are more than {} together", mb(MAX_SAVES))));
        }
        if !entries.iter().any(|e| e.name == MANIFEST) {
            return Err(Error::one("", format!("the archive has no {MANIFEST}")));
        }
        if !manifest_first {
            return Err(Error::one(MANIFEST, "it has to come first in the archive, stored, with a plain header"));
        }
        Ok(Archive { reader, entries })
    }

    /// The names of the members, the manifest included.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|e| e.name.as_str())
    }

    /// Unpacks one member and checks it.
    pub fn read(&mut self, name: &str) -> Result<Vec<u8>, Error> {
        let e =
            self.entries.iter().find(|e| e.name == name).cloned().ok_or_else(|| Error::one(name, "not in the file"))?;
        let packed = read_at(&mut self.reader, e.data, e.packed)?;
        let bytes = if e.deflated {
            let mut out = Vec::new();
            // Never more than the list says, whatever really comes out.
            DeflateDecoder::new(packed.as_slice())
                .take(e.size + 1)
                .read_to_end(&mut out)
                .map_err(|err| Error::one(name, format!("can't be unpacked: {err}")))?;
            out
        } else {
            packed
        };
        if bytes.len() as u64 != e.size || crc32fast::hash(&bytes) != e.crc {
            return Err(Error::one(name, "it is damaged: not what the archive's list says"));
        }
        if e.name != MANIFEST {
            check_member(name, &bytes)?;
        }
        Ok(bytes)
    }
}

/// The date and time of a ZIP member, in its own two numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DosTime {
    /// Year from 1980, month and day.
    pub date: u16,
    /// Hour, minute and half seconds.
    pub time: u16,
}

impl Default for DosTime {
    /// 1 January 1980, the first day there is.
    fn default() -> Self {
        DosTime { date: 0x21, time: 0 }
    }
}

/// Writes an archive: the manifest first and stored, then the members in the order given. The same content gives the
/// same bytes. Pictures, clips and anything over 1 MB are stored, the rest deflated.
pub fn write<'a>(
    manifest: &'a [u8],
    members: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    time: DosTime,
) -> Result<Vec<u8>, Error> {
    let failed = |e: io::Error| Error::one("", format!("the archive can't be written: {e}"));
    let mut out = Vec::new();
    let mut list = Vec::new();
    let mut count = 0usize;
    // Saves have their own limit and do not count toward the file's.
    let mut saves = 0u64;
    let all = std::iter::once((MANIFEST, manifest)).chain(members);
    for (name, data) in all {
        count += 1;
        if count > MAX_MEMBERS {
            return Err(Error::one("", format!("the archive would have more than {MAX_MEMBERS} members")));
        }
        if !valid_member_name(name) || data.len() as u64 > limit_of(kind_of(name)) {
            return Err(Error::one(name, "this name or size is not allowed"));
        }
        let store = name == MANIFEST || matches!(kind_of(name), Kind::Image | Kind::Clip) || data.len() > 1 << 20;
        let packed = if store {
            None
        } else {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(data).map_err(failed)?;
            Some(enc.finish().map_err(failed)?)
        };
        let body = packed.as_deref().unwrap_or(data);
        if kind_of(name) == Kind::Save {
            saves += body.len() as u64;
        }
        if saves > MAX_SAVES || (out.len() as u64 + body.len() as u64).saturating_sub(saves) > MAX_FILE {
            return Err(Error::one("", format!("the file would be larger than {}", mb(MAX_FILE))));
        }
        // What the two headers share: version, flags, method, time, sum, sizes and the name's length.
        let mut common = Vec::with_capacity(26);
        for v in [20u16, 0, if store { 0 } else { 8 }, time.time, time.date] {
            common.extend_from_slice(&v.to_le_bytes());
        }
        // All of these fit: the limits above are far under 4 GB.
        for v in [crc32fast::hash(data), body.len() as u32, data.len() as u32] {
            common.extend_from_slice(&v.to_le_bytes());
        }
        common.extend_from_slice(&(name.len() as u16).to_le_bytes());
        common.extend_from_slice(&[0, 0]);

        let offset = out.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&common);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(body);

        list.extend_from_slice(b"PK\x01\x02");
        list.extend_from_slice(&0x0314u16.to_le_bytes()); // made on Unix
        list.extend_from_slice(&common);
        list.extend_from_slice(&[0; 6]); // no note, first disk, no inner attributes
        list.extend_from_slice(&(0o100_644u32 << 16).to_le_bytes());
        list.extend_from_slice(&offset.to_le_bytes());
        list.extend_from_slice(name.as_bytes());
    }
    let (at, len) = (out.len() as u32, list.len() as u32);
    out.extend_from_slice(&list);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(count as u16).to_le_bytes());
    out.extend_from_slice(&(count as u16).to_le_bytes());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(&at.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    if (out.len() as u64).saturating_sub(saves) > MAX_FILE {
        return Err(Error::one("", format!("the file would be larger than {}", mb(MAX_FILE))));
    }
    Ok(out)
}
