// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::path::Path;

use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Core, Error, Limits, Viewer, clean_name, events::Change, now};

/// What a library holds. What each kind scans is the library's own (wms-scan); a kind that a
/// module looks after still needs its word, so the module's library can be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryKind {
    /// Films.
    Movies,
    /// DVDs and Blu-rays, as discs or disc images.
    Discs,
    /// Series, in seasons and episodes.
    Shows,
    /// Animated series and films. It may share folders with shows and films.
    Anime,
    /// Videos of one's own. Small files are kept.
    Videos,
    /// Adverts and trailers. Small files are kept.
    Commercials,
    /// Artists, albums and tracks.
    Music,
    /// Books read aloud.
    Audiobooks,
    /// Podcasts. They may come from feeds, with no folder.
    Podcasts,
    /// Books and comics. A module reads them.
    Books,
    /// Photos. A module shows them.
    Photos,
    /// Short vertical videos.
    Shorts,
    /// Videos by their makers, by channel.
    Channels,
    /// Music videos.
    MusicVideos,
    /// Radio stations. Nothing is walked on disk.
    Radio,
    /// Games. A module plays them; nothing is walked on disk.
    Games,
}

impl LibraryKind {
    /// Every kind.
    pub const ALL: [LibraryKind; 16] = [
        LibraryKind::Movies,
        LibraryKind::Discs,
        LibraryKind::Shows,
        LibraryKind::Anime,
        LibraryKind::Videos,
        LibraryKind::Commercials,
        LibraryKind::Music,
        LibraryKind::Audiobooks,
        LibraryKind::Podcasts,
        LibraryKind::Books,
        LibraryKind::Photos,
        LibraryKind::Shorts,
        LibraryKind::Channels,
        LibraryKind::MusicVideos,
        LibraryKind::Radio,
        LibraryKind::Games,
    ];

    /// The word the database and the contract use.
    pub fn word(self) -> &'static str {
        match self {
            LibraryKind::Movies => "movies",
            LibraryKind::Discs => "discs",
            LibraryKind::Shows => "shows",
            LibraryKind::Anime => "anime",
            LibraryKind::Videos => "videos",
            LibraryKind::Commercials => "commercials",
            LibraryKind::Music => "music",
            LibraryKind::Audiobooks => "audiobooks",
            LibraryKind::Podcasts => "podcasts",
            LibraryKind::Books => "books",
            LibraryKind::Photos => "photos",
            LibraryKind::Shorts => "shorts",
            LibraryKind::Channels => "channels",
            LibraryKind::MusicVideos => "musicvideos",
            LibraryKind::Radio => "radio",
            LibraryKind::Games => "games",
        }
    }

    /// Whether such a library can do without a folder: what it holds may come from feeds, stations or other libraries.
    pub fn needs_no_folder(self) -> bool {
        matches!(self, LibraryKind::Anime | LibraryKind::Podcasts | LibraryKind::Radio)
    }

    /// The kind a word names.
    pub fn from_word(word: &str) -> Option<LibraryKind> {
        LibraryKind::ALL.into_iter().find(|k| k.word() == word)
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

/// What happens to a folder of a kind there is a library of already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LibraryGrouping {
    /// It joins that library, the oldest when there are several.
    #[default]
    Combine,
    /// It becomes a library of its own.
    Separate,
}

impl LibraryGrouping {
    /// Reads the word the setting holds. Anything else is the usual choice.
    pub(crate) fn of(word: Option<&str>) -> LibraryGrouping {
        match word {
            Some("combine") => LibraryGrouping::Combine,
            _ => LibraryGrouping::Separate,
        }
    }
}

