// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Kinds of library a module scans (LIB-001): the server still walks the folders and keeps the items, the module says
//! what the files are. Nothing here knows how a module is reached; the server's module host implements the trait.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

/// The module that scans a kind of library.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleInfo {
    /// Its id.
    pub id: String,
    /// What to call it to the owner.
    pub name: String,
    /// Installed and turned on. A module that isn't can't be asked, and the library's items are kept as they are.
    pub on: bool,
    /// The manifest's `scan.batch`: files are sent a folder at a time (one call for each folder, at most
    /// [`MAX_FOLDER_BATCH`] files), in place of one call for each file.
    pub batch: bool,
    /// The manifest's `scan.hashes`: the hashes sent with each file.
    pub hashes: Vec<super::hashes::HashKind>,
}

/// A module that wants to be offered files of a kind of library the server scans itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Claimer {
    /// The module, which is on.
    pub module: ModuleInfo,
    /// The name endings its manifest lists, in lower case and without the dot. No other file is offered.
    pub endings: Vec<String>,
}

/// The most files of one folder in one call, when the module takes folders.
pub const MAX_FOLDER_BATCH: usize = 512;

/// A file a walk found, for a module to say what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleFile {
    /// Where.
    pub path: PathBuf,
    /// Its size.
    pub size: u64,
    /// Its time, Unix seconds.
    pub mtime: i64,
    /// Its hashes, the ones the module's manifest asks for (none when it asks for none, or the file can't be read).
    pub hashes: Option<super::hashes::Hashes>,
}

/// Pictures that sit beside an item's first file, each the name of a sibling (a name only), found as members are:
/// the exact name, else the one file whose name differs only in ASCII case. A name that finds none or two, or a file
/// that isn't a PNG, JPEG or WebP picture of at most 2 MB, is skipped without a word.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleArtwork {
    /// The poster.
    pub poster: Option<String>,
    /// The backdrop.
    pub backdrop: Option<String>,
    /// The logo.
    pub logo: Option<String>,
    /// The thumbnail.
    pub thumbnail: Option<String>,
}

/// An item a module says is in the library.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleItem {
    /// The kind it is, as the module gave it, or the library's when it gave none (a game's kind).
    pub kind: String,
    /// The module's own word for what it is, when it gave one beside the kind.
    pub module_kind: Option<String>,
    /// Its title.
    pub title: String,
    /// The title for sorting; empty to derive it.
    pub sort_title: String,
    /// Its year.
    pub year: Option<i32>,
    /// Its files, the first is the item's own. At most 64, each inside the library.
    pub files: Vec<PathBuf>,
    /// The first file's size.
    pub size: u64,
    /// The first file's time, Unix seconds.
    pub mtime: i64,
    /// The container.
    pub container: String,
    /// The module's own facts (a console).
    pub facets: BTreeMap<String, String>,
    /// Files that belong to the first, as a cue sheet belongs to its BIN or a picture to its clip, by the names the
    /// module wrote: in the first's folder, at most 63. With several `files`, a name with its folder belongs to the one
    /// in that folder. The server finds each (the exact name, else the one file whose
    /// name differs only in ASCII case; none or two leaves it out), makes them the item's files after the first, in
    /// this order, with their real names, and never scans one as an item of its own while this claim stands.
    pub members: Vec<String>,
    /// The first file of the item this one is another version of, when it is.
    pub version_of: Option<PathBuf>,
    /// What tells this version from the main one ("4K"). At most 80 characters.
    pub version_label: String,
    /// Pictures beside the first file, which the server takes in as the item's own.
    pub artwork: ModuleArtwork,
    /// The module's word for the group that made these files one item. A scan of part of a library finds the rest of
    /// the group by it.
    pub group: Option<String>,
}

/// A boxed future, so the trait can be held as a trait object.
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// What a scan hears while a module says what its files are.
pub trait ScanNotes: Send + Sync {
    /// The module answered about a file, or its time for that was up: the scan is moving, however long the batch takes.
    fn answered(&self);
    /// The module couldn't say what this file is, and why. The scan goes on; what the library has of the file is kept
    /// as it is.
    fn left(&self, file: &std::path::Path, why: &str);
}

