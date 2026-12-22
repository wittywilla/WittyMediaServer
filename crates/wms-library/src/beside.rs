// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files a module keeps beside an item (the capability `files.writeBeside`): a save file, a cover it made. A module
//! names the patterns it may write in its manifest; it writes only in the item's own folder, may create files, and may
//! overwrite or delete only the files it wrote. Any other file that is already there is left alone (a conflict).

use std::path::{Path, PathBuf};

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{Error, Library};

/// The most a file written beside an item may hold, 8 MiB.
pub const MAX_BESIDE_BYTES: usize = 8 * 1024 * 1024;

/// What a module may write: `*.ext` for any file with that ending, or one exact name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BesidePatterns(Vec<String>);

impl BesidePatterns {
    /// The patterns of a manifest. Each is `*.ext` (letters and digits after the dot) or a file name; none holds `/`,
    /// `\` or `..`, and `*` and `*.*` are never allowed. At least one.
    pub fn new(patterns: &[String]) -> Result<BesidePatterns, Error> {
        if patterns.is_empty() {
            return Err(Error::invalid("patterns", "A module that writes beside items says which files."));
        }
        for p in patterns {
            let plain = !p.is_empty()
                && !p.contains(['/', '\\', '\0'])
                && !p.contains("..")
                && p.len() <= 255
                && p != "*"
                && p != "*.*";
            let ok = plain
                && match p.strip_prefix("*.") {
                    Some(ext) => !ext.is_empty() && ext.chars().all(|c| c.is_ascii_alphanumeric()),
                    None => !p.contains('*') && !p.starts_with('.') && !p.ends_with(' ') && !p.ends_with('.'),
                };
            if !ok {
                return Err(Error::invalid("patterns", format!("\"{p}\" isn't a pattern a module may write.")));
            }
        }
        Ok(BesidePatterns(patterns.to_vec()))
    }

    /// Whether a name is one the patterns allow. A name with a folder in it never is.
    pub fn allows(&self, name: &str) -> bool {
        if name.is_empty() || name == "." || name == ".." || name.len() > 255 || name.contains(['/', '\\', '\0']) {
            return false;
        }
        self.0.iter().any(|p| match p.strip_prefix("*.") {
            Some(ext) => {
                name.len() > ext.len() + 1
                    && name.as_bytes()[name.len() - ext.len() - 1] == b'.'
                    && name[name.len() - ext.len()..].eq_ignore_ascii_case(ext)
            }
            None => p == name,
        })
    }
}

fn not_allowed(name: &str) -> Error {
    Error::invalid("name", format!("\"{name}\" isn't a file this module may write beside an item."))
}

