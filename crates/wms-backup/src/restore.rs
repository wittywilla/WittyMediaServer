// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Bringing a backup back. It is checked and unpacked while the server runs, into a folder of its own. The swap is made
//! as the server next starts, before anything has these files open: what's there is moved aside into a safety copy
//! first, and moved back if anything goes wrong.

use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use wms_db::rusqlite::Connection;

use crate::{
    Error, Folders, Hooks,
    create::{hex, now, open_read_only, snapshot_to, stamp},
    inspect::Inspection,
    module_data,
    parts::{self, MODULES, part_by_id, read_head, sources, walk_regular},
    refused, stage_db,
};

const REQUEST: &str = "restore-request.json";
const RESULT: &str = "restore-result.json";
const STAGED: &str = "restore-staged";
const SAFETY_PREFIX: &str = "before-restore-";
const JOURNAL: &str = "journal.json";
/// How many safety copies are kept.
const KEEP_SAFETY: usize = 3;

/// How long a file in use gets, for the process before this one to let go.
const RETRY: Duration = Duration::from_secs(30);

/// What the next start is to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// `restore` or `undo`.
    pub mode: String,
    /// The parts to bring back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
    /// Whether the database is among them.
    #[serde(default, rename = "hasDB")]
    pub has_db: bool,
    /// For an undo: the safety copy to bring back.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub copy: String,
    /// The archive it came from.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// When it was asked for.
    pub at: i64,
}

/// How a restore at the start went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreResult {
    /// Whether it worked.
    pub ok: bool,
    /// `restore`, `undo` or `recovery`.
    pub mode: String,
    /// The archive.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The parts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<String>,
    /// The safety copy made, by name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub safety: String,
    /// Why it didn't work.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// Things to know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// When.
    pub at: i64,
}

/// One kept from an earlier restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SafetyCopy {
    /// Its folder's name.
    pub name: String,
    /// When it was made, in seconds since 1970.
    pub at: i64,
}

/// `before-restore-YYYYMMDD-HHMMSS` with an optional `-N`.
fn safety_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(SAFETY_PREFIX) else { return false };
    let (stamp, n) =
        match rest.split_once('-').and_then(|(d, t)| t.split_once('-').map(|(t, n)| (format!("{d}-{t}"), Some(n)))) {
            Some(x) => x,
            None => (rest.to_owned(), None),
        };
    let (d, t) = stamp.split_once('-').unwrap_or(("", ""));
    d.len() == 8
        && t.len() == 6
        && d.bytes().chain(t.bytes()).all(|b| b.is_ascii_digit())
        && n.is_none_or(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> Option<T> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Writes a file of the server's own, closed to other accounts, by writing beside it and renaming.
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(tmp, path)
}

/// Says what's waiting for the next start, or `None`.
pub fn pending(f: &Folders) -> Option<Request> {
    read_json(&f.data.join(REQUEST))
}

/// Says how the last restore went, or `None`.
pub fn last(f: &Folders) -> Option<RestoreResult> {
    read_json(&f.data.join(RESULT))
}

/// Takes back a restore that hasn't happened yet. Says whether one was waiting.
pub fn cancel(f: &Folders) -> Result<bool, Error> {
    let _ = fs::remove_dir_all(f.data.join(STAGED));
    match fs::remove_file(f.data.join(REQUEST)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// What earlier restores moved aside, newest first.
pub fn safety_copies(f: &Folders) -> Vec<SafetyCopy> {
    let Ok(read) = fs::read_dir(f.dir()) else { return vec![] };
    let mut out: Vec<SafetyCopy> = read
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            safety_name(&name).then(|| SafetyCopy {
                at: e
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64),
                name,
            })
        })
        .collect();
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

/// What to bring back.
#[derive(Debug, Clone, Default)]
pub struct StageOptions {
    /// The parts to bring back.
    pub parts: Vec<String>,
    /// Progress and stopping.
    pub hooks: Hooks,
}

fn write_request(f: &Folders, req: &Request) -> Result<(), Error> {
    let json = serde_json::to_vec_pretty(req).map_err(|e| Error::Failed(e.to_string()))?;
    Ok(write_private(&f.data.join(REQUEST), &json)?)
}

