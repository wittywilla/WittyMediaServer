// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files on disk: reading within the limit, writing in one step, where a video's file goes, unpacking to a folder and
//! packing one again.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Cursor, Read, Write};
use std::path::{Path, PathBuf};

use witty_format::archive::cleaned_member;
use witty_format::limits::{MAX_FILE, MAX_IMAGE, MAX_MEMBERS, MAX_UNPACKED};
use witty_format::names::valid_member_name;
use witty_format::{MANIFEST, Package, WITTYAUDIO, WITTYINFO};

/// The variable that names the author of a file that has none.
pub const AUTHOR_ENV: &str = "WITTYINFO_AUTHOR";

/// Why a file on disk couldn't be read, written or unpacked.
#[derive(Debug, thiserror::Error)]
pub enum FileError {
    /// The file system said no.
    #[error("{}: {source}", path.display())]
    Io {
        /// What was being used.
        path: PathBuf,
        /// What happened.
        source: io::Error,
    },
    /// The file, or what was to be written, isn't usable.
    #[error(transparent)]
    Info(#[from] witty_format::Error),
    /// Anything else, in words.
    #[error("{0}")]
    Said(String),
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> FileError {
    let path = path.to_path_buf();
    move |source| FileError::Io { path, source }
}

/// Reads an ordinary file of at most `limit` bytes.
pub fn read_bytes(path: &Path, limit: u64) -> Result<Vec<u8>, FileError> {
    let large = || FileError::Said(format!("{} is larger than {} MB", path.display(), limit >> 20));
    // Looked at before opening: opening a pipe would wait for ever.
    let meta = fs::metadata(path).map_err(at(path))?;
    if !meta.is_file() {
        return Err(FileError::Said(format!("{} isn't an ordinary file", path.display())));
    }
    if meta.len() > limit {
        return Err(large());
    }
    let mut out = Vec::with_capacity(usize::try_from(meta.len() + 1).unwrap_or(0));
    File::open(path).map_err(at(path))?.take(limit + 1).read_to_end(&mut out).map_err(at(path))?;
    if out.len() as u64 > limit {
        return Err(large());
    }
    Ok(out)
}

/// Reads a `.wittyinfo` or `.wittyaudio`. A wrong entry is set aside and listed in its report; a file that can't be
/// read at all is refused.
pub fn read_info(path: &Path) -> Result<Package, FileError> {
    Ok(Package::load(&read_bytes(path, MAX_FILE)?)?)
}

/// Writes a file in one step, through a temporary file beside it: a failure never damages the old one.
pub fn write_atomic(path: &Path, data: &[u8]) -> Result<(), FileError> {
    let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut tmp = tempfile::Builder::new().prefix(".wittyinfo-").suffix(".tmp").tempfile_in(dir).map_err(at(dir))?;
    tmp.write_all(data).map_err(at(path))?;
    tmp.as_file().sync_all().map_err(at(path))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // The old file's permissions, or those of an ordinary new file (a temporary file is private).
        let mode = fs::metadata(path).map_or_else(|_| fs::Permissions::from_mode(0o644), |m| m.permissions());
        tmp.as_file().set_permissions(mode).map_err(at(path))?;
    }
    tmp.persist(path).map_err(|e| at(path)(e.error))?;
    Ok(())
}

/// Stamps a file with who saved it, checks it and writes it.
pub fn write_info(path: &Path, x: &mut Package, author: Option<&str>) -> Result<(), FileError> {
    let env = std::env::var(AUTHOR_ENV).ok();
    let named = x
        .doc
        .get("/record/makers")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|l| l.iter().any(|m| m.get("kind").and_then(serde_json::Value::as_str) == Some("person")));
    let author = author.filter(|a| !a.is_empty()).or_else(|| env.as_deref().filter(|_| !named)).unwrap_or("");
    let now = witty_format::record::now();
    x.stamp(author, "wittyinfo", env!("CARGO_PKG_VERSION"), &now)?;
    write_atomic(path, &x.to_bytes_at(&now)?)
}

/// Whether a path names a `.wittyinfo` or `.wittyaudio` rather than a video.
pub fn is_info_path(path: &Path) -> bool {
    let low = path.to_string_lossy().to_ascii_lowercase();
    low.ends_with(WITTYINFO.extension) || low.ends_with(WITTYAUDIO.extension)
}

/// Whether a file name's extension is one of music's.
pub fn is_song(path: &Path) -> bool {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    ["mp3", "flac", "m4a", "m4b", "aac", "ogg", "opus", "wav", "wma", "aiff", "alac"].contains(&ext.as_str())
}

/// Where a video's or song's file goes: its name with the extension changed, or added for a disc folder.
pub fn sidecar_for(media: &Path) -> PathBuf {
    let ext = if is_song(media) && !media.is_dir() { WITTYAUDIO.extension } else { WITTYINFO.extension };
    // "Folder/" is the folder's own name.
    let clean: PathBuf = media.components().collect();
    let stem = if clean.is_dir() { None } else { clean.file_stem() };
    let mut name = stem.or(clean.file_name()).map(std::ffi::OsStr::to_os_string).unwrap_or_default();
    name.push(ext);
    clean.with_file_name(name)
}

