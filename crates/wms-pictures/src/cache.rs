// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use data_encoding::HEXLOWER;
use sha2::{Digest, Sha256};

use crate::{MAX_PICTURE_BYTES, PictureError, PictureKind, sniff};

/// The prefix of a stored picture's reference: `cache:NAME`, NAME a plain file name in the image cache.
const REFERENCE: &str = "cache:";

/// Splits `cache:NAME` into NAME, which must be one plain file name: no folder, no drive, nothing that climbs out.
pub fn cache_reference(r: &str) -> Result<&str, PictureError> {
    let name = r.strip_prefix(REFERENCE).ok_or(PictureError::BadName)?;
    let plain = !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':', '\0'])
        && !name.starts_with('.');
    if plain { Ok(name) } else { Err(PictureError::BadName) }
}

/// Writes a file in one step: the bytes go to a temporary file beside it, which then takes its name, so a crash or
/// a full disk never leaves a half picture under the real name, and a reader sees the old file or the whole new one.
/// The folder is made if it is not there (a cache folder can be removed while the server runs).
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static COUNTER: Mutex<u64> = Mutex::new(0);
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let n = {
        let mut c = COUNTER.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        *c += 1;
        *c
    };
    // Named like the files it will become, so that one a crash leaves behind is trimmed with them.
    let stem = path.file_name().and_then(|s| s.to_str()).unwrap_or("part");
    let tmp = dir.join(format!("{stem}.{}.{n}.part", std::process::id()));
    let result = (|| {
        let mut f = File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_data()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// The image cache: pictures kept under names that come from what is in them (or from what made them), in one
/// folder. Artwork is never trimmed; only what can be made again is (see [`CacheLimits`]).
#[derive(Clone, Debug)]
pub struct ImageCache {
    dir: PathBuf,
}

/// A picture just kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// The name in the cache.
    pub name: String,
    /// What it is.
    pub kind: PictureKind,
}

impl Stored {
    /// `cache:NAME`, as stored in an item's poster field.
    pub fn reference(&self) -> String {
        format!("{REFERENCE}{}", self.name)
    }
}

impl ImageCache {
    /// A cache in this folder, which is made when first written to.
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    /// The folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where `name` is (or would be).
    pub fn path_of(&self, name: &str) -> Result<PathBuf, PictureError> {
        cache_reference(&format!("{REFERENCE}{name}"))?;
        Ok(self.dir.join(name))
    }

    /// Keeps a picture under a name made from its bytes (SHA-256, cut to 160 bits): the same picture is stored once
    /// however many titles use it. Only a JPEG, PNG, WebP or GIF is kept, by what the bytes are, and at most
    /// [`MAX_PICTURE_BYTES`]. A picture already there is not written again, only marked as used.
    pub fn put(&self, bytes: &[u8]) -> Result<Stored, PictureError> {
        if bytes.len() > MAX_PICTURE_BYTES {
            return Err(PictureError::TooLarge);
        }
        let kind = sniff(bytes).ok_or(PictureError::NotAPicture)?;
        if crate::picture_ext(bytes).is_none() {
            return Err(PictureError::NotAPicture);
        }
        let digest = Sha256::digest(bytes);
        let name = format!("pic-{}{}", HEXLOWER.encode(&digest[..20]), kind.ext());
        let path = self.dir.join(&name);
        if fs::metadata(&path).map(|m| m.len() == bytes.len() as u64).unwrap_or(false) {
            touch(&path);
        } else {
            write_atomic(&path, bytes)?;
        }
        Ok(Stored { name, kind })
    }

    /// Reads a picture by its name, marking it as used.
    pub fn read(&self, name: &str) -> Result<Vec<u8>, PictureError> {
        let path = self.path_of(name)?;
        let b = fs::read(&path)?;
        touch(&path);
        Ok(b)
    }

    /// True when `name` is there and not empty.
    pub fn contains(&self, name: &str) -> bool {
        self.path_of(name).ok().and_then(|p| fs::metadata(p).ok()).is_some_and(|m| m.is_file() && m.len() > 0)
    }

    /// Trims what can be made again to its limits; see [`CacheLimits`]. `cache_dir` is the folder holding
    /// `thumbs`, `stills` and `lists`; this cache's own folder holds the small copies.
    pub fn trim(&self, cache_dir: &Path, limits: &CacheLimits) -> TrimReport {
        let mut r = trim_dir(&cache_dir.join("thumbs"), "", limits.thumbs);
        r.add(trim_dir(&cache_dir.join("stills"), "", limits.stills));
        r.add(trim_dir(&cache_dir.join("lists"), "", limits.lists));
        r.add(trim_dir(&self.dir, crate::thumbs::SMALL_PREFIX, limits.small_copies));
        r
    }
}

/// Marks a file as used now, so trimming (oldest used first) leaves it be. Best effort: a read-only disk just
/// means it ages as if unused.
fn touch(path: &Path) {
    if let Ok(f) = File::options().write(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
}

/// Used when something is read, at most about once an hour, so a hot picture is not rewritten on every request.
pub(crate) fn touch_if_old(path: &Path) {
    let old = fs::metadata(path)
        .and_then(|m| m.modified())
        .map(|t| t.elapsed().unwrap_or_default() > Duration::from_secs(3600))
        .unwrap_or(false);
    if old {
        touch(path);
    }
}

/// The size limits of what is made on demand and could otherwise only grow: a thumbnail stays behind when its file
/// changes or goes. Anything removed is made again if it is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CacheLimits {
    /// `thumbs/`: pictures and video stills made when first asked for. 4 GiB.
    pub thumbs: u64,
    /// `stills/`. 1 GiB.
    pub stills: u64,
    /// `lists/`: lists FFmpeg reads. 64 MiB.
    pub lists: u64,
    /// Small copies of posters and covers, which live among the real artwork, which is never trimmed. 512 MiB.
    pub small_copies: u64,
}

impl Default for CacheLimits {
    fn default() -> Self {
        Self { thumbs: 4 << 30, stills: 1 << 30, lists: 64 << 20, small_copies: 512 << 20 }
    }
}

/// What a trim did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TrimReport {
    /// Files or folders removed.
    pub removed: usize,
    /// Bytes they held.
    pub freed: u64,
}

