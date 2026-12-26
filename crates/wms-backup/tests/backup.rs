// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Backups, restores, refused archives, rollback, undo, pruning, resets and repairs, all in temporary folders.

use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
};

use wms_backup::{Error, Folders, Hooks, NEVER_TABLES, Options, StageOptions, TABLE_PARTS, zipsafe};
use wms_db::rusqlite::Connection;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n and some more picture";
const HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQ$aGFzaGhhc2hoYXNoaGFzaGhhc2hoYXNoaGFzaGhhc2g";

/// A data folder with a database holding two accounts, a library, settings (some of them secrets), a sign-in and files.
fn server(root: &Path, name: &str, admin: &str) -> Folders {
    let data = root.join(name);
    drop(wms_db::Db::open(&data).expect("database"));
    let c = Connection::open(data.join(wms_db::FILE)).expect("open");
    c.execute(
        "INSERT INTO accounts (name, name_key, role, password_hash, created_at, totp_secret, totp_on, recovery_codes) \
         VALUES (?1, ?1, 'admin', ?2, 1, 'SECRETSECRET', 1, '[\"abc\"]')",
        [admin, HASH],
    )
    .expect("admin");
    c.execute(
        "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES ('kid', 'kid', 'kids', '', 1)",
        [],
    )
    .expect("kid");
    c.execute("INSERT INTO libraries (name, kind, created_at) VALUES (?1, 'films', 1)", [format!("{name} films")])
        .expect("library");
    c.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [format!("/media/{name}")])
        .expect("folder");
    for (k, v) in [
        ("server-name", name),
        ("api-key", "TOPSECRET"),
        ("serverId", "the-id"),
        ("serverKey", "a-seed"),
        ("hook-url", "https://u:p@example.org/x?token=abc&a=b"),
        ("remote-access", "true"),
        ("cache-dir", "/elsewhere"),
    ] {
        c.execute("INSERT INTO settings (key, value) VALUES (?1, ?2)", [k, v]).expect("setting");
    }
    c.execute("INSERT INTO sessions (account_id, token_hash, device, created_at, last_seen_at, expires_at) VALUES (1, x'01', 'phone', 1, 1, 9999999999)", []).expect("session");
    drop(c);
    let f = Folders::new(&data);
    fs::create_dir_all(&f.images).expect("images");
    fs::write(f.images.join("poster.png"), PNG).expect("poster");
    fs::create_dir_all(data.join("metadata")).expect("metadata");
    fs::write(data.join("metadata/a.json"), b"{\"title\":\"x\"}").expect("meta");
    f
}

/// The areas of the bare servers these tests make: only the core.
fn areas() -> Vec<wms_db::Area> {
    vec![wms_db::core_area()]
}

fn rows(f: &Folders, sql: &str) -> Vec<String> {
    let c = Connection::open(f.data.join(wms_db::FILE)).expect("open");
    let mut q = c.prepare(sql).expect("prepare");
    q.query_map([], |r| {
        Ok(match r.get::<_, wms_db::rusqlite::types::Value>(0)? {
            wms_db::rusqlite::types::Value::Text(t) => t,
            wms_db::rusqlite::types::Value::Integer(n) => n.to_string(),
            other => format!("{other:?}"),
        })
    })
    .expect("query")
    .map(|r| r.expect("row"))
    .collect()
}

fn make(f: &Folders, password: Option<&str>) -> PathBuf {
    let options = Options {
        folders: Some(f.clone()),
        parts: wms_backup::default_parts().iter().map(|s| (*s).into()).collect(),
        password: password.map(Into::into),
        server_version: "0.10.0-test".into(),
        secret_settings: vec!["hook-url".into()],
        ..Options::default()
    };
    wms_backup::create(options).expect("created").0
}

fn restore(archive: &Path, password: Option<&str>, target: &Folders, parts: &[&str]) -> wms_backup::RestoreResult {
    let inn = wms_backup::inspect(archive, password, target, &areas(), &Hooks::default()).expect("inspected");
    let parts: Vec<String> = if parts.is_empty() {
        inn.parts.iter().map(|p| p.id.clone()).collect()
    } else {
        parts.iter().map(|s| (*s).into()).collect()
    };
    inn.stage(target, &StageOptions { parts, hooks: Hooks::default() }).expect("staged");
    drop(inn);
    wms_backup::apply(target).expect("something was waiting")
}

/// Rewrites an archive: `change` gets each entry and may replace or drop it; `extra` entries are added at the end.
fn rewrite(src: &Path, to: &Path, change: impl Fn(&str, Vec<u8>) -> Option<Vec<u8>>, extra: &[(&str, &[u8])]) {
    let mut zin = ZipArchive::new(fs::File::open(src).expect("open")).expect("zip");
    let mut zout = ZipWriter::new(fs::File::create(to).expect("create"));
    for i in 0..zin.len() {
        let mut file = zin.by_index(i).expect("entry");
        let name = String::from_utf8_lossy(file.name_raw()).into_owned();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).expect("read");
        if let Some(bytes) = change(&name, bytes) {
            zout.start_file(name, SimpleFileOptions::default()).expect("start");
            zout.write_all(&bytes).expect("write");
        }
    }
    for (name, bytes) in extra {
        zout.start_file(*name, SimpleFileOptions::default()).expect("start");
        zout.write_all(bytes).expect("write");
    }
    zout.finish().expect("finish");
}

fn refused(r: Result<wms_backup::Inspection, Error>) -> String {
    match r {
        Err(Error::Refused { .. }) => r.err().map(|e| e.to_string()).unwrap_or_default(),
        Err(other) => panic!("not a refusal: {other}"),
        Ok(_) => panic!("it was accepted"),
    }
}

fn names_in(archive: &Path) -> Vec<String> {
    let mut z = ZipArchive::new(fs::File::open(archive).expect("open")).expect("zip");
    (0..z.len()).map(|i| String::from_utf8_lossy(z.by_index(i).expect("entry").name_raw()).into_owned()).collect()
}

#[test]
fn every_table_is_classified() {
    let dir = tempfile::tempdir().expect("dir");
    let f = server(dir.path(), "a", "root");
    for table in rows(&f, "SELECT name FROM sqlite_master WHERE type = 'table'") {
        assert!(
            TABLE_PARTS.iter().any(|(t, _)| *t == table) || NEVER_TABLES.contains(&table.as_str()),
            "{table} isn't in any part of a backup and isn't marked as never: choose one in parts.rs"
        );
    }
}