impl Inspection {
    /// Unpacks the checked archive beside the data, and writes the request. Nothing a running server uses is touched:
    /// until the next start, this can be taken back with [`cancel`].
    pub fn stage(&self, f: &Folders, o: &StageOptions) -> Result<Request, Error> {
        let chosen = parts::clean_parts(&o.parts)?;
        let present: Vec<&str> = self.parts.iter().map(|p| p.id.as_str()).collect();
        let label = |id: &str| part_by_id(id).map_or_else(|| id.to_owned(), |p| p.label.to_owned());
        for id in &chosen {
            let part = part_by_id(id).ok_or_else(|| Error::Failed("There's no such part.".into()))?;
            if !present.contains(id) {
                return Err(Error::Failed(format!("This backup doesn't hold {}.", label(id))));
            }
            for need in part.needs {
                if present.contains(need) && !chosen.contains(need) {
                    return Err(Error::Failed(format!(
                        "{} needs {} too: their numbers only match each other.",
                        part.label,
                        label(need)
                    )));
                }
                if !present.contains(need) {
                    return Err(Error::Failed(format!(
                        "{} needs {}, which this backup doesn't hold.",
                        part.label,
                        label(need)
                    )));
                }
            }
        }
        let staged = f.data.join(STAGED);
        let _ = fs::remove_dir_all(&staged);
        fs::create_dir_all(&staged)?;
        let fail = |e: Error| {
            let _ = fs::remove_dir_all(&staged);
            e
        };
        self.unpack(&staged, &chosen, &o.hooks).map_err(fail)?;
        let has_db = chosen.iter().any(|p| part_by_id(p).is_some_and(|p| p.has_tables));
        if has_db {
            o.hooks.step("Preparing the database", 0, 0, "");
            let clean = self.work.path().join("clean").join(wms_db::FILE);
            if !clean.exists() {
                return Err(fail(Error::Failed("This backup holds no database to restore those from.".into())));
            }
            self.build_final_db(f, &staged, &chosen, &clean).map_err(fail)?;
        }
        let req = Request {
            mode: "restore".into(),
            parts: chosen.iter().map(|s| (*s).into()).collect(),
            has_db,
            copy: String::new(),
            name: self.name.clone(),
            at: now(),
        };
        write_request(f, &req).map_err(fail)?;
        Ok(req)
    }

    fn unpack(&self, staged: &Path, chosen: &[&str], hooks: &Hooks) -> Result<(), Error> {
        let mut archive = zip::ZipArchive::new(fs::File::open(&self.zip_path)?)?;
        let known: std::collections::HashMap<&str, &parts::FileEntry> =
            self.man.files.iter().map(|e| (e.path.as_str(), e)).collect();
        let mut total = 0;
        for i in 0..archive.len() {
            let file = archive.by_index_raw(i)?;
            if let Some((s, _)) =
                parts::source_for(&String::from_utf8_lossy(file.name_raw())).filter(|(s, _)| chosen.contains(&s.part))
            {
                let _ = s;
                total += file.size();
            }
        }
        let mut done = 0;
        for i in 0..archive.len() {
            hooks.check()?;
            let mut file = archive.by_index(i)?;
            let name = String::from_utf8_lossy(file.name_raw()).into_owned();
            let Some((src, rel)) = parts::source_for(&name) else { continue };
            if !chosen.contains(&src.part) || name.ends_with('/') {
                continue;
            }
            // Checked again: the archive is read a second time, and this is what gets used.
            parts::check_name(&name)?;
            let dst = safe_target(staged, src.name(), rel).map_err(|why| refused(&name, why))?;
            fs::create_dir_all(dst.parent().unwrap_or(staged))?;
            let entry = known.get(name.as_str());
            let hand = src.part == parts::META_FILES;
            if entry.is_none() && !hand {
                return Err(refused(&name, "it's been added since it was checked"));
            }
            if src.skips(rel) {
                return Err(refused(&name, "it isn't something a backup holds"));
            }
            let size = file.size();
            // create_new: nothing can already be there, least of all a link.
            let mut out = fs::OpenOptions::new().write(true).create_new(true).open(&dst)?;
            let mut hash = Sha256::new();
            let mut buf = vec![0; 256 << 10];
            let mut got = 0u64;
            let mut limited = (&mut file).take(size + 1);
            loop {
                let n = limited.read(&mut buf).map_err(|_| refused(&name, "it's damaged"))?;
                if n == 0 {
                    break;
                }
                out.write_all(&buf[..n])?;
                hash.update(&buf[..n]);
                got += n as u64;
                hooks.check()?;
            }
            drop(out);
            if got != size {
                return Err(refused(&name, "it isn't the size the archive says"));
            }
            if let Some(e) = entry.filter(|_| !hand)
                && e.sha256 != hex(&hash.finalize())
            {
                return Err(refused(&name, "it's been changed since it was checked"));
            }
            src.check(rel, &read_head(&dst)).map_err(|why| refused(&name, why))?;
            done += size;
            hooks.step("Unpacking", done, total, &name);
        }
        Ok(())
    }

