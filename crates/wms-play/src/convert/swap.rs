// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Putting a new file in the old one's place, so that a crash, a power cut or a full disk at any moment leaves the old
//! file or the new one under the name, never half of each (LIB2-110, LIB2-116, LIB2-117).
//!
//! Before each rename a small journal says what is about to happen. A restart reads the journals left behind and finishes
//! or undoes the swap. All of it uses renames inside one folder: the new file is written in a work folder beside the
//! video, so it is on the same drive.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::policy::Output;
use super::{CONVERTED_INFIX, Error, ORIGINALS_FOLDER, WORK_FOLDER};

/// The file the journal of a swap is kept in, beside the work file.
const JOURNAL_EXT: &str = "journal";
/// What's written in the originals folder about each original kept, so Undo works after the history is gone.
const RECORD_SUFFIX: &str = ".wittymedia.json";

/// How a swap goes about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SwapMode {
    /// The old file moves to the originals folder; the new one takes its name.
    Keep,
    /// The new file is written beside the old one, which stays where it is.
    Beside,
}

/// What a swap is about to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Journal {
    /// How.
    pub swap: SwapMode,
    /// The file being replaced.
    pub path: PathBuf,
    /// The new file as it is written.
    pub temp_path: PathBuf,
    /// Where the new file ends up.
    pub final_path: PathBuf,
    /// Where the old one is kept; empty when it isn't.
    #[serde(default)]
    pub kept_path: PathBuf,
}

/// What is kept about a conversion beside the original, so it can be undone later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// The new file.
    pub made: PathBuf,
    /// The original, where it is kept.
    pub moved: PathBuf,
    /// Where the original was.
    pub was: PathBuf,
    /// The original's size in bytes.
    pub size_before: i64,
    /// When (Unix seconds).
    pub at: i64,
}

/// The folder in the same directory as a video that holds the originals.
pub fn originals_dir(video: &Path) -> PathBuf {
    video.parent().unwrap_or_else(|| Path::new(".")).join(ORIGINALS_FOLDER)
}

/// The work folder in the same directory as a video.
pub fn work_dir(video: &Path) -> PathBuf {
    video.parent().unwrap_or_else(|| Path::new(".")).join(WORK_FOLDER)
}

/// The name a new file ends up with: the old name with the new extension.
pub fn final_name(path: &Path, ext: &str) -> PathBuf {
    path.with_extension(ext)
}

/// The name of a copy written beside its original: `Film.wms-converted.mkv`.
pub fn beside_name(path: &Path, ext: &str) -> PathBuf {
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    path.with_file_name(format!("{stem}{CONVERTED_INFIX}{ext}"))
}

/// Where the journal of a work file is.
pub fn journal_path(temp: &Path) -> PathBuf {
    temp.with_extension(JOURNAL_EXT)
}