#[test]
fn a_backup_makes_a_full_round_trip_and_undo_puts_back_what_was_there() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let b = server(dir.path(), "b", "boss");
    let archive = make(&a, None);
    assert!(wms_backup::valid_name(archive.file_name().and_then(|n| n.to_str()).expect("name")));
    let listed = wms_backup::list(&a);
    assert_eq!((listed.len(), listed[0].protected, listed[0].auto), (1, false, false));

    let result = restore(&archive, None, &b, &[]);
    assert!(result.ok, "{}", result.error);
    assert_eq!(rows(&b, "SELECT name FROM accounts ORDER BY name"), ["kid", "root"]);
    assert_eq!(rows(&b, "SELECT name FROM libraries"), ["a films"]);
    assert_eq!(rows(&b, "SELECT count(*) FROM sessions"), ["0"], "sign-ins never come back");
    assert!(rows(&b, "SELECT key FROM settings WHERE key = 'server-name'").len() == 1);
    assert_eq!(fs::read(b.images.join("poster.png")).expect("poster"), PNG);
    assert!(wms_backup::pending(&b).is_none());
    let copies = wms_backup::safety_copies(&b);
    assert_eq!(copies.len(), 1);
    assert_eq!(wms_backup::last(&b).expect("result").safety, copies[0].name);

    // Undo puts back what the restore replaced, and the restore becomes a safety copy.
    wms_backup::ask_undo(&b, &copies[0].name).expect("asked");
    let undone = wms_backup::apply(&b).expect("waiting");
    assert!(undone.ok, "{}", undone.error);
    assert_eq!(rows(&b, "SELECT name FROM accounts ORDER BY name"), ["boss", "kid"]);
    assert_eq!(rows(&b, "SELECT name FROM libraries"), ["b films"]);
    assert_eq!(rows(&b, "SELECT count(*) FROM sessions"), ["0"], "nor when a restore is undone");
    assert_eq!(wms_backup::safety_copies(&b).len(), 1, "the spent copy is gone, and what the restore brought is kept");
}

