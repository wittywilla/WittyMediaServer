// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Backups and restores of a server with areas of the database besides the core's, each with a search index: every
//! area's tables come back, the index is filled again, a newer area is refused and an older one is brought forward.
//!
//! The test areas keep tables under names a backup already classifies (`markers`, `logos`), as a table it doesn't know
//! isn't carried.

use std::{fs, path::Path};

use wms_backup::{Error, Folders, Hooks, NEVER_TABLES, Options, StageOptions};
use wms_db::{
    Area,
    rusqlite::{Connection, types::Value},
};

/// An area whose search index keeps its own copy of what it finds: it is rebuilt from the table without any help.
const MARKERS: &[&str] = &[
    "CREATE TABLE markers (id INTEGER PRIMARY KEY, body TEXT NOT NULL) STRICT;
     CREATE VIRTUAL TABLE markers_search USING fts5 (body, content='markers', content_rowid='id');",
    "ALTER TABLE markers ADD COLUMN shelf TEXT NOT NULL DEFAULT 'loose';",
];
/// The same area as it was before its second step.
const MARKERS_OLD: &[&str] = &[MARKERS[0]];

/// An area whose search index keeps nothing of its own, as the library's: the area fills it again.
const LOGOS: &[&str] = &["CREATE TABLE logos (id INTEGER PRIMARY KEY, name TEXT NOT NULL) STRICT;
     CREATE VIRTUAL TABLE logos_search USING fts5 (name, content='', contentless_delete=1);"];

fn fill_logos(c: &Connection) -> Result<(), wms_db::rusqlite::Error> {
    c.execute("DELETE FROM logos_search", [])?;
    c.execute("INSERT INTO logos_search (rowid, name) SELECT id, name FROM logos", [])?;
    Ok(())
}

fn markers() -> Area {
    Area::new("markers", MARKERS)
}
fn markers_old() -> Area {
    Area::new("markers", MARKERS_OLD)
}
fn logos() -> Area {
    Area::new("logos", LOGOS).rebuilt_by(fill_logos)
}
fn all() -> Vec<Area> {
    vec![wms_db::core_area(), markers(), logos()]
}

/// A data folder of a server that knows these areas: an account and a library in the core's tables, and rows and
/// search entries in the others.
fn server(root: &Path, name: &str, areas: &[Area], words: &[&str]) -> Folders {
    let data = root.join(name);
    drop(wms_db::Db::open(&data).expect("database"));
    wms_db::bring_up(&data, areas).expect("areas");
    let c = Connection::open(data.join(wms_db::FILE)).expect("open");
    c.execute(
        "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES (?1, ?1, 'admin', '', 1)",
        [name],
    )
    .expect("admin");
    c.execute("INSERT INTO libraries (name, kind, created_at) VALUES (?1, 'films', 1)", [name]).expect("library");
    for (n, word) in words.iter().enumerate() {
        c.execute("INSERT INTO markers (id, body) VALUES (?1, ?2)", (n as i64 + 1, format!("a {word} by the sea")))
            .expect("marker");
        c.execute(
            "INSERT INTO markers_search (rowid, body) SELECT id, body FROM markers WHERE id = ?1",
            [n as i64 + 1],
        )
        .expect("indexed");
        if areas.iter().any(|a| a.name == "logos") {
            c.execute("INSERT INTO logos (id, name) VALUES (?1, ?2)", (n as i64 + 1, format!("{word} logo")))
                .expect("logo");
            c.execute("INSERT INTO logos_search (rowid, name) VALUES (?1, ?2)", (n as i64 + 1, format!("{word} logo")))
                .expect("indexed");
        }
    }
    drop(c);
    Folders::new(&data)
}

fn connect(f: &Folders) -> Connection {
    Connection::open(f.data.join(wms_db::FILE)).expect("open")
}

/// Every row of a table as text, in a fixed order.
fn dump(c: &Connection, table: &str) -> Vec<String> {
    let mut q = c.prepare(&format!("SELECT * FROM \"{table}\"")).expect("prepare");
    let n = q.column_count();
    let mut rows: Vec<String> = q
        .query_map([], |r| {
            Ok((0..n).map(|i| format!("{:?}", r.get::<_, Value>(i).expect("value"))).collect::<Vec<_>>().join("|"))
        })
        .expect("query")
        .map(|r| r.expect("row"))
        .collect();
    rows.sort();
    rows
}

/// The ordinary tables, other than what no backup carries and the search indexes.
fn carried_tables(c: &Connection) -> Vec<String> {
    let mut q = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND sql NOT LIKE 'CREATE VIRTUAL%' ORDER BY name")
        .expect("prepare");
    let all: Vec<String> = q.query_map([], |r| r.get(0)).expect("query").map(|r| r.expect("name")).collect();
    all.into_iter()
        .filter(|t| !NEVER_TABLES.contains(&t.as_str()) && !t.starts_with("sqlite_"))
        .filter(|t| !t.starts_with("markers_search_") && !t.starts_with("logos_search_"))
        // Settings are cleaned on the way in: those that name a place on the old machine are dropped.
        .filter(|t| t != "settings")
        .collect()
}

fn found(c: &Connection, index: &str, word: &str) -> Vec<i64> {
    let mut q =
        c.prepare(&format!("SELECT rowid FROM {index} WHERE {index} MATCH ?1 ORDER BY rowid")).expect("prepare");
    q.query_map([word], |r| r.get(0)).expect("query").map(|r| r.expect("rowid")).collect()
}

fn steps(c: &Connection, area: &str) -> i64 {
    c.query_row("SELECT coalesce(max(step), 0) FROM migrations WHERE area = ?1", [area], |r| r.get(0)).expect("steps")
}

fn make(f: &Folders) -> std::path::PathBuf {
    let options = Options {
        folders: Some(f.clone()),
        parts: wms_backup::default_parts().iter().map(|s| (*s).into()).collect(),
        password: Some("correct horse".into()),
        server_version: "0.10.0-test".into(),
        ..Options::default()
    };
    wms_backup::create(options).expect("created").0
}

fn inspect(archive: &Path, target: &Folders, areas: &[Area]) -> Result<wms_backup::Inspection, Error> {
    wms_backup::inspect(archive, Some("correct horse"), target, areas, &Hooks::default())
}

fn restore(archive: &Path, target: &Folders, areas: &[Area]) -> wms_backup::RestoreResult {
    let inn = inspect(archive, target, areas).expect("inspected");
    let parts = inn.parts.iter().map(|p| p.id.clone()).collect();
    inn.stage(target, &StageOptions { parts, hooks: Hooks::default() }).expect("staged");
    drop(inn);
    wms_backup::apply(target).expect("something was waiting")
}

#[test]
fn every_area_comes_back_with_its_search_index_filled() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", &all(), &["lighthouse", "harbour", "dunes"]);
    let b = server(dir.path(), "b", &all(), &["meadow"]);
    let before = connect(&a);
    assert_eq!(found(&before, "markers_search", "lighthouse"), [1]);
    assert_eq!(found(&before, "logos_search", "harbour"), [2]);

    let archive = make(&a);
    let result = restore(&archive, &b, &all());
    assert!(result.ok, "{}", result.error);

    let after = connect(&b);
    let tables = carried_tables(&before);
    assert!(tables.iter().any(|t| t == "markers") && tables.iter().any(|t| t == "logos"), "{tables:?}");
    for table in &tables {
        // The restored account has the same name as the one the other server had, whatever else it held.
        assert_eq!(dump(&after, table), dump(&before, table), "the rows of {table}");
    }
    assert_eq!(found(&after, "markers_search", "lighthouse"), [1], "an index that keeps the text");
    assert_eq!(found(&after, "markers_search", "meadow"), Vec::<i64>::new(), "what was there before is gone");
    assert_eq!(found(&after, "logos_search", "harbour"), [2], "an index the area fills");
    assert_eq!(found(&after, "logos_search", "dunes"), [3]);
    for area in ["core", "markers", "logos"] {
        assert_eq!(steps(&after, area), steps(&before, area), "{area}");
    }
}

