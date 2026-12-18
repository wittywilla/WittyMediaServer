// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Kinds of library a module scans (LIB-001): the server still walks the folders and keeps the items, the module says
//! what the files are. Nothing here knows how a module is reached; the server's module host implements the trait.

use std::collections::BTreeMap;
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;

/// The module that scans a kind of library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleInfo {
    /// Its id.
    pub id: String,
    /// What to call it to the owner.
    pub name: String,
    /// Installed and turned on. A module that isn't can't be asked, and the library's items are kept as they are.
    pub on: bool,
}

/// A file a walk found, for a module to say what it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleFile {
    /// Where.
    pub path: PathBuf,
    /// Its size.
    pub size: u64,
    /// Its time, Unix seconds.
    pub mtime: i64,
}

/// An item a module says is in the library.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ModuleItem {
    /// The module's word for what it is (a game's kind).
    pub kind: String,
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
    /// The first file of the item this one is another version of, when it is.
    pub version_of: Option<PathBuf>,
    /// What tells this version from the main one ("4K"). At most 80 characters.
    pub version_label: String,
}

/// A boxed future, so the trait can be held as a trait object.
pub type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// How a scan reaches the modules that scan kinds of library. The server's module host answers it; tests stand in.
pub trait ScanModules: Send + Sync {
    /// The module whose manifest says it scans this kind of library, if one does.
    fn scan_module(&self, kind: &str) -> Option<ModuleInfo>;
    /// Says what a batch of files are. With `done`, no files: the last call, which answers every item found.
    fn identify<'a>(
        &'a self,
        module: &'a str,
        library: i64,
        files: Vec<ModuleFile>,
        done: bool,
    ) -> Boxed<'a, Result<Vec<ModuleItem>, String>>;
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