    /// Makes the database the next start will use: what was chosen from the archive, and everything else as it is on
    /// this server now. A part whose numbers depend on a part being replaced can't keep what it has: a profile's or a
    /// library's number would point at something else. Those are emptied, and the page says so before anyone agrees.
    fn build_final_db(&self, f: &Folders, staged: &Path, chosen: &[&str], clean: &Path) -> Result<(), Error> {
        let dir = staged.join("database");
        fs::create_dir_all(&dir)?;
        let final_path = dir.join(wms_db::FILE);
        copy_file(clean, &final_path)?;
        let c = Connection::open(&final_path)?;
        c.pragma_update(None, "foreign_keys", false)?;
        let current = staged.join("current.db");
        let live = f.data.join(wms_db::FILE);
        let have_current = live.exists() && snapshot_to(&live, &current).is_ok();
        if have_current {
            c.execute("ATTACH DATABASE ?1 AS cur", [current.to_string_lossy()])?;
        }
        let keep_current = |part: &str| -> bool {
            !chosen.contains(&part) && part_by_id(part).is_some_and(|d| d.needs.iter().all(|n| !chosen.contains(n)))
        };
        let tables: Vec<String> = {
            let mut q = c.prepare("SELECT name FROM main.sqlite_master WHERE type = 'table' ORDER BY name")?;
            q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        // Where each table's rows are from in the end.
        let mut from = BTreeMap::new();
        // A search index and what SQLite keeps in it are never carried over: they're filled again below.
        let derived = stage_db::derived_tables(&c)?;
        for t in tables {
            if t == "migrations" || t.starts_with("sqlite_") || derived.contains(&t) {
                continue;
            }
            let part = parts::table_part(&t);
            let q = format!("\"{t}\"");
            if t == "module_data_format" && chosen.contains(&MODULES) {
                // The shape of what a module keeps goes with the files: from the archive for those it brings, and as it
                // is here for the rest.
                let coming = module_data::coming(staged);
                let named: Vec<String> = {
                    let mut q = c.prepare(&format!("SELECT module FROM {q}"))?;
                    q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
                };
                for module in named.iter().filter(|m| !coming.contains(*m)) {
                    c.execute(&format!("DELETE FROM {q} WHERE module = ?1"), [module])?;
                }
                if have_current {
                    c.execute(&format!("INSERT OR IGNORE INTO main.{q} SELECT * FROM cur.{q}"), [])?;
                }
            } else if part.is_none() {
                // Tables no backup holds stay as they are here, as far as what they point at does: see `part_ways`.
                // Whoever is signed in keeps that, too, unless accounts are replaced.
                from.insert(t.clone(), Rows::Here);
                c.execute_batch(&format!("DELETE FROM {q}"))?;
                if have_current {
                    copy_from_current(&c, &t)?;
                }
            } else if t == "modules" && chosen.contains(&MODULES) {
                // Programs are never in a backup. A module installed here keeps its row, which goes with its files
                // and with what an administrator agreed to. The others are off until they're installed again: a file
                // can't turn a program on, or say what it may do.
                c.execute_batch(
                    "UPDATE modules SET enabled = 0, grants = '[]';
                     DELETE FROM modules WHERE id = '' OR id GLOB '*[^a-z0-9._-]*' OR id GLOB '.*'
                        OR version = '' OR version GLOB '*[^A-Za-z0-9.+-]*' OR version GLOB '.*'",
                )?;
                if have_current {
                    copy_from_current(&c, &t)?;
                }
            } else if part.is_some_and(|p| chosen.contains(&p)) {
                // From the archive, as it is.
                from.insert(t.clone(), Rows::Backup);
            } else if t == "settings" {
                c.execute("DELETE FROM settings", [])?;
                if have_current {
                    copy_from_current(&c, &t)?;
                }
            } else {
                from.insert(t.clone(), Rows::Here);
                c.execute_batch(&format!("DELETE FROM {q}"))?;
                if have_current && part.is_some_and(keep_current) {
                    copy_from_current(&c, &t)?;
                }
            }
        }
        if have_current {
            c.execute_batch("DETACH DATABASE cur")?;
        }
        part_ways(&c, &from)?;
        // Each module whose files come back is told so when it next runs.
        if chosen.contains(&MODULES) && has_column(&c, "module_told", "restored")? {
            for module in module_data::coming(staged) {
                c.execute("UPDATE module_told SET restored = 1 WHERE module = ?1", [module])?;
            }
        }
        stage_db::remove_orphans(&c)?;
        // The rows are all in place, so what is derived from them can be filled again.
        stage_db::rebuild_derived(&c, &self.areas)?;
        // One file, so that the swap moves all of it.
        c.pragma_update(None, "journal_mode", "DELETE")?;
        drop(c);
        let _ = fs::remove_file(&current);
        Ok(())
    }
}

/// Where the rows of a table are from after a restore.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rows {
    /// The backup.
    Backup,
    /// This server, as it was.
    Here,
}

