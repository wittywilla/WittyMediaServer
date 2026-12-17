// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Forgetting what was downloaded (LIB-126), so a library can be matched and filled in again from its file names, as on
//! a new server. Two parts, each optional:
//!
//! - files: what this server saved beside the media (artwork, NFOs). Only files it recorded writing, and NFOs that carry
//!   its marker, are removed; a person's own NFO that was kept as `<name>.nfo.bak` goes back in its place. Nothing else
//!   in the folders is touched, and nothing outside them is reached through a link. It runs on a read-only library too:
//!   read-only stops the server adding to the folders, and these are its own leftovers.
//! - details: what services said about each title, which is dropped, keeping every id and whatever a person locked or
//!   typed. The rule for that is pure ([`clean_meta`], [`keep_personal`]); the library applies it to its rows.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;

use super::MAX_NFO;
use super::nfo::MARKER;
use crate::names::kinds::LibraryKind;

/// The first bytes of every macOS "._" file, which holds another file's extra attributes.
pub const APPLE_DOUBLE_MAGIC: [u8; 4] = [0x00, 0x05, 0x16, 0x07];

/// What was done.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ForgetResult {
    /// Libraries done.
    pub libraries: usize,
    /// Files of the server's removed.
    pub removed: usize,
    /// A person's NFO put back from its `.nfo.bak`.
    pub restored: usize,
    /// macOS "._" files that went with them.
    pub companions: usize,
    /// Recorded, but changed since or couldn't be removed.
    pub skipped: usize,
    /// Films and episodes reset.
    pub titles: usize,
    /// Shows reset.
    pub shows: usize,
    /// Pictures removed from the artwork cache.
    pub cached: usize,
    /// Downloaded logos dropped.
    pub logos: usize,
    /// Fields kept because a person locked or typed them.
    pub locked_kept: usize,
    /// Libraries whose kind of details aren't looked up this way.
    pub not_reset: Vec<String>,
    /// What went wrong, at most 50.
    pub problems: Vec<String>,
}

impl ForgetResult {
    /// Notes a problem; only the first 50 are kept.
    pub fn problem(&mut self, s: impl Into<String>) {
        if self.problems.len() < 50 {
            self.problems.push(s.into());
        }
    }
}

/// Whether forgetting the details of this kind of library means something: titles looked up by file name. Music, books,
/// photos and games keep their own kinds of facts.
pub fn forgets_details(kind: LibraryKind) -> bool {
    matches!(
        kind,
        LibraryKind::Movies | LibraryKind::Discs | LibraryKind::Shows | LibraryKind::Anime | LibraryKind::Videos
    )
}

/// A file the server recorded writing beside media.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    /// Where it is.
    pub path: PathBuf,
    /// When it was written, in seconds.
    pub written_at: i64,
    /// Its size then.
    pub size: u64,
}

/// What became of one file the server may have saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removal {
    /// Nothing there.
    Absent,
    /// Something there that isn't the server's: left alone.
    NotOurs,
    /// The server's, removed.
    Removed,
}

/// Where the smaller copies of a picture are, given its path and when it last changed (seconds).
pub type SmallCopies<'a> = dyn Fn(&Path, i64) -> Vec<PathBuf> + 'a;

/// What is asked of the file part.
#[derive(Default)]
pub struct FilesIn<'a> {
    /// The library's folders. Each has to be reachable and not empty, or it's left alone: a drive that is away reads as
    /// missing or empty.
    pub roots: Vec<PathBuf>,
    /// Everything on record.
    pub tracked: Vec<Saved>,
    /// Where the smaller copies of a picture are, for cleaning them up with it: given the picture's path and when it
    /// last changed (seconds).
    pub small_copies: Option<&'a SmallCopies<'a>>,
}

/// What the file part did, besides the counts.
#[derive(Debug, Default)]
pub struct FilesOut {
    /// What was removed, so titles pointing at them can go without a picture until scanned again.
    pub removed: Vec<PathBuf>,
    /// Records to delete: what was dealt with. A file that couldn't be removed stays on record, to try again.
    pub forget_records: Vec<PathBuf>,
}

fn is_nfo_name(p: &Path) -> bool {
    p.extension().is_some_and(|e| e.eq_ignore_ascii_case("nfo"))
}

