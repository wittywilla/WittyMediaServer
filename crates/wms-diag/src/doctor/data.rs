// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The data checks: the database, the files around it, and a reset or restore that is stuck.
//!
//! The file names a reset, a repair and a restore leave in the data folder are the contract with the backup area:
//! `reset-request.json`, `reset-result.json`, `repair-request.json`, `restore-request.json`, `restore-result.json`,
//! `restore-staged/`, `before-reset-*` copies, and `backups/before-restore-*/journal.json`.

use std::{
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

use regex_lite::Regex;
use wms_db::rusqlite::Connection;

use wms_words::counted;

use super::{
    Area, Check, DoctorEnv, FixContext, FixData, FixError, Issue, Safety, Severity,
    env::OpenError,
    not_checked, number,
    recover::{recover_database, remove_parentless},
    safety::{backups_dir, older_than},
};

pub(super) fn checks() -> Vec<Check> {
    vec![
        Check {
            id: "database",
            area: Area::Data,
            title: "Is the database sound?",
            run: check_database,
            fix: Some(fix_database),
        },
        Check {
            id: "database-links",
            area: Area::Data,
            title: "Do the database's rows point at each other properly?",
            run: check_links,
            fix: Some(fix_links),
        },
        Check {
            id: "database-size",
            area: Area::Data,
            title: "Is the database carrying dead weight?",
            run: check_size,
            fix: Some(fix_size),
        },
        Check {
            id: "temp-files",
            area: Area::Data,
            title: "Are there leftover temporary files?",
            run: check_temp_files,
            fix: Some(fix_temp_files),
        },
        Check {
            id: "reset-state",
            area: Area::Data,
            title: "Is a reset or repair stuck halfway?",
            run: check_reset_state,
            fix: Some(fix_reset_state),
        },
        Check {
            id: "restore-state",
            area: Area::Data,
            title: "Is a restore waiting, or stuck part way?",
            run: check_restore_state,
            fix: Some(fix_restore_state),
        },
        // No fix on purpose: Settings can run a fix, and getting into an account must not be something anyone can do
        // from another device. A person does this on the machine.
        Check {
            id: "accounts",
            area: Area::Data,
            title: "Can someone sign in as an administrator?",
            run: check_accounts,
            fix: None,
        },
    ]
}

/// How old a reset or restore request must be before it counts as stuck.
const STALE_REQUEST: Duration = Duration::from_secs(10 * 60);
const WEEK: Duration = Duration::from_secs(7 * 24 * 3600);

// --------------------------------------------------------------- can anyone sign in

fn check_accounts(env: &DoctorEnv) -> Vec<Issue> {
    let read = env.with_read(|c| {
        c.query_row(
            "SELECT count(*), coalesce(sum(role = 'admin' AND password_hash <> ''), 0) FROM accounts",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
    });
    let (accounts, admins) = match read {
        Err(OpenError::NoDatabase) => return vec![],
        Err(OpenError::Failed(e)) => {
            return not_checked(
                "accounts:failed",
                "Not checked: accounts",
                format!("The database couldn't be read: {e}."),
            );
        }
        Ok(Err(e)) => {
            return not_checked(
                "accounts:failed",
                "Not checked: accounts",
                format!("The accounts couldn't be read: {e}."),
            );
        }
        Ok(Ok(n)) => n,
    };
    if accounts == 0 || admins > 0 {
        return vec![];
    }
    vec![
        Issue::new("accounts:no-admin", Severity::Problem, Safety::Manual, "No administrator can sign in")
            .what("There are accounts here, but none is an administrator with a password, so nobody can change this server's settings.")
            .fix("Give an account a new password from a terminal on this machine. It's kept off this page, so that it can't be done from another device.")
            .steps([
                "On this machine, run: wittymediaserver reset-password --list",
                "Then run: wittymediaserver reset-password <username>",
                "If nobody on the list is an administrator, a backup or a reset is the way back. See Backup and restore.",
            ]),
    ]
}

// --------------------------------------------------------------- is the database sound

fn integrity_lines(c: &Connection) -> Result<Vec<String>, wms_db::rusqlite::Error> {
    let mut stmt = c.prepare("PRAGMA integrity_check(50)")?;
    let mut rows = stmt.query([])?;
    let mut out = vec![];
    while let Some(row) = rows.next()? {
        let line: String = row.get(0)?;
        if line != "ok" {
            out.push(line);
        }
    }
    Ok(out)
}

fn check_database(env: &DoctorEnv) -> Vec<Issue> {
    let read = env.with_read(integrity_lines);
    let wal = format!("{}-wal", wms_db::FILE);
    match read {
        Err(OpenError::NoDatabase) => {
            if env.data.join(&wal).exists() {
                env.set_damaged(Some("the database file is missing".into()));
                return vec![
                    Issue::new("database:gone", Severity::Problem, Safety::Manual, "The database file is missing")
                        .what(format!("Its journal is there, but {} itself isn't, so it was moved or deleted while the server had it.", wms_db::FILE))
                        .fix(format!("Put {} back if you moved it, or restore a backup.", wms_db::FILE))
                        .steps([
                            format!("Look for {} where you may have moved it, and put it back in {}.", wms_db::FILE, env.data.display()),
                            "If it has gone, restore a backup in Settings, Backup, or from first-time setup.".into(),
                        ]),
                ];
            }
            if env.data.join("wms.db").exists() {
                env.set_damaged(Some("the data is a 0.9 server's".into()));
                return vec![
                    Issue::new("database:old-server", Severity::Problem, Safety::Manual, "This folder holds the data of an older server")
                        .what("wms.db is the database of a WittyMediaServer from before 0.10, which this version can't use. Nothing in it was changed.")
                        .fix("Choose another data folder, or use the version of the server that made it.")
                        .steps(["Start this server with --data pointing at a new folder.".to_string()]),
                ];
            }
            env.set_damaged(Some("there's no database yet".into()));
            vec![
                Issue::new("database:new", Severity::Info, Safety::Manual, "This data folder has no database yet")
                    .what("That's what a new install looks like. The server makes one when it first starts."),
            ]
        }
        Err(OpenError::Failed(e)) => {
            env.set_damaged(Some(e.clone()));
            vec![
                Issue::new("database:unreadable", Severity::Problem, Safety::Careful, "The database can't be opened")
                    .exclusive(true)
                    .what(format!("SQLite says: {e}."))
                    .fix("Builds a new database from whatever can still be read, and keeps the old file. If nothing can be read, nothing is replaced, and a backup is the way back.")
                    .data(FixData::Word("rebuild")),
            ]
        }
        Ok(Err(e)) => {
            env.set_damaged(Some(e.to_string()));
            vec![
                Issue::new(
                    "database:unreadable",
                    Severity::Problem,
                    Safety::Careful,
                    "The database can't be read to the end",
                )
                .exclusive(true)
                .what(format!("Checking it stopped with: {e}."))
                .fix("Builds a new database from whatever can still be read, and keeps the old file.")
                .data(FixData::Word("rebuild")),
            ]
        }
        Ok(Ok(lines)) if lines.is_empty() => vec![],
        Ok(Ok(lines)) => {
            env.set_damaged(Some(lines[0].clone()));
            let index_only =
                Regex::new(r"^(row \d+ missing from index |wrong # of entries in index |non-unique entry in index )");
            let all_index = index_only.is_ok_and(|re| lines.iter().all(|l| re.is_match(l)));
            let n = lines.len();
            if all_index {
                env.set_damaged(None);
                return vec![
                    Issue::new("database:indexes", Severity::Warn, Safety::Safe, "The database's indexes are out of step with its rows")
                        .count(n)
                        .details(lines)
                        .what("Your data is intact, but lists can come out wrong or incomplete until the indexes are rebuilt.")
                        .fix("Rebuilds every index from the rows. Nothing is lost.")
                        .data(FixData::Word("reindex")),
                ];
            }
            vec![
                Issue::new("database:damaged", Severity::Problem, Safety::Careful, "The database is damaged")
                    .exclusive(true)
                    .count(n)
                    .details(lines)
                    .what("Part of the file can't be trusted. A power cut, a failing drive or a copy taken while the server was running can all do this.")
                    .fix("Builds a new database from whatever can still be read, says what couldn't be saved, and keeps the old file. If you have a recent backup, restoring it may save more.")
                    .data(FixData::Word("rebuild")),
            ]
        }
    }
}

fn fix_database(env: &DoctorEnv, issue: &Issue, ctx: &mut FixContext) -> Result<String, FixError> {
    if matches!(issue.data, FixData::Word("reindex")) {
        let c = open_write(env)?;
        c.execute_batch("REINDEX")?;
        return Ok("Every index was rebuilt.".into());
    }
    env.close_db();
    recover_database(env, ctx)
}

pub(super) fn open_write(env: &DoctorEnv) -> Result<Connection, FixError> {
    env.open_write().map_err(|e| match e {
        OpenError::NoDatabase => FixError::said("there's no database to change"),
        OpenError::Failed(why) => FixError::said(format!("the database can't be opened: {why}")),
    })
}

// --------------------------------------------------------------- rows pointing at nothing

fn check_links(env: &DoctorEnv) -> Vec<Issue> {
    if env.damaged().is_some() {
        return vec![]; // the first check has spoken; these wouldn't mean anything yet
    }
    let counted = env.with_read(|c| -> Result<Vec<(String, String)>, wms_db::rusqlite::Error> {
        let mut stmt = c.prepare("PRAGMA foreign_key_check")?;
        let mut rows = stmt.query([])?;
        let mut out = vec![];
        while let Some(r) = rows.next()? {
            out.push((r.get::<_, String>(0)?, r.get::<_, String>(2)?));
        }
        Ok(out)
    });
    let list = match counted {
        Err(_) => return vec![],
        Ok(Err(e)) => {
            return not_checked(
                "database-links:failed",
                "Not checked: links between rows",
                format!("The check couldn't run: {e}."),
            );
        }
        Ok(Ok(l)) => l,
    };
    if list.is_empty() {
        return vec![];
    }
    let mut counts = std::collections::BTreeMap::new();
    for (table, parent) in &list {
        *counts.entry(format!("{table} points at something missing in {parent}")).or_insert(0usize) += 1;
    }
    let details = counts.into_iter().map(|(k, n)| format!("{n} rows of {k}")).collect();
    vec![
        Issue::new("database-links", Severity::Warn, Safety::Careful, "Some rows point at things that no longer exist")
            .count(list.len())
            .details(details)
            .what("These are left over from something that was removed, such as a sign-in for an account that's gone.")
            .fix("Removes those leftover rows. They can't be used by anything. A safety copy is made first."),
    ]
}

fn fix_links(env: &DoctorEnv, _: &Issue, _: &mut FixContext) -> Result<String, FixError> {
    let mut c = open_write(env)?;
    // Foreign keys stay on, so removing a parent takes its children as a delete would; asked again a few times.
    c.pragma_update(None, "foreign_keys", false)?;
    let mut removed = 0usize;
    for _ in 0..8 {
        let broken: Vec<(String, Option<i64>, String, i64)> = {
            let mut stmt = c.prepare("PRAGMA foreign_key_check")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect::<Result<_, _>>()?
        };
        if broken.is_empty() {
            break;
        }
        let tx = c.transaction()?;
        let mut links = vec![];
        for (table, rowid, parent, fk) in &broken {
            match rowid {
                Some(id) => {
                    removed += tx.execute(&format!("DELETE FROM {} WHERE rowid = ?1", quote(table)), [id])?;
                }
                None => {
                    let link = (table.clone(), parent.clone(), *fk);
                    if !links.contains(&link) {
                        links.push(link);
                    }
                }
            }
        }
        for (table, parent, fk) in links {
            removed += remove_parentless(&tx, &table, &parent, fk)?;
        }
        tx.commit()?;
    }
    Ok(format!("{removed} leftover rows were removed."))
}

/// A name quoted for SQL.
pub(super) fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

// --------------------------------------------------------------- dead weight

const WAL_TOO_BIG: u64 = 64 << 20;
const FREE_TOO_BIG: i64 = 128 << 20;

fn check_size(env: &DoctorEnv) -> Vec<Issue> {
    if env.damaged().is_some() {
        return vec![];
    }
    let mut out = vec![];
    let wal = env.data.join(format!("{}-wal", wms_db::FILE));
    if let Ok(meta) = fs::metadata(&wal)
        && meta.len() > WAL_TOO_BIG
        && !env.server_up()
    {
        out.push(
            Issue::new("database-size:wal", Severity::Info, Safety::Safe, "The database's journal has grown large")
                .what(format!(
                    "Its journal is {} MB and nothing is using it. Starts are slower until it's folded in.",
                    meta.len() >> 20
                ))
                .fix("Folds the journal into the database. Nothing is lost.")
                .data(FixData::Word("checkpoint")),
        );
    }
    let sizes = env.with_read(|c| -> Result<(i64, i64, i64), wms_db::rusqlite::Error> {
        let one = |q: &str| c.query_row(q, [], |r| r.get::<_, i64>(0));
        Ok((one("PRAGMA page_size")?, one("PRAGMA freelist_count")?, one("PRAGMA page_count")?))
    });
    if let Ok(Ok((page, free, pages))) = sizes
        && pages > 0
        && free * page > FREE_TOO_BIG
        && free * 4 > pages
    {
        out.push(
            Issue::new(
                "database-size:vacuum",
                Severity::Info,
                Safety::Safe,
                "The database has empty space it could give back",
            )
            .what(format!("{} MB of the file is empty, left by things that were removed.", (free * page) >> 20))
            .fix("Compacts the file. Nothing is lost, but it's slow on a big database, and the server waits meanwhile.")
            .data(FixData::Word("vacuum")),
        );
    }
    out
}

fn fix_size(env: &DoctorEnv, issue: &Issue, _: &mut FixContext) -> Result<String, FixError> {
    let c = open_write(env)?;
    if matches!(issue.data, FixData::Word("vacuum")) {
        c.execute_batch("VACUUM")?;
        Ok("The database was compacted.".into())
    } else {
        c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok("The journal was folded into the database.".into())
    }
}

// --------------------------------------------------------------- leftover temporary files

const TEMP_AGE: Duration = Duration::from_secs(24 * 3600);

/// The name of a folder this server makes for a stream's converted video.
pub(super) fn is_session_dir(name: &str) -> bool {
    Regex::new(r"^((v|dvd|bd|clip)-[0-9a-zA-Z-]+|live-[0-9a-zA-Z_-]+-r[0-9]+)$").is_ok_and(|re| re.is_match(name))
}

fn tree_size(path: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(path) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => tree_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

fn check_temp_files(env: &DoctorEnv) -> Vec<Issue> {
    let in_data = Regex::new(r"(?i)(\.tmp|\.partial|\.part)$");
    let in_images = Regex::new(r"^(\.game-|cover-|r-.*\.tmp$)");
    let mut moved: Vec<PathBuf> = vec![];
    let mut names = vec![];
    let mut scan = |dir: &Path, re: &Result<Regex, regex_lite::Error>| {
        let Ok(re) = re else { return };
        let Ok(entries) = fs::read_dir(dir) else { return };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if e.file_type().is_ok_and(|t| !t.is_dir()) && re.is_match(&name) && older_than(&e.path(), TEMP_AGE) {
                moved.push(e.path());
                names.push(name);
            }
        }
    };
    scan(&env.data, &in_data);
    scan(&env.images, &in_images);
    let mut remove = vec![];
    let mut size = 0;
    // With no server running, the folders of old streams are left over. With one running, some of them are in use.
    // The conversion folder can be anywhere the owner chose, with anything else in it, so only a stream's folder
    // counts, as when the server starts up.
    if !env.server_up()
        && let Ok(entries) = fs::read_dir(&env.transcode)
    {
        for e in entries.flatten() {
            if e.file_type().is_ok_and(|t| t.is_dir()) && is_session_dir(&e.file_name().to_string_lossy()) {
                size += tree_size(&e.path());
                remove.push(e.path());
            }
        }
    }
    let n = moved.len() + remove.len();
    if n == 0 {
        return vec![];
    }
    let mut what = counted(
        "{count} temporary file or folder left behind by something that stopped partway.",
        "{count} temporary files and folders left behind by something that stopped partway.",
        number(n),
    );
    if size >= 1 << 20 {
        what.push_str(&format!(" · {} MB of them are converted video.", size >> 20));
    }
    vec![
        Issue::new("temp-files", Severity::Warn, Safety::Safe, "Leftover temporary files")
            .count(n)
            .names(names)
            .what(what)
            .fix("Moves stray files to the safety copy, and removes the leftover converted video and unpacked game files, which the server makes again when they're needed.")
            .data(FixData::Temp { moved, remove }),
    ]
}

/// Keeps stray files in the safety copy, but not converted video. That can be many gigabytes, is never anyone's only
/// copy of anything, and isn't worth a safety copy.
fn fix_temp_files(env: &DoctorEnv, issue: &Issue, ctx: &mut FixContext) -> Result<String, FixError> {
    let FixData::Temp { moved, remove } = &issue.data else { return Err(FixError::said("run the check again first")) };
    for p in moved {
        ctx.remove(env, p)?;
    }
    if env.server_up() && !remove.is_empty() {
        return Err(FixError::said("a server has started since the check, so its working files were left alone"));
    }
    for p in remove {
        fs::remove_dir_all(p)?;
    }
    Ok(counted(
        "{count} temporary file or folder cleared.",
        "{count} temporary files and folders cleared.",
        number(moved.len() + remove.len()),
    ))
}

// --------------------------------------------------------------- a reset or repair stuck

fn json_of(path: &Path) -> Option<serde_json::Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn when_words(path: &Path) -> String {
    let Ok(modified) = fs::metadata(path).and_then(|m| m.modified()) else { return "an earlier time".into() };
    jiff::Timestamp::try_from(modified)
        .map(|t| t.strftime("%-d %b %Y %H:%M").to_string())
        .unwrap_or_else(|_| "an earlier time".into())
}

fn reset_keeps(mode: &str) -> &'static str {
    match mode {
        "delete" => " for good, along with copies from earlier resets",
        "restore" => ", replaced by a copy from an earlier reset",
        _ => ", with a copy kept",
    }
}

/// Copies kept by earlier resets, newest first, with their sizes.
fn reset_copies(data: &Path) -> Vec<(String, u64)> {
    let Ok(re) = Regex::new(r"^before-reset-\d{8}-\d{6}$") else { return vec![] };
    let Ok(entries) = fs::read_dir(data) else { return vec![] };
    let mut out: Vec<(String, u64)> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| re.is_match(n))
        .map(|n| {
            let size = tree_size(&data.join(&n));
            (n, size)
        })
        .collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    out
}