/// Names Windows takes for devices, or writes as another name than the one given.
fn portable(name: &str) -> bool {
    name.split('/').all(|part| {
        let base = part.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        let numbered = |p: &str| base.strip_prefix(p).is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit());
        !part.ends_with(['.', ' '])
            && !matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            && !numbered("COM")
            && !numbered("LPT")
    })
}

/// Unpacks into a folder that is new or empty, and gives the number of files written. Nothing is written outside it.
pub fn unpack(x: &Package, dir: &Path) -> Result<usize, FileError> {
    let manifest = serde_json::to_vec_pretty(&x.doc.manifest).map_err(|e| FileError::Said(e.to_string()))?;
    let members: Vec<(&str, &[u8])> = std::iter::once((MANIFEST, manifest.as_slice()))
        .chain(x.files.iter().map(|(n, d)| (n.as_str(), d.as_slice())))
        .collect();
    // All the names are looked at before anything is written.
    for (name, _) in &members {
        if !valid_member_name(name) || !portable(name) {
            return Err(FileError::Said(format!("{name:?} can't be written safely as a file's name")));
        }
    }
    match fs::read_dir(dir) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                return Err(FileError::Said(format!("{} isn't empty", dir.display())));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => fs::create_dir_all(dir).map_err(at(dir))?,
        Err(e) => return Err(at(dir)(e)),
    }
    for (name, data) in &members {
        let mut path = dir.to_path_buf();
        let mut parts = name.split('/').peekable();
        while let Some(part) = parts.next() {
            path.push(part);
            if parts.peek().is_none() {
                break;
            }
            match fs::create_dir(&path) {
                Ok(()) => {}
                // Made by an earlier member; a link put there in the meantime is not followed.
                Err(e)
                    if e.kind() == io::ErrorKind::AlreadyExists
                        && fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir()) => {}
                Err(e) => return Err(at(&path)(e)),
            }
        }
        // create_new fails on anything already there, links included.
        let mut f = OpenOptions::new().write(true).create_new(true).open(&path).map_err(at(&path))?;
        f.write_all(data).map_err(at(&path))?;
    }
    Ok(members.len())
}

fn walk(dir: &Path, under: &str, files: &mut Vec<(String, Vec<u8>)>, total: &mut u64) -> Result<(), FileError> {
    let mut entries = fs::read_dir(dir).map_err(at(dir))?.collect::<io::Result<Vec<_>>>().map_err(at(dir))?;
    entries.sort_by_key(fs::DirEntry::file_name);
    for e in entries {
        let file_name = e.file_name();
        let name = format!("{under}{}", file_name.to_string_lossy());
        // macOS leaves these in any folder it has shown.
        if file_name == ".DS_Store" {
            continue;
        }
        let kind = e.file_type().map_err(at(&e.path()))?;
        if !kind.is_dir() && !kind.is_file() {
            return Err(FileError::Said(format!("{name} isn't an ordinary file")));
        }
        if file_name.to_str().is_none() || !valid_member_name(&name) {
            return Err(FileError::Said(format!(
                "{name}: a name can hold letters, digits, space and . _ - only, three folders deep at most"
            )));
        }
        if kind.is_dir() {
            walk(&e.path(), &format!("{name}/"), files, total)?;
            continue;
        }
        if files.len() >= MAX_MEMBERS {
            return Err(FileError::Said(format!("the folder holds more than {MAX_MEMBERS} files")));
        }
        let data = read_bytes(&e.path(), MAX_IMAGE)?;
        *total += data.len() as u64;
        if *total > MAX_UNPACKED {
            return Err(FileError::Said(format!("the folder holds more than {} MB", MAX_UNPACKED >> 20)));
        }
        files.push((name, data));
    }
    Ok(())
}

/// Reads a folder that was unpacked (and maybe changed) as a file. Anything wrong in it refuses it.
pub fn read_folder(dir: &Path) -> Result<Package, FileError> {
    let mut files = Vec::new();
    walk(dir, "", &mut files, &mut 0)?;
    let Some(i) = files.iter().position(|(n, _)| n == MANIFEST) else {
        return Err(FileError::Said(format!("{} has no {MANIFEST}", dir.display())));
    };
    let manifest = files.swap_remove(i);
    // Every member is checked here, including ones packing would drop, and pictures lose what a camera wrote in them.
    for (name, data) in &mut files {
        *data = cleaned_member(name, std::mem::take(data))?;
    }
    // A signature is for the file as it was before it was unpacked.
    files.retain(|(name, _)| name != "signature.json");
    let zipped = zip_up(std::iter::once(&manifest).chain(&files))
        .map_err(|e| FileError::Said(format!("the folder can't be packed: {e}")))?;
    let x = Package::load(&zipped)?;
    if !x.doc.report.problems.is_empty() {
        return Err(witty_format::Error(x.doc.report.problems.clone()).into());
    }
    Ok(x)
}

/// An archive of these members, stored as they are.
fn zip_up<'a>(members: impl Iterator<Item = &'a (String, Vec<u8>)>) -> zip::result::ZipResult<Vec<u8>> {
    let mut z = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, data) in members {
        z.start_file(name.as_str(), options)?;
        z.write_all(data)?;
    }
    Ok(z.finish()?.into_inner())
}