#[test]
fn a_backup_with_an_area_this_server_lacks_or_has_fewer_steps_of_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", &all(), &["lighthouse"]);
    let archive = make(&a);
    let b = server(dir.path(), "b", &[wms_db::core_area()], &[]);
    let refusal = |areas: &[Area]| match inspect(&archive, &b, areas) {
        Err(e @ Error::Refused { .. }) => e.to_string(),
        Err(other) => panic!("not a refusal: {other}"),
        Ok(_) => panic!("it was accepted"),
    };
    // An area it has never heard of.
    let lacks = refusal(&[wms_db::core_area(), markers()]);
    assert!(
        lacks.contains("logos") && lacks.contains("doesn't know") && lacks.contains("Update this server"),
        "{lacks}"
    );
    // An area it knows only up to an earlier step.
    let behind = refusal(&[wms_db::core_area(), markers_old(), logos()]);
    assert!(behind.contains("markers") && behind.contains("newer version"), "{behind}");
    // Knowing everything, it is accepted, and nothing is older.
    assert!(!inspect(&archive, &b, &all()).expect("known").older);
}

#[test]
fn an_older_area_is_brought_forward_over_the_restored_rows() {
    let dir = tempfile::tempdir().expect("dir");
    let old = [wms_db::core_area(), markers_old()];
    let a = server(dir.path(), "a", &old, &["lighthouse", "harbour"]);
    let b = server(dir.path(), "b", &[wms_db::core_area(), markers()], &["meadow"]);
    let archive = make(&a);
    let inn = inspect(&archive, &b, &[wms_db::core_area(), markers()]).expect("an older one is accepted");
    assert!(inn.older, "it says the backup is older");
    drop(inn);

    let result = restore(&archive, &b, &[wms_db::core_area(), markers()]);
    assert!(result.ok, "{}", result.error);
    let after = connect(&b);
    assert_eq!(steps(&after, "markers"), 2, "the second step ran");
    assert_eq!(dump(&after, "markers").len(), 2);
    let shelves: Vec<String> = after
        .prepare("SELECT shelf FROM markers ORDER BY id")
        .expect("prepare")
        .query_map([], |r| r.get(0))
        .expect("query")
        .map(|r| r.expect("shelf"))
        .collect();
    assert_eq!(shelves, ["loose", "loose"], "the new column has what the step gave it");
    assert_eq!(found(&after, "markers_search", "harbour"), [2]);
}

