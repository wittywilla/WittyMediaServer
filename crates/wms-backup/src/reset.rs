// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Putting a server back the way it was first installed, or back to a copy kept by an earlier reset. A running server has
//! its files open, so asking and doing are apart: a request is written, and the next start carries it out, before
//! anything opens the database.
//!
//! Only what is inside the server's own folders is touched, never a library's files.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use crate::{
    Error,
    create::{now, stamp},
    restore::write_private,
};

const REQUEST: &str = "reset-request.json";
const RESULT: &str = "reset-result.json";
const COPY_PREFIX: &str = "before-reset-";

/// What a request does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    /// Everything moves into a copy inside the data folder.
    #[serde(rename = "keep-copy")]
    KeepCopy,
    /// Everything goes for good, earlier copies too.
    #[serde(rename = "delete")]
    Delete,
    /// A copy comes back; what's there now becomes a new copy.
    #[serde(rename = "restore")]
    Restore,
}

/// The places a server keeps its own things.
#[derive(Debug, Clone, Default)]
pub struct Folders {
    /// The data folder.
    pub data: PathBuf,
    /// Cache, transcode and artwork folders, which may be set elsewhere.
    pub others: Vec<PathBuf>,
    /// The program itself.
    pub program: Option<PathBuf>,
    /// The config file, which stays.
    pub config: Option<PathBuf>,
}

/// What the next start is to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// What to do.
    pub mode: Mode,
    /// The copy to make, or for a restore the one to bring back.
    #[serde(default)]
    pub copy: String,
    /// For a restore: the copy to make of what's there now.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub save: String,
    /// Folders set elsewhere to clear.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outside: Vec<PathBuf>,
    /// When it was asked for, in seconds since 1970.
    pub at: i64,
}

impl Request {
    /// A request to reset, keeping a copy or not. `outside` is what [`check`] returned.
    pub fn new(mode: Mode, outside: Vec<PathBuf>) -> Request {
        Request { mode, copy: String::new(), save: String::new(), outside, at: now() }
    }
}

/// How the last one went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResetResult {
    /// Whether it worked.
    pub ok: bool,
    /// What was done.
    pub mode: Mode,
    /// The copy.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub copy: String,
    /// Why it didn't work.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// Things to know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// When.
    pub at: i64,
}

/// One kept by an earlier reset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Copy {
    /// Its folder's name.
    pub name: String,
    /// When it was made, in seconds since 1970.
    pub at: i64,
    /// What it holds.
    pub bytes: u64,
}

/// Stay where they are through a reset that keeps a copy. A backup made before a reset is what someone restores from
/// after it, and a waiting restore isn't part of what's being set aside.
const KEPT_THROUGH: [&str; 1] = ["backups"];
/// May be open while a reset happens, by whatever started the server and keeps its output: the tray app, for one. They
/// move if they can, and stay behind if not.
const HELD_OPEN: [&str; 2] = ["logs", "server.log"];
/// Belong to the server that's starting, which holds the lock while the reset happens, and to the open tray app: they
/// never move.
const RUNNING: [&str; 5] = ["server.lock", "tray.lock", "instance.lock", "instance.pid", "instance.json"];

fn copy_name(name: &str) -> bool {
    name.strip_prefix(COPY_PREFIX).is_some_and(|rest| {
        rest.len() == 15
            && rest.as_bytes()[8] == b'-'
            && rest.bytes().enumerate().all(|(i, b)| i == 8 || b.is_ascii_digit())
    })
}

/// Where a path really is: what's above it decides, if it isn't there yet.
fn real(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let mut rest = PathBuf::new();
    let mut p = abs.clone();
    loop {
        if let Ok(r) = fs::canonicalize(&p) {
            return r.join(rest);
        }
        let Some(up) = p.parent().map(Path::to_owned) else { return abs };
        rest = Path::new(p.file_name().unwrap_or_default()).join(&rest);
        p = up;
    }
}

fn within(parent: &Path, path: &Path) -> bool {
    path.starts_with(parent)
}

