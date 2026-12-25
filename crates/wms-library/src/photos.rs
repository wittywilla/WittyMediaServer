// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the photos screens change: deleting a picture's files, and turning it.

use std::path::{Path, PathBuf};

use wms_core::{Change, LibraryKind, Viewer};
use wms_db::rusqlite::{OptionalExtension, params};

use crate::items::Item;
use crate::{Browse, BrowseSort, Error, ItemKind, Library, items, upload::own_folder};

/// The folder a network drive keeps deleted files in. A scan of a photo library leaves it out.
const RECYCLE: &str = "#recycle";

/// The most photos of one year in [`Library::photos_then`].
const OF_A_YEAR: usize = 12;

/// Somebody named in photos.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoPerson {
    /// The name, as most of the photos write it.
    pub name: String,
    /// How many photos they are in, of those the viewer may see.
    pub photos: i64,
    /// The newest of them.
    pub newest: i64,
}

/// The most people listed.
const PEOPLE: i64 = 500;

impl Library {
    /// The people named in the photos the viewer may see, whoever is in the most first.
    pub async fn photo_people(&self, viewer: &Viewer, library: Option<i64>) -> Result<Vec<PhotoPerson>, Error> {
        let viewer = viewer.clone();
        let named = move |c: &wms_db::rusqlite::Connection| -> Result<Vec<PhotoPerson>, Error> {
            use wms_db::rusqlite::{params_from_iter, types::Value};
            let (limits, mut args) = crate::items::limits(&viewer);
            // The bare id goes with the greatest day: SQLite takes it from the same row.
            let sql = format!(
                "SELECT w.name, count(*), i.id, max(coalesce(f.taken_at, '')) FROM {} JOIN photo_people w ON w.item_id = i.id
                   LEFT JOIN photo_facts f ON f.item_id = i.id
                 WHERE i.missing = 0 AND i.hidden = 0 AND ({limits}) AND i.library_id = coalesce(?, i.library_id)
                 GROUP BY w.name ORDER BY count(*) DESC, w.name LIMIT {PEOPLE}",
                crate::items::FROM
            );
            args.push(library.map_or(Value::Null, Value::Integer));
            let mut q = c.prepare(&sql)?;
            let rows = q.query_map(params_from_iter(&args), |r| {
                Ok(PhotoPerson { name: r.get(0)?, photos: r.get(1)?, newest: r.get(2)? })
            })?;
            Ok(rows.collect::<Result<_, _>>()?)
        };
        self.db.read(named).await
    }

