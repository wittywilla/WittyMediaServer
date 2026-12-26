// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module says an item is (`extends.scan.describe`): a book's or comic's title, year, author and series, from
//! inside the file. A name someone set or locked, and a title that was matched or named elsewhere, stay as they are.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Library};

/// The most fields kept of one answer, and the longest one.
const MOST_FIELDS: usize = 64;
const LONGEST_FIELD: usize = 8 << 10;

/// An item a module took, to be asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToDescribe {
    /// The item.
    pub item: i64,
    /// The module that took it.
    pub module: String,
    /// The item's kind.
    pub kind: String,
    /// The module's own word for what it is, when it gave one.
    pub module_kind: Option<String>,
    /// Its file, or the folder of an item of several files, relative to the library's folder, with `/` between names.
    pub path: String,
}

/// What a module said of an item.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Description {
    /// Its name.
    pub title: Option<String>,
    /// The year it came out.
    pub year: Option<i64>,
    /// Anything else, by name: `author`, `series`, `number`, `summary`, `reading` and so on.
    pub fields: BTreeMap<String, Value>,
}

/// `path` under the library folder that holds it, with `/` between names; empty for the folder itself.
fn under(folders: &[PathBuf], path: &Path) -> String {
    folders
        .iter()
        .find_map(|f| path.strip_prefix(f).ok())
        .map(|p| p.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
        .unwrap_or_default()
}

impl Library {
    /// Of these items of a library, those a module took.
    ///
    /// # Errors
    /// The library is gone, or the database can't be read.
    pub async fn module_items(&self, library: i64, items: Vec<i64>) -> Result<Vec<ToDescribe>, Error> {
        let folders = self.core.library_for_server(library).await.map(|l| l.folders).unwrap_or_default();
        let folders: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
        self.db
            .read(move |c| {
                let mut taken = c.prepare_cached(
                    "SELECT identified_by, kind, extra ->> '$.moduleWord' FROM items
                     WHERE id = ?1 AND library_id = ?2 AND missing = 0 AND identified_by IS NOT NULL",
                )?;
                let mut files =
                    c.prepare_cached("SELECT path FROM media_files WHERE item_id = ?1 ORDER BY part LIMIT 2")?;
                let mut found = Vec::new();
                for item in items {
                    let row = taken.query_row(params![item, library], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
                    let Some((module, kind, module_kind)) = row.optional()? else { continue };
                    let paths: Vec<String> = files.query_map([item], |r| r.get(0))?.collect::<Result<_, _>>()?;
                    let Some(first) = paths.first().map(Path::new) else { continue };
                    let at = if paths.len() > 1 { first.parent().unwrap_or(first) } else { first };
                    found.push(ToDescribe { item, module, kind, module_kind, path: under(&folders, at) });
                }
                Ok::<_, Error>(found)
            })
            .await
    }

    /// Of these items of a library, the DVDs and Blu-rays the server identified itself, each with its disc kind
    /// (`dvd-folder`, `bluray-iso` and so on) and where it is, and the library's kind.
    ///
    /// # Errors
    /// The library is gone, or the database can't be read.
    pub async fn own_discs(
        &self,
        library: i64,
        items: Vec<i64>,
    ) -> Result<(String, Vec<(i64, String, String)>), Error> {
        let held = self.core.library_for_server(library).await?;
        let kind = held.kind.word().to_owned();
        let folders: Vec<PathBuf> = held.folders.iter().map(PathBuf::from).collect();
        let read = move |c: &Connection| -> Result<_, Error> {
            let sql = "SELECT i.extra ->> '$.disc.format', i.extra ->> '$.disc.source', f.path FROM items i
                       JOIN media_files f ON f.item_id = i.id
                       WHERE i.id = ?1 AND i.library_id = ?2 AND i.missing = 0 AND i.identified_by IS NULL
                       ORDER BY f.part LIMIT 1";
            let mut disc = c.prepare_cached(sql)?;
            let mut found = Vec::new();
            for item in items {
                let row = disc.query_row(params![item, library], |r| {
                    Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, String>(2)?))
                });
                let Some((Some(format), how, path)) = row.optional()? else { continue };
                // An image keeps the disc's name alone, a folder has the whole word.
                let format =
                    if how.as_deref() == Some("image") && !format.contains('-') { format + "-iso" } else { format };
                if wms_scan::names::discs::is_disc_kind(&format) {
                    found.push((item, format, under(&folders, Path::new(&path))));
                }
            }
            Ok(found)
        };
        Ok((kind, self.db.read(read).await?))
    }

    /// Keeps what a module said of an item.
    ///
    /// # Errors
    /// The item is gone, or the database can't be written.
    pub async fn apply_description(&self, item: i64, module: String, said: Description) -> Result<(), Error> {
        let now = crate::now();
        let library = self.db.write(move |tx| apply(tx, item, &module, &said, now)).await?;
        if let Some(library) = library {
            self.items_changed(library, &[item]).await;
        }
        Ok(())
    }

    /// Which way an item is read, when what it is says: `rtl`, `ltr` or `webtoon`.
    ///
    /// # Errors
    /// The database can't be read.
    pub async fn reading_direction(&self, item: i64) -> Result<Option<String>, Error> {
        self.db
            .read(move |c| {
                // Said by the module that describes it.
                let sql = "SELECT f.value FROM items i, json_each(i.extra, '$.fields') f
                           WHERE i.id = ?1 AND f.key LIKE '%.reading' AND f.type = 'text' ORDER BY f.key LIMIT 1";
                let found: Option<Option<String>> = c.query_row(sql, [item], |r| r.get(0)).optional()?;
                Ok::<_, Error>(found.flatten())
            })
            .await
    }
}