#[test]
fn a_backup_made_before_an_area_existed_leaves_that_area_empty() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", &[wms_db::core_area()], &[]);
    let b = server(dir.path(), "b", &all(), &["meadow"]);
    let archive = make(&a);
    let result = restore(&archive, &b, &all());
    assert!(result.ok, "{}", result.error);
    let after = connect(&b);
    assert_eq!(steps(&after, "markers"), 2, "the area is there, at its newest");
    assert!(dump(&after, "markers").is_empty());
    assert!(found(&after, "markers_search", "meadow").is_empty());
}

#[test]
fn the_working_copy_leaves_out_the_indexes_and_what_they_keep_inside() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", &all(), &["lighthouse"]);
    let target = dir.path().join("out");
    fs::create_dir_all(&target).expect("out");
    // A sealed archive can't be read here, so look at one made without a password.
    let plain = {
        let options = Options {
            folders: Some(a.clone()),
            parts: wms_backup::default_parts().iter().map(|s| (*s).into()).collect(),
            server_version: "0.10.0-test".into(),
            ..Options::default()
        };
        wms_backup::create(options).expect("created").0
    };
    let mut zip = zip::ZipArchive::new(fs::File::open(&plain).expect("open")).expect("zip");
    let mut db = zip.by_name("database/server.db").expect("the database");
    let raw = target.join("server.db");
    std::io::copy(&mut db, &mut fs::File::create(&raw).expect("create")).expect("copy");
    let c = Connection::open(&raw).expect("open");
    let virtual_tables: i64 = c
        .query_row("SELECT count(*) FROM sqlite_master WHERE sql LIKE 'CREATE VIRTUAL%'", [], |r| r.get(0))
        .expect("count");
    assert_eq!(virtual_tables, 0, "no search index in the archive");
    let shadows: i64 = c
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name LIKE 'markers_search%' OR name LIKE 'logos_search%'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(shadows, 0, "and none of what it keeps inside");
}

