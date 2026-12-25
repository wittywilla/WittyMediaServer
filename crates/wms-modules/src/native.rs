// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Programs and libraries a module may use beside its own: the server's tools it may start (`listTools`), and native
//! files it downloaded, checked against the `native.json` of its signed package (`verifyNative`, `removeNative`).
//!
//! A file is made runnable only when its name, size and SHA-256 match an entry for this computer's system and
//! processor. It is copied while it is hashed, so what was checked is what is kept, into a folder of its own
//! (`<data>/module-native/<id>`), which the module finds in `WITTY_NATIVE`.

use crate::{Error, Inner, Running, host::Call};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::Arc,
};
use witty_api::{
    Problem,
    host::{Tool, Tools},
};
use witty_manifest::Manifest;

/// The most entries `native.json` may have.
const MOST_ENTRIES: usize = 4096;

/// One entry of `native.json`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Entry {
    name: String,
    sha256: String,
    os: String,
    arch: String,
    /// `program` or `library`: only a program is made runnable, which a Unix file mode says.
    #[cfg_attr(not(unix), expect(dead_code, reason = "Windows runs a file by its name, not its mode"))]
    kind: String,
    size: u64,
}

/// What a module may run of what it downloads, and where.
#[derive(Debug)]
pub(crate) struct Native {
    dir: PathBuf,
    data: PathBuf,
    /// Only this computer's entries.
    list: Vec<Entry>,
    /// The names listed for other computers.
    elsewhere: Vec<String>,
}

fn refuse(code: &str, title: &str, why: String) -> Problem {
    Problem::new(403, code, title, why)
}

fn outside(why: impl Into<String>) -> Problem {
    Problem::new(400, "WM4032", "Not a file of the data folder", why)
        .fix("Give the file's path inside the data folder, with forward slashes and no ..")
}

fn kept(e: &std::io::Error) -> Problem {
    Problem::new(500, "WM5010", "The host couldn't keep it", format!("the native folder: {e}"))
}

/// Whether a name can be one of the native folder's files.
fn plain_name(name: &str) -> bool {
    let fine = |b: u8| b.is_ascii_alphanumeric() || b"._-".contains(&b);
    (1..=128).contains(&name.len()) && !name.starts_with('.') && name.bytes().all(fine)
}

impl Native {
    /// Reads the list of the package in `package`, when the module has one and was granted `native.run`. Files kept in
    /// `dir` that this version doesn't list go: only what the package that runs now lists can be run.
    pub(crate) fn open(
        m: &Manifest,
        package: &Path,
        dir: PathBuf,
        data: PathBuf,
        granted: bool,
    ) -> Result<Option<Native>, Error> {
        if !granted || m.native.is_empty() {
            return Ok(None);
        }
        let bad = |why: String| Error::Invalid(format!("{}'s {}: {why}", m.id, m.native));
        let text = std::fs::read_to_string(package.join(&m.native))?;
        let all: Vec<Entry> = serde_json::from_str(&text).map_err(|e| bad(e.to_string()))?;
        if all.len() > MOST_ENTRIES {
            return Err(bad(format!("it has more than {MOST_ENTRIES} entries")));
        }
        if let Some(e) = all.iter().find(|e| !plain_name(&e.name)) {
            return Err(bad(format!("{:?} isn't a plain file name", e.name)));
        }
        let here = |e: &Entry| e.os == std::env::consts::OS && e.arch == std::env::consts::ARCH;
        let (list, others): (Vec<Entry>, Vec<Entry>) = all.into_iter().partition(here);
        std::fs::create_dir_all(&dir)?;
        for f in std::fs::read_dir(&dir)?.flatten() {
            let size = f.metadata().map_or(0, |m| m.len());
            if !list.iter().any(|e| f.file_name().to_str() == Some(&e.name) && e.size == size) {
                std::fs::remove_file(f.path())?;
            }
        }
        Ok(Some(Native { dir, data, list, elsewhere: others.into_iter().map(|e| e.name).collect() }))
    }

