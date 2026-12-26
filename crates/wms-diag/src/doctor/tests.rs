// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Every check and fix against a real data folder made by the server's own database code.

use std::{
    collections::HashSet,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, SystemTime},
};

use clap::Parser;
use wms_db::rusqlite::{Connection, Transaction, params};

use super::*;
use crate::doctor::{
    cmd::{EXIT_CLEAN, EXIT_FAILED, EXIT_PROBLEMS, run_with},
    proc::{ProcInfo, ffmpegs_of, helpers_of},
    remap::remapped,
};

struct Fx {
    _dir: tempfile::TempDir,
    env: DoctorEnv,
    media: PathBuf,
}

fn make_old(path: &Path, age: Duration) {
    let t = SystemTime::now() - age;
    #[cfg(windows)]
    let f = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new().write(true).custom_flags(0x0200_0000).open(path)
    };
    #[cfg(not(windows))]
    let f = fs::File::open(path);
    f.expect("open").set_modified(t).expect("set time");
}

fn fixture() -> Fx {
    let dir = tempfile::tempdir().expect("folder");
    let data = dir.path().join("data");
    let media = dir.path().join("media");
    for d in [&data, &media, &data.join("cache").join("images"), &data.join("transcode"), &data.join("logs")] {
        fs::create_dir_all(d).expect("make folder");
    }
    drop(wms_db::Db::open(&data).expect("a database"));
    let mut env = DoctorEnv::new(&data, "0.10.0-alpha");
    env.program = Some(dir.path().join("program"));
    let fx = Fx { _dir: dir, env, media };
    fs::write(fx.media.join("a.mkv"), "video").expect("file");
    fx.sql_with(
        "INSERT INTO libraries (name, kind, created_at) VALUES ('Films', 'movies', 1); \
         INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)",
        &fx.media.to_string_lossy(),
    );
    fx
}

impl Fx {
    fn conn(&self) -> Connection {
        Connection::open(self.env.db_path()).expect("open")
    }

    fn sql(&self, q: &str) {
        self.conn().execute_batch(q).expect("sql");
    }

    fn sql_with(&self, q: &str, arg: &str) {
        let c = self.conn();
        for stmt in q.split(';').map(str::trim).filter(|s| !s.is_empty()) {
            if stmt.contains("?1") {
                c.execute(stmt, [arg]).expect("sql");
            } else {
                c.execute(stmt, []).expect("sql");
            }
        }
    }

    fn run(&self, ids: &[&str]) -> DoctorReport {
        let only: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
        run_doctor(&self.env, &selected(&only).expect("known checks"), None, None)
    }

    fn issue<'a>(&self, r: &'a DoctorReport, key: &str) -> &'a Issue {
        r.find(key).unwrap_or_else(|| panic!("no issue {key}: {}", r.text()))
    }

    fn fix_all(&self, r: &DoctorReport) -> Vec<FixResult> {
        let todo: Vec<&Issue> = r.issues.iter().filter(|i| i.can_fix()).collect();
        let out = apply_fixes(&self.env, &todo, "");
        for x in &out {
            assert!(x.ok, "fix {} failed: {}", x.key, x.error);
        }
        out
    }

    /// Enough rows to spread over pages, then one page of them destroyed.
    fn corrupt(&self) {
        let c = self.conn();
        c.execute("INSERT INTO settings (key, value) VALUES ('aaa-keepMe', 'yes')", []).expect("row");
        c.execute_batch("BEGIN").expect("begin");
        for n in 0..3000 {
            c.execute(
                "INSERT INTO settings (key, value) VALUES (?1, 'words words words words words words words words')",
                [format!("filler-{n:05}")],
            )
            .expect("row");
        }
        c.execute_batch("COMMIT").expect("commit");
        c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).expect("checkpoint");
        drop(c);
        let path = self.env.db_path();
        let mut b = fs::read(&path).expect("read");
        let needle = b"words words";
        let at = b.windows(needle.len()).rposition(|w| w == needle).expect("rows in the file");
        let page = at / 4096;
        b[page * 4096..(page + 1) * 4096].fill(0xCD);
        fs::write(&path, b).expect("write");
    }
}

// ------------------------------------------------------------ the engine

#[test]
fn a_fresh_data_folder_is_clean() {
    let fx = fixture();
    let r = fx.run(&["data", "metadata"]);
    assert!(r.healthy(), "{}", r.text());
}

#[test]
fn no_database_is_a_new_install() {
    let fx = fixture();
    for n in ["server.db", "server.db-wal", "server.db-shm"] {
        let _ = fs::remove_file(fx.env.data.join(n));
    }
    let r = fx.run(&["data", "metadata"]);
    assert!(r.healthy(), "{}", r.text());
    fx.issue(&r, "database:new");
}

#[test]
fn every_issue_says_what_and_how_safe() {
    let fx = fixture();
    fs::write(fx.env.data.join("reset-request.json"), "not json").expect("file");
    fs::write(fx.env.data.join("a.tmp"), "x").expect("file");
    make_old(&fx.env.data.join("a.tmp"), Duration::from_secs(72 * 3600));
    fs::remove_dir_all(&fx.env.transcode).expect("remove");
    let r = fx.run(&[]);
    assert!(!r.issues.is_empty());
    for i in &r.issues {
        assert!(
            !i.what.is_empty() && !i.title.is_empty() && !i.key.is_empty() && !i.check.is_empty(),
            "incomplete: {i:?}"
        );
        assert!(
            i.not_checked || i.severity == Severity::Info || !i.fix.is_empty() || !i.steps.is_empty(),
            "no word on the fix: {i:?}"
        );
        assert!(!(i.safety == Safety::Manual && i.can_fix()), "a manual issue says it can be fixed: {}", i.key);
    }
    assert!(r.json().contains("\"safety\""));
    assert!(r.text().contains("Fix ("));
}

#[test]
fn only_selects_ids_and_areas() {
    assert!(selected(&["nothing-like-this".into()]).is_err());
    let list = selected(&["modules".into(), "ffmpeg".into()]).expect("known");
    assert!(list.iter().all(|c| c.area == Area::Modules || c.id == "ffmpeg"));
    assert!(list.iter().any(|c| c.id == "module-health"), "module-health is in the modules area, as in 0.9");
    for none in [vec![], vec![String::new()], vec![" ".to_string()]] {
        assert_eq!(selected(&none).expect("all").len(), all_checks().len());
    }
}

#[test]
fn the_check_ids_and_areas_are_the_ones_0_9_had() {
    let got: Vec<(&str, &str)> = all_checks().iter().map(|c| (c.id, c.area.word())).collect();
    let want = [
        ("database", "data"),
        ("database-links", "data"),
        ("database-size", "data"),
        ("temp-files", "data"),
        ("reset-state", "data"),
        ("restore-state", "data"),
        ("accounts", "data"),
        ("library-folders", "metadata"),
        ("missing-files", "metadata"),
        ("artwork-refs", "metadata"),
        ("artwork-orphans", "metadata"),
        ("matches", "metadata"),
        ("duplicates", "metadata"),
        ("nfo-files", "metadata"),
        ("metadata-files", "metadata"),
        ("module-state", "modules"),
        ("module-versions", "modules"),
        ("module-updates", "modules"),
        ("module-helpers", "modules"),
        ("config-file", "install"),
        ("ffmpeg", "install"),
        ("folders", "install"),
        ("disk-space", "install"),
        ("port", "install"),
        ("firewall", "install"),
        ("leftover-processes", "install"),
        ("layout", "install"),
        ("smart-app-control", "install"),
        ("module-health", "modules"),
        ("p2p-reach", "features"),
        ("module-overrides", "features"),
    ];
    assert_eq!(got, want);
}

// ------------------------------------------------------------ data

#[test]
fn accounts_check_only_points_at_the_command() {
    let fx = fixture();
    assert!(fx.run(&["accounts"]).issues.is_empty(), "a new server has nothing wrong");
    fx.sql(
        "INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES ('kid', 'kid', 'kids', '', 1)",
    );
    let r = fx.run(&["accounts"]);
    let i = fx.issue(&r, "accounts:no-admin");
    assert!(!i.can_fix() && r.fixable == 0 && i.steps.join(" ").contains("reset-password"));
    assert!(find_check("accounts").is_some_and(|c| c.fix.is_none()), "this check must never have a fix");
    fx.sql("INSERT INTO accounts (name, name_key, role, password_hash, created_at) VALUES ('owner', 'owner', 'admin', 'hash', 1)");
    assert!(fx.run(&["accounts"]).issues.is_empty());
}

