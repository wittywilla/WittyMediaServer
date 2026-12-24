// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The library as Repair sees it: which titles' files have gone, pictures nothing uses, matches that can't be, and what
//! is listed twice. Repair decides and explains; this reads and changes the rows.

use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::{Component, Path},
};

use wms_db::rusqlite::{self, Connection, OptionalExtension, Transaction, params, types::ValueRef};
use wms_diag::doctor::{ArtRef, DuplicateSet, ItemRow, MatchRow, MetadataSource};
use wms_pictures::cache_reference;

type Sql<T> = Result<T, rusqlite::Error>;

/// The library's rows, for [`wms_diag::doctor`].
#[derive(Debug, Default, Clone, Copy)]
pub struct Repair;

fn said<T>(result: Sql<T>) -> Result<T, String> {
    result.map_err(|e| e.to_string())
}

fn bad_key(key: &str) -> rusqlite::Error {
    rusqlite::Error::InvalidParameterName(key.to_owned())
}

/// A key made of an item's number and a word.
fn split_key(key: &str) -> Sql<(i64, &str)> {
    let (id, word) = key.split_once('/').ok_or_else(|| bad_key(key))?;
    Ok((id.parse().map_err(|_| bad_key(key))?, word))
}

fn number(key: &str) -> Sql<i64> {
    key.parse().map_err(|_| bad_key(key))
}

impl MetadataSource for Repair {
    fn available(&self, db: &Connection) -> bool {
        db.prepare("SELECT 1 FROM items, media_files LIMIT 0").is_ok()
    }

    /// One row for each file: a film in two parts has two.
    fn for_each_item(&self, db: &Connection, each: &mut dyn FnMut(ItemRow) -> bool) -> Result<(), String> {
        said(files(db, each))
    }

    fn set_missing(&self, tx: &Transaction<'_>, keys: &[String]) -> Result<(), String> {
        said(hide(tx, keys))
    }

    fn art_refs(&self, db: &Connection) -> Result<Vec<ArtRef>, String> {
        said(art_refs(db))
    }

    fn clear_art_refs(&self, tx: &Transaction<'_>, keys: &[String]) -> Result<(), String> {
        said(keys.iter().try_for_each(|key| {
            let (id, role) = split_key(key)?;
            if role == PERSON {
                tx.execute("UPDATE people SET photo = NULL, details_at = 0 WHERE id = ?1", [id])?;
            } else {
                tx.execute("DELETE FROM item_pictures WHERE item_id = ?1 AND role = ?2", params![id, role])?;
                tx.execute("UPDATE items SET describe = 1 WHERE id = ?1", [id])?;
            }
            Ok(())
        }))
    }

    fn used_artwork(&self, db: &Connection) -> Result<HashSet<String>, String> {
        said(picture_names(db))
    }

    fn matches(&self, db: &Connection) -> Result<Vec<MatchRow>, String> {
        said(matches(db))
    }

    fn forget_matches(&self, tx: &Transaction<'_>, keys: &[String]) -> Result<(), String> {
        said(keys.iter().try_for_each(|key| {
            let (id, provider) = split_key(key)?;
            let ids: Option<String> =
                tx.query_row("SELECT ids FROM items WHERE id = ?1", [id], |r| r.get(0)).optional()?;
            let Some(mut ids) = ids.map(|text| services(&text)) else { return Ok(()) };
            ids.remove(provider);
            let left = serde_json::Value::from_iter(ids.clone()).to_string();
            tx.execute(
                "UPDATE items SET ids = ?2, describe = 1, \
                 match_state = CASE WHEN ?3 THEN 'unmatched' ELSE match_state END WHERE id = ?1",
                params![id, left, ids.is_empty()],
            )?;
            tx.execute(
                "UPDATE item_meta SET provider = '', provider_id = '', mode = 'auto' \
                 WHERE item_id = ?1 AND provider = ?2",
                params![id, provider],
            )?;
            Ok(())
        }))
    }

    fn duplicates(&self, db: &Connection) -> Result<DuplicateSet, String> {
        said(duplicates(db))
    }

    fn merge_duplicates(&self, tx: &Transaction<'_>, pairs: &[(String, String)]) -> Result<(), String> {
        // Three entries for one place are two pairs with the same one to keep, and two files of one title are the
        // same pair twice, so an entry that has gone already is passed over.
        said(pairs.iter().try_for_each(|(keep, gone)| merge(tx, number(keep)?, number(gone)?)))
    }

    fn folder_problems(&self, dir: &Path) -> Vec<String> {
        wms_scan::metafolder::folder::check_dir(dir).iter().map(ToString::to_string).collect()
    }
}

