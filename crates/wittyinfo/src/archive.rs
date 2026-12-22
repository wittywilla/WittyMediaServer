// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The ZIP archive: reading one within the limits, and writing one.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read, Write};

use serde_json::Value;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::info::{Error, Info};
use crate::{
    MANIFEST, MAX_FILE, MAX_IMAGE, MAX_MANIFEST, MAX_MEMBERS, MAX_OTHER, MAX_PIXELS, MAX_RATIO, MAX_SUBTITLE,
    MAX_UNPACKED,
};

/// Whether a member's name is safe: a plain relative name of letters, digits, space and `. _ -`, in at most three
/// folders, with nothing that climbs out.
pub fn valid_member_name(name: &str) -> bool {
    let part_ok = |p: &str| {
        let b = p.as_bytes();
        (1..=100).contains(&b.len())
            && (b[0].is_ascii_alphanumeric() || b[0] == b'_')
            && b.iter().all(|c| c.is_ascii_alphanumeric() || b" ._-".contains(c))
    };
    !name.contains("..") && name.split('/').count() <= 4 && name.split('/').all(part_ok)
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Manifest,
    Image,
    Subtitle,
    Other,
}

fn kind_of(name: &str) -> Kind {
    let low = name.to_ascii_lowercase();
    if low == MANIFEST {
        Kind::Manifest
    } else if low.starts_with("images/") {
        Kind::Image
    } else if low.starts_with("subtitles/") {
        Kind::Subtitle
    } else {
        Kind::Other
    }
}

fn limit_of(kind: Kind) -> u64 {
    match kind {
        Kind::Manifest => MAX_MANIFEST,
        Kind::Image => MAX_IMAGE,
        Kind::Subtitle => MAX_SUBTITLE,
        Kind::Other => MAX_OTHER,
    }
}

fn check_picture(name: &str, data: &[u8]) -> Result<(), String> {
    use image::ImageFormat;
    let ext = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
    let want = match ext.as_str() {
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "png" => ImageFormat::Png,
        "webp" => ImageFormat::WebP,
        _ => return Err("pictures have to be .jpg, .png or .webp".into()),
    };
    let unreadable = |_| "not a picture that can be read".to_owned();
    let reader = image::ImageReader::new(Cursor::new(data)).with_guessed_format().map_err(unreadable)?;
    let Some(got) = reader.format() else { return Err("not a picture that can be read".into()) };
    if got != want {
        return Err(format!("the name says {ext} but it is {}", got.extensions_str().first().unwrap_or(&"other")));
    }
    // Only the header is read: the size is known without unpacking the pixels.
    let (w, h) = reader.into_dimensions().map_err(|_| "not a picture that can be read".to_owned())?;
    if w == 0 || h == 0 || w > MAX_PIXELS || h > MAX_PIXELS {
        return Err(format!("pictures can be {MAX_PIXELS} pixels across at most"));
    }
    Ok(())
}

fn check_subtitle(name: &str, data: &[u8]) -> Result<(), String> {
    let ext = name.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase());
    if !["srt", "vtt", "ass", "ssa"].contains(&ext.as_str()) {
        return Err("subtitles have to be .srt, .vtt, .ass or .ssa".into());
    }
    if std::str::from_utf8(data).is_err() {
        return Err("subtitles have to be UTF-8 text".into());
    }
    Ok(())
}

/// Checks one member other than the manifest: its name, its size and, for a picture or a subtitle, what it holds.
pub fn check_member(name: &str, data: &[u8]) -> Result<(), Error> {
    if !valid_member_name(name) {
        return Err(Error::one(
            name,
            "a member's name has to be a plain relative name (letters, digits, . _ - and space)",
        ));
    }
    let kind = kind_of(name);
    let limit = limit_of(kind);
    if data.len() as u64 > limit {
        return Err(Error::one(name, format!("larger than {} KB unpacked", limit >> 10)));
    }
    match kind {
        Kind::Image => check_picture(name, data),
        Kind::Subtitle => check_subtitle(name, data),
        Kind::Manifest | Kind::Other => Ok(()),
    }
    .map_err(|what| Error::one(name, what))
}

/// Members by name.
pub(crate) type Members = BTreeMap<String, Vec<u8>>;

/// The number of entries the archive's end record claims.
fn claimed_entries(data: &[u8]) -> Option<usize> {
    let from = data.len().saturating_sub(22 + 65_535);
    let at = (from..data.len().saturating_sub(21)).rev().find(|&i| data[i..].starts_with(b"PK\x05\x06"))?;
    Some(usize::from(u16::from_le_bytes([data[at + 10], data[at + 11]])))
}

