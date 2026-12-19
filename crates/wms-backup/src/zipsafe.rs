// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Checks a ZIP before anything gives memory to it.
//!
//! Reading a ZIP's directory takes memory for each entry and its name, so a small file can ask for far more memory
//! than it takes on disk. [`check`] reads only the record at the file's end and refuses a directory that is too big.
//! After the directory is read, [`check_names`] and [`check_entries`] look at what it holds: names that lead out of
//! their folder, links, passwords of ZIP's own, sizes that lie, and files that would grow far beyond their size.
//! Nothing here reads a file's contents.

use std::io::{Read, Seek, SeekFrom};

use zip::{CompressionMethod, ZipArchive};

/// Why a ZIP is refused, in words for the person holding it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    /// The directory is bigger than this kind of file ever needs.
    #[error("this zip's list of contents is too large")]
    TooLarge,
    /// It has no readable directory.
    #[error("this zip has no readable list of contents")]
    Damaged,
    /// One entry can't be accepted.
    #[error("{name}: {why}")]
    Entry {
        /// The entry's name, made harmless to print.
        name: String,
        /// What is wrong with it.
        why: String,
    },
    /// The archive as a whole can't be accepted.
    #[error("{0}")]
    Archive(String),
}

impl Refusal {
    fn entry(name: &str, why: &str) -> Refusal {
        Refusal::Entry { name: printable(name), why: why.into() }
    }
}

/// What one kind of file may hold. Zero means no limit.
#[derive(Debug, Clone, Copy, Default)]
pub struct Limits {
    /// Entries in the directory.
    pub max_entries: u64,
    /// Bytes of the directory.
    pub max_directory: u64,
    /// Bytes in one name.
    pub max_name: usize,
    /// Folders of all names added up: what a lookup's memory grows with.
    pub max_folders: u64,
}

/// What the entries of a ZIP may add up to.
#[derive(Debug, Clone, Copy)]
pub struct EntryLimits {
    /// The most files.
    pub max_entries: u64,
    /// The largest one file.
    pub max_file: u64,
    /// The most all files add up to.
    pub max_total: u64,
    /// How many times larger than its compressed size a file may be, once it is over `ratio_from`.
    pub max_ratio: u64,
    /// Files this size or smaller aren't checked for their ratio.
    pub ratio_from: u64,
}

impl EntryLimits {
    /// What a backup may hold. A real one comes near none of these except the total, which free disk space usually
    /// decides first.
    pub const BACKUP: EntryLimits = EntryLimits {
        max_entries: 2_000_000,
        max_file: 256 << 30,
        max_total: 4 << 40,
        // SQLite with empty pages reaches about 50.
        max_ratio: 400,
        ratio_from: 1 << 20,
    };
}

/// The record at a zip's end, without its comment.
const END_LEN: usize = 22;
/// That record with the longest comment.
const MAX_TAIL: u64 = 65535 + 22;
/// What points at the zip64 record.
const LOCATOR_LEN: usize = 20;
/// The zip64 record.
const END64_LEN: usize = 56;

/// Reads a zip's end, where it says how many entries follow and how much room they take.
pub fn check<R: Read + Seek>(r: &mut R, limits: Limits) -> Result<(), Refusal> {
    let size = r.seek(SeekFrom::End(0)).map_err(|_| Refusal::Damaged)?;
    if size < END_LEN as u64 {
        return Err(Refusal::Damaged);
    }
    let tail = size.min(MAX_TAIL);
    let mut buf = vec![0; tail as usize];
    r.seek(SeekFrom::Start(size - tail)).map_err(|_| Refusal::Damaged)?;
    r.read_exact(&mut buf).map_err(|_| Refusal::Damaged)?;
    let at = find_end(&buf).ok_or(Refusal::Damaged)?;
    let u16_at = |i: usize| u64::from(u16::from_le_bytes([buf[i], buf[i + 1]]));
    let u32_at = |i: usize| u64::from(u32::from_le_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]));
    let (mut entries, mut directory, offset) = (u16_at(at + 10), u32_at(at + 12), u32_at(at + 16));
    if entries == 0xffff || directory == 0xffff_ffff || offset == 0xffff_ffff {
        // The real numbers are in the zip64 record, if there is one. Without one these stand as they are.
        if let Some((e, d)) = zip64_numbers(r, size - tail + at as u64) {
            (entries, directory) = (e, d);
        }
    }
    if limits.max_entries > 0 && entries > limits.max_entries {
        return Err(Refusal::TooLarge);
    }
    if limits.max_directory > 0 && directory > limits.max_directory {
        return Err(Refusal::TooLarge);
    }
    Ok(())
}

