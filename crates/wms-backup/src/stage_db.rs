// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The database in an archive is never used as it is. It is read as data: a clean database is built from this
//! program's own migrations, the rows are copied into it, and the rows are then checked: paths, settings that name
//! programs, and text that holds markup. A trigger, view, virtual table or odd index in the file has nowhere to go.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use wms_db::{
    Area,
    rusqlite::{Connection, params},
};

use crate::{Error, Folders, create, parts, refused, refused_whole, text, zipsafe::printable};

/// Refuses a database whose steps aren't exactly this server's: every area it has must be one this server knows, at
/// the step this server has it, and no area may be missing. A backup is restored only into the version whose database
/// it holds; one from any other version is refused, naming the version that made it when that's known.
pub(crate) fn check_areas(found: &BTreeMap<String, i64>, known: &[Area], made_by: Option<&str>) -> Result<(), Error> {
    let want = wms_db::newest(known);
    if *found == want {
        return Ok(());
    }
    let by = match made_by.map(|v| text::line(v, 40)).filter(|v| !v.is_empty()) {
        Some(v) => format!("WittyMediaServer {v}"),
        None => "another version of WittyMediaServer".to_owned(),
    };
    let differs = want
        .iter()
        .filter(|(name, step)| found.get(*name) != Some(step))
        .map(|(name, _)| printable(name))
        .chain(found.keys().filter(|n| !want.contains_key(*n)).map(|n| printable(n)))
        .collect::<Vec<_>>()
        .join(", ");
    Err(refused_whole(format!(
        "it was made by {by}, whose database isn't this version's (it differs in: {differs}). Restore it with the \
         version that made it, or make a new backup there"
    )))
}

