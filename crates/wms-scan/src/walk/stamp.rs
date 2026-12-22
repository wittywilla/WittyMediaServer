// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a scan remembers of a file to tell, next time, whether it changed (LIB-012's comparison
//! is the library's; this is the rule it compares by).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs::Metadata;
use std::path::{Path, PathBuf};

/// Size, last-changed time and, where the system gives one, the file's id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FileStamp {
    /// Size in bytes.
    pub size: u64,
    /// Last modified, in nanoseconds since 1970.
    pub mtime_ns: i64,
    /// The inode on Unix; `None` where the system doesn't give one cheaply.
    pub file_id: Option<u64>,
}

impl FileStamp {
    /// A file is unchanged when its size and modified time are both the same.
    pub fn unchanged(&self, other: &FileStamp) -> bool {
        self.size == other.size && self.mtime_ns == other.mtime_ns
    }

    /// Whether both stamps carry the same file id: the same file under another name, moved.
    /// `false` when either has none.
    pub fn same_file(&self, other: &FileStamp) -> bool {
        matches!((self.file_id, other.file_id), (Some(a), Some(b)) if a == b)
    }

    /// Reads a stamp from what the system says about a file.
    pub fn of(md: &Metadata) -> FileStamp {
        FileStamp { size: md.len(), mtime_ns: mtime_ns(md), file_id: file_id(md) }
    }
}

#[cfg(unix)]
fn mtime_ns(md: &Metadata) -> i64 {
    use std::os::unix::fs::MetadataExt;
    md.mtime().saturating_mul(1_000_000_000).saturating_add(md.mtime_nsec())
}

#[cfg(not(unix))]
fn mtime_ns(md: &Metadata) -> i64 {
    use std::time::UNIX_EPOCH;
    match md.modified() {
        Ok(t) => match t.duration_since(UNIX_EPOCH) {
            Ok(d) => i64::try_from(d.as_nanos()).unwrap_or(i64::MAX),
            Err(e) => -i64::try_from(e.duration().as_nanos()).unwrap_or(i64::MAX),
        },
        Err(_) => 0,
    }
}

#[cfg(unix)]
fn file_id(md: &Metadata) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    Some(md.ino())
}

// Windows has the volume serial and file index, but std offers them only unstable; a scan there
// compares by size and time, and a moved file is found by name.
#[cfg(not(unix))]
fn file_id(_md: &Metadata) -> Option<u64> {
    None
}

/// What a comparison of a walk against what is known finds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StampDiff {
    /// Found, not known.
    pub new: Vec<PathBuf>,
    /// Known, found with a different size or time.
    pub changed: Vec<PathBuf>,
    /// Known and found the same.
    pub unchanged: Vec<PathBuf>,
    /// Known, not found.
    pub gone: Vec<PathBuf>,
}

/// Compares what a walk found with what is known, by path.
pub fn diff_stamps<'a>(
    known: &HashMap<PathBuf, FileStamp>,
    found: impl IntoIterator<Item = (&'a Path, FileStamp)>,
) -> StampDiff {
    let mut out = StampDiff::default();
    let mut seen = std::collections::HashSet::new();
    for (p, st) in found {
        seen.insert(p.to_path_buf());
        match known.get(p) {
            None => out.new.push(p.to_path_buf()),
            Some(k) if k.unchanged(&st) => out.unchanged.push(p.to_path_buf()),
            Some(_) => out.changed.push(p.to_path_buf()),
        }
    }
    out.gone = known.keys().filter(|k| !seen.contains(*k)).cloned().collect();
    out.gone.sort();
    out
}

/// Groups walked files by the folder they are in, folders in name order.
pub fn group_by_dir<T>(items: impl IntoIterator<Item = T>, path: impl Fn(&T) -> &Path) -> BTreeMap<PathBuf, Vec<T>> {
    let mut m: BTreeMap<PathBuf, Vec<T>> = BTreeMap::new();
    for it in items {
        let dir = path(&it).parent().map(Path::to_path_buf).unwrap_or_default();
        m.entry(dir).or_default().push(it);
    }
    m
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn st(size: u64, m: i64, id: Option<u64>) -> FileStamp {
        FileStamp { size, mtime_ns: m, file_id: id }
    }

    #[test]
    fn unchanged_means_same_size_and_time() {
        assert!(st(1, 2, Some(9)).unchanged(&st(1, 2, Some(10))));
        assert!(!st(1, 2, None).unchanged(&st(2, 2, None)));
        assert!(!st(1, 2, None).unchanged(&st(1, 3, None)));
        assert!(st(1, 2, Some(5)).same_file(&st(9, 9, Some(5))));
        assert!(!st(1, 2, None).same_file(&st(1, 2, None)));
    }

    #[test]
    fn diff_by_path() {
        let known: HashMap<PathBuf, FileStamp> =
            [("/a".into(), st(1, 1, None)), ("/b".into(), st(1, 1, None)), ("/c".into(), st(1, 1, None))].into();
        let found =
            [(Path::new("/a"), st(1, 1, None)), (Path::new("/b"), st(5, 1, None)), (Path::new("/d"), st(1, 1, None))];
        let d = diff_stamps(&known, found);
        assert_eq!(
            (d.new, d.changed, d.unchanged, d.gone),
            (vec![PathBuf::from("/d")], vec!["/b".into()], vec!["/a".into()], vec!["/c".into()])
        );
    }

    #[test]
    fn grouping_by_folder() {
        let g = group_by_dir(["/x/a", "/x/b", "/y/c"].map(PathBuf::from), |p| p.as_path());
        assert_eq!(g.len(), 2);
        assert_eq!(g[Path::new("/x")].len(), 2);
    }

    #[test]
    fn stamp_of_a_real_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, b"hello").unwrap();
        let a = FileStamp::of(&std::fs::metadata(&p).unwrap());
        assert_eq!(a.size, 5);
        assert!(a.mtime_ns > 0);
        assert_eq!(a.file_id.is_some(), cfg!(unix));
        assert!(a.unchanged(&FileStamp::of(&std::fs::metadata(&p).unwrap())));
    }
}