/// The library's conversion tables, as far as a backup looks into them.
const CONVERT: &[&str] = &["CREATE TABLE convert_config (key TEXT NOT NULL PRIMARY KEY, json TEXT NOT NULL) STRICT;
     CREATE TABLE convert_manager (id INTEGER PRIMARY KEY, link TEXT NOT NULL, api_key TEXT NOT NULL) STRICT;"];

#[test]
fn without_a_password_the_transcode_manager_and_automatic_conversion_are_not_taken() {
    let dir = tempfile::tempdir().expect("dir");
    let areas = [wms_db::core_area(), markers(), Area::new("convert", CONVERT)];
    let a = server(dir.path(), "a", &areas, &["lighthouse"]);
    connect(&a)
        .execute_batch(
            r#"INSERT INTO convert_manager VALUES (1, '{"enabled":true,"url":"http://manager.lan:8266"}', 'its-key');
               INSERT INTO convert_config VALUES ('settings', '{"enabled":true}'),
                 ('rule:1', '{"libraryId":1,"auto":true,"allowWrites":true}'),
                 ('rule:2', '{"libraryId":2,"auto":false,"allowWrites":false}');"#,
        )
        .expect("rows");
    let options = |password: Option<&str>| Options {
        folders: Some(a.clone()),
        parts: wms_backup::default_parts().iter().map(|s| (*s).into()).collect(),
        password: password.map(Into::into),
        server_version: "0.10.0-test".into(),
        ..Options::default()
    };
    let rows = |f: &Folders, table: &str| dump(&connect(f), table);

    // With a password, everything comes back as it was.
    let kept = server(dir.path(), "kept", &areas, &[]);
    let archive = wms_backup::create(options(Some("correct horse"))).expect("created").0;
    assert!(restore(&archive, &kept, &areas).ok);
    for table in ["convert_manager", "convert_config"] {
        assert_eq!(rows(&kept, table), rows(&a, table), "{table}");
    }

    // Without one, the key isn't even in the file, and the restore says what it left out.
    let plain = server(dir.path(), "plain", &areas, &[]);
    let archive = wms_backup::create(options(None)).expect("created").0;
    let inn = wms_backup::inspect(&archive, None, &plain, &areas, &Hooks::default()).expect("inspected");
    let dropped = inn.dropped.join("\n");
    assert!(dropped.contains("transcode manager") && dropped.contains("convert new files"), "{dropped}");
    let parts = inn.parts.iter().map(|p| p.id.clone()).collect();
    inn.stage(&plain, &StageOptions { parts, hooks: Hooks::default() }).expect("staged");
    drop(inn);
    assert!(wms_backup::apply(&plain).expect("something was waiting").ok);
    assert!(rows(&plain, "convert_manager").is_empty());
    let config = rows(&plain, "convert_config").join("\n");
    assert!(
        !config.contains("true,\"allowWrites\"") && config.contains(r#"\"auto\":false,\"allowWrites\":false"#),
        "{config}"
    );
    assert!(config.contains(r#"{\"enabled\":true}"#), "how conversions run stays: {config}");
}
