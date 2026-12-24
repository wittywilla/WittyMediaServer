// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The parts of a song, wherever they are: uploaded by an administrator (the server's own folder,
//! never beside the media), beside the song (the owner's), made by a separator, or the quick
//! approximate instrumental. In the server's folder each song has its own:
//!
//! ```text
//! <extras>/<id>-<hash of the file's path>/
//!     stems/      uploads: never counted, never removed by the server
//!     separated/  what a separator made (cache)
//!     approx/     the quick instrumental and the whole song beside it (cache)
//! ```

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use wms_media::Tools;
use wms_media::proc::{self, RunOptions};
use wms_scan::music::extras::{MULTITRACK, STEM_EXTS, STEM_NAMES, audio_ext, find_stems, stem_mime, stem_name};
use wms_scan::subtitles::RealFs;

use crate::error::{Error, Result};

/// The largest stem taken, uploaded or made. A lossless five-minute stem is about 50 MB.
pub const MAX_STEM: u64 = 200 << 20;
/// A WAV or FLAC part bigger than this is made into AAC before it is kept.
pub const COMPACT_OVER: u64 = 2 << 20;
/// The folder of uploads.
pub const UPLOADS: &str = "stems";
/// The folder of what a separator made.
pub const SEPARATED: &str = "separated";
/// The folder of the quick version.
pub const APPROX: &str = "approx";
/// The same, made the stronger way.
pub const APPROX_STRONG: &str = "approx-strong";

/// Where a stem came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// An administrator's upload.
    Upload,
    /// Beside the song.
    Beside,
    /// Made by a separator.
    Separated,
    /// FFmpeg's centre-channel removal: not a real stem.
    Approximate,
}

/// One part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stem {
    /// vocals, instrumental, drums, bass, other or multitrack.
    pub name: &'static str,
    /// Its file.
    pub path: PathBuf,
    /// Bytes.
    pub size: u64,
    /// Its type.
    pub mime: &'static str,
    /// Where it came from.
    pub source: Source,
}

/// A song's folder name: its number and a hash of where its file is. A number comes back when the
/// newest item is deleted, so the number alone would hand one song's stems to another.
pub fn item_key(id: i64, path: &Path) -> String {
    let hash = Sha256::digest(path.as_os_str().as_encoded_bytes());
    format!("{id}-{}", hex(&hash[..6]))
}

/// The part a name asks for, when it is one that can be asked for.
pub fn part(name: &str) -> Option<&'static str> {
    STEM_NAMES.iter().copied().chain([MULTITRACK]).find(|n| *n == name)
}

/// An ordinary file (not a link) and its size.
pub(crate) fn plain(path: &Path) -> Option<u64> {
    std::fs::symlink_metadata(path).ok().filter(|m| m.is_file()).map(|m| m.len())
}

/// The first 64 bytes of a file.
fn head(path: &Path) -> Vec<u8> {
    let mut buf = Vec::new();
    if let Ok(f) = File::open(path) {
        let _ = f.take(64).read_to_end(&mut buf);
    }
    buf
}

fn made_part(dir: &Path, name: &'static str, source: Source) -> Option<Stem> {
    STEM_EXTS.iter().find_map(|ext| {
        let path = dir.join(format!("{name}{ext}"));
        let size = plain(&path)?;
        Some(Stem { name, mime: stem_mime(&format!("x{ext}")), path, size, source })
    })
}

/// A song's stems, each once: an upload first, then beside the song, then the separator's, and the
/// quick instrumental only when there is no other. `item_dir` is the song's folder in the server's.
pub fn list(item_dir: &Path, media: &Path) -> Vec<Stem> {
    let mut out: Vec<Stem> = find_stems(&RealFs, media, Some(item_dir))
        .into_iter()
        .map(|s| Stem {
            name: s.name,
            size: s.size,
            mime: s.mime,
            source: if s.uploaded { Source::Upload } else { Source::Beside },
            path: s.path,
        })
        .collect();
    let separated = item_dir.join(SEPARATED);
    for name in STEM_NAMES {
        if !out.iter().any(|s| s.name == name) {
            out.extend(made_part(&separated, name, Source::Separated));
        }
    }
    if !out.iter().any(|s| s.name == "instrumental") {
        out.extend(made_part(&item_dir.join(APPROX), "instrumental", Source::Approximate));
    }
    let order = |n: &str| STEM_NAMES.iter().position(|s| *s == n).unwrap_or(STEM_NAMES.len());
    out.sort_by_key(|s| order(s.name));
    out
}