fn check_reset_state(env: &DoctorEnv) -> Vec<Issue> {
    let mut out = vec![];
    let request = env.data.join("reset-request.json");
    if request.exists() {
        match json_of(&request).filter(|v| v.get("mode").and_then(|m| m.as_str()).is_some()) {
            None => out.push(
                Issue::new("reset-state:unreadable", Severity::Warn, Safety::Safe, "A reset request can't be read")
                    .what("reset-request.json is there, but it isn't a request this version understands. The server would ignore it.")
                    .fix("Moves the file to the safety copy. Nothing else changes.")
                    .data(FixData::Word("reset")),
            ),
            Some(v) if older_than(&request, STALE_REQUEST) => {
                let mode = v.get("mode").and_then(|m| m.as_str()).unwrap_or("");
                out.push(
                    Issue::new(
                        "reset-state:stale",
                        Severity::Warn,
                        Safety::Careful,
                        format!("A reset is still waiting from {}", when_words(&request)),
                    )
                    .what(format!(
                        "Someone asked for this server to be reset, and it will happen the next time the server starts. Every account and setting would go{}.",
                        reset_keeps(mode)
                    ))
                    .fix("Takes the request back, so the next start is an ordinary one. If you do want the reset, leave this and restart the server.")
                    .data(FixData::Word("reset")),
                );
            }
            Some(_) => {}
        }
    }
    let repair = env.data.join("repair-request.json");
    if repair.exists() && older_than(&repair, STALE_REQUEST) {
        out.push(
            Issue::new(
                "reset-state:repair",
                Severity::Warn,
                Safety::Careful,
                format!("A repaired database is waiting from {}", when_words(&repair)),
            )
            .what("A new database was built by an earlier repair, and takes over at the next start. It may be older than what's in use now.")
            .fix("Takes the request back and removes the new database. The one in use stays. If you do want it, leave this and restart the server.")
            .data(FixData::Word("repair")),
        );
    }
    let result = env.data.join("reset-result.json");
    if let Some(v) = json_of(&result)
        && v.get("ok").and_then(|b| b.as_bool()) == Some(false)
        && let Some(error) = v.get("error").and_then(|e| e.as_str()).filter(|e| !e.is_empty())
        && !older_than(&result, WEEK)
    {
        out.push(
            Issue::new("reset-state:failed", Severity::Info, Safety::Manual, "The last reset didn't happen").what(
                format!(
                    "It stopped with: {error}. Nothing was changed by it, and you can try it again in Settings, Reset."
                ),
            ),
        );
    }
    // Half done: the data moved into a copy, and the server never made a new database.
    let copies = reset_copies(&env.data);
    if !copies.is_empty() {
        if !env.db_path().exists() {
            out.push(
                Issue::new("reset-state:half", Severity::Problem, Safety::Careful, "A reset stopped halfway")
                    .exclusive(true)
                    .what(format!("There's no database here, but a copy from a reset is: {}. Your data is in that copy.", copies[0].0))
                    .fix("Brings that copy back the next time the server starts. If you meant to start again from new, leave this and just start the server: it makes a new database.")
                    .data(FixData::Name(copies[0].0.clone())),
            );
        } else {
            let total: u64 = copies.iter().map(|c| c.1).sum();
            out.push(
                Issue::new(
                    "reset-state:copies",
                    Severity::Info,
                    Safety::Manual,
                    "Copies from earlier resets are taking up space",
                )
                .count(copies.len())
                .what(format!(
                    "{} · {} MB in all.",
                    counted("{count} copy", "{count} copies", number(copies.len())),
                    total >> 20
                ))
                .fix("Delete the ones you don't need under Settings, Reset. Nothing here removes them by itself."),
            );
        }
    }
    out
}

