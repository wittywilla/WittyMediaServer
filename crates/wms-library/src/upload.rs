// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Pictures and videos people send into a photo or short library (RT2-015).
//!
//! They are kept in the library's first folder, under `Uploads/<name> (<account>)/<year-month>/`. A file never takes
//! the place of another, and is written beside its last place first, so a scan never sees half of one. Then a scan of
//! just that folder finds it.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime},
};

use tokio::io::AsyncWriteExt;
use wms_scan::names::{FileClass, classify};

use crate::{Error, Library, Scanner, Scope, Started};

/// The room uploads leave on a disk: the server's database may be on it, and stops when it is full.
pub const UPLOAD_FREE_FLOOR: u64 = 2 << 30;
/// How often the room on the disk is looked at again while a file comes in.
const LOOK_EVERY: u64 = 64 << 20;
/// How much of a file says what it is.
const HEAD: usize = 4096;
/// What a file is called while it comes in. A scan reads nothing whose name starts with a dot.
const PART: &str = ".upload-";
/// After how long a file that never finished is somebody's stopped upload.
const STOPPED: Duration = Duration::from_secs(24 * 60 * 60);
/// How long a scan waits after a file, as more often follow.
const SETTLE: Duration = Duration::from_millis(500);

/// Why a file wasn't kept.
#[derive(Debug, thiserror::Error)]
pub enum UploadError {
    /// The library can't take files, or isn't there.
    #[error(transparent)]
    Library(#[from] Error),
    /// It isn't a file this library takes.
    #[error("{0}")]
    Refused(&'static str),
    /// The disk is nearly full.
    #[error("the disk this library is on is nearly full")]
    DiskFull,
    /// This account has sent as much as it may.
    #[error("this account has used all the room it has for uploads")]
    AccountFull,
    /// The disk failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Who sends a file, and how much they may.
#[derive(Debug, Clone)]
pub struct Sender {
    /// Their account.
    pub account: i64,
    /// Its name.
    pub name: String,
    /// The most their uploads may take in all, in bytes. `None` for no limit.
    pub room: Option<u64>,
    /// Asks how many bytes are free on the disk of a folder. `None` when that can't be told.
    pub free: fn(&Path) -> Option<u64>,
}

impl Sender {
    fn full(&self, folder: &Path) -> bool {
        (self.free)(folder).is_some_and(|free| free <= UPLOAD_FREE_FLOOR)
    }
}

/// A file on its way in. Dropped before [`Incoming::finish`], nothing of it stays.
#[derive(Debug)]
pub struct Incoming {
    file: tokio::fs::File,
    part: tempfile::TempPath,
    folder: PathBuf,
    name: String,
    videos_only: bool,
    head: Vec<u8>,
    written: u64,
    looked: u64,
    used: u64,
    from: Sender,
    roots: Vec<PathBuf>,
}

/// Scans that wait for uploads to settle, by library.
#[derive(Debug, Default)]
pub(crate) struct Waiting(Mutex<HashMap<i64, Vec<Scope>>>);

impl Library {
    /// Starts taking a file into a library. The caller has made sure that the sender may see the library.
    pub async fn begin_upload(&self, library: i64, name: &str, from: Sender) -> Result<Incoming, UploadError> {
        let lib = self.core.library_for_server(library).await.map_err(|_| Error::NotFound)?;
        let videos_only = lib.kind == wms_core::LibraryKind::Shorts;
        if !takes(lib.kind) {
            return Err(Error::Conflict("Files can be sent into photo and short libraries only.".into()).into());
        }
        if self.switches(library).await?.read_only {
            return Err(Error::Conflict("This library is read-only.".into()).into());
        }
        let Some(root) = lib.folders.first().map(PathBuf::from) else {
            return Err(Error::Conflict("This library has no folder to keep files in.".into()).into());
        };
        // The endings FFmpeg was last found to read count here as they do in a scan.
        self.db.read(crate::scan::learn_kept).await?;
        let name = file_name(name).ok_or(UploadError::Refused("The file needs a name that ends in its kind."))?;
        match classify(&name) {
            FileClass::Video => {}
            FileClass::Photo if videos_only => return Err(UploadError::Refused("This library takes videos.")),
            // A drawing in SVG can hold a program.
            FileClass::Photo if ![".svg", ".svgz"].iter().any(|k| name.to_ascii_lowercase().ends_with(k)) => {}
            _ => return Err(UploadError::Refused("This library takes pictures and videos.")),
        }
        let all = self.core.libraries_for_server().await.map_err(|_| Error::NotFound)?;
        let roots: Vec<PathBuf> =
            all.iter().filter(|l| takes(l.kind)).filter_map(|l| l.folders.first().map(PathBuf::from)).collect();
        let made = tokio::task::spawn_blocking(move || {
            let mut roots = roots;
            roots.sort();
            roots.dedup();
            let used = if from.room.is_some() { sent(&roots, from.account) } else { 0 };
            if from.room.is_some_and(|room| used >= room) {
                return Err(UploadError::AccountFull);
            }
            if from.full(&root) {
                return Err(UploadError::DiskFull);
            }
            let own = own_folder(&root, from.account).unwrap_or_else(|| {
                let name = wms_scan::sidecars::clean::safe_name(&from.name);
                root.join(FOLDER).join(format!("{name} ({})", from.account))
            });
            let folder = own.join(jiff::ZonedDateTime::now().strftime("%Y-%m").to_string());
            std::fs::create_dir_all(&folder)?;
            // A link in the library must not lead a file out of it.
            if !std::fs::canonicalize(&folder)?.starts_with(std::fs::canonicalize(&root)?) {
                return Err(UploadError::Refused("The uploads folder leads out of the library."));
            }
            sweep(&folder);
            let part = tempfile::Builder::new().prefix(PART).suffix(".part").tempfile_in(&folder)?;
            // The temporary file is the server's alone; what is kept is like any other file made there.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                part.as_file().set_permissions(std::fs::Permissions::from_mode(0o644))?;
            }
            Ok((part.into_parts(), folder, used, from, roots))
        });
        let ((file, part), folder, used, from, roots) = made.await.map_err(std::io::Error::other)??;
        Ok(Incoming {
            file: tokio::fs::File::from_std(file),
            part,
            folder,
            name,
            videos_only,
            head: Vec::new(),
            written: 0,
            looked: 0,
            used,
            from,
            roots,
        })
    }

    /// Has a scan find a file that was kept, once no more have come for a moment.
    pub fn uploaded(&self, scanner: &Scanner, library: i64, file: &Path) {
        let Some(folder) = file.parent() else { return };
        let scope = Scope::Files(folder.to_owned());
        {
            let mut waiting = self.uploads.0.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(scopes) = waiting.get_mut(&library) {
                if !scopes.contains(&scope) {
                    scopes.push(scope);
                }
                return;
            }
            waiting.insert(library, vec![scope]);
        }
        let (uploads, scanner) = (self.uploads.clone(), scanner.clone());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(SETTLE).await;
                if scanner.running(library) {
                    continue; // it may have passed the folder already
                }
                let take = || uploads.0.lock().unwrap_or_else(PoisonError::into_inner);
                let scopes = take().get(&library).cloned().unwrap_or_default();
                match scanner.start_in(library, scopes.clone()).await {
                    Ok(Started::AlreadyRunning) => continue,
                    Ok(_) => {}
                    Err(error) => tracing::warn!(library, %error, "the uploads weren't scanned"),
                }
                // What came while it started is for the next turn.
                let mut waiting = take();
                let Some(left) = waiting.get_mut(&library) else { return };
                left.retain(|s| !scopes.contains(s));
                if left.is_empty() {
                    waiting.remove(&library);
                    return;
                }
            }
        });
    }
}