/// `path` if nothing is there, otherwise the first free `name (2).ext`, `name (3).ext`, …: never another file's name.
pub fn free_name(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    (2u32..)
        .map(|n| path.with_file_name(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists() && !record_path(p).exists())
        .unwrap_or_else(|| path.to_path_buf())
}

/// Whether the new file's name belongs to a different file the owner has: converting `Film.avi` to mkv beside an
/// unrelated `Film.mkv`. Such a swap is refused, never made over it.
pub fn name_taken(j: &Journal) -> bool {
    j.swap == SwapMode::Keep && j.final_path != j.path && j.final_path.exists()
}

fn record_path(kept: &Path) -> PathBuf {
    let mut name = kept.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(RECORD_SUFFIX);
    kept.with_file_name(name)
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), Error> {
    let tmp = path.with_extension("part");
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| Error::failed(e.to_string()))?;
    let mut file = std::fs::File::create(&tmp)?;
    std::io::Write::write_all(&mut file, &bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn sync_file(path: &Path) -> std::io::Result<()> {
    // Windows flushes a file only through a handle that may write to it (FlushFileBuffers); opening for writing
    // without truncate or create changes nothing in it.
    std::fs::OpenOptions::new().read(true).write(cfg!(windows)).open(path)?.sync_all()
}

/// Makes a folder's renames durable, so after a power cut the journal and the renames reach the disk in order.
/// Windows has no folder sync; NTFS keeps its metadata in order by itself.
fn sync_dir(dir: &Path) {
    #[cfg(unix)]
    if let Ok(d) = std::fs::File::open(dir) {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = dir;
}

fn sync_parent(path: &Path) {
    if let Some(dir) = path.parent() {
        sync_dir(dir);
    }
}

/// Makes the new file, which is fully written and checked, take the old one's place. The order is the safety:
/// the journal first, the old file out of the way, the new one in, then the journal goes.
///
/// # Errors
/// An error leaves the old file where it was (it's put back if it had moved).
pub fn swap(j: &Journal, size_before: i64, now: i64) -> Result<Option<Record>, Error> {
    if name_taken(j) {
        return Err(Error::Refused(format!(
            "{} is another file, so the converted one wasn't put over it.",
            j.final_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
        )));
    }
    // An earlier kept original is never replaced: this one gets a free name beside it, and the journal says which.
    let mut j = j.clone();
    if j.swap == SwapMode::Keep {
        j.kept_path = free_name(&j.kept_path);
    }
    let j = &j;
    sync_file(&j.temp_path)?;
    let jp = journal_path(&j.temp_path);
    write_json(&jp, j)?;
    sync_parent(&jp);
    let done = match j.swap {
        // The copy beside the original has a name of our own; a rename replaces an older copy in one step.
        SwapMode::Beside => std::fs::rename(&j.temp_path, &j.final_path).map(|()| None).map_err(Error::from),
        SwapMode::Keep => keep_swap(j, size_before, now).map(Some),
    };
    sync_parent(&j.final_path);
    sync_parent(&j.temp_path);
    match done {
        Ok(r) => {
            let _ = std::fs::remove_file(&jp);
            Ok(r)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&jp);
            Err(e)
        }
    }
}

fn keep_swap(j: &Journal, size_before: i64, now: i64) -> Result<Record, Error> {
    if let Some(dir) = j.kept_path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    // `swap` chose a free name: nothing in the originals folder is ever deleted or written over here.
    if j.kept_path.exists() {
        return Err(Error::failed("The originals folder already has a file of that name."));
    }
    std::fs::rename(&j.path, &j.kept_path)?;
    if let Some(dir) = j.kept_path.parent() {
        sync_dir(dir);
    }
    if let Err(e) = std::fs::rename(&j.temp_path, &j.final_path) {
        // The old one goes back, so the library never loses its file.
        let _ = std::fs::rename(&j.kept_path, &j.path);
        return Err(e.into());
    }
    let record =
        Record { made: j.final_path.clone(), moved: j.kept_path.clone(), was: j.path.clone(), size_before, at: now };
    // A record that can't be written only costs the page its Undo button: the files themselves are in place.
    let _ = write_json(&record_path(&j.kept_path), &record);
    Ok(record)
}

/// What a restart found of one swap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recovered {
    /// The swap had finished: the library should be told the file at `final_path` replaced the one at `path`.
    Finished(Journal),
    /// The old file was put back, or was never moved, and the new one is thrown away.
    RolledBack(Journal),
    /// A work file with no journal; thrown away.
    Dropped(PathBuf),
}

/// What a journal says, now.
fn recover_one(j: &Journal) -> Recovered {
    let temp = j.temp_path.exists();
    let finished = match j.swap {
        SwapMode::Keep => j.kept_path.exists() && j.final_path.exists() && !temp,
        SwapMode::Beside => !temp && j.final_path.exists(),
    };
    if finished {
        // It may have been cut short just before the record was written.
        if j.swap == SwapMode::Keep
            && !record_path(&j.kept_path).exists()
            && let Ok(meta) = std::fs::metadata(&j.kept_path)
        {
            let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
            let record = Record {
                made: j.final_path.clone(),
                moved: j.kept_path.clone(),
                was: j.path.clone(),
                size_before: i64::try_from(meta.len()).unwrap_or(i64::MAX),
                at: i64::try_from(at).unwrap_or(i64::MAX),
            };
            let _ = write_json(&record_path(&j.kept_path), &record);
        }
        return Recovered::Finished(j.clone());
    }
    // The old file is in the originals folder and the name is empty: put it back.
    if j.swap == SwapMode::Keep && j.kept_path.exists() && !j.path.exists() && temp {
        let _ = std::fs::rename(&j.kept_path, &j.path);
    }
    if temp {
        let _ = std::fs::remove_file(&j.temp_path);
    }
    Recovered::RolledBack(j.clone())
}

/// Finishes or undoes the swaps one folder's work folder holds, and clears the folder. The folder is the one beside the
/// videos (see [`work_dir`]).
pub fn recover_folder(work: &Path) -> Vec<Recovered> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(work) else { return out };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    files.sort();
    for p in &files {
        if p.extension().is_some_and(|e| e == JOURNAL_EXT) {
            match std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Journal>(&b).ok()) {
                Some(j) => out.push(recover_one(&j)),
                None => out.push(Recovered::Dropped(p.clone())),
            }
            let _ = std::fs::remove_file(p);
        }
    }
    // Whatever is left has no journal behind it: a conversion that was running, and now isn't.
    for p in files.iter().filter(|p| p.exists()) {
        let _ = if p.is_dir() { std::fs::remove_dir_all(p) } else { std::fs::remove_file(p) };
        if p.extension().is_none_or(|e| e != JOURNAL_EXT) {
            out.push(Recovered::Dropped(p.clone()));
        }
    }
    let _ = std::fs::remove_dir(work);
    out
}