/// How a scan reaches the modules that scan kinds of library. The server's module host answers it; tests stand in.
pub trait ScanModules: Send + Sync {
    /// The module whose manifest says it scans this kind of library, if an installed one does.
    fn scan_module<'a>(&'a self, kind: &'a str) -> Boxed<'a, Result<Option<ModuleInfo>, String>>;
    /// The modules to offer files of a kind of library the server scans itself, in the order to ask them.
    fn claimers<'a>(&'a self, _kind: &'a str) -> Boxed<'a, Result<Vec<Claimer>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }
    /// Says what a batch of files are. `folder` is where they are, relative to the library's folder, empty for the
    /// folder itself; with a module that takes folders every batch is one folder's files, at most
    /// [`MAX_FOLDER_BATCH`], and one call is one call to the module. With `done`, no files: the last call, which
    /// answers every item found. An error ends the scan, with the library's items kept; trouble with one file is told to
    /// `heard` instead.
    fn identify<'a>(
        &'a self,
        module: &'a str,
        library: i64,
        folder: &'a str,
        files: Vec<ModuleFile>,
        done: bool,
        heard: &'a dyn ScanNotes,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>>;
    /// A scan of a library ended, however it did: what was kept for it can go.
    fn ended(&self, _library: i64) {}
}

/// The kinds of library the server's own walks know what to make of.
pub fn own_scan(kind: &str) -> bool {
    matches!(
        kind,
        "movies"
            | "discs"
            | "shows"
            | "anime"
            | "videos"
            | "commercials"
            | "music"
            | "audiobooks"
            | "podcasts"
            | "books"
            | "photos"
            | "shorts"
            | "channels"
            | "musicvideos"
            | "radio"
    )
}

/// The most files one item holds.
pub const MAX_ITEM_FILES: usize = 64;

/// What lies in a folder, for finding a claim's members: the plain files' names.
pub fn plain_files(dir: &std::path::Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    rd.flatten()
        .take(20_000)
        // file_type() does not follow a link, so a link (which may lead out of the library) is not a file here.
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect()
}

