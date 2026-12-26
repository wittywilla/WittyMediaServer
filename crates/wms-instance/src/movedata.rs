// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Moving the data folder.
//!
//! Moving it is like a reset: a request waits in the data folder, the server restarts, and the next start does the work
//! before anything opens a file there. It copies, checks the copy, points at it, and only then deals with the old folder:
//! kept until someone deletes it, or cleared at once. While it copies, the server's port answers how far it is, so the
//! page that asked for the move isn't left waiting on a server that seems to be gone.

use std::{
    fs::File,
    io::{BufReader, BufWriter, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// A move waiting for the next start.
pub const REQUEST_FILE: &str = "move-request.json";
/// How the last move went, kept in the folder it started from or arrived in.
pub const RESULT_FILE: &str = "move-result.json";
/// What a move left behind, in the new folder.
pub const MOVED_FILE: &str = "moved-from.json";
/// Inside a folder that is only partly copied. It names the folder the copy is of.
const MARKER: &str = ".wms-moving";
/// Left in an old folder that was kept.
pub const NOTE_FILE: &str = "MOVED.txt";

/// What a move never copies: the running server's own files, a move's own files, and temporary video.
const LEFT: [&str; 9] = [
    "instance.lock",
    "tray.lock",
    "instance.pid",
    "instance.json",
    "server.lock",
    REQUEST_FILE,
    RESULT_FILE,
    "transcode",
    MARKER,
];

/// A move waiting for the next start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The new folder.
    pub to: PathBuf,
    /// Keep the old copy until someone deletes it, instead of clearing it at once.
    #[serde(default)]
    pub keep_old: bool,
}

/// How a move went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveResult {
    /// The folder it started from.
    pub from: PathBuf,
    /// The folder it was moving to.
    pub to: PathBuf,
    /// It worked.
    pub ok: bool,
    /// Files copied.
    #[serde(default)]
    pub files: u64,
    /// Bytes copied.
    #[serde(default)]
    pub bytes: u64,
    /// In words, what went wrong.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// What a move left in the new folder, so the old copy can be found and deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    /// The old folder.
    pub from: PathBuf,
    /// What was copied out of it.
    pub entries: Vec<String>,
    /// The old copy is kept.
    pub kept: bool,
}

/// How far a move is, for the page that waits for it.
#[derive(Debug, Default)]
pub struct Progress {
    /// Bytes done.
    pub done: AtomicU64,
    /// Bytes to do.
    pub total: AtomicU64,
}

/// What [`apply`] did.
#[derive(Debug)]
pub struct Applied {
    /// The data is now somewhere else.
    pub moved: bool,
    /// Where, when it is.
    pub to: Option<PathBuf>,
    /// How it went, when a move was waiting.
    pub result: Option<MoveResult>,
}

/// Writes a request for the next start. A request already waiting is replaced.
pub fn ask(data: &Path, request: &Request) -> std::io::Result<()> {
    let bytes = serde_json::to_vec_pretty(request).map_err(std::io::Error::other)?;
    crate::write_atomic(&data.join(REQUEST_FILE), &bytes)
}

/// The move waiting, if any.
pub fn pending(data: &Path) -> Option<Request> {
    read(&data.join(REQUEST_FILE))
}