/// Says whether this install can be reset as it's set up, and which folders set elsewhere can go with it. Anyone's media
/// inside the data folder, or the program itself, stops it: those aren't the server's to move.
pub fn check(f: &Folders, libraries: &[PathBuf]) -> Result<Vec<PathBuf>, Error> {
    let data = real(&f.data);
    let program = f.program.as_deref().map(real);
    let config = f.config.as_deref().map(real);
    if program.as_deref().is_some_and(|p| within(&data, p)) {
        return Err(Error::Failed(
            "The program is inside the data folder, so the data folder can't be cleared. Set a data folder of its own."
                .into(),
        ));
    }
    if let (Some(c), Some(orig)) = (&config, &f.config)
        && within(&data, c)
    {
        return Err(Error::Failed(format!(
            "The config file {} is inside the data folder, so the data folder can't be cleared. Move it out first.",
            orig.display()
        )));
    }
    let mut libs = Vec::new();
    for l in libraries {
        let p = real(l);
        if within(&data, &p) {
            return Err(Error::Failed(format!(
                "The library folder {} is inside the data folder, so resetting would move your media. Move it out first.",
                l.display()
            )));
        }
        libs.push(p);
    }
    let mut outside: Vec<PathBuf> = Vec::new();
    for o in &f.others {
        let p = real(o);
        let skip = o.as_os_str().is_empty()
            || outside.contains(&p)
            || within(&data, &p)
            || program.as_deref().is_some_and(|pr| within(&p, pr))
            || config.as_deref().is_some_and(|c| within(&p, c))
            || within(&p, &data)
            || libs.iter().any(|l| within(&p, l) || within(l, &p));
        if !skip {
            outside.push(p);
        }
    }
    outside.sort();
    Ok(outside)
}

/// Writes a request for the next start. One already waiting is replaced.
pub fn ask(data: &Path, mut r: Request) -> Result<Request, Error> {
    let stamp = stamp(r.at);
    match r.mode {
        Mode::KeepCopy | Mode::Delete => r.copy = format!("{COPY_PREFIX}{stamp}"),
        Mode::Restore => {
            if !copy_name(&r.copy) || !data.join(&r.copy).is_dir() {
                return Err(Error::Failed("There's no such copy.".into()));
            }
            r.save = format!("{COPY_PREFIX}{stamp}");
        }
    }
    let json = serde_json::to_vec_pretty(&r).map_err(|e| Error::Failed(e.to_string()))?;
    write_private(&data.join(REQUEST), &json)?;
    Ok(r)
}

/// Takes back a request that hasn't been carried out, and says if there was one.
pub fn cancel(data: &Path) -> Result<bool, Error> {
    match fs::remove_file(data.join(REQUEST)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// The request waiting, or `None`.
pub fn pending(data: &Path) -> Option<Request> {
    serde_json::from_slice(&fs::read(data.join(REQUEST)).ok()?).ok()
}

/// How the last one went, or `None`.
pub fn last(data: &Path) -> Option<ResetResult> {
    serde_json::from_slice(&fs::read(data.join(RESULT)).ok()?).ok()
}

/// The copies kept in the data folder, newest first.
pub fn copies(data: &Path) -> Vec<Copy> {
    let Ok(read) = fs::read_dir(data) else { return vec![] };
    let mut out: Vec<Copy> = read
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            copy_name(&name).then(|| Copy { at: stamp_time(&name), bytes: dir_size(&e.path()), name })
        })
        .collect();
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

fn stamp_time(name: &str) -> i64 {
    jiff::civil::DateTime::strptime("%Y%m%d-%H%M%S", name.trim_start_matches(COPY_PREFIX))
        .and_then(|t| t.to_zoned_datetime(jiff::tz::TimeZone::UTC))
        .map_or(0, |t| t.timestamp().as_second())
}

fn dir_size(dir: &Path) -> u64 {
    let Ok(read) = fs::read_dir(dir) else { return 0 };
    read.filter_map(Result::ok)
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_size(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
            _ => 0,
        })
        .sum()
}

/// Removes one kept copy for good.
pub fn delete_copy(data: &Path, name: &str) -> Result<(), Error> {
    let none = || Error::Failed("There's no such copy.".into());
    if !copy_name(name) || !data.join(name).is_dir() {
        return Err(none());
    }
    Ok(fs::remove_dir_all(data.join(name))?)
}

fn rename_waiting(from: &Path, to: &Path) -> std::io::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        match fs::rename(from, to) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(200));
            }
            other => return other,
        }
    }
}

/// Moves what's in a folder into another, except what `skip` says stays, and undoes it all if anything can't move.
fn move_all(from: &Path, to: &Path, skip: &dyn Fn(&str) -> bool) -> Result<(), Error> {
    fs::create_dir_all(to)?;
    let mut moved: Vec<std::ffi::OsString> = Vec::new();
    for e in fs::read_dir(from)?.filter_map(Result::ok) {
        let name = e.file_name();
        if skip(&name.to_string_lossy()) {
            continue;
        }
        if let Err(err) = rename_waiting(&from.join(&name), &to.join(&name)) {
            for n in &moved {
                let _ = fs::rename(to.join(n), from.join(n));
            }
            let _ = fs::remove_dir(to);
            return Err(Error::Failed(format!("{} couldn't be moved: {err}", name.to_string_lossy())));
        }
        moved.push(name);
    }
    Ok(())
}