/// The files a claim's member names stand for, by their real names, beside `first`: the exact name, else the one file
/// whose name differs only in ASCII case. A name that is empty, `.`, `..`, has a back slash, or is in another folder
/// than the claimed file's (`rel_dir`, the folder as `/`-separated parts under the library's folder), is left out; so
/// is one that matches none or two, the claimed file itself, and a repeat. At most 63.
pub fn resolve_members(first: &std::path::Path, rel_dir: &str, names: &[String], listing: &[String]) -> Vec<PathBuf> {
    let Some(dir) = first.parent() else { return Vec::new() };
    let mut out: Vec<PathBuf> = Vec::new();
    let own = first.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    for name in names {
        if out.len() + 1 >= MAX_ITEM_FILES {
            break;
        }
        let (folder, file) = name.rsplit_once('/').unwrap_or((rel_dir, name.as_str()));
        if file.is_empty() || file == "." || file == ".." || name.contains('\\') || folder.trim_matches('/') != rel_dir
        {
            continue;
        }
        let real = if listing.iter().any(|n| n == file) {
            Some(file)
        } else {
            let mut like = listing.iter().filter(|n| n.eq_ignore_ascii_case(file));
            match (like.next(), like.next()) {
                (Some(one), None) => Some(one.as_str()),
                _ => None,
            }
        };
        let Some(real) = real.filter(|r| *r != own) else { continue };
        let path = dir.join(real);
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// Resolves every claim's members, each after the first file of its folder, and drops an item that is a member of another's claim: its file is the claim's, not
/// an item of its own while the claim stands. Of two that claim each other, the earlier stands.
pub fn apply_claims(mut items: Vec<ModuleItem>, roots: &[PathBuf]) -> Vec<ModuleItem> {
    let mut listings: std::collections::HashMap<PathBuf, Vec<String>> = std::collections::HashMap::new();
    for it in &mut items {
        if it.members.is_empty() {
            continue;
        }
        let own = std::mem::take(&mut it.files);
        let mut looked: Vec<&std::path::Path> = Vec::new();
        for file in &own {
            if !it.files.contains(file) {
                it.files.push(file.clone());
            }
            let rel = roots.iter().find_map(|r| file.parent().and_then(|p| p.strip_prefix(r).ok()));
            let (Some(rel), Some(dir)) = (rel, file.parent()) else { continue };
            if looked.contains(&dir) {
                continue;
            }
            looked.push(dir);
            let rel_dir =
                rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/");
            let listing = listings.entry(dir.to_path_buf()).or_insert_with(|| plain_files(dir));
            for found in resolve_members(file, &rel_dir, &it.members, listing) {
                // Another of the item's own files keeps its place.
                if !it.files.contains(&found) && !own.contains(&found) {
                    it.files.push(found);
                }
            }
        }
        it.files.truncate(MAX_ITEM_FILES);
    }
    // Who claims each file: the index of each item that lists it after its own.
    let mut claimants: std::collections::HashMap<&PathBuf, Vec<usize>> = std::collections::HashMap::new();
    for (j, it) in items.iter().enumerate() {
        for f in it.files.iter().skip(1) {
            claimants.entry(f).or_default().push(j);
        }
    }
    let drop: Vec<bool> = items
        .iter()
        .enumerate()
        .map(|(i, it)| {
            let Some(first) = it.files.first() else { return false };
            claimants.get(first).is_some_and(|js| {
                js.iter().any(|&j| {
                    j != i && !(j > i && items[i].files.iter().skip(1).any(|f| Some(f) == items[j].files.first()))
                })
            })
        })
        .collect();
    items.into_iter().zip(drop).filter_map(|(it, d)| (!d).then_some(it)).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::path::Path;

    use super::*;

    fn names(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn members_are_found_by_the_exact_name_else_the_one_name_that_differs_in_case() {
        let listing = names(&["Disc.bin", "DISC.cue", "Same.wav", "SAME.wav", "same.WAV", "track.wav", "TRACK.wav2"]);
        let first = Path::new("/lib/games/Disc.bin");
        let asked = names(&[
            "disc.cue",    // the one file that differs only in case: the real name is kept
            "Same.wav",    // exact, though others differ in case
            "SAME.WAV",    // matches two (SAME.wav and same.WAV... and Same.wav): left out
            "Track.wav",   // one: track.wav
            "nothing.wav", // none: left out
            "Disc.bin",    // the claimed file itself: left out
            "Same.wav",    // a repeat: left out
            "other/x.wav", // another folder: left out
            "../x.wav",    // out of the folder: left out
            "a\\b.wav",    // a back slash: left out
            "..",
            ".",
            "",
        ]);
        let got = resolve_members(first, "games", &asked, &listing);
        let got: Vec<String> = got.iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(got, vec!["DISC.cue", "Same.wav", "track.wav"]);
        // A folder part is the claimed file's own folder, relative to the library's folder.
        let same = resolve_members(first, "games", &names(&["games/disc.cue"]), &listing);
        assert_eq!(same.len(), 1);
        assert!(resolve_members(first, "games", &names(&["other/disc.cue"]), &listing).is_empty());
    }

    #[test]
    fn a_member_is_no_item_of_its_own_wherever_it_comes_in_the_list_and_of_two_claims_on_each_other_the_earlier_stands()
    {
        let dir = tempfile::tempdir().unwrap();
        for n in ["a.bin", "a.cue", "x.bin", "y.bin"] {
            std::fs::write(dir.path().join(n), b"1").unwrap();
        }
        let item = |name: &str, members: &[&str]| ModuleItem {
            kind: "disc".into(),
            files: vec![dir.path().join(name)],
            members: names(members),
            ..ModuleItem::default()
        };
        let roots = vec![dir.path().to_path_buf()];
        // The member comes before the claim in the list.
        let out = apply_claims(vec![item("a.cue", &[]), item("a.bin", &["A.CUE"])], &roots);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].files.len(), 2);
        assert_eq!(out[0].files[1].file_name().unwrap(), "a.cue", "the real name");
        // Two that claim each other: the earlier stands.
        let out = apply_claims(vec![item("x.bin", &["y.bin"]), item("y.bin", &["x.bin"])], &roots);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].files[0].file_name().unwrap(), "x.bin");
    }

    #[test]
    fn an_item_of_several_files_keeps_them_all_with_the_members_of_each_folder() {
        let dir = tempfile::tempdir().unwrap();
        for n in ["one/a.bin", "one/a.cue", "two/b.bin", "two/b.cue"] {
            std::fs::create_dir_all(dir.path().join(n).parent().unwrap()).unwrap();
            std::fs::write(dir.path().join(n), b"1").unwrap();
        }
        let grouped = ModuleItem {
            kind: "disc".into(),
            files: ["one/a.bin", "two/b.bin"].iter().map(|n| dir.path().join(n)).collect(),
            members: names(&["one/A.cue", "two/b.cue"]),
            ..ModuleItem::default()
        };
        let sheet = ModuleItem { files: vec![dir.path().join("two/b.cue")], ..ModuleItem::default() };
        let out = apply_claims(vec![sheet, grouped], &[dir.path().to_path_buf()]);
        assert_eq!(out.len(), 1, "the sheet is part of the group's item");
        let files: Vec<_> = out[0].files.iter().map(|f| f.strip_prefix(dir.path()).unwrap().to_owned()).collect();
        assert_eq!(files, ["one/a.bin", "one/a.cue", "two/b.bin", "two/b.cue"].map(PathBuf::from));
    }

    #[test]
    fn a_claim_holds_at_most_64_files() {
        let listing: Vec<String> = (0..100).map(|n| format!("t{n:03}.wav")).collect();
        let asked = listing.clone();
        let got = resolve_members(Path::new("/lib/a.bin"), "", &asked, &listing);
        assert_eq!(got.len(), 63, "the claimed file and 63 more");
        assert_eq!(got[0].file_name().unwrap(), "t000.wav");
    }
}
