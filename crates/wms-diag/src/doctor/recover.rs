// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Rebuilding a damaged database from what can still be read, and swapping it in.
//!
//! The new file is made by the server's own database code, so it has this version's tables, and the rows are copied
//! over table by table. A row the damaged file can't give up, or that the new one refuses, is counted and left
//! behind. The damaged file is only read, and is kept in the safety copy.
//!
//! The swap can't happen while a server has the file open, so then a request is written and the server carries it out
//! at its next start, before anything opens the database (see `wms_backup::repair`, which keeps the request).

use std::{collections::BTreeMap, fs, path::Path};

use jiff::Timestamp;
use wms_backup::repair::{self, RepairRequest};
use wms_db::rusqlite::{self, Connection, OpenFlags, types::Value};

use super::{DoctorEnv, FixContext, FixError, data::quote};

const BATCH: usize = 500;
const ROW_BY_ROW: u32 = 2048;

/// How one table came through.
struct Table {
    name: String,
    copied: u64,
    lost: u64,
    refused: u64,
    failed: bool,
}

struct Recovered {
    tables: Vec<Table>,
    copied: u64,
    lost: u64,
    refused: u64,
    unlinked: u64,
}

fn columns(c: &Connection, table: &str) -> rusqlite::Result<Vec<String>> {
    let mut stmt = c.prepare(&format!("PRAGMA table_info({})", quote(table)))?;
    let names = stmt.query_map([], |r| r.get::<_, String>(1))?.collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(names)
}

fn build(src: &Path, stage: &Path, areas: &[wms_db::Area]) -> Result<Recovered, String> {
    // The server's own code makes the new file, so it has this version's tables, with every area's among them.
    let newest: BTreeMap<String, i64> = std::iter::once(wms_db::core_area())
        .chain(areas.iter().copied())
        .map(|a| (a.name.to_owned(), a.steps.len() as i64))
        .collect();
    wms_db::build_at(stage, areas, &newest).map_err(|e| format!("could not start a new database: {e}"))?;
    let fresh = Connection::open(stage.join(wms_db::FILE)).map_err(|e| e.to_string())?;
    fresh.pragma_update(None, "foreign_keys", false).map_err(|e| e.to_string())?;
    let tables: Vec<String> = {
        let mut stmt = fresh
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name <> 'migrations' ORDER BY name")
            .map_err(|e| e.to_string())?;
        let rows = stmt.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?;
        rows.collect::<rusqlite::Result<_>>().map_err(|e| e.to_string())?
    };
    let old = Connection::open_with_flags(src, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .and_then(|c| c.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r.get::<_, i64>(0)).map(|_| c));
    let mut res = Recovered { tables: vec![], copied: 0, lost: 0, refused: 0, unlinked: 0 };
    let derived = repair::derived_tables(&fresh).map_err(|e| e.to_string())?;
    for name in tables {
        if derived.contains(&name) {
            continue;
        }
        let t = match &old {
            Err(_) => Table { name, copied: 0, lost: 0, refused: 0, failed: true },
            Ok(old) => recover_table(old, &fresh, &name),
        };
        res.copied += t.copied;
        res.lost += t.lost;
        res.refused += t.refused;
        res.tables.push(t);
    }
    // With parents lost, their children point at nothing. They go, as a delete would have taken them: repeatedly,
    // because removing one can leave another without its parent.
    for _ in 0..8 {
        let n = remove_orphans(&fresh).map_err(|e| e.to_string())?;
        res.unlinked += n;
        if n == 0 {
            break;
        }
    }
    repair::rebuild_derived(&fresh, areas).map_err(|e| e.to_string())?;
    let ok: String = fresh.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0)).map_err(|e| e.to_string())?;
    if ok != "ok" {
        return Err(format!("the new database didn't pass its own check: {ok}"));
    }
    fresh.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())).map_err(|e| e.to_string())?;
    drop(fresh);
    for n in [format!("{}-wal", wms_db::FILE), format!("{}-shm", wms_db::FILE)] {
        let _ = fs::remove_file(stage.join(n));
    }
    Ok(res)
}

