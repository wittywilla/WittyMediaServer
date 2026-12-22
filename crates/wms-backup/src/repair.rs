// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A repair that has to replace the database can't do it while the server has the file open, so it works like a reset: a
//! new database is built beside the old one, a request is written, and the next start swaps it in before anything opens
//! the database. The old files are kept.

use std::{fs, path::Path, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{
    DIR_NAME, Error,
    create::{now, stamp},
    restore::write_private,
};

const REQUEST: &str = "repair-request.json";
const RESULT: &str = "repair-result.json";
const STAGE_PREFIX: &str = "repair-stage-";

/// A new database waiting to replace the one in use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairRequest {
    /// The folder in the data folder holding the new database.
    pub stage: String,
    /// The folder in the data folder the old files move to, inside `backups`.
    #[serde(rename = "keepIn")]
    pub keep_in: String,
    /// When it was asked for.
    pub at: i64,
}

/// How the last repair went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepairResult {
    /// Whether it worked.
    pub ok: bool,
    /// Where the old files were kept.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kept: String,
    /// Why it didn't.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// When.
    pub at: i64,
}

fn stage_name(name: &str) -> bool {
    name.strip_prefix(STAGE_PREFIX).is_some_and(|rest| {
        rest.len() == 15
            && rest.as_bytes()[8] == b'-'
            && rest.bytes().enumerate().all(|(i, b)| i == 8 || b.is_ascii_digit())
    })
}

/// Whether `keep_in` is a folder inside the backups folder, spelled plainly.
fn kept_in_backups(keep_in: &str) -> bool {
    let p = Path::new(keep_in);
    let mut parts = p.components();
    matches!(parts.next(), Some(std::path::Component::Normal(n)) if n == DIR_NAME)
        && parts.clone().count() >= 1
        && parts.all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Makes the folder a new database is built in.
pub fn new_stage(data: &Path, at: i64) -> Result<String, Error> {
    let name = format!("{STAGE_PREFIX}{}", stamp(at));
    fs::create_dir(data.join(&name))?;
    Ok(name)
}

/// The tables a database derives from others (a search index, and what SQLite keeps in it): they are filled again,
/// never copied.
pub fn derived_tables(c: &wms_db::rusqlite::Connection) -> Result<std::collections::BTreeSet<String>, Error> {
    crate::stage_db::derived_tables(c)
}

/// Fills the derived tables of a database again from the rows it holds.
pub fn rebuild_derived(c: &wms_db::rusqlite::Connection, areas: &[wms_db::Area]) -> Result<(), Error> {
    crate::stage_db::rebuild_derived(c, areas)
}

/// Writes the request for the next start. It must pass checks: the stage has its database, and the old files are kept
/// in the backups folder.
pub fn ask(data: &Path, request: &RepairRequest) -> Result<(), Error> {
    if !stage_name(&request.stage) {
        return Err(Error::Failed("There's no such repair.".into()));
    }
    if !kept_in_backups(&request.keep_in) {
        return Err(Error::Failed("The old database has to be kept in the backups folder.".into()));
    }
    if !data.join(&request.stage).join(wms_db::FILE).exists() {
        return Err(Error::Failed("The new database isn't there.".into()));
    }
    let json = serde_json::to_vec_pretty(request).map_err(|e| Error::Failed(e.to_string()))?;
    Ok(write_private(&data.join(REQUEST), &json)?)
}

/// The request waiting, or `None`.
pub fn pending(data: &Path) -> Option<RepairRequest> {
    serde_json::from_slice(&fs::read(data.join(REQUEST)).ok()?).ok()
}

/// Takes back a waiting repair, and removes what was built for it.
pub fn cancel(data: &Path) -> Result<(), Error> {
    if let Some(r) = pending(data).filter(|r| stage_name(&r.stage)) {
        let _ = fs::remove_dir_all(data.join(r.stage));
    }
    match fs::remove_file(data.join(REQUEST)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// How the last repair went, or `None`.
pub fn last(data: &Path) -> Option<RepairResult> {
    serde_json::from_slice(&fs::read(data.join(RESULT)).ok()?).ok()
}

/// Carries out a waiting repair, if there is one, and returns `None` if there wasn't. Nothing else may have the database
/// open. If anything can't move, every file goes back where it was and the old database stays in use.
pub fn apply(data: &Path) -> Option<RepairResult> {
    let Some(r) = pending(data) else {
        let _ = fs::remove_file(data.join(REQUEST)); // not one this version can read
        return None;
    };
    let mut res = RepairResult { at: now(), ..Default::default() };
    match swap(data, &r) {
        Ok(()) => {
            res.ok = true;
            res.kept = r.keep_in.clone();
            let _ = fs::remove_dir_all(data.join(&r.stage));
        }
        Err(e) => res.error = e.to_string(),
    }
    let _ = fs::remove_file(data.join(REQUEST));
    if let Ok(json) = serde_json::to_vec_pretty(&res) {
        let _ = write_private(&data.join(RESULT), &json);
    }
    Some(res)
}

fn rename_waiting(from: &Path, to: &Path) -> std::io::Result<()> {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        match fs::rename(from, to) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound && std::time::Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(200));
            }
            other => return other,
        }
    }
}

fn swap(data: &Path, r: &RepairRequest) -> Result<(), Error> {
    if !stage_name(&r.stage) || !kept_in_backups(&r.keep_in) {
        return Err(Error::Failed("That repair request doesn't look right, so it was ignored.".into()));
    }
    let stage = data.join(&r.stage).join(wms_db::FILE);
    if !stage.exists() {
        return Err(Error::Failed("The new database isn't there any more.".into()));
    }
    let keep = data.join(&r.keep_in).join("replaced");
    fs::create_dir_all(&keep)?;
    let mut moved: Vec<String> = Vec::new();
    let undo = |moved: &[String]| {
        for name in moved {
            let _ = fs::rename(keep.join(name), data.join(name));
        }
    };
    for suffix in ["", "-wal", "-shm"] {
        let name = format!("{}{suffix}", wms_db::FILE);
        match rename_waiting(&data.join(&name), &keep.join(&name)) {
            Ok(()) => moved.push(name),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                undo(&moved);
                return Err(Error::Failed(format!("{name} couldn't be moved: {e}")));
            }
        }
    }
    if let Err(e) = rename_waiting(&stage, &data.join(wms_db::FILE)) {
        undo(&moved);
        return Err(Error::Failed(format!("The new database couldn't be moved into place: {e}")));
    }
    Ok(())
}