/// Folders of one kind to add, wherever they belong.
#[derive(Debug, Clone)]
pub struct FoldersDraft {
    /// What they hold.
    pub kind: LibraryKind,
    /// The folders.
    pub folders: Vec<String>,
    /// What a new library is called.
    pub name: Option<String>,
    /// What to do this time. The setting says when it is `None`.
    pub grouping: Option<LibraryGrouping>,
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
    /// Looks at the disk, so it runs where waiting is allowed. `bare` says it may have no folder whatever its kind.
    pub(crate) fn check(self, bare: bool) -> Result<LibraryDraft, Error> {
        let name = clean_name(&self.name, "/name")?;
        if self.folders.is_empty() && !bare && !self.kind.needs_no_folder() {
            return Err(Error::invalid("/folders", "Give the full path of at least one folder."));
        }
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

/// Keeps a new library that has been checked.
pub(crate) fn insert(tx: &Connection, draft: LibraryDraft) -> Result<Library, Error> {
    let created_at = now();
    let sql = "INSERT INTO libraries (name, kind, created_at) VALUES (?1, ?2, ?3)";
    tx.execute(sql, params![draft.name, draft.kind.word(), created_at])?;
    let id = tx.last_insert_rowid();
    set_folders(tx, id, &draft.folders)?;
    Ok(Library { id, name: draft.name, kind: draft.kind, folders: draft.folders, created_at })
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
        self.list_libraries(viewer.is_admin(), Some(viewer.limits.clone())).await
    }

    /// Every library, with its folders, for the server's own work (scans, watching folders), which no person asks
    /// for. Never answer a person with it: what a person asks goes through [`Core::libraries`] and their limits.
    pub async fn libraries_for_server(&self) -> Result<Vec<Library>, Error> {
        self.list_libraries(true, None).await
    }

    /// One library, with its folders, for the server's own work. See [`Core::libraries_for_server`].
    pub async fn library_for_server(&self, id: i64) -> Result<Library, Error> {
        let all = self.libraries_for_server().await?;
        all.into_iter().find(|l| l.id == id).ok_or(Error::NotFound)
    }

    async fn list_libraries(&self, admin: bool, limits: Option<Limits>) -> Result<Vec<Library>, Error> {
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT id, name, kind, created_at FROM libraries ORDER BY name COLLATE NOCASE, id";
            let libraries: Vec<Library> = c.prepare_cached(sql)?.query_map([], read)?.collect::<Result<_, _>>()?;
            let libraries = libraries.into_iter().filter(|l| limits.as_ref().is_none_or(|m| m.allows_library(l.id)));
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
        self.create(draft, false).await
    }

    /// Adds a library for a module to fill with entries of its own, which may have no folder.
    pub async fn create_module_library(&self, draft: LibraryDraft) -> Result<Library, Error> {
        self.create(draft, true).await
    }

    async fn create(&self, draft: LibraryDraft, bare: bool) -> Result<Library, Error> {
        let library = self.inner.db.write(move |tx| insert(tx, draft.check(bare)?)).await?;
        self.tell(Change::Libraries(library.id));
        Ok(library)
    }

    /// Adds folders of one kind: to the library of that kind there is, or as a library of their own.
    pub async fn add_library_folders(&self, add: FoldersDraft) -> Result<Library, Error> {
        let write = self.inner.db.write(move |tx| {
            let grouping = match add.grouping {
                Some(grouping) => grouping,
                None => LibraryGrouping::of(crate::settings::get(tx, crate::settings::LIBRARY_GROUPING)?.as_deref()),
            };
            let sql = "SELECT id, name, kind, created_at FROM libraries WHERE kind = ?1 ORDER BY id LIMIT 1";
            let joined = match grouping {
                LibraryGrouping::Combine => tx.query_row(sql, [add.kind.word()], read).optional()?,
                LibraryGrouping::Separate => None,
            };
            let Some(library) = joined else {
                let name = add.name.ok_or_else(|| Error::invalid("/name", "Give the new library a name."))?;
                return insert(tx, LibraryDraft { name, kind: add.kind, folders: add.folders }.check(false)?);
            };
            let mut library = for_viewer(tx, library, true)?;
            let new = LibraryDraft { name: library.name.clone(), kind: add.kind, folders: add.folders }.check(false)?;
            let there = |f: &String| library.folders.iter().any(|have| Path::new(have) == Path::new(f));
            if let Some(i) = new.folders.iter().position(there) {
                let message = format!("This folder is in {} already.", library.name);
                return Err(Error::invalid(format!("/folders/{i}"), message));
            }
            library.folders.extend(new.folders);
            set_folders(tx, library.id, &library.folders)?;
            Ok(library)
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
            // One that has no folder, as a module's may, can be changed without getting one.
            let bare = for_viewer(tx, library.clone(), true)?.folders.is_empty();
            let draft = draft.check(bare)?;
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

    /// Tells the apps to ask for a library again: what it holds changed.
    pub fn library_changed(&self, id: i64) {
        self.tell(Change::Libraries(id));
    }

    /// Takes a library off the server. Its files stay.
    pub async fn delete_library(&self, id: i64) -> Result<(), Error> {
        let write = self.inner.db.write(move |tx| {
            let sql = "DELETE FROM libraries WHERE id = ?1 RETURNING kind";
            let kind: Option<String> = tx.query_row(sql, [id], |r| r.get(0)).optional()?;
            let kind = kind.ok_or(Error::NotFound)?;
            tx.execute("DELETE FROM saved_views WHERE library_id = ?1", [id])?;
            Ok::<_, Error>(kind)
        });
        let kind = write.await?;
        self.tell(Change::Libraries(id));
        if let Some(kind) = LibraryKind::from_word(&kind) {
            self.happened(crate::Happened::LibraryRemoved { id, kind });
        }
        Ok(())
    }
}