fn recover_table(old: &Connection, fresh: &Connection, table: &str) -> Table {
    let mut t = Table { name: table.into(), copied: 0, lost: 0, refused: 0, failed: false };
    let old_cols = match columns(old, table) {
        Ok(c) if !c.is_empty() => c,
        // A table this version has and the old file doesn't is nothing lost.
        Ok(_) => return t,
        Err(_) => {
            t.failed = true;
            return t;
        }
    };
    let Ok(new_cols) = columns(fresh, table) else {
        t.failed = true;
        return t;
    };
    let cols: Vec<String> = new_cols.into_iter().filter(|c| old_cols.contains(c)).map(|c| quote(&c)).collect();
    if cols.is_empty() {
        return t;
    }
    let list = cols.join(", ");
    let marks = vec!["?"; cols.len()].join(", ");
    // REPLACE: what the old database says beats any defaults the new one was seeded with.
    let Ok(mut insert) = fresh.prepare(&format!("INSERT OR REPLACE INTO {} ({list}) VALUES ({marks})", quote(table)))
    else {
        t.failed = true;
        return t;
    };
    let mut store = |row: &[Value], t: &mut Table| match insert.execute(rusqlite::params_from_iter(row.iter())) {
        Ok(_) => t.copied += 1,
        Err(_) => t.refused += 1,
    };
    let has_rowid = old.prepare(&format!("SELECT rowid FROM {} LIMIT 0", quote(table))).is_ok();
    if !has_rowid {
        read_plain(old, table, &list, cols.len(), &mut |row, t| store(row, t), &mut t);
        return t;
    }
    let query = format!("SELECT rowid, {list} FROM {} WHERE rowid > ?1 ORDER BY rowid LIMIT {BATCH}", quote(table));
    let start = i64::MIN / 2;
    let (mut last, mut step, mut tries) = (start, 0i64, 0u32);
    loop {
        let (rows, error) = read_batch(old, &query, last, cols.len());
        let got = rows.len();
        for (id, row) in rows {
            last = id;
            store(&row, &mut t);
        }
        if got > 0 {
            step = 0;
            tries = 0;
        }
        match error {
            None if got < BATCH => return t,
            None => continue,
            Some(_) if got > 0 => continue, // the good rows before the damage are in; ask again from there
            Some(_) => {}
        }
        // Reading from here fails, so a stretch of the table can't be read. Row by row at first: one bad page holds
        // few rows, and a big jump would skip good ones after it. Then in growing steps, as a damaged upper page can
        // hide millions.
        if last == start {
            last = 0; // the damage is at the very start: row numbers begin at 1
        }
        tries += 1;
        step = if tries <= ROW_BY_ROW { 1 } else { step.saturating_mul(2) };
        if step > 1 << 40 {
            t.failed = t.copied == 0;
            return t;
        }
        t.lost += step as u64;
        last = last.saturating_add(step);
    }
}

type Batch = (Vec<(i64, Vec<Value>)>, Option<rusqlite::Error>);

fn read_batch(old: &Connection, query: &str, after: i64, n: usize) -> Batch {
    let mut out = vec![];
    let mut stmt = match old.prepare(query) {
        Ok(s) => s,
        Err(e) => return (out, Some(e)),
    };
    let mut rows = match stmt.query([after]) {
        Ok(r) => r,
        Err(e) => return (out, Some(e)),
    };
    loop {
        match rows.next() {
            Ok(Some(row)) => {
                let id = row.get::<_, i64>(0).unwrap_or(0);
                let values: Result<Vec<Value>, _> = (0..n).map(|i| row.get::<_, Value>(i + 1)).collect();
                match values {
                    Ok(v) => out.push((id, v)),
                    Err(e) => return (out, Some(e)),
                }
            }
            Ok(None) => return (out, None),
            Err(e) => return (out, Some(e)),
        }
    }
}

/// A table with no row numbers to jump over: it reads until it can't.
fn read_plain(
    old: &Connection,
    table: &str,
    list: &str,
    n: usize,
    store: &mut dyn FnMut(&[Value], &mut Table),
    t: &mut Table,
) {
    let Ok(mut stmt) = old.prepare(&format!("SELECT {list} FROM {}", quote(table))) else {
        t.failed = true;
        return;
    };
    let Ok(mut rows) = stmt.query([]) else {
        t.failed = true;
        return;
    };
    loop {
        match rows.next() {
            Ok(Some(row)) => match (0..n).map(|i| row.get::<_, Value>(i)).collect::<Result<Vec<_>, _>>() {
                Ok(v) => store(&v, t),
                Err(_) => t.lost += 1,
            },
            Ok(None) => return,
            Err(_) => {
                t.lost += 1; // somewhere past here: how many isn't known
                return;
            }
        }
    }
}

