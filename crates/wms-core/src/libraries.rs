// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::path::Path;

use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Core, Error, Viewer, clean_name, events::Change, now};

/// What a library holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryKind {
    /// Films.
    Movies,
    /// Series, in seasons and episodes.
    Shows,
    /// Artists, albums and tracks.
    Music,
    /// Videos of one's own.
    Videos,
}

impl LibraryKind {
    const ALL: [LibraryKind; 4] = [LibraryKind::Movies, LibraryKind::Shows, LibraryKind::Music, LibraryKind::Videos];

    fn word(self) -> &'static str {
        match self {
            LibraryKind::Movies => "movies",
            LibraryKind::Shows => "shows",
            LibraryKind::Music => "music",
            LibraryKind::Videos => "videos",
        }
    }
}

/// A library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    /// Its number.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// What it holds.
    pub kind: LibraryKind,
    /// Its folders. Empty for anyone but an administrator.
    pub folders: Vec<String>,
    /// When it was added.
    pub created_at: i64,
}

/// A library as someone typed it.
#[derive(Debug, Clone)]
pub struct LibraryDraft {
    /// Its name.
    pub name: String,
    /// What it holds.
    pub kind: LibraryKind,
    /// Its folders.
    pub folders: Vec<String>,
}

impl LibraryDraft {
    /// Looks at the disk, so it runs where waiting is allowed.
    fn check(self) -> Result<LibraryDraft, Error> {
        let name = clean_name(&self.name, "/name")?;
        for (i, folder) in self.folders.iter().enumerate() {
            let wrong = |message: &str| Err(Error::invalid(format!("/folders/{i}"), message));
            let path = Path::new(folder);
            // Opening a share signs in there with the server's own account, so a web page can't ask for that.
            if cfg!(windows) && (folder.starts_with(r"\\") || folder.starts_with("//")) {
                return wrong("Use a mapped drive: a network share's address can't be used here.");
            }
            if !path.is_absolute() {
                return wrong("Give the folder's full path.");
            }
            if !path.is_dir() {
                return wrong("There's no folder there, or the server can't open it.");
            }
            if self.folders[..i].iter().any(|other| Path::new(other) == path) {
                return wrong("This folder is in the list twice.");
            }
        }
        Ok(LibraryDraft { name, ..self })
    }
}

fn read(row: &Row<'_>) -> wms_db::rusqlite::Result<Library> {
    let word: String = row.get(2)?;
    let kind = LibraryKind::ALL.into_iter().find(|k| k.word() == word).unwrap_or(LibraryKind::Videos);
    Ok(Library { id: row.get(0)?, name: row.get(1)?, kind, folders: Vec::new(), created_at: row.get(3)? })
}

fn set_folders(c: &Connection, library: i64, folders: &[String]) -> Result<(), Error> {
    c.execute("DELETE FROM library_folders WHERE library_id = ?1", [library])?;
    let mut insert =
        c.prepare_cached("INSERT INTO library_folders (library_id, position, path) VALUES (?1, ?2, ?3)")?;
    for (position, folder) in folders.iter().enumerate() {
        insert.execute(params![library, position as i64, folder])?;
    }
    Ok(())
}

/// Adds the folders, for an administrator. Nobody else is told where files are.
fn for_viewer(c: &Connection, mut library: Library, admin: bool) -> Result<Library, Error> {
    if admin {
        let mut query = c.prepare_cached("SELECT path FROM library_folders WHERE library_id = ?1 ORDER BY position")?;
        library.folders = query.query_map([library.id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    }
    Ok(library)
}

impl Core {
    /// The libraries this person may open, by name.
    pub async fn libraries(&self, viewer: &Viewer) -> Result<Vec<Library>, Error> {
        let (admin, limits) = (viewer.is_admin(), viewer.limits.clone());
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT id, name, kind, created_at FROM libraries ORDER BY name COLLATE NOCASE, id";
            let libraries: Vec<Library> = c.prepare_cached(sql)?.query_map([], read)?.collect::<Result<_, _>>()?;
            let libraries = libraries.into_iter().filter(|l| limits.allows_library(l.id));
            libraries.map(|l| for_viewer(c, l, admin)).collect()
        });
        read.await
    }

    /// One library, if this person may open it.
    pub async fn library(&self, viewer: &Viewer, id: i64) -> Result<Library, Error> {
        let all = self.libraries(viewer).await?;
        all.into_iter().find(|l| l.id == id).ok_or(Error::NotFound)
    }

    /// Adds a library.
    pub async fn create_library(&self, draft: LibraryDraft) -> Result<Library, Error> {
        let write = self.inner.db.write(move |tx| {
            let draft = draft.check()?;
            let created_at = now();
            let sql = "INSERT INTO libraries (name, kind, created_at) VALUES (?1, ?2, ?3)";
            tx.execute(sql, params![draft.name, draft.kind.word(), created_at])?;
            let id = tx.last_insert_rowid();
            set_folders(tx, id, &draft.folders)?;
            Ok::<_, Error>(Library { id, name: draft.name, kind: draft.kind, folders: draft.folders, created_at })
        });
        let library = write.await?;
        self.tell(Change::Libraries(library.id));
        Ok(library)
    }

    /// Changes a library's name and folders.
    pub async fn update_library(&self, id: i64, draft: LibraryDraft) -> Result<Library, Error> {
        let write = self.inner.db.write(move |tx| {
            let sql = "SELECT id, name, kind, created_at FROM libraries WHERE id = ?1";
            let library = tx.query_row(sql, [id], read).optional()?.ok_or(Error::NotFound)?;
            let draft = draft.check()?;
            if draft.kind != library.kind {
                return Err(Error::invalid("/kind", "A library's kind can't change. Add another library instead."));
            }
            tx.execute("UPDATE libraries SET name = ?1 WHERE id = ?2", params![draft.name, id])?;
            set_folders(tx, id, &draft.folders)?;
            Ok(Library { name: draft.name, folders: draft.folders, ..library })
        });
        let library = write.await?;
        self.tell(Change::Libraries(library.id));
        Ok(library)
    }

    /// Takes a library off the server. Its files stay.
    pub async fn delete_library(&self, id: i64) -> Result<(), Error> {
        let write = self.inner.db.write(move |tx| match tx.execute("DELETE FROM libraries WHERE id = ?1", [id])? {
            0 => Err(Error::NotFound),
            _ => Ok(()),
        });
        write.await?;
        self.tell(Change::Libraries(id));
        Ok(())
    }
}