/// A field as text: a string, or a number written out.
fn text(fields: &BTreeMap<String, Value>, name: &str) -> Option<String> {
    let said = match fields.get(name)? {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => return None,
    };
    (!said.is_empty()).then_some(said)
}

/// Writes it, and gives the item's library when anything was to be written.
fn apply(tx: &Connection, item: i64, module: &str, said: &Description, now: i64) -> Result<Option<i64>, Error> {
    let sql = "SELECT library_id, match_state, locks, extra FROM items WHERE id = ?1";
    let row = tx
        .query_row(sql, [item], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
        })
        .optional()?;
    let Some((library, state, locks, extra)) = row else { return Err(Error::NotFound) };
    // Someone, or a metadata service, has already said what it is.
    if state != "unmatched" {
        return Ok(None);
    }
    let locks: Vec<String> = serde_json::from_str(&locks).unwrap_or_default();
    let free = |name: &str| !locks.iter().any(|l| l == name);
    let mut extra: Map<String, Value> = serde_json::from_str(&extra).unwrap_or_default();
    let kept = extra.entry("fields").or_insert_with(|| Value::Object(Map::new()));
    if let Some(kept) = kept.as_object_mut() {
        let small = said.fields.iter().filter(|(_, v)| v.to_string().len() <= LONGEST_FIELD);
        for (name, value) in small.take(MOST_FIELDS) {
            // Kept as its own, as every module's fields are.
            let own = name.split_once('.').is_some_and(|(m, _)| m == module);
            kept.insert(if own { name.clone() } else { format!("{module}.{name}") }, value.clone());
        }
    }
    // Scans keep the names of a title that says this.
    extra.insert("described".into(), Value::Bool(true));
    let title = said.title.as_deref().map(str::trim).filter(|t| !t.is_empty() && free("title"));
    let sort = title.map(|t| wms_scan::names::sort_title(t).to_lowercase());
    let year = said.year.or_else(|| text(&said.fields, "year")?.parse().ok()).filter(|y| (1..3000).contains(y));
    let number = text(&said.fields, "number").and_then(|n| n.split('.').next()?.parse::<i64>().ok());
    let author = text(&said.fields, "author").or_else(|| text(&said.fields, "writer"));
    let overview = ["description", "summary"]
        .into_iter()
        .filter_map(|key| text(&said.fields, key))
        .find(|words| !wms_metadata::text::is_wiki_code(words));
    tx.execute(
        "UPDATE items SET title = coalesce(?2, title), sort_title = coalesce(?3, sort_title),
           year = coalesce(?4, year), album = coalesce(?5, album), number = coalesce(?6, number),
           album_artist = coalesce(?7, album_artist), overview = coalesce(?8, overview), extra = ?9, updated_at = ?10
         WHERE id = ?1",
        params![
            item,
            title,
            sort,
            year.filter(|_| free("year")),
            text(&said.fields, "series").filter(|_| free("album")),
            number.filter(|_| free("number")),
            author.filter(|_| free("albumArtist")),
            overview.filter(|_| free("overview")),
            Value::Object(extra).to_string(),
            now,
        ],
    )?;
    Ok(Some(library))
}