#[test]
fn a_damaged_database_is_rebuilt_and_the_old_file_kept() {
    let fx = fixture();
    fx.corrupt();
    let r = fx.run(&["data"]);
    let i = r.find("database:damaged").or_else(|| r.find("database:unreadable")).expect("found");
    assert!(i.severity == Severity::Problem && i.safety == Safety::Careful && i.exclusive);
    // Reading through damage decides nothing about artwork.
    let r2 = fx.run(&["data", "artwork-orphans"]);
    assert!(r2.find("meta:unused artwork").is_some(), "{}", r2.text());
    let r = fx.run(&["database"]);
    let res = fx.fix_all(&r);
    assert!(res.len() == 1 && !res[0].restart && res[0].done.contains("rows were saved"), "{res:?}");
    assert!(fs::metadata(Path::new(&res[0].copy).join("replaced").join("server.db")).expect("old file kept").len() > 0);
    let db = wms_db::Db::open(&fx.env.data).expect("the server can open the result");
    drop(db);
    let c = fx.conn();
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).expect("check");
    assert_eq!(ok, "ok");
    let kept: String =
        c.query_row("SELECT value FROM settings WHERE key = 'aaa-keepMe'", [], |r| r.get(0)).expect("kept");
    assert_eq!(kept, "yes");
    let n: i64 = c.query_row("SELECT count(*) FROM settings", [], |r| r.get(0)).expect("count");
    assert!((2000..3001).contains(&n), "{n} rows saved");
    drop(c);
    assert!(fx.run(&["data"]).healthy());
    assert!(wms_backup::repair::last(&fx.env.data).is_some_and(|r| r.ok));
}

#[test]
fn recovery_in_a_server_waits_for_its_next_start() {
    let mut fx = fixture();
    // Tables another part of the server keeps come through too.
    let area = wms_db::Area::new("extra", &["CREATE TABLE extra_things (name TEXT);"]);
    fx.sql("CREATE TABLE extra_things (name TEXT); INSERT INTO extra_things (name) VALUES ('kept')");
    fx.env.areas = vec![area];
    fx.corrupt();
    fx.env.in_server = true;
    let r = fx.run(&["database"]);
    let res = fx.fix_all(&r);
    assert!(res[0].restart, "{res:?}");
    assert!(wms_backup::repair::pending(&fx.env.data).is_some(), "nothing is waiting");
    let applied = wms_backup::repair::apply(&fx.env.data).expect("a request");
    assert!(applied.ok, "{applied:?}");
    wms_db::Db::open(&fx.env.data).expect("opens");
    let kept: String = fx.conn().query_row("SELECT name FROM extra_things", [], |r| r.get(0)).expect("row");
    assert_eq!(kept, "kept");
    assert!(wms_backup::repair::pending(&fx.env.data).is_none());
}

#[test]
fn a_file_that_is_no_database_is_never_replaced_by_nothing() {
    let fx = fixture();
    let path = fx.env.db_path();
    for n in ["server.db-wal", "server.db-shm"] {
        let _ = fs::remove_file(fx.env.data.join(n));
    }
    let junk: Vec<u8> = (0..8192u32).map(|i| i as u8).collect();
    fs::write(&path, &junk).expect("junk");
    let r = fx.run(&["data", "metadata"]);
    let i = fx.issue(&r, "database:unreadable");
    assert!(i.can_fix());
    assert!(r.find("meta:unused artwork").is_some() || r.find("meta:library folders").is_some(), "{}", r.text());
    let res = apply_fixes(&fx.env, &[i], "");
    assert!(!res[0].ok && res[0].error.contains("wasn't replaced"), "{res:?}");
    assert_eq!(fs::read(&path).expect("read"), junk, "the file changed");
}

#[test]
fn rows_that_point_at_nothing_are_found_and_removed() {
    let fx = fixture();
    {
        let c = fx.conn();
        c.pragma_update(None, "foreign_keys", false).expect("off");
        c.execute(
            "INSERT INTO sessions (account_id, token_hash, device, created_at, last_seen_at, expires_at) VALUES (99, x'01', 'x', 1, 1, 1)",
            [],
        )
        .expect("row");
        c.execute("INSERT INTO library_folders (library_id, position, path) VALUES (77, 0, '/x')", []).expect("row");
    }
    let r = fx.run(&["database-links"]);
    let i = fx.issue(&r, "database-links");
    assert!(i.safety == Safety::Careful && i.count == 2, "{i:?}");
    let res = fx.fix_all(&r);
    assert!(res[0].done.starts_with("2 leftover"), "{res:?}");
    assert!(fx.run(&["database-links"]).issues.is_empty());
}

#[test]
fn a_big_journal_and_empty_space_are_notes_with_safe_fixes() {
    let fx = fixture();
    let wal = fx.env.data.join("server.db-wal");
    let f = fs::File::create(&wal).expect("wal");
    f.set_len(70 << 20).expect("size");
    drop(f);
    let r = fx.run(&["database-size"]);
    let i = fx.issue(&r, "database-size:wal");
    assert!(i.safety == Safety::Safe && i.severity == Severity::Info);
    let _ = fs::remove_file(&wal);
}

#[test]
fn temp_files_are_moved_aside_and_stream_folders_removed() {
    let mut fx = fixture();
    let stray = fx.env.data.join("server.db.tmp");
    let fresh = fx.env.data.join("other.tmp");
    let seg = fx.env.transcode.join("v-1234-r1");
    // That folder is the owner's choice, and can hold things of theirs.
    let mine = fx.env.transcode.join("holiday videos");
    fs::create_dir_all(&mine).expect("dir");
    fs::write(fx.env.transcode.join("notes.txt"), "mine").expect("file");
    fs::write(&stray, "x").expect("file");
    make_old(&stray, Duration::from_secs(72 * 3600));
    fs::write(&fresh, "x").expect("file");
    fs::create_dir_all(&seg).expect("dir");
    fs::write(seg.join("0.ts"), "x").expect("file");
    // With a server up, working files are its own.
    fx.env.in_server = true;
    let r = fx.run(&["temp-files"]);
    assert_eq!(fx.issue(&r, "temp-files").count, 1);
    fx.env.in_server = false;
    let r = fx.run(&["temp-files"]);
    assert_eq!(fx.issue(&r, "temp-files").count, 2);
    let res = fx.fix_all(&r);
    assert!(!stray.exists());
    assert!(Path::new(&res[0].copy).join("removed").join("server.db.tmp").exists(), "not in the safety copy");
    assert!(!seg.exists(), "converted video is still there");
    assert!(fresh.exists(), "a new temp file may still be in use");
    assert!(mine.exists() && fx.env.transcode.join("notes.txt").exists(), "the owner's things went");
}