fn remove_orphans(c: &Connection) -> rusqlite::Result<u64> {
    let broken: Vec<(String, Option<i64>, String, i64)> = {
        let mut stmt = c.prepare("PRAGMA foreign_key_check")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut n = 0u64;
    let mut links: Vec<(String, String, i64)> = vec![];
    for (table, rowid, parent, fk) in broken {
        match rowid {
            Some(id) => n += c.execute(&format!("DELETE FROM {} WHERE rowid = ?1", quote(&table)), [id])? as u64,
            None => {
                // A table made WITHOUT ROWID has no row to name, so it goes by what it lacks, once per broken link.
                let link = (table, parent, fk);
                if !links.contains(&link) {
                    links.push(link);
                }
            }
        }
    }
    for (table, parent, fk) in links {
        n += remove_parentless(c, &table, &parent, fk)? as u64;
    }
    Ok(n)
}

/// Deletes a table's rows that one of its foreign keys (by its number in `PRAGMA foreign_key_list`) finds no parent
/// for. A row with NULL in the key points at nothing and stays, as the check itself has it.
pub(super) fn remove_parentless(c: &Connection, table: &str, parent: &str, fk: i64) -> rusqlite::Result<usize> {
    let keys: Vec<(String, Option<String>)> = {
        let mut stmt =
            c.prepare("SELECT \"from\", \"to\" FROM pragma_foreign_key_list(?1) WHERE id = ?2 ORDER BY seq")?;
        let rows = stmt.query_map(rusqlite::params![table, fk], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if keys.is_empty() {
        return Ok(0);
    }
    // A key that names no column of its parent means the parent's primary key, in order.
    let pk: Vec<String> = {
        let mut stmt = c.prepare("SELECT name FROM pragma_table_info(?1) WHERE pk > 0 ORDER BY pk")?;
        let rows = stmt.query_map([parent], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let (mut same, mut set) = (vec![], vec![]);
    for (i, (from, to)) in keys.iter().enumerate() {
        let col = match to {
            Some(t) if !t.is_empty() => t.clone(),
            _ => match pk.get(i) {
                Some(p) => p.clone(),
                None => return Ok(0), // a key this can't read: nothing is removed on a guess
            },
        };
        same.push(format!("p.{} = c.{}", quote(&col), quote(from)));
        set.push(format!("c.{} IS NOT NULL", quote(from)));
    }
    c.execute(
        &format!(
            "DELETE FROM {t} AS c WHERE {set} AND NOT EXISTS (SELECT 1 FROM {p} AS p WHERE {same})",
            t = quote(table),
            p = quote(parent),
            set = set.join(" AND "),
            same = same.join(" AND ")
        ),
        [],
    )
}

/// Builds the new database beside the old one. With a server running, the swap waits for the next start; with none,
/// it happens now.
pub(super) fn recover_database(env: &DoctorEnv, ctx: &mut FixContext) -> Result<String, FixError> {
    let Some(copy) = ctx.copy_dir().map(Path::to_path_buf) else {
        return Err(FixError::said("no safety copy was made"));
    };
    let at = Timestamp::now().as_second();
    let said_no = |e: wms_backup::Error| FixError::said(e.to_string());
    let stage_name = repair::new_stage(&env.data, at).map_err(said_no)?;
    let stage = env.data.join(&stage_name);
    let res = match build(&env.db_path(), &stage, &env.areas) {
        Ok(r) => r,
        Err(e) => {
            let _ = fs::remove_dir_all(&stage);
            return Err(FixError::said(format!(
                "the new database couldn't be built, and the old one wasn't touched: {e}"
            )));
        }
    };
    if res.copied == 0 {
        let _ = fs::remove_dir_all(&stage);
        return Err(FixError::said(format!(
            "nothing could be read from the damaged database, so it wasn't replaced. Restore a backup, or use Settings, Reset to start again. A copy of the file is kept in {}",
            copy.display()
        )));
    }
    let mut said = format!("{} rows were saved in the new database.", res.copied);
    if res.lost > 0 || res.refused > 0 {
        said.push_str(&format!(" About {} rows couldn't be read or weren't valid.", res.lost + res.refused));
    }
    if res.unlinked > 0 {
        said.push_str(&format!(" {} more rows pointed at something lost, and were left out.", res.unlinked));
    }
    let lost: Vec<&str> =
        res.tables.iter().filter(|t| t.lost > 0 || t.refused > 0 || t.failed).map(|t| t.name.as_str()).collect();
    if !lost.is_empty() {
        said.push_str(&format!(" Affected: {}.", lost.join(", ")));
    }
    let keep_in =
        copy.strip_prefix(&env.data).map_err(|_| FixError::said("the safety copy isn't in the data folder"))?;
    let request = RepairRequest { stage: stage_name, keep_in: keep_in.to_string_lossy().replace('\\', "/"), at };
    repair::ask(&env.data, &request).map_err(said_no)?;
    if env.server_up() {
        ctx.restart = true;
        return Ok(format!(
            "{said} It takes over when the server next starts, and the damaged file is kept in the safety copy."
        ));
    }
    match repair::apply(&env.data) {
        Some(r) if r.ok => Ok(format!("{said} It is now in use, and the damaged file is kept in the safety copy.")),
        Some(r) => Err(FixError::said(format!("{}. The old database is still in place.", r.error))),
        None => Err(FixError::said("it couldn't be swapped in. The old database is still in place.")),
    }
}