/// Files that change places together: when one can't, those before it go back.
fn all_or_none<T>(work: impl FnOnce(&mut Moves) -> Result<T, Error>) -> Result<T, Error> {
    let mut moves = Moves::default();
    let done = work(&mut moves);
    if done.is_err() {
        for (from, to) in moves.0.into_iter().rev() {
            if let Err(error) = std::fs::rename(&to, &from) {
                tracing::warn!(%error, file = %from.display(), "a file couldn't go back to its place");
            }
        }
    }
    done
}

/// The moves made so far.
#[derive(Default)]
struct Moves(Vec<(PathBuf, PathBuf)>);

impl Moves {
    fn go(&mut self, from: &Path, to: &Path) -> Result<(), Error> {
        std::fs::rename(from, to)?;
        self.0.push((from.to_path_buf(), to.to_path_buf()));
        Ok(())
    }

    /// Moves a file that is about to be deleted into the work folder beside `video`. Deleting can't be taken back, so
    /// it waits until every file has moved.
    fn aside(&mut self, file: &Path, video: &Path) -> Result<PathBuf, Error> {
        let work = work_dir(video);
        std::fs::create_dir_all(&work)?;
        let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let to = work.join(format!("gone-{name}"));
        self.go(file, &to)?;
        Ok(to)
    }
}

/// Deletes files that stepped aside, and their work folder when nothing else is in it.
fn delete_aside(files: &[PathBuf]) {
    for file in files {
        if let Err(error) = std::fs::remove_file(file) {
            tracing::warn!(%error, file = %file.display(), "a file that was moved out of the way couldn't be deleted");
        }
        if let Some(work) = file.parent() {
            remove_if_empty(work);
        }
    }
}

/// Forgets kept originals that aren't kept any more.
fn forget(recs: &[Record]) {
    for rec in recs {
        let _ = std::fs::remove_file(record_path(&rec.moved));
        remove_if_empty(&originals_dir(&rec.was));
    }
}

/// Puts the originals of a title's files back (LIB2-117), all of them or none. Refused while any of the files is in use.
///
/// # Errors
/// [`Error::InUse`] while someone plays one, [`Error::Failed`] when an original isn't there or its place is taken.
/// Every file is then where it was.
pub fn undo(recs: &[Record], in_use: impl Fn(&Path) -> bool) -> Result<(), Error> {
    if recs.iter().any(|r| in_use(&r.made) || in_use(&r.moved) || in_use(&r.was)) {
        return Err(Error::InUse);
    }
    for rec in recs {
        if !rec.moved.exists() {
            return Err(Error::failed(if recs.len() > 1 {
                "The original of one part isn't there any more, so all the parts stay as they are."
            } else {
                "The original isn't there any more, so there is nothing to put back."
            }));
        }
        if rec.made != rec.was && rec.was.exists() {
            return Err(Error::failed(format!(
                "There's another file called {} now, so nothing was put back.",
                rec.was.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
            )));
        }
    }
    let aside = all_or_none(|moves| {
        let mut aside = Vec::new();
        for rec in recs {
            // The original goes back first, so that there is always a film; under the same name it can't.
            let same = rec.made == rec.was;
            if !same {
                moves.go(&rec.moved, &rec.was)?;
            }
            if rec.made.exists() {
                aside.push(moves.aside(&rec.made, &rec.was)?);
            }
            if same {
                moves.go(&rec.moved, &rec.was)?;
            }
        }
        Ok(aside)
    })?;
    delete_aside(&aside);
    forget(recs);
    Ok(())
}

