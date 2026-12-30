// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reading, keeping and writing a title's `.wittyinfo` (LIB-057): beside the media when the administrator allows it and
//! the library is not read-only, else kept by the server, ready to export. What is found beside the media is read as
//! describing reads it; a copy the server keeps wins over it.

use std::path::{Path, PathBuf};

use witty_format::{Package, WITTYAUDIO, WITTYINFO};
use wms_db::rusqlite::{self, OptionalExtension, params};
use wms_metadata::merge::TitleKind;
use wms_scan::sidecars::wittyinfo::{self, Found};

use crate::describe::run::read_inputs;
use crate::{Error, Library, now};

/// What a `.wittyinfo` is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoTarget {
    /// A film or an episode.
    Item(i64),
    /// A show.
    Show(i64),
    /// One season of a show.
    Season(i64, u32),
    /// An album, by its item: its `album.wittyaudio`.
    Album(i64),
}

impl InfoTarget {
    fn key(self) -> (&'static str, i64, i64) {
        match self {
            InfoTarget::Item(id) => ("item", id, -1),
            InfoTarget::Show(id) => ("show", id, -1),
            InfoTarget::Season(id, n) => ("show", id, i64::from(n)),
            InfoTarget::Album(id) => ("item", id, -1),
        }
    }

    /// The scope a file for it has.
    pub fn scope(self) -> &'static str {
        match self {
            InfoTarget::Item(_) => "item",
            InfoTarget::Show(_) => "show",
            InfoTarget::Season(..) => "season",
            InfoTarget::Album(_) => "album",
        }
    }

    /// The season of a season's file.
    pub fn season(self) -> Option<u32> {
        match self {
            InfoTarget::Season(_, n) => Some(n),
            _ => None,
        }
    }

    /// The item the target is, or is part of.
    pub fn id(self) -> i64 {
        match self {
            InfoTarget::Item(id) | InfoTarget::Show(id) | InfoTarget::Season(id, _) | InfoTarget::Album(id) => id,
        }
    }
}

/// Where a file in use came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoOrigin {
    /// Kept by the server.
    Stored,
    /// Beside the media.
    File,
}

/// A `.wittyinfo` as the server found it.
#[derive(Debug, Clone)]
pub struct LoadedInfo {
    /// What is in use.
    pub archive: Option<Package>,
    /// Where it came from.
    pub origin: Option<InfoOrigin>,
    /// The file beside the media, found or where it would go; none when there is no place for one.
    pub path: Option<PathBuf>,
    /// The file beside the media can't be used, and why.
    pub file_error: Option<String>,
    /// There is a file beside the media, used or not.
    pub file_found: bool,
    /// Someone said to use it although it was made for another cut.
    pub force: bool,
    /// The title's library.
    pub library: i64,
    /// The library is never written to.
    pub read_only: bool,
    /// How long the video is, when known.
    pub runtime_ms: Option<i64>,
    /// The media file, for a film or an episode (a song for an album).
    pub media: Option<PathBuf>,
    /// It is a `.wittyaudio`: a song's or an album's.
    pub audio: bool,
    /// The scope a file for it has: item, season, show, song or album.
    pub scope: &'static str,
}

/// What saving did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InfoSaved {
    /// It was written beside the media; otherwise the server keeps it.
    pub beside: bool,
    /// Why the server keeps it: `readOnlyLibrary` (never written to), `off` (writing beside media is turned off in
    /// Settings) or `folder` (it couldn't be written there).
    pub kept_because: Option<&'static str>,
}

struct Place {
    library: i64,
    read_only: bool,
    roots: Vec<PathBuf>,
    paths: Vec<PathBuf>,
    runtime_ms: Option<i64>,
    media: Option<PathBuf>,
    audio: bool,
    scope: &'static str,
}

