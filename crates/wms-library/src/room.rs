// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Making room: what takes the most, what nobody watches, what is here twice and what everyone has finished. What an
//! administrator picks is moved to a holding folder on the same drive, from where it can come back for thirty days.
//! Nothing is ever picked or moved by itself.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Error, Library, now};

/// How long a title is held.
pub const HELD_FOR: i64 = 30 * 24 * 60 * 60;
/// The holding folder's name in a library folder. A scan leaves out what starts with a dot.
const HOLDING: &str = ".witty-holding";
/// A title nobody has watched, and that hasn't come, for this long.
const LONG_AGO: i64 = 365 * 24 * 60 * 60;
const MOST_LISTED: usize = 200;

/// What to list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomView {
    /// What takes the most room.
    Biggest,
    /// Here for over a year, and not watched for over a year.
    Unwatched,
    /// Films here more than once.
    Twice,
    /// What everyone who began it has finished.
    Finished,
    /// What is picked.
    Picked,
}

/// A film, a video or a whole show, and the room it takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomTitle {
    /// The title.
    pub id: i64,
    /// `movie`, `video` or `show`.
    pub kind: String,
    /// What it is called.
    pub title: String,
    /// Its year.
    pub year: Option<i64>,
    /// The bytes of its files.
    pub size: i64,
    /// When someone last watched some of it, in Unix seconds.
    pub last_watched: Option<i64>,
    /// Someone is in the middle of it, or has it on their Watch later.
    pub wanted: bool,
    /// It is picked.
    pub picked: bool,
    /// Its first file's name.
    pub file: String,
    added: i64,
    finished: bool,
}

/// A title in the holding folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldTitle {
    /// Its number.
    pub id: i64,
    /// What it is called.
    pub title: String,
    /// The bytes of its files.
    pub size: i64,
    /// When its files are deleted, in Unix seconds.
    pub goes_at: i64,
}

/// What came of moving the picked titles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Moved {
    /// How many were moved.
    pub titles: usize,
    /// The bytes of them.
    pub size: i64,
    /// Those that stayed, and why, in plain words.
    pub stayed: Vec<(String, String)>,
}

/// The whole of a title: what is in it, and the extras that are filed with it.
const WHOLE: &str =
    "WITH RECURSIVE under (id) AS (SELECT ?1 UNION SELECT i.id FROM items i JOIN under u ON i.parent_id = u.id
     UNION SELECT l.item_id FROM item_links l JOIN under u ON l.main_id = u.id JOIN items x ON x.id = l.item_id
       WHERE l.link = 'extra' AND coalesce(json_extract(x.extra, '$.special.outside'), 0) = 0)";

fn only_admins(viewer: &Viewer) -> Result<(), Error> {
    if viewer.is_admin() { Ok(()) } else { Err(Error::NotFound) }
}