/// Numbers of accounts and libraries in tables that don't declare them as such: the table, its column, and whose number.
const ALSO_POINT: [(&str, &str, &str); 4] = [
    ("library_artwork_rules", "library_id", "libraries"),
    ("tasks", "by_account", "accounts"),
    ("tasks", "library_id", "libraries"),
    ("convert_runs", "library_id", "libraries"),
];

/// Lets go of every row that points from one side to the other. Account 2 here and account 2 of the backup are two
/// people, so a notice, a play queue or a sign-in of the one must never become the other's. Where the database says a
/// row can do without what it points at, it only forgets that; otherwise the row goes, and with it what points at it.
fn part_ways(c: &Connection, from: &BTreeMap<String, Rows>) -> Result<(), Error> {
    let mut points: Vec<(String, String, String, bool)> = ALSO_POINT
        .iter()
        .filter(|(t, _, _)| from.contains_key(*t))
        .map(|(t, column, to)| ((*t).to_owned(), (*column).to_owned(), (*to).to_owned(), false))
        .collect();
    for table in from.keys() {
        let mut q = c.prepare("SELECT \"from\", \"table\", on_delete FROM pragma_foreign_key_list(?1)")?;
        let rows = q.query_map([table], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, String>(2)?)))?;
        for row in rows {
            let (column, to, gone) = row?;
            // Modules go by name, the same on every server: see `stage_db::remove_orphans`.
            if to == "modules" {
                continue;
            }
            points.push((table.clone(), column, to, gone == "SET NULL"));
        }
    }
    for (table, column, to, forgets) in &points {
        if from.get(to).is_some_and(|side| from.get(table) != Some(side)) {
            let sql = if *forgets {
                format!("UPDATE \"{table}\" SET \"{column}\" = NULL")
            } else {
                format!("DELETE FROM \"{table}\" WHERE \"{column}\" IS NOT NULL")
            };
            c.execute(&sql, [])?;
        }
    }
    // What pointed at a row that went, on the same side: until nothing more goes.
    loop {
        let mut went = 0;
        for (table, column, to, forgets) in points.iter().filter(|p| from.get(&p.0) == Some(&Rows::Here)) {
            if table == to || from.get(to) != Some(&Rows::Here) || *forgets {
                continue;
            }
            let Some(key) = key_of(c, table, column)? else { continue };
            went += c.execute(
                &format!(
                    "DELETE FROM \"{table}\" WHERE \"{column}\" IS NOT NULL \
                     AND \"{column}\" NOT IN (SELECT \"{key}\" FROM \"{to}\")"
                ),
                [],
            )?;
        }
        if went == 0 {
            return Ok(());
        }
    }
}

/// The column that a pointing column names in the other table. None where it isn't declared.
fn key_of(c: &Connection, table: &str, column: &str) -> Result<Option<String>, Error> {
    let mut q = c.prepare("SELECT coalesce(\"to\", 'id') FROM pragma_foreign_key_list(?1) WHERE \"from\" = ?2")?;
    let mut rows = q.query([table, column])?;
    Ok(rows.next()?.map(|r| r.get(0)).transpose()?)
}

fn has_column(c: &Connection, table: &str, column: &str) -> Result<bool, Error> {
    let sql = "SELECT count(*) FROM pragma_table_info(?1) WHERE name = ?2";
    Ok(c.query_row(sql, [table, column], |r| r.get::<_, i64>(0))? > 0)
}

fn copy_from_current(c: &Connection, table: &str) -> Result<(), Error> {
    let columns = |schema: &str| -> Result<Vec<String>, Error> {
        let mut q = c.prepare(&format!("SELECT name FROM pragma_table_info(?1, '{schema}')"))?;
        Ok(q.query_map([table], |r| r.get(0))?.collect::<Result<_, _>>()?)
    };
    let cur = columns("cur")?;
    let list = columns("main")?
        .into_iter()
        .filter(|n| cur.contains(n))
        .map(|n| format!("\"{n}\""))
        .collect::<Vec<_>>()
        .join(",");
    if list.is_empty() {
        return Ok(());
    }
    c.execute_batch(&format!("INSERT OR REPLACE INTO main.\"{table}\"({list}) SELECT {list} FROM cur.\"{table}\""))?;
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> Result<(), Error> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut out = options.open(to)?;
    std::io::copy(&mut fs::File::open(from)?, &mut out)?;
    out.sync_all()?;
    Ok(())
}

/// Joins a checked relative path under a folder, and refuses anything that would still end up outside it on this
/// system.
fn safe_target(root: &Path, sub: &str, rel: &str) -> Result<PathBuf, &'static str> {
    let local = Path::new(rel);
    if !local.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err("its path tries to leave its folder");
    }
    Ok(root.join(sub).join(local))
}