/// The part a separator's own file name stands for, for tools that don't name files plainly:
/// audio-separator writes `Song_(Vocals)_model.flac`.
fn separator_part(base: &str) -> Option<&'static str> {
    stem_name(base).or_else(|| {
        let rest = &base[base.rfind("_(")? + 2..];
        stem_name(&rest[..rest.find(')')?])
    })
}

/// How much of a separator's output folder is looked at.
const MAX_ENTRIES: usize = 500;

/// Every ordinary file under a folder, a few folders deep, without following links.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut left = vec![(dir.to_path_buf(), 0)];
    let mut seen = 0;
    while let Some((d, depth)) = left.pop() {
        let Ok(rd) = std::fs::read_dir(d) else { continue };
        let mut entries: Vec<_> = rd.take(MAX_ENTRIES).filter_map(|e| e.ok()).collect();
        entries.sort_by_key(std::fs::DirEntry::file_name);
        for e in entries {
            seen += 1;
            if seen > MAX_ENTRIES {
                return out;
            }
            match e.file_type() {
                Ok(t) if t.is_dir() && depth < 4 && !e.file_name().to_string_lossy().starts_with('.') => {
                    left.push((e.path(), depth + 1));
                }
                Ok(t) if t.is_file() => out.push(e.path()),
                _ => {}
            }
        }
    }
    out
}

/// Finds the parts a separator wrote under `work`, however deep (some write
/// `<model>/<song>/vocals.wav`, Spleeter `<song>/accompaniment.wav`), and moves each into `dst` as
/// `<part>.<type>`: only files whose first bytes are audio, of at most [`MAX_STEM`], named for a
/// part. The type in the name is what the bytes say, not what the separator called the file.
pub fn collect(work: &Path, dst: &Path) -> Result<Vec<&'static str>> {
    let mut parts: Vec<(&'static str, PathBuf, &'static str)> = Vec::new();
    for path in files_under(work) {
        let base = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(name) = separator_part(&base).filter(|n| *n != MULTITRACK) else { continue };
        if parts.iter().any(|p| p.0 == name) || !plain(&path).is_some_and(|n| n > 0 && n <= MAX_STEM) {
            continue;
        }
        if let Some(ext) = audio_ext(&head(&path)) {
            parts.push((name, path, ext));
        }
    }
    if parts.is_empty() {
        return Err(Error::Song(
            "the separator finished but wrote no parts this server knows: it looks for vocals, no_vocals or \
             accompaniment, drums, bass and other"
                .into(),
        ));
    }
    std::fs::create_dir_all(dst)?;
    let mut kept = Vec::new();
    for (name, path, ext) in parts {
        remove_part(dst, name)?; // one file for a part: an earlier one of another type goes
        let to = dst.join(format!("{name}{ext}"));
        if std::fs::rename(&path, &to).is_err() {
            // Another disk.
            let partial = dst.join(format!(".{name}.part"));
            std::fs::copy(&path, &partial)?;
            std::fs::rename(&partial, &to)?;
        }
        kept.push(name);
    }
    kept.sort_by_key(|n| STEM_NAMES.iter().position(|s| s == n));
    Ok(kept)
}

/// Removes every file of one part in a folder. Says whether there was one.
fn remove_part(dir: &Path, name: &str) -> std::io::Result<bool> {
    let names: Vec<String> = if name == MULTITRACK {
        vec![format!("{MULTITRACK}.stem.mp4")]
    } else {
        STEM_EXTS.iter().map(|ext| format!("{name}{ext}")).collect()
    };
    let mut any = false;
    for file in names {
        let path = dir.join(file);
        if plain(&path).is_some() {
            std::fs::remove_file(path)?;
            any = true;
        }
    }
    Ok(any)
}

/// Removes an uploaded part. Only uploads can be removed; what is beside the media is the owner's.
pub fn remove_upload(item_dir: &Path, name: &str) -> Result<bool> {
    let name = part(name).ok_or(Error::BadName)?;
    let removed = remove_part(&item_dir.join(UPLOADS), name)?;
    crate::keep::tidy(item_dir);
    Ok(removed)
}