    /// The photos the viewer may see that were taken in the week around `today` in past years, the latest year first, each
    /// with how many years ago that is. Of a year with many, the first few.
    pub async fn photos_then(
        &self,
        viewer: &Viewer,
        library: Option<i64>,
        today: jiff::civil::Date,
    ) -> Result<Vec<(Item, i64)>, Error> {
        let days: Vec<jiff::civil::Date> =
            (-3..=3).filter_map(|n| today.checked_add(jiff::Span::new().days(n)).ok()).collect();
        let on = days.iter().map(|d| d.strftime("%m-%d").to_string()).collect();
        // Last week isn't a past year, though New Year may lie between.
        let before = today.checked_sub(jiff::Span::new().days(180)).unwrap_or(today).to_string();
        let query = Browse {
            library,
            kinds: vec![ItemKind::Photo],
            taken: Some((on, before)),
            sort: BrowseSort::Taken,
            limit: 500,
            ..Browse::default()
        };
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let found = crate::browse::browse(c, &viewer, &query)?.items;
                let mut day = c.prepare_cached("SELECT substr(taken_at, 1, 10) FROM photo_facts WHERE item_id = ?1")?;
                let mut out: Vec<(Item, i64)> = Vec::new();
                for item in found {
                    let taken: String = day.query_row([item.id], |r| r.get(0))?;
                    let Ok(taken) = taken.parse::<jiff::civil::Date>() else { continue };
                    let ago = taken.until(today).map_or(0, |s| i64::from(s.get_days()));
                    let years = (ago + 182) / 365;
                    if years > 0 && out.iter().filter(|(_, y)| *y == years).count() < OF_A_YEAR {
                        out.push((item, years));
                    }
                }
                Ok(out)
            })
            .await
    }

    /// Deletes the files of a photo, or of a video in a photo library, and takes it out of the library. An
    /// administrator may delete any; an adult only what lies in their own uploads folder; nobody else anything. The
    /// caller has checked that the server allows deleting files. Nothing is touched unless every file of the title
    /// may go. A library folder's `#recycle` folder takes the files when it is there.
    pub async fn delete_photo(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        if !viewer.account.role.is_adult() {
            return Err(Error::Core(wms_core::Error::NotAllowed("Only adults can delete files.")));
        }
        let item = self.item(viewer, id).await?;
        let library = self.core.library_for_server(item.library_id).await.map_err(|_| Error::NotFound)?;
        if library.kind != LibraryKind::Photos || !matches!(item.kind, ItemKind::Photo | ItemKind::Video) {
            return Err(Error::Conflict("Only photos and videos in a photo library can be deleted.".into()));
        }
        if self.switches(item.library_id).await?.read_only {
            return Err(Error::Conflict("This library is read-only.".into()));
        }
        let files: Vec<String> = self
            .db
            .read(move |c| {
                let mut q = c.prepare("SELECT path FROM media_files WHERE item_id = ?1 ORDER BY part")?;
                let rows = q.query_map([id], |r| r.get(0))?;
                Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
            })
            .await?;
        let roots: Vec<PathBuf> = library.folders.iter().map(PathBuf::from).collect();
        let only_of = (!viewer.is_admin()).then_some(viewer.account.id);
        tokio::task::spawn_blocking(move || remove_files(&roots, &files, only_of))
            .await
            .map_err(|_| Error::Conflict("The files couldn't be deleted.".into()))??;
        let library = item.library_id;
        tracing::info!(target: "library", audit = true, by = viewer.account.id, item = id, library, "a photo's files were deleted");
        self.take_out(id).await?;
        self.core.tell(Change::Items { library });
        Ok(())
    }

    /// Turns a photo by `degrees` clockwise (a multiple of 90) from how it stands, and gives how far it now stands
    /// turned: 0, 90, 180 or 270. Its file is left as it is. For administrators, as editing a title is.
    pub async fn turn_photo(&self, viewer: &Viewer, id: i64, degrees: i64) -> Result<i64, Error> {
        if !viewer.is_admin() {
            return Err(Error::Core(wms_core::Error::NotAllowed("Only an administrator can turn a photo.")));
        }
        if degrees % 90 != 0 {
            return Err(Error::invalid("degrees", "Turn it by a multiple of 90."));
        }
        let item = self.item(viewer, id).await?;
        if item.kind != ItemKind::Photo {
            return Err(Error::Conflict("Only a photo can be turned.".into()));
        }
        let by = degrees.rem_euclid(360);
        let now = crate::now();
        let rotation: i64 = self
            .db
            .write(move |tx| {
                let sql = "UPDATE items SET extra = json_set(extra, '$.rotation',
                             (coalesce(CAST(json_extract(extra, '$.rotation') AS INTEGER), 0) + ?2) % 360),
                           updated_at = ?3 WHERE id = ?1
                           RETURNING CAST(json_extract(extra, '$.rotation') AS INTEGER)";
                tx.query_row(sql, params![id, by, now], |r| r.get(0)).optional()?.ok_or(Error::NotFound)
            })
            .await?;
        self.items_changed(item.library_id, &[id]).await;
        Ok(rotation)
    }

    /// How far a photo the viewer may see stands turned, clockwise. `None` for anything that isn't such a photo.
    pub async fn photo_rotation(&self, viewer: &Viewer, id: i64) -> Result<Option<u32>, Error> {
        let viewer = viewer.clone();
        self.db
            .read(move |c| {
                let item = match items::get(c, &viewer, id) {
                    Ok(item) => item,
                    Err(Error::NotFound) => return Ok(None),
                    Err(error) => return Err(error),
                };
                if item.kind != ItemKind::Photo {
                    return Ok(None);
                }
                let sql = "SELECT CAST(json_extract(extra, '$.rotation') AS INTEGER) FROM items WHERE id = ?1";
                let rotation: Option<i64> = c.query_row(sql, [id], |r| r.get(0))?;
                Ok(Some(rotation.and_then(|r| u32::try_from(r).ok()).unwrap_or(0)))
            })
            .await
    }
}