fn write_json(path: &Path, value: &serde_json::Value) -> std::io::Result<()> {
    let part = path.with_extension("json.part");
    fs::write(&part, serde_json::to_string_pretty(value).unwrap_or_default())?;
    fs::rename(&part, path)
}

fn fix_reset_state(env: &DoctorEnv, issue: &Issue, ctx: &mut FixContext) -> Result<String, FixError> {
    match &issue.data {
        FixData::Word("reset") => {
            ctx.remove(env, &env.data.join("reset-request.json"))?;
            Ok("The waiting reset was taken back. The next start is an ordinary one.".into())
        }
        FixData::Word("repair") => {
            if let Some(stage) = json_of(&env.data.join("repair-request.json"))
                .and_then(|v| v.get("stage").and_then(|s| s.as_str().map(String::from)))
                .filter(|s| s.starts_with("repair-stage-") && !s.contains(['/', '\\']))
            {
                let _ = fs::remove_dir_all(env.data.join(stage));
            }
            ctx.remove(env, &env.data.join("repair-request.json"))?;
            Ok("The waiting database was removed, and the one in use stays.".into())
        }
        FixData::Name(copy) => {
            let at = jiff::Timestamp::now().to_string();
            write_json(
                &env.data.join("reset-request.json"),
                &serde_json::json!({ "mode": "restore", "copy": copy, "at": at }),
            )?;
            if env.server_up() {
                ctx.restart = true;
            }
            Ok("That copy comes back when the server next starts. What's there now is kept as another copy.".into())
        }
        _ => Err(FixError::said("run the check again first")),
    }
}