/// Gives a test server the module host's tables, and one row in them.
fn module(f: &Folders, id: &str, version: &str, signed_by: &str) {
    let db = wms_db::Db::open(&f.data).expect("a database");
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(db.area(wms_modules::area()))
        .expect("the modules' tables");
    drop(db);
    let c = Connection::open(f.data.join(wms_db::FILE)).expect("open");
    c.execute(
        "INSERT INTO modules (id, version, signed_by, enabled, grants, installed_at) VALUES (?1, ?2, ?3, 1, ?4, 1)",
        [id, version, signed_by, &format!(r#"["{signed_by}"]"#)],
    )
    .expect("module");
    c.execute("INSERT INTO module_store (module, key, value, version) VALUES (?1, 'k', ?2, 1)", [id, signed_by])
        .expect("kept");
}

#[test]
fn a_backup_turns_no_module_on_and_says_nothing_about_what_one_may_do() {
    let dir = tempfile::tempdir().expect("dir");
    let (a, b) = (server(dir.path(), "a", "root"), server(dir.path(), "b", "boss"));
    module(&a, "both", "2.0.0", "theirs");
    module(&a, "new", "1.0.0", "theirs");
    module(&a, "../out", "1.0.0", "theirs");
    module(&b, "both", "1.0.0", "ours");
    module(&b, "only-here", "1.0.0", "ours");
    let archive = make(&a, None);
    let areas = [wms_db::core_area(), wms_modules::area()];
    let inn = wms_backup::inspect(&archive, None, &b, &areas, &Hooks::default()).expect("inspected");
    // This part alone: it brings its rows without any of the others.
    inn.stage(&b, &StageOptions { parts: vec!["modules".into()], hooks: Hooks::default() }).expect("staged");
    drop(inn);
    let result = wms_backup::apply(&b).expect("something was waiting");
    assert!(result.ok, "{}", result.error);
    assert_eq!(
        rows(&b, "SELECT id || ' ' || version || ' ' || enabled || ' ' || grants FROM modules ORDER BY id"),
        [r#"both 1.0.0 1 ["ours"]"#, "new 1.0.0 0 []", r#"only-here 1.0.0 1 ["ours"]"#],
    );
    // What a module kept comes back, for when it's installed again.
    assert_eq!(rows(&b, "SELECT value FROM module_store WHERE module = 'new'"), ["theirs"]);
    assert_eq!(rows(&b, "SELECT name FROM accounts ORDER BY name"), ["boss", "kid"], "nothing else was replaced");
}

/// Puts a file in a module's data folder.
fn keeps(f: &Folders, path: &str, what: &[u8]) {
    let file = f.data.join("module-data").join(path);
    fs::create_dir_all(file.parent().expect("a folder")).expect("folder");
    fs::write(file, what).expect("file");
}

fn kept(f: &Folders, path: &str) -> Option<Vec<u8>> {
    fs::read(f.data.join("module-data").join(path)).ok()
}

#[test]
fn what_modules_keep_in_their_folders_goes_with_a_protected_backup_and_comes_back_whole() {
    let dir = tempfile::tempdir().expect("dir");
    let (a, b) = (server(dir.path(), "a", "root"), server(dir.path(), "b", "boss"));
    for id in ["notes", "secret"] {
        module(&a, id, "1.0.0", "theirs");
    }
    for id in ["notes", "only-here"] {
        module(&b, id, "1.0.0", "ours");
    }
    let sql = |f: &Folders, sql: &str| {
        Connection::open(f.data.join(wms_db::FILE)).expect("open").execute(sql, []).expect("sql");
    };
    sql(&a, "INSERT INTO module_told (module, version, is_on) VALUES ('notes', '1.0.0', 1)");
    sql(&a, "INSERT INTO module_data_format VALUES ('notes', 3, 0), ('secret', 9, 0)");
    sql(&b, "INSERT INTO module_data_format VALUES ('notes', 1, 0), ('only-here', 2, 0)");
    // A database in use: what was written last is still in the file beside it.
    keeps(&a, "notes/files/one.txt", b"from the backup");
    let live = a.data.join("module-data/notes/db/notes.db");
    fs::create_dir_all(live.parent().expect("a folder")).expect("folder");
    let open = Connection::open(&live).expect("a module's database");
    open.execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE n (t TEXT); INSERT INTO n VALUES ('kept');")
        .expect("rows");
    keeps(&a, "notes/cache/big.bin", b"not worth keeping");
    keeps(&a, "notes/named/two.txt", b"named by the module");
    keeps(&a, "notes/files/run.sh", b"#!/bin/sh");
    keeps(&a, "secret/files/key", b"not for backups");
    let manifest = a.data.join("modules/secret/1.0.0");
    fs::create_dir_all(&manifest).expect("folder");
    fs::write(manifest.join("witty.json"), br#"{"data": {"backup": "none"}}"#).expect("manifest");
    keeps(&b, "notes/files/old.txt", b"from before");
    keeps(&b, "only-here/files/mine", b"stays");

    let options = |password: Option<&str>| Options {
        folders: Some(a.clone()),
        parts: vec!["modules".into()],
        password: password.map(Into::into),
        module_files: vec![wms_backup::ModuleFiles { module: "notes".into(), also: vec!["named/".into()] }],
        ..Options::default()
    };
    // Without a password anyone who finds the file can read it, and a module may keep a key there.
    let (_, plain) = wms_backup::create(options(None)).expect("created");
    assert!(!plain.files.iter().any(|f| f.path.starts_with("module-data/")), "{:?}", plain.files);

    let (archive, manifest) = wms_backup::create(options(Some("correct horse"))).expect("created");
    let mut held: Vec<&str> = manifest.files.iter().filter_map(|f| f.path.strip_prefix("module-data/")).collect();
    held.sort_unstable();
    assert_eq!(held, ["notes/db/notes.db", "notes/files/one.txt", "notes/named/two.txt"]);
    drop(open);

    let areas = [wms_db::core_area(), wms_modules::area()];
    let inn = wms_backup::inspect(&archive, Some("correct horse"), &b, &areas, &Hooks::default()).expect("inspected");
    inn.stage(&b, &StageOptions { parts: vec!["modules".into()], hooks: Hooks::default() }).expect("staged");
    drop(inn);
    let result = wms_backup::apply(&b).expect("something was waiting");
    assert!(result.ok, "{}", result.error);
    assert_eq!(kept(&b, "notes/files/one.txt").as_deref(), Some(&b"from the backup"[..]));
    assert_eq!(kept(&b, "notes/files/old.txt"), None, "a module's folder is replaced whole");
    assert_eq!(kept(&b, "only-here/files/mine").as_deref(), Some(&b"stays"[..]), "the backup says nothing about it");
    let c = Connection::open(b.data.join("module-data/notes/db/notes.db")).expect("open");
    assert_eq!(c.query_row("SELECT t FROM n", [], |r| r.get::<_, String>(0)).expect("row"), "kept");
    drop(c);
    assert_eq!(
        rows(&b, "SELECT module || ' ' || format FROM module_data_format ORDER BY module"),
        ["notes 3", "only-here 2"],
        "each has the shape of the files it has now"
    );
    assert_eq!(rows(&b, "SELECT module FROM module_told WHERE restored = 1"), ["notes"], "it is told when it runs");

    // The safety copy has what was there.
    let copy = wms_backup::safety_copies(&b)[0].name.clone();
    wms_backup::ask_undo(&b, &copy).expect("asked");
    assert!(wms_backup::apply(&b).expect("waiting").ok);
    assert_eq!(kept(&b, "notes/files/old.txt").as_deref(), Some(&b"from before"[..]));
    assert_eq!(kept(&b, "notes/files/one.txt"), None);
}

#[test]
fn settings_of_a_module_that_isnt_here_dont_stop_a_restore() {
    let dir = tempfile::tempdir().expect("dir");
    let (a, b) = (server(dir.path(), "a", "root"), server(dir.path(), "b", "boss"));
    module(&a, "theirs-only", "1.0.0", "theirs");
    module(&b, "both", "1.0.0", "ours");
    let c = Connection::open(a.data.join(wms_db::FILE)).expect("open");
    c.execute("INSERT INTO module_settings (module, key, value) VALUES ('theirs-only', 'k', '1')", []).expect("row");
    drop(c);
    let archive = make(&a, None);
    let areas = [wms_db::core_area(), wms_modules::area()];
    let inn = wms_backup::inspect(&archive, None, &b, &areas, &Hooks::default()).expect("inspected");
    inn.stage(&b, &StageOptions { parts: vec!["settings".into()], hooks: Hooks::default() }).expect("staged");
    drop(inn);
    assert!(wms_backup::apply(&b).expect("something was waiting").ok);
    assert_eq!(rows(&b, "SELECT id FROM modules"), ["both"]);
    assert_eq!(rows(&b, "SELECT count(*) FROM module_settings"), ["0"]);
}

#[test]
fn a_plain_backup_holds_no_secrets_and_a_protected_one_keeps_them() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let plain = make(&a, None);
    let b = server(dir.path(), "b", "boss");
    let result = restore(&plain, None, &b, &[]);
    assert!(result.ok, "{}", result.error);
    assert!(
        rows(&b, "SELECT key FROM settings WHERE key IN ('api-key', 'serverId', 'serverKey', 'hook-url')").is_empty(),
        "secret settings left out"
    );
    assert_eq!(rows(&b, "SELECT coalesce(totp_secret, 'none') FROM accounts WHERE name = 'root'"), ["none"]);
    assert_eq!(rows(&b, "SELECT totp_on FROM accounts WHERE name = 'root'"), ["0"]);
    // Settings that name a program or folder on the old machine, or switch remote access on, aren't taken.
    assert!(rows(&b, "SELECT key FROM settings WHERE key IN ('remote-access', 'cache-dir')").is_empty());
    // Passwords are kept, as hashes.
    assert_eq!(rows(&b, "SELECT password_hash FROM accounts WHERE name = 'root'"), [HASH]);
    let raw = fs::read(&plain).expect("read");
    assert!(!raw.windows(9).any(|w| w == b"TOPSECRET"));

    let sealed = make(&a, Some("correct horse"));
    let c = server(dir.path(), "c", "chief");
    let result = restore(&sealed, Some("correct horse"), &c, &[]);
    assert!(result.ok, "{}", result.error);
    assert_eq!(rows(&c, "SELECT value FROM settings WHERE key = 'api-key'"), ["TOPSECRET"]);
    assert_eq!(rows(&c, "SELECT totp_secret FROM accounts WHERE name = 'root'"), ["SECRETSECRET"]);
    // Remote access and folders of the old machine are still never taken, protected or not.
    assert!(rows(&c, "SELECT key FROM settings WHERE key IN ('remote-access', 'cache-dir')").is_empty());
}

#[test]
fn a_protected_backup_shows_nothing_and_needs_its_password() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let sealed = make(&a, Some("correct horse"));
    let names = names_in(&sealed);
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names.iter().all(|n| ["README.txt", "payload.wmsenc", "manifest.json"].contains(&n.as_str())));
    let raw = fs::read(&sealed).expect("read");
    for secret in [&b"root"[..], b"poster.png", b"films", b"SECRETSECRET"] {
        assert!(!raw.windows(secret.len()).any(|w| w == secret), "{}", String::from_utf8_lossy(secret));
    }
    let manifest: serde_json::Value = {
        let mut z = ZipArchive::new(fs::File::open(&sealed).expect("open")).expect("zip");
        serde_json::from_reader(z.by_name("manifest.json").expect("manifest")).expect("json")
    };
    assert!(manifest.get("files").is_none() && manifest["protected"] == true);
    assert!(wms_backup::list(&a)[0].protected);

    let target = Folders::new(dir.path().join("a"));
    assert!(matches!(
        wms_backup::inspect(&sealed, None, &target, &areas(), &Hooks::default()),
        Err(Error::PasswordNeeded)
    ));
    assert!(matches!(
        wms_backup::inspect(&sealed, Some("wrong one!!"), &target, &areas(), &Hooks::default()),
        Err(Error::WrongPassword)
    ));
    let ok = wms_backup::inspect(&sealed, Some("correct horse"), &target, &areas(), &Hooks::default()).expect("opens");
    assert!(ok.protected && ok.accounts.iter().any(|a| a.name == "root" && a.admin));
    // A password shorter than eight characters is refused.
    let short = Options {
        folders: Some(target.clone()),
        parts: vec!["settings".into()],
        password: Some("short".into()),
        ..Options::default()
    };
    assert!(wms_backup::create(short).is_err());
}

#[test]
fn a_changed_protected_payload_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let sealed = make(&a, Some("correct horse"));
    let broken = dir.path().join("broken.zip");
    rewrite(
        &sealed,
        &broken,
        |n, mut b| {
            if n == "payload.wmsenc" {
                let at = b.len() / 2;
                b[at] ^= 0xff;
            }
            Some(b)
        },
        &[],
    );
    let r = wms_backup::inspect(&broken, Some("correct horse"), &a, &areas(), &Hooks::default());
    assert!(matches!(r, Err(Error::Refused { .. }) | Err(Error::WrongPassword)), "{r:?}");
}

