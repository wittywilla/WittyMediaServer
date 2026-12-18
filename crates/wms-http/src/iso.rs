// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the files of a DVD image lie. A DVD image carries an ISO 9660 file system beside its UDF one, and the
//! first is read here only far enough to find the title files in `VIDEO_TS`: nothing else of a disc is understood by
//! the host. Blu-ray images are UDF only, which a disc module reads.

use std::{
    io::{Read, Seek, SeekFrom},
    path::Path,
};

const SECTOR: u64 = 2048;
/// Most entries read from one folder, and most folders followed: an image can't make this walk long.
const MAX_ENTRIES: usize = 4096;

/// A file in an image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    /// Its name, upper case, without a version (`VTS_01_1.VOB`).
    pub name: String,
    /// Where it starts, in bytes from the start of the image.
    pub offset: u64,
    pub size: u64,
}

struct Record {
    name: String,
    folder: bool,
    lba: u64,
    size: u64,
}

fn le32(b: &[u8]) -> u64 {
    u64::from(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn records(file: &mut std::fs::File, lba: u64, size: u64) -> Option<Vec<Record>> {
    let size = usize::try_from(size.min(1 << 20)).ok()?;
    let mut data = vec![0u8; size];
    file.seek(SeekFrom::Start(lba * SECTOR)).ok()?;
    file.read_exact(&mut data).ok()?;
    let mut out = Vec::new();
    let mut at = 0;
    while at < data.len() && out.len() < MAX_ENTRIES {
        let len = usize::from(data[at]);
        if len == 0 {
            // The rest of the sector is padding.
            at = (at / SECTOR as usize + 1) * SECTOR as usize;
            continue;
        }
        let rec = data.get(at..at + len)?;
        let name_len = usize::from(*rec.get(32)?);
        let raw = rec.get(33..33 + name_len)?;
        let name = String::from_utf8_lossy(raw).to_ascii_uppercase();
        let name = name.split(';').next().unwrap_or("").to_owned();
        out.push(Record { name, folder: rec[25] & 2 != 0, lba: le32(&rec[2..6]), size: le32(&rec[10..14]) });
        at += len;
    }
    Some(out)
}

/// The files of `VIDEO_TS` in a DVD image, or None when it has no such folder or isn't an ISO 9660 image.
pub(crate) fn video_ts(image: &Path) -> Option<Vec<Found>> {
    let mut file = std::fs::File::open(image).ok()?;
    let mut pvd = [0u8; SECTOR as usize];
    file.seek(SeekFrom::Start(16 * SECTOR)).ok()?;
    file.read_exact(&mut pvd).ok()?;
    if pvd[0] != 1 || &pvd[1..6] != b"CD001" {
        return None;
    }
    let root = &pvd[156..190];
    let top = records(&mut file, le32(&root[2..6]), le32(&root[10..14]))?;
    let folder = top.iter().find(|r| r.folder && r.name == "VIDEO_TS")?;
    let files = records(&mut file, folder.lba, folder.size)?;
    Some(
        files
            .into_iter()
            .filter(|r| !r.folder && !r.name.is_empty() && r.name != "\0" && r.name != "\u{1}")
            .map(|r| Found { name: r.name, offset: r.lba * SECTOR, size: r.size })
            .collect(),
    )
}

/// Whether a file is named like a disc image.
pub(crate) fn is_image(path: &Path) -> bool {
    path.extension().is_some_and(|e| ["iso", "img"].iter().any(|x| e.eq_ignore_ascii_case(x)))
}