/// Asks the next start to put a safety copy back.
pub fn ask_undo(f: &Folders, name: &str) -> Result<(), Error> {
    let none = || Error::Failed("There's no such safety copy.".into());
    if !safety_name(name) || !f.dir().join(name).join(JOURNAL).is_file() {
        return Err(none());
    }
    write_request(
        f,
        &Request {
            mode: "undo".into(),
            parts: vec![],
            has_db: false,
            copy: name.into(),
            name: String::new(),
            at: now(),
        },
    )
}

// ---------------------------------------------------------------- the swap

/// One thing to move: what's at `target` goes to `aside`, and `source` to `target`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Swap {
    target: PathBuf,
    #[serde(default)]
    source: PathBuf,
    aside: PathBuf,
    /// What was at `target` has gone to `aside`.
    #[serde(default)]
    moved: bool,
    /// `source` has come to `target`.
    #[serde(default, rename = "in")]
    came: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Journal {
    /// `applying`, `done` or `rolled-back`.
    state: String,
    swaps: Vec<Swap>,
    mode: String,
    #[serde(default)]
    parts: Vec<String>,
    #[serde(default)]
    name: String,
}

fn save_journal(dir: &Path, j: &Journal) -> Result<(), Error> {
    let json = serde_json::to_vec_pretty(j).map_err(|e| Error::Failed(e.to_string()))?;
    Ok(write_private(&dir.join(JOURNAL), &json)?)
}

/// Lists what a restore moves, all within what its parts cover.
fn plan_swaps(f: &Folders, safety: &Path, req: &Request) -> Vec<Swap> {
    let staged = f.data.join(STAGED);
    let mut out = Vec::new();
    let mut add = |target: PathBuf, source: PathBuf, aside: PathBuf| {
        out.push(Swap { target, source, aside: safety.join(aside), moved: false, came: false })
    };
    if req.has_db {
        add(
            f.data.join(wms_db::FILE),
            staged.join("database").join(wms_db::FILE),
            Path::new("database").join(wms_db::FILE),
        );
        for extra in ["-wal", "-shm"] {
            let n = format!("{}{extra}", wms_db::FILE);
            add(f.data.join(&n), PathBuf::new(), Path::new("database").join(n));
        }
    }
    for s in sources() {
        if !req.parts.iter().any(|p| p == s.part) {
            continue;
        }
        let (name, root, st) = (s.name(), s.root(f), staged.join(s.name()));
        if name == "themes" || name == "media-extras" {
            // These folders hold more than a backup does: only the files it has are swapped.
            let _ = walk_regular(&st, |rel, _| {
                add(root.join(rel), st.join(rel), Path::new(name).join(rel));
                Ok(())
            });
        } else if name == module_data::NAME {
            // A module's folder whole: half of what it had and half of what comes would fit nothing. The folders of
            // modules this backup says nothing about stay.
            for id in module_data::coming(&staged) {
                add(root.join(&id), st.join(&id), Path::new(name).join(&id));
            }
        } else {
            add(root, st, PathBuf::from(name));
        }
    }
    out
}

