// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Walking a library's folders (LIB-016 to LIB-019, LIB-100, LIB-150).
//!
//! The walk reads names and file details only, never a file's contents. It uses a list of folders
//! still to read instead of recursion, goes no deeper than a set depth, never follows a link to
//! a folder, and takes a link to a file only when it leads to a plain file inside a library
//! folder. It leaves out "._" files, converted copies, folders a scan never looks into, and
//! (in film and show libraries) samples. A disc folder is reported once, as a disc.

mod stamp;

pub use stamp::{FileStamp, StampDiff, diff_stamps, group_by_dir};

use crate::names::discs::{DiscFolder, Entry, disc_around, disc_structure, drop_inside_discs, is_structure_name};
use crate::names::kinds::{
    FileClass, LibraryKind, SAMPLE_BYTES, ScanProfile, classify_in, is_converted_copy, is_mac_sidecar, skip_dir,
    worth_sniffing,
};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

/// The deepest folder a walk goes into, counted from the library folder.
pub const DEFAULT_MAX_DEPTH: usize = 40;

/// How to walk.
#[derive(Debug, Clone)]
pub struct WalkOptions {
    /// The library's kind: what it wants and which folders it skips.
    pub kind: LibraryKind,
    /// The library folder to walk.
    pub root: PathBuf,
    /// Every library folder, for links: a link to a file may lead into any of them. Defaults to
    /// the folder walked.
    pub roots: Vec<PathBuf>,
    /// Deepest folder level.
    pub max_depth: usize,
    /// Also report files the kind doesn't want (NFOs, subtitles, pictures), as class `Other`
    /// and so on, for a caller that reads sidecars. Samples and ignored names stay out.
    pub include_unwanted: bool,
    /// Also report playlist files (M3U, PLS, XSPF, ASX...) as class `Other`, whatever their size, in a library of
    /// sound (LIB-080).
    pub playlists: bool,
    /// Report only the files whose names end in one of these (lower case, without the dot), whatever the kind wants,
    /// for a module that takes them. Samples and ignored names stay out, and so does what is inside a disc folder.
    pub endings: Vec<String>,
}

impl WalkOptions {
    /// Options for walking `root` for a library of `kind`.
    pub fn new(kind: LibraryKind, root: impl Into<PathBuf>) -> WalkOptions {
        WalkOptions {
            kind,
            root: root.into(),
            roots: Vec::new(),
            max_depth: DEFAULT_MAX_DEPTH,
            include_unwanted: false,
            playlists: false,
            endings: Vec::new(),
        }
    }
}

/// Whether a name ends in one of these endings (lower case, without the dot).
pub fn has_ending(name: &str, endings: &[String]) -> bool {
    let name = name.to_lowercase();
    endings.iter().any(|e| name.strip_suffix(e.as_str()).is_some_and(|stem| stem.len() > 1 && stem.ends_with('.')))
}

/// A file the walk found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// Its path, under the folder walked.
    pub path: PathBuf,
    /// What its name says it is.
    pub class: FileClass,
    /// Size, time and file id.
    pub stamp: FileStamp,
}

/// A disc folder the walk found, reported instead of what is inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscEntry {
    /// The disc: the folder around its structure, or the library folder itself when that is the
    /// structure.
    pub path: PathBuf,
    /// DVD or Blu-ray.
    pub folder: DiscFolder,
    /// When the folder last changed.
    pub mtime_ns: i64,
}

/// What a walk yields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalkItem {
    /// A file.
    File(FileEntry),
    /// A disc folder.
    Disc(DiscEntry),
    /// Something that couldn't be read. What it held is not gone: not being able to look isn't
    /// finding nothing.
    Unreadable {
        /// Where.
        path: PathBuf,
        /// What went wrong.
        error: String,
        /// It is simply no longer there (so what it held is gone with it).
        missing: bool,
    },
    /// A folder deeper than the limit, not entered.
    TooDeep(PathBuf),
}

/// Walks one library folder. An iterator: nothing is read before it is asked for.
pub struct Walker {
    opts: WalkOptions,
    roots_real: Vec<PathBuf>,
    pending: Vec<(PathBuf, usize)>,
    out: std::collections::VecDeque<WalkItem>,
    discs_seen: HashSet<PathBuf>,
    started: bool,
    small: u64,
}