impl TrimReport {
    fn add(&mut self, o: TrimReport) {
        self.removed += o.removed;
        self.freed += o.freed;
    }
}

/// Removes the least recently used files or folders (the later of when each was written and last read) until what
/// is left in `root` holds no more than `limit` bytes. With a `prefix`, only the entries whose names start with
/// it count and may go. A folder counts as the files directly in it and goes whole.
pub fn trim_dir(root: &Path, prefix: &str, limit: u64) -> TrimReport {
    let Ok(entries) = fs::read_dir(root) else { return TrimReport::default() };
    let mut items: Vec<(PathBuf, u64, SystemTime)> = Vec::new();
    let mut total = 0u64;
    for e in entries.flatten() {
        if !e.file_name().to_string_lossy().starts_with(prefix) {
            continue;
        }
        let Ok(meta) = e.metadata() else { continue };
        let mut size = meta.len();
        if meta.is_dir() {
            size = fs::read_dir(e.path())
                .map(|d| d.flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).sum())
                .unwrap_or(0);
        }
        // Use is the write date: a read moves it forward (`touch_if_old`), and adding to a folder moves the folder's.
        // The file system's access time isn't used: Windows sets it at creation and updates it lazily, and Linux
        // mounts usually keep it only roughly (relatime), so it would let unread pictures outlive read ones.
        let used = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        items.push((e.path(), size, used));
        total += size;
    }
    let mut report = TrimReport::default();
    if total <= limit {
        return report;
    }
    items.sort_by_key(|i| i.2);
    for (path, size, _) in items {
        if total <= limit {
            break;
        }
        let gone = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
        if gone.is_ok() {
            total -= size;
            report.removed += 1;
            report.freed += size;
        }
    }
    report
}

/// Decides when to trim: after a scan, which has just been through the disk anyway, but at most once a day, so a
/// busy library trimming after every scan costs nothing extra.
#[derive(Debug)]
pub struct TrimSchedule {
    every: Duration,
    last: Mutex<Option<SystemTime>>,
}

impl TrimSchedule {
    /// A schedule that allows a trim once in `every`. The first ask is always due.
    pub fn new(every: Duration) -> Self {
        Self { every, last: Mutex::new(None) }
    }

    /// Once a day.
    pub fn daily() -> Self {
        Self::new(Duration::from_secs(24 * 3600))
    }