/// Finds the record a reader will use, in the same way: the last signature with room for a whole record after it. A
/// comment is the file's own to fill, so a signature there too close to the end is a decoy, and one whose comment
/// doesn't fit is refused as a reader refuses it.
fn find_end(b: &[u8]) -> Option<usize> {
    if b.len() < END_LEN {
        return None;
    }
    let search = &b[..b.len() - END_LEN + 4];
    let at = search.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let comment = usize::from(u16::from_le_bytes([b[at + 20], b[at + 21]]));
    (at + END_LEN + comment <= b.len()).then_some(at)
}

fn zip64_numbers<R: Read + Seek>(r: &mut R, end_at: u64) -> Option<(u64, u64)> {
    if end_at < LOCATOR_LEN as u64 {
        return None;
    }
    let mut locator = [0; LOCATOR_LEN];
    r.seek(SeekFrom::Start(end_at - LOCATOR_LEN as u64)).ok()?;
    r.read_exact(&mut locator).ok()?;
    if &locator[..4] != b"PK\x06\x07" {
        return None;
    }
    let at = u64::from_le_bytes(locator[8..16].try_into().ok()?);
    if at > 1 << 62 {
        return None;
    }
    let mut record = [0; END64_LEN];
    r.seek(SeekFrom::Start(at)).ok()?;
    r.read_exact(&mut record).ok()?;
    if &record[..4] != b"PK\x06\x06" {
        return None;
    }
    let entries = u64::from_le_bytes(record[32..40].try_into().ok()?);
    let directory = u64::from_le_bytes(record[40..48].try_into().ok()?);
    (entries <= 1 << 62 && directory <= 1 << 62).then_some((entries, directory))
}

/// Looks at the names once the directory is read, and before anything looks one up.
pub fn check_names<'a>(names: impl IntoIterator<Item = &'a [u8]>, limits: Limits) -> Result<(), Refusal> {
    let mut folders = 0u64;
    for name in names {
        if limits.max_name > 0 && name.len() > limits.max_name {
            return Err(Refusal::TooLarge);
        }
        folders += name.iter().filter(|&&b| b == b'/').count() as u64;
        if limits.max_folders > 0 && folders > limits.max_folders {
            return Err(Refusal::TooLarge);
        }
    }
    Ok(())
}

/// Refuses anything in a ZIP's own directory that shouldn't be there, reading no contents. A name that leads out of
/// its folder or is absolute, a link or special file, a program that asks to run with someone else's rights, a
/// password of ZIP's own, a method of compression a backup never uses, a name twice, sizes that add up to too much,
/// and a file that would expand far beyond what it takes up (how a ZIP bomb works).
pub fn check_entries<R: Read + Seek>(archive: &mut ZipArchive<R>, limits: EntryLimits) -> Result<(), Refusal> {
    if archive.len() as u64 > limits.max_entries {
        return Err(Refusal::Archive("it has far too many files".into()));
    }
    let mut seen = std::collections::HashSet::with_capacity(archive.len());
    let mut total = 0u64;
    for i in 0..archive.len() {
        let file = archive.by_index_raw(i).map_err(|_| Refusal::Damaged)?;
        let raw = file.name_raw().to_vec();
        let Ok(name) = String::from_utf8(raw.clone()) else {
            return Err(Refusal::entry(&String::from_utf8_lossy(&raw), "its name isn't valid text"));
        };
        if let Some(why) = unsafe_name(name.strip_suffix('/').unwrap_or(&name)) {
            return Err(Refusal::entry(&name, why));
        }
        if file.is_symlink()
            || file
                .unix_mode()
                .is_some_and(|m| matches!(m & 0o170000, 0o120000 | 0o020000 | 0o060000 | 0o010000 | 0o140000))
        {
            return Err(Refusal::entry(&name, "it's a link or a special file, which can't be in a backup"));
        }
        if file.unix_mode().is_some_and(|m| m & 0o6000 != 0) {
            return Err(Refusal::entry(&name, "it asks to run with someone else's rights"));
        }
        if file.encrypted() {
            return Err(Refusal::entry(
                &name,
                "it's encrypted with ZIP's own passwords, which this server doesn't use",
            ));
        }
        if !matches!(file.compression(), CompressionMethod::Stored | CompressionMethod::Deflated) {
            return Err(Refusal::entry(&name, "it's compressed in a way a backup never is"));
        }
        if !seen.insert(name.to_lowercase()) {
            return Err(Refusal::entry(&name, "it's in the archive twice"));
        }
        let size = file.size();
        if size > limits.max_file {
            return Err(Refusal::entry(&name, "it's larger than any backup holds"));
        }
        total = total.saturating_add(size);
        if total > limits.max_total {
            return Err(Refusal::Archive("its files add up to more than any backup holds".into()));
        }
        if size > limits.ratio_from {
            let packed = file.compressed_size();
            if packed == 0 || size / packed > limits.max_ratio {
                return Err(Refusal::entry(
                    &name,
                    "it would expand to far more than it should, which is how a ZIP bomb works",
                ));
            }
        }
    }
    Ok(())
}