/// A song's or an album's place: the file beside the song, or `album.wittyaudio` in the song's folder.
fn place_audio(c: &rusqlite::Connection, t: InfoTarget, kind: &str, library: i64) -> Result<Place, Error> {
    let song = match (t, kind) {
        (InfoTarget::Item(id), "track") => id,
        (InfoTarget::Album(id), "album") => c
            .query_row(
                "SELECT i.id FROM items i JOIN media_files m ON m.item_id = i.id AND m.missing = 0
                 WHERE i.parent_id = ?1 AND i.kind = 'track' ORDER BY i.number, i.id LIMIT 1",
                [id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(-1),
        _ => return Err(Error::invalid("target", "A .wittyaudio is for songs and albums.")),
    };
    let media: Option<PathBuf> = c
        .query_row(
            "SELECT path FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part LIMIT 1",
            [song],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .map(PathBuf::from);
    let paths = match (t, &media) {
        (InfoTarget::Album(_), Some(m)) => vec![wittyinfo::album_path(m)],
        (_, Some(m)) => wittyinfo::item_paths(&m.to_string_lossy(), true, false),
        _ => Vec::new(),
    };
    let lib = crate::describe::lib_ctx(c, library, "")?;
    let runtime_ms: Option<i64> =
        c.query_row("SELECT runtime_ms FROM items WHERE id = ?1", [song], |r| r.get(0)).optional()?.flatten();
    Ok(Place {
        library,
        read_only: lib.read_only,
        roots: lib.roots,
        paths,
        runtime_ms,
        media,
        audio: true,
        scope: if matches!(t, InfoTarget::Album(_)) { "album" } else { "song" },
    })
}

fn place(c: &rusqlite::Connection, t: InfoTarget) -> Result<Place, Error> {
    let row: Option<(String, i64)> = c
        .query_row("SELECT kind, library_id FROM items WHERE id = ?1", [t.id()], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let (kind, library) = row.ok_or(Error::NotFound)?;
    if kind == "track" || kind == "album" {
        return place_audio(c, t, &kind, library);
    }
    if matches!(t, InfoTarget::Album(_)) {
        return Err(Error::invalid("target", "A .wittyaudio is for songs and albums."));
    }
    let inp = read_inputs(c, t.id()).map_err(|e| match e {
        Error::NotFound => Error::NotFound,
        _ => Error::invalid("target", "A .wittyinfo is for movies, episodes, shows and seasons."),
    })?;
    let show = inp.title.state.kind == TitleKind::Show;
    if show != !matches!(t, InfoTarget::Item(_)) {
        return Err(Error::invalid(
            "target",
            "A .wittyinfo is for movies and episodes; a show's or a season's is for the show.",
        ));
    }
    let paths = match t {
        InfoTarget::Item(_) => inp
            .at
            .media
            .as_ref()
            .map(|m| wittyinfo::item_paths(&m.to_string_lossy(), false, inp.at.disc))
            .unwrap_or_default(),
        InfoTarget::Show(_) => {
            inp.at.show_dir.as_deref().map(|d| wittyinfo::show_paths(d, None, None)).unwrap_or_default()
        }
        InfoTarget::Season(_, n) => {
            inp.at.show_dir.as_deref().map(|d| wittyinfo::show_paths(d, Some(n), None)).unwrap_or_default()
        }
        InfoTarget::Album(_) => Vec::new(),
    };
    // A show's or a season's file holds times for every episode, so the longest of them is its length.
    let runtime_ms: Option<i64> = match t {
        InfoTarget::Item(_) => {
            c.query_row("SELECT runtime_ms FROM items WHERE id = ?1", [t.id()], |r| r.get(0)).optional()?.flatten()
        }
        InfoTarget::Show(id) => c
            .query_row(
                "SELECT MAX(e.runtime_ms) FROM items e JOIN items s ON s.id = e.parent_id
                 WHERE s.parent_id = ?1 AND e.kind = 'episode'",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten(),
        InfoTarget::Album(_) => None,
        InfoTarget::Season(id, n) => c
            .query_row(
                "SELECT MAX(e.runtime_ms) FROM items e JOIN items s ON s.id = e.parent_id
                 WHERE s.parent_id = ?1 AND s.number = ?2 AND e.kind = 'episode'",
                params![id, n],
                |r| r.get(0),
            )
            .optional()?
            .flatten(),
    };
    Ok(Place {
        library: inp.title.library_id,
        read_only: inp.lib.read_only,
        roots: inp.lib.roots.clone(),
        paths,
        runtime_ms,
        media: inp.at.media.clone(),
        audio: false,
        scope: t.scope(),
    })
}

/// Says in a file what it is for.
fn place_in(file: &mut Package, scope: &str, season: Option<u32>) -> Result<(), witty_format::Error> {
    file.change(|m| {
        m.insert("scope".into(), scope.into());
        match season {
            Some(n) => m.insert("season".into(), n.into()),
            None => m.shift_remove("season"),
        };
    })
}

fn stored_row(c: &rusqlite::Connection, t: InfoTarget) -> Result<(Vec<u8>, bool), Error> {
    let (target, id, season) = t.key();
    Ok(c.query_row(
        "SELECT body, force FROM wittyinfo WHERE target = ?1 AND target_id = ?2 AND season = ?3",
        params![target, id, season],
        |r| Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, i64>(1)? == 1)),
    )
    .optional()?
    .unwrap_or_default())
}

fn read_file(p: &Path) -> Found {
    let Ok(f) = std::fs::File::open(p) else { return Found::Nothing };
    let Ok(md) = f.metadata() else { return Found::Nothing };
    if !md.is_file() {
        return Found::Nothing;
    }
    match wittyinfo::read_limited(f, md.len(), wittyinfo::MAX_FILE) {
        Ok(b) => Found::File(wittyinfo::parse(&b)),
        Err(e) => Found::File(Err(wittyinfo::InfoError(e.to_string()))),
    }
}

/// Writes a file beside the media in one step, only inside a library and only a `.wittyinfo`.
fn write_beside(path: &Path, body: &[u8], roots: &[PathBuf]) -> std::io::Result<()> {
    if !wittyinfo::is_info_name(&path.to_string_lossy()) && !path.to_string_lossy().ends_with(".bak") {
        return Err(std::io::Error::other("not a .wittyinfo"));
    }
    let Some(dir) = path.parent() else { return Err(std::io::Error::other("no folder")) };
    let inside = std::fs::canonicalize(dir)?;
    if !roots.iter().any(|r| std::fs::canonicalize(r).is_ok_and(|r| inside.starts_with(r))) {
        return Err(std::io::Error::other("not inside a library"));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".{name}.tmp"));
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

impl Library {
    /// What a title's `.wittyinfo` says: the file beside the media, over which the server's own copy wins.
    pub async fn info_load(&self, t: InfoTarget) -> Result<LoadedInfo, Error> {
        let (pl, (body, force)) = self.db.read(move |c| Ok::<_, Error>((place(c, t)?, stored_row(c, t)?))).await?;
        tokio::task::spawn_blocking(move || {
            let mut out = LoadedInfo {
                archive: None,
                origin: None,
                path: pl.paths.first().cloned(),
                file_error: None,
                file_found: false,
                force,
                library: pl.library,
                read_only: pl.read_only,
                runtime_ms: pl.runtime_ms,
                media: pl.media,
                audio: pl.audio,
                scope: pl.scope,
            };
            let stored = (!body.is_empty()).then_some(body.as_slice());
            let loaded = wittyinfo::load(&pl.paths, read_file, stored);
            out.file_found = loaded.file_found;
            out.file_error = loaded.file_error.map(|e| e.0);
            if loaded.path.is_some() {
                out.path = loaded.path;
            }
            // The editable form of whatever is in use: the kept copy over the file.
            let from_file = |p: &Option<PathBuf>| {
                p.as_deref().and_then(|p| match read_file(p) {
                    Found::File(Ok(_)) => std::fs::read(p).ok().and_then(|b| Package::load(&b).ok()),
                    _ => None,
                })
            };
            match loaded.origin {
                Some(wittyinfo::Origin::Stored) => {
                    out.archive = Package::load(&body).ok();
                    out.origin = out.archive.as_ref().map(|_| InfoOrigin::Stored);
                }
                Some(wittyinfo::Origin::File) => {
                    out.archive = from_file(&out.path);
                    out.origin = out.archive.as_ref().map(|_| InfoOrigin::File);
                }
                None => {}
            }
            out
        })
        .await
        .map_err(|_| Error::invalid("info", "The file couldn't be read."))
    }

    /// Checks, stamps and keeps a file for a target: beside the media when `allowed` and the library is not read-only,
    /// else in the server. A broken file that was beside the media is kept as `.bak` first. A disk that says no leaves
    /// the server keeping it, so nothing is lost. The file says which program saved it and never whose account.
    pub async fn info_save(
        &self,
        t: InfoTarget,
        mut file: Package,
        tool_version: &str,
        at: &str,
        allowed: bool,
    ) -> Result<InfoSaved, Error> {
        let pl = self.db.read(move |c| place(c, t)).await?;
        if file.doc.is_audio() != pl.audio {
            return Err(Error::invalid("info", "A .wittyinfo is for video and a .wittyaudio for music."));
        }
        let invalid = |e: witty_format::Error| Error::invalid("info", e.to_string());
        place_in(&mut file, pl.scope, t.season()).map_err(invalid)?;
        file.stamp("", "WittyMediaServer", tool_version, at).map_err(invalid)?;
        let body = file.to_bytes_at(at).map_err(invalid)?;
        let beside = wittyinfo::may_write(allowed, pl.read_only);
        let target_path = pl.paths.first().cloned();
        let mut wrote = false;
        let mut kept_because = match (pl.read_only, allowed) {
            (true, _) => Some("readOnlyLibrary"),
            (false, false) => Some("off"),
            _ => None,
        };
        if beside && let Some(path) = target_path.clone() {
            let (body2, roots) = (body.clone(), pl.roots.clone());
            let loaded = self.info_load(t).await?;
            let result = tokio::task::spawn_blocking(move || {
                let path = loaded.path.clone().unwrap_or(path);
                if loaded.file_found
                    && loaded.file_error.is_some()
                    && let Ok(old) = std::fs::read(&path)
                {
                    let mut bak = path.clone().into_os_string();
                    bak.push(".bak");
                    let _ = write_beside(Path::new(&bak), &old, &roots);
                    let _ = std::fs::remove_file(&path);
                }
                write_beside(&path, &body2, &roots)
            })
            .await
            .unwrap_or_else(|_| Err(std::io::Error::other("cut off")));
            match result {
                Ok(()) => wrote = true,
                Err(error) => {
                    kept_because = Some("folder");
                    tracing::warn!(%error, "couldn't write a .wittyinfo beside the media; kept by the server instead")
                }
            }
        }
        self.keep_info(t, if wrote { Vec::new() } else { body }).await?;
        self.find_by_titles(t, witty_format::info::translated_titles(&file.doc)).await?;
        Ok(InfoSaved { beside: wrote, kept_because })
    }

    async fn keep_info(&self, t: InfoTarget, body: Vec<u8>) -> Result<(), Error> {
        let (target, id, season) = t.key();
        self.db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO wittyinfo (target, target_id, season, body, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (target, target_id, season) DO UPDATE SET body = excluded.body, updated_at = excluded.updated_at",
                    params![target, id, season, body, now()],
                )?;
                tx.execute("DELETE FROM wittyinfo WHERE length(body) = 0 AND force = 0", [])?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Forgets the server's copy; with `file`, also moves the file beside the media out of the way (to `.bak`), when
    /// writing there is `allowed`.
    pub async fn info_forget(&self, t: InfoTarget, file: bool, allowed: bool) -> Result<(), Error> {
        let loaded = self.info_load(t).await?;
        if file && loaded.file_found {
            if !wittyinfo::may_write(allowed, loaded.read_only) {
                return Err(Error::Conflict(
                    "Writing .wittyinfo files beside the media is off, so the file there stays. Turn it on in Settings, or remove the file by hand.".into(),
                ));
            }
            let (path, roots) = (loaded.path.clone(), self.library_roots(loaded.library).await?);
            if let Some(path) = path {
                tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                    let old = std::fs::read(&path)?;
                    let mut bak = path.clone().into_os_string();
                    bak.push(".bak");
                    write_beside(Path::new(&bak), &old, &roots)?;
                    std::fs::remove_file(&path)
                })
                .await
                .unwrap_or_else(|_| Err(std::io::Error::other("cut off")))
                .map_err(|e| Error::invalid("file", format!("The file couldn't be moved: {e}")))?;
            }
        }
        self.keep_info(t, Vec::new()).await?;
        self.set_info_force(t, false).await?;
        // The file beside the media, if it stays, is what the title has now.
        let left = self.info_load(t).await?.archive;
        self.find_by_titles(t, left.map(|a| witty_format::info::translated_titles(&a.doc)).unwrap_or_default()).await
    }

    /// Lets search find a title by the names its file has in other languages.
    async fn find_by_titles(&self, t: InfoTarget, titles: Vec<(String, String)>) -> Result<(), Error> {
        if t.season().is_some() {
            return Ok(());
        }
        self.db.write(move |tx| Ok::<_, Error>(crate::other_titles::save_file(tx, t.id(), &titles)?)).await
    }

    async fn library_roots(&self, library: i64) -> Result<Vec<PathBuf>, Error> {
        self.db
            .read(move |c| {
                let mut st = c.prepare("SELECT path FROM library_folders WHERE library_id = ?1 ORDER BY position")?;
                let rows = st.query_map([library], |r| r.get::<_, String>(0))?;
                Ok::<_, Error>(rows.collect::<Result<Vec<_>, _>>()?.into_iter().map(PathBuf::from).collect())
            })
            .await
    }

    /// A new, empty file for a target: a `.wittyinfo`, or a `.wittyaudio` for a song or an album.
    pub async fn info_blank(&self, t: InfoTarget) -> Result<Package, Error> {
        let pl = self.db.read(move |c| place(c, t)).await?;
        let mut file = Package::new(if pl.audio { &WITTYAUDIO } else { &WITTYINFO });
        place_in(&mut file, pl.scope, t.season()).map_err(|e| Error::invalid("info", e.to_string()))?;
        Ok(file)
    }

    /// The album a song is on, or the album itself, as the target of its `album.wittyaudio`.
    pub async fn album_of(&self, item: i64) -> Result<i64, Error> {
        self.db
            .read(move |c| {
                let row: Option<(String, Option<i64>)> = c
                    .query_row("SELECT kind, parent_id FROM items WHERE id = ?1", [item], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .optional()?;
                match row {
                    Some((kind, _)) if kind == "album" => Ok(item),
                    Some((kind, Some(parent))) if kind == "track" => Ok(parent),
                    _ => Err(Error::NotFound),
                }
            })
            .await
    }

    /// The library an item is in.
    pub async fn library_of(&self, item: i64) -> Result<i64, Error> {
        self.db
            .read(move |c| {
                let id: Option<i64> =
                    c.query_row("SELECT library_id FROM items WHERE id = ?1", [item], |r| r.get(0)).optional()?;
                id.ok_or(Error::NotFound)
            })
            .await
    }

    /// Says whether a target's file is used on a cut it wasn't made for.
    pub async fn set_info_force(&self, t: InfoTarget, force: bool) -> Result<(), Error> {
        let (target, id, season) = t.key();
        self.db
            .write(move |tx| {
                place(tx, t)?;
                tx.execute(
                    "INSERT INTO wittyinfo (target, target_id, season, force, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT (target, target_id, season) DO UPDATE SET force = excluded.force",
                    params![target, id, season, i64::from(force), now()],
                )?;
                tx.execute("DELETE FROM wittyinfo WHERE length(body) = 0 AND force = 0", [])?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Which cut a new file for an item is for: how long the video is, and the fingerprint of the file it was made
    /// from. None while the length isn't known.
    pub async fn info_cut(&self, item: i64) -> Result<Option<serde_json::Value>, Error> {
        let loaded = self.info_load(InfoTarget::Item(item)).await?;
        let Some(ms) = loaded.runtime_ms.filter(|m| *m > 0) else { return Ok(None) };
        let mut print = None;
        if let Some(m) = loaded.media.filter(|m| m.is_file()) {
            print = tokio::task::spawn_blocking(move || wittyinfo::fingerprint_file(&m).ok()).await.ok().flatten();
        }
        Ok(Some(witty_format::edit::cut("main", ms as f64 / 1000.0, print.as_deref())))
    }
}