fn root_of<'a>(path: &Path, roots: &'a [PathBuf]) -> Option<&'a PathBuf> {
    roots.iter().find(|r| path.starts_with(r) && path != r.as_path())
}

/// The parts of `path` under `root`, if it is a plain path inside and no step of the way is a link. The last part may
/// be anything. A folder swapped for a link can't lead anywhere else.
fn inside(root: &Path, path: &Path) -> Result<Option<PathBuf>, String> {
    let rel = path.strip_prefix(root).map_err(|_| "not inside the library".to_owned())?;
    let mut cur = root.to_path_buf();
    let parts: Vec<_> = rel.components().collect();
    for (i, c) in parts.iter().enumerate() {
        let Component::Normal(n) = c else { return Err("can't be reached safely".into()) };
        cur.push(n);
        if i + 1 == parts.len() {
            break;
        }
        match std::fs::symlink_metadata(&cur) {
            Ok(md) if md.is_dir() => {}
            Ok(_) => return Err("can't be reached safely".into()), // a link or a file where a folder was
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(Some(cur))
}

fn read_head(p: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let f = std::fs::File::open(p)?;
    if !f.metadata()?.is_file() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "not a plain file"));
    }
    let mut v = Vec::new();
    f.take(limit).read_to_end(&mut v)?;
    Ok(v)
}

fn apple_double_of(p: &Path) -> PathBuf {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    p.with_file_name(format!("._{name}"))
}

fn is_apple_double(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file()) && read_head(p, 4).is_ok_and(|h| h == APPLE_DOUBLE_MAGIC)
}

fn mtime_secs(md: &std::fs::Metadata) -> i64 {
    md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

/// Removes one file of the server's from inside `root`, if `ours` says it is: it is given the file's details and, for an
/// NFO, its contents (pictures aren't read).
fn remove_saved(
    root: &Path,
    path: &Path,
    ours: &dyn Fn(&std::fs::Metadata, &[u8]) -> bool,
    inp: &FilesIn<'_>,
    res: &mut ForgetResult,
) -> Result<Removal, String> {
    if path.to_string_lossy().to_lowercase().ends_with(".bak") {
        return Ok(Removal::NotOurs); // a person's file, kept by the server: never removed as the server's
    }
    let Some(abs) = inside(root, path)? else { return Ok(Removal::Absent) };
    let md = match std::fs::symlink_metadata(&abs) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Removal::Absent),
        Err(e) => return Err(e.to_string()),
    };
    if !md.is_file() {
        return Ok(Removal::NotOurs); // a link or a folder now: whatever it is, it isn't what was written
    }
    let head = if is_nfo_name(&abs) { read_head(&abs, MAX_NFO).map_err(|e| e.to_string())? } else { Vec::new() };
    if !ours(&md, &head) {
        return Ok(Removal::NotOurs);
    }
    std::fs::remove_file(&abs).map_err(|e| e.to_string())?;
    res.removed += 1;
    if !is_nfo_name(&abs)
        && let Some(f) = inp.small_copies
    {
        for c in f(path, mtime_secs(&md)) {
            if std::fs::remove_file(c).is_ok() {
                res.cached += 1;
            }
        }
    }
    let companion = apple_double_of(&abs);
    if is_apple_double(&companion) && std::fs::remove_file(&companion).is_ok() {
        res.companions += 1;
    }
    // A person's own NFO, kept when the server wrote over it, goes back.
    if is_nfo_name(&abs) {
        let mut bak = abs.clone().into_os_string();
        bak.push(".bak");
        let bak = PathBuf::from(bak);
        if std::fs::symlink_metadata(&bak).is_ok_and(|m| m.is_file()) {
            std::fs::rename(&bak, &abs).map_err(|e| e.to_string())?;
            res.restored += 1;
            let (from, to) = (apple_double_of(&bak), apple_double_of(&abs));
            if is_apple_double(&from) && std::fs::symlink_metadata(&to).is_err() {
                let _ = std::fs::rename(from, to);
            }
        }
    }
    Ok(Removal::Removed)
}

