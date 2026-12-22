// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module may read of a library during a scan (`readScanFile`): the files the scan asked it about, and the
//! plain files beside them.
//!
//! What a module writes in a request is only ever compared with what was sent, never joined to a folder. The one
//! exception is the name of a file beside a sent one, and that has to be a name alone.

use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use witty_api::Problem;

/// How long after it was sent a file may be read, while its scan goes on.
const READ_FOR: Duration = Duration::from_secs(600);

/// The most one call gives.
const READ_MOST: u64 = 1 << 20;

/// How many files are remembered before those whose time is up are looked for.
const REMEMBERED: usize = 4096;

/// Where a library's files are, which a module isn't told.
#[derive(Debug, Clone, Copy)]
pub struct Folders<'a> {
    /// The folder the file asked about is given from.
    pub from: &'a Path,
    /// Every folder of the library: a link may lead into any of them, and nowhere else.
    pub all: &'a [PathBuf],
}

/// The files sent to modules in the scans going on, by the module and the library.
#[derive(Default)]
pub(crate) struct ScanFiles(Mutex<HashMap<(String, String), Sent>>);

/// What one module was sent of one library.
#[derive(Default)]
struct Sent {
    all: Vec<PathBuf>,
    folders: HashMap<String, Folder>,
    count: usize,
}

/// The files of one folder that were sent, by name.
struct Folder {
    dir: PathBuf,
    files: HashMap<String, Instant>,
}

/// A file a module may read, if it is there.
#[derive(Debug)]
pub(crate) struct Allowed {
    dir: PathBuf,
    name: String,
    all: Vec<PathBuf>,
}

/// Part of a file.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Part {
    pub(crate) from: u64,
    pub(crate) bytes: Vec<u8>,
    /// The size of the whole file.
    pub(crate) size: u64,
}

/// The folder a path names, with its last `/`, and the name in it. `/a` is not `a`: only the words sent count.
fn split(path: &str) -> (&str, &str) {
    path.split_at(path.rfind('/').map_or(0, |at| at + 1))
}

fn fresh(at: &Instant) -> bool {
    at.elapsed() <= READ_FOR
}

/// The one answer for everything a module may not read, so it learns nothing of what else is there.
pub(crate) fn missing(path: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no file {path:?} the scan asked about"))
}

impl ScanFiles {
    fn lock(&self) -> MutexGuard<'_, HashMap<(String, String), Sent>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that a module is asked about a file, which it may read from now on.
    pub(crate) fn send(&self, module: &str, library: &str, path: &str, at: Folders<'_>) {
        let (folder, name) = split(path);
        let mut held = self.lock();
        let sent = held.entry((module.to_owned(), library.to_owned())).or_default();
        if sent.all != at.all {
            sent.all = at.all.to_vec();
        }
        if sent.count >= REMEMBERED {
            for f in sent.folders.values_mut() {
                f.files.retain(|_, at| fresh(at));
            }
            sent.folders.retain(|_, f| !f.files.is_empty());
            sent.count = 0;
        }
        sent.count += 1;
        let dir = folder.split('/').filter(|p| !p.is_empty()).fold(at.from.to_owned(), |dir, part| dir.join(part));
        let folder =
            sent.folders.entry(folder.to_owned()).or_insert_with(|| Folder { dir: dir.clone(), files: HashMap::new() });
        if folder.dir != dir {
            // The same folder in another of the library's folders: the module can only mean the last one.
            *folder = Folder { dir, files: HashMap::new() };
        }
        folder.files.insert(name.to_owned(), Instant::now());
    }

    /// The file a module means: one it was sent, or a name beside one, in the same words.
    pub(crate) fn allowed(&self, module: &str, library: &str, path: &str) -> Option<Allowed> {
        let (folder, name) = split(path);
        let held = self.lock();
        let sent = held.get(&(module.to_owned(), library.to_owned()))?;
        let beside = sent.folders.get(folder)?;
        let own = beside.files.get(name).is_some_and(fresh);
        // A name alone: nothing that leads to another folder, nor to a file's other streams.
        let odd = matches!(name, "" | "." | "..") || name.contains(['\\', '\0']) || cfg!(windows) && name.contains(':');
        if !(own || !odd && beside.files.values().any(fresh)) {
            return None;
        }
        Some(Allowed { dir: beside.dir.clone(), name: name.to_owned(), all: sent.all.clone() })
    }