#[test]
fn hostile_archives_are_refused_with_a_reason() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let good = make(&a, None);
    let bad = dir.path().join("bad.zip");
    type Change<'a> = &'a dyn Fn(&str, Vec<u8>) -> Option<Vec<u8>>;
    let check = |extra: &[(&str, &[u8])], change: Change| {
        rewrite(&good, &bad, change, extra);
        refused(wms_backup::inspect(&bad, None, &a, &areas(), &Hooks::default()))
    };
    // A path that leaves its folder, an absolute one, and a Windows-style one.
    for name in ["artwork/../../evil.png", "/etc/evil", "artwork/a\\b.png", "artwork/con.png"] {
        let why = check(&[(name, PNG)], &|_, b| Some(b));
        assert!(why.contains("path") || why.contains("name") || why.contains("Windows"), "{name}: {why}");
    }
    // Something added that the manifest doesn't list, and something that isn't a picture.
    assert!(check(&[("artwork/new.png", PNG)], &|_, b| Some(b)).contains("manifest doesn't list it"));
    assert!(check(&[("modules/prog.exe", b"MZ")], &|_, b| Some(b)).contains("isn't something a backup holds"));
    assert!(check(&[("elsewhere/file", b"x")], &|_, b| Some(b)).contains("isn't something a backup holds"));
    // A file changed since the backup was made.
    assert!(
        check(&[], &|n, mut b| {
            if n == "artwork/poster.png" {
                *b.last_mut().expect("bytes") ^= 1;
            }
            Some(b)
        })
        .contains("changed or damaged")
    );
    // A listed file that is missing.
    assert!(check(&[], &|n, b| (n != "artwork/poster.png").then_some(b)).contains("isn't there"));
    // A newer format, a manifest of the wrong app, and one that is no manifest at all.
    let edit = |f: fn(&mut serde_json::Value)| {
        move |n: &str, b: Vec<u8>| {
            if n == "manifest.json" {
                let mut v: serde_json::Value = serde_json::from_slice(&b).expect("json");
                f(&mut v);
                return Some(serde_json::to_vec(&v).expect("json"));
            }
            Some(b)
        }
    };
    assert!(check(&[], &edit(|v| v["format"] = 99.into())).contains("version that made it"));
    assert!(check(&[], &edit(|v| v["format"] = 99.into())).contains("WittyMediaServer "));
    assert!(
        check(
            &[],
            &edit(|v| {
                v.as_object_mut().expect("object").remove("areas");
            })
        )
        .contains("isn't readable")
    );
    assert!(check(&[], &edit(|v| v["areas"]["core"] = 9999.into())).contains("version that made it"));
    assert!(check(&[], &edit(|v| v["areas"]["somewhere-else"] = 1.into())).contains("somewhere-else"));
    assert!(check(&[], &|n, b| (n != "manifest.json").then_some(b)).contains("no manifest"));
    // Not a ZIP at all.
    fs::write(&bad, b"this is not a zip file at all, just some words").expect("write");
    assert!(refused(wms_backup::inspect(&bad, None, &a, &areas(), &Hooks::default())).contains("ZIP"));
}