impl Walker {
    /// Starts a walk.
    pub fn new(mut opts: WalkOptions) -> Walker {
        if opts.roots.is_empty() {
            opts.roots = vec![opts.root.clone()];
        }
        let roots_real = opts.roots.iter().filter_map(|r| fs::canonicalize(r).ok()).collect();
        let pending = vec![(opts.root.clone(), 0)];
        Walker {
            opts,
            roots_real,
            pending,
            out: Default::default(),
            discs_seen: HashSet::new(),
            started: false,
            small: 0,
        }
    }

    /// How many videos were left out so far for their size alone: nothing in their names says sample.
    pub fn left_out_small(&self) -> u64 {
        self.small
    }

    /// Walks to the end, leaving out what was found inside a disc folder reported later.
    pub fn collect_all(self) -> Vec<WalkItem> {
        let all: Vec<WalkItem> = self.collect();
        drop_inside_discs(
            all,
            |i| match i {
                WalkItem::File(f) => &f.path,
                WalkItem::Disc(d) => &d.path,
                WalkItem::Unreadable { path, .. } | WalkItem::TooDeep(path) => path,
            },
            |i| matches!(i, WalkItem::Disc(_)),
        )
    }

    /// Reads the next folder and gives what it holds, which may be nothing; `None` once all are read. For a caller
    /// that has to know the walk goes on while nothing is found.
    pub fn next_folder(&mut self) -> Option<Vec<WalkItem>> {
        if self.pending.is_empty() {
            return None;
        }
        self.step();
        Some(self.out.drain(..).collect())
    }

    fn leads_inside(&self, path: &Path) -> Option<fs::Metadata> {
        let real = fs::canonicalize(path).ok()?;
        if !self.roots_real.iter().any(|r| real.starts_with(r)) {
            return None;
        }
        let md = fs::metadata(&real).ok()?;
        md.is_file().then_some(md)
    }

    fn unreadable(&mut self, path: PathBuf, e: &std::io::Error) {
        self.out.push_back(WalkItem::Unreadable {
            path,
            error: e.to_string(),
            missing: e.kind() == std::io::ErrorKind::NotFound,
        });
    }

    fn list(&self, dir: &Path) -> std::io::Result<Vec<(String, fs::FileType, PathBuf)>> {
        let mut v = Vec::new();
        for e in fs::read_dir(dir)? {
            let e = e?;
            let ft = e.file_type()?;
            v.push((e.file_name().to_string_lossy().into_owned(), ft, e.path()));
        }
        v.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(v)
    }

    fn entry_of(&self, name: String, ft: &fs::FileType, path: &Path) -> Entry {
        let (mut is_dir, mut is_file) = (ft.is_dir(), ft.is_file());
        if ft.is_symlink() {
            // A link counts as a file when it leads to a plain file inside the library.
            is_file = self.leads_inside(path).is_some();
            is_dir = false;
        }
        Entry { name, is_dir, is_file }
    }

