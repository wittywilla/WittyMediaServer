// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::{path::Path, time::SystemTime};

use rusqlite::{Connection, MAIN_DB, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};

use crate::Error;

/// The core area's steps from an empty database to the newest. A step that has been released never changes: a later
/// change is a new step. Other areas keep their steps in their own crates (`Db::steps`).
pub(crate) const STEPS: &[&str] = &[
    include_str!("../migrations/0001_start.sql"),
    include_str!("../migrations/0002_profiles_tasks.sql"),
    include_str!("../migrations/0003_pictures.sql"),
    include_str!("../migrations/0004_two_factor.sql"),
    include_str!("../migrations/0005_screen_time.sql"),
    include_str!("../migrations/0006_arrangements.sql"),
    include_str!("../migrations/0007_task_spec.sql"),
    include_str!("../migrations/0008_sign_ins.sql"),
    include_str!("../migrations/0009_task_again.sql"),
    include_str!("../migrations/0010_screens.sql"),
    include_str!("../migrations/0011_personal.sql"),
    include_str!("../migrations/0012_task_private.sql"),
    include_str!("../migrations/0013_task_fix.sql"),
    include_str!("../migrations/0014_theme_scale.sql"),
    include_str!("../migrations/0015_view_season.sql"),
    include_str!("../migrations/0016_session_key.sql"),
    include_str!("../migrations/0017_time_asked.sql"),
    include_str!("../migrations/0018_title_asked.sql"),
    include_str!("../migrations/0019_offline_screen_time.sql"),
];

/// Runs the steps of one area that the database hasn't had, each in one transaction. With `copy_to`, a copy of the
/// database is put in that folder's `backups` first, if there's anything to run.
pub(crate) fn run(
    db: &mut Connection,
    area: &'static str,
    steps: &[&str],
    copy_to: Option<&Path>,
) -> Result<(), Error> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS migrations (
           area TEXT NOT NULL, step INTEGER NOT NULL, checksum BLOB NOT NULL, applied_at INTEGER NOT NULL,
           PRIMARY KEY (area, step)
         ) STRICT, WITHOUT ROWID",
    )?;
    let known = steps.len() as i64;
    let done: i64 =
        db.query_row("SELECT coalesce(max(step), 0) FROM migrations WHERE area = ?1", [area], |r| r.get(0))?;
    if done > known {
        return Err(Error::Newer { area, found: done, known });
    }
    for (step, sql) in (1..).zip(steps).take_while(|(step, _)| *step <= done) {
        let sql_checksum = "SELECT checksum FROM migrations WHERE area = ?1 AND step = ?2";
        let checksum: Option<Vec<u8>> = db.query_row(sql_checksum, (area, step), |r| r.get(0)).optional()?;
        if checksum.as_deref() != Some(Sha256::digest(sql).as_slice()) {
            return Err(Error::Changed(area, step));
        }
    }
    if done == known {
        return Ok(());
    }
    if let Some(folder) = copy_to.filter(|_| done > 0) {
        let folder = folder.join("backups");
        std::fs::create_dir_all(&folder).map_err(|source| Error::Io { path: folder.clone(), source })?;
        let copy = folder.join(format!("server-{area}-step-{done}.db"));
        db.backup(MAIN_DB, &copy, None::<fn(rusqlite::backup::Progress)>)?;
        tracing::info!(copy = %copy.display(), "kept a copy of the database before updating it");
    }
    for (step, sql) in (1..).zip(steps).skip_while(|(step, _)| *step <= done) {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(sql)?;
        tx.execute(
            "INSERT INTO migrations (area, step, checksum, applied_at) VALUES (?1, ?2, ?3, ?4)",
            (area, step, Sha256::digest(sql).as_slice(), now),
        )?;
        tx.commit()?;
        tracing::info!(area, step, "updated the database");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "CREATE TABLE a (x INTEGER) STRICT; INSERT INTO a VALUES (1);";
    const TWO: &str = "ALTER TABLE a ADD COLUMN y INTEGER NOT NULL DEFAULT 2;";

    #[test]
    fn each_step_runs_once_and_a_copy_is_kept() {
        let dir = tempfile::tempdir().expect("folder");
        let mut db = Connection::open_in_memory().expect("open");
        run(&mut db, "t", &[ONE], Some(dir.path())).expect("first");
        assert!(!dir.path().join("backups").exists(), "there was nothing to copy");
        run(&mut db, "t", &[ONE, TWO], Some(dir.path())).expect("second");
        run(&mut db, "t", &[ONE, TWO], Some(dir.path())).expect("nothing to do");
        let sum: i64 = db.query_row("SELECT sum(x + y) FROM a", [], |r| r.get(0)).expect("query");
        assert_eq!(sum, 3);

        let copy = Connection::open(dir.path().join("backups/server-t-step-1.db")).expect("the copy");
        let x: i64 = copy.query_row("SELECT x FROM a", [], |r| r.get(0)).expect("query");
        assert_eq!(x, 1);
    }

    #[test]
    fn a_step_that_fails_changes_nothing() {
        let mut db = Connection::open_in_memory().expect("open");
        run(&mut db, "t", &[ONE], None).expect("first");
        run(&mut db, "t", &[ONE, "CREATE TABLE b (x); nonsense;"], None).expect_err("nonsense");
        let tables: i64 =
            db.query_row("SELECT count(*) FROM sqlite_schema WHERE name = 'b'", [], |r| r.get(0)).expect("query");
        assert_eq!(tables, 0);
        run(&mut db, "t", &[ONE, TWO], None).expect("the right step still runs");
    }

    #[test]
    fn a_newer_or_changed_database_is_refused() {
        let mut db = Connection::open_in_memory().expect("open");
        run(&mut db, "t", &[ONE, TWO], None).expect("both");
        assert!(matches!(run(&mut db, "t", &[ONE], None), Err(Error::Newer { area: "t", found: 2, known: 1 })));
        assert!(matches!(run(&mut db, "t", &[TWO, TWO], None), Err(Error::Changed("t", 1))));
    }

    #[test]
    fn areas_count_their_steps_apart() {
        let mut db = Connection::open_in_memory().expect("open");
        run(&mut db, "t", &[ONE, TWO], None).expect("t");
        run(&mut db, "u", &["CREATE TABLE u (x INTEGER) STRICT;"], None).expect("u, at its own step 1");
        run(&mut db, "t", &[ONE, TWO], None).expect("t is still at 2");
        assert!(matches!(run(&mut db, "u", &[], None), Err(Error::Newer { area: "u", found: 1, known: 0 })));
    }
}
