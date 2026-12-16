// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Discs: a DVD whose VOBs are CSS-scrambled, and a Blu-ray with AACS. Detection only.
//!
//! A folder is read through its files, as a person copied it off a disc. An image is read without opening its file
//! system: DVD packs sit on sector boundaries, so scrambled packs are found by sampling sectors, and a Blu-ray image
//! counts as AACS when its directory names show an AACS folder next to BDMV and no clear stream is found.

use std::fs;
use std::path::{Path, PathBuf};

use crate::source::{read_up_to, FileSource, Source};
use crate::stream::{self, ALIGNED_UNIT, SECTOR};
use crate::{Mark, Refused};

/// How many of a disc's largest streams are looked at.
const MAX_SAMPLED: usize = 3;
/// How much of a place is read to decide, in DVD sectors.
const SCRAMBLE_SECTORS: u64 = 64;
/// How many places in an image are sampled.
const IMAGE_POINTS: u64 = 24;
/// How much of an image's start and end is searched for directory names.
const NAME_WINDOW: u64 = 4 << 20;
/// The biggest folder listing that is read.
const MAX_ENTRIES: usize = 10_000;

/// Whether a path names a disc image.
pub(crate) fn is_image(path: &Path) -> bool {
    path.extension()
        .and_then(std::ffi::OsStr::to_str)
        .is_some_and(|e| ["iso", "img", "udf"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}

/// Entries of a folder, as (path, name), capped.
fn entries(dir: &Path) -> Vec<(PathBuf, String)> {
    let Ok(rd) = fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .take(MAX_ENTRIES)
        .map(|e| (e.path(), e.file_name().to_string_lossy().into_owned()))
        .collect()
}

/// A child folder of `dir` called `name`, in whatever case the disc wrote it.
fn child_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    entries(dir).into_iter().find(|(p, n)| n.eq_ignore_ascii_case(name) && p.is_dir()).map(|(p, _)| p)
}

fn is_named(path: &Path, name: &str) -> bool {
    path.file_name().and_then(std::ffi::OsStr::to_str).is_some_and(|n| n.eq_ignore_ascii_case(name))
}

/// Looks at a disc folder, a DVD's, a Blu-ray's, or both.
pub(crate) fn check_folder(path: &Path) -> Result<(), Refused> {
    // The disc's root, whichever of its folders was given.
    let root: PathBuf = if is_named(path, "VIDEO_TS") || is_named(path, "BDMV") || is_named(path, "BDAV") {
        path.parent().map_or_else(|| path.to_path_buf(), Path::to_path_buf)
    } else {
        path.to_path_buf()
    };
    let dvd = if is_named(path, "VIDEO_TS") { Some(path.to_path_buf()) } else { child_dir(&root, "VIDEO_TS") };
    if let Some(dir) = dvd
        && vobs_scrambled(&dir)
    {
        return Err(Refused::disc(Mark::Css));
    }
    bluray_folder(&root)
}

/// The largest few files of a folder with an extension from the list, largest first.
fn largest(dir: &Path, exts: &[&str]) -> Vec<(PathBuf, u64)> {
    let mut files: Vec<(PathBuf, u64)> = entries(dir)
        .into_iter()
        .filter(|(_, n)| n.rsplit_once('.').is_some_and(|(_, e)| exts.iter().any(|x| e.eq_ignore_ascii_case(x))))
        .filter_map(|(p, _)| fs::metadata(&p).ok().filter(fs::Metadata::is_file).map(|m| (p, m.len())))
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    files.truncate(MAX_SAMPLED);
    files
}

/// Looks at the start, the middle and the end of the largest VOBs, as some discs begin with a clear picture.
fn vobs_scrambled(dir: &Path) -> bool {
    largest(dir, &["vob"]).into_iter().any(|(p, _)| {
        let Some(src) = FileSource::open(&p) else { return false };
        sample_points(src.size()).into_iter().any(|at| {
            read_up_to(&src, at, SCRAMBLE_SECTORS * SECTOR).is_some_and(|b| stream::any_pack_scrambled(&b))
        })
    })
}

/// Sector-aligned places to sample in a file of `size` bytes: the start, the middle, the end and between.
fn sample_points(size: u64) -> Vec<u64> {
    let span = SCRAMBLE_SECTORS * SECTOR;
    let last = size.saturating_sub(span);
    let mut points: Vec<u64> = (0..=4).map(|i| last / 4 * i / SECTOR * SECTOR).collect();
    points.dedup();
    points
}

/// A Blu-ray's streams, and whether it has an AACS folder. A disc with an AACS folder and no stream that could be
/// read counts as encrypted: nothing could be checked.
fn bluray_folder(root: &Path) -> Result<(), Refused> {
    let mut aacs = false;
    let mut streams: Vec<(PathBuf, u64)> = Vec::new();
    for (p, name) in entries(root) {
        if !p.is_dir() {
            continue;
        }
        if name.eq_ignore_ascii_case("AACS") {
            aacs = true;
        }
        if (name.eq_ignore_ascii_case("BDMV") || name.eq_ignore_ascii_case("BDAV"))
            && let Some(dir) = child_dir(&p, "STREAM")
        {
            streams.extend(largest(&dir, &["m2ts", "mts"]));
        }
    }
    streams.sort_by_key(|s| std::cmp::Reverse(s.1));
    streams.truncate(MAX_SAMPLED);
    let mut sampled = false;
    for (p, _) in streams {
        let Some(src) = FileSource::open(&p) else { continue };
        match stream::m2ts_scrambled(&src) {
            Some(true) => return Err(Refused::disc(Mark::Aacs)),
            Some(false) => sampled = true,
            None => {}
        }
    }
    if aacs && !sampled { Err(Refused::disc(Mark::AacsFolder)) } else { Ok(()) }
}

/// Looks at a disc image without opening its file system.
pub(crate) fn check_image(path: &Path) -> Result<(), Refused> {
    let Some(src) = FileSource::open(path) else { return Ok(()) };
    let size = src.size();
    let span = SCRAMBLE_SECTORS * SECTOR;
    let mut clear_stream = false;
    for i in 0..IMAGE_POINTS {
        let at = size.saturating_sub(span) / IMAGE_POINTS.max(1) * i / SECTOR * SECTOR;
        let Some(buf) = read_up_to(&src, at, span) else { continue };
        if stream::any_pack_scrambled(&buf) {
            return Err(Refused::disc(Mark::Css));
        }
        // A stream's units start on a sector, but not on a unit boundary of the image.
        for shift in [0, SECTOR as usize, 2 * SECTOR as usize] {
            if buf.get(shift..).is_some_and(|b| b.chunks_exact(ALIGNED_UNIT).any(stream::unit_clear)) {
                clear_stream = true;
            }
        }
    }
    if !clear_stream && has_aacs_names(&src) {
        return Err(Refused::disc(Mark::AacsFolder));
    }
    Ok(())
}

/// Whether the start or end of an image names an AACS folder beside BDMV, in ASCII or as UTF-16 (Joliet, UDF).
fn has_aacs_names(src: &dyn Source) -> bool {
    let size = src.size();
    let utf16 = |s: &str| s.bytes().flat_map(|c| [0, c]).collect::<Vec<u8>>();
    let aacs = [b"AACS".to_vec(), utf16("AACS")];
    let bdmv = [b"BDMV".to_vec(), utf16("BDMV")];
    let mut windows = vec![0];
    if size > 2 * NAME_WINDOW {
        windows.push(size - NAME_WINDOW);
    }
    let (mut saw_aacs, mut saw_bdmv) = (false, false);
    for from in windows {
        let mut at = from;
        let end = (from + NAME_WINDOW).min(size);
        while at < end {
            // Overlap the pieces by a name's length so one can't hide across a seam.
            let Some(b) = read_up_to(src, at, (256 << 10) + 8) else { break };
            if b.is_empty() {
                break;
            }
            saw_aacs = saw_aacs || aacs.iter().any(|n| stream::contains(&b, n));
            saw_bdmv = saw_bdmv || bdmv.iter().any(|n| stream::contains(&b, n));
            at += 256 << 10;
        }
    }
    saw_aacs && saw_bdmv
}
