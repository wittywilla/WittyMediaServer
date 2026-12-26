// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Reads the data of an earlier (Go) WittyMediaServer: `wms.db` in the data folder.
//!
//! The old files are only ever read. They are copied into a folder of this server's own, the copy is put together with
//! its journal there, and everything is read from the copy. Only the columns named in [`READS`] can be read, none of
//! which holds a password, a token or a key, and a column or table an older beta didn't have reads as nothing.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};

use wms_db::rusqlite::{Connection, config::DbConfig};

use super::database::{Cells, File};
use super::{MOST_KEPT, MOST_PEOPLE, Unread};

/// The old database's name in the data folder.
const OLD: &str = "wms.db";

/// The settings looked at, by their old names. No key or secret is among them.
const SETTINGS: &[&str] = &[
    "serverName",
    "brandName",
    "brandColouring",
    "brandSpans",
    "brandMark",
    "kidsManagedBy",
    "ratingCountry",
    "loginStyle",
    "profilesRemote",
    "pairRequirePin",
    "uiLanguage",
    "timeZone",
    "legalOwnerNotice",
    "legalOwnerContact",
    "saveMetadata",
    "saveWittyinfo",
    "noPoster",
    "libraryGrouping",
    "updateCheck",
    "uploads",
    "uploadMaxMb",
    "uploadAccountMb",
    "shareLinks",
    "lanDiscovery",
];

const READS: &[(&str, &[&str])] = &[
    ("settings", &["key", "value"]),
    ("users", &["id", "name", "is_admin", "kind", "restrictions", "display_name", "show_username"]),
    ("libraries", &["id", "name", "type"]),
    ("library_paths", &["id", "library_id", "path"]),
    (
        "items",
        &[
            "id",
            "library_id",
            "kind",
            "path",
            "title",
            "sort_title",
            "year",
            "overview",
            "tagline",
            "genres",
            "rating",
            "content_rating",
            "studio",
            "poster",
            "backdrop",
            "provider",
            "provider_id",
            "show_id",
            "season",
            "episode",
            "artist",
            "album",
            "missing",
        ],
    ),
    (
        "shows",
        &[
            "id",
            "library_id",
            "path",
            "title",
            "sort_title",
            "year",
            "overview",
            "genres",
            "rating",
            "content_rating",
            "network",
            "status",
            "poster",
            "backdrop",
            "provider",
            "provider_id",
        ],
    ),
    ("progress", &["user_id", "item_id", "position_sec", "watched", "updated_at"]),
    ("item_reactions", &["user_id", "item_id", "value"]),
    ("item_edits", &["item_id", "field"]),
    ("title_meta", &["target", "target_id", "locks", "sources", "director", "edition", "tags", "banner", "logo"]),
    ("collections", &["id", "owner_id", "name", "kind", "shared", "system"]),
    ("collection_items", &["collection_id", "item_id"]),
    ("collection_shows", &["collection_id", "show_id"]),
];

/// The longest a list of an account's limits is read.
const LONGEST_LIMITS: usize = 1 << 20;

/// Someone who could sign in to the old server.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OldPerson {
    /// Their number there.
    pub id: i64,
    /// The name they signed in with.
    pub name: String,
    /// What to call them.
    pub display_name: String,
    /// Whether they ran the server.
    pub admin: bool,
    /// `adult`, `kids` or `guest`.
    pub kind: String,
    pub(super) show_username: bool,
    pub(super) restrictions: String,
}

/// A library of the old server.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OldLibrary {
    /// Its number there.
    pub id: i64,
    /// Its name.
    pub name: String,
    /// Its kind, by its old word.
    pub kind: String,
    /// The folders it came from.
    pub folders: Vec<String>,
}

/// A film, episode, song or whatever else had a row of its own, or a show.
#[derive(Debug, Clone, Default)]
pub(super) struct OldTitle {
    pub id: i64,
    pub is_show: bool,
    pub library: i64,
    /// `video`, `dvd-folder`, `audio` and so on; `show` for a show.
    pub kind: String,
    pub path: String,
    /// Fields by the names the editor has here: `title`, `year`, `overview` and so on. Empty ones are left out.
    pub fields: BTreeMap<&'static str, String>,
    pub provider: String,
    pub provider_id: String,
    pub show: Option<i64>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub artist: String,
    pub album: String,
    /// Fields a person locked or changed by hand.
    pub locked: BTreeSet<String>,
    pub edited: BTreeSet<String>,
}

pub(super) struct OldList {
    pub owner: i64,
    pub name: String,
    pub shared: bool,
    pub watch_later: bool,
    pub items: Vec<i64>,
    pub shows: Vec<i64>,
}