/// Makes the big WAV and FLAC files a separator wrote into AAC: four parts at 50 MB each are more
/// than a phone should download to sing one song. A file that can't be converted stays as it is.
pub async fn compact(tools: &Tools, work: &Path) {
    let dir = work.to_path_buf();
    let Ok(files) = tokio::task::spawn_blocking(move || files_under(&dir)).await else { return };
    for src in files {
        let big = plain(&src).is_some_and(|n| n > COMPACT_OVER);
        let lossless = src.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav") || e.eq_ignore_ascii_case("flac"));
        if !big || !lossless {
            continue;
        }
        let out = src.with_extension("m4a");
        let mut args = proc::args(["-v", "error", "-nostdin", "-y", "-threads", "1"]);
        args.extend(wms_media::file_input(&src));
        args.extend(proc::args(["-map", "0:a:0", "-vn", "-sn", "-dn", "-map_metadata", "-1"]));
        args.extend(proc::args(["-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", "-f", "mp4"]));
        args.push(out.clone().into());
        let opts = RunOptions { low_priority: true, timeout: Some(Duration::from_secs(600)), ..RunOptions::default() };
        let done = proc::run_checked(&tools.ffmpeg, &args, &opts).await;
        let good = done.is_ok() && plain(&out).is_some_and(|n| n > 0);
        let gone = if good { &src } else { &out };
        let _ = tokio::fs::remove_file(gone).await;
    }
}

/// An upload being written: to a temporary file beside where it goes, renamed over it at the end, so
/// a reader never sees half a file and a link planted there is replaced, not written through.
pub struct Upload {
    name: &'static str,
    dir: PathBuf,
    partial: PathBuf,
    file: tokio::fs::File,
    head: Vec<u8>,
    size: u64,
    kept: bool,
    /// The song's file, noted beside the upload once it is in place.
    media: Option<PathBuf>,
}

impl Upload {
    /// Starts an upload of one part into a song's folder.
    pub async fn begin(item_dir: &Path, name: &str) -> Result<Upload> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = part(name).ok_or(Error::BadName)?;
        let dir = item_dir.join(UPLOADS);
        tokio::fs::create_dir_all(&dir).await?;
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let partial = dir.join(format!(".upload-{}-{n}.tmp", std::process::id()));
        let file = tokio::fs::File::create(&partial).await?;
        Ok(Upload { name, dir, partial, file, head: Vec::new(), size: 0, kept: false, media: None })
    }

    /// Notes, once the upload is in place, which file of the song it was made for.
    pub(crate) fn made_for(mut self, media: &Path) -> Upload {
        self.media = Some(media.to_owned());
        self
    }

    /// The type the first bytes say it is.
    fn kind(&self) -> Result<&'static str> {
        let ext = audio_ext(&self.head).ok_or(Error::BadType)?;
        match (self.name == MULTITRACK, ext) {
            (true, ".m4a") => Ok(".stem.mp4"),
            (true, _) => Err(Error::BadType),
            (false, ext) => Ok(ext),
        }
    }

    /// Takes the next piece. Refuses past 200 MiB, and a file that isn't audio as soon as that shows.
    pub async fn write(&mut self, piece: &[u8]) -> Result<()> {
        self.size += piece.len() as u64;
        if self.size > MAX_STEM {
            return Err(Error::TooBig);
        }
        if self.head.len() < 64 {
            self.head.extend_from_slice(&piece[..piece.len().min(64 - self.head.len())]);
            if self.head.len() >= 64 {
                self.kind()?;
            }
        }
        self.file.write_all(piece).await?;
        Ok(())
    }

    /// Puts it in place, instead of any earlier upload of that part.
    pub async fn finish(mut self) -> Result<Stem> {
        let ext = self.kind()?;
        self.file.sync_all().await?;
        remove_part(&self.dir, self.name)?;
        let path = self.dir.join(format!("{}{ext}", self.name));
        tokio::fs::rename(&self.partial, &path).await?;
        self.kept = true;
        if let (Some(media), Some(item_dir)) = (&self.media, self.dir.parent()) {
            crate::keep::record(item_dir, media)?;
        }
        let mime = stem_mime(&path.to_string_lossy());
        Ok(Stem { name: self.name, path, size: self.size, mime, source: Source::Upload })
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        if !self.kept {
            let _ = std::fs::remove_file(&self.partial);
        }
    }
}

/// Bytes as hexadecimal.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