    /// The folder of the verified files.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where a file that was accepted is, and the SHA-256 it was accepted with. On Windows a program goes by its name
    /// without `.exe` too.
    pub(crate) fn accepted(&self, name: &str) -> Option<(PathBuf, [u8; 32])> {
        let called = |e: &&Entry| e.name == name || cfg!(windows) && e.name.strip_suffix(".exe") == Some(name);
        let entry = self.list.iter().find(called)?;
        let path = self.dir.join(&entry.name);
        let there = std::fs::symlink_metadata(&path).ok()?;
        let digits = entry.sha256.as_bytes();
        if !there.is_file() || there.len() != entry.size || digits.len() != 64 {
            return None;
        }
        let mut sum = [0; 32];
        for (byte, two) in sum.iter_mut().zip(digits.chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()?;
        }
        Some((path, sum))
    }

    /// A plain file of the data folder, and its name.
    fn file(&self, rel: &str) -> Result<(PathBuf, String), Problem> {
        let path = Path::new(rel);
        let plain = !rel.is_empty()
            && !rel.contains(['\\', ':', '\0'])
            && path.components().all(|c| matches!(c, Component::Normal(_)));
        if !plain {
            return Err(outside(format!("{rel:?} isn't a path inside the data folder")));
        }
        let full = self.data.join(path);
        let gone = |_| outside(format!("there is no file {rel:?} in the data folder"));
        let real = full.canonicalize().map_err(gone)?;
        let root = self.data.canonicalize().map_err(gone)?;
        let meta = std::fs::symlink_metadata(&full).map_err(gone)?;
        if !real.starts_with(&root) || !meta.is_file() {
            return Err(outside(format!("{rel:?} isn't a plain file of the data folder")));
        }
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok((real, name))
    }

    /// Checks a file of the data folder and makes it runnable: it moves to the native folder, and the answer is where.
    /// One that doesn't match is refused, and stays where it is.
    fn verify(&self, rel: &str) -> Result<String, Problem> {
        let (from, name) = self.file(rel)?;
        let entry = self.list.iter().find(|e| e.name == name).ok_or_else(|| {
            let why = if self.elsewhere.contains(&name) {
                format!("{name} is listed, but not for {} {}", std::env::consts::OS, std::env::consts::ARCH)
            } else {
                format!("{name} isn't in native.json")
            };
            refuse("WM4030", "Not in the module's native list", why).fix(
                "Only files that native.json of the signed package lists, for this os and arch, can be made runnable.",
            )
        })?;
        let wrong = |why: String| {
            refuse("WM4031", "The file isn't what native.json says", why)
                .fix("Download the file again from where its publisher put it.")
        };
        let size = std::fs::metadata(&from).map_err(|e| outside(e.to_string()))?.len();
        if size != entry.size {
            return Err(wrong(format!("{name} is {size} bytes, and native.json says {}", entry.size)));
        }
        // One pass: what is hashed is what is kept, so the file can't change in between. Dropped, it is removed.
        let mut part = tempfile::Builder::new().prefix(".part-").tempfile_in(&self.dir).map_err(|e| kept(&e))?;
        let sum = {
            let mut source = std::fs::File::open(&from).map_err(|e| outside(e.to_string()))?;
            let (mut hash, mut buf, mut total) = (Sha256::new(), vec![0u8; 1 << 16], 0u64);
            loop {
                let n = source.read(&mut buf).map_err(|e| outside(e.to_string()))?;
                total += n as u64;
                // It may have grown after its size was read.
                if n == 0 || total > entry.size {
                    break;
                }
                hash.update(&buf[..n]);
                part.write_all(&buf[..n]).map_err(|e| kept(&e))?;
            }
            let sum: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
            (total == entry.size).then_some(sum)
        };
        if !sum.is_some_and(|s| s.eq_ignore_ascii_case(&entry.sha256)) {
            return Err(wrong(format!("the SHA-256 of {name} isn't the one in native.json")));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if entry.kind == "program" { 0o755 } else { 0o644 };
            part.as_file().set_permissions(std::fs::Permissions::from_mode(mode)).map_err(|e| kept(&e))?;
        }
        let to = self.dir.join(&name);
        part.persist(&to).map_err(|e| kept(&e.error))?;
        if let Err(error) = std::fs::remove_file(&from) {
            tracing::debug!(%error, "a verified native file stays in the module's data folder too");
        }
        Ok(to.to_string_lossy().into_owned())
    }

