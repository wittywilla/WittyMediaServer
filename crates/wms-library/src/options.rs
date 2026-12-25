// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A library's switches (read-only, NFO files of others, watching, commercials among the rest), and taking a title whose file has gone out of the library.

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Library};

/// The switches the settings page changes, read from the library's options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LibrarySwitches {
    /// Nothing is ever written into its folders.
    pub read_only: bool,
    /// NFO files this server did not write are used (on unless turned off).
    pub read_nfo: bool,
    /// Its folders are watched, and a change is scanned as it happens (on unless turned off, LIB-008).
    pub watch: bool,
    /// A library of commercials is shown in the menus, on Home and in searches, as the others always are.
    pub show_main: bool,
    /// Special features of newly added movies and series are searched for and downloaded by themselves (off unless
    /// turned on).
    pub auto_specials: bool,
}

/// Keeps one switch among a library's options.
fn put_switch(tx: &Connection, library: i64, key: &str, on: bool) -> Result<(), Error> {
    tx.execute("INSERT OR IGNORE INTO library_options (library_id) VALUES (?1)", [library])?;
    let text: String =
        tx.query_row("SELECT options FROM library_options WHERE library_id = ?1", [library], |r| r.get(0))?;
    let mut json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({}));
    if !json.is_object() {
        json = serde_json::json!({});
    }
    json[key] = serde_json::Value::Bool(on);
    tx.execute("UPDATE library_options SET options = ?2 WHERE library_id = ?1", params![library, json.to_string()])?;
    Ok(())
}

impl Library {
    /// Whether a library has no items at all, ones whose files are missing included.
    pub async fn holds_nothing(&self, library: i64) -> Result<bool, Error> {
        self.db
            .read(move |c| {
                let sql = "SELECT NOT EXISTS (SELECT 1 FROM items WHERE library_id = ?1)";
                Ok(c.query_row(sql, [library], |r| r.get(0))?)
            })
            .await
    }

    /// A library's switches. `NotFound` for a library that isn't there.
    pub async fn switches(&self, library: i64) -> Result<LibrarySwitches, Error> {
        self.db
            .read(move |c| {
                c.query_row("SELECT 1 FROM libraries WHERE id = ?1", [library], |_| Ok(()))
                    .optional()?
                    .ok_or(Error::NotFound)?;
                let text: Option<String> = c
                    .query_row("SELECT options FROM library_options WHERE library_id = ?1", [library], |r| r.get(0))
                    .optional()?;
                let json: serde_json::Value =
                    text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(serde_json::Value::Null);
                let flag = |k: &str, default: bool| json.get(k).and_then(serde_json::Value::as_bool).unwrap_or(default);
                Ok(LibrarySwitches {
                    read_only: flag("readOnly", false),
                    read_nfo: flag("readNfo", true),
                    watch: flag("watch", true),
                    show_main: flag("showMain", false),
                    auto_specials: json.get(crate::special_auto::KEY).is_some_and(serde_json::Value::is_object),
                })
            })
            .await
    }