/// Removes a title's files, having first made sure of every one: each lies inside one of the library's folders, and,
/// for `only_of`, inside that account's own uploads folder.
fn remove_files(roots: &[PathBuf], files: &[String], only_of: Option<i64>) -> Result<(), Error> {
    let not_yours = || Error::Core(wms_core::Error::NotAllowed("You can only delete what you sent yourself."));
    let unreachable = || Error::Conflict("The library's folder can't be reached, so nothing was deleted.".into());
    let outside = || Error::Conflict("A file of this title leads out of the library, so nothing was deleted.".into());
    let own: Vec<PathBuf> =
        only_of.map(|account| roots.iter().filter_map(|r| own_folder(r, account)).collect()).unwrap_or_default();
    let real_own: Vec<PathBuf> = own.iter().filter_map(|f| std::fs::canonicalize(f).ok()).collect();
    if only_of.is_some() && (files.is_empty() || own.is_empty()) {
        return Err(not_yours());
    }
    // Each file that is there, and the library folder it is in.
    let mut doomed: Vec<(PathBuf, PathBuf)> = Vec::new();
    for file in files {
        let path = Path::new(file);
        if !path.is_absolute() || path.components().any(|c| c == std::path::Component::ParentDir) {
            return Err(outside());
        }
        match path.symlink_metadata() {
            Ok(found) if found.is_file() || found.is_symlink() => {}
            Ok(_) => return Err(outside()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                // Gone already. A drive that isn't plugged in looks the same, so the folder has to be there.
                let there = |root: &PathBuf| {
                    path.starts_with(root) && std::fs::read_dir(root).is_ok_and(|mut d| d.next().is_some())
                };
                if !roots.iter().any(there) {
                    return Err(unreachable());
                }
                if only_of.is_some() && !own.iter().any(|f| path.starts_with(f)) {
                    return Err(not_yours());
                }
                continue;
            }
            Err(_) => return Err(unreachable()),
        }
        let real = std::fs::canonicalize(path).map_err(|_| unreachable())?;
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else { return Err(outside()) };
        // The entry itself: of a link, the link is removed and not what it leads to.
        let at = std::fs::canonicalize(parent).map_err(|_| unreachable())?.join(name);
        let root = roots
            .iter()
            .filter_map(|r| std::fs::canonicalize(r).ok())
            .find(|r| real.starts_with(r) && at.starts_with(r))
            .ok_or_else(outside)?;
        if only_of.is_some() && !real_own.iter().any(|f| real.starts_with(f) && at.starts_with(f)) {
            return Err(not_yours());
        }
        doomed.push((at, root));
    }
    for (at, root) in doomed {
        remove(&at, &root).map_err(|error| {
            tracing::error!(path = %at.display(), %error, "a file couldn't be deleted");
            Error::Conflict("A file couldn't be deleted. Check that the server may write to the library.".into())
        })?;
    }
    Ok(())
}

/// Moves a file into the library folder's recycle folder, keeping its place in it, or deletes it where there is none.
fn remove(at: &Path, root: &Path) -> std::io::Result<()> {
    let bin = root.join(RECYCLE);
    let (true, Ok(inside)) = (bin.symlink_metadata().is_ok_and(|m| m.is_dir()), at.strip_prefix(root)) else {
        return std::fs::remove_file(at);
    };
    let mut to = bin.join(inside);
    if let Some(folder) = to.parent() {
        std::fs::create_dir_all(folder)?;
        // A link inside the recycle folder must not lead a file out of the library.
        if !std::fs::canonicalize(folder)?.starts_with(root) {
            return Err(std::io::Error::other("the recycle folder leads out of the library"));
        }
    }
    let name = to.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let mut n = 1;
    while to.symlink_metadata().is_ok() {
        n += 1;
        to.set_file_name(format!("{n} {name}"));
    }
    std::fs::rename(at, to)
}