/// The tables an area derives from its others, and keeps itself: virtual tables, such as a search index, and the
/// ordinary tables SQLite keeps inside them. A backup never carries these, so none is copied from a file. They are
/// filled again by [`rebuild_derived`].
pub(crate) fn derived_tables(c: &Connection) -> Result<BTreeSet<String>, Error> {
    let all = names(c, "table", "main")?;
    let virtual_ones: Vec<String> = {
        let mut q =
            c.prepare("SELECT name FROM main.sqlite_master WHERE type = 'table' AND sql LIKE 'CREATE VIRTUAL%'")?;
        q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    Ok(all.into_iter().filter(|t| virtual_ones.iter().any(|v| t == v || t.starts_with(&format!("{v}_")))).collect())
}

/// Fills the search indexes again, once the rows of a restored database are all in place. An index that keeps its own
/// copy of the text of another table is rebuilt from that table. An index that keeps none (the library's, which is
/// made of several tables) is filled by the area that owns it.
pub(crate) fn rebuild_derived(c: &Connection, areas: &[Area]) -> Result<(), Error> {
    let virtual_ones: Vec<(String, String)> = {
        let mut q =
            c.prepare("SELECT name, sql FROM main.sqlite_master WHERE type = 'table' AND sql LIKE 'CREATE VIRTUAL%'")?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
    };
    for (name, sql) in virtual_ones {
        if external_content(&sql) {
            c.execute(&format!("INSERT INTO {0}({0}) VALUES ('rebuild')", quote(&name)), [])?;
        }
    }
    for area in areas {
        if let Some(rebuild) = area.rebuild {
            rebuild(c)
                .map_err(|e| Error::Failed(format!("The {} search index couldn't be filled again: {e}", area.name)))?;
        }
    }
    Ok(())
}

/// Whether an FTS5 table's definition says its text comes from another table: `content='that'`, and not the contentless
/// `content=''`.
fn external_content(sql: &str) -> bool {
    let lower = sql.to_ascii_lowercase();
    if !lower.contains("fts5") {
        return false;
    }
    let Some(at) = lower.find("content=") else { return false };
    let value = lower[at + "content=".len()..].trim_start();
    let delimiter = value.chars().next().filter(|c| matches!(c, '\'' | '"'));
    match delimiter {
        Some(q) => value[1..].split(q).next().is_some_and(|name| !name.is_empty()),
        None => value.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_'),
    }
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn safe_ident(s: &str) -> bool {
    let mut c = s.chars();
    c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_') && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn names(c: &Connection, kind: &str, schema: &str) -> Result<Vec<String>, Error> {
    let mut q = c.prepare(&format!("SELECT name FROM {schema}.sqlite_master WHERE type = ?1 ORDER BY name"))?;
    Ok(q.query_map([kind], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// Columns of a table, refusing a computed one: this server's database never has one.
fn columns(c: &Connection, schema: &str, table: &str) -> Result<Vec<String>, Error> {
    let mut q = c.prepare(&format!("SELECT name, hidden FROM pragma_table_xinfo(?1, '{schema}')"))?;
    let rows: Vec<(String, i64)> = q.query_map([table], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    if rows.iter().any(|(_, hidden)| *hidden != 0) {
        return Err(refused(
            crate::DB_ENTRY,
            &format!("table {} has a computed column, which this server's database never has", printable(table)),
        ));
    }
    Ok(rows.into_iter().map(|(n, _)| n).collect())
}

/// Checks the file, then copies its rows into a new database built by this program, area by area at the steps the file
/// was made at, and brings the new one forward. `said` is what the manifest says each area's step was, and `areas` is
/// what this server knows. Returns the steps the file was at.
pub(crate) fn copy_into_clean(
    archive: &Path,
    clean_dir: &Path,
    said: &BTreeMap<String, i64>,
    areas: &[Area],
) -> Result<BTreeMap<String, i64>, Error> {
    let broken =
        |e: wms_db::rusqlite::Error| refused(crate::DB_ENTRY, &format!("it's damaged: {}", printable(&e.to_string())));
    let old = create::open_read_only(archive).map_err(|_| refused(crate::DB_ENTRY, "it can't be opened"))?;
    let ok: String = old.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0)).map_err(broken)?;
    if ok != "ok" {
        return Err(refused(crate::DB_ENTRY, &format!("it's damaged: {}", printable(&ok))));
    }
    let id: i64 = old.query_row("PRAGMA application_id", [], |r| r.get(0)).map_err(broken)?;
    if id != 0x5749_5459 {
        return Err(refused(crate::DB_ENTRY, "it isn't a database this version of WittyMediaServer made"));
    }
    let steps = create::area_steps(&old).map_err(|_| refused(crate::DB_ENTRY, "it doesn't say which version it is"))?;
    if steps != *said {
        return Err(refused(crate::DB_ENTRY, "its version isn't the one the manifest says"));
    }
    check_areas(&steps, areas, None)?;
    wms_db::build(clean_dir, areas)?;
    let base = Connection::open(clean_dir.join(wms_db::FILE))?;
    let base_triggers = names(&base, "trigger", "main")?;
    if let Some(view) = names(&old, "view", "main")?.first() {
        return Err(refused(
            crate::DB_ENTRY,
            &format!("it has a view ({}), which this server's database never has", printable(view)),
        ));
    }
    for t in names(&old, "trigger", "main")? {
        if !base_triggers.contains(&t) {
            return Err(refused(
                crate::DB_ENTRY,
                &format!("it has a trigger this server doesn't know ({}), so its SQL has been changed", printable(&t)),
            ));
        }
    }
    let virtual_tables: i64 = old
        .query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND sql LIKE 'CREATE VIRTUAL%'", [], |r| {
            r.get(0)
        })
        .map_err(broken)?;
    if virtual_tables > 0 {
        return Err(refused(crate::DB_ENTRY, "it has a virtual table, which this server's database never has"));
    }
    // Rows are read one table at a time, by column name, as values. What an area derives (a search index and what
    // SQLite keeps in it) isn't read: it's filled again once everything is in.
    let in_archive: BTreeSet<String> = names(&old, "table", "main")?.into_iter().collect();
    drop(old);
    let derived = derived_tables(&base)?;
    base.pragma_update(None, "foreign_keys", false)?;
    base.execute("ATTACH DATABASE ?1 AS old", [archive.to_string_lossy()])?;
    for table in names(&base, "table", "main")? {
        if !in_archive.contains(&table)
            || parts::never(&table)
            || table.starts_with("sqlite_")
            || derived.contains(&table)
            || !safe_ident(&table)
        {
            continue;
        }
        let old_cols = columns(&base, "old", &table)?;
        let cols: Vec<String> =
            columns(&base, "main", &table)?.into_iter().filter(|c| old_cols.contains(c) && safe_ident(c)).collect();
        if cols.is_empty() {
            continue;
        }
        let list = cols.iter().map(|c| quote(c)).collect::<Vec<_>>().join(",");
        // A row a new database starts with (an area's choices as they are before anyone chose) gives way to the backup's.
        // Where the backup has none, because that part wasn't in it, it stays.
        let sql = format!(
            "DELETE FROM main.{t} WHERE EXISTS (SELECT 1 FROM old.{t}); \
             INSERT INTO main.{t}({list}) SELECT {list} FROM old.{t};",
            t = quote(&table)
        );
        base.execute_batch(&sql).map_err(|e| {
            refused(
                crate::DB_ENTRY,
                &format!("a row in table {} doesn't fit: {}", printable(&table), printable(&e.to_string())),
            )
        })?;
    }
    base.execute_batch("DETACH DATABASE old")?;
    remove_orphans(&base)?;
    Ok(steps)
}

/// Removes rows whose parent is gone, and refuses if any are left that can't be.
pub(crate) fn remove_orphans(c: &Connection) -> Result<(), Error> {
    let has = |t: &str| -> bool {
        c.query_row("SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1", [t], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap_or(0)
            > 0
    };
    if has("library_folders") && has("libraries") {
        c.execute("DELETE FROM library_folders WHERE library_id NOT IN (SELECT id FROM libraries)", [])?;
    }
    // What was kept for a module that isn't in the list: the module's own row belongs to another part, which wasn't
    // chosen, or was left out.
    if has("modules") {
        let mut q = c.prepare(
            "SELECT t.name, k.\"from\" FROM sqlite_master t JOIN pragma_foreign_key_list(t.name) k
             WHERE t.type = 'table' AND k.\"table\" = 'modules'",
        )?;
        let children: Vec<(String, String)> =
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        for (table, column) in children {
            let (table, column) = (quote(&table), quote(&column));
            c.execute(&format!("DELETE FROM {table} WHERE {column} NOT IN (SELECT id FROM modules)"), [])?;
        }
    }
    let left: i64 = c.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| r.get(0))?;
    if left > 0 {
        return Err(refused(crate::DB_ENTRY, "some of its rows point at rows that aren't there"));
    }
    Ok(())
}

/// Settings that name programs or folders on another machine. The server starts programs and writes files by these,
/// so they aren't taken from a file, whoever made it. Remote access is off after a restore until someone turns it on
/// again from home.
const ALWAYS_DROPPED: [&str; 8] =
    ["remoteaccess", "trustedproxies", "publicurl", "portmapping", "backupkey", "backupfolder", "backuplast", "p2p"];
/// Settings that hold addresses the server will contact. Kept only from a protected archive, as nobody can have
/// changed one of those without the password.
const ADDRESS_SETTINGS: [&str; 4] = ["agents", "lyricsmirror", "modulesources", "modulestores"];

fn place_setting(normal: &str) -> bool {
    ["path", "dir", "folder", "exe", "binary", "command", "cmd", "program"].iter().any(|s| normal.ends_with(s))
}

fn looks_like_address(v: &str) -> bool {
    v.match_indices("://").any(|(i, _)| {
        let scheme = v[..i].rsplit(|c: char| !(c.is_ascii_alphanumeric() || "+.-".contains(c))).next().unwrap_or("");
        scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
    })
}

/// What was taken out of the rows, for the person to read.
#[derive(Default)]
pub(crate) struct Said {
    pub dropped: Vec<String>,
    pub notes: Vec<String>,
}

/// The ways in from outside, which have tables of their own. They are off after a restore, whoever made the backup.
/// Without a password nothing proves nobody changed the file, so its devices, its relays' addresses and its key (which
/// making such a backup leaves out) aren't taken from it.
fn sanitize_ways_in(c: &Connection, protected: bool, said: &mut Said) -> Result<(), Error> {
    let tables = names(c, "table", "main")?;
    let has = |t: &str| tables.iter().any(|n| n == t);
    let mut off = 0;
    if has("remote_state") {
        off += c.execute("DELETE FROM remote_state", [])?;
    }
    if has("p2p_settings") {
        let was_on = c.execute("UPDATE p2p_settings SET enabled = 0 WHERE enabled <> 0", [])?;
        off += was_on;
        if !protected {
            if was_on > 0 {
                said.notes.push(CONNECT_AGAIN.into());
            }
            c.execute("UPDATE p2p_settings SET static_relays = '[]', own_relays = '[]'", [])?;
        }
    }
    if !protected {
        for table in ["p2p_relay_servers", "p2p_relay_codes", "p2p_identity", "p2p_devices"] {
            if has(table) {
                c.execute_batch(&format!("DELETE FROM {table}"))?;
            }
        }
    }
    if off > 0 && !said.notes.iter().any(|n| n == REMOTE_OFF) {
        said.notes.push(REMOTE_OFF.into());
    }
    Ok(())
}

const REMOTE_OFF: &str = "Remote access stays off after a restore until you turn it on again from home.";

const CONNECT_AGAIN: &str = "This backup has no password, so the ways in from outside aren't in it. Connect the devices you use away from home again, add your relays again, and give friends who use yours a new code.";

pub(crate) fn sanitize_settings(c: &Connection, protected: bool, said: &mut Said) -> Result<(), Error> {
    let all: Vec<(String, String)> = {
        let mut q = c.prepare("SELECT key, value FROM settings")?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
    };
    let (mut places, mut offs, mut addrs) = (vec![], vec![], vec![]);
    for (k, v) in all {
        let n = create::normal(&k);
        let drop = if ALWAYS_DROPPED.contains(&n.as_str()) {
            offs.push(k.clone());
            true
        } else if place_setting(&n) {
            places.push(k.clone());
            true
        } else if !protected && create::is_secret_setting(&k, &[]) {
            // Making a backup with no password leaves these out, so one in the file was put there afterwards: this
            // server's identity, or a key of someone else's.
            true
        } else if !protected && (ADDRESS_SETTINGS.contains(&n.as_str()) || looks_like_address(&v)) {
            addrs.push(k.clone());
            true
        } else {
            false
        };
        if drop {
            c.execute("DELETE FROM settings WHERE key = ?1", [&k])?;
        }
    }
    if !places.is_empty() {
        said.dropped.push(format!(
            "Settings that name a program or folder on the old machine, which you set again here: {}.",
            places.join(", ")
        ));
    }
    if !offs.is_empty() {
        said.notes.push(REMOTE_OFF.into());
    }
    if !addrs.is_empty() {
        said.dropped.push(format!(
            "Settings holding web addresses, since this backup has no password to prove nobody changed them: {}.",
            addrs.join(", ")
        ));
    }
    Ok(())
}

/// A path from an archive compared with a folder from an archive. It may be from another system, so this works on the
/// text, not on this machine's idea of a path.
pub(crate) fn normalize_path(p: &str) -> String {
    let p = p.replace('\\', "/");
    let drive = p.as_bytes().get(1) == Some(&b':');
    let mut parts: Vec<&str> = Vec::new();
    for seg in p.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    let rooted = p.starts_with('/');
    let mut out = if rooted { format!("/{}", parts.join("/")) } else { parts.join("/") };
    if drive {
        out = out.to_lowercase();
    }
    if out.len() > 1 { out.trim_end_matches('/').to_owned() } else { out }
}

pub(crate) fn looks_absolute(p: &str) -> bool {
    let b = p.as_bytes();
    p.starts_with('/') || p.starts_with("\\\\") || (b.len() > 2 && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/'))
}

pub(crate) fn under(p: &str, roots: &[String]) -> bool {
    let n = normalize_path(p);
    roots.iter().any(|r| n == *r || n.starts_with(&format!("{r}/")))
}

const SYSTEM_ROOTS: [&str; 18] = [
    "/etc",
    "/proc",
    "/sys",
    "/dev",
    "/boot",
    "/root",
    "/run",
    "/bin",
    "/sbin",
    "/lib",
    "/lib64",
    "/usr",
    "/var/lib",
    "c:/windows",
    "c:/program files",
    "c:/program files (x86)",
    "c:/programdata",
    "/system",
];

/// Why a library folder from an archive mustn't be used, or `None`.
pub(crate) fn dangerous_root(p: &str, f: &Folders) -> Option<&'static str> {
    let n = normalize_path(p);
    if !looks_absolute(p) {
        return Some("it isn't a full path");
    }
    let s = p.replace('\\', "/");
    if s.starts_with("//?/") || s.starts_with("//./") {
        return Some("it's a device path, which nobody needs for a library");
    }
    if n.is_empty() || n == "/" || n == "." || (n.len() == 2 && n.as_bytes()[1] == b':') {
        return Some("it's a whole drive's top level");
    }
    if s.contains("/../") || s.ends_with("/..") {
        return Some("it steps out of itself");
    }
    let lower = n.to_lowercase();
    if SYSTEM_ROOTS.iter().any(|r| lower == *r || lower.starts_with(&format!("{r}/")))
        || n == "/Library"
        || n.starts_with("/Library/")
    {
        return Some("it's a system folder");
    }
    if under(p, &[normalize_path(&f.data.to_string_lossy())]) {
        return Some("it's inside the server's own data folder");
    }
    None
}

/// Checks and cleans the rows of a database built from an archive, and says what was left out.
pub(crate) fn sanitize_rows(c: &Connection, protected: bool, f: &Folders, said: &mut Said) -> Result<(), Error> {
    c.execute("DELETE FROM sessions", [])?;
    sanitize_settings(c, protected, said)?;
    sanitize_ways_in(c, protected, said)?;
    // Library folders: a scan would send this machine's sign-in to a share, and a path outside a sensible place would
    // let a row in a file point the server at anything on this machine.
    let folders: Vec<(i64, i64, String)> = {
        let mut q = c.prepare("SELECT library_id, position, path FROM library_folders")?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?
    };
    for (library, position, path) in folders {
        let mut why = dangerous_root(&path, f).map(str::to_owned);
        if why.is_none() && !protected && path.replace('\\', "/").starts_with("//") {
            why = Some("it's on another machine, and this backup has no password to prove it's yours. Add it again under Libraries".into());
        }
        if let Some(why) = why {
            said.dropped.push(format!("The library folder {}, because {why}.", printable(&path)));
            c.execute(
                "DELETE FROM library_folders WHERE library_id = ?1 AND position = ?2",
                params![library, position],
            )?;
        }
    }
    if !protected {
        sanitize_unproven(c, said)?;
    }
    if !protected && names(c, "table", "main")?.iter().any(|t| t == "module_settings") {
        // The same for a module's secrets.
        c.execute("DELETE FROM module_settings WHERE secret = 1", [])?;
    }
    clean_text(c, "libraries", "name", 200)?;
    clean_text(c, "accounts", "name", 200)?;
    clean_text(c, "accounts", "display_name", 200)?;
    sanitize_accounts(c, protected)?;
    Ok(())
}

/// What isn't taken from a backup with no password, as nothing proves who wrote it: addresses this server would call,
/// and rules that replace files by themselves.
fn sanitize_unproven(c: &Connection, said: &mut Said) -> Result<(), Error> {
    let tables = names(c, "table", "main")?;
    let has = |table: &str| tables.iter().any(|t| t == table);
    if has("notify_home") {
        c.execute("DELETE FROM notify_home", [])?;
    }
    if has("notify_channels") {
        // Making a backup with no password leaves a webhook out, so one in the file was put there afterwards.
        c.execute("UPDATE notify_channels SET webhook_on = 0, webhook_url = '', webhook_secret = ''", [])?;
    }
    if has("settings") {
        c.execute("DELETE FROM settings WHERE key = 'notify-push-key'", [])?;
    }
    if has("convert_manager") && c.execute("DELETE FROM convert_manager", [])? > 0 {
        said.dropped.push(
            "The connection to the transcode manager, since this backup has no password to prove its address is yours."
                .into(),
        );
    }
    if has("module_files") {
        // Modules may delete the files it names, and nothing proves that they wrote them.
        c.execute("DELETE FROM module_files", [])?;
    }
    if has("convert_config") {
        c.execute("DELETE FROM convert_config WHERE NOT json_valid(json)", [])?;
        let off = c.execute(
            "UPDATE convert_config SET json = json_set(json, '$.auto', json('false'), '$.allowWrites', json('false'))
             WHERE key LIKE 'rule:%' AND (json_extract(json, '$.auto') OR json_extract(json, '$.allowWrites'))",
            [],
        )?;
        if off > 0 {
            said.dropped.push(
                "Libraries that convert new files by themselves, which you turn on again if you want them, since this backup has no password to prove they're yours."
                    .into(),
            );
        }
    }
    Ok(())
}

fn clean_text(c: &Connection, table: &str, col: &str, max: usize) -> Result<(), Error> {
    let rows: Vec<(i64, String)> = {
        let mut q = c.prepare(&format!("SELECT rowid, {col} FROM {table} WHERE {col} IS NOT NULL"))?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
    };
    for (id, v) in rows {
        let clean = text::line(&v, max);
        if clean != v {
            // A name's case-folded key must stay unique, so only a change that keeps it is made on accounts.
            c.execute(&format!("UPDATE OR IGNORE {table} SET {col} = ?1 WHERE rowid = ?2"), params![clean, id])?;
        }
    }
    Ok(())
}

/// A stored password is an Argon2 hash or nothing. Anything else can't be checked, so nobody can sign in with it, and
/// it isn't kept.
fn sanitize_accounts(c: &Connection, protected: bool) -> Result<(), Error> {
    c.execute("DELETE FROM accounts WHERE trim(name) = ''", [])?;
    c.execute(
        "UPDATE accounts SET password_hash = '' WHERE password_hash <> '' AND password_hash NOT LIKE '$argon2%'",
        [],
    )?;
    let limits: Vec<(i64, String)> = {
        let mut q = c.prepare("SELECT id, limits FROM accounts WHERE limits IS NOT NULL")?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
    };
    for (id, v) in limits {
        if serde_json::from_str::<serde_json::Value>(&v).is_err() {
            c.execute("UPDATE accounts SET limits = NULL WHERE id = ?1", [id])?;
        }
    }
    if !protected {
        c.execute("UPDATE accounts SET totp_secret = NULL, totp_on = 0, totp_last = 0, recovery_codes = NULL", [])?;
    }
    Ok(())
}
