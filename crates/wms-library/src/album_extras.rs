// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What lies beside an album: its booklet, notes to read and scans of its sleeve. They are found from the album's songs
//! the viewer may see, in their folders and in the folders for scans inside those, and never outside the library's own.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, params_from_iter, types::Value};

use crate::music_files::{ExtraKind, blocking, extras_in, inside, open_extra_at, picture_at, roots};
use crate::{Error, Extra, ExtraOpened, Library, PictureData, browse_music, items};

/// The most files listed for an album.
const MOST: usize = 100;
/// The folders inside an album's that hold its scans.
const SCANS: [&str; 9] = ["scans", "scan", "artwork", "art", "covers", "booklet", "extras", "sleeve", "images"];

/// An album's file, opened.
#[derive(Debug)]
pub enum AlbumExtraOpened {
    /// Words to read, or a booklet.
    Read(ExtraOpened),
    /// A scan.
    Picture(PictureData),
}

/// Where an album's files may be.
struct Places {
    songs: Vec<String>,
    /// The picture the album is already shown with.
    cover: BTreeSet<PathBuf>,
    roots: Vec<PathBuf>,
}

fn places(c: &Connection, viewer: &Viewer, album: i64) -> Result<Places, Error> {
    let seen = browse_music::song_seen(viewer);
    let sql = format!(
        "SELECT i.library_id, m.path FROM {} JOIN media_files m ON m.item_id = i.id AND m.missing = 0
         WHERE {} AND i.parent_id = ? AND p.kind = 'album'",
        items::FROM,
        seen.text
    );
    let mut args = seen.args;
    args.push(Value::Integer(album));
    let rows: Vec<(i64, String)> = c
        .prepare(&sql)?
        .query_map(params_from_iter(&args), |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Result<_, _>>()?;
    // An album none of whose songs the viewer may see isn't there.
    let Some((library, _)) = rows.first() else { return Err(Error::NotFound) };
    let roots = roots(c, *library)?;
    let mut q =
        c.prepare_cached("SELECT location FROM item_pictures WHERE item_id = ?1 AND role IN ('cover', 'poster')")?;
    let cover = q.query_map([album], |r| r.get::<_, String>(0).map(PathBuf::from))?.collect::<Result<_, _>>()?;
    Ok(Places { songs: rows.into_iter().map(|(_, path)| path).collect(), cover, roots })
}

impl Places {
    /// The files, by the name each is asked for with: its path from the album's folder.
    fn files(&self) -> BTreeMap<String, (PathBuf, Extra)> {
        let songs = self.songs.iter().filter(|p| !p.contains("://"));
        let local = songs.map(|p| p.split("#track=").next().unwrap_or(p));
        let folders: BTreeSet<PathBuf> =
            local.filter_map(|p| inside(Path::new(p), &self.roots)?.parent().map(Path::to_owned)).collect();
        // Discs in folders of their own share the one above, which has the booklet.
        let shared = folders.iter().next().and_then(|f| f.parent()).map(Path::to_owned);
        let shared = shared.filter(|up| {
            folders.len() > 1
                && folders.iter().all(|f| f.parent() == Some(up))
                && !self.roots.iter().any(|r| std::fs::canonicalize(r).is_ok_and(|r| r == *up))
        });
        let base = shared.clone().or_else(|| folders.iter().next().cloned()).unwrap_or_default();
        let mut looked: Vec<PathBuf> = shared.into_iter().chain(folders).collect();
        for folder in looked.clone() {
            let Ok(inner) = std::fs::read_dir(&folder) else { continue };
            let scans = inner.take(5000).flatten().filter(|e| {
                e.file_type().is_ok_and(|t| t.is_dir())
                    && e.file_name().to_str().is_some_and(|n| SCANS.contains(&n.to_lowercase().as_str()))
            });
            looked.extend(scans.map(|e| e.path()));
        }
        // By where it really is, as the folders are.
        let cover: BTreeSet<_> = self.cover.iter().filter_map(|c| std::fs::canonicalize(c).ok()).collect();
        let mut found = BTreeMap::new();
        for folder in looked {
            for extra in extras_in(&folder, true) {
                let path = folder.join(&extra.name);
                if cover.contains(&path) || found.len() >= MOST {
                    continue;
                }
                let from = path.strip_prefix(&base).ok().and_then(Path::to_str);
                let name = from.map_or_else(|| extra.name.clone(), |n| n.replace('\\', "/"));
                found.entry(name).or_insert((path, extra));
            }
        }
        found
    }
}

impl Library {
    /// The files beside an album. Each name is its path from the album's folder, with `/` between.
    pub async fn album_extras(&self, viewer: &Viewer, album: i64) -> Result<Vec<Extra>, Error> {
        let viewer = viewer.clone();
        let places = self.db.read(move |c| places(c, &viewer, album)).await?;
        blocking(move || Ok(places.files().into_iter().map(|(name, (_, e))| Extra { name, ..e }).collect())).await
    }

    /// One of the files [`Library::album_extras`] lists, by its name. Any other name is not found.
    pub async fn open_album_extra(&self, viewer: &Viewer, album: i64, name: String) -> Result<AlbumExtraOpened, Error> {
        let viewer = viewer.clone();
        let places = self.db.read(move |c| places(c, &viewer, album)).await?;
        blocking(move || {
            // Only a name the folders themselves gave, so nothing asked for can lead anywhere else.
            let (path, extra) = places.files().remove(&name).ok_or(Error::NotFound)?;
            Ok(match extra.kind {
                ExtraKind::Picture => AlbumExtraOpened::Picture(picture_at(&path).ok_or(Error::NotFound)?),
                kind => AlbumExtraOpened::Read(open_extra_at(&path, kind)?),
            })
        })
        .await
    }
}