/// The manifest's bytes and the other members, all within the limits.
pub(crate) fn read(data: &[u8]) -> Result<(Vec<u8>, Members), Error> {
    let unreadable = |e: zip::result::ZipError| Error::one("", format!("the archive can't be read: {e}"));
    let too_many = || Error::one("", format!("the archive has more than {MAX_MEMBERS} members"));
    let claimed = claimed_entries(data).ok_or_else(|| Error::one("", "the archive can't be read: no directory"))?;
    if claimed > MAX_MEMBERS {
        return Err(too_many());
    }
    let mut z = ZipArchive::new(Cursor::new(data)).map_err(unreadable)?;
    if z.len() > MAX_MEMBERS {
        return Err(too_many());
    }
    // The reader keeps one of two members with the same name: a different count means there were two.
    if z.len() != claimed {
        return Err(Error::one("", "the archive holds a name twice"));
    }
    let mut manifest = None;
    let mut files = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut total = 0u64;
    for i in 0..z.len() {
        let (name, size) = {
            let f = z.by_index_raw(i).map_err(unreadable)?;
            let name = f.name().map_err(unreadable)?.into_owned();
            let size = f.size();
            if name.ends_with('/') && size == 0 {
                continue; // a folder
            }
            let refuse = |what: &str| Err(Error::one(name.clone(), what));
            if !valid_member_name(&name) {
                return refuse("a member's name has to be a plain relative name (letters, digits, . _ - and space)");
            }
            if !seen.insert(name.to_ascii_lowercase()) {
                return refuse("the archive holds this name twice");
            }
            if f.encrypted() {
                return refuse("encrypted members are not allowed");
            }
            if !matches!(f.compression(), CompressionMethod::Stored | CompressionMethod::Deflated) {
                return refuse("only stored and deflated members are allowed");
            }
            if f.unix_mode().is_some_and(|m| !matches!(m & 0o170_000, 0 | 0o100_000)) {
                return refuse("only ordinary files are allowed (no links)");
            }
            let limit = limit_of(kind_of(&name));
            if size > limit {
                return refuse(&format!("larger than {} KB unpacked", limit >> 10));
            }
            if size > 1 << 20 && size > f.compressed_size().max(1).saturating_mul(MAX_RATIO) {
                return refuse("packed too tightly to be ordinary content");
            }
            (name, size)
        };
        // Never more than the limit, whatever the header says.
        let limit = limit_of(kind_of(&name));
        let mut bytes = Vec::with_capacity(usize::try_from(size.min(limit) + 1).unwrap_or(0));
        z.by_index(i)
            .map_err(unreadable)?
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| Error::one(name.clone(), format!("can't be unpacked: {e}")))?;
        total += bytes.len() as u64;
        if total > MAX_UNPACKED {
            return Err(Error::one("", format!("the archive unpacks to more than {} MB", MAX_UNPACKED >> 20)));
        }
        check_member(&name, &bytes)?;
        if kind_of(&name) == Kind::Manifest {
            manifest = Some(bytes);
        } else {
            files.insert(name, bytes);
        }
    }
    let manifest = manifest.ok_or_else(|| Error::one("", format!("the archive has no {MANIFEST}")))?;
    Ok((manifest, files))
}

/// The time written on every member: when the file was last changed, so the same content writes the same bytes.
fn stamp_of(x: &Info) -> zip::DateTime {
    x.object("authorship")
        .and_then(|a| a.get("updated"))
        .and_then(Value::as_str)
        .and_then(|s| s.parse::<jiff::Timestamp>().ok())
        .and_then(|t| {
            let t = t.to_zoned_datetime(jiff::tz::TimeZone::UTC);
            zip::DateTime::from_date_and_time(
                u16::try_from(t.year()).ok()?,
                t.month().unsigned_abs(),
                t.day().unsigned_abs(),
                t.hour().unsigned_abs(),
                t.minute().unsigned_abs(),
                t.second().unsigned_abs(),
            )
            .ok()
        })
        .unwrap_or_default()
}

/// Writes a checked file. Everything a reader limits is limited here too, so what is written can be read.
pub(crate) fn write(x: &Info) -> Result<Vec<u8>, Error> {
    let manifest = x.manifest_json();
    if manifest.len() as u64 > MAX_MANIFEST {
        return Err(Error::one(MANIFEST, format!("the manifest is larger than {} KB", MAX_MANIFEST >> 10)));
    }
    if x.files.len() >= MAX_MEMBERS {
        return Err(Error::one("", format!("the archive would have more than {MAX_MEMBERS} members")));
    }
    let mut total = manifest.len() as u64;
    let mut seen = BTreeSet::from([MANIFEST.to_owned()]);
    for (name, data) in &x.files {
        check_member(name, data)?;
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(Error::one(name.clone(), "the archive would hold this name twice"));
        }
        total += data.len() as u64;
    }
    if total > MAX_UNPACKED {
        return Err(Error::one("", format!("the archive would unpack to more than {} MB", MAX_UNPACKED >> 20)));
    }
    let options = SimpleFileOptions::default().last_modified_time(stamp_of(x)).unix_permissions(0o644);
    let stored = options.compression_method(CompressionMethod::Stored);
    let deflated = options.compression_method(CompressionMethod::Deflated);
    let failed = |e: &dyn std::fmt::Display| Error::one("", format!("the archive can't be written: {e}"));
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    let mut add = |name: &str, data: &[u8], opts: SimpleFileOptions| -> Result<(), Error> {
        z.start_file(name, opts).map_err(|e| failed(&e))?;
        z.write_all(data).map_err(|e| failed(&e))
    };
    add(MANIFEST, &manifest, stored)?;
    for (name, data) in &x.files {
        // Pictures are packed already. Anything over 1 MB is stored too: packed very tightly it would be refused.
        let store = kind_of(name) == Kind::Image || data.len() > 1 << 20;
        add(name, data, if store { stored } else { deflated })?;
    }
    let out = z.finish().map_err(|e| failed(&e))?.into_inner();
    if out.len() as u64 > MAX_FILE {
        return Err(Error::one("", format!("the file would be larger than {} MB", MAX_FILE >> 20)));
    }
    Ok(out)
}