/// Takes back a move that hasn't happened, and says if there was one.
pub fn cancel(data: &Path) -> std::io::Result<bool> {
    match std::fs::remove_file(data.join(REQUEST_FILE)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// How the last move that started from or arrived in `data` went.
pub fn last(data: &Path) -> Option<MoveResult> {
    read(&data.join(RESULT_FILE))
}

/// The old copy a move kept, while it's still there.
pub fn old_copy(data: &Path) -> Option<Moved> {
    read::<Moved>(&data.join(MOVED_FILE)).filter(|m| m.kept && m.from.is_dir())
}

/// Why the old copy wasn't deleted.
#[derive(Debug, thiserror::Error)]
pub enum OldCopyError {
    /// No move kept one, or it's gone.
    #[error("There's no old copy.")]
    None,
    /// One folder is inside the other, so deleting it could take the data with it.
    #[error("The old copy overlaps the data folder, so it was left alone.")]
    Overlaps,
    /// The system wouldn't delete part of it.
    #[error("Some of the old copy couldn't be deleted: {0}")]
    Io(#[from] std::io::Error),
}

/// What a move leaves in the old folder without copying it. It goes when the old copy does.
const LEFT_BEHIND: [&str; 9] = [
    "transcode",
    NOTE_FILE,
    MOVED_FILE,
    RESULT_FILE,
    "instance.lock",
    "tray.lock",
    "instance.pid",
    "instance.json",
    "server.lock",
];

/// Deletes the copy a move kept, and says where it was. Only what was copied out of it goes, and the folder itself once
/// nothing else is in it: whatever someone put there themselves stays.
pub fn delete_old(data: &Path) -> Result<PathBuf, OldCopyError> {
    let mut moved = old_copy(data).ok_or(OldCopyError::None)?;
    let (old, now) = (std::fs::canonicalize(&moved.from)?, std::fs::canonicalize(data)?);
    if old.starts_with(&now) || now.starts_with(&old) {
        return Err(OldCopyError::Overlaps);
    }
    for name in moved.entries.iter().map(String::as_str).chain(LEFT_BEHIND) {
        // Only names straight inside the folder: the list is a file, and a file can be edited.
        let mut parts = Path::new(name).components();
        if !matches!((parts.next(), parts.next()), (Some(std::path::Component::Normal(_)), None)) {
            continue;
        }
        let path = old.join(name);
        let gone = match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&path),
            Ok(_) => std::fs::remove_file(&path),
            Err(e) => Err(e),
        };
        match gone {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    // Only when empty.
    let _ = std::fs::remove_dir(&old);
    moved.kept = false;
    write(&data.join(MOVED_FILE), &moved)?;
    Ok(moved.from)
}

fn read<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = std::fs::read(path).ok().filter(|b| b.len() <= 1 << 20)?;
    serde_json::from_slice(&bytes).ok()
}

fn write<T: Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    crate::write_atomic(path, &serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?)
}

/// Why `to` can't take the data now in `data`, in a sentence; `None` when it can.
pub fn check_target(data: &Path, to: &Path) -> Option<String> {
    // Links followed as far as the path exists, where the rest would be made.
    let real = |p: &Path| {
        let at = nearest_existing(p);
        let base = std::fs::canonicalize(at).unwrap_or_else(|_| at.to_owned());
        base.join(p.strip_prefix(at).unwrap_or(Path::new("")))
    };
    let (data, to_real) = (real(data), real(to));
    if to_real == data {
        return Some("That is the folder the data is in already.".into());
    }
    if to_real.starts_with(&data) {
        return Some("The new folder can't be inside the data folder.".into());
    }
    if data.starts_with(&to_real) {
        return Some("The new folder can't contain the data folder.".into());
    }
    if crate::lock::Instance::held(to) {
        return Some("A server is using that folder already.".into());
    }
    if to.exists() {
        // What a move of this folder was stopped in the middle of is its own to start again.
        let half = half_copied(&data, to);
        match std::fs::read_dir(to) {
            Ok(entries) => {
                if entries.flatten().any(|e| !half.contains(&e.file_name())) {
                    return Some("The new folder isn't empty.".into());
                }
            }
            Err(e) => return Some(format!("The new folder can't be read: {e}.")),
        }
    }
    None
}

/// What a move of `data` that was stopped partway (the power went) left in `to`: nothing when `to` isn't such a folder.
/// Only names that `data` has too, so anything someone put there since is still theirs.
fn half_copied(data: &Path, to: &Path) -> Vec<std::ffi::OsString> {
    let same = |from: String| {
        let from = PathBuf::from(from);
        from == data || std::fs::canonicalize(from).is_ok_and(|from| from == data)
    };
    if !std::fs::read_to_string(to.join(MARKER)).is_ok_and(same) {
        return Vec::new();
    }
    let entries = std::fs::read_dir(to).into_iter().flatten().flatten().map(|e| e.file_name());
    entries.filter(|n| *n == *MARKER || *n == *MOVED_FILE || std::fs::symlink_metadata(data.join(n)).is_ok()).collect()
}

/// Carries out a move waiting in `data`, before the server opens anything there. `point_at` makes the new folder the one
/// that starts use (the pointer the configuration reads). A move that fails leaves everything where it was, says why in
/// `data`'s [`RESULT_FILE`], and isn't tried again.
///
/// `free_bytes` says how much room the drive of a folder has (`None` when it can't be told, which skips the check).
pub fn apply(
    data: &Path,
    progress: &Progress,
    point_at: &dyn Fn(&Path) -> std::io::Result<()>,
    free_bytes: &dyn Fn(&Path) -> Option<u64>,
) -> Applied {
    // The folder a server starts from is whole, whatever stopped the move that made it from tidying up.
    let _ = std::fs::remove_file(data.join(MARKER));
    let Some(request) = pending(data) else { return Applied { moved: false, to: None, result: None } };
    let mut result = MoveResult {
        from: data.to_owned(),
        to: request.to.clone(),
        ok: false,
        files: 0,
        bytes: 0,
        error: String::new(),
    };
    match try_move(data, &request, progress, point_at, free_bytes, &mut result) {
        Ok(()) => {
            result.ok = true;
            let _ = write(&request.to.join(RESULT_FILE), &result);
            let _ = cancel(data);
            let _ = std::fs::remove_file(data.join(RESULT_FILE));
            Applied { moved: true, to: Some(request.to), result: Some(result) }
        }
        Err(e) => {
            result.error = e;
            let _ = write(&data.join(RESULT_FILE), &result);
            let _ = cancel(data);
            Applied { moved: false, to: None, result: Some(result) }
        }
    }
}

fn try_move(
    data: &Path,
    request: &Request,
    progress: &Progress,
    point_at: &dyn Fn(&Path) -> std::io::Result<()>,
    free_bytes: &dyn Fn(&Path) -> Option<u64>,
    result: &mut MoveResult,
) -> Result<(), String> {
    let to = &request.to;
    if let Some(problem) = check_target(data, to) {
        return Err(problem);
    }
    let (files, total) = footprint(data);
    // The data's size and some headroom must fit on the target's drive.
    if let Some(problem) = no_room(to, total, free_bytes(nearest_existing(to))) {
        return Err(problem);
    }
    progress.total.store(total, Ordering::Relaxed);
    let made = !to.exists();
    let real = std::fs::canonicalize(data).unwrap_or_else(|_| data.to_owned());
    for name in half_copied(&real, to) {
        if name != *MARKER {
            remove_entry(&to.join(name));
        }
    }
    std::fs::create_dir_all(to).map_err(|e| format!("The new folder can't be made: {e}"))?;
    let undo = |e: String| {
        clear_copy(to, made);
        e
    };
    std::fs::write(to.join(MARKER), real.to_string_lossy().as_bytes())
        .map_err(|e| undo(format!("The new folder can't be written to: {e}")))?;
    let mut copied = Vec::new();
    for entry in std::fs::read_dir(data).map_err(|e| undo(e.to_string()))?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if LEFT.contains(&name.as_str()) || name.ends_with(".tmp") {
            continue;
        }
        copy_tree(&entry.path(), &to.join(&name), progress).map_err(|e| undo(format!("copying {name}: {e}")))?;
        // A copy cut short (a file still being written, a network share) is made again once before it counts as failed.
        if verify_tree(&entry.path(), &to.join(&name)).is_err() {
            copy_tree(&entry.path(), &to.join(&name), progress).map_err(|e| undo(format!("copying {name}: {e}")))?;
        }
        copied.push(name);
    }
    for name in &copied {
        verify_tree(&data.join(name), &to.join(name))
            .map_err(|e| undo(format!("The copy didn't match, so nothing was changed: {e}")))?;
    }
    copied.sort();
    write(&to.join(MOVED_FILE), &Moved { from: data.to_owned(), entries: copied.clone(), kept: request.keep_old })
        .map_err(|e| undo(e.to_string()))?;
    // From here on the new folder is the one: the pointer says so, and the copy is no longer partial.
    point_at(to).map_err(|e| undo(format!("The new place couldn't be saved: {e}")))?;
    let _ = std::fs::remove_file(to.join(MARKER));
    result.files = files;
    result.bytes = total;
    if request.keep_old {
        let note = format!(
            "WittyMediaServer copied this folder to\r\n\r\n    {}\r\n\r\nand uses that folder now.\r\n\r\nThis is the old copy, kept in case you need it. Delete it from Settings, Data folder, once you're happy, or delete the\r\nfolder yourself. Nothing reads it any more.\r\n",
            to.display()
        );
        let _ = std::fs::write(data.join(NOTE_FILE), note);
    } else {
        for name in copied.iter().map(String::as_str).chain(["transcode"]) {
            remove_entry(&data.join(name));
        }
    }
    Ok(())
}