    /// A library's scan ended: nothing of it may be read any more.
    pub(crate) fn ended(&self, library: &str) {
        self.lock().retain(|(_, of), _| of != library);
    }
}

impl Allowed {
    /// The file itself, once links are followed: a plain file inside the library's folders.
    fn real(&self) -> Option<PathBuf> {
        let exact = self.dir.join(&self.name);
        let path = if std::fs::symlink_metadata(&exact).is_ok() {
            exact
        } else {
            // A sheet made on another system may name FILM.BIN for film.bin. When two fit, neither is meant.
            let mut like = std::fs::read_dir(&self.dir)
                .ok()?
                .flatten()
                .filter(|e| e.file_name().to_str().is_some_and(|n| n.eq_ignore_ascii_case(&self.name)));
            match (like.next(), like.next()) {
                (Some(one), None) => one.path(),
                _ => return None,
            }
        };
        let real = std::fs::canonicalize(path).ok()?;
        let inside = self.all.iter().filter_map(|f| std::fs::canonicalize(f).ok()).any(|f| real.starts_with(f));
        // Only a plain file: opening a pipe or a device could wait for ever.
        (inside && std::fs::metadata(&real).is_ok_and(|m| m.is_file())).then_some(real)
    }

    /// Reads from `from` to `to` (or on), at most [`READ_MOST`].
    pub(crate) fn read(&self, from: u64, to: Option<u64>) -> Result<Part, Problem> {
        let gone = |_| missing(&self.name);
        let mut file = File::open(self.real().ok_or_else(|| missing(&self.name))?).map_err(gone)?;
        let size = file.metadata().map_err(gone)?.len();
        let past = || {
            let why = format!("the file has {size} bytes");
            Problem::new(416, "WM3002", "The request doesn't match the contract", why)
        };
        if from >= size {
            return Err(past());
        }
        let most = to.map_or(READ_MOST, |to| (to - from).saturating_add(1).min(READ_MOST)).min(size - from);
        file.seek(SeekFrom::Start(from)).map_err(gone)?;
        let mut bytes = Vec::with_capacity(usize::try_from(most).unwrap_or_default());
        file.take(most).read_to_end(&mut bytes).map_err(gone)?;
        // It was cut short since its size was read.
        if bytes.is_empty() { Err(past()) } else { Ok(Part { from, bytes, size }) }
    }
}

/// Reads `bytes=a-b` or `bytes=a-`, and nothing else: no suffix and no several ranges.
pub(crate) fn range(words: &str) -> Result<(u64, Option<u64>), Problem> {
    let bad = || Problem::mismatch("Range is bytes=a-b or bytes=a-");
    // parse() takes a sign, which a range doesn't have.
    let number =
        |n: &str| n.bytes().all(|b| b.is_ascii_digit()).then(|| n.parse::<u64>().ok()).flatten().ok_or_else(bad);
    let (from, to) = words.strip_prefix("bytes=").and_then(|r| r.split_once('-')).ok_or_else(bad)?;
    let from = number(from)?;
    let to = if to.is_empty() { None } else { Some(number(to)?) };
    if to.is_some_and(|to| to < from) { Err(bad()) } else { Ok((from, to)) }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_file_can_be_read_for_ten_minutes_after_it_was_sent() {
        let files = ScanFiles::default();
        let from = Path::new("films");
        files.send("reads", "1", "a/disc.rom", Folders { from, all: &[] });
        assert!(files.allowed("reads", "1", "a/disc.rom").is_some());
        assert!(files.allowed("reads", "1", "a/disc.bin").is_some());
        let Some(long_ago) = Instant::now().checked_sub(READ_FOR + Duration::from_secs(1)) else { return };
        for sent in files.lock().values_mut() {
            sent.folders.get_mut("a/").unwrap().files.insert("disc.rom".into(), long_ago);
        }
        assert!(files.allowed("reads", "1", "a/disc.rom").is_none());
        assert!(files.allowed("reads", "1", "a/disc.bin").is_none(), "nor what is beside it");
    }
}