    fn step(&mut self) {
        let Some((dir, depth)) = self.pending.pop() else { return };
        let kind = self.opts.kind;
        let info = kind.info();
        let listing = match self.list(&dir) {
            Ok(l) => l,
            Err(e) => {
                self.unreadable(dir, &e);
                return;
            }
        };
        if info.discs {
            // The library folder may itself be a disc's structure.
            if !self.started
                && is_structure_name(&dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
            {
                let entries: Vec<Entry> = listing.iter().map(|(n, ft, p)| self.entry_of(n.clone(), ft, p)).collect();
                if let Some(f) = disc_structure(
                    &dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    &entries,
                ) {
                    self.report_disc(&dir, f);
                    return;
                }
            }
            // A child that is a disc's structure makes this folder the disc.
            for (name, ft, p) in &listing {
                if ft.is_dir()
                    && is_structure_name(name)
                    && let Ok(inner) = self.list(p)
                {
                    let entries: Vec<Entry> = inner.iter().map(|(n, ft, p)| self.entry_of(n.clone(), ft, p)).collect();
                    if let Some(f) = disc_structure(name, &entries) {
                        let disc = disc_around(p, &self.opts.root);
                        self.report_disc(&disc, f);
                        return; // what sits beside the structure is part of the disc
                    }
                }
            }
        }
        self.started = true;
        for (name, ft, path) in listing {
            if ft.is_dir() {
                if skip_dir(kind, &name) {
                    continue;
                }
                // A structure folder that isn't a disc keeps nothing, except a BDAV folder, whose files stay.
                if info.discs && is_structure_name(&name) && !name.eq_ignore_ascii_case("BDAV") {
                    continue;
                }
                if depth + 1 > self.opts.max_depth {
                    self.out.push_back(WalkItem::TooDeep(path));
                } else {
                    self.pending.push((path, depth + 1));
                }
                continue;
            }
            let asked = &self.opts.endings;
            // Hidden files are never media. A walk for endings asks for what it names, "._" files apart.
            if is_mac_sidecar(&name) || is_converted_copy(&name) || (asked.is_empty() && name.starts_with('.')) {
                continue;
            }
            if !asked.is_empty()
                && (!has_ending(&name, asked) || (info.skip_samples && crate::names::kinds::is_sample_name(&name)))
            {
                continue;
            }
            let md = if ft.is_symlink() {
                // Never a link to a folder, and a link to a file only when it stays in the library.
                match self.leads_inside(&path) {
                    Some(md) => md,
                    None => continue,
                }
            } else if ft.is_file() {
                match fs::metadata(&path) {
                    Ok(md) => md,
                    Err(e) => {
                        if e.kind() != std::io::ErrorKind::NotFound {
                            self.unreadable(path, &e);
                        }
                        continue;
                    }
                }
            } else {
                continue; // pipes, sockets and devices would hang whatever opens them
            };
            let stamp = FileStamp::of(&md);
            let class = classify_in(self.opts.kind, &name);
            if !self.opts.endings.is_empty() {
                self.out.push_back(WalkItem::File(FileEntry { path, class, stamp }));
                continue;
            }
            if self.opts.playlists && crate::music::playlist_format(&name).is_some() {
                self.out.push_back(WalkItem::File(FileEntry { path, class: FileClass::Other, stamp }));
                continue;
            }
            if !self.wanted(&dir, &name, class, stamp.size) {
                if self.opts.include_unwanted && !matches!(class, FileClass::Unnamed) {
                    self.out.push_back(WalkItem::File(FileEntry { path, class, stamp }));
                }
                continue;
            }
            self.out.push_back(WalkItem::File(FileEntry { path, class, stamp }));
        }
    }

    fn wanted(&mut self, dir: &Path, name: &str, class: FileClass, size: u64) -> bool {
        let kind = self.opts.kind;
        let info = kind.info();
        if !kind.wants(class) {
            return false;
        }
        match info.profile {
            ScanProfile::Video | ScanProfile::Clips => match class {
                FileClass::Video if info.skip_samples => {
                    let within = dir.strip_prefix(&self.opts.root).unwrap_or(Path::new(""));
                    let dirs: Vec<_> = within.iter().map(std::ffi::OsStr::to_string_lossy).collect();
                    let dirs: Vec<&str> = dirs.iter().map(AsRef::as_ref).collect();
                    let sample = crate::names::kinds::is_sample(kind, &dirs, name, size);
                    let named = || dirs.iter().chain([&name]).any(|n| crate::names::kinds::is_sample_name(n));
                    if sample && size > 0 && !named() {
                        self.small += 1;
                    }
                    !sample
                }
                FileClass::Unnamed => worth_sniffing(name, size) && !(info.skip_samples && size < SAMPLE_BYTES),
                _ => true,
            },
            ScanProfile::Creator => size > 0,
            _ => class != FileClass::Unnamed || worth_sniffing(name, size),
        }
    }

    fn report_disc(&mut self, disc: &Path, folder: DiscFolder) {
        if !self.discs_seen.insert(disc.to_path_buf()) {
            return;
        }
        let mtime_ns = fs::metadata(disc).map(|m| FileStamp::of(&m).mtime_ns).unwrap_or(0);
        self.out.push_back(WalkItem::Disc(DiscEntry { path: disc.to_path_buf(), folder, mtime_ns }));
    }
}

impl Iterator for Walker {
    type Item = WalkItem;

    fn next(&mut self) -> Option<WalkItem> {
        loop {
            if let Some(i) = self.out.pop_front() {
                return Some(i);
            }
            if self.pending.is_empty() {
                return None;
            }
            self.step();
        }
    }
}

/// Whether a path leads, once links are followed, to a plain file inside one of the library
/// folders (LIB-150, for the moment a file is served rather than found).
pub fn resolves_inside(path: &Path, roots: &[PathBuf]) -> bool {
    let Ok(real) = fs::canonicalize(path) else { return false };
    let inside = roots.iter().filter_map(|r| fs::canonicalize(r).ok()).any(|r| real.starts_with(r));
    inside && fs::metadata(&real).map(|m| m.is_file()).unwrap_or(false)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;