/// Renames, waiting out a file in use. Across drives it copies and then removes.
fn move_within(from: &Path, to: &Path) -> Result<(), std::io::Error> {
    fs::create_dir_all(crate::parent_of(to))?;
    let deadline = std::time::Instant::now() + RETRY;
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(e),
            Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => return copy_across(from, to),
            Err(e) if std::time::Instant::now() > deadline => return Err(e),
            Err(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

fn copy_across(from: &Path, to: &Path) -> Result<(), std::io::Error> {
    if fs::symlink_metadata(from)?.is_dir() {
        let copied = walk_regular(from, |rel, _| {
            let dst = to.join(rel);
            fs::create_dir_all(crate::parent_of(&dst)).map_err(Error::Io)?;
            fs::copy(from.join(rel), dst).map_err(Error::Io)?;
            Ok(())
        });
        if let Err(e) = copied {
            let _ = fs::remove_dir_all(to);
            return Err(std::io::Error::other(e.to_string()));
        }
        fs::remove_dir_all(from)
    } else {
        fs::copy(from, to)?;
        fs::remove_file(from)
    }
}

fn run_swaps(dir: &Path, j: &mut Journal) -> Result<(), Error> {
    for i in 0..j.swaps.len() {
        let (target, source, aside) = (j.swaps[i].target.clone(), j.swaps[i].source.clone(), j.swaps[i].aside.clone());
        let base = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if fs::symlink_metadata(&target).is_ok() {
            move_within(&target, &aside)
                .map_err(|e| Error::Failed(format!("{} couldn't be moved aside: {e}", base(&target))))?;
            j.swaps[i].moved = true;
            save_journal(dir, j)?;
        }
        if !source.as_os_str().is_empty() && fs::symlink_metadata(&source).is_ok() {
            move_within(&source, &target)
                .map_err(|e| Error::Failed(format!("{} couldn't be put in place: {e}", base(&target))))?;
            j.swaps[i].came = true;
            save_journal(dir, j)?;
        }
    }
    Ok(())
}

/// Reverses whatever a journal says happened. It's also what a start does on finding one left half done by a power cut.
fn undo_swaps(j: &mut Journal) -> Vec<String> {
    let mut trouble = Vec::new();
    for s in j.swaps.iter_mut().rev() {
        let base = s.target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut note = |r: Result<(), std::io::Error>| {
            if let Err(e) = r
                && e.kind() != std::io::ErrorKind::NotFound
            {
                trouble.push(format!("{base}: {e}"));
            }
        };
        if s.came {
            if !s.source.as_os_str().is_empty() {
                note(move_within(&s.target, &s.source));
            }
            s.came = false;
        }
        if s.moved {
            note(move_within(&s.aside, &s.target));
            s.moved = false;
        }
    }
    trouble
}

/// Brings a journal's marks into line with the disk, for one found half done. Each move is made and then noted, so the
/// note can be missing for the last one made. Anything it can't tell for certain is left as the journal has it.
fn reconcile(j: &mut Journal) {
    let exists = |p: &Path| !p.as_os_str().is_empty() && fs::symlink_metadata(p).is_ok();
    for s in &mut j.swaps {
        if !s.moved && exists(&s.aside) {
            s.moved = true;
        }
        if !s.came
            && s.moved
            && !s.source.as_os_str().is_empty()
            && !exists(&s.source)
            && exists(&s.target)
            && exists(&s.aside)
        {
            s.came = true;
        }
    }
}

/// Removes a safety folder once nothing is left in it but its journal and empty folders, and says whether it went. One
/// that still holds a file is someone's only copy of it.
fn remove_emptied(dir: &Path) -> bool {
    fn holds(dir: &Path, top: &Path) -> bool {
        let Ok(read) = fs::read_dir(dir) else { return true };
        read.filter_map(Result::ok).any(|e| {
            let p = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                holds(&p, top)
            } else {
                !(dir == top && matches!(e.file_name().to_str(), Some(JOURNAL) | Some("journal.tmp")))
            }
        })
    }
    !holds(dir, dir) && fs::remove_dir_all(dir).is_ok()
}

/// Gives a safety copy's file and where it goes back to as they are now, for a journal written when the data folder was
/// somewhere else: the copy is found by its name in the path, and what was under the old data folder is under this one.
fn rehome(f: &Folders, copy: &str, aside: &Path, target: &Path) -> (PathBuf, PathBuf) {
    let mark = format!("/{}/{copy}/", crate::DIR_NAME);
    let n = aside.to_string_lossy().replace('\\', "/");
    let Some(i) = n.find(&mark) else { return (aside.into(), target.into()) };
    let old_data = &n[..i];
    if stage_db::normalize_path(old_data) == stage_db::normalize_path(&f.data.to_string_lossy()) {
        return (aside.into(), target.into());
    }
    let aside_new = f.dir().join(copy).join(&n[i + mark.len()..]);
    let t = target.to_string_lossy().replace('\\', "/");
    let target_new = if stage_db::under(&t, &[stage_db::normalize_path(old_data)]) && t.len() > old_data.len() {
        f.data.join(t[old_data.len()..].trim_start_matches('/'))
    } else {
        target.into()
    };
    (aside_new, target_new)
}

/// Opens what was put in place, the way the server is about to.
fn end_sign_ins(data: &Path) -> Result<(), Error> {
    let c = Connection::open(data.join(wms_db::FILE))?;
    // What hangs on a sign-in goes with it.
    c.pragma_update(None, "foreign_keys", true)?;
    for table in ["notify_devices", "sessions"] {
        let there: bool =
            c.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1", [table], |r| {
                r.get(0)
            })?;
        if there {
            c.execute(&format!("DELETE FROM {table}"), [])?;
        }
    }
    Ok(())
}

fn check_restored_db(data: &Path) -> Result<(), Error> {
    let path = data.join(wms_db::FILE);
    if !path.exists() {
        return Err(Error::Failed("the restored database isn't there".into()));
    }
    let c = open_read_only(&path)?;
    let ok: String = c.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
    if ok != "ok" {
        return Err(Error::Failed(ok));
    }
    let id: i64 = c.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    if id != 0x5749_5459 {
        return Err(Error::Failed("it isn't one of WittyMediaServer's databases".into()));
    }
    Ok(())
}