/// Deletes what the conversion of a title left over (LIB2-117), all of it or nothing: the kept originals, whose new files
/// must be there and not empty, because they're the only copies left; and the copies waiting beside their originals.
///
/// # Errors
/// [`Error::InUse`] while one is played, [`Error::Failed`] when a new file isn't there. Every file is then where it was.
pub fn delete_leftovers(recs: &[Record], copies: &[PathBuf], in_use: impl Fn(&Path) -> bool) -> Result<(), Error> {
    if recs.iter().any(|r| in_use(&r.made) || in_use(&r.moved)) || copies.iter().any(|c| in_use(c)) {
        return Err(Error::InUse);
    }
    if !recs.iter().all(|r| std::fs::metadata(&r.made).is_ok_and(|m| m.len() > 0)) {
        return Err(Error::failed("The new file isn't there, and the original is the only copy left, so it stays."));
    }
    let aside = all_or_none(|moves| {
        let mut aside = Vec::new();
        for rec in recs.iter().filter(|r| r.moved.exists()) {
            aside.push(moves.aside(&rec.moved, &rec.was)?);
        }
        for copy in copies.iter().filter(|c| c.exists()) {
            aside.push(moves.aside(copy, copy)?);
        }
        Ok(aside)
    })?;
    delete_aside(&aside);
    forget(recs);
    Ok(())
}

/// A converted copy that is to take the place of the original it lies beside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopyToUse {
    /// The original, which the library uses now.
    pub original: PathBuf,
    /// The copy.
    pub copy: PathBuf,
    /// The original's size in bytes.
    pub size_before: i64,
}

/// Makes the converted copies beside a title's originals the files the library uses (LIB2-117), all of them or none: each
/// original goes to the originals folder, and its copy takes its place.
///
/// # Errors
/// [`Error::InUse`] while one is played, [`Error::Failed`] when a copy isn't there. Every file is then where it was.
pub fn use_copies(copies: &[CopyToUse], now: i64, in_use: impl Fn(&Path) -> bool) -> Result<Vec<Record>, Error> {
    if copies.iter().any(|c| in_use(&c.original) || in_use(&c.copy)) {
        return Err(Error::InUse);
    }
    if !copies.iter().all(|c| c.copy.exists()) {
        return Err(Error::failed(if copies.len() > 1 {
            "The converted copy of one part isn't there, so all the parts stay as they are."
        } else {
            "The converted copy isn't there."
        }));
    }
    let mut done: Vec<Record> = Vec::with_capacity(copies.len());
    for c in copies {
        let name = c.original.file_name().map(|n| n.to_owned()).unwrap_or_default();
        let ext = c.copy.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
        let j = Journal {
            swap: SwapMode::Keep,
            path: c.original.clone(),
            temp_path: c.copy.clone(),
            final_path: final_name(&c.original, &ext),
            kept_path: originals_dir(&c.original).join(name),
        };
        match swap(&j, c.size_before, now).and_then(|r| r.ok_or_else(|| Error::failed("nothing was recorded"))) {
            Ok(rec) => done.push(rec),
            Err(e) => {
                for (rec, c) in done.iter().zip(copies).rev() {
                    let back = std::fs::rename(&rec.made, &c.copy).and_then(|()| std::fs::rename(&rec.moved, &rec.was));
                    if let Err(error) = back {
                        tracing::warn!(%error, file = %rec.was.display(), "a part of a split movie couldn't be put back");
                    }
                }
                forget(&done);
                return Err(e);
            }
        }
    }
    Ok(done)
}