impl Incoming {
    /// Writes the next piece.
    pub async fn write(&mut self, piece: &[u8]) -> Result<(), UploadError> {
        if self.head.len() < HEAD {
            self.head.extend_from_slice(&piece[..piece.len().min(HEAD - self.head.len())]);
            if self.head.len() == HEAD {
                self.check()?;
            }
        }
        self.written += piece.len() as u64;
        if self.from.room.is_some_and(|room| self.used + self.written > room) {
            return Err(UploadError::AccountFull);
        }
        if self.written - self.looked >= LOOK_EVERY {
            self.looked = self.written;
            if self.from.full(&self.folder) {
                return Err(UploadError::DiskFull);
            }
        }
        Ok(self.file.write_all(piece).await?)
    }

    /// Whether its first bytes are those of what its name says, as a name proves nothing.
    fn check(&self) -> Result<(), UploadError> {
        let video = wms_media::sniff::sniff_video(&self.head);
        if video || (!self.videos_only && is_picture(&self.head)) {
            Ok(())
        } else if self.videos_only {
            Err(UploadError::Refused("What is in the file isn't a video."))
        } else {
            Err(UploadError::Refused("What is in the file isn't a picture or video."))
        }
    }

    /// Keeps the whole file, under its own name or the next one that is free. Answers where.
    pub async fn finish(self) -> Result<PathBuf, UploadError> {
        if self.head.len() < HEAD {
            self.check()?;
        }
        self.file.sync_all().await?;
        drop(self.file.into_std().await); // Windows moves no file that is open
        let kept = tokio::task::spawn_blocking(move || {
            // Several at once each looked before the others were there.
            if self.from.room.is_some_and(|room| sent(&self.roots, self.from.account) > room) {
                return Err(UploadError::AccountFull);
            }
            let (stem, kind) = self.name.rsplit_once('.').unwrap_or((&self.name, ""));
            let mut part = self.part;
            for n in 1..=9999 {
                let name = if n == 1 { self.name.clone() } else { format!("{stem} ({n}).{kind}") };
                let to = self.folder.join(name);
                match part.persist_noclobber(&to) {
                    Ok(()) => return Ok(to),
                    Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => part = e.path,
                    Err(e) => return Err(e.error.into()),
                }
            }
            Err(UploadError::Refused("There are too many files of this name."))
        });
        kept.await.map_err(std::io::Error::other)?
    }
}

/// The folder of uploads in a library's own.
const FOLDER: &str = "Uploads";

