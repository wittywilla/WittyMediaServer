// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Checking an archive from end to end, changing nothing outside its own work folder.

use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use serde::Serialize;
use sha2::{Digest, Sha256};
use wms_db::rusqlite::Connection;
use zip::ZipArchive;

use crate::{
    DB_ENTRY, Error, FORMAT_VERSION, Folders, Hooks, MANIFEST_NAME, PAYLOAD_NAME, README_NAME,
    create::hex,
    crypt,
    parts::{self, Manifest, source_for},
    refused, refused_whole, stage_db,
    stage_db::Said,
    text,
    zipsafe::{self, EntryLimits, Limits, printable},
};

const MAX_MANIFEST: u64 = 512 << 20;
const MAX_DATABASE: u64 = 64 << 30;
const MAX_FILE: u64 = EntryLimits::BACKUP.max_file;
const MAX_TOTAL: u64 = EntryLimits::BACKUP.max_total;
const DIRECTORY: Limits =
    Limits { max_entries: 2_000_000, max_directory: 512 << 20, max_name: 1100, max_folders: 8_000_000 };

/// One part of what's inside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PartContent {
    /// The part.
    pub id: String,
    /// Its name for people.
    pub label: String,
    /// What it holds.
    pub desc: String,
    /// Files in it.
    pub files: u64,
    /// Their size.
    pub bytes: u64,
    /// Database rows in it.
    pub rows: u64,
    /// Parts it makes no sense without.
    pub needs: Vec<String>,
    /// Whether it has files.
    pub has_files: bool,
}

/// Who'd be able to sign in afterwards.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountInfo {
    /// The account's name.
    pub name: String,
    /// Whether it is an administrator.
    pub admin: bool,
    /// Its kind: admin, adult, kids or guest.
    pub kind: String,
}

/// Which folders on this machine the server would be pointed at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LibraryInfo {
    /// The library's name.
    pub name: String,
    /// What it holds.
    pub kind: String,
    /// Its folders.
    pub folders: Vec<String>,
}

/// What a check of an archive found: all a person needs to decide, and what's needed to carry on. Nothing has been
/// touched when it's made. Dropping it removes what checking left behind.
#[derive(Debug)]
pub struct Inspection {
    /// The archive's file name.
    pub name: String,
    /// Its size.
    pub size: u64,
    /// The version that made it.
    pub server_version: String,
    /// When, in seconds since 1970.
    pub created: i64,
    /// Protected with a password.
    pub protected: bool,
    /// Made by an earlier step of the database, which is brought up to date.
    pub older: bool,
    /// What's inside.
    pub parts: Vec<PartContent>,
    /// Who could sign in afterwards.
    pub accounts: Vec<AccountInfo>,
    /// The libraries and the folders they point at.
    pub libraries: Vec<LibraryInfo>,
    /// Places on the network this backup would make the server contact.
    pub addresses: Vec<String>,
    /// What won't be taken from it, and why.
    pub dropped: Vec<String>,
    /// Metadata files changed since it was made.
    pub hand_edited: Vec<String>,
    /// Problems in those files.
    pub problems: Vec<String>,
    /// Things to know.
    pub notes: Vec<String>,
    /// Disk space needed to unpack it.
    pub needed: u64,
    pub(crate) man: Manifest,
    pub(crate) zip_path: PathBuf,
    pub(crate) work: tempfile::TempDir,
}

fn open_checked(path: &Path) -> Result<ZipArchive<fs::File>, Error> {
    let mut file = fs::File::open(path)?;
    let damaged = |_| crate::refused_whole("it isn't a ZIP file, or it's damaged");
    zipsafe::check(&mut file, DIRECTORY).map_err(|e| match e {
        zipsafe::Refusal::Damaged => refused_whole("it isn't a ZIP file, or it's damaged"),
        other => other.into(),
    })?;
    let mut archive = ZipArchive::new(file).map_err(damaged)?;
    zipsafe::check_names(
        (0..archive.len())
            .filter_map(|i| archive.by_index_raw(i).ok().map(|f| f.name_raw().to_vec()))
            .collect::<Vec<_>>()
            .iter()
            .map(Vec::as_slice),
        DIRECTORY,
    )?;
    zipsafe::check_entries(&mut archive, EntryLimits::BACKUP)?;
    Ok(archive)
}