/// Every title that can be moved, with the room it takes. Libraries that are read-only or a module's own are left out.
fn titles(c: &Connection) -> Result<Vec<RoomTitle>, Error> {
    let mut q = c.prepare_cached(
        "WITH leaf (top, item) AS (
           SELECT CASE i.kind WHEN 'episode' THEN coalesce(s.parent_id, i.parent_id) ELSE i.id END, i.id
           FROM items i LEFT JOIN items s ON s.id = i.parent_id AND s.kind = 'season'
           WHERE i.kind IN ('movie', 'video', 'episode') AND i.missing = 0 AND i.hidden = 0),
         size (top, bytes, file) AS (
           SELECT l.top, sum(m.size), min(m.path) FROM leaf l JOIN media_files m ON m.item_id = l.item AND m.missing = 0
           GROUP BY l.top),
         began (top, account, done, last) AS (
           SELECT l.top, p.account_id, sum(p.watched), max(p.updated_at) FROM leaf l JOIN progress p ON p.item_id = l.item
           GROUP BY l.top, p.account_id),
         parts (top, n) AS (SELECT top, count(*) FROM leaf GROUP BY top),
         seen (top, people, unfinished, last) AS (
           SELECT b.top, count(*), sum(b.done < n.n), max(b.last) FROM began b JOIN parts n ON n.top = b.top GROUP BY b.top)
         SELECT i.id, i.kind, i.title, i.year, z.bytes, seen.last,
           coalesce(seen.unfinished > 0 AND seen.last > ?1, 0) OR EXISTS (
             SELECT 1 FROM collection_items ci JOIN collections cs ON cs.id = ci.collection_id AND cs.system = 'watchlater'
             WHERE ci.item_id = i.id OR ci.item_id IN (SELECT item FROM leaf WHERE top = i.id)),
           EXISTS (SELECT 1 FROM room_picks r WHERE r.item_id = i.id), z.file, i.added_at,
           coalesce(seen.people > 0 AND seen.unfinished = 0, 0)
         FROM size z JOIN items i ON i.id = z.top AND i.kind IN ('movie', 'video', 'show') AND i.hidden = 0
         JOIN libraries b ON b.id = i.library_id
           AND b.kind IN ('movies', 'shows', 'anime', 'videos', 'discs', 'shorts', 'commercials', 'musicvideos')
         LEFT JOIN library_options o ON o.library_id = b.id
         LEFT JOIN seen ON seen.top = i.id
         WHERE coalesce(json_extract(o.options, '$.readOnly'), 0) = 0
         ORDER BY z.bytes DESC, i.id",
    )?;
    let read = |r: &Row<'_>| {
        let path: String = r.get(8)?;
        Ok(RoomTitle {
            id: r.get(0)?,
            kind: r.get(1)?,
            title: r.get(2)?,
            year: r.get(3)?,
            size: r.get(4)?,
            last_watched: r.get(5)?,
            wanted: r.get(6)?,
            picked: r.get(7)?,
            file: path.rsplit(['/', '\\']).next().unwrap_or_default().to_owned(),
            added: r.get(9)?,
            finished: r.get(10)?,
        })
    };
    Ok(q.query_map([now() - LONG_AGO], read)?.collect::<Result<_, _>>()?)
}

fn listed(all: Vec<RoomTitle>, view: RoomView) -> Vec<RoomTitle> {
    let long_ago = now() - LONG_AGO;
    let name = |t: &RoomTitle| (t.title.trim().to_lowercase(), t.year);
    let mut times: HashMap<(String, Option<i64>), usize> = HashMap::new();
    if view == RoomView::Twice {
        for t in all.iter().filter(|t| t.kind == "movie") {
            *times.entry(name(t)).or_default() += 1;
        }
    }
    let fits = |t: &RoomTitle| match view {
        RoomView::Biggest => true,
        RoomView::Unwatched => t.added < long_ago && t.last_watched.is_none_or(|at| at < long_ago),
        RoomView::Twice => t.kind == "movie" && times.get(&name(t)).is_some_and(|n| *n > 1),
        RoomView::Finished => t.finished,
        RoomView::Picked => t.picked,
    };
    let mut out: Vec<RoomTitle> = all.into_iter().filter(fits).collect();
    if view == RoomView::Twice {
        out.sort_by_cached_key(|t| (name(t), -t.size));
    }
    if view != RoomView::Picked {
        out.truncate(MOST_LISTED);
    }
    out
}

/// A file of a title: the library folder it is in, and its way in it.
type Place = (PathBuf, PathBuf);