#[test]
fn a_tampered_database_is_refused() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let good = make(&a, None);
    let bad = dir.path().join("bad.zip");
    // A database with a trigger added, listed honestly in the manifest, so only the database check can catch it.
    let tamper = |sql: &'static str| {
        let work = dir.path().join("t.db");
        let mut z = ZipArchive::new(fs::File::open(&good).expect("open")).expect("zip");
        let mut bytes = Vec::new();
        z.by_name("database/server.db").expect("db").read_to_end(&mut bytes).expect("read");
        fs::write(&work, bytes).expect("write");
        Connection::open(&work).expect("open").execute_batch(sql).expect("tamper");
        let new = fs::read(&work).expect("read");
        let sum = {
            use sha2::{Digest, Sha256};
            Sha256::digest(&new).iter().map(|b| format!("{b:02x}")).collect::<String>()
        };
        rewrite(
            &good,
            &bad,
            |n, b| match n {
                "database/server.db" => Some(new.clone()),
                "manifest.json" => {
                    let mut v: serde_json::Value = serde_json::from_slice(&b).expect("json");
                    for f in v["files"].as_array_mut().expect("files") {
                        if f["path"] == "database/server.db" {
                            f["sha256"] = sum.clone().into();
                            f["size"] = new.len().into();
                        }
                    }
                    Some(serde_json::to_vec(&v).expect("json"))
                }
                _ => Some(b),
            },
            &[],
        );
        refused(wms_backup::inspect(&bad, None, &a, &areas(), &Hooks::default()))
    };
    assert!(
        tamper("CREATE TRIGGER evil AFTER INSERT ON settings BEGIN DELETE FROM accounts; END;").contains("trigger")
    );
    assert!(tamper("CREATE VIEW v AS SELECT * FROM settings;").contains("view"));
}

#[test]
fn hostile_rows_are_cleaned_not_trusted() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    {
        let c = Connection::open(a.data.join(wms_db::FILE)).expect("open");
        c.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 1, '/etc/ssl')", [])
            .expect("etc");
        c.execute(
            "INSERT INTO library_folders (library_id, position, path) VALUES (1, 2, ?1)",
            [a.data.join("inside").to_string_lossy()],
        )
        .expect("inside");
        c.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 3, '//nas/share')", [])
            .expect("share");
        c.execute("UPDATE accounts SET password_hash = 'plaintext!' WHERE name = 'root'", []).expect("hash");
        c.execute("UPDATE libraries SET name = '<b>Films</b>\u{202e} night' WHERE id = 1", []).expect("name");
    }
    let archive = make(&a, None);
    let inn = wms_backup::inspect(&archive, None, &a, &areas(), &Hooks::default()).expect("inspected");
    assert_eq!(inn.libraries[0].name, "Films night");
    assert_eq!(inn.libraries[0].folders, ["/media/a"]);
    assert_eq!(inn.dropped.iter().filter(|d| d.contains("library folder")).count(), 3, "{:?}", inn.dropped);
    assert!(inn.dropped.iter().any(|d| d.contains("remote-access") || d.contains("cache-dir")));
    assert!(inn.notes.iter().any(|n| n.contains("Remote access")));
    assert!(inn.accounts.iter().any(|a| a.name == "root" && a.admin));
}

#[test]
fn a_partial_restore_keeps_what_was_not_chosen() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let b = server(dir.path(), "b", "boss");
    let archive = make(&a, None);
    let result = restore(&archive, None, &b, &["settings"]);
    assert!(result.ok, "{}", result.error);
    assert_eq!(
        rows(&b, "SELECT value FROM settings WHERE key = 'server-name'"),
        ["a"],
        "settings come from the backup"
    );
    assert_eq!(rows(&b, "SELECT name FROM accounts ORDER BY name"), ["boss", "kid"], "accounts stay");
    assert_eq!(rows(&b, "SELECT name FROM libraries"), ["b films"]);
    assert!(!b.images.join("poster.png").exists() || fs::read(b.images.join("poster.png")).expect("poster") == PNG);
    // Choosing a part that needs another is refused, and so is one the backup doesn't hold.
    let inn = wms_backup::inspect(&archive, None, &b, &areas(), &Hooks::default()).expect("inspected");
    let ask = |p: &[&str]| {
        inn.stage(&b, &StageOptions { parts: p.iter().map(|s| (*s).into()).collect(), hooks: Hooks::default() })
    };
    assert!(ask(&["history"]).is_err());
    assert!(ask(&["lyrics"]).is_err());
    assert!(ask(&["nonsense"]).is_err());
    assert!(ask(&[]).is_err());
    assert!(wms_backup::pending(&b).is_none(), "a refused one leaves nothing waiting");
}

#[test]
fn a_restore_that_fails_is_rolled_back() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let b = server(dir.path(), "b", "boss");
    let archive = make(&a, None);
    let inn = wms_backup::inspect(&archive, None, &b, &areas(), &Hooks::default()).expect("inspected");
    let parts: Vec<String> = inn.parts.iter().map(|p| p.id.clone()).collect();
    inn.stage(&b, &StageOptions { parts, hooks: Hooks::default() }).expect("staged");
    // The database that was staged is damaged before the swap.
    fs::write(b.data.join("restore-staged/database/server.db"), b"not a database at all").expect("break it");
    let before = fs::read(b.images.join("poster.png")).ok();
    let result = wms_backup::apply(&b).expect("something was waiting");
    assert!(!result.ok);
    assert!(result.error.contains("put back as it was"), "{}", result.error);
    assert_eq!(rows(&b, "SELECT name FROM accounts ORDER BY name"), ["boss", "kid"], "what was there is back");
    assert_eq!(fs::read(b.images.join("poster.png")).ok(), before);
    assert!(wms_backup::safety_copies(&b).is_empty() && wms_backup::pending(&b).is_none());
    assert!(!b.data.join("restore-staged").exists());
    assert!(wms_backup::apply(&b).is_none(), "nothing is waiting any more");
}

#[test]
fn a_restore_cut_off_part_way_is_put_back_by_the_next_start() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let b = server(dir.path(), "b", "boss");
    let archive = make(&a, None);
    // Run the restore, then make it look as if the power went after the old database was moved aside and the new put in
    // place, with the note of the last move not yet written.
    let result = restore(&archive, None, &b, &[]);
    let copy = b.dir().join(&result.safety);
    let journal = copy.join("journal.json");
    let mut j: serde_json::Value = serde_json::from_slice(&fs::read(&journal).expect("journal")).expect("json");
    j["state"] = "applying".into();
    for s in j["swaps"].as_array_mut().expect("swaps") {
        s["in"] = false.into();
    }
    fs::write(&journal, serde_json::to_vec(&j).expect("json")).expect("write");
    assert_eq!(wms_backup::interrupted(&b).as_deref(), Some(result.safety.as_str()));
    let recovered = wms_backup::apply(&b).expect("recovered");
    assert!(recovered.ok && recovered.mode == "recovery", "{recovered:?}");
    assert_eq!(rows(&b, "SELECT name FROM accounts ORDER BY name"), ["boss", "kid"]);
    assert!(wms_backup::interrupted(&b).is_none());
}