fn read_manifest(archive: &mut ZipArchive<fs::File>) -> Result<Manifest, Error> {
    let file = archive
        .by_name(MANIFEST_NAME)
        .map_err(|_| refused_whole("it has no manifest, so it isn't a WittyMediaServer backup"))?;
    if file.size() > MAX_MANIFEST {
        return Err(refused(MANIFEST_NAME, "it's far too large"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_MANIFEST + 1).read_to_end(&mut bytes).map_err(|_| refused(MANIFEST_NAME, "it can't be read"))?;
    let value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| refused(MANIFEST_NAME, "it isn't readable, so this isn't a backup or it's damaged"))?;
    if value.get("app").and_then(|v| v.as_str()) != Some("WittyMediaServer") {
        return Err(refused(MANIFEST_NAME, "this isn't a WittyMediaServer backup"));
    }
    match value.get("format").and_then(serde_json::Value::as_u64) {
        None | Some(0) => return Err(refused(MANIFEST_NAME, "it doesn't say what format it's in")),
        Some(n) if n > u64::from(FORMAT_VERSION) => {
            let by = value.get("serverVersion").and_then(|v| v.as_str()).unwrap_or("");
            return Err(refused_whole(format!(
                "it was made by a newer version ({}). Update this server first",
                text::line(by, 80)
            )));
        }
        _ => {}
    }
    if !value.get("schema").is_some_and(serde_json::Value::is_i64) {
        return Err(refused_whole(
            "it was made by a WittyMediaServer before 0.10, which this version can't restore. Restore it on the \
             version that made it, and move to this one from there",
        ));
    }
    serde_json::from_value(value)
        .map_err(|_| refused(MANIFEST_NAME, "it isn't readable, so this isn't a backup or it's damaged"))
}

/// Checks an archive from end to end. It verifies, and touches nothing outside its own work folder. A bad archive
/// returns [`Error::Refused`], a wrong password [`Error::WrongPassword`]. A protected archive with no password is
/// [`Error::PasswordNeeded`].
pub fn inspect(archive: &Path, password: Option<&str>, f: &Folders, hooks: &Hooks) -> Result<Inspection, Error> {
    let meta = fs::symlink_metadata(archive)?;
    if !meta.is_file() {
        return Err(refused_whole("it isn't an ordinary file"));
    }
    fs::create_dir_all(f.dir())?;
    let work = tempfile::Builder::new().prefix(".restore-check-").tempdir_in(f.dir())?;
    let mut outer = open_checked(archive)?;
    let mut man = read_manifest(&mut outer)?;
    let mut zip_path = archive.to_owned();
    let mut protected = false;
    if let Some(header) = man.crypt.clone() {
        header.check()?;
        let file_count = outer.len();
        if file_count > 3 {
            return Err(refused_whole("a protected backup holds only its sealed payload, and this has more"));
        }
        let password = password.filter(|p| !p.is_empty()).ok_or(Error::PasswordNeeded)?;
        let mut payload = outer.by_name(PAYLOAD_NAME).map_err(|_| refused(PAYLOAD_NAME, "it's missing"))?;
        let total = payload.size();
        hooks.step("Opening with the password", 0, total, "");
        let inner_path = work.path().join("inner.zip");
        let mut out = fs::OpenOptions::new().create_new(true).write(true).open(&inner_path)?;
        let mut done = 0;
        crypt::open_payload(&mut out, &mut payload, &header, password, MAX_TOTAL, |n| {
            done += n;
            hooks.check()?;
            hooks.step("Opening with the password", done, total, "");
            Ok(())
        })?;
        out.flush()?;
        drop(out);
        drop(payload);
        let mut inner = open_checked(&inner_path).map_err(|e| match e {
            Error::Refused { .. } => refused(PAYLOAD_NAME, "what's inside isn't a ZIP file"),
            other => other,
        })?;
        man = read_manifest(&mut inner).map_err(|_| refused(PAYLOAD_NAME, "what's inside has no manifest"))?;
        if man.crypt.is_some() {
            return Err(refused(PAYLOAD_NAME, "a backup inside a backup isn't something this server makes"));
        }
        zip_path = inner_path;
        protected = true;
    }
    // A plain archive can say what it likes about itself. Nothing checks this, so nothing is believed.
    man.protected = protected;
    let current = stage_db::current_schema()?;
    if man.schema > current {
        return Err(refused_whole(format!(
            "its database is from a newer version ({}). Update this server first",
            text::line(&man.server_version, 80)
        )));
    }
    if man.schema < 1 {
        return Err(refused_whole("it was made before this version's database existed, so it can't be restored here"));
    }
    let mut inspection = Inspection {
        name: archive.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        size: meta.len(),
        server_version: text::line(&man.server_version, 80),
        created: man.created,
        protected,
        older: man.schema != current,
        parts: vec![],
        accounts: vec![],
        libraries: vec![],
        addresses: vec![],
        dropped: vec![],
        hand_edited: vec![],
        problems: vec![],
        notes: vec![],
        needed: 0,
        man,
        zip_path,
        work,
    };
    verify_contents(&mut inspection, hooks)?;
    inspect_database(&mut inspection, f)?;
    inspection.hand_edited.sort();
    Ok(inspection)
}

/// Reads every file, once: its hash, its real size and whether it's what its folder says it should be.
fn verify_contents(inn: &mut Inspection, hooks: &Hooks) -> Result<(), Error> {
    let mut archive = open_checked(&inn.zip_path)?;
    let man = inn.man.clone();
    let mut known: HashMap<&str, &parts::FileEntry> = HashMap::new();
    for e in &man.files {
        parts::check_name(&e.path)?;
        known.insert(&e.path, e);
    }
    let total: u64 = (0..archive.len()).filter_map(|i| archive.by_index_raw(i).ok().map(|f| f.size())).sum();
    let mut done = 0u64;
    let mut summary: HashMap<&'static str, (u64, u64)> = HashMap::new();
    let mut found: std::collections::HashSet<String> = Default::default();
    let mut buf = vec![0; 256 << 10];
    let mut special: Vec<(usize, String)> = Vec::new();
    for i in 0..archive.len() {
        hooks.check()?;
        let mut file = archive.by_index(i)?;
        let name = String::from_utf8_lossy(file.name_raw()).into_owned();
        if name.ends_with('/') || name == MANIFEST_NAME || name == README_NAME {
            continue;
        }
        let entry = known.get(name.as_str());
        let source = source_for(&name);
        let hand = source.as_ref().is_some_and(|(s, _)| s.part == parts::META_FILES);
        if name == DB_ENTRY {
        } else if let Some((s, rel)) = &source {
            if s.skips(rel) {
                return Err(refused(&name, "it isn't something a backup holds"));
            }
            if entry.is_none() && !hand {
                return Err(refused(&name, "the manifest doesn't list it, so someone has added it"));
            }
        } else {
            return Err(refused(&name, "it isn't something a backup holds"));
        }
        let limit = file.size();
        if let Some(e) = entry.filter(|_| !hand && name != DB_ENTRY)
            && e.size != limit
        {
            return Err(refused(&name, "it's a different size from what the manifest says"));
        }
        if limit > if name == DB_ENTRY { MAX_DATABASE } else { MAX_FILE } {
            return Err(refused(&name, "it's larger than a backup holds"));
        }
        let mut hash = Sha256::new();
        let mut head = vec![0; 16];
        let head_n = read_up_to(&mut file, &mut head).map_err(|_| refused(&name, "it's damaged"))?;
        head.truncate(head_n);
        hash.update(&head);
        let mut got = head_n as u64;
        // The directory's size is a claim. The reader stops one byte past it, to catch more coming out than was
        // promised.
        let mut limited = (&mut file).take(limit + 1 - head_n as u64);
        loop {
            let n = limited.read(&mut buf).map_err(|_| refused(&name, "it's damaged"))?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            got += n as u64;
            done += n as u64;
            hooks.check()?;
            if got > limit {
                break;
            }
        }
        if got != limit {
            return Err(refused(&name, "it isn't the size the archive says"));
        }
        hooks.step("Checking every file", done, total, &name);
        let sum = hex(&hash.finalize());
        if let Some(e) = entry
            && sum != e.sha256
            && !hand
        {
            return Err(refused(&name, "it's been changed or damaged since the backup was made"));
        }
        if hand && entry.is_none_or(|e| e.sha256 != sum) {
            let rel = name.strip_prefix(source.as_ref().map_or("", |(s, _)| s.prefix)).unwrap_or(&name);
            inn.hand_edited.push(rel.to_owned());
        }
        found.insert(name.clone());
        if let Some((s, rel)) = &source {
            s.check(rel, &head).map_err(|why| refused(&name, why))?;
            let e = summary.entry(s.part).or_default();
            e.0 += 1;
            e.1 += got;
            special.push((i, name.clone()));
        }
        inn.needed += got;
    }
    for e in &man.files {
        if !found.contains(&e.path) {
            if let Some((s, _)) = source_for(&e.path)
                && s.part == parts::META_FILES
            {
                inn.hand_edited.push(format!("{} (removed)", e.path.strip_prefix(s.prefix).unwrap_or(&e.path)));
                continue;
            }
            return Err(refused(&e.path, "the manifest lists it, and it isn't there"));
        }
    }
    check_special_files(inn, &mut archive, &special)?;
    for p in &man.parts {
        if parts::part_by_id(&p.id).is_none() {
            return Err(refused(MANIFEST_NAME, "it names a part of a backup that doesn't exist"));
        }
    }
    for def in parts::parts() {
        let listed = man.parts.iter().any(|m| m.id == def.id);
        let files = summary.get(def.id).copied();
        if files.is_some() || (listed && def.has_tables) {
            let (n, bytes) = files.unwrap_or_default();
            inn.parts.push(PartContent {
                id: def.id.into(),
                label: def.label.into(),
                desc: def.desc.into(),
                files: n,
                bytes,
                rows: 0,
                needs: def.needs.iter().map(|s| (*s).into()).collect(),
                has_files: files.is_some(),
            });
        }
    }
    Ok(())
}

fn read_up_to(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

fn read_small(archive: &mut ZipArchive<fs::File>, i: usize, limit: u64) -> Result<Vec<u8>, &'static str> {
    let file = archive.by_index(i).map_err(|_| "it can't be read")?;
    if file.size() > limit {
        return Err("it's too large");
    }
    let mut out = Vec::new();
    file.take(limit + 1).read_to_end(&mut out).map_err(|_| "it's damaged")?;
    if out.len() as u64 > limit { Err("it's too large") } else { Ok(out) }
}

/// Looks inside what can be looked inside, in a form that's safe to use: themes as ZIP files, metadata files as JSON,
/// and module settings by what they say.
fn check_special_files(
    inn: &mut Inspection,
    archive: &mut ZipArchive<fs::File>,
    files: &[(usize, String)],
) -> Result<(), Error> {
    for (i, name) in files {
        if let Some(rel) = name.strip_prefix("metadata/") {
            if rel.to_lowercase().ends_with(".json") {
                match read_small(archive, *i, 8 << 20) {
                    Err(why) => inn.problems.push(format!("{rel}: {why}")),
                    Ok(b) => {
                        if let Err(e) = serde_json::from_slice::<serde_json::Value>(&b) {
                            inn.problems.push(format!("{rel}:{}: {}", e.line(), printable(&e.to_string())));
                        }
                    }
                }
            }
        } else if name.starts_with("themes/") {
            let b = read_small(archive, *i, 64 << 20).map_err(|why| refused(name, why))?;
            let mut theme = ZipArchive::new(std::io::Cursor::new(b))
                .map_err(|_| refused(name, "this theme isn't valid: it isn't a ZIP file"))?;
            zipsafe::check_entries(
                &mut theme,
                EntryLimits { max_entries: 10_000, max_file: 64 << 20, max_total: 256 << 20, ..EntryLimits::BACKUP },
            )
            .map_err(|e| refused(name, &format!("this theme isn't valid: {e}")))?;
        } else if name.starts_with("lyrics-corrections/")
            || name == "modules/state.json"
            || name == "modules/library-names.json"
        {
            let b = read_small(archive, *i, 8 << 20).map_err(|why| refused(name, why))?;
            if serde_json::from_slice::<serde_json::Value>(&b).is_err() {
                return Err(refused(name, "it isn't valid JSON"));
            }
        }
    }
    Ok(())
}

/// Builds the clean database in the work folder, and describes it.
fn inspect_database(inn: &mut Inspection, f: &Folders) -> Result<(), Error> {
    if !inn.man.files.iter().any(|e| e.path == DB_ENTRY)
        && !inn.man.parts.iter().any(|p| parts::part_by_id(&p.id).is_some_and(|p| p.has_tables))
    {
        return Ok(());
    }
    let mut archive = open_checked(&inn.zip_path)?;
    let Ok(mut entry) = archive.by_name(DB_ENTRY) else {
        return Ok(());
    };
    let size = entry.size();
    // It comes out twice over: as it is, and rebuilt, before anyone has agreed to anything.
    let raw = inn.work.path().join("archive.db");
    let mut out = fs::OpenOptions::new().create_new(true).write(true).open(&raw)?;
    let n = std::io::copy(&mut (&mut entry).take(MAX_DATABASE + 1), &mut out)
        .map_err(|_| refused(DB_ENTRY, "it's damaged"))?;
    drop(out);
    if n > MAX_DATABASE || n != size {
        return Err(refused(DB_ENTRY, "it isn't the size the archive says"));
    }
    if !parts::read_head(&raw).starts_with(b"SQLite format 3\0") {
        return Err(refused(DB_ENTRY, "it isn't a database"));
    }
    drop(entry);
    let clean_dir = inn.work.path().join("clean");
    let step = stage_db::copy_into_clean(&raw, &clean_dir, inn.man.schema)?;
    inn.man.schema = step;
    let _ = fs::remove_file(&raw);
    let c = Connection::open(clean_dir.join(wms_db::FILE))?;
    let mut said = Said::default();
    stage_db::sanitize_rows(&c, inn.man.protected, f, &mut said)?;
    stage_db::remove_orphans(&c)?;
    inn.dropped.extend(said.dropped);
    inn.notes.extend(said.notes);
    describe_database(&c, inn)?;
    drop(c);
    Ok(())
}

fn describe_database(c: &Connection, inn: &mut Inspection) -> Result<(), Error> {
    let mut q = c.prepare("SELECT name, role FROM accounts ORDER BY role = 'admin' DESC, name")?;
    inn.accounts = q
        .query_map([], |r| {
            let kind: String = r.get(1)?;
            Ok(AccountInfo { name: r.get(0)?, admin: kind == "admin", kind })
        })?
        .collect::<Result<_, _>>()?;
    let libs: Vec<(i64, String, String)> = {
        let mut q = c.prepare("SELECT id, name, kind FROM libraries ORDER BY name")?;
        q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?
    };
    for (id, name, kind) in libs {
        let mut q = c.prepare("SELECT path FROM library_folders WHERE library_id = ?1 ORDER BY position")?;
        let folders = q.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        inn.libraries.push(LibraryInfo { name, kind, folders });
    }
    let mut counts: HashMap<&str, u64> = HashMap::new();
    for (table, part) in parts::TABLE_PARTS {
        let n: i64 = c.query_row(&format!("SELECT count(*) FROM \"{table}\""), [], |r| r.get(0)).unwrap_or(0);
        *counts.entry(part).or_default() += n as u64;
    }
    for p in &mut inn.parts {
        p.rows = counts.get(p.id.as_str()).copied().unwrap_or(0);
    }
    inn.notes.push(
        "Every sign-in ends, on every device. Everyone signs in again with the name and password in the backup.".into(),
    );
    inn.notes.push("Modules, game cores and BIOS files aren't in a backup. Modules install again from the Modules page, and game PCs need pairing again.".into());
    if inn.man.protected {
        inn.notes.push("API keys, two-factor sign-in and share links come back as they were.".into());
    } else {
        inn.notes.push("This backup has no password, so it holds no API keys or two-factor secrets, and share links stop working. Add the keys again in Settings, and set two-factor up again.".into());
    }
    Ok(())
}