/// Names a safety copy from a restore that was cut off part way, or `None`. The next start puts it back.
pub fn interrupted(f: &Folders) -> Option<String> {
    safety_copies(f).into_iter().find_map(|c| {
        let j: Journal = read_json(&f.dir().join(&c.name).join(JOURNAL))?;
        (j.state == "applying").then_some(c.name)
    })
}

/// Puts things back if a previous restore was cut off part way.
fn recover_interrupted(f: &Folders) -> Option<(String, Option<String>)> {
    for c in safety_copies(f) {
        let dir = f.dir().join(&c.name);
        let Some(mut j) = read_json::<Journal>(&dir.join(JOURNAL)).filter(|j| j.state == "applying") else { continue };
        // The list is written after each move, so a power cut can leave it one move behind: what is on the disk decides.
        reconcile(&mut j);
        let trouble = undo_swaps(&mut j);
        if !trouble.is_empty() {
            return Some((c.name, Some(trouble.join("; "))));
        }
        j.state = "rolled-back".into();
        let _ = save_journal(&dir, &j);
        if !remove_emptied(&dir) {
            return Some((
                c.name,
                Some("some of what was moved aside couldn't be matched to where it came from".into()),
            ));
        }
        return Some((c.name, None));
    }
    None
}

/// Carries out what's waiting. It returns `None` when nothing was. On any failure, everything is put back as it was,
/// and the server starts as usual.
pub fn apply(f: &Folders) -> Option<RestoreResult> {
    clean_leftovers(f);
    let mut res = RestoreResult { at: now(), ..Default::default() };
    if let Some((name, err)) = recover_interrupted(f) {
        res.mode = "recovery".into();
        match err {
            Some(err) => {
                res.error = format!(
                    "A restore was cut off, and not everything could be put back: {err}. What was there is in the backups folder, {name}."
                );
            }
            None => {
                res.ok = true;
                res.notes.push("A restore was cut off last time, so everything was put back as it was.".into());
            }
        }
        write_result(f, &res);
    }
    let Some(req) = pending(f) else {
        let _ = fs::remove_file(f.data.join(REQUEST));
        return (!res.mode.is_empty()).then_some(res);
    };
    let mut res = RestoreResult {
        at: now(),
        mode: req.mode.clone(),
        name: req.name.clone(),
        parts: req.parts.clone(),
        ..Default::default()
    };
    let finish = |mut res: RestoreResult, err: Option<String>| {
        let _ = fs::remove_file(f.data.join(REQUEST));
        let _ = fs::remove_dir_all(f.data.join(STAGED));
        res.ok = err.is_none();
        res.error = err.unwrap_or_default();
        write_result(f, &res);
        Some(res)
    };
    let stamp = stamp(now());
    let mut name = format!("{SAFETY_PREFIX}{stamp}");
    let mut i = 2;
    while fs::symlink_metadata(f.dir().join(&name)).is_ok() {
        name = format!("{SAFETY_PREFIX}{stamp}-{i}");
        i += 1;
    }
    let safety = f.dir().join(&name);
    if let Err(e) = fs::create_dir_all(&safety) {
        return finish(res, Some(e.to_string()));
    }
    let mut j = Journal {
        state: "applying".into(),
        swaps: vec![],
        mode: req.mode.clone(),
        parts: req.parts.clone(),
        name: req.name.clone(),
    };
    match req.mode.as_str() {
        "restore" => {
            if !f.data.join(STAGED).exists() {
                let _ = fs::remove_dir(&safety);
                return finish(res, Some("What was unpacked isn't there any more, so nothing was changed.".into()));
            }
            j.swaps = plan_swaps(f, &safety, &req);
        }
        "undo" => {
            if !safety_name(&req.copy) {
                let _ = fs::remove_dir(&safety);
                return finish(res, Some("There's no such safety copy.".into()));
            }
            let old = f.dir().join(&req.copy);
            let Some(prev) = read_json::<Journal>(&old.join(JOURNAL)) else {
                let _ = fs::remove_dir(&safety);
                return finish(res, Some("That safety copy can't be read, so nothing was changed.".into()));
            };
            res.parts = prev.parts.clone();
            let old_norm = stage_db::normalize_path(&old.to_string_lossy());
            for s in &prev.swaps {
                if s.aside.as_os_str().is_empty() {
                    continue;
                }
                // The list names places as they were when the restore ran. The data folder may have moved since, with
                // this copy in it: what was under the old one is under this one.
                let (src, target) = rehome(f, &req.copy, &s.aside, &s.target);
                if !stage_db::under(&src.to_string_lossy(), std::slice::from_ref(&old_norm)) {
                    continue; // a journal can only speak for its own folder
                }
                let Ok(rel) = src.strip_prefix(&old) else { continue };
                j.swaps.push(Swap { target, source: src.clone(), aside: safety.join(rel), moved: false, came: false });
            }
            // Nothing to put back isn't "done": saying so, and then removing the copy, lost what the restore had replaced.
            if j.swaps.is_empty() {
                let _ = fs::remove_dir(&safety);
                return finish(res, Some("That safety copy lists nothing that can be put back here, so nothing was changed and the copy is kept.".into()));
            }
            if !targets_allowed(f, &j.swaps) {
                let _ = fs::remove_dir(&safety);
                return finish(
                    res,
                    Some("That safety copy names somewhere it shouldn't, so nothing was changed.".into()),
                );
            }
        }
        other => {
            let _ = fs::remove_dir(&safety);
            return finish(res, Some(format!("No such kind of restore: {other:?}.")));
        }
    }
    if let Err(e) = save_journal(&safety, &j) {
        return finish(res, Some(e.to_string()));
    }
    let mut outcome = run_swaps(&safety, &mut j);
    let db_in = j.swaps.iter().any(|s| s.target == f.data.join(wms_db::FILE) && s.came);
    if outcome.is_ok()
        && db_in
        && let Err(e) = check_restored_db(&f.data)
    {
        outcome = Err(Error::Failed(format!("the restored database didn't open: {e}")));
    }
    // An undo swaps the whole database back, and the sign-ins of that day with it. Nobody is let back in that way.
    if outcome.is_ok()
        && db_in
        && req.mode == "undo"
        && let Err(e) = end_sign_ins(&f.data)
    {
        outcome = Err(Error::Failed(format!("the old sign-ins couldn't be ended: {e}")));
    }
    if let Err(err) = outcome {
        let trouble = undo_swaps(&mut j);
        if trouble.is_empty() {
            j.state = "rolled-back".into();
            let _ = save_journal(&safety, &j);
            if !remove_emptied(&safety) {
                return finish(
                    res,
                    Some(format!("{err}. What could be put back was, and the rest of what was there is in {name}.")),
                );
            }
            return finish(res, Some(format!("{err}. Everything was put back as it was.")));
        }
        let _ = save_journal(&safety, &j);
        return finish(
            res,
            Some(format!(
                "{err}, and not everything could be put back ({}). What was there is in {name}.",
                trouble.join("; ")
            )),
        );
    }
    j.state = "done".into();
    if let Err(e) = save_journal(&safety, &j) {
        res.notes.push(format!("The safety copy's list couldn't be saved: {e}"));
    }
    res.safety = name;
    if req.mode == "undo" {
        // The copy is spent once everything in it has gone back; anything still in it stays.
        remove_emptied(&f.dir().join(&req.copy));
        res.notes.push("What the restore replaced is back, and what it brought is kept as a safety copy.".into());
    }
    prune_safety(f);
    // A folder a part held may have gone with it, and the server expects these.
    let _ = fs::create_dir_all(&f.images);
    finish(res, None)
}