    /// True when a trim is due at `now`, and counts it as done.
    pub fn due(&self, now: SystemTime) -> bool {
        let mut last = self.last.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let due = last.is_none_or(|t| now.duration_since(t).map(|d| d >= self.every).unwrap_or(false));
        if due {
            *last = Some(now);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::test_pictures::*;

    fn age(path: &Path, by: Duration) {
        let f = File::options().write(true).open(path).unwrap();
        f.set_modified(SystemTime::now() - by).unwrap();
    }

    #[test]
    fn references_are_plain_names() {
        assert_eq!(cache_reference("cache:pic-ab.jpg").unwrap(), "pic-ab.jpg");
        for bad in [
            "pic.jpg",
            "cache:",
            "cache:../x.jpg",
            "cache:a/b.jpg",
            "cache:a\\b.jpg",
            "cache:C:x",
            "cache:..",
            "cache:.hidden",
        ] {
            assert!(cache_reference(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_picture_is_kept_once_under_the_name_of_what_is_in_it() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ImageCache::new(dir.path().join("images"));
        let b = jpeg(40, 30);
        let a = cache.put(&b).unwrap();
        let again = cache.put(&b).unwrap();
        assert_eq!(a, again);
        assert!(a.name.ends_with(".jpg") && cache.contains(&a.name));
        assert_eq!(cache.read(&a.name).unwrap(), b);
        assert_eq!(fs::read_dir(cache.dir()).unwrap().count(), 1);
        assert_eq!(a.reference(), format!("cache:{}", a.name));
        assert_ne!(cache.put(&png_rgba(10, 10, 255)).unwrap().name, a.name);
    }

    #[test]
    fn nothing_but_pictures_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let cache = ImageCache::new(dir.path());
        assert!(matches!(cache.put(b"<html>nope</html>"), Err(PictureError::NotAPicture)));
        assert!(matches!(cache.put(b"BM\x36\0\0\0\0\0\0\0\x36\0\0\0"), Err(PictureError::NotAPicture)));
        assert!(matches!(cache.put(&vec![0xFF; MAX_PICTURE_BYTES + 1]), Err(PictureError::TooLarge)));
        assert!(cache.read("../x").is_err());
    }

    #[test]
    fn a_write_leaves_no_part_file_and_makes_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a").join("b").join("x.jpg");
        write_atomic(&p, b"one").unwrap();
        write_atomic(&p, b"two").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"two");
        assert_eq!(fs::read_dir(p.parent().unwrap()).unwrap().count(), 1);
    }

    /// A folder opened so its dates can be set. Windows opens a folder only with backup semantics, and with write access.
    fn folder_for_dates(d: &Path) -> File {
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            std::fs::OpenOptions::new().write(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(d).unwrap()
        }
        #[cfg(not(windows))]
        File::open(d).unwrap()
    }

    // Ported from the Go test: the oldest folders go first, and only when over the limit.
    #[test]
    fn caches_keep_to_their_limits() {
        let dir = tempfile::tempdir().unwrap();
        let thumbs = dir.path().join("thumbs");
        for (bucket, hours) in [("aa", 3u64), ("bb", 2), ("cc", 1), ("dd", 0)] {
            let d = thumbs.join(bucket);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("x.jpg"), vec![0u8; 1000]).unwrap();
            age(&d.join("x.jpg"), Duration::from_secs(hours * 3600));
            // A folder's own date is when something was last added to it.
            folder_for_dates(&d).set_modified(SystemTime::now() - Duration::from_secs(hours * 3600)).unwrap();
        }
        let there = |b: &str| thumbs.join(b).join("x.jpg").exists();
        let cache = ImageCache::new(dir.path().join("images"));
        let limits = CacheLimits { thumbs: 3000, ..CacheLimits::default() };
        let r = cache.trim(dir.path(), &limits);
        assert_eq!(r, TrimReport { removed: 1, freed: 1000 });
        assert!(!there("aa") && there("bb") && there("cc") && there("dd"));
        // Under the limit: nothing goes.
        assert_eq!(cache.trim(dir.path(), &limits).removed, 0);
    }

    #[test]
    fn a_read_picture_outlives_an_unread_one() {
        let dir = tempfile::tempdir().unwrap();
        for (n, hours) in [("small-old", 5u64), ("small-read", 4), ("small-new", 1), ("art-keep.jpg", 9)] {
            fs::write(dir.path().join(n), vec![0u8; 100]).unwrap();
            age(&dir.path().join(n), Duration::from_secs(hours * 3600));
        }
        touch(&dir.path().join("small-read")); // used just now
        let r = trim_dir(dir.path(), "small-", 200);
        assert_eq!(r.removed, 1);
        assert!(!dir.path().join("small-old").exists());
        assert!(dir.path().join("small-read").exists() && dir.path().join("art-keep.jpg").exists());
    }

    #[test]
    fn trimming_runs_once_a_day() {
        let s = TrimSchedule::daily();
        let t = SystemTime::now();
        assert!(s.due(t));
        assert!(!s.due(t + Duration::from_secs(3600)));
        assert!(s.due(t + Duration::from_secs(24 * 3600)));
    }
}