#[test]
fn only_the_newest_three_safety_copies_are_kept() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let b = server(dir.path(), "b", "boss");
    let archive = make(&a, None);
    for _ in 0..4 {
        assert!(restore(&archive, None, &b, &[]).ok);
        std::thread::sleep(std::time::Duration::from_millis(1100));
    }
    let copies = wms_backup::safety_copies(&b);
    assert_eq!(copies.len(), 3);
    assert!(copies[0].name > copies[1].name, "newest first");
    // An undo that names nothing real changes nothing.
    assert!(wms_backup::ask_undo(&b, "before-restore-20200101-000000").is_err());
    assert!(wms_backup::ask_undo(&b, "../etc").is_err());
}

#[test]
fn a_restore_waiting_for_the_next_start_can_be_cancelled() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let archive = make(&a, None);
    assert!(!wms_backup::cancel(&a).expect("nothing"));
    let inn = wms_backup::inspect(&archive, None, &a, &areas(), &Hooks::default()).expect("inspected");
    inn.stage(&a, &StageOptions { parts: vec!["settings".into()], hooks: Hooks::default() }).expect("staged");
    assert!(wms_backup::pending(&a).is_some() && a.data.join("restore-staged").exists());
    assert!(wms_backup::cancel(&a).expect("cancelled"));
    assert!(wms_backup::pending(&a).is_none() && !a.data.join("restore-staged").exists());
}

#[test]
fn the_backups_folder_can_be_chosen_and_must_stay_marked() {
    let dir = tempfile::tempdir().expect("dir");
    let mut a = server(dir.path(), "a", "root");
    let drive = dir.path().join("drive");
    fs::create_dir_all(&drive).expect("drive");
    let rules = wms_backup::FolderRules { data: Some(a.data.clone()), ..Default::default() };
    a.store = wms_backup::check_folder(drive.to_str().expect("utf8"), &rules).expect("chosen");
    assert!(drive.join(wms_backup::MARKER_NAME).is_file());
    let archive = make(&a, None);
    assert_eq!(archive.parent(), Some(drive.canonicalize().expect("real").as_path()));
    assert_eq!(wms_backup::list(&a).len(), 1);
    assert!(a.path_of(archive.file_name().and_then(|n| n.to_str()).expect("name")).is_ok());
    fs::remove_file(drive.join(wms_backup::MARKER_NAME)).expect("unplugged");
    let r =
        wms_backup::create(Options { folders: Some(a.clone()), parts: vec!["settings".into()], ..Options::default() });
    assert!(r.is_err(), "a drive that isn't plugged in is never filled");
}

#[test]
fn pruning_keeps_the_newest_scheduled_ones_and_only_a_servers_own() {
    let dir = tempfile::tempdir().expect("dir");
    let mut a = Folders::new(dir.path().join("data"));
    a.owner = wms_backup::owner_tag("server-a");
    let b_owner = wms_backup::owner_tag("server-b").expect("tag");
    let tag = a.owner.clone().expect("tag");
    fs::create_dir_all(a.dir()).expect("dir");
    let make_file = |name: String| fs::write(a.dir().join(name), b"x").expect("file");
    for day in 1..=5 {
        make_file(format!("wms-backup-auto-{tag}-2026010{day}-030000.zip"));
        make_file(format!("wms-backup-auto-{b_owner}-2026010{day}-030000.zip"));
    }
    make_file("wms-backup-20250101-000000.zip".into());
    make_file("wms-backup-auto-20240101-000000.zip".into());
    let removed = wms_backup::prune(&a, 2);
    assert_eq!(removed.len(), 3, "{removed:?}");
    assert!(removed.iter().all(|n| n.contains(&tag)), "only its own");
    let left: Vec<String> = wms_backup::list(&a).into_iter().map(|b| b.name).collect();
    assert!(left.iter().any(|n| n == "wms-backup-20250101-000000.zip"), "made by hand is never removed");
    assert!(
        left.iter().any(|n| n.contains("2024")),
        "with another server's in the folder, one with no mark is nobody's to remove"
    );
    assert_eq!(left.iter().filter(|n| n.contains(&b_owner)).count(), 5);
    assert_eq!(left.iter().filter(|n| n.contains(&tag)).count(), 2);
    assert!(left.iter().any(|n| n.contains(&format!("{tag}-20260105"))));
    // Alone in the folder, one with no mark is still an earlier server's.
    let mut solo = Folders::new(dir.path().join("solo"));
    solo.owner = a.owner.clone();
    fs::create_dir_all(solo.dir()).expect("dir");
    for day in 1..=3 {
        fs::write(solo.dir().join(format!("wms-backup-auto-2026010{day}-030000.zip")), b"x").expect("file");
    }
    assert!(wms_backup::prune(&solo, 1).is_empty());
}

#[test]
fn a_scheduled_run_makes_a_backup_and_prunes() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let schedule = wms_backup::schedule::Schedule {
        keep: 1,
        parts: vec!["settings".into(), "users".into()],
        ..Default::default()
    };
    let key = wms_backup::Key::derive("long enough").expect("key");
    let first = wms_backup::schedule::run_once(&a, &schedule, Some(key.clone()), "t", Vec::new(), Hooks::default())
        .expect("made");
    assert!(first.manifest.auto && first.manifest.protected && first.pruned.is_empty());
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let second =
        wms_backup::schedule::run_once(&a, &schedule, Some(key), "t", Vec::new(), Hooks::default()).expect("made");
    assert_eq!(second.pruned.len(), 1);
    assert_eq!(wms_backup::list(&a).len(), 1);
    // The key opens what it made, with the password it came from.
    assert!(wms_backup::inspect(&second.path, Some("long enough"), &a, &areas(), &Hooks::default()).is_ok());
}

#[test]
fn a_backup_can_be_stopped() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let r = wms_backup::create(Options {
        folders: Some(a.clone()),
        parts: vec!["artwork".into()],
        hooks: Hooks::default().stop_with(flag),
        ..Options::default()
    });
    assert!(matches!(r, Err(Error::Cancelled)));
    assert!(wms_backup::list(&a).is_empty());
    let left: Vec<_> = fs::read_dir(a.dir()).expect("dir").filter_map(Result::ok).map(|e| e.file_name()).collect();
    assert!(left.is_empty(), "nothing is left that looks like a backup: {left:?}");
}

#[test]
fn estimates_list_every_part() {
    let dir = tempfile::tempdir().expect("dir");
    let a = server(dir.path(), "a", "root");
    let sizes = wms_backup::estimate(&a);
    assert_eq!(sizes.len(), 10);
    let artwork = sizes.iter().find(|s| s.part.id == "artwork").expect("artwork");
    assert_eq!((artwork.files, artwork.bytes), (1, PNG.len() as u64));
    assert!(sizes.iter().find(|s| s.part.id == "library").expect("library").bytes > 0);
}