#[test]
fn reset_and_repair_requests_that_are_stuck() {
    let fx = fixture();
    let request = fx.env.data.join("reset-request.json");
    fs::write(&request, r#"{"mode":"keep-copy","at":"2026-01-01T00:00:00Z"}"#).expect("file");
    assert!(fx.run(&["reset-state"]).issues.is_empty(), "a request in progress was called stale");
    make_old(&request, Duration::from_secs(3600));
    let r = fx.run(&["reset-state"]);
    assert_eq!(fx.issue(&r, "reset-state:stale").safety, Safety::Careful);
    let res = fx.fix_all(&r);
    assert!(!request.exists());
    assert!(Path::new(&res[0].copy).join("removed").join("reset-request.json").exists());
    // Half done: the data moved into a copy.
    let name = "before-reset-20260101-000000";
    fs::create_dir(fx.env.data.join(name)).expect("dir");
    fs::rename(fx.env.db_path(), fx.env.data.join(name).join("server.db")).expect("move");
    for n in ["server.db-wal", "server.db-shm"] {
        let _ = fs::remove_file(fx.env.data.join(n));
    }
    let r = fx.run(&["reset-state"]);
    let i = fx.issue(&r, "reset-state:half");
    assert!(i.severity == Severity::Problem && i.exclusive);
    fx.fix_all(&r);
    let v: serde_json::Value = serde_json::from_slice(&fs::read(&request).expect("request")).expect("json");
    assert_eq!((v["mode"].as_str(), v["copy"].as_str()), (Some("restore"), Some(name)));
}

#[test]
fn restore_requests_that_are_stuck() {
    let fx = fixture();
    let request = fx.env.data.join("restore-request.json");
    fs::write(&request, r#"{"mode":"restore"}"#).expect("file");
    fs::create_dir(fx.env.data.join("restore-staged")).expect("dir");
    assert!(fx.run(&["restore-state"]).issues.is_empty());
    make_old(&request, Duration::from_secs(3600));
    let r = fx.run(&["restore-state"]);
    assert_eq!(fx.issue(&r, "restore-state:stale").safety, Safety::Careful);
    fx.fix_all(&r);
    assert!(!request.exists() && !fx.env.data.join("restore-staged").exists());
    // Cut off part way.
    let copy = backups_dir(&fx.env.data).join("before-restore-20260101-000000");
    fs::create_dir_all(&copy).expect("dir");
    fs::write(copy.join("journal.json"), r#"{"state":"applying"}"#).expect("file");
    let r = fx.run(&["restore-state"]);
    let i = fx.issue(&r, "restore-state:cut-off");
    assert!(i.severity == Severity::Problem && !i.can_fix());
}

#[test]
fn safety_copies_are_kept_and_pruned() {
    let fx = fixture();
    let root = backups_dir(&fx.env.data);
    for n in 0..7 {
        fs::create_dir_all(root.join(format!("before-repair-2026010{n}-000000"))).expect("dir");
    }
    fs::create_dir(root.join("something-of-yours")).expect("dir");
    let mut ctx = FixContext::new("");
    ctx.ensure_copy(&fx.env).expect("a copy");
    let dir = ctx.copy_dir().expect("made").to_path_buf();
    assert!(dir.file_name().is_some_and(|n| n.to_string_lossy().starts_with("before-repair-")));
    // The online backup's copy is a database of its own.
    let c = Connection::open(dir.join("server.db")).expect("copy");
    let n: i64 = c.query_row("SELECT count(*) FROM libraries", [], |r| r.get(0)).expect("rows");
    assert_eq!(n, 1);
    assert_eq!(safety_copies(&fx.env.data).len(), 5);
    assert!(root.join("something-of-yours").exists(), "something that isn't a safety copy was removed");
}

#[test]
fn the_safety_copy_of_a_damaged_database_is_its_files() {
    let fx = fixture();
    fx.corrupt();
    let mut ctx = FixContext::new("");
    ctx.ensure_copy(&fx.env).expect("a copy");
    assert!(fs::metadata(ctx.copy_dir().expect("made").join("server.db")).expect("copy").len() > 0);
}

#[test]
fn an_exclusive_fix_is_refused_while_a_server_runs() {
    let fx = fixture();
    let held = wms_db::Db::open(&fx.env.data).expect("a server");
    assert!(fx.env.server_up());
    let mut i = Issue::new("database:damaged", Severity::Problem, Safety::Careful, "x").exclusive(true);
    i.check = "database".into();
    let res = apply_fixes(&fx.env, &[&i], "");
    assert!(!res[0].ok && res[0].error.contains("while the server is running"), "{res:?}");
    drop(held);
    // The database lets go of its lock as its threads finish, which can take a moment on a busy machine.
    let free = (0..100).any(|_| {
        if fx.env.server_up() {
            std::thread::sleep(Duration::from_millis(50));
            false
        } else {
            true
        }
    });
    assert!(free);
}

// ------------------------------------------------------------ modules

/// The module host's tables, made once.
fn module_tables(fx: &Fx) {
    if fx.conn().prepare("SELECT 1 FROM modules").is_ok() {
        return;
    }
    // A program another test starts holds this one's lock too, for the moment before it runs.
    let db = (0..1000)
        .find_map(|_| wms_db::Db::open(&fx.env.data).map_err(|_| std::thread::sleep(Duration::from_millis(20))).ok())
        .expect("a database");
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
        .block_on(db.area(wms_modules::area()))
        .expect("the modules' tables");
    drop(db);
    // The module manager's columns, where the area doesn't have them yet.
    for column in ["previous TEXT", "pending TEXT", "removed INTEGER NOT NULL DEFAULT 0"] {
        let _ = fx.conn().execute_batch(&format!("ALTER TABLE modules ADD COLUMN {column}"));
    }
}

/// Installs a version as the module host does: its files, the list of digests its publisher signed, and its row. The
/// first one installed is the version in use.
fn install(fx: &Fx, id: &str, version: &str, server: &str) -> PathBuf {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use ed25519_dalek::{Signer, SigningKey};
    use sha2::{Digest, Sha256};
    module_tables(fx);
    let folder = fx.env.modules_dir().join(id).join(version);
    let manifest = serde_json::json!({
        "id": id, "name": "Test", "version": version, "publisher": "someone", "license": "MIT", "status": "stable",
        "summary": "Says hello.", "api": "7", "server": server, "permissions": [],
    });
    let mut list = String::new();
    for (name, text) in [("bin/helper", format!("{id} {version}")), ("witty.json", manifest.to_string())] {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().expect("a folder")).expect("dir");
        fs::write(path, &text).expect("file");
        let digest: String = Sha256::digest(&text).iter().map(|b| format!("{b:02x}")).collect();
        list.push_str(&format!("{digest}  {name}\n"));
    }
    let key = SigningKey::from_bytes(&[7; 32]);
    let by = format!("ed25519:{}", STANDARD.encode(key.verifying_key().as_bytes()));
    let line = format!("{by} {}\n", STANDARD.encode(key.sign(list.as_bytes()).to_bytes()));
    fs::create_dir_all(folder.join("META-INF")).expect("dir");
    fs::write(folder.join("META-INF/DIGESTS"), list).expect("list");
    fs::write(folder.join("META-INF/SIGNATURE"), line).expect("signature");
    fx.conn()
        .execute(
            "INSERT INTO modules (id, version, signed_by, enabled, grants, installed_at) VALUES (?1, ?2, ?3, 1, '[\"x\"]', 1)
             ON CONFLICT (id) DO NOTHING",
            params![id, version, by],
        )
        .expect("row");
    folder
}

/// The version in use, whether it's on, and what it was agreed to.
fn in_use(fx: &Fx, id: &str) -> (String, bool, String) {
    let read = |r: &wms_db::rusqlite::Row<'_>| Ok((r.get(0)?, r.get(1)?, r.get(2)?));
    fx.conn().query_row("SELECT version, enabled, grants FROM modules WHERE id = ?1", [id], read).expect("a row")
}

#[test]
fn a_whole_module_is_healthy_and_so_is_a_server_with_none() {
    let fx = fixture();
    assert!(fx.run(&["modules"]).healthy(), "no module was ever installed");
    install(&fx, "wittydvd", "1.2.3", ">=0.10.0-alpha");
    let r = fx.run(&["module-state", "module-versions", "module-updates"]);
    assert!(r.issues.is_empty(), "{}", r.text());
}

#[test]
fn a_changed_module_makes_way_for_the_one_before_and_is_off() {
    let fx = fixture();
    let now = install(&fx, "wittydvd", "1.2.3", ">=0.10.0-alpha");
    let before = install(&fx, "wittydvd", "1.0.0", ">=0.10.0-alpha");
    fx.sql("UPDATE modules SET previous = '1.0.0'");
    fs::write(now.join("bin/helper"), "something else").expect("file");
    let r = fx.run(&["module-versions"]);
    let i = fx.issue(&r, "module-versions:wittydvd:1.2.3");
    assert!(i.severity == Severity::Problem && i.safety == Safety::Safe && i.exclusive, "{i:?}");
    assert!(i.what.contains("bin/helper was changed"), "{}", i.what);
    assert!(i.options.len() == 1 && i.options[0].network);
    let res = fx.fix_all(&r);
    assert!(!now.exists() && before.exists());
    assert!(Path::new(&res[0].copy).join("removed/modules/wittydvd/1.2.3/bin/helper").exists(), "no safety copy of it");
    // What it may do is agreed to again.
    assert_eq!(in_use(&fx, "wittydvd"), ("1.0.0".into(), false, "[]".into()));
    assert!(fx.run(&["module-versions"]).issues.is_empty());
}

#[test]
fn what_can_be_wrong_with_a_module_is_said() {
    let fx = fixture();
    let ours = ">=0.10.0-alpha";
    fs::write(install(&fx, "added", "1.0.0", ours).join("bin/more"), "x").expect("file");
    fs::remove_file(install(&fx, "gone", "1.0.0", ours).join("bin/helper")).expect("removed");
    fs::write(install(&fx, "resigned", "1.0.0", ours).join("META-INF/DIGESTS"), "").expect("file");
    install(&fx, "stranger", "1.0.0", ours);
    fx.sql("UPDATE modules SET signed_by = 'ed25519:someone' WHERE id = 'stranger'");
    fs::remove_dir_all(install(&fx, "missing", "1.0.0", ours)).expect("removed");
    install(&fx, "later", "1.0.0", ">=0.10.5");
    let r = fx.run(&["module-versions"]);
    for (id, severity, said) in [
        ("added", Severity::Problem, "bin/more isn't one of its files"),
        ("gone", Severity::Problem, "bin/helper has gone"),
        ("resigned", Severity::Problem, "the signature doesn't match"),
        ("stranger", Severity::Problem, "signed with another key"),
        ("missing", Severity::Problem, "its folder has gone"),
        ("later", Severity::Warn, "It runs on servers >=0.10.5"),
    ] {
        let i = fx.issue(&r, &format!("module-versions:{id}:1.0.0"));
        assert!(i.severity == severity && i.what.contains(said), "{id}: {} {}", i.title, i.what);
    }
    fx.fix_all(&r);
    // With no version before it, a module stays on the list with its settings, off.
    assert_eq!(in_use(&fx, "gone"), ("1.0.0".into(), false, "[\"x\"]".into()));
    assert!(fx.run(&["module-versions"]).issues.is_empty());
}

#[test]
fn a_version_before_that_cant_read_the_data_isnt_gone_back_to() {
    let fx = fixture();
    let now = install(&fx, "m", "2.0.0", ">=0.10.0-alpha");
    install(&fx, "m", "1.0.0", ">=0.10.0-alpha");
    fx.sql(
        "CREATE TABLE IF NOT EXISTS module_data_format (module TEXT PRIMARY KEY, format INTEGER, moving INTEGER DEFAULT 0);
         INSERT INTO module_data_format (module, format) VALUES ('m', 2); UPDATE modules SET previous = '1.0.0';",
    );
    fs::remove_file(now.join("bin/helper")).expect("removed");
    fx.fix_all(&fx.run(&["module-versions"]));
    assert_eq!((in_use(&fx, "m").0.as_str(), in_use(&fx, "m").1), ("2.0.0", false));
}

#[test]
fn a_module_accepted_for_another_server_is_left_alone() {
    let fx = fixture();
    let folder = install(&fx, "later", "1.0.0", ">=0.10.5");
    assert_eq!(fx.run(&["module-versions"]).issues.len(), 1, "nobody accepted it");
    fx.sql("UPDATE modules SET accepted = '[\"server\"]'");
    assert!(fx.run(&["module-versions"]).issues.is_empty(), "an administrator accepted that");
    // Only that was accepted: a changed file is still found.
    fs::write(folder.join("bin/helper"), "something else").expect("file");
    let r = fx.run(&["module-versions"]);
    assert!(fx.issue(&r, "module-versions:later:1.0.0").what.contains("bin/helper was changed"));
}

#[test]
fn installs_that_stopped_partway_are_tidied() {
    let fx = fixture();
    let used = install(&fx, "wittydvd", "1.2.3", ">=0.10.0-alpha");
    let own = fx.env.modules_dir().join("wittydvd");
    let (staged, unused, fresh) = (own.join(".new-123"), own.join("1.0.0"), own.join(".new-456"));
    let package = fx.env.modules_dir().join("upload.tmp");
    let (work, working) = (fx.env.modules_dir().join(".in-123"), fx.env.modules_dir().join(".in-456"));
    for d in [&staged, &unused, &fresh, &work, &working] {
        fs::create_dir(d).expect("dir");
    }
    fs::write(work.join("witty.json"), "{}").expect("file");
    fs::write(&package, "x").expect("file");
    for old in [&staged, &unused, &package, &used, &work] {
        make_old(old, Duration::from_secs(7200));
    }
    let r = fx.run(&["module-updates"]);
    assert_eq!(fx.issue(&r, "module-updates").count, 4);
    fx.fix_all(&r);
    assert!(!staged.exists() && !unused.exists() && !package.exists() && !work.exists());
    assert!(used.exists() && fresh.exists() && working.exists(), "one in use, and one that may still be going on");
}

#[test]
fn a_module_list_that_cant_be_believed_is_said_and_followed_nowhere() {
    let fx = fixture();
    install(&fx, "m", "1.0.0", ">=0.10.0-alpha");
    fx.sql("UPDATE modules SET version = '../../../media'");
    let r = fx.run(&["module-state", "module-versions", "module-updates"]);
    assert_eq!(fx.issue(&r, "module-state").safety, Safety::Manual);
    assert_eq!(r.issues.len(), 1, "{}", r.text());
}

struct FakeOps(std::sync::Mutex<Vec<String>>);
impl ModuleOps for FakeOps {
    fn rollback(&self, id: &str) -> Result<(), String> {
        self.0.lock().expect("lock").push(format!("rollback {id}"));
        Ok(())
    }
    fn turn_off(&self, id: &str) -> Result<(), String> {
        self.0.lock().expect("lock").push(format!("off {id}"));
        Ok(())
    }
    fn install(&self, id: &str) -> Result<(), String> {
        self.0.lock().expect("lock").push(format!("install {id}"));
        Ok(())
    }
}

#[test]
fn a_running_server_changes_modules_in_memory_and_can_reinstall() {
    let mut fx = fixture();
    fs::remove_file(install(&fx, "m", "1.0.0", ">=0.10.0-alpha").join("bin/helper")).expect("removed");
    let ops = Arc::new(FakeOps(Default::default()));
    fx.env.modules = Some(ops.clone());
    let r = fx.run(&["module-versions"]);
    let i = fx.issue(&r, "module-versions:m:1.0.0");
    assert!(!i.exclusive);
    let res = apply_fixes(&fx.env, &[i], "reinstall");
    assert!(res[0].ok && res[0].done.contains("reinstall has started"), "{res:?}");
    assert_eq!(*ops.0.lock().expect("lock"), ["rollback m", "install m"].map(String::from));
}

fn proc(pid: u32, exe: &str, cmd: &str) -> ProcInfo {
    ProcInfo { pid, exe: exe.into(), cmdline: cmd.into() }
}

#[test]
fn only_our_processes_are_recognised() {
    let dir = Path::new("/data/modules");
    let list = [
        proc(10, "/data/modules/wittydvd/1.0.0/helper", "helper"),
        proc(11, "/usr/bin/helper", "/data/modules/wittydvd"),
        proc(12, "/data/modules2/helper", ""),
    ];
    let got = helpers_of(&list, dir);
    assert_eq!(got.iter().map(|p| p.pid).collect::<Vec<_>>(), [10]);
    let t = "/data/transcode";
    let ff = [
        proc(20, "/usr/bin/ffmpeg", &format!("ffmpeg -i x {t}/v-1234-r1/out.m3u8")),
        proc(21, "/usr/bin/ffmpeg", "ffmpeg -i x /home/me/mine.mkv"),
        proc(22, "/usr/bin/vlc", &format!("vlc {t}/v-1234-r1/out.m3u8")),
        // Someone's own conversion, using the same folder.
        proc(23, "/usr/bin/ffmpeg", &format!("ffmpeg -i {t}/holiday.mkv out.mp4")),
    ];
    assert_eq!(ffmpegs_of(&ff, Path::new(t)).iter().map(|p| p.pid).collect::<Vec<_>>(), [20]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_leftover_helper_is_ended() {
    let fx = fixture();
    let dir = fx.env.modules_dir().join("wittydvd").join("1.0.0");
    fs::create_dir_all(&dir).expect("dir");
    let Ok(sleep) = which_sleep() else { return };
    let exe = dir.join("helper");
    fs::copy(sleep, &exe).expect("copy");
    let mut child = match std::process::Command::new(&exe).arg("30").spawn() {
        Ok(c) => c,
        Err(_) => return, // can't run a copy here
    };
    // A multi-call program (busybox) copied under another name ends at once: nothing to find then.
    std::thread::sleep(Duration::from_millis(200));
    if child.try_wait().ok().flatten().is_some() {
        return;
    }
    let mut r = fx.run(&["module-helpers"]);
    for _ in 0..100 {
        if r.find("module-helpers").is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
        r = fx.run(&["module-helpers"]);
    }
    let i = fx.issue(&r, "module-helpers");
    assert!(i.safety == Safety::Safe && i.count == 1);
    fx.fix_all(&r);
    let status = (0..100).find_map(|_| {
        std::thread::sleep(Duration::from_millis(50));
        child.try_wait().ok().flatten()
    });
    if status.is_none() {
        let _ = child.kill();
        panic!("it's still running");
    }
}

#[cfg(target_os = "linux")]
fn which_sleep() -> Result<PathBuf, ()> {
    ["/bin/sleep", "/usr/bin/sleep"].iter().map(PathBuf::from).find(|p| p.exists()).ok_or(())
}

// ------------------------------------------------------------ install

#[test]
fn ffmpeg_that_is_missing_is_a_problem_with_steps() {
    let mut fx = fixture();
    fx.env.ffmpeg = Some(fx.env.data.join("no-such-ffmpeg"));
    let r = fx.run(&["ffmpeg"]);
    let i = fx.issue(&r, "ffmpeg");
    assert!(i.severity == Severity::Problem && !i.can_fix() && !i.steps.is_empty());
}

#[cfg(unix)]
#[test]
fn ffmpeg_that_runs_is_fine() {
    use std::os::unix::fs::PermissionsExt;
    let mut fx = fixture();
    for name in ["ffmpeg", "ffprobe"] {
        let p = fx.env.data.join(name);
        fs::write(&p, "#!/bin/sh\necho ffmpeg version test\n").expect("script");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).expect("mode");
    }
    fx.env.ffmpeg = Some(fx.env.data.join("ffmpeg"));
    fx.env.ffprobe = Some(fx.env.data.join("ffprobe"));
    assert!(fx.run(&["ffmpeg"]).issues.is_empty());
}

#[test]
fn config_problems() {
    let mut fx = fixture();
    fx.env.config_error = Some("config.toml: unknown field `lisen`".into());
    let r = fx.run(&["config-file"]);
    let i = fx.issue(&r, "config-file:bad");
    assert!(i.severity == Severity::Problem && i.what.contains("lisen"));
    fx.env.config_error = None;
    fx.env.ffmpeg = Some(PathBuf::from("no/such/ffmpeg"));
    fx.env.config_file = Some(fx.env.data.join("config.toml"));
    fx.issue(&fx.run(&["config-file"]), "config-file:ffmpeg");
}

#[test]
fn folders_missing_and_wrong() {
    let mut fx = fixture();
    fs::remove_dir_all(&fx.env.transcode).expect("remove");
    let r = fx.run(&["folders"]);
    assert_eq!(fx.issue(&r, "folders:missing").safety, Safety::Safe);
    fx.fix_all(&r);
    assert!(fx.env.transcode.is_dir());
    let file = fx.env.data.join("afile");
    fs::write(&file, "").expect("file");
    fx.env.log_dir = file;
    fx.issue(&fx.run(&["folders"]), "folders:log");
}

#[test]
fn port_and_firewall() {
    let mut fx = fixture();
    fx.env.listen = Some("nonsense".into());
    assert!(fx.run(&["port"]).find("port:address").is_some());
    fx.env.listen = Some("127.0.0.1:9".into());
    assert!(fx.run(&["firewall"]).issues.is_empty(), "on this machine only, a firewall can't matter");
    fx.env.listen = Some("[::]:9797".into());
    let r = fx.run(&["firewall"]);
    let i = fx.issue(&r, "firewall");
    assert!(!i.can_fix() && !i.steps.is_empty() && i.severity == Severity::Info);
}

/// A server on 127.0.0.1 and an ephemeral port that answers what the doctor asks, as one of ours or as something else.
fn fake_server(body: &'static str) -> (u16, std::thread::JoinHandle<()>, Arc<std::sync::atomic::AtomicBool>) {
    use std::{
        io::Read,
        net::TcpListener,
        sync::atomic::{AtomicBool, Ordering},
    };
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let t = std::thread::spawn(move || {
        for s in listener.incoming() {
            if flag.load(Ordering::Relaxed) {
                return;
            }
            let Ok(mut s) = s else { continue };
            let mut buf = [0u8; 512];
            let _ = s.read(&mut buf);
            let _ = write!(s, "HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n{body}");
        }
    });
    (port, t, stop)
}

fn stop_server(port: u16, t: std::thread::JoinHandle<()>, stop: Arc<std::sync::atomic::AtomicBool>) {
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = std::net::TcpStream::connect(("127.0.0.1", port));
    t.join().expect("thread");
}

#[test]
fn a_port_in_use_by_another_server_or_program_is_named_and_its_own_server_is_fine() {
    let mut fx = fixture();
    let (port, t, stop) = fake_server(r#"{"ok":true,"instance":"a1"}"#);
    fx.env.listen = Some(format!("127.0.0.1:{port}"));
    // Nothing runs on this folder, so the server that answers is another one.
    assert_eq!(fx.issue(&fx.run(&["port"]), "port:other").severity, Severity::Warn);
    // The one that runs on this folder has its port, as it should.
    let lock = std::fs::File::create(fx.env.data.join("server.lock")).expect("a lock file");
    lock.lock().expect("the lock");
    let says = |instance: &str, version: &str| {
        let text = format!(r#"{{"pid":1,"instance":"{instance}","version":"{version}"}}"#);
        std::fs::write(fx.env.data.join("instance.json"), text).expect("instance.json");
    };
    says("a1", &fx.env.version);
    assert!(fx.run(&["port"]).issues.is_empty());
    says("a1", "0.9.0");
    assert_eq!(fx.issue(&fx.run(&["port"]), "port:version").severity, Severity::Warn);
    says("b2", &fx.env.version);
    assert_eq!(fx.issue(&fx.run(&["port"]), "port:other").severity, Severity::Warn);
    drop(lock);
    stop_server(port, t, stop);
    let (port, t, stop) = fake_server(r#"{"server":"Something else"}"#);
    fx.env.listen = Some(format!("127.0.0.1:{port}"));
    let r = fx.run(&["port"]);
    assert_eq!(fx.issue(&r, "port").severity, Severity::Problem);
    stop_server(port, t, stop);
}

#[test]
fn try_port_binds_only_on_loopback_and_lets_go() {
    let mut fx = fixture();
    let free = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        l.local_addr().expect("addr").port()
    };
    fx.env.listen = Some(format!("127.0.0.1:{free}"));
    fx.env.try_port = true;
    assert!(fx.run(&["port"]).issues.is_empty());
    assert!(std::net::TcpListener::bind(("127.0.0.1", free)).is_ok(), "the doctor let go of the port");
}

#[test]
fn layout_warns_about_data_inside_the_program() {
    let mut fx = fixture();
    fx.env.program = fx.env.data.parent().map(Path::to_path_buf);
    fx.issue(&fx.run(&["layout"]), "layout:inside-program");
    fx.env.portable = true;
    assert!(fx.run(&["layout"]).issues.is_empty(), "portable is meant to be like that");
}

struct FakeControl(Option<AppControlState>, Vec<String>);
impl AppControl for FakeControl {
    fn state(&self) -> Option<AppControlState> {
        self.0
    }
    fn unsigned(&self, _: &Path) -> std::io::Result<Vec<String>> {
        Ok(self.1.clone())
    }
}

#[test]
fn smart_app_control_through_the_hook() {
    let mut fx = fixture();
    assert!(fx.run(&["smart-app-control"]).issues.is_empty(), "not Windows: nothing to say");
    install(&fx, "m", "1.0.0", ">=0.10.0-alpha");
    fx.env.app_control = Some(Arc::new(FakeControl(Some(AppControlState::On), vec!["helper.exe".into()])));
    let r = fx.run(&["smart-app-control"]);
    assert_eq!(fx.issue(&r, "smart-app-control").severity, Severity::Problem);
    fx.env.app_control = Some(Arc::new(FakeControl(Some(AppControlState::Off), vec![])));
    assert_eq!(fx.issue(&fx.run(&["smart-app-control"]), "smart-app-control").severity, Severity::Info);
}

// ------------------------------------------------------------ features

struct FakeFeatures(FeatureState);
impl Features for FakeFeatures {
    fn state(&self) -> FeatureState {
        self.0.clone()
    }
}

fn feature_keys(fx: &mut Fx, state: FeatureState) -> Vec<(String, Severity)> {
    fx.env.features = Some(Arc::new(FakeFeatures(state)));
    let r = fx.run(&["module-health", "p2p-reach", "module-overrides"]);
    r.issues.iter().map(|i| (i.key.clone(), i.severity)).collect()
}

#[test]
fn feature_findings() {
    let mut fx = fixture();
    let m = |id: &str, f: &dyn Fn(&mut ModuleHealth)| {
        let mut h = ModuleHealth {
            id: id.into(),
            name: id.into(),
            state: "installed".into(),
            delivery: "helper".into(),
            running: true,
            ..Default::default()
        };
        f(&mut h);
        h
    };
    let state = FeatureState {
        p2p: Some(P2pState {
            on: true,
            running: true,
            reachability: "private".into(),
            nat_udp: "strict".into(),
            relay_layer: true,
            port_map_layer: true,
            mapping_error: "no UPnP".into(),
            ..Default::default()
        }),
        overrides: vec![OverrideState {
            module: "wittydvd".into(),
            version: "0.4.0".into(),
            kinds: vec!["unsigned".into()],
            by: "admin".into(),
            at: 1_762_900_000,
            ..Default::default()
        }],
        modules: vec![
            m("wittyplay", &|h| {
                h.checks = vec!["host|x".into()];
                h.findings = vec![ModuleFinding {
                    check: "host".into(),
                    key: "permission".into(),
                    severity: "problem".into(),
                    title: "t".into(),
                    what: "w".into(),
                    steps: vec!["s".into()],
                }];
            }),
            m("wittytuner", &|h| {
                h.checks = vec!["c|x".into()];
                h.ask_error = "timed out".into();
            }),
            m("wittydvd", &|h| {
                h.running = false;
                h.last_failure = "it exited with status 2".into();
            }),
            m("wittycd", &|h| {
                h.state = "fallback".into();
                h.notice = "its signature doesn't check out".into();
            }),
            m("wittyphotos", &|_| {}),
            m("wittystats", &|h| h.state = "disabled".into()),
        ],
        sdui: None,
    };
    let got = feature_keys(&mut fx, state);
    let want = [
        ("p2p-reach", Severity::Problem),
        ("module-override-wittydvd", Severity::Warn),
        ("module-wittyplay-permission", Severity::Problem),
        ("module-health-wittytuner", Severity::Warn),
        ("module-health-wittydvd", Severity::Problem),
        ("module-health-wittycd", Severity::Problem),
    ];
    for (k, s) in want {
        assert!(got.iter().any(|g| g.0 == k && g.1 == s), "no {k}: {got:?}");
    }
    assert_eq!(got.len(), want.len(), "{got:?}");
    let r = fx.run(&["p2p-reach"]);
    let what = &fx.issue(&r, "p2p-reach").what;
    assert!(what.contains("strict NAT") && what.contains("no relay"), "{what}");
}

#[test]
fn features_on_a_healthy_server_and_with_none_running() {
    let mut fx = fixture();
    let state = FeatureState {
        p2p: Some(P2pState { on: true, running: true, reachability: "public".into(), ..Default::default() }),
        ..Default::default()
    };
    assert!(feature_keys(&mut fx, state).is_empty());
    // From the command line nothing is running: one note, not a finding per check.
    fx.env.features = None;
    let r = fx.run(&["module-health", "p2p-reach", "module-overrides"]);
    assert_eq!(r.issues.len(), 1);
    assert!(r.issues[0].not_checked);
}

// ------------------------------------------------------------ metadata, against a source with tables of its own

#[derive(Debug)]
struct FakeMeta;

impl FakeMeta {
    fn make(c: &Connection) {
        c.execute_batch(
            "CREATE TABLE IF NOT EXISTS titles (id INTEGER PRIMARY KEY, library_id INTEGER, kind TEXT, path TEXT, missing INTEGER DEFAULT 0, \
             poster TEXT DEFAULT '', provider TEXT DEFAULT '', provider_id TEXT DEFAULT '', title TEXT DEFAULT '')",
        )
        .expect("table");
    }
}

impl MetadataSource for FakeMeta {
    fn available(&self, c: &Connection) -> bool {
        c.prepare("SELECT 1 FROM titles LIMIT 0").is_ok()
    }
    fn for_each_item(&self, c: &Connection, each: &mut dyn FnMut(ItemRow) -> bool) -> Result<(), String> {
        let mut stmt =
            c.prepare("SELECT id, library_id, kind, path, missing FROM titles").map_err(|e| e.to_string())?;
        let mut rows = stmt.query([]).map_err(|e| e.to_string())?;
        while let Some(r) = rows.next().map_err(|e| e.to_string())? {
            let item = ItemRow {
                key: r.get::<_, i64>(0).map_err(|e| e.to_string())?.to_string(),
                library: r.get(1).map_err(|e| e.to_string())?,
                kind: r.get(2).map_err(|e| e.to_string())?,
                path: r.get(3).map_err(|e| e.to_string())?,
                missing: r.get::<_, i64>(4).map_err(|e| e.to_string())? != 0,
            };
            if !each(item) {
                break;
            }
        }
        Ok(())
    }
    fn set_missing(&self, tx: &Transaction, keys: &[String]) -> Result<(), String> {
        for k in keys {
            tx.execute("UPDATE titles SET missing = 1 WHERE id = ?1", [k]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn art_refs(&self, c: &Connection) -> Result<Vec<ArtRef>, String> {
        let mut stmt =
            c.prepare("SELECT id, poster FROM titles WHERE poster LIKE 'cache:%'").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ArtRef {
                    key: r.get::<_, i64>(0)?.to_string(),
                    name: r.get::<_, String>(1)?.trim_start_matches("cache:").to_string(),
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }
    fn clear_art_refs(&self, tx: &Transaction, keys: &[String]) -> Result<(), String> {
        for k in keys {
            tx.execute("UPDATE titles SET poster = '' WHERE id = ?1", [k]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn used_artwork(&self, c: &Connection) -> Result<HashSet<String>, String> {
        Ok(self.art_refs(c)?.into_iter().map(|a| a.name).collect())
    }
    fn matches(&self, c: &Connection) -> Result<Vec<MatchRow>, String> {
        let mut stmt = c.prepare("SELECT id, title, provider, provider_id FROM titles").map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok(MatchRow {
                    key: r.get::<_, i64>(0)?.to_string(),
                    title: r.get(1)?,
                    provider: r.get(2)?,
                    provider_id: r.get(3)?,
                })
            })
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<_, _>>().map_err(|e| e.to_string())
    }
    fn forget_matches(&self, tx: &Transaction, keys: &[String]) -> Result<(), String> {
        for k in keys {
            tx.execute("UPDATE titles SET provider = '', provider_id = '' WHERE id = ?1", [k])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn duplicates(&self, c: &Connection) -> Result<DuplicateSet, String> {
        let mut stmt = c
            .prepare("SELECT min(id), max(id), path FROM titles WHERE missing = 0 GROUP BY library_id, lower(path) HAVING count(*) > 1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((r.get::<_, i64>(0)?.to_string(), r.get::<_, i64>(1)?.to_string(), r.get::<_, String>(2)?))
            })
            .map_err(|e| e.to_string())?;
        let same = rows.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
        Ok(DuplicateSet { same, ..DuplicateSet::default() })
    }
    fn merge_duplicates(&self, tx: &Transaction, pairs: &[(String, String)]) -> Result<(), String> {
        for (_, drop) in pairs {
            tx.execute("DELETE FROM titles WHERE id = ?1", [drop]).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

fn with_titles() -> Fx {
    let mut fx = fixture();
    FakeMeta::make(&fx.conn());
    fx.env.metadata = Arc::new(FakeMeta);
    fx
}

impl Fx {
    fn title(&self, name: &str, with_file: bool, set: &str) -> i64 {
        let p = self.media.join(name);
        if with_file {
            fs::write(&p, "video").expect("file");
        }
        let c = self.conn();
        c.execute(
            "INSERT INTO titles (library_id, kind, path, title) VALUES (1, 'video', ?1, ?2)",
            params![p.to_string_lossy(), name],
        )
        .expect("row");
        let id = c.last_insert_rowid();
        if !set.is_empty() {
            c.execute(&format!("UPDATE titles SET {set} WHERE id = ?1"), [id]).expect("set");
        }
        id
    }
}

#[test]
fn library_folders_that_are_away_offer_a_remap() {
    let fx = fixture();
    assert!(fx.run(&["library-folders"]).issues.is_empty());
    fs::remove_file(fx.media.join("a.mkv")).expect("remove");
    let r = fx.run(&["library-folders"]);
    let i = r.issues.first().expect("an empty folder is away");
    assert!(i.key.starts_with("library-folders:") && i.input == "remap" && i.title.contains("is empty"), "{i:?}");
    fs::remove_dir_all(&fx.media).expect("remove");
    assert!(fx.run(&["library-folders"]).issues[0].title.contains("can't be reached"));
}

#[test]
fn titles_whose_files_have_gone_are_hidden_not_deleted() {
    let fx = with_titles();
    fx.title("good.mkv", true, "");
    let gone = fx.title("gone.mkv", false, "");
    // A folder that's away decides nothing about what's in it.
    fx.sql("INSERT INTO titles (library_id, kind, path) VALUES (2, 'video', '/nowhere/x.mkv')");
    let r = fx.run(&["missing-files"]);
    let i = fx.issue(&r, "missing-files");
    assert_eq!((i.count, i.names.clone()), (1, vec!["gone.mkv".to_string()]));
    fx.fix_all(&r);
    let hidden: i64 =
        fx.conn().query_row("SELECT missing FROM titles WHERE id = ?1", [gone], |r| r.get(0)).expect("row");
    assert_eq!(hidden, 1);
    assert!(fx.run(&["missing-files"]).issues.is_empty());
}

#[test]
fn artwork_that_has_gone_and_artwork_nothing_uses() {
    let fx = with_titles();
    fs::write(fx.env.images.join("up-keep.jpg"), "x").expect("file");
    fx.title("a.mkv", true, "poster = 'cache:up-keep.jpg'");
    fx.title("b.mkv", true, "poster = 'cache:up-gone.jpg'");
    let r = fx.run(&["artwork-refs"]);
    let i = fx.issue(&r, "artwork-refs");
    assert_eq!(i.names, ["up-gone.jpg"]);
    fx.fix_all(&r);
    assert!(fx.run(&["artwork-refs"]).issues.is_empty());
    // Orphans: old enough, named for what they are, used by nothing.
    let orphan = fx.env.images.join("up-orphan.jpg");
    let fresh = fx.env.images.join("up-fresh.jpg");
    let thumb_like = fx.env.images.join("r-keep.jpg");
    for p in [&orphan, &fresh, &thumb_like] {
        fs::write(p, "x").expect("file");
    }
    make_old(&orphan, Duration::from_secs(48 * 3600));
    make_old(&thumb_like, Duration::from_secs(48 * 3600));
    make_old(&fx.env.images.join("up-keep.jpg"), Duration::from_secs(48 * 3600));
    let r = fx.run(&["artwork-orphans"]);
    assert_eq!(fx.issue(&r, "artwork-orphans").names, ["up-orphan.jpg"]);
    let res = fx.fix_all(&r);
    assert!(!orphan.exists() && fresh.exists() && thumb_like.exists());
    assert!(Path::new(&res[0].copy).join("removed").join("cache").join("images").join("up-orphan.jpg").exists());
}

#[test]
fn all_artwork_gone_is_a_folder_problem() {
    let fx = with_titles();
    for n in 0..25 {
        fx.title(&format!("t{n}.mkv"), true, &format!("poster = 'cache:up-{n}.jpg'"));
    }
    let r = fx.run(&["artwork-refs"]);
    let i = fx.issue(&r, "artwork-refs:folder");
    assert!(i.severity == Severity::Problem && !i.can_fix());
}

#[test]
fn orphans_are_not_judged_on_a_damaged_database() {
    let fx = with_titles();
    fx.corrupt();
    let r = fx.run(&["data", "artwork-orphans"]);
    assert!(r.find("meta:unused artwork").is_some(), "{}", r.text());
}

#[test]
fn broken_matches_are_forgotten() {
    let fx = with_titles();
    let bad = fx.title("a.mkv", true, "provider = 'tmdb', provider_id = 'abc'");
    fx.title("b.mkv", true, "provider = 'imdb', provider_id = 'tt123'");
    fx.title("c.mkv", true, "provider = 'tvdb', provider_id = 'series-12'");
    fx.title("d.mkv", true, "provider = '', provider_id = '5'");
    let r = fx.run(&["matches"]);
    let i = fx.issue(&r, "matches");
    assert!(i.count == 2 && i.safety == Safety::Careful, "{i:?}");
    fx.fix_all(&r);
    let p: String =
        fx.conn().query_row("SELECT provider_id FROM titles WHERE id = ?1", [bad], |r| r.get(0)).expect("row");
    assert_eq!(p, "");
}

#[test]
fn the_same_place_listed_twice_is_merged() {
    let fx = with_titles();
    let keep = fx.title("a.mkv", true, "");
    fx.sql(&format!(
        "INSERT INTO titles (library_id, kind, path) VALUES (1, 'video', '{}')",
        fx.media.join("a.mkv").display()
    ));
    let r = fx.run(&["duplicates"]);
    assert_eq!(fx.issue(&r, "duplicates:same").safety, Safety::Careful);
    fx.fix_all(&r);
    let n: i64 = fx.conn().query_row("SELECT count(*) FROM titles", [], |r| r.get(0)).expect("count");
    assert_eq!(n, 1);
    let left: i64 = fx.conn().query_row("SELECT id FROM titles", [], |r| r.get(0)).expect("id");
    assert_eq!(left, keep);
}

#[test]
fn invalid_nfo_and_json_name_the_line() {
    let fx = with_titles();
    fx.title("a.mkv", true, "");
    fs::write(fx.media.join("a.nfo"), "<movie>\n<title>Fish & Chips</title>\n</movie>\n").expect("file");
    fs::write(fx.media.join("a.metadata.json"), "{\n \"title\": \"x\",\n}").expect("file");
    fs::write(fx.media.join("movie.nfo"), "<movie><title>Fine</title></movie>\nhttps://example.test/page")
        .expect("file");
    let r = fx.run(&["nfo-files"]);
    let i = fx.issue(&r, "nfo-files");
    let all = i.details.join("\n");
    assert!(i.count == 2 && all.contains("a.nfo: line 2") && all.contains("a.metadata.json: line 3"), "{all}");
    assert!(!i.can_fix());
    assert_eq!(sidecar_problem("x.nfo", b"https://example.test/x"), "");
    assert!(sidecar_problem("x.nfo", b"<a><b></a>").contains("closed by"));
    assert!(sidecar_problem("x.nfo", b"  ").contains("empty"));
    assert!(sidecar_problem("x.json", b"[1]").contains("one { } object"));
}

#[test]
fn metadata_folder_problems_come_from_the_source() {
    #[derive(Debug)]
    struct Folder;
    impl MetadataSource for Folder {
        fn folder_problems(&self, dir: &Path) -> Vec<String> {
            vec![format!("{}: line 3: a comma is missing", dir.join("a.json").display())]
        }
    }
    let mut fx = fixture();
    fx.env.metadata = Arc::new(Folder);
    assert!(fx.run(&["metadata-files"]).issues.is_empty(), "no folder, nothing to check");
    fs::create_dir(fx.env.data.join("metadata")).expect("dir");
    let r = fx.run(&["metadata-files"]);
    let i = fx.issue(&r, "metadata-files:problems");
    assert!(i.severity == Severity::Warn && !i.can_fix() && i.count == 1);
}

// ------------------------------------------------------------ moving a drive

#[test]
fn a_moved_drive_is_remapped_in_every_table() {
    let fx = with_titles();
    fx.title("Film A.mkv", true, &format!("poster = '{}'", fx.media.join("poster.jpg").display()));
    fx.sql_with(
        "INSERT INTO settings (key, value) VALUES ('similar', ?1)",
        &format!("{}-extra/file", fx.media.display()),
    );
    let moved = fx.env.data.parent().expect("parent").join("moved");
    fs::create_dir_all(&moved).expect("dir");
    fs::copy(fx.media.join("Film A.mkv"), moved.join("Film A.mkv")).expect("copy");
    fs::copy(fx.media.join("a.mkv"), moved.join("a.mkv")).expect("copy");
    let from = fx.media.to_string_lossy().into_owned();
    let to = moved.to_string_lossy().into_owned();
    // Files that aren't in the new place: nothing would be changed.
    let wrong = fx.env.data.parent().expect("parent").join("empty");
    fs::create_dir_all(&wrong).expect("dir");
    fs::write(wrong.join("other.txt"), "x").expect("file");
    let plan = plan_remap(&fx.env, &from, &wrong.to_string_lossy()).expect("plan");
    assert!(!plan.can_apply && plan.why.contains("doesn't look like the same files"), "{plan:?}");
    // The real one. A look first changes nothing.
    let plan = plan_remap(&fx.env, &from, &to).expect("plan");
    assert!(plan.can_apply && plan.roots == 1 && plan.found == plan.checked && plan.checked == 2, "{plan:?}");
    let before: String = fx.conn().query_row("SELECT path FROM library_folders", [], |r| r.get(0)).expect("row");
    assert_eq!(before, from);
    let done = apply_remap(&fx.env, &from, &to).expect("applied");
    assert!(done.applied && !done.copy.is_empty());
    let c = fx.conn();
    let root: String = c.query_row("SELECT path FROM library_folders", [], |r| r.get(0)).expect("row");
    let (path, art): (String, String) =
        c.query_row("SELECT path, poster FROM titles", [], |r| Ok((r.get(0)?, r.get(1)?))).expect("row");
    let similar: String =
        c.query_row("SELECT value FROM settings WHERE key = 'similar'", [], |r| r.get(0)).expect("row");
    assert_eq!(root, to);
    assert_eq!(Path::new(&path), moved.join("Film A.mkv"));
    assert_eq!(Path::new(&art), moved.join("poster.jpg"));
    assert_eq!(similar, format!("{from}-extra/file"), "a path that merely starts the same was changed");
}

#[test]
fn remap_refuses_what_it_should() {
    let fx = fixture();
    assert!(plan_remap(&fx.env, "", "/x").is_err());
    assert!(plan_remap(&fx.env, "/a", "relative").is_err());
    let inside = fx.env.data.join("sub");
    fs::create_dir(&inside).expect("dir");
    assert!(
        plan_remap(&fx.env, &fx.media.to_string_lossy(), &inside.to_string_lossy())
            .expect("plan")
            .why
            .contains("data folder")
    );
    let elsewhere = fx.env.data.parent().expect("parent").join("else");
    fs::create_dir(&elsewhere).expect("dir");
    let plan = plan_remap(&fx.env, "/no/such/place", &elsewhere.to_string_lossy()).expect("plan");
    assert!(!plan.can_apply && plan.why.contains("nothing to change"));
}

#[test]
fn remapped_across_systems() {
    let cases = [
        (r"D:\Media\A\b.mkv", r"D:\Media", "/mnt/media", Some("/mnt/media/A/b.mkv")),
        ("/mnt/media/A/b.mkv", "/mnt/media/", r"D:\New", Some(r"D:\New\A\b.mkv")),
        ("/mnt/media", "/mnt/media", "/x", Some("/x")),
        ("/mnt/media2/x", "/mnt/media", "/y", None),
    ];
    for (v, from, to, want) in cases {
        assert_eq!(remapped(v, from, to).as_deref(), want, "{v}");
    }
}

// ------------------------------------------------------------ the command

#[derive(clap::Parser)]
struct Cli {
    #[command(flatten)]
    doctor: DoctorArgs,
}

struct Out {
    code: u8,
    out: String,
    err: String,
}

fn command(args: &[&str], input: &str, hooks: Hooks) -> Out {
    let mut all = vec!["doctor"];
    all.extend(args);
    let cli = Cli::try_parse_from(all).unwrap_or_else(|e| panic!("{e}"));
    let (mut out, mut err) = (vec![], vec![]);
    let code = run_with(cli.doctor, hooks, &mut input.as_bytes(), &mut out, &mut err);
    Out { code, out: String::from_utf8_lossy(&out).into(), err: String::from_utf8_lossy(&err).into() }
}

fn data_arg(fx: &Fx) -> String {
    fx.env.data.to_string_lossy().into_owned()
}

#[test]
fn exit_codes_distinguish_clean_found_and_failed() {
    let fx = fixture();
    let d = data_arg(&fx);
    assert_eq!(command(&["--data", &d, "--only", "data,metadata"], "", Hooks::default()).code, EXIT_CLEAN);
    let bad = command(&["--data", &d, "--only", "no-such-check"], "", Hooks::default());
    assert_eq!(bad.code, EXIT_FAILED);
    assert!(bad.err.contains("no check called"));
    assert_eq!(
        command(&["remap", "--data", &d, "--from", "/a", "--to", "relative"], "", Hooks::default()).code,
        EXIT_FAILED
    );
    let stray = fx.env.data.join("reset-request.json");
    fs::write(&stray, "not a request").expect("file");
    assert_eq!(command(&["--data", &d, "--only", "reset-state"], "", Hooks::default()).code, EXIT_PROBLEMS);
    assert!(stray.exists(), "looking changed something");
    assert_eq!(
        command(&["--data", &d, "--only", "reset-state", "--fix", "--yes"], "", Hooks::default()).code,
        EXIT_CLEAN
    );
    assert!(!stray.exists(), "it wasn't fixed");
}

#[test]
fn the_json_report_is_alone_on_standard_output() {
    let fx = fixture();
    fs::write(fx.env.data.join("reset-request.json"), "x").expect("file");
    let o = command(&["--data", &data_arg(&fx), "--only", "reset-state", "--json"], "", Hooks::default());
    assert_eq!(o.code, EXIT_PROBLEMS);
    let v: serde_json::Value = serde_json::from_str(&o.out).expect("one JSON report");
    assert_eq!(v["issues"][0]["safety"], "safe");
    assert!(o.err.contains("only a look"));
}

#[test]
fn safe_only_and_the_question_for_careful_fixes() {
    let fx = fixture();
    let d = data_arg(&fx);
    fs::write(fx.env.data.join("reset-request.json"), r#"{"mode":"delete"}"#).expect("file");
    make_old(&fx.env.data.join("reset-request.json"), Duration::from_secs(3600));
    let o = command(&["--data", &d, "--only", "reset-state", "--fix", "--safe-only"], "", Hooks::default());
    assert_eq!(o.code, EXIT_PROBLEMS, "{}", o.out);
    assert!(fx.env.data.join("reset-request.json").exists(), "a careful fix ran under --safe-only");
    let o = command(&["--data", &d, "--only", "reset-state", "--fix"], "no\n", Hooks::default());
    assert!(o.out.contains("Left as it is") && fx.env.data.join("reset-request.json").exists());
    let o = command(&["--data", &d, "--only", "reset-state", "--fix"], "yes\n", Hooks::default());
    assert_eq!(o.code, EXIT_CLEAN, "{}", o.out);
    assert!(!fx.env.data.join("reset-request.json").exists());
}

#[test]
fn the_doctor_runs_when_the_config_file_is_bad() {
    let fx = fixture();
    let cfg = fx.env.data.join("config.toml");
    fs::write(&cfg, "lisen = \"127.0.0.1:1\"").expect("file");
    let o = command(&["--data", &data_arg(&fx), "--only", "config-file"], "", Hooks::default());
    assert_eq!(o.code, EXIT_PROBLEMS, "{}{}", o.out, o.err);
    assert!(o.out.contains("can't be used") && o.out.contains("lisen"), "{}", o.out);
}

#[test]
fn the_doctor_repairs_a_database_that_is_damaged() {
    let fx = fixture();
    fx.corrupt();
    let d = data_arg(&fx);
    assert_eq!(command(&["--data", &d, "--only", "data"], "", Hooks::default()).code, EXIT_PROBLEMS);
    let o = command(&["--data", &d, "--only", "data", "--fix", "--yes"], "", Hooks::default());
    assert_eq!(o.code, EXIT_CLEAN, "{}{}", o.out, o.err);
    assert!(o.out.contains("Safety copy:"));
    drop(wms_db::Db::open(&fx.env.data).expect("the server can open the result"));
    let ok: String = fx.conn().query_row("PRAGMA integrity_check", [], |r| r.get(0)).expect("check");
    assert_eq!(ok, "ok");
}

#[test]
fn list_prints_every_check() {
    let o = command(&["list"], "", Hooks::default());
    assert_eq!(o.code, EXIT_CLEAN);
    assert_eq!(o.out.lines().count(), all_checks().len());
    assert!(o.out.contains("temp-files") && o.out.contains("install"));
}

#[test]
fn remap_command_looks_first_and_changes_with_fix() {
    let fx = fixture();
    let d = data_arg(&fx);
    let moved = fx.env.data.parent().expect("parent").join("moved");
    fs::create_dir_all(&moved).expect("dir");
    fs::write(moved.join("a.mkv"), "video").expect("file");
    let (from, to) = (fx.media.to_string_lossy().into_owned(), moved.to_string_lossy().into_owned());
    let o = command(&["remap", "--data", &d, "--from", &from, "--to", &to], "", Hooks::default());
    assert_eq!(o.code, EXIT_CLEAN);
    assert!(o.out.contains("only a look"), "{}", o.out);
    let unchanged: String = fx.conn().query_row("SELECT path FROM library_folders", [], |r| r.get(0)).expect("row");
    assert_eq!(unchanged, from);
    let o = command(&["remap", "--data", &d, "--from", &from, "--to", &to, "--fix"], "", Hooks::default());
    assert_eq!(o.code, EXIT_CLEAN, "{}{}", o.out, o.err);
    let changed: String = fx.conn().query_row("SELECT path FROM library_folders", [], |r| r.get(0)).expect("row");
    assert_eq!(changed, to);
}

struct FakeHost(std::sync::Mutex<Vec<String>>, bool);
impl ModuleHost for FakeHost {
    fn reinstall(&self, _: &Path, id: &str) -> Result<(), String> {
        self.0.lock().expect("lock").push(id.into());
        if self.1 { Ok(()) } else { Err("the publisher didn't answer".into()) }
    }
}

#[test]
fn reinstall_uses_the_module_host_or_says_there_is_none() {
    let fx = fixture();
    let d = data_arg(&fx);
    let none = command(&["reinstall", "--data", &d, "wittydvd"], "", Hooks::default());
    assert_eq!(none.code, EXIT_FAILED);
    assert!(none.err.contains("Modules aren't available"), "{}", none.err);
    let host = Arc::new(FakeHost(Default::default(), true));
    let hooks = Hooks { module_host: Some(host.clone()), ..Hooks::default() };
    let ok = command(&["reinstall", "--data", &d, "wittydvd"], "", hooks);
    assert_eq!(ok.code, EXIT_CLEAN, "{}{}", ok.out, ok.err);
    assert_eq!(*host.0.lock().expect("lock"), ["wittydvd"]);
    let failing = Hooks { module_host: Some(Arc::new(FakeHost(Default::default(), false))), ..Hooks::default() };
    let bad = command(&["reinstall", "--data", &d, "wittydvd"], "", failing);
    assert_eq!(bad.code, EXIT_PROBLEMS);
    assert!(bad.err.contains("didn't answer"));
    // With a server on the folder, it stops before going online.
    let _held = wms_db::Db::open(&fx.env.data).expect("a server");
    let hooks = Hooks { module_host: Some(Arc::new(FakeHost(Default::default(), true))), ..Hooks::default() };
    assert_eq!(command(&["reinstall", "--data", &d, "wittydvd"], "", hooks).code, EXIT_FAILED);
}