/// What the old database says, once read.
#[derive(Default)]
pub struct OldServer {
    /// The settings that may have a match here, by their old names.
    pub settings: BTreeMap<String, String>,
    /// Who could sign in.
    pub people: Vec<OldPerson>,
    /// The libraries.
    pub libraries: Vec<OldLibrary>,
    pub(super) titles: Vec<OldTitle>,
    /// Person, item, seconds in, watched, when.
    pub(super) progress: Vec<(i64, i64, f64, bool, i64)>,
    pub(super) reactions: Vec<(i64, i64, i64)>,
    pub(super) lists: Vec<OldList>,
    /// Lists made from a rule, which stay behind.
    pub smart_lists: usize,
}

impl std::fmt::Debug for OldServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OldServer").finish_non_exhaustive()
    }
}

impl OldServer {
    /// How many films, shows, episodes, songs and other titles it holds.
    pub fn title_count(&self) -> usize {
        self.titles.len()
    }
}

/// The old database in a data folder, when there is one.
pub fn old_database(data: &Path) -> Option<PathBuf> {
    Some(data.join(OLD)).filter(|p| p.is_file())
}

/// The port the old server's settings file names.
pub fn old_port(data: &Path) -> Option<u16> {
    let text = std::fs::read_to_string(data.join("settings.ini")).ok()?;
    text.lines().find_map(|line| {
        let (key, value) = line.trim_start_matches('\u{feff}').split_once('=')?;
        let value = value.split(['#', ';']).next()?.trim();
        key.trim().eq_ignore_ascii_case("port").then(|| value.parse().ok().filter(|p| *p > 0)).flatten()
    })
}

/// Makes a whole copy of the old database in `into`, a folder of this server's own, which is emptied first. The old
/// files are only read. A damaged database is refused.
fn copy_old(data: &Path, into: &Path) -> Result<PathBuf, Unread> {
    let io = |_: std::io::Error| Unread::Broken;
    let sql = |_: wms_db::rusqlite::Error| Unread::Broken;
    if into.exists() {
        std::fs::remove_dir_all(into).map_err(io)?;
    }
    wms_db::prepare_folder(into).map_err(|_| Unread::Broken)?;
    let copy = into.join(OLD);
    std::fs::copy(data.join(OLD), &copy).map_err(io)?;
    // What the old server hadn't put into the database yet.
    let journal = data.join(format!("{OLD}-wal"));
    if journal.is_file() {
        std::fs::copy(journal, into.join(format!("{OLD}-wal"))).map_err(io)?;
    }
    // Copying keeps the old file's permissions, and the copy is written to.
    #[cfg(unix)]
    for file in [copy.clone(), into.join(format!("{OLD}-wal"))] {
        if file.is_file() {
            std::fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).map_err(io)?;
        }
    }
    let c = Connection::open(&copy).map_err(sql)?;
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_TRUSTED_SCHEMA, false).map_err(sql)?;
    c.set_db_config(DbConfig::SQLITE_DBCONFIG_ENABLE_TRIGGER, false).map_err(sql)?;
    let mode: String = c.query_row("PRAGMA journal_mode = DELETE", [], |r| r.get(0)).map_err(sql)?;
    let sound: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0)).map_err(sql)?;
    if mode != "delete" || sound != "ok" {
        return Err(Unread::Broken);
    }
    c.close().map_err(|_| Unread::Broken)?;
    Ok(copy)
}

/// Copies the old database of `data` into `into` and reads the copy.
pub fn read_old(data: &Path, into: &Path) -> Result<(OldServer, PathBuf), Unread> {
    let copy = copy_old(data, into)?;
    let old = read(File::open_with(&copy, READS)?)?;
    Ok((old, copy))
}

/// Writes a ZIP of the copy of the old database, with the old server's settings files beside it in the data folder.
pub fn pack_old(data: &Path, copy: &Path, to: &Path) -> std::io::Result<()> {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(to)?);
    let options = zip::write::SimpleFileOptions::default().large_file(true);
    zip.start_file(OLD, options).map_err(std::io::Error::other)?;
    std::io::copy(&mut std::fs::File::open(copy)?, &mut zip)?;
    for name in ["settings.ini", "wms.json"] {
        let file = data.join(name);
        // A link could name any file the server may read.
        if file.symlink_metadata().is_ok_and(|m| m.is_file()) {
            zip.start_file(name, options).map_err(std::io::Error::other)?;
            zip.write_all(&std::fs::read(file)?)?;
        }
    }
    zip.finish().map_err(std::io::Error::other)?;
    Ok(())
}

