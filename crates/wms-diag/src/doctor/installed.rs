// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The installed modules as the module host keeps them: a row each in the database, and each version's files in
//! `modules/<id>/<version>` with the list of digests its publisher signed. Read here without a running server.

use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};
use witty_hostkit::package::{DIGESTS, SIGNATURE, signed_by};
use witty_manifest::Manifest;
use wms_db::rusqlite::{Connection, params};

use super::DoctorEnv;

/// One installed module.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Module {
    /// Its id.
    pub id: String,
    /// The version in use.
    pub version: String,
    /// An administrator turned it on.
    pub enabled: bool,
    /// The key the version in use is signed with.
    pub signed_by: String,
    /// The version before, kept to go back to.
    pub previous: Option<String>,
    /// A newer version that waits for an administrator to agree to what it asks for.
    pub pending: Option<String>,
    /// An administrator accepted that the version in use is made for another server.
    pub any_server: bool,
    /// Versions the server stopped using, and why.
    pub failed: Vec<(String, String)>,
}

impl Module {
    /// The versions whose files belong here.
    pub fn versions(&self) -> impl Iterator<Item = &str> {
        [Some(&self.version), self.previous.as_ref(), self.pending.as_ref()].into_iter().flatten().map(String::as_str)
    }
}

/// What can be wrong with an installed version, and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Wrong {
    /// Its folder, its manifest or one of its files has gone.
    Missing(String),
    /// Its files aren't what its publisher signed.
    Signature(String),
    /// It isn't for this server.
    Version(String),
}

/// Whether a name from the database is one folder's name, and can't lead anywhere else.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name.len() <= 100
        && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+".contains(c))
}

fn has_table(c: &Connection, name: &str) -> wms_db::rusqlite::Result<bool> {
    c.query_row("SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = ?1)", [name], |r| r.get(0))
}

fn has_column(c: &Connection, name: &str) -> wms_db::rusqlite::Result<bool> {
    c.query_row("SELECT EXISTS (SELECT 1 FROM pragma_table_info('modules') WHERE name = ?1)", [name], |r| r.get(0))
}

fn read_from(c: &Connection) -> wms_db::rusqlite::Result<Vec<Module>> {
    if !has_table(c, "modules")? {
        return Ok(vec![]); // no server has kept modules here yet
    }
    let or_null =
        |name: &'static str| Ok::<_, wms_db::rusqlite::Error>(if has_column(c, name)? { name } else { "NULL" });
    let (previous, pending) = (or_null("previous")?, or_null("pending")?);
    let any_server = if has_column(c, "accepted")? {
        "CASE WHEN json_valid(accepted) THEN EXISTS (SELECT 1 FROM json_each(accepted) WHERE value = 'server') ELSE 0 END"
    } else {
        "0"
    };
    // Removed, with its data kept: it has no files.
    let there = if has_column(c, "removed")? { "removed = 0" } else { "1" };
    let sql = format!(
        "SELECT id, version, enabled, signed_by, {previous}, {pending}, {any_server} FROM modules WHERE {there} ORDER BY id"
    );
    let row = |r: &wms_db::rusqlite::Row<'_>| {
        Ok(Module {
            id: r.get(0)?,
            version: r.get(1)?,
            enabled: r.get(2)?,
            signed_by: r.get(3)?,
            previous: r.get(4)?,
            pending: r.get(5)?,
            any_server: r.get(6)?,
            failed: vec![],
        })
    };
    let mut all: Vec<Module> = c.prepare(&sql)?.query_map([], row)?.collect::<Result<_, _>>()?;
    if has_table(c, "module_failed")? {
        let mut q = c.prepare("SELECT version, why FROM module_failed WHERE module = ?1 ORDER BY version")?;
        for m in &mut all {
            m.failed = q.query_map([&m.id], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        }
    }
    Ok(all)
}

/// Every installed module. Empty when there is no database to read, which the database check says; an error when there
/// is one and its list of modules can't be read.
pub(super) fn read(env: &DoctorEnv) -> Result<Vec<Module>, String> {
    let Ok(all) = env.with_read(read_from) else { return Ok(vec![]) };
    let all = all.map_err(|e| e.to_string())?;
    match all.iter().find(|m| !plain(&m.id) || !m.versions().all(plain)) {
        Some(m) => Err(format!("it names a module or version that can't be one ({:?} {:?})", m.id, m.version)),
        None => Ok(all),
    }
}