/// Names Windows keeps for devices, whatever the extension.
const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8", "com9", "lpt1", "lpt2",
    "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9",
];

/// Says what's wrong with a name in an archive, on any system this server runs on, whichever one it's on now. `None`
/// means nothing.
pub fn unsafe_name(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return Some("it has no name");
    }
    if name.len() > 1024 {
        return Some("its name is too long");
    }
    if name.contains(['\\', ':', '*', '?', '"', '<', '>', '|']) {
        return Some("its name has a character that could lead somewhere else");
    }
    if name.starts_with('/') {
        return Some("it has an absolute path");
    }
    if name.chars().any(hidden) {
        return Some("its name has a hidden character");
    }
    for part in name.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Some("its path tries to leave its folder");
        }
        if part.len() > 255 {
            return Some("its name is too long");
        }
        if part.ends_with('.') || part.ends_with(' ') {
            return Some("its name ends in a way Windows would change");
        }
        let stem = part.split('.').next().unwrap_or(part).to_lowercase();
        if RESERVED.contains(&stem.as_str()) {
            return Some("its name is reserved by Windows");
        }
    }
    None
}

/// A control character, or one that is there but can't be seen (it can reorder or hide what's around it).
fn hidden(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}')
}

/// Keeps a hostile name harmless in a message.
pub fn printable(s: &str) -> String {
    let mut out = String::new();
    for (n, c) in s.chars().enumerate() {
        if n >= 120 {
            out.push('…');
            break;
        }
        out.push(if hidden(c) { '?' } else { c });
    }
    out
}