fn put(fields: &mut BTreeMap<&'static str, String>, name: &'static str, value: String) {
    if !value.trim().is_empty() {
        fields.insert(name, value);
    }
}

fn read(mut file: File) -> Result<OldServer, Unread> {
    if !file.has("users") || !file.has("libraries") || !file.has("items") {
        return Err(Unread::Unknown);
    }
    let mut old = OldServer::default();
    let mut text = 0usize;
    file.each("settings", &["key", "value"], "", |r| {
        let key = r.text(0);
        if SETTINGS.contains(&key.as_str()) {
            old.settings.insert(key, r.text(1));
        }
        Ok(())
    })?;
    let columns = ["id", "name", "is_admin", "kind", "restrictions", "display_name", "show_username"];
    file.each("users", &columns, "", |r| {
        if old.people.len() >= MOST_PEOPLE {
            return Err(Unread::TooMuch);
        }
        old.people.push(OldPerson {
            id: r.whole(0).unwrap_or_default(),
            name: r.text(1),
            admin: r.yes(2),
            kind: r.text(3),
            restrictions: r.long_text(4, LONGEST_LIMITS),
            display_name: r.text(5),
            show_username: r.yes(6),
        });
        Ok(())
    })?;
    file.each("libraries", &["id", "name", "type"], "", |r| {
        if old.libraries.len() >= MOST_PEOPLE {
            return Err(Unread::TooMuch);
        }
        let library =
            OldLibrary { id: r.whole(0).unwrap_or_default(), name: r.text(1), kind: r.text(2), folders: Vec::new() };
        old.libraries.push(library);
        Ok(())
    })?;
    let mut paths = Vec::new();
    file.each("library_paths", &["id", "library_id", "path"], "", |r| {
        if paths.len() >= 4 * MOST_PEOPLE {
            return Err(Unread::TooMuch);
        }
        paths.push((r.whole(0), r.whole(1), r.text(2)));
        Ok(())
    })?;
    paths.sort_by_key(|p| p.0);
    for (_, library, path) in paths {
        if let Some(l) = old.libraries.iter_mut().find(|l| Some(l.id) == library) {
            l.folders.push(path);
        }
    }

    let mut held = |title: &OldTitle| {
        text += title.path.len() + title.fields.values().map(String::len).sum::<usize>();
        if text > 8 * super::MOST_TEXT { Err(Unread::TooMuch) } else { Ok(()) }
    };
    let columns = [
        "id",
        "library_id",
        "kind",
        "path",
        "title",
        "sort_title",
        "year",
        "overview",
        "tagline",
        "genres",
        "rating",
        "content_rating",
        "studio",
        "poster",
        "backdrop",
        "provider",
        "provider_id",
        "show_id",
        "season",
        "episode",
        "artist",
        "album",
        "missing",
    ];
    file.each("items", &columns, "", |r| {
        if r.yes(22) {
            return Ok(());
        }
        if old.titles.len() >= MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        let mut fields = BTreeMap::new();
        put(&mut fields, "title", r.text(4));
        put(&mut fields, "sortTitle", r.text(5));
        put(&mut fields, "year", number(r, 6));
        put(&mut fields, "overview", r.text(7));
        put(&mut fields, "tagline", r.text(8));
        put(&mut fields, "genres", r.text(9));
        put(&mut fields, "rating", number(r, 10));
        put(&mut fields, "contentRating", r.text(11));
        put(&mut fields, "studios", r.text(12));
        put(&mut fields, "poster", r.text(13));
        put(&mut fields, "backdrop", r.text(14));
        let title = OldTitle {
            id: r.whole(0).unwrap_or_default(),
            library: r.whole(1).unwrap_or_default(),
            kind: r.text(2),
            path: r.text(3),
            fields,
            provider: r.text(15),
            provider_id: r.text(16),
            show: r.whole(17),
            season: r.whole(18),
            episode: r.whole(19),
            artist: r.text(20),
            album: r.text(21),
            ..OldTitle::default()
        };
        held(&title)?;
        old.titles.push(title);
        Ok(())
    })?;
    let columns = [
        "id",
        "library_id",
        "path",
        "title",
        "sort_title",
        "year",
        "overview",
        "genres",
        "rating",
        "content_rating",
        "network",
        "status",
        "poster",
        "backdrop",
        "provider",
        "provider_id",
    ];
    file.each("shows", &columns, "", |r| {
        if old.titles.len() >= MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        let mut fields = BTreeMap::new();
        put(&mut fields, "title", r.text(3));
        put(&mut fields, "sortTitle", r.text(4));
        put(&mut fields, "year", number(r, 5));
        put(&mut fields, "overview", r.text(6));
        put(&mut fields, "genres", r.text(7));
        put(&mut fields, "rating", number(r, 8));
        put(&mut fields, "contentRating", r.text(9));
        put(&mut fields, "network", r.text(10));
        put(&mut fields, "status", r.text(11));
        put(&mut fields, "poster", r.text(12));
        put(&mut fields, "backdrop", r.text(13));
        let title = OldTitle {
            id: r.whole(0).unwrap_or_default(),
            is_show: true,
            library: r.whole(1).unwrap_or_default(),
            kind: "show".into(),
            path: r.text(2),
            fields,
            provider: r.text(14),
            provider_id: r.text(15),
            ..OldTitle::default()
        };
        held(&title)?;
        old.titles.push(title);
        Ok(())
    })?;

    let at: HashMap<(bool, i64), usize> = old.titles.iter().enumerate().map(|(i, t)| ((t.is_show, t.id), i)).collect();
    file.each(
        "title_meta",
        &["target", "target_id", "locks", "sources", "director", "edition", "tags", "banner", "logo"],
        "",
        |r| {
            let Some(&i) = at.get(&(r.text(0) == "show", r.whole(1).unwrap_or_default())) else { return Ok(()) };
            let title = &mut old.titles[i];
            title.locked.extend(r.text(2).split('|').filter(|f| !f.is_empty()).map(str::to_owned));
            if let Some(serde_json::Value::Object(sources)) = r.json(3) {
                title.edited.extend(sources.into_iter().filter(|(_, s)| s == "you").map(|(f, _)| f));
            }
            for (column, name) in [(4, "director"), (5, "edition"), (6, "tags"), (7, "banner"), (8, "logo")] {
                put(&mut title.fields, name, r.text(column));
            }
            Ok(())
        },
    )?;
    file.each("item_edits", &["item_id", "field"], "", |r| {
        if let Some(&i) = at.get(&(false, r.whole(0).unwrap_or_default())) {
            old.titles[i].locked.insert(r.text(1));
        }
        Ok(())
    })?;
    file.each("progress", &["user_id", "item_id", "position_sec", "watched", "updated_at"], "", |r| {
        if old.progress.len() >= MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        let (Some(person), Some(item)) = (r.whole(0), r.whole(1)) else { return Ok(()) };
        old.progress.push((person, item, r.real(2).unwrap_or_default(), r.yes(3), r.whole(4).unwrap_or_default()));
        Ok(())
    })?;
    file.each("item_reactions", &["user_id", "item_id", "value"], "", |r| {
        if old.reactions.len() >= MOST_KEPT {
            return Err(Unread::TooMuch);
        }
        let (Some(person), Some(item)) = (r.whole(0), r.whole(1)) else { return Ok(()) };
        old.reactions.push((person, item, r.whole(2).unwrap_or_default().signum()));
        Ok(())
    })?;
    let mut lists = BTreeMap::new();
    file.each("collections", &["id", "owner_id", "name", "kind", "shared", "system"], "", |r| {
        if r.text(3) == "smart" {
            old.smart_lists += 1;
            return Ok(());
        }
        let system = r.text(5);
        if lists.len() >= super::MOST_LISTS || !(system.is_empty() || system == "watchlater") {
            return Ok(());
        }
        let list = OldList {
            owner: r.whole(1).unwrap_or_default(),
            name: r.text(2),
            shared: r.yes(4),
            watch_later: system == "watchlater",
            items: Vec::new(),
            shows: Vec::new(),
        };
        lists.insert(r.whole(0).unwrap_or_default(), list);
        Ok(())
    })?;
    let mut listed = 0;
    for (table, column, shows) in [("collection_items", "item_id", false), ("collection_shows", "show_id", true)] {
        file.each(table, &["collection_id", column], "", |r| {
            listed += 1;
            if listed > MOST_KEPT {
                return Err(Unread::TooMuch);
            }
            if let Some(list) = lists.get_mut(&r.whole(0).unwrap_or_default()) {
                let ids = if shows { &mut list.shows } else { &mut list.items };
                ids.push(r.whole(1).unwrap_or_default());
            }
            Ok(())
        })?;
    }
    old.lists = lists.into_values().collect();
    Ok(old)
}