/// Finds where a file is, having made sure that it lies inside a library folder and that no link leads out of it.
/// `None` for one that isn't there.
fn place(roots: &[PathBuf], file: &str) -> Result<Option<Place>, String> {
    let outside = || "A file of it leads out of the library.".to_owned();
    let path = Path::new(file);
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return Err(outside());
    }
    if path.symlink_metadata().is_err() {
        return Ok(None);
    }
    let root =
        roots.iter().filter(|r| path.starts_with(r)).max_by_key(|r| r.components().count()).ok_or_else(outside)?;
    let inside = path.strip_prefix(root).map_err(|_| outside())?;
    // The library folder itself never goes.
    if inside.as_os_str().is_empty() {
        return Err(outside());
    }
    let real = |p: &Path| std::fs::canonicalize(p).map_err(|_| "Its folder can't be reached.".to_owned());
    if !real(path.parent().unwrap_or(root))?.starts_with(real(root)?) {
        return Err(outside());
    }
    Ok(Some((root.clone(), inside.to_owned())))
}

/// The files that only go with this one by their name: `Film.nfo` and `Film-poster.jpg` of `Film.mkv`, and the folder
/// of its seek previews.
fn named_after(file: &Path) -> Vec<PathBuf> {
    let (Some(folder), Some(stem)) = (file.parent(), file.file_stem().and_then(|s| s.to_str())) else {
        return Vec::new();
    };
    if file.is_dir() || stem.len() < 2 {
        return Vec::new();
    }
    let known =
        ["nfo", "wittyinfo", "srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "jpg", "jpeg", "png", "webp", "txt"];
    let Ok(all) = std::fs::read_dir(folder) else { return Vec::new() };
    all.flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            let ends = p.extension().and_then(|e| e.to_str()).unwrap_or_default().to_lowercase();
            let rest = name.strip_prefix(stem).unwrap_or_default();
            let previews = p.is_dir() && matches!(rest, ".wittyseek" | ".trickplay");
            previews
                || p.is_file() && known.contains(&ends.as_str()) && (rest.starts_with('.') || rest.starts_with('-'))
        })
        .collect()
}

/// Moves each file from one place to the other on the same drive. When one can't go, those that went come back.
fn move_all(moves: &[(PathBuf, PathBuf)]) -> std::io::Result<()> {
    let mut went: Vec<&(PathBuf, PathBuf)> = Vec::new();
    for one in moves {
        let (from, to) = one;
        let go = || {
            if to.symlink_metadata().is_ok() {
                return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
            }
            if let Some(folder) = to.parent() {
                std::fs::create_dir_all(folder)?;
            }
            std::fs::rename(from, to)
        };
        if let Err(error) = go() {
            for (from, to) in went.into_iter().rev() {
                if let Err(error) = std::fs::rename(to, from) {
                    tracing::error!(path = %to.display(), %error, "a file couldn't be put back");
                }
            }
            return Err(error);
        }
        went.push(one);
    }
    Ok(())
}

/// Takes away the folders a title leaves empty, never the library folder itself.
fn tidy(root: &Path, from: &Path) {
    let mut at = from.parent();
    while let Some(folder) = at.filter(|f| *f != root && f.starts_with(root)) {
        // Only an empty one goes.
        if std::fs::remove_dir(folder).is_err() {
            return;
        }
        at = folder.parent();
    }
}

fn held_place(root: &Path, folder: &str) -> PathBuf {
    root.join(HOLDING).join(folder)
}

fn why(error: &std::io::Error) -> String {
    match error.kind() {
        std::io::ErrorKind::PermissionDenied => "The server may not change its folder.".into(),
        std::io::ErrorKind::AlreadyExists => "There is a file with that name already.".into(),
        std::io::ErrorKind::CrossesDevices => "It is on another drive than its library folder.".into(),
        _ => "Its files are in use, or can't be reached.".into(),
    }
}

impl Library {
    /// The titles of a view, those that take the most first.
    pub async fn room(&self, viewer: &Viewer, view: RoomView) -> Result<Vec<RoomTitle>, Error> {
        only_admins(viewer)?;
        self.db.read(move |c| Ok(listed(titles(c)?, view))).await
    }

