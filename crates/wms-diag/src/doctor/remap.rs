// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Moving a drive: when a library's folder moved, every path under the old place is rewritten to the new one.
//!
//! The rewrite goes through every text column of every table of the database, so it covers the tables that exist now
//! (library folders) and the ones the metadata area adds, without either knowing the other. The check that the files
//! really are in the new place looks at the library folders and, where a [`MetadataSource`](super::MetadataSource)
//! exists, at a spread of titles' files.

use std::{fs, path::Path};

use serde::{Deserialize, Serialize};
use wms_db::rusqlite::{self, Connection, Transaction, types::Value};

use super::{
    DoctorEnv, FixContext, FixError,
    data::quote,
    env::OpenError,
    metadata::{item_file, library_roots},
};

/// What moving a folder would do.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RemapPlan {
    /// Where it was.
    pub from: String,
    /// Where it is now.
    pub to: String,
    /// Library folders that change.
    pub roots: usize,
    /// Every value that would change.
    pub rows: usize,
    /// Files looked for.
    pub checked: usize,
    /// ...and found in the new place.
    pub found: usize,
    /// A few of the new paths.
    pub sample: Vec<String>,
    /// A few that weren't there.
    #[serde(rename = "notFound")]
    pub not_found: Vec<String>,
    /// It can be done.
    #[serde(rename = "canApply")]
    pub can_apply: bool,
    /// Why not, or a note.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    /// It was done.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub applied: bool,
    /// Where the safety copy is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub copy: String,
}

const SAMPLE: usize = 2000;
const COLLECT_MAX: usize = 200_000;
/// The share of files, in percent, that must be in the new place.
const MIN_SHARE: usize = 60;

/// `v` moved from one root to another, if it's under the first.
pub(crate) fn remapped(v: &str, from: &str, to: &str) -> Option<String> {
    let from = from.trim_end_matches(['/', '\\']);
    let to = to.trim_end_matches(['/', '\\']);
    if from.is_empty() || v.len() < from.len() || !v.is_char_boundary(from.len()) {
        return None;
    }
    let head = &v[..from.len()];
    if head.to_lowercase() != from.to_lowercase() {
        return None;
    }
    if !cfg!(windows) && head != from {
        return None;
    }
    let rest = &v[from.len()..];
    if !rest.is_empty() && !rest.starts_with(['/', '\\']) {
        return None;
    }
    // A drive can move between systems: the rest of the path takes the new one's separators.
    let rest = if to.contains('/') && !to.contains('\\') {
        rest.replace('\\', "/")
    } else if to.contains('\\') {
        rest.replace('/', "\\")
    } else {
        rest.to_string()
    };
    Some(format!("{to}{rest}"))
}

/// The text columns that can hold a path, by table: the others can't, and aren't read. A column that is part of a
/// table's key is left alone.
/// A table, the columns that may hold a path, and the columns that make up its key.
type Columns = Vec<(String, Vec<String>, Vec<String>)>;