fn files(db: &Connection, each: &mut dyn FnMut(ItemRow) -> bool) -> Sql<()> {
    let mut statement = db.prepare(
        "SELECT f.id, i.library_id, i.kind, f.path, f.missing FROM media_files f JOIN items i ON i.id = f.item_id \
         ORDER BY f.id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(r) = rows.next()? {
        let item = ItemRow {
            key: r.get::<_, i64>(0)?.to_string(),
            library: r.get(1)?,
            kind: r.get(2)?,
            path: r.get(3)?,
            missing: r.get(4)?,
        };
        if !each(item) {
            break;
        }
    }
    Ok(())
}

/// Marks files as gone. A title goes with the last of its files, a season with its last episode and a show with its
/// last season.
fn hide(tx: &Transaction<'_>, keys: &[String]) -> Sql<()> {
    for key in keys {
        let id = number(key)?;
        tx.execute("UPDATE media_files SET missing = 1 WHERE id = ?1", [id])?;
        let mut item: Option<i64> = tx
            .query_row(
                "UPDATE items SET missing = 1 WHERE id = (SELECT item_id FROM media_files WHERE id = ?1) \
                 AND NOT EXISTS (SELECT 1 FROM media_files WHERE item_id = items.id AND missing = 0) \
                 RETURNING parent_id",
                [id],
                |r| r.get(0),
            )
            .optional()?
            .flatten();
        while let Some(parent) = item {
            item = tx
                .query_row(
                    "UPDATE items SET missing = 1 WHERE id = ?1 \
                     AND NOT EXISTS (SELECT 1 FROM items c WHERE c.parent_id = items.id AND c.missing = 0) \
                     AND NOT EXISTS (SELECT 1 FROM media_files WHERE item_id = items.id AND missing = 0) \
                     RETURNING parent_id",
                    [parent],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
        }
    }
    Ok(())
}

/// The word in a key that means a person's photo; no picture of a title has this role.
const PERSON: &str = "person";

/// The picture a stored location names, when it is one the server keeps.
fn kept_name(location: &str) -> Option<String> {
    let reference = if location.starts_with("cache:") { location.to_owned() } else { format!("cache:{location}") };
    cache_reference(&reference).ok().map(str::to_owned)
}

fn art_refs(db: &Connection) -> Sql<Vec<ArtRef>> {
    let mut statement = db.prepare(
        "SELECT item_id, role, location FROM item_pictures WHERE source <> 'beside' \
         UNION ALL SELECT id, ?1, photo FROM people WHERE photo IS NOT NULL",
    )?;
    let rows = statement.query_map([PERSON], |r| {
        let location: String = r.get(2)?;
        let key = format!("{}/{}", r.get::<_, i64>(0)?, r.get::<_, String>(1)?);
        Ok(kept_name(&location).map(|name| ArtRef { key, name }))
    })?;
    rows.filter_map(Result::transpose).collect()
}

/// Every name of a picture anywhere in the database. Any part of the server, or a module, may keep a reference to one,
/// in a column of its own or inside a longer text, so everything written in it is looked through.
fn picture_names(db: &Connection) -> Sql<HashSet<String>> {
    let tables: Vec<String> = db
        .prepare("SELECT name FROM pragma_table_list WHERE schema = 'main' AND type = 'table'")?
        .query_map([], |r| r.get(0))?
        .collect::<Sql<_>>()?;
    let mut names = HashSet::new();
    for table in tables {
        let mut statement = db.prepare(&format!("SELECT * FROM \"{}\"", table.replace('"', "\"\"")))?;
        let columns = statement.column_count();
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            for column in 0..columns {
                if let ValueRef::Text(bytes) | ValueRef::Blob(bytes) = row.get_ref(column)? {
                    pictures_in(bytes, &mut names);
                }
            }
        }
    }
    Ok(names)
}

fn pictures_in(bytes: &[u8], names: &mut HashSet<String>) {
    let mut before = 0;
    for word in bytes.split(|b| !(b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))) {
        let escaped = before > 0 && bytes.get(before - 1) == Some(&b'\\');
        before += word.len() + 1;
        let Some(dot) = word.iter().rposition(|b| *b == b'.') else { continue };
        let picture = [&b"jpg"[..], b"jpeg", b"png", b"webp", b"gif"].iter().any(|e| word[dot + 1..].eq(*e));
        if !picture {
            continue;
        }
        names.insert(String::from_utf8_lossy(word).into_owned());
        // In JSON a line break before a name is written \n, which would look like its first letter.
        if escaped {
            names.insert(String::from_utf8_lossy(&word[1..]).into_owned());
        }
    }
}

/// An item's service ids. One written as a number counts too.
fn services(text: &str) -> BTreeMap<String, String> {
    let ids: BTreeMap<String, serde_json::Value> = serde_json::from_str(text).unwrap_or_default();
    ids.into_iter()
        .map(|(provider, id)| (provider, id.as_str().map_or_else(|| id.to_string(), str::to_owned)))
        .collect()
}