    /// Shows a library of commercials with the others, or keeps it to itself. Its titles come and go at once.
    pub async fn show_commercials(&self, library: i64, show: bool) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                let kind: String = tx
                    .query_row("SELECT kind FROM libraries WHERE id = ?1", [library], |r| r.get(0))
                    .optional()?
                    .ok_or(Error::NotFound)?;
                if kind != wms_core::LibraryKind::Commercials.word() {
                    return Err(Error::invalid("/show", "Only a library of commercials can be kept off the menus."));
                }
                put_switch(tx, library, "showMain", show)?;
                tx.execute("UPDATE items SET hidden = ?2 WHERE library_id = ?1", params![library, !show])?;
                Ok(())
            })
            .await?;
        self.core.tell(wms_core::Change::Libraries(library));
        self.core.tell(wms_core::Change::Items { library });
        Ok(())
    }

    /// Turns one switch of a library on or off (`"readOnly"`, `"readNfo"` or `"watch"`).
    pub async fn set_switch(&self, library: i64, key: &'static str, on: bool) -> Result<(), Error> {
        self.db
            .write(move |tx| {
                tx.query_row("SELECT 1 FROM libraries WHERE id = ?1", [library], |_| Ok(()))
                    .optional()?
                    .ok_or(Error::NotFound)?;
                put_switch(tx, library, key, on)
            })
            .await
    }

    /// Takes a title whose file has gone out of the library, with its history (a show with its seasons and episodes).
    /// False when its file is still there, which leaves it alone; `NotFound` for one that is not there at all.
    pub async fn forget_title(&self, id: i64) -> Result<bool, Error> {
        let removed = self
            .db
            .write(move |tx| {
                let (kind, missing, library): (String, i64, i64) = tx
                    .query_row("SELECT kind, missing, library_id FROM items WHERE id = ?1", [id], |r| {
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
                    })
                    .optional()?
                    .ok_or(Error::NotFound)?;
                // A show is gone when it and all its episodes are.
                let still_there: bool = if kind == "show" {
                    missing == 0
                        || tx.query_row(
                            "SELECT EXISTS (SELECT 1 FROM items e WHERE e.missing = 0 AND e.kind = 'episode'
                               AND e.parent_id IN (SELECT id FROM items WHERE parent_id = ?1))",
                            [id],
                            |r| r.get(0),
                        )?
                } else {
                    missing == 0
                };
                if still_there {
                    return Ok::<_, Error>(None);
                }
                // A drive that isn't plugged in must not lose a library's history: every file has to be gone from a
                // folder of the library that is there and not empty.
                let mut files = tx.prepare(
                    "SELECT f.path FROM media_files f JOIN items i ON i.id = f.item_id
                     WHERE i.id = ?1 OR i.parent_id = ?1 OR i.parent_id IN (SELECT id FROM items WHERE parent_id = ?1)",
                )?;
                let paths = files.query_map([id], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
                let mut roots = tx.prepare("SELECT path FROM library_folders WHERE library_id = ?1")?;
                let roots = roots.query_map([library], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
                for path in &paths {
                    let file = std::path::Path::new(path.split("#track=").next().unwrap_or(path));
                    let reachable = roots.iter().any(|root| {
                        file.starts_with(root) && std::fs::read_dir(root).is_ok_and(|mut d| d.next().is_some())
                    });
                    if !file.is_absolute() || file.symlink_metadata().is_ok() || !reachable {
                        return Ok(None);
                    }
                }
                tx.execute(
                    "DELETE FROM items_search WHERE rowid IN (SELECT id FROM items WHERE id = ?1 OR parent_id = ?1
                              OR parent_id IN (SELECT id FROM items WHERE parent_id = ?1))",
                    [id],
                )?;
                tx.execute("DELETE FROM items WHERE id = ?1", [id])?;
                Ok(Some(library))
            })
            .await?;
        if let Some(library) = removed {
            self.core.tell(wms_core::Change::Items { library });
            self.removed.notify_one();
        }
        Ok(removed.is_some())
    }

    /// Shows every problem the health page was told to leave alone.
    pub async fn health_bring_back_all(&self) -> Result<(), Error> {
        self.db
            .write(|tx| {
                tx.execute("DELETE FROM health_aside", [])?;
                Ok(())
            })
            .await
    }

    /// The file a title's details are read from, when it has one that is there.
    pub async fn first_file(&self, item: i64) -> Result<std::path::PathBuf, Error> {
        self.db
            .read(move |c| {
                let path: Option<String> = c
                    .query_row(
                        "SELECT path FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part LIMIT 1",
                        [item],
                        |r| r.get(0),
                    )
                    .optional()?;
                path.map(std::path::PathBuf::from).ok_or(Error::NotFound)
            })
            .await
    }

    /// Keeps what a file's probe said again: its container, codecs, sizes, languages and length, as a scan keeps
    /// them. What a person set stays.
    pub async fn store_probe(&self, item: i64, info: &wms_media::MediaInfo) -> Result<(), Error> {
        let mut draft = crate::scan::store::Draft::default();
        crate::scan::index::apply_probe(&mut draft, info);
        let probe = serde_json::to_string(info).ok();
        let (extra, runtime) = (draft.extra, draft.runtime_ms);
        let library = self
            .db
            .write(move |tx| {
                let (library, text): (i64, String) = tx
                    .query_row("SELECT library_id, extra FROM items WHERE id = ?1", [item], |r| {
                        Ok((r.get(0)?, r.get(1)?))
                    })
                    .optional()?
                    .ok_or(Error::NotFound)?;
                let mut json: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|_| serde_json::json!({}));
                if !json.is_object() {
                    json = serde_json::json!({});
                }
                for (k, v) in extra {
                    json[k] = v;
                }
                tx.execute(
                    "UPDATE items SET extra = ?2, runtime_ms = coalesce(?3, runtime_ms), updated_at = ?4 WHERE id = ?1",
                    params![item, json.to_string(), runtime, crate::now()],
                )?;
                tx.execute(
                    "UPDATE media_files SET probe = ?2, probed_by = 'ffprobe', unread = NULL WHERE item_id = ?1 AND part =
                       (SELECT min(part) FROM media_files WHERE item_id = ?1 AND missing = 0)",
                    params![item, probe],
                )?;
                Ok::<_, Error>(library)
            })
            .await?;
        self.core.tell(wms_core::Change::Items { library });
        Ok(())
    }
}