fn walk_for_nfos(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(root) else { return };
    let mut list: Vec<_> = rd.flatten().collect();
    list.sort_by_key(std::fs::DirEntry::file_name);
    for e in list {
        let Ok(md) = std::fs::symlink_metadata(e.path()) else { continue };
        if md.is_dir() {
            walk_for_nfos(&e.path(), out); // a link to a folder isn't a folder here, so it isn't followed
        } else if md.is_file() && is_nfo_name(&e.path()) {
            out.push(e.path());
        }
    }
}

/// Removes what the server saved into a library's folders. Only what's on record, and NFOs with the server's marker
/// (found by walking the folders), are the server's.
pub fn forget_files(inp: &FilesIn<'_>, res: &mut ForgetResult) -> FilesOut {
    let mut out = FilesOut::default();
    let mut roots = Vec::new();
    for p in &inp.roots {
        if !p.is_absolute() {
            continue;
        }
        match std::fs::read_dir(p) {
            Err(_) => res.problem(format!("{}: can't be reached, so nothing in it was removed", p.display())),
            Ok(mut it) => {
                if it.next().is_some() {
                    roots.push(p.clone());
                }
            }
        }
    }
    if roots.is_empty() {
        return out;
    }
    let mut done: BTreeSet<PathBuf> = BTreeSet::new();
    for f in &inp.tracked {
        let Some(root) = root_of(&f.path, &roots) else { continue };
        done.insert(f.path.clone());
        let is_nfo = is_nfo_name(&f.path);
        let ours = |md: &std::fs::Metadata, head: &[u8]| {
            if is_nfo {
                return head.windows(MARKER.len()).any(|w| w == MARKER.as_bytes());
            }
            // Someone may have put a picture of their own at the same name since.
            md.len() == f.size && mtime_secs(md) <= f.written_at + 2
        };
        match remove_saved(root, &f.path, &ours, inp, res) {
            Err(e) => {
                res.skipped += 1;
                res.problem(format!("{}: {e}", f.path.display()));
                continue; // kept on record, to try again
            }
            Ok(Removal::Removed) => out.removed.push(f.path.clone()),
            Ok(Removal::NotOurs) => res.skipped += 1, // the server wrote it once, and someone has replaced it since
            Ok(Removal::Absent) => {}
        }
        out.forget_records.push(f.path.clone());
    }
    // NFOs written before files were recorded carry the marker: found by walking the folders.
    for root in &roots {
        let mut found = Vec::new();
        walk_for_nfos(root, &mut found);
        for p in found {
            if !done.insert(p.clone()) {
                continue;
            }
            // A person's own NFO (no marker) is simply not the server's: not counted.
            let ours = |_: &std::fs::Metadata, head: &[u8]| head.windows(MARKER.len()).any(|w| w == MARKER.as_bytes());
            match remove_saved(root, &p, &ours, inp, res) {
                Err(e) => {
                    res.skipped += 1;
                    res.problem(format!("{}: {e}", p.display()));
                }
                Ok(Removal::Removed) => out.removed.push(p),
                Ok(_) => {}
            }
        }
    }
    out
}

// ---------------------------------------------------------------- the details

/// What a title's metadata row records about where each field came from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TitleMeta {
    /// Fields a person locked.
    pub locks: BTreeSet<String>,
    /// Where each field came from; "You" is typed by a person.
    pub sources: BTreeMap<String, String>,
    /// What each field was when a person last set it.
    pub baseline: BTreeMap<String, String>,
    /// Read from the file, not downloaded.
    pub audio_format: String,
}

/// The source word for a field a person typed.
pub const SOURCE_YOU: &str = "You";

/// A person locked the field or typed it, so it stays.
pub fn personal(m: &TitleMeta, field: &str) -> bool {
    m.locks.contains(field) || m.sources.get(field).is_some_and(|s| s == SOURCE_YOU)
}

/// A title's row as a new scan starts it, with what a person owns carried over.
pub fn clean_meta(prev: &TitleMeta) -> TitleMeta {
    let mut m =
        TitleMeta { locks: prev.locks.clone(), audio_format: prev.audio_format.clone(), ..TitleMeta::default() };
    for (f, src) in &prev.sources {
        if personal(prev, f) {
            m.sources.insert(f.clone(), src.clone());
        }
    }
    for (f, b) in &prev.baseline {
        if personal(prev, f) {
            m.baseline.insert(f.clone(), b.clone());
        }
    }
    m
}

