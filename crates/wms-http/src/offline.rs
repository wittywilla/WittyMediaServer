// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Copies of titles for keeping on a device. They are made one at a time, at low priority, by FFmpeg, as MP4 files in a
//! folder of their own: picture and sound for what is watched, sound only for what is heard. The folder is kept under a size the settings give: when it is over, the copies not used for the
//! longest go first. With nothing asked for nothing runs at all: the worker ends when the queue is empty.

use std::{
    collections::VecDeque,
    ffi::OsString,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, Mutex, OnceLock, PoisonError,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use tokio::io::{AsyncBufReadExt, BufReader};
use wms_core::{Change, Core};
use wms_library::Library;
use wms_media::{Child, Tools};
use wms_words::isolate;

/// How long a copy may be kept on a device before it must be renewed.
pub const LICENCE: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// How often a copy being made is looked at again, to see that somebody may still keep it.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// The sound of every copy, in kbit/s.
const AUDIO_KBPS: u32 = 128;

/// A copy somebody asked for.
#[derive(Debug, Clone)]
pub struct Job {
    /// Who is waiting for it, to be told when it is ready.
    pub accounts: Vec<i64>,
    /// The title.
    pub item: i64,
    /// The size, as getOfflineSizes names it.
    pub quality: String,
    /// The file it is made from.
    pub source: PathBuf,
    /// The title's length in seconds, to tell how far along it is.
    pub runtime: f64,
    /// The text subtitles to keep, as the file numbers its streams.
    pub subtitles: Vec<u32>,
    /// The tallest picture, in lines.
    pub height: u32,
    /// Picture and sound together, in kbit/s.
    pub kbps: u32,
    /// Set for a song, a chapter or an episode that is only heard: the copy is sound, at `kbps`.
    pub sound: Option<Sound>,
}

/// What a copy of something that is only heard keeps.
#[derive(Debug, Clone, Default)]
pub struct Sound {
    /// The stream that is the cover, and whether an MP4 takes it as it is.
    pub cover: Option<(u32, bool)>,
    /// The file keeps its tags on the sound itself (Ogg), not on the file.
    pub tags_on_stream: bool,
    /// The sound has more than two channels.
    pub down_mix: bool,
}

/// Where a copy is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Where {
    /// Nobody asked, or it was made and trimmed away.
    Nowhere,
    /// Waiting for its turn; 1 is next.
    Queued(u32),
    /// Being made; how far, from 0 to 1.
    Making(f64),
    /// Made, with this many bytes.
    Ready(u64),
}

#[derive(Default)]
struct State {
    queue: VecDeque<Job>,
    running: Option<(i64, String, Arc<AtomicU32>)>,
    working: bool,
}

/// What makes the copies.
pub struct Offline {
    dir: PathBuf,
    core: Core,
    library: Library,
    tools: Option<Tools>,
    state: Mutex<State>,
    /// How often a copy being made is looked at again.
    look_again_ms: AtomicU64,
    /// Where those who wait for a copy are told that it is ready.
    notes: OnceLock<wms_notify::Notifications>,
}

impl Offline {
    /// Copies are kept in `dir`, made with `tools` when there are any.
    pub fn new(core: Core, library: Library, tools: Option<Tools>, dir: PathBuf) -> Offline {
        Offline {
            dir,
            core,
            library,
            tools,
            state: Mutex::default(),
            look_again_ms: AtomicU64::new(LOOK_AGAIN.as_millis() as u64),
            notes: OnceLock::new(),
        }
    }

    /// Says where people are told that a copy is ready. The first one given stays.
    pub fn give_notes(&self, notes: wms_notify::Notifications) {
        let _ = self.notes.set(notes);
    }