fn hash_of(file: &Path) -> std::io::Result<String> {
    let (mut f, mut hash, mut piece) = (fs::File::open(file)?, Sha256::new(), vec![0; 64 << 10]);
    loop {
        match f.read(&mut piece)? {
            0 => break,
            n => hash.update(&piece[..n]),
        }
    }
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Every file below a folder, by its name with forward slashes. A link counts as a file, and isn't followed.
fn files_below(root: &Path) -> std::io::Result<Vec<(String, PathBuf)>> {
    let mut out = vec![];
    let mut left = vec![(String::new(), root.to_path_buf())];
    while let Some((under, dir)) = left.pop() {
        for e in fs::read_dir(dir)? {
            let e = e?;
            let name = format!("{under}{}", e.file_name().to_string_lossy());
            if e.file_type()?.is_dir() {
                left.push((format!("{name}/"), e.path()));
            } else {
                out.push((name, e.path()));
            }
        }
    }
    Ok(out)
}

/// The manifest of an installed version.
pub(super) fn manifest(folder: &Path) -> Result<Manifest, Wrong> {
    let text = fs::read_to_string(folder.join(witty_manifest::FILE))
        .map_err(|e| Wrong::Missing(format!("its manifest can't be read: {e}")))?;
    witty_manifest::parse(&text).map_err(|e| {
        // The first line says what is wrong. The rest is for whoever writes the module.
        let why: Vec<String> = e.iter().filter_map(|e| e.to_string().lines().next().map(str::to_owned)).collect();
        Wrong::Missing(format!("its manifest can't be used: {}", why.join("; ")))
    })
}

/// Looks at one installed version: every file against the list its publisher signed, and whether this server is one it
/// is for. `key` is who has to have signed it, when that is known. `None` when nothing is wrong.
pub(super) fn wrong_with(folder: &Path, key: Option<&str>, server: &str) -> Option<Wrong> {
    check(folder, key, server).err()
}

fn check(folder: &Path, key: Option<&str>, server: &str) -> Result<(), Wrong> {
    if !folder.is_dir() {
        return Err(Wrong::Missing("its folder has gone".into()));
    }
    let part = |name: &str| {
        fs::read(folder.join(name)).map_err(|e| Wrong::Missing(format!("its signed list of files can't be read: {e}")))
    };
    let (list, line) = (part(DIGESTS)?, part(SIGNATURE)?);
    signed_by(&list, &line, key).map_err(Wrong::Signature)?;
    let list = String::from_utf8_lossy(&list);
    let mut signed: BTreeMap<&str, &str> =
        list.lines().filter_map(|l| l.split_once("  ")).map(|(digest, name)| (name, digest)).collect();
    let unreadable = |e: std::io::Error| Wrong::Missing(format!("its files can't be read: {e}"));
    for (name, path) in files_below(folder).map_err(unreadable)? {
        if name == DIGESTS || name == SIGNATURE {
            continue;
        }
        let Some(want) = signed.remove(name.as_str()) else {
            return Err(Wrong::Signature(format!("{name} isn't one of its files")));
        };
        if fs::symlink_metadata(&path).map_err(unreadable)?.is_symlink() {
            return Err(Wrong::Signature(format!("{name} was replaced with a link")));
        }
        if hash_of(&path).map_err(unreadable)? != want {
            return Err(Wrong::Signature(format!("{name} was changed")));
        }
    }
    if let Some((name, _)) = signed.first_key_value() {
        return Err(Wrong::Missing(format!("{name} has gone")));
    }
    let m = manifest(folder)?;
    // A server that is named by its date is one of its release line.
    if witty_manifest::release::fits(&m.server, server, Some(wms_update::version::LINE)) != Some(true) {
        return Err(Wrong::Version(format!("It runs on servers {}, and this one is {server}", m.server)));
    }
    Ok(())
}

/// Takes a version out of use in the database, with no server running. The one in use makes way for the one before it
/// when that one is whole and can use the module's data as it is now; the module is off either way, as what it may do
/// is an administrator's to agree to again. Answers with the version that took its place.
pub(super) fn forget(
    c: &mut Connection,
    env: &DoctorEnv,
    m: &Module,
    version: &str,
) -> Result<Option<String>, super::FixError> {
    let tx = c.transaction()?;
    if m.version != version {
        for column in ["previous", "pending"] {
            if has_column(&tx, column)? {
                tx.execute(
                    &format!("UPDATE modules SET {column} = NULL WHERE id = ?1 AND {column} = ?2"),
                    [&m.id, version],
                )?;
            }
        }
        tx.commit()?;
        return Ok(None);
    }
    let back = match &m.previous {
        Some(p) if usable(&tx, env, m, p)? => Some(p.clone()),
        _ => None,
    };
    if let Some(p) = &back {
        tx.execute(
            "UPDATE modules SET version = ?2, previous = NULL, enabled = 0, grants = '[]' WHERE id = ?1",
            params![m.id, p],
        )?;
    } else {
        tx.execute("UPDATE modules SET enabled = 0 WHERE id = ?1", [&m.id])?;
    }
    tx.commit()?;
    Ok(back)
}

fn usable(c: &Connection, env: &DoctorEnv, m: &Module, version: &str) -> wms_db::rusqlite::Result<bool> {
    let folder = env.modules_dir().join(&m.id).join(version);
    if wrong_with(&folder, Some(&m.signed_by), &env.version).is_some() {
        return Ok(false);
    }
    let Ok(manifest) = manifest(&folder) else { return Ok(false) };
    if !has_table(c, "module_data_format")? {
        return Ok(true);
    }
    // The shape its data has now, and whether a move to another one stopped halfway.
    let mut q = c.prepare("SELECT format, moving FROM module_data_format WHERE module = ?1")?;
    let shape: Option<(u32, bool)> = q.query_map([&m.id], |r| Ok((r.get(0)?, r.get(1)?)))?.next().transpose()?;
    let reads = manifest.data.as_ref().and_then(|d| d.format).unwrap_or(1);
    Ok(shape.is_none_or(|(format, moving)| !moving && format <= reads))
}