#[test]
fn the_zip_checks_are_exposed_for_other_crates() {
    let mut z = ZipWriter::new(Cursor::new(Vec::new()));
    z.start_file("a.txt", SimpleFileOptions::default().compression_method(CompressionMethod::Stored)).expect("start");
    let bytes = z.finish().expect("finish").into_inner();
    assert!(zipsafe::check(&mut Cursor::new(bytes), zipsafe::Limits { max_entries: 5, ..Default::default() }).is_ok());
}

// ---------------------------------------------------------------- reset and repair

mod reset {
    use wms_backup::reset::{self, Folders, Mode, Request};

    use super::*;

    fn data(dir: &Path) -> PathBuf {
        let d = dir.join("data");
        fs::create_dir_all(d.join("backups")).expect("backups");
        fs::create_dir_all(d.join("logs")).expect("logs");
        fs::write(d.join("server.db"), b"db").expect("db");
        fs::write(d.join("server.lock"), b"").expect("lock");
        fs::write(d.join("instance.lock"), b"").expect("lock");
        fs::write(d.join("thing.txt"), b"t").expect("thing");
        fs::write(d.join("backups/kept.zip"), b"zip").expect("backup");
        fs::write(d.join("logs/server.log"), b"log").expect("log");
        d
    }

    fn folders(d: &Path) -> Folders {
        Folders { data: d.into(), ..Default::default() }
    }

    #[test]
    fn a_reset_keeps_a_copy_and_restore_brings_it_back() {
        let dir = tempfile::tempdir().expect("dir");
        let d = data(dir.path());
        let f = folders(&d);
        assert!(reset::apply(&f).is_none());
        let asked = reset::ask(&d, Request::new(Mode::KeepCopy, vec![])).expect("asked");
        assert!(reset::pending(&d).is_some());
        let res = reset::apply(&f).expect("done");
        assert!(res.ok, "{}", res.error);
        assert!(!d.join("server.db").exists() && !d.join("thing.txt").exists());
        assert!(d.join("backups/kept.zip").exists(), "a reset leaves backups alone");
        assert!(
            d.join("server.lock").exists() && d.join("instance.lock").exists(),
            "and the lock of the server that is starting"
        );
        assert_eq!(fs::read(d.join(&asked.copy).join("server.db")).expect("copied"), b"db");
        assert!(reset::pending(&d).is_none() && reset::last(&d).expect("last").ok);
        let list = reset::copies(&d);
        assert_eq!(list.len(), 1);
        // New data, then restore the copy: what's there becomes a new copy.
        fs::write(d.join("new.txt"), b"n").expect("new");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        let mut req = Request::new(Mode::Restore, vec![]);
        req.copy = list[0].name.clone();
        reset::ask(&d, req).expect("asked");
        let res = reset::apply(&f).expect("done");
        assert!(res.ok, "{}", res.error);
        assert!(d.join("server.db").exists() && d.join("thing.txt").exists() && !d.join("new.txt").exists());
        assert!(d.join("backups/kept.zip").exists());
        let copies = reset::copies(&d);
        assert_eq!(copies.len(), 1, "the one brought back is gone, what was there is a new copy");
        assert!(d.join(&copies[0].name).join("new.txt").exists());
    }

    #[test]
    fn delete_removes_everything_with_earlier_copies() {
        let dir = tempfile::tempdir().expect("dir");
        let d = data(dir.path());
        let f = folders(&d);
        reset::ask(&d, Request::new(Mode::KeepCopy, vec![])).expect("asked");
        reset::apply(&f).expect("first");
        assert_eq!(reset::copies(&d).len(), 1);
        fs::write(d.join("again.txt"), b"a").expect("again");
        std::thread::sleep(std::time::Duration::from_millis(1100));
        reset::ask(&d, Request::new(Mode::Delete, vec![])).expect("asked");
        let res = reset::apply(&f).expect("done");
        assert!(res.ok, "{}", res.error);
        assert!(reset::copies(&d).is_empty(), "earlier copies too");
        assert!(!d.join("again.txt").exists());
        assert!(d.join("server.lock").exists());
        assert!(!d.join("backups/kept.zip").exists() || d.join("backups").exists());
    }

    #[test]
    fn cancel_and_delete_copy_and_bad_requests() {
        let dir = tempfile::tempdir().expect("dir");
        let d = data(dir.path());
        assert!(!reset::cancel(&d).expect("none"));
        reset::ask(&d, Request::new(Mode::KeepCopy, vec![])).expect("asked");
        assert!(reset::cancel(&d).expect("cancelled"));
        assert!(reset::pending(&d).is_none() && d.join("thing.txt").exists(), "nothing changed");
        for bad in ["", "nope", "before-reset-1", "../before-reset-20200101-000000", "before-reset-20200101-000000"] {
            let mut r = Request::new(Mode::Restore, vec![]);
            r.copy = bad.into();
            assert!(reset::ask(&d, r).is_err(), "{bad}");
            assert!(reset::delete_copy(&d, bad).is_err(), "{bad}");
        }
        assert!(reset::pending(&d).is_none());
        fs::create_dir_all(d.join("before-reset-20200101-000000")).expect("copy");
        assert_eq!(reset::copies(&d)[0].at, 1_577_836_800);
        reset::delete_copy(&d, "before-reset-20200101-000000").expect("deleted");
        assert!(reset::copies(&d).is_empty());
    }