// --------------------------------------------------------------- a restore waiting or stuck

fn check_restore_state(env: &DoctorEnv) -> Vec<Issue> {
    let mut out = vec![];
    let request = env.data.join("restore-request.json");
    if request.exists() && older_than(&request, STALE_REQUEST) {
        let readable = json_of(&request).is_some();
        let what = if readable {
            "A backup was checked and unpacked, and goes in at the next start, replacing what's here."
        } else {
            "A request to restore a backup is here, and can't be read."
        };
        out.push(
            Issue::new(
                "restore-state:stale",
                Severity::Warn,
                Safety::Careful,
                format!("A restore is still waiting from {}", when_words(&request)),
            )
            .what(what)
            .fix("Takes the request back and removes what was unpacked, so the next start is an ordinary one. If you do want the restore, leave this and restart the server."),
        );
    }
    if let Some(name) = interrupted_restore(&env.data) {
        out.push(
            Issue::new("restore-state:cut-off", Severity::Problem, Safety::Manual, "A restore was cut off part way")
                .what(format!("The server stopped while it was swapping a backup in. Everything is in its safety copy, {name}."))
                .fix("Start the server. It finds this, and puts everything back as it was before it does anything else.")
                .steps([
                    "Start the server, or run a command that does, such as wittymediaserver backup cancel followed by a start.",
                    "Check the Backup page in Settings, which says what happened.",
                ]),
        );
    }
    let result = env.data.join("restore-result.json");
    if let Some(v) = json_of(&result)
        && v.get("ok").and_then(|b| b.as_bool()) == Some(false)
        && let Some(error) = v.get("error").and_then(|e| e.as_str()).filter(|e| !e.is_empty())
        && !older_than(&result, WEEK)
    {
        out.push(
            Issue::new("restore-state:failed", Severity::Info, Safety::Manual, "The last restore didn't work")
                .what(format!("It stopped with: {error}"))
                .fix("Try it again in Settings, Backup. Nothing is lost: what was there went back."),
        );
    }
    out
}

fn interrupted_restore(data: &Path) -> Option<String> {
    let entries = fs::read_dir(backups_dir(data)).ok()?;
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with("before-restore-"))
        .collect();
    names.sort_by(|a, b| b.cmp(a));
    names.into_iter().find(|n| {
        json_of(&backups_dir(data).join(n).join("journal.json"))
            .and_then(|v| v.get("state").and_then(|s| s.as_str().map(|s| s == "applying")))
            .unwrap_or(false)
    })
}

fn fix_restore_state(env: &DoctorEnv, _: &Issue, _: &mut FixContext) -> Result<String, FixError> {
    let _ = fs::remove_dir_all(env.data.join("restore-staged"));
    match fs::remove_file(env.data.join("restore-request.json")) {
        Ok(()) => Ok("The waiting restore was taken back. Nothing else changed.".into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(FixError::said("no restore was waiting")),
        Err(e) => Err(e.into()),
    }
}