/// A journal is a file on disk, and only ever moves things this crate knows about.
fn targets_allowed(f: &Folders, swaps: &[Swap]) -> bool {
    let roots =
        [stage_db::normalize_path(&f.data.to_string_lossy()), stage_db::normalize_path(&f.images.to_string_lossy())];
    swaps.iter().all(|s| {
        let t = s.target.to_string_lossy();
        stage_db::under(&t, &roots) && !t.contains("..")
    })
}

/// Removes what a backup or check that was cut off left behind, which can be a decrypted copy, so it doesn't wait
/// about. The grace is in case the command line is making one right now.
pub fn clean_leftovers(f: &Folders) {
    for dir in f.archive_dirs() {
        let Ok(read) = fs::read_dir(&dir) else { continue };
        for e in read.filter_map(Result::ok) {
            let n = e.file_name().to_string_lossy().into_owned();
            if !(n.starts_with(".backup-") || n.starts_with(".restore-check-")) {
                continue;
            }
            let old = e
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|d| d > Duration::from_secs(600));
            if old {
                let _ = fs::remove_dir_all(e.path()).or_else(|_| fs::remove_file(e.path()));
            }
        }
    }
}

fn prune_safety(f: &Folders) {
    for c in safety_copies(f).into_iter().skip(KEEP_SAFETY) {
        let _ = fs::remove_dir_all(f.dir().join(c.name));
    }
}

fn write_result(f: &Folders, r: &RestoreResult) {
    if let Ok(json) = serde_json::to_vec_pretty(r) {
        let _ = write_private(&f.data.join(RESULT), &json);
    }
}
