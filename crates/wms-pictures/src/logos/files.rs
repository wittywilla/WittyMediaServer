// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The folder the logos' pictures are kept in.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::LogoVariants;
use crate::write_atomic;

/// The three pictures every logo has, named by their variant.
const VARIANTS: [&str; 3] = ["original", "white", "dark"];

/// Where a logo's pictures are. A logo's file name is ours alone (its id and version): nothing from a source is in
/// it. An administrator's own white or dark version is kept apart, under the logo's id alone, so a new download or
/// a redraw never touches it.
#[derive(Clone, Debug)]
pub struct LogoDir {
    dir: PathBuf,
}

impl LogoDir {
    /// The folder, which is made when the first picture is written.
    pub fn new(dir: impl Into<PathBuf>) -> LogoDir {
        LogoDir { dir: dir.into() }
    }

    /// The folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where one picture of a kept logo is.
    pub fn path_for(&self, file: &str, variant: &str) -> PathBuf {
        self.dir.join(format!("{file}-{variant}.png"))
    }

    /// Where an administrator's own version of a logo is.
    pub fn own_path(&self, id: i64, variant: &str) -> PathBuf {
        self.dir.join(format!("own-{id}-{variant}.png"))
    }

    /// A logo's three pictures, saved under `file`.
    pub fn write_variants(&self, file: &str, set: &LogoVariants) -> io::Result<()> {
        for (variant, data) in [("original", &set.original), ("white", &set.white), ("dark", &set.dark)] {
            write_atomic(&self.path_for(file, variant), data)?;
        }
        Ok(())
    }

    /// Takes a logo's three pictures away. Nothing to do for no file.
    pub fn remove_files(&self, file: &str) {
        if file.is_empty() {
            return;
        }
        for v in VARIANTS {
            let _ = fs::remove_file(self.path_for(file, v));
        }
    }

    /// Whether this is a plain file that exists.
    pub fn exists(path: &Path) -> bool {
        fs::metadata(path).is_ok_and(|m| m.is_file())
    }

    /// Reads a kept logo's picture.
    pub fn read(&self, file: &str, variant: &str) -> io::Result<Vec<u8>> {
        fs::read(self.path_for(file, variant))
    }

    /// Keeps an administrator's own version.
    pub fn write_own(&self, id: i64, variant: &str, bytes: &[u8]) -> io::Result<()> {
        write_atomic(&self.own_path(id, variant), bytes)
    }

    /// Goes back to the drawn version. A version that was not there is fine.
    pub fn remove_own(&self, id: i64, variant: &str) -> io::Result<()> {
        match fs::remove_file(self.own_path(id, variant)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}