    /// Tells those who may still have it that a copy is ready, or that it couldn't be made.
    async fn tell_of(&self, job: &Job, ready: bool) {
        let Some(notes) = self.notes.get() else { return };
        let to = self.allowed(job).await;
        let Ok(title) = self.library.title_of(job.item).await else { return };
        let name = isolate(&title);
        let words = if ready { format!("{name} is ready to download") } else { format!("{name} couldn't be prepared") };
        let mut note = wms_notify::Note::new(wms_notify::Kind::Downloads, words);
        note.item = job.item;
        note.link = format!("/item/{}", job.item);
        if let Err(error) = notes.send(&to, note, "").await {
            tracing::warn!(item = job.item, %error, "people couldn't be told of a copy for their device");
        }
    }

    /// Looks at a copy being made this often, in place of every 5 seconds.
    pub fn look_every(&self, every: Duration) {
        self.look_again_ms.store(u64::try_from(every.as_millis()).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// Whether there is anything here to make copies with.
    pub fn can_make(&self) -> bool {
        self.tools.is_some()
    }

    /// The file of a copy once it is made.
    pub fn path(&self, item: i64, quality: &str) -> PathBuf {
        self.dir.join(format!("{item}-{quality}.mp4"))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Removes the made copies of a title that still say where it was recorded: they are made again when asked for.
    pub fn drop_placed(&self, item: i64) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        let start = format!("{item}-");
        for path in entries.flatten().map(|e| e.path()) {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if name.starts_with(&start)
                && name.ends_with(".mp4")
                && !matches!(wms_media::places::find(&path, 0, None), wms_media::places::Found::Nowhere)
            {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    /// Where a copy is now. A copy that is made counts as used: it is kept longer.
    pub fn status(&self, item: i64, quality: &str) -> Where {
        let file = self.path(item, quality);
        if let Ok(meta) = std::fs::metadata(&file) {
            touch(&file);
            return Where::Ready(meta.len());
        }
        let state = self.state();
        if let Some((running, q, progress)) = &state.running
            && *running == item
            && q == quality
        {
            return Where::Making(f64::from(progress.load(Ordering::Relaxed)) / 1000.0);
        }
        match state.queue.iter().position(|j| j.item == item && j.quality == quality) {
            Some(n) => Where::Queued(u32::try_from(n + 1).unwrap_or(u32::MAX)),
            None => Where::Nowhere,
        }
    }

    /// Asks for a copy, and says where it is. Asking again joins what is already waiting.
    pub fn ask(self: &Arc<Self>, job: Job) -> Where {
        let here = self.status(job.item, &job.quality);
        if here != Where::Nowhere {
            if !matches!(here, Where::Ready(_)) {
                let mut state = self.state();
                let again = |j: &mut Job| {
                    if j.item == job.item && j.quality == job.quality {
                        for a in &job.accounts {
                            if !j.accounts.contains(a) {
                                j.accounts.push(*a);
                            }
                        }
                    }
                };
                state.queue.iter_mut().for_each(again);
            }
            return here;
        }
        let start = {
            let mut state = self.state();
            state.queue.push_back(job.clone());
            !std::mem::replace(&mut state.working, true)
        };
        if start {
            let this = Arc::clone(self);
            tokio::spawn(async move { this.work().await });
        }
        self.status(job.item, &job.quality)
    }

    /// Makes what is in the queue, one at a time, and ends when there is nothing left.
    async fn work(self: Arc<Self>) {
        loop {
            let (job, progress) = {
                let mut state = self.state();
                let Some(job) = state.queue.pop_front() else {
                    state.working = false;
                    return;
                };
                let progress = Arc::new(AtomicU32::new(0));
                state.running = Some((job.item, job.quality.clone(), Arc::clone(&progress)));
                (job, progress)
            };
            // Whoever has lost the right to it since asking is not waited for; with nobody left, it is not made.
            let mut job = job;
            job.accounts = self.allowed(&job).await;
            if job.accounts.is_empty() {
                self.state().running = None;
                tracing::debug!(item = job.item, quality = %job.quality, "a copy nobody may keep any more was not made");
                continue;
            }
            let made = self.make(&job, &progress).await;
            self.state().running = None;
            match made {
                Ok(()) => {
                    self.trim(&self.path(job.item, &job.quality)).await;
                    for account in self.allowed(&job).await {
                        self.core.tell(Change::Offline { account, item: job.item });
                    }
                    self.tell_of(&job, true).await;
                }
                Err(error) => {
                    tracing::warn!(item = job.item, quality = %job.quality, %error, "a copy for a device was not made");
                    self.tell_of(&job, false).await;
                }
            }
        }
    }

    /// Those waiting for a copy who may still have it: the profile may download and its limits show the title.
    async fn allowed(&self, job: &Job) -> Vec<i64> {
        let mut keep = Vec::new();
        for account in &job.accounts {
            let Ok(Some(viewer)) = self.core.viewer_for(*account).await else { continue };
            if viewer.limits.can(wms_core::Feature::Downloads)
                && matches!(self.library.item_file(&viewer, job.item).await, Ok(Some(_)))
            {
                keep.push(*account);
            }
        }
        keep
    }

    /// Takes away the copies of titles that are no longer in the library, and what waits for them.
    pub async fn forget_gone(&self) {
        let dir = self.dir.clone();
        let named = tokio::task::spawn_blocking(move || copies_in(&dir)).await.unwrap_or_default();
        let mut ids: Vec<i64> = named.iter().map(|(id, _)| *id).collect();
        ids.sort_unstable();
        ids.dedup();
        let Ok(here) = self.library.items_that_exist(ids).await else { return };
        self.state().queue.retain(|j| here.contains(&j.item));
        let gone: Vec<PathBuf> = named.into_iter().filter(|(id, _)| !here.contains(id)).map(|(_, p)| p).collect();
        let _ = tokio::task::spawn_blocking(move || gone.iter().for_each(|p| drop(std::fs::remove_file(p)))).await;
    }

    async fn make(&self, job: &Job, progress: &AtomicU32) -> Result<(), String> {
        let tools = self.tools.as_ref().ok_or("there is no FFmpeg here")?;
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let done = self.path(job.item, &job.quality);
        let part = done.with_extension("part");
        let mut child = Child::spawn(&tools.ffmpeg, &args(job, &part), true, Stdio::piped(), Stdio::null())
            .map_err(|e| e.to_string())?;
        if let Some(out) = child.inner_mut().stdout.take() {
            let mut lines = BufReader::new(out).lines();
            let mut looked = std::time::Instant::now();
            while let Ok(Some(line)) = lines.next_line().await {
                // Every few seconds: if nobody may keep it now, it is stopped, and what was made is thrown away.
                if looked.elapsed() >= Duration::from_millis(self.look_again_ms.load(Ordering::Relaxed)) {
                    looked = std::time::Instant::now();
                    if self.allowed(job).await.is_empty() {
                        let _ = child.kill().await;
                        let _ = std::fs::remove_file(&part);
                        return Err("nobody may keep it any more".into());
                    }
                }
                // FFmpeg says how far it is in microseconds, in a line of its own.
                if let Some(us) = line.strip_prefix("out_time_us=").and_then(|v| v.trim().parse::<f64>().ok())
                    && job.runtime > 0.0
                {
                    let part_done = (us / 1_000_000.0 / job.runtime).clamp(0.0, 1.0);
                    progress.store((part_done * 1000.0) as u32, Ordering::Relaxed);
                }
            }
        }
        let status = child.wait().await.map_err(|e| e.to_string())?;
        if !status.success() || std::fs::metadata(&part).is_ok_and(|m| m.len() == 0) {
            let _ = std::fs::remove_file(&part);
            return Err(format!("FFmpeg ended with {status}"));
        }
        std::fs::rename(&part, &done).map_err(|e| e.to_string())
    }

    /// Keeps the folder under the size the settings give, taking the copies used longest ago first, but never `keep`.
    async fn trim(&self, keep: &Path) {
        let gb = self.core.settings().await.map_or(wms_core::OFFLINE_CACHE_DEFAULT_GB, |s| s.offline_cache_gb);
        let (dir, keep) = (self.dir.clone(), keep.to_path_buf());
        let cap = u64::from(gb) * 1_000_000_000;
        let _ = tokio::task::spawn_blocking(move || trim_dir(&dir, &keep, cap)).await;
    }
}

/// Deletes the copies in `dir` used longest ago until what is left is no more than `cap` bytes. Returns how many went.
pub fn trim_dir(dir: &Path, keep: &Path, cap: u64) -> usize {
    let Ok(read) = std::fs::read_dir(dir) else { return 0 };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = read
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "mp4"))
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            Some((meta.modified().ok()?, meta.len(), e.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    files.sort();
    let mut gone = 0;
    for (_, size, path) in files {
        if total <= cap {
            break;
        }
        if path == keep {
            continue;
        }
        if std::fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
            gone += 1;
        }
    }
    gone
}

/// The copies in a folder: the title each is of, and where it is.
fn copies_in(dir: &Path) -> Vec<(i64, PathBuf)> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    read.filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let (id, _) = name.split_once('-')?;
            Some((id.parse().ok()?, e.path()))
        })
        .collect()
}

/// Marks a copy as used now.
fn touch(file: &Path) {
    if let Ok(f) = std::fs::OpenOptions::new().append(true).open(file) {
        let _ = f.set_modified(SystemTime::now());
    }
}

/// FFmpeg's arguments for a copy: H.264 and AAC in an MP4 that starts playing before it is all there, no taller than
/// asked, at the rate asked, with the first picture and the first sound.
fn args(job: &Job, out: &Path) -> Vec<OsString> {
    if let Some(sound) = &job.sound {
        return sound_args(job, sound, out);
    }
    let video = job.kbps.saturating_sub(AUDIO_KBPS).max(100);
    let mut a: Vec<OsString> = Vec::new();
    let mut push = |items: &[&str]| a.extend(items.iter().map(OsString::from));
    push(&["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"]);
    a.push(job.source.clone().into());
    let scale = format!("scale=-2:trunc(min({}\\,ih)/2)*2", job.height.max(2));
    let rate = format!("{video}k");
    let double = format!("{}k", video * 2);
    let sound = format!("{AUDIO_KBPS}k");
    let mut push = |items: &[&str]| a.extend(items.iter().map(OsString::from));
    push(&["-map", "0:v:0", "-map", "0:a:0?", "-dn", "-vf", &scale, "-c:v", "libx264", "-preset", "veryfast"]);
    // The text subtitles the file has (an MP4 keeps them as timed text); pictures of subtitles are left behind.
    let maps: Vec<String> = job.subtitles.iter().take(8).map(|n| format!("0:{n}")).collect();
    for m in &maps {
        push(&["-map", m]);
    }
    if !maps.is_empty() {
        push(&["-c:s", "mov_text"]);
    }
    push(&["-pix_fmt", "yuv420p", "-b:v", &rate, "-maxrate", &rate, "-bufsize", &double]);
    // A copy is shared by everyone who asks for that size, so it never says where the video was taken.
    push(&["-metadata", "location=", "-metadata", "location-eng="]);
    push(&["-c:a", "aac", "-b:a", &sound, "-ac", "2", "-movflags", "+faststart", "-progress", "pipe:1", "-nostats"]);
    push(&["-f", "mp4"]);
    a.push(out.into());
    a
}

/// FFmpeg's arguments for a copy of sound: AAC in an MP4, with the file's tags, chapters and cover.
fn sound_args(job: &Job, sound: &Sound, out: &Path) -> Vec<OsString> {
    let mut a: Vec<OsString> = Vec::new();
    let mut push = |items: &[&str]| a.extend(items.iter().map(OsString::from));
    push(&["-nostdin", "-hide_banner", "-loglevel", "error", "-y", "-i"]);
    a.push(job.source.clone().into());
    let mut push = |items: &[&str]| a.extend(items.iter().map(OsString::from));
    push(&["-map", "0:a:0"]);
    if let Some((stream, as_it_is)) = sound.cover {
        let codec = if as_it_is { "copy" } else { "mjpeg" };
        push(&["-map", &format!("0:{stream}"), "-c:v", codec, "-disposition:v:0", "attached_pic"]);
    }
    push(&["-dn", "-sn", "-map_metadata", if sound.tags_on_stream { "0:s:a:0" } else { "0" }]);
    push(&["-metadata", "location=", "-metadata", "location-eng="]);
    push(&["-c:a", "aac", "-b:a", &format!("{}k", job.kbps)]);
    if sound.down_mix {
        push(&["-ac", "2"]);
    }
    push(&["-movflags", "+faststart", "-progress", "pipe:1", "-nostats", "-f", "mp4"]);
    a.push(out.into());
    a
}

/// Reads `len` bytes from `at`, for the part of a file a Range asked for.
pub fn read_part(file: &Path, at: u64, len: usize) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open(file)?;
    f.seek(SeekFrom::Start(at))?;
    let mut buf = vec![0u8; len];
    let mut got = 0;
    while got < len {
        let n = f.read(&mut buf[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    buf.truncate(got);
    Ok(buf)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn file(dir: &Path, name: &str, len: usize, age_secs: u64) {
        let path = dir.join(name);
        std::fs::write(&path, vec![0u8; len]).unwrap();
        let at = SystemTime::now() - Duration::from_secs(age_secs);
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().set_modified(at).unwrap();
    }

    #[test]
    fn the_oldest_unused_copies_go_first_and_the_new_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        file(dir.path(), "1-720p.mp4", 400, 300);
        file(dir.path(), "2-720p.mp4", 400, 200);
        file(dir.path(), "3-720p.mp4", 400, 100);
        file(dir.path(), "4-720p.mp4", 400, 400);
        file(dir.path(), "notes.txt", 400, 900);
        // Over by two copies: the two used longest ago go.
        let gone = trim_dir(dir.path(), &dir.path().join("3-720p.mp4"), 800);
        assert_eq!(gone, 2);
        let left: Vec<_> = {
            let mut v: Vec<_> =
                std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
            v.sort();
            v
        };
        assert_eq!(left, ["2-720p.mp4", "3-720p.mp4", "notes.txt"]);
        // The one just made is never taken, even when it alone is over.
        assert_eq!(trim_dir(dir.path(), &dir.path().join("3-720p.mp4"), 1), 1);
        assert!(dir.path().join("3-720p.mp4").exists());
        // A copy that is asked for counts as used: it is kept longer than an untouched one.
        file(dir.path(), "5-720p.mp4", 400, 500);
        touch(&dir.path().join("5-720p.mp4"));
        file(dir.path(), "6-720p.mp4", 400, 50);
        assert_eq!(trim_dir(dir.path(), &dir.path().join("6-720p.mp4"), 800), 1);
        assert!(dir.path().join("5-720p.mp4").exists());
    }

    #[tokio::test]
    async fn the_copies_of_a_title_that_is_gone_are_taken_away_and_nothing_else() {
        let dir = tempfile::tempdir().unwrap();
        let db = wms_db::Db::open(dir.path()).unwrap();
        let core = Core::new(db.clone()).await.unwrap();
        let library = Library::start(db.clone(), core.clone()).await.unwrap();
        db.write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            tx.execute(
                "INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
                 VALUES (10, 1, 'movie', 'a', 'A', 'a', 0, 0)",
                [],
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
        let offline = Offline::new(core, library, None, dir.path().join("offline"));
        std::fs::create_dir_all(dir.path().join("offline")).unwrap();
        for name in ["10-360p.mp4", "11-360p.mp4", "11-720p.mp4"] {
            std::fs::write(dir.path().join("offline").join(name), b"x").unwrap();
        }
        offline.forget_gone().await;
        let mut left: Vec<_> = std::fs::read_dir(dir.path().join("offline"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["10-360p.mp4"]);
    }
}