fn matches(db: &Connection) -> Sql<Vec<MatchRow>> {
    // The match itself, and every service's id that was learned with it.
    let mut statement = db.prepare(
        "SELECT i.id, i.title, i.ids, coalesce(m.provider, ''), coalesce(m.provider_id, '') \
         FROM items i LEFT JOIN item_meta m ON m.item_id = i.id \
         WHERE i.ids <> '{}' OR m.provider <> '' OR m.provider_id <> '' ORDER BY i.id",
    )?;
    let mut rows = statement.query([])?;
    let mut found = Vec::new();
    while let Some(r) = rows.next()? {
        let (id, title): (i64, String) = (r.get(0)?, r.get(1)?);
        let (matched, matched_id): (String, String) = (r.get(3)?, r.get(4)?);
        let mut ids = services(&r.get::<_, String>(2)?);
        if !(matched.is_empty() && matched_id.is_empty()) {
            ids.insert(matched, matched_id);
        }
        found.extend(ids.into_iter().map(|(provider, provider_id)| MatchRow {
            key: format!("{id}/{provider}"),
            title: title.clone(),
            provider,
            provider_id,
        }));
    }
    Ok(found)
}

/// The same place, however it was written. Case counts only where the system's does.
fn same_place(path: &str) -> String {
    let mut clean = std::path::PathBuf::new();
    for part in Path::new(path).components() {
        match part {
            Component::ParentDir => {
                clean.pop();
            }
            part => clean.push(part),
        }
    }
    let clean = clean.to_string_lossy();
    if cfg!(any(windows, target_os = "macos")) { clean.to_lowercase() } else { clean.into_owned() }
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned())
}

/// The most lines of each kind that are listed for a person to look at.
const LISTED: usize = 200;

fn duplicates(db: &Connection) -> Sql<DuplicateSet> {
    let mut found = DuplicateSet::default();
    let mut merging: HashSet<(i64, i64)> = HashSet::new();

    // One file under two spellings. In one library it is a duplicate; in two, their folders overlap.
    let mut first: HashMap<String, (i64, i64)> = HashMap::new();
    let mut statement = db.prepare(
        "SELECT f.item_id, i.library_id, f.path FROM media_files f JOIN items i ON i.id = f.item_id \
         WHERE f.missing = 0 ORDER BY f.item_id, f.part",
    )?;
    let mut rows = statement.query([])?;
    while let Some(r) = rows.next()? {
        let (item, library, path): (i64, i64, String) = (r.get(0)?, r.get(1)?, r.get(2)?);
        if path.contains("://") {
            continue;
        }
        match first.get(&same_place(&path)) {
            None => {
                first.insert(same_place(&path), (item, library));
            }
            Some((keep, _)) if *keep == item => {}
            Some((keep, home)) if *home == library => {
                if merging.insert((*keep, item)) {
                    found.same.push((keep.to_string(), item.to_string(), file_name(&path)));
                }
            }
            Some(_) => {
                if found.overlap.len() < LISTED {
                    found.overlap.push(file_name(&path));
                }
            }
        }
    }
    drop(first);

    // A file is kept once, so a library whose folder is inside another's is told apart by the folders.
    let folders: Vec<(i64, String)> = db
        .prepare("SELECT library_id, path FROM library_folders ORDER BY library_id, position")?
        .query_map([], |r| Ok((r.get(0)?, same_place(&r.get::<_, String>(1)?))))?
        .collect::<Sql<_>>()?;
    for (library, folder) in &folders {
        let inside = folders.iter().any(|(other, outer)| {
            other != library && Path::new(folder).starts_with(outer) && (folder != outer || other < library)
        });
        if inside && found.overlap.len() < LISTED {
            found.overlap.push(folder.clone());
        }
    }

    // Shows: the same folder is one show; the same name and year in two folders is for a person to say.
    let mut by_folder: HashMap<(i64, String), i64> = HashMap::new();
    let mut by_name: BTreeMap<(i64, String, Option<i64>), Vec<String>> = BTreeMap::new();
    let mut statement = db.prepare(
        "SELECT id, library_id, key, title, year FROM items WHERE kind = 'show' AND missing = 0 ORDER BY id",
    )?;
    let mut rows = statement.query([])?;
    while let Some(r) = rows.next()? {
        let (id, library, key, title): (i64, i64, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?);
        if let Some(keep) = by_folder.get(&(library, same_place(&key))) {
            if merging.insert((*keep, id)) {
                found.same.push((keep.to_string(), id.to_string(), title));
            }
            continue;
        }
        by_folder.insert((library, same_place(&key)), id);
        by_name.entry((library, title.trim().to_lowercase(), r.get(4)?)).or_default().push(title);
    }
    for ((_, _, year), titles) in by_name.into_iter().filter(|(_, titles)| titles.len() > 1).take(LISTED) {
        let title = titles.into_iter().next().unwrap_or_default();
        found.shows.push(year.map_or_else(|| title.clone(), |y| format!("{title} ({y})")));
    }
    Ok(found)
}