fn takes(kind: wms_core::LibraryKind) -> bool {
    matches!(kind, wms_core::LibraryKind::Photos | wms_core::LibraryKind::Shorts)
}

/// Where an account's uploads are in a library, whatever the account was called when it first sent one.
pub(crate) fn own_folder(root: &Path, account: i64) -> Option<PathBuf> {
    let ending = format!(" ({account})");
    let mut all = std::fs::read_dir(root.join(FOLDER)).ok()?.flatten();
    all.find(|e| e.file_name().to_string_lossy().ends_with(&ending) && e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
}

/// What a folder's files take. Links aren't followed.
fn size_of(folder: &Path) -> u64 {
    let (mut size, mut folders) = (0, vec![folder.to_owned()]);
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            match entry.metadata() {
                Ok(m) if m.is_dir() => folders.push(entry.path()),
                Ok(m) if m.is_file() => size += m.len(),
                _ => {}
            }
        }
    }
    size
}

/// What an account's uploads take in all, with those still coming in.
fn sent(roots: &[PathBuf], account: i64) -> u64 {
    roots.iter().filter_map(|r| own_folder(r, account)).map(|f| size_of(&f)).sum()
}

/// Removes what a server that stopped left of a file that was coming in.
fn sweep(folder: &Path) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let old = || {
            let changed = entry.metadata().and_then(|m| m.modified()).unwrap_or_else(|_| SystemTime::now());
            changed.elapsed().is_ok_and(|e| e > STOPPED)
        };
        if entry.file_name().to_string_lossy().starts_with(PART) && old() {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// A name for the file from the one it was sent with: only its last part, legal on every system. `None` without a kind.
fn file_name(sent: &str) -> Option<String> {
    let last = sent.rsplit(['/', '\\']).next().unwrap_or_default();
    let (stem, kind) = last.rsplit_once('.')?;
    let plain = (1..=8).contains(&kind.len()) && kind.bytes().all(|b| b.is_ascii_alphanumeric());
    if !plain || stem.trim().is_empty() {
        return None;
    }
    // A CUE sheet's tracks are told apart by this in a path.
    let stem = wms_scan::sidecars::clean::safe_name(&stem.replace("#track=", " "));
    Some(format!("{stem}.{kind}"))
}

/// Whether these are the first bytes of a picture of a kind a photo library shows.
pub(crate) fn is_picture(b: &[u8]) -> bool {
    const STARTS: [&[u8]; 24] = [
        &[0xFF, 0xD8, 0xFF],
        b"\x89PNG\r\n\x1a\n",
        b"GIF87a",
        b"GIF89a",
        b"BM",
        // TIFF, and the camera files made like it.
        b"II*\0",
        b"MM\0*",
        b"IIRO",
        b"IIRS",
        b"IIU\0",
        b"FUJIFILMCCD-RAW",
        b"FOVb",
        b"\0MRM",
        b"8BPS",
        b"qoif",
        b"DDS ",
        b"#?RADIANCE",
        b"\x76\x2F\x31\x01",
        // JPEG 2000 and JPEG XL.
        b"\0\0\0\x0CjP  ",
        &[0xFF, 0x4F, 0xFF, 0x51],
        b"\0\0\0\x0CJXL ",
        &[0xFF, 0x0A],
        // Canon's older files.
        b"II\x1A\0\0\0HEAPCCDR",
        &[0x01, 0xDA],
    ];
    if STARTS.iter().any(|s| b.starts_with(s)) || (b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP")) {
        return true;
    }
    // Netpbm: P1 to P7, and white space.
    if matches!(b, [b'P', b'1'..=b'7', c, ..] if c.is_ascii_whitespace()) {
        return true;
    }
    // HEIC, AVIF and Canon's newer files: boxes as in a video, of a brand that is a picture.
    let brands = [&b"heic"[..], b"heix", b"heim", b"heis", b"hevc", b"mif1", b"msf1", b"avif", b"avis", b"crx "];
    b.get(4..8) == Some(b"ftyp") && b.get(8..12).is_some_and(|brand| brands.contains(&brand))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_only_its_last_part_and_legal() {
        assert_eq!(file_name("../../../escape.jpg").as_deref(), Some("escape.jpg"));
        assert_eq!(file_name("C:\\Users\\me\\a:b.JPG").as_deref(), Some("a b.JPG"));
        assert_eq!(file_name("CON.png").as_deref(), Some("_CON.png"));
        for bad in ["", "noending", ".jpg", "a.", "a.j/pg", "dir/", "a.jpg:x"] {
            assert_eq!(file_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn pictures_are_known_by_their_first_bytes() {
        for picture in [&b"\xFF\xD8\xFF\xE0"[..], b"\0\0\0\x18ftypheic\0\0", b"RIFF....WEBPVP8 ", b"P6\n2 2\n"] {
            assert!(is_picture(picture), "{picture:?}");
        }
        for other in [&b"<svg xmlns="[..], b"<html>", b"MZ\x90\0", b"RIFF....WAVE", b"", b"\0\0\0\x18ftypisom"] {
            assert!(!is_picture(other), "{other:?}");
        }
    }
}