/// A number as the editor writes it, or nothing for none and 0.
fn number(r: &Cells<'_, '_>, at: usize) -> String {
    r.real(at).filter(|n| *n > 0.0).map(|n| n.to_string()).unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// The tables of each old release that is read, as that release made them.
    const RELEASES: [(&str, &str); 3] = [
        ("0.8.3", include_str!("go_fixtures/0.8.3.sql")),
        ("0.9.0", include_str!("go_fixtures/0.9.0.sql")),
        ("0.9.5", include_str!("go_fixtures/0.9.5.sql")),
    ];

    const ROWS: &str = r#"
        INSERT INTO settings (key, value) VALUES ('serverName', 'Attic'), ('tmdbKey', 'made-up');
        INSERT INTO users (id, name, password_hash, created_at, is_admin, kind, restrictions) VALUES
            (1, 'ada', 'not-a-hash', 0, 1, 'adult', ''), (2, 'kim', 'not-a-hash', 0, 0, 'kids', '{"maxAge":12}');
        INSERT INTO libraries (id, name, type, created_at) VALUES (1, 'Movies', 'movies', 0);
        INSERT INTO library_paths (id, library_id, path) VALUES (1, 1, '/old/movies');
        INSERT INTO items (id, library_id, kind, path, title, sort_title, year, added_at, updated_at)
            VALUES (1, 1, 'video', '/old/movies/The Quiet Harbor (2001).mp4', 'The Quiet Harbor', 'quiet harbor', 2001, 0, 0);
        INSERT INTO item_edits (item_id, field) VALUES (1, 'title');
        INSERT INTO progress (user_id, item_id, position_sec, duration_sec, watched, updated_at) VALUES (2, 1, 61.5, 600, 0, 1700000000);
        INSERT INTO item_reactions (user_id, item_id, value, created_at) VALUES (2, 1, 1, 0);
        INSERT INTO collections (id, owner_id, name, shared, created_at, updated_at) VALUES (1, 1, 'Rainy days', 1, 0, 0);
        INSERT INTO collection_items (collection_id, item_id, added_at) VALUES (1, 1, 0);
    "#;

    /// Every file of the folder, with its bytes and when it was changed.
    fn all(data: &Path) -> Vec<(PathBuf, Vec<u8>, std::time::SystemTime)> {
        let mut all: Vec<_> = std::fs::read_dir(data)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_file())
            .map(|p| (p.clone(), std::fs::read(&p).unwrap(), p.metadata().unwrap().modified().unwrap()))
            .collect();
        all.sort();
        all
    }

    fn made(data: &Path, schema: &str) {
        let c = Connection::open(data.join(OLD)).unwrap();
        c.execute_batch(schema).unwrap();
        c.execute_batch(ROWS).unwrap();
    }

    #[test]
    fn each_old_release_is_read_and_its_files_stay_as_they_were() {
        for (release, schema) in RELEASES {
            let dir = tempfile::tempdir().unwrap();
            let data = dir.path();
            made(data, schema);
            std::fs::write(data.join("settings.ini"), "port = 8200\n").unwrap();
            let before = all(data);
            let (old, copy) = read_old(data, &data.join("from-go")).unwrap();
            pack_old(data, &copy, &data.join("from-go").join("old-data.zip")).unwrap();
            assert_eq!(old.people.len(), 2, "{release}");
            assert_eq!(old.title_count(), 1, "{release}");
            assert_eq!(old.libraries[0].folders, ["/old/movies"], "{release}");
            assert_eq!(old.progress.len(), 1, "{release}");
            assert_eq!((old.reactions.len(), old.lists.len()), (1, 1), "{release}");
            assert!(old.titles[0].edited.contains("title"), "{release}");
            assert_eq!(old.settings.len(), 1, "{release}: nothing is read that isn't asked for");
            assert_eq!(old_port(data), Some(8200));
            assert_eq!(all(data), before, "{release}");
        }
    }

    #[test]
    fn a_missing_table_is_left_out_and_a_damaged_database_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        assert_eq!(old_database(data), None);
        made(data, RELEASES[2].1);
        Connection::open(data.join(OLD)).unwrap().execute_batch("DROP TABLE progress; DROP TABLE title_meta").unwrap();
        let (old, _) = read_old(data, &data.join("from-go")).unwrap();
        assert!(old.progress.is_empty() && old.people.len() == 2);

        // Cut off halfway.
        let whole = std::fs::read(data.join(OLD)).unwrap();
        std::fs::write(data.join(OLD), &whole[..whole.len() / 2]).unwrap();
        let before = all(data);
        assert!(read_old(data, &data.join("from-go")).is_err());
        assert_eq!(all(data), before);
        std::fs::write(data.join(OLD), "not a database at all").unwrap();
        assert!(read_old(data, &data.join("from-go")).is_err());
    }
}