    /// Picks a title, or leaves it.
    pub async fn room_pick(&self, viewer: &Viewer, item: i64, on: bool) -> Result<(), Error> {
        only_admins(viewer)?;
        self.db
            .write(move |tx| {
                if on {
                    let sql = "INSERT OR IGNORE INTO room_picks (item_id)
                               SELECT id FROM items WHERE id = ?1 AND kind IN ('movie', 'video', 'show')";
                    tx.execute(sql, [item])?;
                } else {
                    tx.execute("DELETE FROM room_picks WHERE item_id = ?1", [item])?;
                }
                Ok(())
            })
            .await
    }

    /// Leaves every picked title.
    pub async fn room_pick_nothing(&self, viewer: &Viewer) -> Result<(), Error> {
        only_admins(viewer)?;
        self.db
            .write(|tx| {
                tx.execute("DELETE FROM room_picks", [])?;
                Ok(())
            })
            .await
    }

    /// Moves the picked titles to the holding folder and takes them out of their libraries. One that can't be moved
    /// stays as it was, whole.
    pub async fn hold_picked(&self, viewer: &Viewer) -> Result<Moved, Error> {
        let picked = self.room(viewer, RoomView::Picked).await?;
        let mut out = Moved::default();
        for title in picked {
            match self.hold(&title).await {
                Ok(()) => {
                    out.titles += 1;
                    out.size += title.size;
                    tracing::info!(target: "library", audit = true, by = viewer.account.id, item = title.id, "a title was moved to the holding folder");
                }
                Err(why) => out.stayed.push((title.title, why)),
            }
        }
        Ok(out)
    }