/// The originals in these videos' folders that were kept since a moment, by where each was; the newest of each.
pub fn kept_since<'a>(folders: impl IntoIterator<Item = &'a Path>, since: i64) -> HashMap<PathBuf, Record> {
    let mut found: HashMap<PathBuf, Record> = HashMap::new();
    for folder in folders {
        let Ok(entries) = std::fs::read_dir(folder.join(ORIGINALS_FOLDER)) else { continue };
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().ends_with(RECORD_SUFFIX) {
                continue;
            }
            let read = std::fs::read(entry.path()).ok().and_then(|b| serde_json::from_slice::<Record>(&b).ok());
            let Some(rec) = read.filter(|r| r.at >= since && r.moved.exists() && r.made.exists()) else { continue };
            if found.get(&rec.was).is_none_or(|other| other.at <= rec.at) {
                found.insert(rec.was.clone(), rec);
            }
        }
    }
    found
}

/// Reads what is kept about an original.
pub fn read_record(kept: &Path) -> Option<Record> {
    serde_json::from_slice(&std::fs::read(record_path(kept)).ok()?).ok()
}

/// Removes a folder if nothing is in it.
pub fn remove_if_empty(dir: &Path) {
    let _ = std::fs::remove_dir(dir);
}

/// Which output the swap follows: Keep and Replace move the old file out of the way, Beside leaves it.
pub fn mode_for(o: Output) -> SwapMode {
    if o == Output::Beside { SwapMode::Beside } else { SwapMode::Keep }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::slice::from_ref;

    use super::*;

    struct Film {
        _dir: tempfile::TempDir,
        path: PathBuf,
        temp: PathBuf,
    }

    fn film() -> Film {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("The Paper Lantern (2011).avi");
        std::fs::write(&path, b"old bytes").unwrap();
        let work = work_dir(&path);
        std::fs::create_dir_all(&work).unwrap();
        let temp = work.join("job1.mkv");
        std::fs::write(&temp, b"new bytes, smaller").unwrap();
        Film { _dir: dir, path, temp }
    }

    fn keep_journal(f: &Film) -> Journal {
        let name = f.path.file_name().unwrap();
        Journal {
            swap: SwapMode::Keep,
            path: f.path.clone(),
            temp_path: f.temp.clone(),
            final_path: final_name(&f.path, "mkv"),
            kept_path: originals_dir(&f.path).join(name),
        }
    }

    #[test]
    fn the_names() {
        let p = Path::new("/m/Film (2011).avi");
        assert_eq!(final_name(p, "mkv"), Path::new("/m/Film (2011).mkv"));
        assert_eq!(beside_name(p, "mp4"), Path::new("/m/Film (2011).wms-converted.mp4"));
        assert_eq!(originals_dir(p), Path::new("/m/.wittymedia-originals"));
        assert_eq!(work_dir(p), Path::new("/m/.wittymedia-work"));
        assert_eq!(mode_for(Output::Replace), SwapMode::Keep);
        assert_eq!(mode_for(Output::Beside), SwapMode::Beside);
    }

    /// LIB2-110: keep moves the original aside and the new file takes the name, with a record for Undo.
    #[test]
    fn keep_moves_the_original_aside() {
        let f = film();
        let j = keep_journal(&f);
        let rec = swap(&j, 9, 100).unwrap().unwrap();
        assert!(!f.path.exists() && j.final_path.exists() && j.kept_path.exists() && !f.temp.exists());
        assert_eq!(std::fs::read(&j.kept_path).unwrap(), b"old bytes");
        assert!(!journal_path(&f.temp).exists(), "the journal goes when the swap is done");
        assert_eq!(read_record(&j.kept_path).unwrap(), rec);
    }

    /// A converted file never takes the name of a different file the owner has: Film.avi to mkv beside a separate
    /// Film.mkv is refused, and both files stay exactly as they were.
    #[test]
    fn a_new_file_never_lands_on_another_file() {
        let f = film();
        let j = keep_journal(&f);
        std::fs::write(&j.final_path, b"the owner's other file").unwrap();
        assert!(name_taken(&j));
        assert!(matches!(swap(&j, 9, 100), Err(Error::Refused(_))));
        assert_eq!(std::fs::read(&j.final_path).unwrap(), b"the owner's other file");
        assert_eq!(std::fs::read(&f.path).unwrap(), b"old bytes");
        assert!(!j.kept_path.exists() && !journal_path(&f.temp).exists());
        // The same name (an mkv made into a new mkv) is the file itself, so that swap goes ahead.
        let same = Journal { final_path: f.path.clone(), ..j.clone() };
        assert!(!name_taken(&same));
    }

    /// Converting the same file twice keeps both originals: nothing in the originals folder is deleted, the second gets
    /// a free name, and each record points at its own file.
    #[test]
    fn an_earlier_original_is_never_replaced() {
        let f = film();
        let mut j = keep_journal(&f);
        j.final_path = f.path.clone(); // same name and extension, as a second conversion would be
        let first = swap(&j, 9, 100).unwrap().unwrap();
        assert_eq!(first.moved, j.kept_path);
        assert_eq!(std::fs::read(&first.moved).unwrap(), b"old bytes");

        std::fs::write(&f.temp, b"second conversion").unwrap();
        let second = swap(&j, 18, 200).unwrap().unwrap();
        assert_ne!(second.moved, first.moved);
        assert_eq!(second.moved.file_name().unwrap(), "The Paper Lantern (2011) (2).avi");
        assert_eq!(std::fs::read(&first.moved).unwrap(), b"old bytes", "the true original is still there");
        assert_eq!(std::fs::read(&second.moved).unwrap(), b"new bytes, smaller");
        assert_eq!(std::fs::read(&f.path).unwrap(), b"second conversion");
        assert_eq!(read_record(&first.moved).unwrap(), first);
        assert_eq!(read_record(&second.moved).unwrap(), second);
    }

    #[test]
    fn free_names_count_up() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("Film.sup");
        assert_eq!(free_name(&p), p);
        std::fs::write(&p, b"x").unwrap();
        assert_eq!(free_name(&p), dir.path().join("Film (2).sup"));
        std::fs::write(dir.path().join("Film (2).sup"), b"x").unwrap();
        assert_eq!(free_name(&p), dir.path().join("Film (3).sup"));
    }

    /// LIB2-110: beside leaves the original alone.
    #[test]
    fn beside_leaves_the_original() {
        let f = film();
        let j = Journal {
            swap: SwapMode::Beside,
            path: f.path.clone(),
            temp_path: f.temp.clone(),
            final_path: beside_name(&f.path, "mkv"),
            kept_path: PathBuf::new(),
        };
        assert!(swap(&j, 9, 1).unwrap().is_none());
        assert_eq!(std::fs::read(&f.path).unwrap(), b"old bytes");
        assert_eq!(std::fs::read(&j.final_path).unwrap(), b"new bytes, smaller");
    }

    /// Port of the recovery tests: a crash at each point in the swap.
    #[test]
    fn a_crash_at_each_point_leaves_one_file_under_the_name() {
        // 1. The journal is written and nothing has moved yet.
        let f = film();
        let j = keep_journal(&f);
        write_json(&journal_path(&f.temp), &j).unwrap();
        let got = recover_folder(&work_dir(&f.path));
        assert!(matches!(got[0], Recovered::RolledBack(_)));
        assert_eq!(std::fs::read(&f.path).unwrap(), b"old bytes", "the old file is still under its name");
        assert!(!f.temp.exists() && !work_dir(&f.path).exists(), "the work folder is cleaned");

        // 2. The old file has moved, the new one hasn't taken its place: the old one comes back.
        let f = film();
        let j = keep_journal(&f);
        write_json(&journal_path(&f.temp), &j).unwrap();
        std::fs::create_dir_all(originals_dir(&f.path)).unwrap();
        std::fs::rename(&f.path, &j.kept_path).unwrap();
        let got = recover_folder(&work_dir(&f.path));
        assert!(matches!(got[0], Recovered::RolledBack(_)));
        assert_eq!(std::fs::read(&f.path).unwrap(), b"old bytes", "the old one is put back");
        assert!(!j.kept_path.exists() && !j.final_path.exists());

        // 3. Both renames happened, the journal wasn't removed: it finished, and the library is told.
        let f = film();
        let j = keep_journal(&f);
        write_json(&journal_path(&f.temp), &j).unwrap();
        std::fs::create_dir_all(originals_dir(&f.path)).unwrap();
        std::fs::rename(&f.path, &j.kept_path).unwrap();
        std::fs::rename(&f.temp, &j.final_path).unwrap();
        let got = recover_folder(&work_dir(&f.path));
        assert_eq!(got, [Recovered::Finished(j.clone())]);
        assert!(j.final_path.exists() && j.kept_path.exists());

        // 4. A beside copy that was in place.
        let f = film();
        let j = Journal {
            swap: SwapMode::Beside,
            path: f.path.clone(),
            temp_path: f.temp.clone(),
            final_path: beside_name(&f.path, "mkv"),
            kept_path: PathBuf::new(),
        };
        write_json(&journal_path(&f.temp), &j).unwrap();
        std::fs::rename(&f.temp, &j.final_path).unwrap();
        assert_eq!(recover_folder(&work_dir(&f.path)), [Recovered::Finished(j.clone())]);
        // ... and one that wasn't.
        let f = film();
        let j = Journal {
            swap: SwapMode::Beside,
            path: f.path.clone(),
            temp_path: f.temp.clone(),
            final_path: beside_name(&f.path, "mkv"),
            kept_path: PathBuf::new(),
        };
        write_json(&journal_path(&f.temp), &j).unwrap();
        assert!(matches!(recover_folder(&work_dir(&f.path))[0], Recovered::RolledBack(_)));
        assert!(!j.final_path.exists() && f.path.exists());

        // 5. A half-written work file with no journal is thrown away.
        let f = film();
        let got = recover_folder(&work_dir(&f.path));
        assert_eq!(got, [Recovered::Dropped(f.temp.clone())]);
        assert!(f.path.exists());
    }

    /// LIB2-117: undo puts the original back, delete-leftover keeps the new file, use-copy swaps a beside copy in.
    #[test]
    fn undo_delete_leftover_and_use_copy() {
        let busy = |p: &Path| p.to_string_lossy().contains("busy");
        let f = film();
        let j = keep_journal(&f);
        let rec = swap(&j, 9, 1).unwrap().unwrap();
        // Refused while played.
        let played = |p: &Path| p == rec.made;
        assert!(matches!(undo(from_ref(&rec), played), Err(Error::InUse)));
        assert!(matches!(delete_leftovers(from_ref(&rec), &[], played), Err(Error::InUse)));
        assert!(rec.made.exists() && rec.moved.exists());
        // Undo: the original returns under its own name, and the new file goes.
        undo(from_ref(&rec), busy).unwrap();
        assert_eq!(std::fs::read(&f.path).unwrap(), b"old bytes");
        assert!(!rec.made.exists() && !rec.moved.exists() && !originals_dir(&f.path).exists());

        // Delete the leftover: the new file stays.
        let f = film();
        let rec = swap(&keep_journal(&f), 9, 1).unwrap().unwrap();
        delete_leftovers(from_ref(&rec), &[], busy).unwrap();
        assert!(rec.made.exists() && !rec.moved.exists() && !originals_dir(&f.path).exists());
        // With no new file the original is the only copy and stays.
        let f = film();
        let rec = swap(&keep_journal(&f), 9, 1).unwrap().unwrap();
        std::fs::remove_file(&rec.made).unwrap();
        assert!(delete_leftovers(from_ref(&rec), &[], busy).is_err() && rec.moved.exists());

        // Use the copy: a beside copy takes the original's place.
        let f = film();
        let copy = beside_name(&f.path, "mkv");
        std::fs::copy(&f.temp, &copy).unwrap();
        let one = [CopyToUse { original: f.path.clone(), copy: copy.clone(), size_before: 9 }];
        let rec = use_copies(&one, 1, busy).unwrap().remove(0);
        assert!(!copy.exists() && rec.made.exists() && rec.moved.exists() && !f.path.exists());
        assert_eq!(rec.made, final_name(&f.path, "mkv"));
        assert!(use_copies(&one, 1, busy).is_err());
    }

    /// The parts of a split film go back, are used and are cleared away together: when one can't, none is.
    #[test]
    fn all_parts_of_a_film_or_none() {
        let never = |_: &Path| false;
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        let was = [at("Kite cd1.avi"), at("Kite cd2.avi")];
        let read = |p: &Path| std::fs::read(p).unwrap();
        let convert = || -> Vec<Record> {
            let made = was.iter().map(|path| {
                std::fs::create_dir_all(work_dir(path)).unwrap();
                let temp = work_dir(path).join("job.mp4");
                std::fs::write(&temp, b"new").unwrap();
                let j = Journal {
                    swap: SwapMode::Keep,
                    path: path.clone(),
                    temp_path: temp,
                    final_path: final_name(path, "mp4"),
                    kept_path: originals_dir(path).join(path.file_name().unwrap()),
                };
                swap(&j, 3, 50).unwrap().unwrap()
            });
            made.collect()
        };
        was.iter().for_each(|p| std::fs::write(p, b"old").unwrap());
        let recs = convert();
        let converted = || recs.iter().all(|r| read(&r.made) == b"new" && read(&r.moved) == b"old" && !r.was.exists());
        assert!(converted());

        // The second is played, has lost its original, or its place is taken: the first stays converted too.
        let second = recs[1].made.clone();
        assert!(matches!(undo(&recs, |p| p == second), Err(Error::InUse)) && converted());
        assert!(matches!(delete_leftovers(&recs, &[], |p| p == second), Err(Error::InUse)) && converted());
        std::fs::rename(&recs[1].moved, at("elsewhere")).unwrap();
        assert!(undo(&recs, never).unwrap_err().to_string().contains("one part"));
        std::fs::rename(at("elsewhere"), &recs[1].moved).unwrap();
        std::fs::write(&was[1], b"another").unwrap();
        assert!(undo(&recs, never).unwrap_err().to_string().contains("another file"));
        assert_eq!(read(&was[1]), b"another");
        std::fs::remove_file(&was[1]).unwrap();
        assert!(converted());
        // A move that fails half way, because a folder is where the second would step aside to: the first goes back.
        let blocked = work_dir(&was[1]).join("gone-Kite cd2.mp4");
        std::fs::create_dir_all(blocked.join("in the way")).unwrap();
        assert!(undo(&recs, never).is_err() && converted());
        std::fs::remove_dir_all(work_dir(&was[1])).unwrap();
        // One new file is gone: both originals stay.
        std::fs::rename(&recs[1].made, at("elsewhere")).unwrap();
        assert!(delete_leftovers(&recs, &[], never).is_err() && recs.iter().all(|r| r.moved.exists()));
        std::fs::rename(at("elsewhere"), &recs[1].made).unwrap();

        let found = kept_since([dir.path()], 50);
        assert_eq!((found.len(), found.get(&was[0])), (2, Some(&recs[0])));
        assert!(kept_since([dir.path()], 51).is_empty(), "an older run's");

        undo(&recs, never).unwrap();
        assert!(was.iter().all(|p| read(p) == b"old") && recs.iter().all(|r| !r.made.exists() && !r.moved.exists()));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2, "nothing is left behind");
        delete_leftovers(&convert(), &[], never).unwrap();
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);

        // Copies beside: the second one's new name is another file's, so neither is used.
        std::fs::remove_file(at("Kite cd1.mp4")).unwrap();
        std::fs::remove_file(at("Kite cd2.mp4")).unwrap();
        let copies = was.clone().map(|original| {
            std::fs::write(&original, b"old").unwrap();
            let copy = beside_name(&original, "mp4");
            std::fs::write(&copy, b"new").unwrap();
            CopyToUse { original, copy, size_before: 3 }
        });
        std::fs::write(at("Kite cd2.mp4"), b"another").unwrap();
        assert!(matches!(use_copies(&copies, 1, never), Err(Error::Refused(_))));
        assert!(copies.iter().all(|c| read(&c.original) == b"old" && read(&c.copy) == b"new"));
        assert!(!at("Kite cd1.mp4").exists() && !originals_dir(&was[0]).exists());
        std::fs::remove_file(at("Kite cd2.mp4")).unwrap();
        assert_eq!(use_copies(&copies, 1, never).unwrap().len(), 2);
        assert!(was.iter().all(|p| !p.exists() && read(&final_name(p, "mp4")) == b"new"));
    }

    /// Undo of a file converted to the same name (an MKV remade as an MKV).
    #[test]
    fn undo_with_the_same_name() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mkv");
        std::fs::write(&path, b"old").unwrap();
        let work = work_dir(&path);
        std::fs::create_dir_all(&work).unwrap();
        let temp = work.join("job.mkv");
        std::fs::write(&temp, b"new").unwrap();
        let j = Journal {
            swap: SwapMode::Keep,
            path: path.clone(),
            temp_path: temp,
            final_path: path.clone(),
            kept_path: originals_dir(&path).join("a.mkv"),
        };
        let rec = swap(&j, 3, 1).unwrap().unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        undo(from_ref(&rec), |_| false).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert!(!work.exists());
    }
}