/// What a move needs on the target's drive beyond the data itself.
pub const HEADROOM: u64 = 64 << 20;

/// Why `to` hasn't room for `total` bytes of data when `free` are free there; `None` when it has, or no one can say.
pub fn no_room(to: &Path, total: u64, free: Option<u64>) -> Option<String> {
    let free = free.filter(|free| *free < total + HEADROOM)?;
    Some(format!(
        "There isn't room in {}: the data needs {} and {} is free.",
        to.display(),
        crate::datahome::size_words(total + HEADROOM),
        crate::datahome::size_words(free)
    ))
}

/// The nearest folder at or above `p` that exists, where `p` would be made.
pub fn nearest_existing(p: &Path) -> &Path {
    let mut at = p;
    while !at.exists() {
        match at.parent() {
            Some(up) if !up.as_os_str().is_empty() => at = up,
            _ => break,
        }
    }
    at
}

/// How many files, and how many bytes, a move would copy.
pub fn footprint(data: &Path) -> (u64, u64) {
    fn walk(path: &Path, files: &mut u64, bytes: &mut u64) {
        let Ok(meta) = std::fs::symlink_metadata(path) else { return };
        if meta.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                for e in entries.flatten() {
                    walk(&e.path(), files, bytes);
                }
            }
        } else if meta.is_file() {
            *files += 1;
            *bytes += meta.len();
        }
    }
    let (mut files, mut bytes) = (0, 0);
    if let Ok(entries) = std::fs::read_dir(data) {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !LEFT.contains(&name.as_str()) && !name.ends_with(".tmp") {
                walk(&e.path(), &mut files, &mut bytes);
            }
        }
    }
    (files, bytes)
}

