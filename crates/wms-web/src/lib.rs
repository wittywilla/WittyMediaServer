// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The built web app. Its files are part of the program, so they take no memory until they're read, and the pages
//! always match the server they came with.

/// A file of the web app.
#[derive(Debug)]
pub struct File {
    /// Its path, such as `assets/index-4f2a.js`.
    pub name: &'static str,
    /// Whether `bytes` are compressed. Only the compressed copy is kept.
    pub gzip: bool,
    /// Changes with the file. It's an `ETag`, quotes included.
    pub tag: &'static str,
    /// What's in it.
    pub bytes: &'static [u8],
}

/// Every file, by name. Empty when the server was built without the web app.
pub static FILES: &[File] = include!(concat!(env!("OUT_DIR"), "/files.rs"));

/// The file with this name.
pub fn file(name: &str) -> Option<&'static File> {
    FILES.iter().find(|f| f.name == name)
}