    async fn hold(&self, title: &RoomTitle) -> Result<(), String> {
        let words = |e: Error| e.to_string();
        let id = title.id;
        let (library, files, others) = self
            .db
            .read(move |c| {
                let library: i64 = c.query_row("SELECT library_id FROM items WHERE id = ?1", [id], |r| r.get(0))?;
                let sql = format!(
                    "{WHOLE} SELECT path FROM media_files WHERE item_id IN (SELECT id FROM under)
                     UNION SELECT path FROM side_files WHERE item_id IN (SELECT id FROM under)
                     UNION SELECT location FROM item_pictures WHERE source = 'beside' AND item_id IN (SELECT id FROM under)"
                );
                let files: BTreeSet<String> =
                    c.prepare(&sql)?.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
                // What other titles need stays: a picture or a folder they share.
                let sql = format!(
                    "{WHOLE} SELECT path FROM media_files WHERE item_id NOT IN (SELECT id FROM under)
                       AND item_id IN (SELECT id FROM items WHERE library_id = ?2)
                     UNION SELECT path FROM side_files WHERE item_id NOT IN (SELECT id FROM under)
                       AND item_id IN (SELECT id FROM items WHERE library_id = ?2)
                     UNION SELECT location FROM item_pictures WHERE source = 'beside' AND item_id NOT IN (SELECT id FROM under)
                       AND item_id IN (SELECT id FROM items WHERE library_id = ?2)"
                );
                let others: HashSet<String> =
                    c.prepare(&sql)?.query_map([id, library], |r| r.get(0))?.collect::<Result<_, _>>()?;
                Ok::<_, Error>((library, files, others))
            })
            .await
            .map_err(words)?;
        if self.switches(library).await.map_err(words)?.read_only {
            return Err("Its library is read-only.".into());
        }
        let about = self.core.library_for_server(library).await.map_err(|e| e.to_string())?;
        let roots: Vec<PathBuf> = about.folders.iter().map(PathBuf::from).collect();
        let mut random = [0u8; 12];
        getrandom::fill(&mut random).map_err(|e| e.to_string())?;
        let folder: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let found = tokio::task::spawn_blocking(move || {
            let mut all: BTreeSet<Place> = BTreeSet::new();
            for file in files.iter().filter(|f| !others.contains(*f)) {
                let Some(at) = place(&roots, file)? else { continue };
                let whole = at.0.join(&at.1);
                if whole.is_dir() && others.iter().any(|o| Path::new(o).starts_with(&whole)) {
                    return Err("Another title is in the same folder.".to_owned());
                }
                for beside in named_after(&whole) {
                    let name = beside.to_string_lossy().into_owned();
                    if !others.contains(&name)
                        && let Some(at) = place(&roots, &name)?
                    {
                        all.insert(at);
                    }
                }
                all.insert(at);
            }
            // What is inside a folder that goes, goes with it.
            let whole: Vec<Place> = all.iter().filter(|(r, p)| r.join(p).is_dir()).cloned().collect();
            all.retain(|(r, p)| !whole.iter().any(|(wr, wp)| wr == r && p != wp && p.starts_with(wp)));
            if all.is_empty() {
                return Err("Its files aren't there.".to_owned());
            }
            Ok(all.into_iter().collect::<Vec<Place>>())
        });
        let places = found.await.map_err(|e| e.to_string())??;

        // Written down before anything moves: a power cut in between leaves a title that can be put back.
        let (path, _) = self.remove_title(id).await.map_err(words)?;
        let kept: Vec<(String, String)> =
            places.iter().map(|(r, p)| (r.to_string_lossy().into_owned(), p.to_string_lossy().into_owned())).collect();
        let json = serde_json::to_string(&kept).map_err(|e| e.to_string())?;
        let (name, size, token, under) = (title.title.clone(), title.size, folder.clone(), path.clone());
        let wrote = self
            .db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO held_titles (item_id, path, title, size, folder, files, held_at, goes_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![id, under, name, size, token, json, now(), now() + HELD_FOR],
                )?;
                tx.execute("DELETE FROM room_picks WHERE item_id = ?1", [id])?;
                Ok::<_, Error>(tx.last_insert_rowid())
            })
            .await;
        let moved = match wrote {
            Err(error) => Err(words(error)),
            Ok(held) => {
                let done = tokio::task::spawn_blocking(move || {
                    let moves: Vec<_> =
                        places.iter().map(|(r, p)| (r.join(p), held_place(r, &folder).join(p))).collect();
                    let done = move_all(&moves);
                    for (root, inside) in &places {
                        match done {
                            Ok(()) => tidy(root, &root.join(inside)),
                            Err(_) => tidy(root, &held_place(root, &folder).join(inside)),
                        }
                    }
                    done
                })
                .await;
                match done {
                    Ok(Ok(())) => return Ok(()),
                    Ok(Err(error)) => {
                        self.forget_held(held).await.map_err(words)?;
                        Err(why(&error))
                    }
                    Err(error) => Err(error.to_string()),
                }
            }
        };
        self.restore_removed(&path).await.map_err(words)?;
        moved
    }

    async fn forget_held(&self, held: i64) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                tx.execute("DELETE FROM held_titles WHERE id = ?1", [held])?;
                Ok(())
            })
            .await
    }

    /// The titles in the holding folder, those that go first at the top.
    pub async fn held_titles(&self, viewer: &Viewer) -> Result<Vec<HeldTitle>, Error> {
        only_admins(viewer)?;
        self.db
            .read(|c| {
                let mut q = c.prepare("SELECT id, title, size, goes_at FROM held_titles ORDER BY goes_at, id")?;
                let rows = q.query_map([], |r| {
                    Ok(HeldTitle { id: r.get(0)?, title: r.get(1)?, size: r.get(2)?, goes_at: r.get(3)? })
                })?;
                Ok(rows.collect::<Result<_, _>>()?)
            })
            .await
    }

    /// A held title's removal path, folder and files.
    async fn held(&self, id: i64) -> Result<(String, String, Vec<Place>), Error> {
        let row = self
            .db
            .read(move |c| {
                let sql = "SELECT path, folder, files FROM held_titles WHERE id = ?1";
                let read = |r: &Row<'_>| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?));
                Ok::<_, Error>(c.query_row(sql, [id], read).optional()?)
            })
            .await?;
        let (path, folder, files) = row.ok_or(Error::NotFound)?;
        let files: Vec<(PathBuf, PathBuf)> = serde_json::from_str(&files)
            .map_err(|_| Error::Conflict("The holding folder's list can't be read.".into()))?;
        // Written by this server; checked all the same, as files are moved and deleted by it.
        let plain = folder.len() == 24 && folder.bytes().all(|b| b.is_ascii_hexdigit());
        let inside = |p: &Path| p.components().all(|c| matches!(c, Component::Normal(_)));
        if !plain || files.iter().any(|(r, p)| !r.is_absolute() || !inside(p)) {
            return Err(Error::Conflict("The holding folder's list can't be read.".into()));
        }
        Ok((path, folder, files))
    }

    /// Puts a held title back where it was, with everything known about it.
    pub async fn put_back(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        only_admins(viewer)?;
        let (path, folder, places) = self.held(id).await?;
        let done = tokio::task::spawn_blocking(move || {
            let moves: Vec<_> = places
                .iter()
                .map(|(r, p)| (held_place(r, &folder).join(p), r.join(p)))
                // One that never left, after a power cut.
                .filter(|(from, to)| from.symlink_metadata().is_ok() || to.symlink_metadata().is_err())
                .collect();
            move_all(&moves)?;
            for (root, inside) in &places {
                tidy(root, &held_place(root, &folder).join(inside));
            }
            Ok::<_, std::io::Error>(())
        })
        .await
        .map_err(|e| Error::Conflict(e.to_string()))?;
        done.map_err(|e| Error::Conflict(why(&e)))?;
        self.forget_held(id).await?;
        match self.restore_removed(&path).await {
            // The library was forgotten meanwhile: the files are back, and a scan finds them.
            Err(Error::NotFound) => Ok(()),
            other => other,
        }
    }

    /// Deletes a held title's files now.
    pub async fn delete_held(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        only_admins(viewer)?;
        self.let_go(id).await?;
        tracing::info!(target: "library", audit = true, by = viewer.account.id, held = id, "a held title was deleted");
        Ok(())
    }

    async fn let_go(&self, id: i64) -> Result<(), Error> {
        let (_, folder, places) = self.held(id).await?;
        let gone = tokio::task::spawn_blocking(move || {
            let roots: BTreeSet<&PathBuf> = places.iter().map(|(r, _)| r).collect();
            for root in roots {
                // A drive that isn't there keeps its title on the list, for when it is back.
                std::fs::metadata(root)?;
                let at = held_place(root, &folder);
                match at.symlink_metadata() {
                    Ok(found) if found.is_dir() => std::fs::remove_dir_all(&at)?,
                    Ok(_) => return Err(std::io::Error::other("the holding folder isn't a folder")),
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                // Gone too when nothing else is held on this drive.
                let _ = std::fs::remove_dir(root.join(HOLDING));
            }
            Ok(())
        })
        .await
        .map_err(|e| Error::Conflict(e.to_string()))?;
        gone.map_err(|e| Error::Conflict(why(&e)))?;
        self.forget_held(id).await
    }

    /// Deletes the held titles whose day has come. Gives how many.
    pub async fn let_go_due(&self) -> Result<usize, Error> {
        let due: Vec<i64> = self
            .db
            .read(|c| {
                let mut q = c.prepare("SELECT id FROM held_titles WHERE goes_at <= ?1 ORDER BY id")?;
                Ok::<_, Error>(q.query_map([now()], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await?;
        let mut gone = 0;
        for id in due {
            match self.let_go(id).await {
                Ok(()) => gone += 1,
                Err(error) => tracing::warn!(held = id, %error, "a held title couldn't be deleted yet"),
            }
        }
        Ok(gone)
    }
}