    /// Removes a file of the native folder. One that isn't there is gone already.
    fn remove(&self, name: &str) -> Result<(), Problem> {
        if !plain_name(name) {
            return Err(Problem::mismatch(format!("{name:?} isn't a name in the native folder")));
        }
        match std::fs::remove_file(self.dir.join(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(kept(&e)),
            _ => Ok(()),
        }
    }
}

/// Runs what waits for a disk away from the calls that don't.
pub(crate) async fn apart<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, Problem> {
    tokio::task::spawn_blocking(work).await.map_err(|e| {
        Problem::new(500, "WM3004", "The server couldn't do that. Try again, or check Settings, Logs.", e.to_string())
    })
}

/// Where a program is on the path.
pub(crate) fn on_path(name: &str) -> Option<PathBuf> {
    // A name, never a path: the manifest is another's.
    if !plain_name(name) {
        return None;
    }
    let file = if cfg!(windows) { format!("{name}.exe") } else { name.to_owned() };
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(&file)).find(|p| p.is_file())
}

/// Where a program of the module's own is in its package: one of its processes, or another it starts.
fn packed(m: &Running, name: &str) -> Option<PathBuf> {
    let file = m.manifest.processes.get(name).map_or(name, |p| p.program(name));
    // A helper's may be in a folder of its own (`jre/bin/java`), but never outside the package's.
    if !file.split('/').all(witty_manifest::plain_name) {
        return None;
    }
    let file = if cfg!(windows) { format!("{file}.exe") } else { file.to_owned() };
    let folders = ["bin", witty_manifest::BUNDLED].map(|f| m.dir.join(f).join(crate::platform()).join(&file));
    folders.into_iter().find(|p| p.is_file())
}

impl Inner {
    fn native(&self, c: &Call, what: &str) -> Result<Arc<Native>, Problem> {
        let m = self.module_of(c)?;
        m.native
            .clone()
            .ok_or_else(|| Problem::mismatch(format!("{what}: the module's witty.json names no native list")))
    }

    /// `verifyNative`.
    pub(crate) async fn verify_native(&self, c: &Call, file: String) -> Result<String, Problem> {
        let n = self.native(c, "verifyNative")?;
        apart(move || n.verify(&file)).await?
    }

    /// `removeNative`.
    pub(crate) async fn remove_native(&self, c: &Call, name: String) -> Result<(), Problem> {
        let n = self.native(c, "removeNative")?;
        apart(move || n.remove(&name)).await?
    }

    /// `listTools`: of what the module's `programs` names, the tools this server has and the programs its package
    /// brought for this computer. FFmpeg is the server's own.
    pub(crate) async fn list_tools(&self, c: &Call) -> Result<Tools, Problem> {
        let m = self.module_of(c)?;
        let asked: Vec<String> = m.manifest.permission("programs").map(|p| p.programs.clone()).unwrap_or_default();
        let own = self.transcoding.get().map(|t| t.tools.clone());
        let tools = apart(move || {
            let one = |asked: &String| {
                let Some(name) = asked.strip_prefix("tool:") else {
                    let path = packed(&m, asked)?.to_string_lossy().into_owned();
                    return Some(Tool { name: asked.clone(), version: None, path });
                };
                let (version, path) = match (name, &own) {
                    ("ffmpeg", Some(t)) => (t.version.clone(), t.ffmpeg.clone()),
                    ("ffprobe", Some(t)) => (None, t.ffprobe.clone()),
                    _ => (None, on_path(name)?),
                };
                Some(Tool { name: name.into(), version, path: path.to_string_lossy().into_owned() })
            };
            asked.iter().filter_map(one).collect()
        });
        Ok(Tools { tools: tools.await? })
    }
}