/// Copies what a person owns from the title as it was onto the clean one, and counts it. Everything else is left as the
/// clean title has it. The sort title follows the title unless a person set it: `sort_of` makes one.
pub fn keep_personal(
    prev_fields: &BTreeMap<String, String>,
    prev_meta: &TitleMeta,
    clean: &mut BTreeMap<String, String>,
    sort_of: &dyn Fn(&str) -> String,
    res: &mut ForgetResult,
) {
    for (f, v) in prev_fields {
        if personal(prev_meta, f) {
            clean.insert(f.clone(), v.clone());
            res.locked_kept += 1;
        }
    }
    if !personal(prev_meta, "sortTitle") {
        let title = clean.get("title").cloned().unwrap_or_default();
        clean.insert("sortTitle".into(), sort_of(&title));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

    fn put(p: &Path, b: &[u8]) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b).unwrap();
    }

    fn apple() -> Vec<u8> {
        let mut v = APPLE_DOUBLE_MAGIC.to_vec();
        v.extend_from_slice(&[0, 2, 0, 0]);
        v
    }

    #[test]
    fn removes_only_the_servers_own() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let r = root.path();
        let film = r.join("Harbour Lights (2001)");
        let media = film.join("Harbour Lights (2001).mkv");
        put(&media, b"film");
        // The server wrote a poster and an NFO over a person's NFO, which it kept as .bak.
        let user_nfo = film.join("Harbour Lights (2001).nfo");
        put(&user_nfo, format!("{MARKER}\n<movie/>").as_bytes());
        put(&film.join("Harbour Lights (2001).nfo.bak"), b"<movie><title>Mine</title></movie>");
        let poster = film.join("poster.jpg");
        let fanart = film.join("fanart.jpg");
        put(&poster, PNG);
        put(&fanart, PNG);
        let picked = r.join("picked.jpg");
        put(&picked, PNG);
        // macOS companions: one real, one only named like one.
        put(&film.join("._poster.jpg"), &apple());
        let not_ad = film.join("._fanart.jpg");
        put(&not_ad, b"someone's own file");
        put(&film.join("._Harbour Lights (2001).nfo.bak"), &apple());
        // An NFO from before there was a record, and a person's picture and NFO beside it.
        let old = r.join("Old Film (1990)");
        put(&old.join("Old Film (1990).nfo"), format!("<?xml version=\"1.0\"?>\n{MARKER}\n<movie/>").as_bytes());
        let theirs = old.join("poster.jpg");
        put(&theirs, PNG);
        let their_nfo = old.join("movie.nfo");
        put(&their_nfo, b"<movie><title>Their own</title></movie>");
        // A picture the server wrote and someone has since replaced.
        let replaced = r.join("Replaced (2005)").join("poster.jpg");
        put(&replaced, PNG);
        let mut bigger = PNG.to_vec();
        bigger.extend_from_slice(b"a bigger picture of their own");
        put(&replaced, &bigger);
        // A folder that is a link out of the library, holding what looks like the server's.
        put(&outside.path().join("elsewhere.nfo"), MARKER.as_bytes());
        put(&outside.path().join("poster.jpg"), PNG);
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.path(), r.join("linked")).unwrap();

        let now = 4_000_000_000;
        let mut tracked = vec![
            Saved { path: poster.clone(), written_at: now, size: PNG.len() as u64 },
            Saved { path: fanart.clone(), written_at: now, size: PNG.len() as u64 },
            Saved { path: user_nfo.clone(), written_at: now, size: 0 },
            Saved { path: replaced.clone(), written_at: now, size: PNG.len() as u64 },
            Saved { path: r.join("gone/poster.jpg"), written_at: now, size: 1 },
        ];
        #[cfg(unix)]
        tracked.push(Saved { path: r.join("linked/poster.jpg"), written_at: now, size: PNG.len() as u64 });
        let copy = r.join("small-copy.jpg");
        put(&copy, b"x");
        let copies = |_: &Path, _: i64| vec![copy.clone()];
        let inp = FilesIn {
            roots: vec![r.to_path_buf(), PathBuf::from("relative/is/ignored")],
            tracked,
            small_copies: Some(&copies),
        };
        let mut res = ForgetResult::default();
        let out = forget_files(&inp, &mut res);

        for p in [
            &poster,
            &fanart,
            &old.join("Old Film (1990).nfo"),
            &film.join("._poster.jpg"),
            &film.join("Harbour Lights (2001).nfo.bak"),
            &film.join("._Harbour Lights (2001).nfo.bak"),
        ] {
            assert!(!p.exists(), "{} is still there", p.display());
        }
        let mut kept = vec![
            picked,
            not_ad,
            theirs,
            their_nfo,
            replaced.clone(),
            outside.path().join("elsewhere.nfo"),
            outside.path().join("poster.jpg"),
            media,
        ];
        kept.push(film.join("Harbour Lights (2001).nfo"));
        for p in &kept {
            assert!(p.exists(), "{} was removed", p.display());
        }
        assert_eq!(fs::read_to_string(&user_nfo).unwrap(), "<movie><title>Mine</title></movie>");
        assert_eq!((res.removed, res.restored, res.companions), (4, 1, 1), "{res:?}");
        assert!(res.skipped >= 1);
        assert!(res.cached >= 1 && !copy.exists());
        assert!(out.removed.contains(&poster));
        // Everything dealt with leaves the record, including the file that's gone.
        assert!(out.forget_records.contains(&r.join("gone/poster.jpg")));
        assert!(out.forget_records.contains(&replaced));
    }

    #[test]
    fn a_library_that_is_away_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let empty = d.path().join("empty");
        fs::create_dir(&empty).unwrap();
        let gone = d.path().join("gone");
        let inp = FilesIn {
            roots: vec![empty, gone.clone()],
            tracked: vec![Saved { path: gone.join("poster.jpg"), written_at: 1, size: 1 }],
            small_copies: None,
        };
        let mut res = ForgetResult::default();
        let out = forget_files(&inp, &mut res);
        assert!(out.forget_records.is_empty() && out.removed.is_empty());
        assert!(res.problems.iter().any(|p| p.contains("can't be reached")));
        for i in 0..80 {
            res.problem(format!("p{i}"));
        }
        assert_eq!(res.problems.len(), 50);
    }

    #[test]
    fn details_keep_what_a_person_owns() {
        let mut prev = TitleMeta::default();
        prev.locks.insert("overview".into());
        prev.sources.insert("title".into(), SOURCE_YOU.into());
        prev.sources.insert("genres".into(), "tmdb".into());
        prev.baseline.insert("title".into(), "Old".into());
        prev.baseline.insert("genres".into(), "x".into());
        prev.audio_format = "flac".into();
        let m = clean_meta(&prev);
        assert!(m.locks.contains("overview") && m.sources.contains_key("title") && !m.sources.contains_key("genres"));
        assert!(m.baseline.contains_key("title") && !m.baseline.contains_key("genres"));
        assert_eq!(m.audio_format, "flac");
        let mut was = BTreeMap::new();
        for (k, v) in [("title", "Typed"), ("overview", "Mine"), ("genres", "Drama"), ("sortTitle", "x")] {
            was.insert(k.to_owned(), v.to_owned());
        }
        let mut clean = BTreeMap::new();
        clean.insert("title".to_owned(), "From file".to_owned());
        let mut res = ForgetResult::default();
        keep_personal(&was, &prev, &mut clean, &|t| t.to_lowercase(), &mut res);
        assert_eq!(clean["title"], "Typed");
        assert_eq!(clean["overview"], "Mine");
        assert!(!clean.contains_key("genres"));
        assert_eq!(clean["sortTitle"], "typed");
        assert_eq!(res.locked_kept, 2);
    }

    #[test]
    fn only_looked_up_libraries_have_details_to_forget() {
        for k in [LibraryKind::Movies, LibraryKind::Discs, LibraryKind::Shows, LibraryKind::Anime, LibraryKind::Videos]
        {
            assert!(forgets_details(k));
        }
        for k in
            [LibraryKind::Music, LibraryKind::Books, LibraryKind::Photos, LibraryKind::Games, LibraryKind::Audiobooks]
        {
            assert!(!forgets_details(k));
        }
    }
}