fn remap_columns(c: &Connection) -> rusqlite::Result<Columns> {
    let tables: Vec<String> = {
        let mut stmt = c.prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name <> 'migrations' ORDER BY name")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut out = vec![];
    for t in tables {
        let mut stmt = c.prepare(&format!("PRAGMA table_info({})", quote(&t)))?;
        let info: Vec<(String, String, i64)> =
            stmt.query_map([], |r| Ok((r.get(1)?, r.get(2)?, r.get(5)?)))?.collect::<rusqlite::Result<_>>()?;
        let pk: Vec<String> = info.iter().filter(|c| c.2 > 0).map(|c| c.0.clone()).collect();
        let cols: Vec<String> = info
            .iter()
            .filter(|c| c.2 == 0)
            .filter(|c| {
                let ty = c.1.to_uppercase();
                ty.is_empty() || ty.contains("TEXT") || ty.contains("CHAR")
            })
            .map(|c| c.0.clone())
            .collect();
        if !cols.is_empty() {
            out.push((t, cols, pk));
        }
    }
    Ok(out)
}

/// Protects the wildcards in a path; the % it ends with stays one.
fn like_escape(path: &str) -> String {
    let body: String =
        path.chars().flat_map(|c| if matches!(c, '\\' | '%' | '_') { vec!['\\', c] } else { vec![c] }).collect();
    format!("{body}%")
}

fn count_rows(c: &Connection, from: &str) -> rusqlite::Result<usize> {
    let like = like_escape(from.trim_end_matches(['/', '\\']));
    let mut n = 0usize;
    for (t, cols, _) in remap_columns(c)? {
        for col in cols {
            let k: i64 = c.query_row(
                &format!("SELECT count(*) FROM {} WHERE {} LIKE ?1 ESCAPE '\\'", quote(&t), quote(&col)),
                [&like],
                |r| r.get(0),
            )?;
            n += k as usize;
        }
    }
    Ok(n)
}

/// Works out what moving `from` to `to` would change, and checks the files are really there. It changes nothing.
pub fn plan_remap(env: &DoctorEnv, from: &str, to: &str) -> Result<RemapPlan, FixError> {
    let (from, to) = (from.trim(), to.trim());
    if from.is_empty() || to.is_empty() {
        return Err(FixError::said("say both where the folder was, and where it is now"));
    }
    let mut p = RemapPlan { from: from.into(), to: to.into(), ..RemapPlan::default() };
    if !Path::new(to).is_absolute() {
        return Err(FixError::said("the new place has to be a full path"));
    }
    if !fs::metadata(to).is_ok_and(|m| m.is_dir()) {
        p.why = format!("The new place isn't a folder this program can see: {to}");
        return Ok(p);
    }
    if Path::new(to).starts_with(&env.data) {
        p.why = "The new place can't be inside the server's data folder.".into();
        return Ok(p);
    }
    env.close_db();
    let planned = env
        .with_read(|c| -> Result<RemapPlan, FixError> {
            let roots = library_roots(c)?;
            let mut all: Vec<String> = vec![];
            for r in &roots {
                if let Some(n) = remapped(&r.path, from, to) {
                    p.roots += 1;
                    all.push(n);
                }
            }
            if p.roots == 0 {
                p.why = format!("No library folder is at {from} or inside it, so there's nothing to change.");
                return Ok(p.clone());
            }
            if Path::new(from).starts_with(to) || Path::new(to).starts_with(from) {
                p.why = "The old and new places can't be inside each other.".into();
                return Ok(p.clone());
            }
            if env.metadata.available(c) {
                env.metadata
                    .for_each_item(c, &mut |item| {
                        if item.missing {
                            return true;
                        }
                        let moved = match item_file(&item.path, &item.kind) {
                            Some(f) => remapped(&f.to_string_lossy(), from, to),
                            None => remapped(item.path.split("#track=").next().unwrap_or(""), from, to),
                        };
                        if let Some(m) = moved {
                            all.push(m);
                        }
                        all.len() < COLLECT_MAX
                    })
                    .map_err(FixError::Said)?;
            }
            // A spread through the list, not just the first folder.
            let step = if all.len() > SAMPLE { all.len() / SAMPLE } else { 1 };
            for path in all.iter().step_by(step) {
                p.checked += 1;
                if fs::metadata(path).is_ok() {
                    p.found += 1;
                    if p.sample.len() < 8 {
                        p.sample.push(path.clone());
                    }
                } else if p.not_found.len() < 8 {
                    p.not_found.push(path.clone());
                }
            }
            p.rows = count_rows(c, from)?;
            if p.checked > 0 && p.found * 100 < p.checked * MIN_SHARE {
                p.why = format!(
                    "Only {} of {} files were found in the new place. It doesn't look like the same files, so nothing would be changed.",
                    p.found, p.checked
                );
                return Ok(p.clone());
            }
            p.can_apply = true;
            Ok(p.clone())
        })
        .map_err(|e| match e {
            OpenError::NoDatabase => FixError::said("the database can't be opened: there is none in this data folder"),
            OpenError::Failed(why) => FixError::said(format!("the database can't be opened: {why}")),
        })?;
    env.close_db();
    planned
}

fn rewrite(tx: &Transaction, from: &str, to: &str) -> Result<(), FixError> {
    let like = like_escape(from.trim_end_matches(['/', '\\']));
    for (t, cols, pk) in remap_columns(tx)? {
        let qt = quote(&t);
        // A table made WITHOUT ROWID is told by its key instead.
        let ids: Vec<String> = if tx.prepare(&format!("SELECT rowid FROM {qt} LIMIT 0")).is_ok() {
            vec!["rowid".into()]
        } else {
            pk.clone()
        };
        if ids.is_empty() {
            continue;
        }
        let id_list = ids
            .iter()
            .map(|i| if i == "rowid" { "rowid".to_string() } else { quote(i) })
            .collect::<Vec<_>>()
            .join(", ");
        let where_ids = ids
            .iter()
            .enumerate()
            .map(|(n, i)| format!("{} = ?{}", if i == "rowid" { "rowid".to_string() } else { quote(i) }, n + 2))
            .collect::<Vec<_>>()
            .join(" AND ");
        for col in cols {
            let qc = quote(&col);
            let todo: Vec<(Vec<Value>, String)> = {
                let mut stmt =
                    tx.prepare(&format!("SELECT {id_list}, {qc} FROM {qt} WHERE {qc} LIKE ?1 ESCAPE '\\'"))?;
                let n = ids.len();
                let rows = stmt.query_map([&like], |r| {
                    let id: Vec<Value> = (0..n).map(|i| r.get::<_, Value>(i)).collect::<Result<_, _>>()?;
                    Ok((id, r.get::<_, String>(n)?))
                })?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            let mut update = tx.prepare(&format!("UPDATE {qt} SET {qc} = ?1 WHERE {where_ids}"))?;
            for (id, value) in todo {
                let Some(new) = remapped(&value, from, to) else { continue };
                let mut params: Vec<Value> = vec![Value::Text(new)];
                params.extend(id);
                if let Err(e) = update.execute(rusqlite::params_from_iter(params.iter())) {
                    if e.to_string().contains("UNIQUE") {
                        return Err(FixError::said(
                            "the new place is already in this library, because it has been added and scanned. Remove that folder from the library first, so what you know about these titles can move to it",
                        ));
                    }
                    return Err(e.into());
                }
            }
        }
    }
    Ok(())
}

/// Moves a folder: every path under the old place, in every table, in one transaction, so it either all happens or
/// none of it does. Only values that start with the path are touched. A safety copy comes first.
pub fn apply_remap(env: &DoctorEnv, from: &str, to: &str) -> Result<RemapPlan, FixError> {
    let mut p = plan_remap(env, from, to)?;
    if !p.can_apply {
        return Ok(p);
    }
    env.close_db();
    let mut ctx = FixContext::new("");
    ctx.ensure_copy(env)
        .map_err(|e| FixError::said(format!("no safety copy could be made, so nothing was changed: {e}")))?;
    p.copy = ctx.copy_dir().map(|d| d.display().to_string()).unwrap_or_default();
    let mut c = super::data::open_write(env)?;
    let tx = c.transaction()?;
    rewrite(&tx, &p.from, &p.to)?;
    tx.commit()?;
    p.applied = true;
    Ok(p)
}