/// Makes two entries one: what everyone watched, the files and the seasons and episodes of `gone` go to `keep`.
fn merge(tx: &Transaction<'_>, keep: i64, gone: i64) -> Sql<()> {
    let kind = |id: i64| {
        tx.query_row("SELECT library_id, kind FROM items WHERE id = ?1", [id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })
        .optional()
    };
    let (Some(kept), Some(going)) = (kind(keep)?, kind(gone)?) else { return Ok(()) };
    if keep == gone || kept != going {
        return Ok(());
    }

    // Two seasons with one number are one season, so they are merged the same way.
    let children: Vec<(i64, Option<i64>)> = tx
        .prepare(
            "SELECT c.id, (SELECT min(k.id) FROM items k WHERE k.parent_id = ?1 AND k.kind = 'season' \
                           AND k.number = c.number) \
             FROM items c WHERE c.parent_id = ?2 AND c.kind = 'season' ORDER BY c.id",
        )?
        .query_map([keep, gone], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<Sql<_>>()?;
    for (season, twin) in children {
        if let Some(twin) = twin {
            merge(tx, twin, season)?;
        }
    }
    tx.execute("UPDATE items SET parent_id = ?1 WHERE parent_id = ?2", [keep, gone])?;

    // The newer place in it wins; having watched it counts from either.
    tx.execute(
        "INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at) \
         SELECT account_id, ?1, position_ms, runtime_ms, watched, play_count, updated_at FROM progress \
         WHERE item_id = ?2 \
         ON CONFLICT (account_id, item_id) DO UPDATE SET \
           position_ms = CASE WHEN excluded.updated_at > updated_at THEN excluded.position_ms ELSE position_ms END, \
           runtime_ms = coalesce(runtime_ms, excluded.runtime_ms), \
           watched = max(watched, excluded.watched), \
           play_count = max(play_count, excluded.play_count), \
           updated_at = max(updated_at, excluded.updated_at)",
        [keep, gone],
    )?;

    tx.execute("UPDATE bookmarks SET item_id = ?1 WHERE item_id = ?2", [keep, gone])?;

    // A part only the second entry has is kept.
    let paths = |id: i64| -> Sql<Vec<(i64, String)>> {
        tx.prepare("SELECT id, path FROM media_files WHERE item_id = ?1 ORDER BY part")?
            .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect()
    };
    let known: HashSet<String> = paths(keep)?.iter().map(|(_, path)| same_place(path)).collect();
    for (file, path) in paths(gone)? {
        if !known.contains(&same_place(&path)) {
            tx.execute(
                "UPDATE media_files SET item_id = ?1, \
                 part = (SELECT coalesce(max(part) + 1, 0) FROM media_files WHERE item_id = ?1) WHERE id = ?2",
                [keep, file],
            )?;
        }
    }

    crate::module_rating::take_over(tx, keep, gone)?;
    tx.execute("DELETE FROM items WHERE id = ?1", [gone])?;
    crate::search::index(tx, gone)?;
    crate::search::index(tx, keep)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_the_same_however_it_is_written() {
        assert_eq!(same_place("/media//films/./a.mkv"), same_place("/media/films/a.mkv"));
        assert_eq!(same_place("/media/shows/../films/a.mkv"), same_place("/media/films/a.mkv"));
        assert_ne!(same_place("/media/films/a.mkv"), same_place("/media/films/b.mkv"));
    }

    #[test]
    fn picture_names_are_found_inside_longer_texts() {
        let mut names = HashSet::new();
        pictures_in(
            br#"{"look":"cache:pic-0a1b.webp","note":"one\npic-2c.jpg, two","file":"/x/film.mkv"}"#,
            &mut names,
        );
        assert!(names.contains("pic-0a1b.webp") && names.contains("pic-2c.jpg"), "{names:?}");
        assert!(!names.iter().any(|n| n.contains("film")), "{names:?}");
        pictures_in(b"pic-3d.png", &mut names);
        assert!(names.contains("pic-3d.png"));
    }

    #[test]
    fn service_ids_are_read_as_words_or_numbers() {
        let ids = services(r#"{"tmdb":603,"imdb":"tt0000001"}"#);
        assert_eq!((ids["tmdb"].as_str(), ids["imdb"].as_str()), ("603", "tt0000001"));
        assert!(services("not json").is_empty());
    }
}