#[cfg(test)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    fn build(comment: &str, names: &[&str]) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for name in names {
            w.start_file(*name, SimpleFileOptions::default()).expect("start");
        }
        w.set_comment(comment).expect("comment");
        w.finish().expect("finish").into_inner()
    }

    fn run(b: &[u8], l: Limits) -> Result<(), Refusal> {
        check(&mut Cursor::new(b), l)
    }

    #[test]
    fn the_directory_is_measured_before_it_is_read() {
        let small = build("", &["a.txt", "b/c.txt"]);
        assert_eq!(run(&small, Limits { max_entries: 2, max_directory: 1 << 10, ..Limits::default() }), Ok(()));
        assert_eq!(run(&small, Limits { max_entries: 1, ..Limits::default() }), Err(Refusal::TooLarge));
        assert_eq!(run(&small, Limits { max_directory: 10, ..Limits::default() }), Err(Refusal::TooLarge));
        for b in [&b""[..], b"short", &[b'x'; 200]] {
            assert_eq!(run(b, Limits::default()), Err(Refusal::Damaged));
        }
    }

    #[test]
    fn a_decoy_in_the_comment_doesnt_hide_the_directory() {
        // Too close to the end to be a record: the reader goes on past it to the real one.
        let b = build("PK\x05\x06 too short", &["a.txt", "b.txt", "c.txt"]);
        assert_eq!(ZipArchive::new(Cursor::new(&b)).expect("the reader opens it").len(), 3);
        assert_eq!(run(&b, Limits { max_entries: 2, ..Limits::default() }), Err(Refusal::TooLarge));
        // Says a longer comment follows than there is: refused.
        let comment = format!("PK\x05\x06{}\u{ff}\u{ff}", "\0".repeat(16));
        let b = build(&comment, &["a.txt"]);
        assert_eq!(run(&b, Limits::default()), Err(Refusal::Damaged));
        // A comment that is a whole record, whose entry count says nothing is there.
        let mut forged = build("", &["a.txt", "b.txt", "c.txt"]);
        let record = b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0";
        let n = forged.len();
        forged[n - 2..].copy_from_slice(&(record.len() as u16).to_le_bytes());
        forged.extend_from_slice(record);
        assert_eq!(run(&forged, Limits { max_entries: 2, ..Limits::default() }), Ok(()));
    }

    #[test]
    fn zip64_numbers_are_read_when_the_ordinary_record_points_there() {
        let names: Vec<String> = (0..70_000).map(|i| format!("p{i}.jpg")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        let b = build("", &refs);
        assert_eq!(run(&b, Limits { max_entries: 100_000, ..Limits::default() }), Ok(()));
        assert_eq!(run(&b, Limits { max_entries: 65_535, ..Limits::default() }), Err(Refusal::TooLarge));
        // The markers with no record behind them are as large as they say.
        let mut plain = build("", &["a.txt"]);
        let n = plain.len();
        plain[n - END_LEN + 12..n - END_LEN + 16].copy_from_slice(&0xffff_ffffu32.to_le_bytes());
        assert_eq!(run(&plain, Limits { max_directory: 1 << 24, ..Limits::default() }), Err(Refusal::TooLarge));
    }

    #[test]
    fn names_are_counted() {
        let names = [&b"a/b/c.txt"[..], b"a/d.txt"];
        assert_eq!(check_names(names, Limits { max_name: 9, max_folders: 3, ..Limits::default() }), Ok(()));
        assert_eq!(check_names(names, Limits { max_name: 8, ..Limits::default() }), Err(Refusal::TooLarge));
        assert_eq!(check_names(names, Limits { max_folders: 2, ..Limits::default() }), Err(Refusal::TooLarge));
    }

    #[test]
    fn unsafe_names_are_found() {
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../b",
            "a//b",
            "a\\b",
            "c:x",
            "con.txt",
            "a./b",
            "a b /c",
            "a\u{202e}b",
            "a\0b",
        ] {
            assert!(unsafe_name(bad).is_some(), "{bad:?}");
        }
        assert!(unsafe_name("artwork/poster 1.jpg").is_none());
    }

    #[test]
    fn entries_with_links_twice_or_a_ratio_are_refused() {
        type Fill<'a> = &'a dyn Fn(&mut ZipWriter<Cursor<Vec<u8>>>);
        let write = |f: Fill| {
            let mut w = ZipWriter::new(Cursor::new(Vec::new()));
            f(&mut w);
            ZipArchive::new(Cursor::new(w.finish().expect("finish").into_inner())).expect("open")
        };
        let mut link = write(&|w| {
            w.add_symlink("l", "/etc/passwd", SimpleFileOptions::default()).expect("link");
        });
        assert!(matches!(check_entries(&mut link, EntryLimits::BACKUP), Err(Refusal::Entry { .. })));
        let mut twice = write(&|w| {
            w.start_file("A.txt", SimpleFileOptions::default()).expect("a");
            w.start_file("a.txt", SimpleFileOptions::default()).expect("b");
        });
        assert!(matches!(check_entries(&mut twice, EntryLimits::BACKUP), Err(Refusal::Entry { .. })));
        let mut bomb = write(&|w| {
            let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            w.start_file("zeros", options).expect("start");
            let block = vec![0u8; 1 << 20];
            for _ in 0..64 {
                w.write_all(&block).expect("write");
            }
        });
        assert!(matches!(check_entries(&mut bomb, EntryLimits::BACKUP), Err(Refusal::Entry { .. })));
        let mut fine = write(&|w| {
            w.start_file("ok.txt", SimpleFileOptions::default()).expect("ok");
        });
        assert_eq!(check_entries(&mut fine, EntryLimits::BACKUP), Ok(()));
        let mut many = write(&|w| {
            for i in 0..5 {
                w.start_file(format!("{i}"), SimpleFileOptions::default()).expect("start");
            }
        });
        let few = EntryLimits { max_entries: 3, ..EntryLimits::BACKUP };
        assert!(matches!(check_entries(&mut many, few), Err(Refusal::Archive(_))));
    }
}