fn copy_tree(from: &Path, to: &Path, progress: &Progress) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(from)?;
    if meta.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)?.flatten() {
            copy_tree(&entry.path(), &to.join(entry.file_name()), progress)?;
        }
    } else if meta.is_file() {
        let mut input = BufReader::with_capacity(256 << 10, File::open(from)?);
        let mut output = BufWriter::with_capacity(256 << 10, File::create(to)?);
        let mut buf = vec![0u8; 256 << 10];
        loop {
            let n = input.read(&mut buf)?;
            if n == 0 {
                break;
            }
            output.write_all(&buf[..n])?;
            progress.done.fetch_add(n as u64, Ordering::Relaxed);
        }
        output.flush()?;
        output.get_ref().sync_all()?;
    }
    Ok(())
}

fn digest(path: &Path) -> std::io::Result<[u8; 32]> {
    let mut input = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buf = vec![0u8; 256 << 10];
    loop {
        let n = input.read(&mut buf)?;
        if n == 0 {
            return Ok(hash.finalize().into());
        }
        hash.update(&buf[..n]);
    }
}

/// Every file arrived whole: the same size, and for the database and the settings, the same bytes.
fn verify_tree(from: &Path, to: &Path) -> Result<(), String> {
    let meta = std::fs::symlink_metadata(from).map_err(|e| e.to_string())?;
    if meta.is_dir() {
        for entry in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
            verify_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else if meta.is_file() {
        let target = std::fs::metadata(to).map_err(|_| format!("{} is missing", to.display()))?;
        if target.len() != meta.len() {
            return Err(format!("{} is {} bytes, not {}", to.display(), target.len(), meta.len()));
        }
        let name = from.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if matches!(name, "server.db" | "server.db-wal" | "config.toml") {
            let same = digest(from).and_then(|a| digest(to).map(|b| a == b));
            if !same.map_err(|e| format!("{}: {e}", to.display()))? {
                return Err(format!("{name} differs"));
            }
        }
    }
    Ok(())
}

fn remove_entry(path: &Path) {
    if path.is_dir() {
        let _ = std::fs::remove_dir_all(path);
    } else {
        let _ = std::fs::remove_file(path);
    }
}

/// Clears what a failed copy made: the whole folder if the move made it, else only what it put there.
fn clear_copy(to: &Path, made: bool) {
    if made {
        let _ = std::fs::remove_dir_all(to);
    } else if let Ok(entries) = std::fs::read_dir(to) {
        for e in entries.flatten() {
            remove_entry(&e.path());
        }
    }
}

// ---------------------------------------------------------------- answering while it copies

/// Answers on the server's port while the data is copied; it stops when dropped. [`MovingNotice::stop`] gives the open
/// port back, so the server carries on with the same one: were it closed in between, another program could take it, and
/// whoever is watching the move would be turned away.
pub struct MovingNotice {
    stop: Arc<AtomicBool>,
    addr: Option<SocketAddr>,
    thread: Option<std::thread::JoinHandle<TcpListener>>,
}

/// Answers on `listener` while the data folder is copied: how many bytes are done at `/api/v2/data-location/progress`, and
/// a plain "back soon" with 503 everywhere else. Without one (the port can't be had), nothing answers, and the move goes on.
pub fn show_moving(listener: Option<TcpListener>, progress: Arc<Progress>) -> MovingNotice {
    let ready = listener.and_then(|l| Some((l.local_addr().ok()?, l.set_nonblocking(false).ok().map(|()| l)?)));
    let Some((bound, listener)) = ready else {
        return MovingNotice { stop: Arc::default(), addr: None, thread: None };
    };
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    let thread = std::thread::spawn(move || {
        // Blocks in accept: nothing runs between requests. Stopping connects once to wake it.
        loop {
            let stream = listener.accept();
            if flag.load(Ordering::SeqCst) {
                return listener;
            }
            if let Ok((stream, _)) = stream {
                let _ = answer(stream, &progress);
            }
        }
    });
    MovingNotice { stop, addr: Some(bound), thread: Some(thread) }
}

impl MovingNotice {
    /// The address it answers on, when it could be had.
    pub fn addr(&self) -> Option<SocketAddr> {
        self.addr
    }

    /// Stops answering, and gives the port back still open, ready for tokio (it doesn't block). Whoever connects from
    /// here on waits for the server to answer.
    pub fn stop(mut self) -> Option<TcpListener> {
        self.halt().filter(|l| l.set_nonblocking(true).is_ok())
    }

    fn halt(&mut self) -> Option<TcpListener> {
        self.stop.store(true, Ordering::SeqCst);
        let (mut wake, thread) = (self.addr?, self.thread.take()?);
        if wake.ip().is_unspecified() {
            wake.set_ip(if wake.is_ipv4() { [127, 0, 0, 1].into() } else { std::net::Ipv6Addr::LOCALHOST.into() });
        }
        let _ = TcpStream::connect_timeout(&wake, Duration::from_secs(2));
        thread.join().ok()
    }
}

impl Drop for MovingNotice {
    fn drop(&mut self) {
        self.halt();
    }
}

fn answer(mut stream: TcpStream, progress: &Progress) -> std::io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut buf = [0u8; 1024];
    let n = stream.read(&mut buf)?;
    let head = String::from_utf8_lossy(&buf[..n]);
    let path = head.split(' ').nth(1).unwrap_or("/");
    let (status, kind, body) = if path.split('?').next() == Some("/api/v2/data-location/progress") {
        (
            "200 OK",
            "application/json",
            format!(
                r#"{{"moving":true,"done":{},"total":{}}}"#,
                progress.done.load(Ordering::Relaxed),
                progress.total.load(Ordering::Relaxed)
            ),
        )
    } else {
        (
            "503 Service Unavailable",
            "text/plain; charset=utf-8",
            "WittyMediaServer is moving its data to a new folder. It's back as soon as that's done.\n".to_owned(),
        )
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nCache-Control: no-store\r\nRetry-After: 2\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_folder() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        std::fs::write(d.join("server.db"), vec![7u8; 700_000]).unwrap();
        std::fs::create_dir_all(d.join("logs/deep")).unwrap();
        std::fs::write(d.join("logs/deep/a.log"), "line\n").unwrap();
        std::fs::create_dir_all(d.join("transcode")).unwrap();
        std::fs::write(d.join("transcode/t.ts"), "video").unwrap();
        std::fs::write(d.join("instance.lock"), "").unwrap();
        dir
    }

    /// The power went during the copy: the next start begins it again, over what is there.
    #[test]
    fn a_move_that_was_stopped_partway_starts_again() {
        let old = data_folder();
        let to = tempfile::tempdir().unwrap();
        ask(old.path(), &Request { to: to.path().to_owned(), keep_old: false }).unwrap();
        let real = std::fs::canonicalize(old.path()).unwrap();
        std::fs::write(to.path().join("server.db"), "half").unwrap();
        // Without the mark it is someone's folder with something in it.
        assert!(check_target(old.path(), to.path()).unwrap().contains("isn't empty"));
        std::fs::write(to.path().join(MARKER), "/another/folder").unwrap();
        assert!(check_target(old.path(), to.path()).is_some(), "the copy of another folder");
        std::fs::write(to.path().join(MARKER), real.to_string_lossy().as_bytes()).unwrap();
        std::fs::write(to.path().join("holiday.txt"), "mine").unwrap();
        assert!(check_target(old.path(), to.path()).is_some(), "someone put a file there since");
        std::fs::remove_file(to.path().join("holiday.txt")).unwrap();
        let applied = apply(old.path(), &Progress::default(), &|_| Ok(()), &|_| None);
        assert!(applied.moved, "{:?}", applied.result);
        assert_eq!(std::fs::read(to.path().join("server.db")).unwrap().len(), 700_000);
        assert!(!to.path().join(MARKER).exists());
    }

    /// The same size isn't enough for the database.
    #[test]
    fn a_database_that_arrived_wrong_is_noticed() {
        let (from, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for name in ["server.db", "server.db-wal", "config.toml"] {
            std::fs::write(from.path().join(name), "right").unwrap();
            std::fs::write(to.path().join(name), "wrong").unwrap();
            let e = verify_tree(&from.path().join(name), &to.path().join(name)).unwrap_err();
            assert!(e.contains("differs"), "{e}");
        }
    }

    #[test]
    fn a_move_copies_checks_points_and_clears() {
        let old = data_folder();
        let parent = tempfile::tempdir().unwrap();
        let to = parent.path().join("new");
        ask(old.path(), &Request { to: to.clone(), keep_old: false }).unwrap();
        assert_eq!(pending(old.path()).unwrap().to, to);
        let progress = Progress::default();
        let pointed = std::cell::RefCell::new(None);
        let applied = apply(
            old.path(),
            &progress,
            &|p| {
                *pointed.borrow_mut() = Some(p.to_owned());
                Ok(())
            },
            &|_| None,
        );
        assert!(applied.moved, "{:?}", applied.result);
        assert_eq!(applied.to.as_deref(), Some(to.as_path()));
        assert_eq!(pointed.borrow().as_deref(), Some(to.as_path()));
        assert_eq!(std::fs::read(to.join("server.db")).unwrap().len(), 700_000);
        assert_eq!(std::fs::read_to_string(to.join("logs/deep/a.log")).unwrap(), "line\n");
        assert!(
            !to.join("transcode").exists() && !to.join("instance.lock").exists(),
            "temporary and running files stay"
        );
        assert!(!to.join(MARKER).exists());
        assert_eq!(progress.done.load(Ordering::Relaxed), progress.total.load(Ordering::Relaxed));
        let result = last(&to).unwrap();
        assert!(result.ok && result.files == 2 && result.bytes == 700_005);
        // The old folder is cleared, apart from what a running server holds; the request is gone.
        assert!(!old.path().join("server.db").exists() && !old.path().join("logs").exists());
        assert!(old.path().join("instance.lock").exists());
        assert!(pending(old.path()).is_none());
    }

    #[test]
    fn a_kept_old_copy_is_found_again() {
        let old = data_folder();
        let parent = tempfile::tempdir().unwrap();
        let to = parent.path().join("new");
        ask(old.path(), &Request { to: to.clone(), keep_old: true }).unwrap();
        assert!(apply(old.path(), &Progress::default(), &|_| Ok(()), &|_| None).moved);
        assert!(old.path().join("server.db").exists());
        assert!(old.path().join(NOTE_FILE).exists());
        assert_eq!(old_copy(&to).unwrap().from, old.path());
        // Deleting it takes what was copied and leaves what someone put there since.
        std::fs::write(old.path().join("mine.txt"), "mine").unwrap();
        assert_eq!(delete_old(&to).unwrap(), old.path());
        assert!(!old.path().join("server.db").exists() && !old.path().join(NOTE_FILE).exists());
        assert!(old.path().join("mine.txt").exists());
        assert!(matches!(delete_old(&to), Err(OldCopyError::None)));
    }

    #[test]
    fn a_move_that_fails_leaves_everything_where_it_was() {
        let old = data_folder();
        let parent = tempfile::tempdir().unwrap();
        // Pointing fails after the copy: the copy is cleared, the old folder untouched.
        let to = parent.path().join("new");
        ask(old.path(), &Request { to: to.clone(), keep_old: false }).unwrap();
        let applied = apply(old.path(), &Progress::default(), &|_| Err(std::io::Error::other("no")), &|_| None);
        assert!(!applied.moved);
        assert!(!to.exists(), "a folder the move made is removed");
        assert!(old.path().join("server.db").exists());
        let result = last(old.path()).unwrap();
        assert!(!result.ok && result.error.contains("couldn't be saved"), "{}", result.error);
        assert!(pending(old.path()).is_none(), "isn't tried again");
        // A folder that isn't empty is refused, and so is one inside the data.
        let busy = parent.path().join("busy");
        std::fs::create_dir_all(&busy).unwrap();
        std::fs::write(busy.join("x"), "").unwrap();
        assert!(check_target(old.path(), &busy).unwrap().contains("isn't empty"));
        assert!(check_target(old.path(), &old.path().join("inside")).unwrap().contains("inside"));
        assert!(check_target(old.path(), old.path()).unwrap().contains("already"));
        let empty = tempfile::tempdir().unwrap();
        assert!(check_target(old.path(), empty.path()).is_none());
    }

    #[test]
    fn a_move_needs_room_and_symlinks_are_skipped() {
        let old = data_folder();
        let parent = tempfile::tempdir().unwrap();
        let to = parent.path().join("new");
        ask(old.path(), &Request { to: to.clone(), keep_old: false }).unwrap();
        // The data (700 005 bytes) plus 64 MB must fit.
        let applied = apply(old.path(), &Progress::default(), &|_| Ok(()), &|_| Some(700_005 + HEADROOM - 1));
        assert!(!applied.moved);
        assert!(applied.result.unwrap().error.contains("There isn't room"));
        assert!(old.path().join("server.db").exists() && !to.exists());
        #[cfg(unix)]
        std::os::unix::fs::symlink("/", old.path().join("link")).unwrap();
        ask(old.path(), &Request { to: to.clone(), keep_old: false }).unwrap();
        let applied = apply(old.path(), &Progress::default(), &|_| Ok(()), &|_| Some(700_005 + HEADROOM));
        assert!(applied.moved, "{:?}", applied.result);
        assert!(!to.join("link").exists(), "links are not followed");
    }

    #[test]
    fn a_short_copy_is_retried() {
        let old = data_folder();
        let to = tempfile::tempdir().unwrap();
        let to = to.path().join("new");
        std::fs::create_dir_all(&to).unwrap();
        // A short file of the right name already there is replaced whole by the copy.
        std::fs::write(to.join("server.db"), "short").unwrap();
        ask(old.path(), &Request { to: to.clone(), keep_old: false }).unwrap();
        // Not empty, so refused; empty it first, as a cut-short earlier copy would have been cleared.
        assert!(!apply(old.path(), &Progress::default(), &|_| Ok(()), &|_| None).moved);
        std::fs::remove_file(to.join("server.db")).unwrap();
        ask(old.path(), &Request { to: to.clone(), keep_old: false }).unwrap();
        assert!(apply(old.path(), &Progress::default(), &|_| Ok(()), &|_| None).moved);
        assert!(verify_tree(&to.join("logs"), &to.join("logs")).is_ok());
        assert!(verify_tree(&to.join("logs/deep/a.log"), &to.join("missing")).is_err());
    }

    #[test]
    fn the_port_answers_while_it_copies() {
        let progress = Arc::new(Progress::default());
        progress.total.store(10, Ordering::Relaxed);
        progress.done.store(4, Ordering::Relaxed);
        let notice = show_moving(Some(TcpListener::bind("127.0.0.1:0").unwrap()), progress);
        let addr = notice.addr().unwrap();
        let base = format!("http://{addr}");
        let p = crate::probe::http_get(&base, "/api/v2/data-location/progress", Duration::from_secs(2)).unwrap();
        assert_eq!(p.status, 200);
        assert_eq!(String::from_utf8_lossy(&p.body), r#"{"moving":true,"done":4,"total":10}"#);
        let other = crate::probe::http_get(&base, "/", Duration::from_secs(2)).unwrap();
        assert_eq!(other.status, 503);
        // The server gets the same port, never closed: someone who connects before it answers is only kept waiting.
        let listener = notice.stop().expect("the port comes back open");
        assert_eq!(listener.local_addr().unwrap(), addr);
        let _early = TcpStream::connect(addr).expect("still open");
        listener.set_nonblocking(false).unwrap();
        listener.accept().expect("and the server's now");
    }
}