impl Library {
    /// The folder an item's own file is in, when it is inside the library's folders as the disk has them now.
    async fn item_folder(&self, item: i64) -> Result<PathBuf, Error> {
        let found: Option<(String, Vec<String>)> = self
            .db
            .read(move |c| {
                let path: Option<(String, i64)> = c
                    .query_row(
                        "SELECT m.path, i.library_id FROM media_files m JOIN items i ON i.id = m.item_id
                         WHERE m.item_id = ?1 AND m.part = 0 AND m.missing = 0",
                        [item],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                let Some((path, library)) = path else { return Ok::<_, Error>(None) };
                let mut roots = Vec::new();
                let mut q = c.prepare("SELECT path FROM library_folders WHERE library_id = ?1")?;
                for r in q.query_map([library], |r| r.get::<_, String>(0))? {
                    roots.push(r?);
                }
                Ok(Some((path, roots)))
            })
            .await?;
        let Some((path, roots)) = found else { return Err(Error::NotFound) };
        tokio::task::spawn_blocking(move || {
            let dir = Path::new(&path).parent().map(Path::to_path_buf).ok_or(Error::NotFound)?;
            let real = std::fs::canonicalize(&dir).map_err(|_| Error::NotFound)?;
            let inside = roots.iter().any(|r| std::fs::canonicalize(r).is_ok_and(|r| real.starts_with(r)));
            if inside { Ok(real) } else { Err(Error::NotFound) }
        })
        .await
        .map_err(|_| Error::NotFound)?
    }

    async fn wrote(&self, path: &Path, module: &str) -> Result<bool, Error> {
        let (key, module) = (path.to_string_lossy().into_owned(), module.to_owned());
        self.db
            .read(move |c| {
                Ok::<_, Error>(
                    c.query_row(
                        "SELECT 1 FROM beside_files WHERE path = ?1 AND module = ?2",
                        params![key, module],
                        |_| Ok(()),
                    )
                    .optional()?
                    .is_some(),
                )
            })
            .await
    }

    /// The item made of the file at this path.
    pub async fn item_at(&self, path: String) -> Result<Option<i64>, Error> {
        self.db
            .read(move |c| {
                let sql = "SELECT item_id FROM media_files WHERE path = ?1";
                Ok::<_, Error>(c.query_row(sql, [path], |r| r.get(0)).optional()?)
            })
            .await
    }

    /// Where an item's first file, or its folder, is.
    pub async fn item_path(&self, item: i64) -> Result<Option<String>, Error> {
        self.db
            .read(move |c| {
                let sql = "SELECT path FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part LIMIT 1";
                Ok::<_, Error>(c.query_row(sql, [item], |r| r.get(0)).optional()?)
            })
            .await
    }

    /// Refuses to write beside an item of a library that is read-only.
    async fn may_write_beside(&self, item: i64) -> Result<(), Error> {
        let library = self
            .db
            .read(move |c| {
                let sql = "SELECT library_id FROM items WHERE id = ?1";
                Ok::<_, Error>(c.query_row(sql, [item], |r| r.get::<_, i64>(0)).optional()?)
            })
            .await?
            .ok_or(Error::NotFound)?;
        if self.switches(library).await?.read_only {
            return Err(Error::Conflict("The library is read-only.".into()));
        }
        Ok(())
    }

    /// Writes a file beside an item. A new file is created; a file this module wrote is replaced; any other file that is
    /// already there is a [`Error::Conflict`].
    pub async fn beside_put(
        &self,
        module: &str,
        patterns: &BesidePatterns,
        item: i64,
        name: &str,
        body: Vec<u8>,
    ) -> Result<(), Error> {
        if !patterns.allows(name) {
            return Err(not_allowed(name));
        }
        if body.len() > MAX_BESIDE_BYTES {
            return Err(Error::invalid("body", "A file beside an item may hold at most 8 MiB."));
        }
        self.may_write_beside(item).await?;
        let dir = self.item_folder(item).await?;
        let path = dir.join(name);
        let mine = self.wrote(&path, module).await?;
        let target = path.clone();
        let name = name.to_owned();
        tokio::task::spawn_blocking(move || -> Result<(), Error> {
            let exists = match std::fs::symlink_metadata(&target) {
                Ok(md) => {
                    if !md.is_file() || !mine {
                        return Err(Error::Conflict(format!(
                            "{} is already there and isn't this module's.",
                            target.display()
                        )));
                    }
                    true
                }
                Err(_) => false,
            };
            let part = dir.join(format!(".{}.wms-part", name));
            // A new file of its own: a link left at this name is never written through.
            let _ = std::fs::remove_file(&part);
            let written = std::fs::OpenOptions::new().write(true).create_new(true).open(&part);
            written
                .and_then(|mut f| std::io::Write::write_all(&mut f, &body))
                .map_err(|e| Error::Conflict(format!("The file couldn't be written: {e}")))?;
            let done = if exists {
                std::fs::rename(&part, &target)
            } else {
                // A hard link fails when the name is taken, so a file made since the look is never overwritten.
                let linked = std::fs::hard_link(&part, &target);
                let _ = std::fs::remove_file(&part);
                linked
            };
            done.map_err(|e| {
                let _ = std::fs::remove_file(&part);
                Error::Conflict(format!("The file couldn't be written: {e}"))
            })
        })
        .await
        .map_err(|_| Error::Conflict("The file couldn't be written.".into()))??;
        let (key, module) = (path.to_string_lossy().into_owned(), module.to_owned());
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO beside_files (path, module, item_id, written_at) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (path) DO UPDATE SET module = excluded.module, item_id = excluded.item_id,
                       written_at = excluded.written_at",
                    params![key, module, item, crate::now()],
                )?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Reads a file this module wrote beside an item. Any other is [`Error::NotFound`].
    pub async fn beside_get(
        &self,
        module: &str,
        patterns: &BesidePatterns,
        item: i64,
        name: &str,
    ) -> Result<Vec<u8>, Error> {
        if !patterns.allows(name) {
            return Err(not_allowed(name));
        }
        let path = self.item_folder(item).await?.join(name);
        if !self.wrote(&path, module).await? {
            return Err(Error::NotFound);
        }
        tokio::task::spawn_blocking(move || {
            let md = std::fs::symlink_metadata(&path).map_err(|_| Error::NotFound)?;
            if !md.is_file() {
                return Err(Error::NotFound);
            }
            if md.len() > MAX_BESIDE_BYTES as u64 {
                return Err(Error::invalid("name", "That file holds more than 8 MiB."));
            }
            std::fs::read(&path).map_err(|_| Error::NotFound)
        })
        .await
        .map_err(|_| Error::NotFound)?
    }

    /// Takes away a file this module wrote beside an item. One it didn't write is a [`Error::Conflict`], and one that
    /// isn't there is [`Error::NotFound`].
    pub async fn beside_delete(
        &self,
        module: &str,
        patterns: &BesidePatterns,
        item: i64,
        name: &str,
    ) -> Result<(), Error> {
        if !patterns.allows(name) {
            return Err(not_allowed(name));
        }
        self.may_write_beside(item).await?;
        let path = self.item_folder(item).await?.join(name);
        let mine = self.wrote(&path, module).await?;
        let target = path.clone();
        let gone = tokio::task::spawn_blocking(move || match std::fs::symlink_metadata(&target) {
            Err(_) => Ok(false),
            Ok(md) if md.is_file() && mine => {
                std::fs::remove_file(&target)
                    .map_err(|e| Error::Conflict(format!("The file couldn't be deleted: {e}")))?;
                Ok(true)
            }
            Ok(_) => Err(Error::Conflict(format!("{} isn't this module's to delete.", target.display()))),
        })
        .await
        .map_err(|_| Error::NotFound)??;
        let key = path.to_string_lossy().into_owned();
        self.db
            .write(move |tx| {
                tx.execute("DELETE FROM beside_files WHERE path = ?1", [key])?;
                Ok::<_, Error>(())
            })
            .await?;
        if gone { Ok(()) } else { Err(Error::NotFound) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_patterns_that_name_a_kind_of_file_or_one_file_are_taken() {
        let ok = |p: &[&str]| BesidePatterns::new(&p.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>()).is_ok();
        assert!(ok(&["*.sav", "state.json"]));
        for bad in ["*", "*.*", "../x.sav", "a/b.sav", "a\\b", "*.", "*.s*v", "x*", ".hidden", "", "a..b"] {
            assert!(!ok(&[bad]), "{bad}");
        }
        assert!(!ok(&[]));
    }

    #[test]
    fn a_name_is_allowed_by_its_ending_or_exactly_and_never_with_a_folder() {
        let p = BesidePatterns::new(&["*.sav".to_owned(), "notes.txt".to_owned()]).unwrap_or_else(|_| unreachable!());
        assert!(p.allows("game.sav") && p.allows("GAME.SAV") && p.allows("notes.txt"));
        assert!(
            !p.allows(".sav") && !p.allows("notes.TXT") && !p.allows("a/game.sav") && !p.allows("..") && !p.allows("")
        );
    }
}