    #[test]
    fn checks_keep_media_and_the_program_out() {
        let dir = tempfile::tempdir().expect("dir");
        let d = data(dir.path());
        let media_inside = d.join("films");
        fs::create_dir_all(&media_inside).expect("films");
        let f = folders(&d);
        assert!(
            reset::check(&f, std::slice::from_ref(&media_inside))
                .expect_err("media")
                .to_string()
                .contains("move your media")
        );
        let program = Folders { program: Some(d.join("bin")), ..folders(&d) };
        assert!(reset::check(&program, &[]).is_err());
        let config = Folders { config: Some(d.join("config.toml")), ..folders(&d) };
        assert!(reset::check(&config, &[]).is_err());
        // A bad request changes nothing, even when applied.
        fs::write(d.join("reset-request.json"), br#"{"mode":"keep-copy","copy":"x","at":1}"#).expect("write");
        let bad = Folders { program: Some(d.join("bin")), ..folders(&d) };
        let res = reset::apply(&bad).expect("answered");
        assert!(!res.ok);
        assert!(d.join("thing.txt").exists() && d.join("server.db").exists());
    }

    #[test]
    fn folders_elsewhere_are_only_moved_aside() {
        let dir = tempfile::tempdir().expect("dir");
        let d = data(dir.path());
        let cache = dir.path().join("cache");
        let media = dir.path().join("media");
        let inside_media = media.join("cache");
        fs::create_dir_all(&cache).expect("cache");
        fs::create_dir_all(&inside_media).expect("media");
        fs::write(cache.join("c.bin"), b"c").expect("c");
        let f = Folders {
            others: vec![cache.clone(), inside_media.clone(), d.join("inside"), PathBuf::new()],
            ..folders(&d)
        };
        let outside = reset::check(&f, std::slice::from_ref(&media)).expect("checked");
        assert_eq!(
            outside,
            [fs::canonicalize(&cache).expect("real")],
            "inside the data folder, inside a library, and empty ones are left out"
        );
        reset::ask(&d, Request::new(Mode::Delete, outside)).expect("asked");
        let res = reset::apply(&f).expect("done");
        assert!(res.ok && res.notes.iter().any(|n| n.contains("yours to delete")), "{res:?}");
        assert!(!cache.join("c.bin").exists(), "moved aside, not deleted");
        let moved: Vec<_> = fs::read_dir(&cache).expect("cache").filter_map(Result::ok).collect();
        assert_eq!(moved.len(), 1);
        assert!(moved[0].path().join("c.bin").exists());
    }
}

mod repair {
    use wms_backup::repair::{self, RepairRequest};

    use super::*;

    fn setup(dir: &Path) -> PathBuf {
        let d = dir.join("data");
        fs::create_dir_all(d.join("backups")).expect("backups");
        fs::write(d.join("server.db"), b"old").expect("db");
        fs::write(d.join("server.db-wal"), b"oldwal").expect("wal");
        d
    }

    #[test]
    fn a_repair_swaps_and_keeps_the_old_file() {
        let dir = tempfile::tempdir().expect("dir");
        let d = setup(dir.path());
        let stage = repair::new_stage(&d, 1_700_000_000).expect("stage");
        fs::write(d.join(&stage).join("server.db"), b"new").expect("new");
        let keep = "backups/before-repair-1".to_owned();
        repair::ask(&d, &RepairRequest { stage: stage.clone(), keep_in: keep.clone(), at: 1 }).expect("asked");
        assert!(repair::pending(&d).is_some());
        let r = repair::apply(&d).expect("done");
        assert!(r.ok, "{}", r.error);
        assert_eq!(fs::read(d.join("server.db")).expect("db"), b"new");
        assert!(!d.join("server.db-wal").exists(), "the old journal would corrupt the new file");
        assert_eq!(fs::read(d.join(&keep).join("replaced/server.db")).expect("kept"), b"old");
        assert!(repair::pending(&d).is_none() && !d.join(&stage).exists());
        assert!(repair::apply(&d).is_none());
        assert!(repair::last(&d).expect("last").ok);
    }

    #[test]
    fn a_waiting_repair_can_be_cancelled_and_its_build_goes() {
        let dir = tempfile::tempdir().expect("dir");
        let d = setup(dir.path());
        let stage = repair::new_stage(&d, 1_700_000_000).expect("stage");
        fs::write(d.join(&stage).join("server.db"), b"new").expect("new");
        repair::ask(&d, &RepairRequest { stage: stage.clone(), keep_in: "backups/x".into(), at: 1 }).expect("asked");
        repair::cancel(&d).expect("cancelled");
        assert!(repair::pending(&d).is_none() && !d.join(&stage).exists());
        assert_eq!(fs::read(d.join("server.db")).expect("db"), b"old");
    }

    #[test]
    fn a_request_must_pass_checks() {
        let dir = tempfile::tempdir().expect("dir");
        let d = setup(dir.path());
        let stage = repair::new_stage(&d, 1_700_000_000).expect("stage");
        let ask = |stage: &str, keep: &str| {
            repair::ask(&d, &RepairRequest { stage: stage.into(), keep_in: keep.into(), at: 1 })
        };
        assert!(ask(&stage, "backups/x").is_err(), "no new database in it yet");
        fs::write(d.join(&stage).join("server.db"), b"new").expect("new");
        assert!(ask("elsewhere", "backups/x").is_err());
        assert!(ask(&stage, "not-backups/x").is_err());
        assert!(ask(&stage, "backups/../..").is_err());
        assert!(ask(&stage, "/backups/x").is_err());
        assert!(repair::pending(&d).is_none());
    }
}

/// Uploaded stems are the owner's only copy; what the server made beside them stays out.
#[test]
fn uploaded_stems_come_back_and_made_ones_stay_out() {
    let dir = tempfile::tempdir().expect("dir");
    let f = server(dir.path(), "one", "owner");
    let song = f.data.join("media-extras/7-abc123");
    for (name, bytes) in [
        ("stems/bass.flac", &b"fLaC an upload"[..]),
        ("stems/for.txt", b"14\nSong.flac"),
        ("stems/.upload-1.tmp", b"half"),
        ("separated/vocals.m4a", b"made"),
        ("approx/full.m4a", b"made"),
    ] {
        fs::create_dir_all(song.join(name).parent().expect("parent")).expect("folder");
        fs::write(song.join(name), bytes).expect("file");
    }
    let archive = make(&f, None);
    let mut kept: Vec<_> = names_in(&archive).into_iter().filter(|n| n.starts_with("media-extras/")).collect();
    kept.sort();
    assert_eq!(kept, ["media-extras/7-abc123/stems/bass.flac", "media-extras/7-abc123/stems/for.txt"]);

    let target = server(dir.path(), "two", "other");
    let mine = target.data.join("media-extras/9-def/stems/drums.flac");
    fs::create_dir_all(mine.parent().expect("parent")).expect("folder");
    fs::write(&mine, b"fLaC already here").expect("file");
    restore(&archive, None, &target, &wms_backup::default_parts());
    let back = target.data.join("media-extras/7-abc123/stems/bass.flac");
    assert_eq!(fs::read(back).expect("restored"), b"fLaC an upload");
    assert!(mine.is_file(), "an upload the backup doesn't know of stays");
}