/// Moves what it can of what may be held open, file by file, with no waiting.
fn move_held_open(from: &Path, to: &Path) {
    for name in HELD_OPEN {
        let (src, dst) = (from.join(name), to.join(name));
        let Ok(meta) = fs::metadata(&src) else { continue };
        if !meta.is_dir() {
            let _ = fs::rename(&src, &dst);
        } else if let Ok(read) = fs::read_dir(&src)
            && fs::create_dir_all(&dst).is_ok()
        {
            for e in read.filter_map(Result::ok) {
                let _ = fs::rename(e.path(), dst.join(e.file_name()));
            }
        }
    }
}

/// Carries out a waiting request, if there is one. It returns `None` when there was none. On failure the install is left
/// as it was, and the server starts as usual.
pub fn apply(f: &Folders) -> Option<ResetResult> {
    let Some(r) = pending(&f.data) else {
        let _ = fs::remove_file(f.data.join(REQUEST)); // not one this version can read
        return None;
    };
    let mut res =
        ResetResult { ok: false, mode: r.mode, copy: r.copy.clone(), error: String::new(), notes: vec![], at: now() };
    let stays = |keep: bool| {
        move |name: &str| {
            name == REQUEST
                || name == "reset-request.tmp"
                || HELD_OPEN.contains(&name)
                || RUNNING.contains(&name)
                || copy_name(name)
                || (keep && KEPT_THROUGH.contains(&name))
        }
    };
    let keep = r.mode != Mode::Delete;
    let outcome: Result<(), Error> = match check(
        &Folders { data: f.data.clone(), program: f.program.clone(), config: f.config.clone(), others: vec![] },
        &[],
    ) {
        Err(e) => Err(e),
        Ok(_) => match r.mode {
            Mode::KeepCopy | Mode::Delete => {
                let to = f.data.join(&r.copy);
                move_all(&f.data, &to, &stays(keep)).inspect(|()| {
                    move_held_open(&f.data, &to);
                    clear_outside(&r, &mut res);
                })
            }
            Mode::Restore => restore_copy(f, &r, &mut res, &stays(true)),
        },
    };
    let _ = fs::remove_file(f.data.join(REQUEST));
    match outcome {
        Err(e) => res.error = e.to_string(),
        Ok(()) => {
            res.ok = true;
            if r.mode == Mode::Delete {
                res.copy.clear();
                for c in copies(&f.data) {
                    if let Err(e) = delete_copy(&f.data, &c.name) {
                        res.notes.push(format!("{} couldn't be deleted: {e}", c.name));
                    }
                }
            }
        }
    }
    if let Ok(json) = serde_json::to_vec_pretty(&res) {
        let _ = write_private(&f.data.join(RESULT), &json);
    }
    Some(res)
}

fn restore_copy(f: &Folders, r: &Request, res: &mut ResetResult, stays: &dyn Fn(&str) -> bool) -> Result<(), Error> {
    if !copy_name(&r.copy) {
        return Err(Error::Failed("There's no such copy.".into()));
    }
    let from = f.data.join(&r.copy);
    if fs::metadata(&from).is_err() {
        return Err(Error::Failed("That copy isn't there any more.".into()));
    }
    let save = f.data.join(&r.save);
    move_all(&f.data, &save, stays)?;
    let leaves = |name: &str| HELD_OPEN.contains(&name) || KEPT_THROUGH.contains(&name) || RUNNING.contains(&name);
    if let Err(e) = move_all(&from, &f.data, &leaves) {
        let _ = move_all(&save, &f.data, &|_| false);
        return Err(e);
    }
    move_held_open(&f.data, &save);
    move_held_open(&from, &f.data);
    // Old logs that couldn't come back aren't worth keeping a folder for.
    for name in HELD_OPEN {
        let p = from.join(name);
        let _ = fs::remove_dir_all(&p).or_else(|_| fs::remove_file(&p));
    }
    let _ = fs::remove_dir(&from);
    res.notes.push(format!("What was here before is kept as {}.", r.save));
    Ok(())
}

/// Moves the contents of folders set elsewhere aside. Those are never deleted, whatever was asked: someone chose those
/// places, and may keep more there.
fn clear_outside(r: &Request, res: &mut ResetResult) {
    for dir in &r.outside {
        if fs::read_dir(dir).is_ok_and(|mut d| d.next().is_none()) || !dir.is_dir() {
            continue;
        }
        let name = format!("{COPY_PREFIX}{}", stamp(r.at));
        match move_all(dir, &dir.join(&name), &|n| copy_name(n)) {
            Ok(()) => res
                .notes
                .push(format!("What was in {} is now in its {name} folder, and is yours to delete.", dir.display())),
            Err(e) => res.notes.push(format!("{}: {e}", dir.display())),
        }
    }
}
