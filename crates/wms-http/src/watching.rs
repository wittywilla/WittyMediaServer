// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who is watching or listening to what right now, for the statistics. Nothing here has a timer or a task of its own: a
//! stream is a few words and two counters, looked at only when someone opens the statistics.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak,
        atomic::{AtomicU32, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use wms_diag::{metrics::Counts, service::Diag};

/// A stream nothing has asked for in this long has stopped: a player asks every few seconds, and one that is paused may
/// take a while over it.
const GONE: Duration = Duration::from_secs(60);

/// How a stream reaches the device.
pub(crate) const DIRECT: &str = "direct";
pub(crate) const REMUX: &str = "remux";
pub(crate) const TRANSCODE: &str = "transcode";
pub(crate) const LIVE: &str = "live";

/// What the statistics say of a stream, once the server knows it.
#[derive(Debug, Clone, Default)]
pub(crate) struct Shown {
    pub title: String,
    pub method: &'static str,
    /// Why it isn't sent as it is, as codes.
    pub reasons: Vec<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// What the file itself needs, on average.
    pub file_kbps: Option<u64>,
    pub device: String,
    /// Whether the device is on the home network.
    pub home: bool,
}

#[derive(Debug)]
struct Rate {
    at: Instant,
    bytes: u64,
    kbps: u64,
}

/// Someone playing something.
#[derive(Debug)]
pub(crate) struct Stream {
    /// A name for the statistics. Never the playback's address, which is all the credential a player has.
    pub id: String,
    pub account: i64,
    pub item: Option<i64>,
    /// In seconds since 1970.
    pub started_at: i64,
    /// How it is sent, as far as the kind of playback tells.
    method: &'static str,
    /// The file it plays; its name stands in for a title, and its folder is never told.
    file: PathBuf,
    shown: OnceLock<Shown>,
    /// A title that goes on changing, as a channel's does.
    titled: Mutex<String>,
    used: Arc<Mutex<Instant>>,
    /// Answers being sent. One long answer counts as going on.
    open: AtomicU32,
    bytes: AtomicU64,
    /// How much of `bytes` is written down already.
    saved: AtomicU64,
    rate: Mutex<Rate>,
    diag: Option<Diag>,
}

impl Stream {
    fn going(&self) -> bool {
        self.open.load(Ordering::Relaxed) > 0
            || self.used.lock().unwrap_or_else(PoisonError::into_inner).elapsed() < GONE
    }

    /// Says what it is. The first word stands.
    pub(crate) fn show(&self, shown: Shown) {
        let _ = self.shown.set(shown);
    }

    /// What is known of it.
    pub(crate) fn shown(&self) -> Shown {
        let mut shown = self.shown.get().cloned().unwrap_or_default();
        let titled = self.titled.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if !titled.is_empty() {
            shown.title = titled;
        }
        if shown.title.is_empty() {
            shown.title = self.file.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        }
        if shown.method.is_empty() {
            shown.method = self.method;
        }
        shown
    }

    /// Whether it was said what it is.
    pub(crate) fn known(&self) -> bool {
        self.shown.get().is_some()
    }

    pub(crate) fn retitle(&self, title: String) {
        *self.titled.lock().unwrap_or_else(PoisonError::into_inner) = title;
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.bytes.load(Ordering::Relaxed)
    }

    /// What has been going out since the last look at least a second ago, in kilobits a second.
    pub(crate) fn sending_kbps(&self) -> u64 {
        let mut rate = self.rate.lock().unwrap_or_else(PoisonError::into_inner);
        let took = rate.at.elapsed();
        if took >= Duration::from_secs(1) {
            let now = self.bytes();
            let bits = now.saturating_sub(rate.bytes).saturating_mul(8);
            *rate = Rate {
                at: Instant::now(),
                bytes: now,
                kbps: bits / u64::try_from(took.as_millis()).unwrap_or(1).max(1),
            };
        }
        rate.kbps
    }

    fn take_unsaved(&self) -> u64 {
        let now = self.bytes();
        now.saturating_sub(self.saved.swap(now, Ordering::Relaxed))
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let (account, bytes) = (self.account, self.take_unsaved());
        if let (Some(diag), true, Ok(runtime)) = (self.diag.take(), bytes > 0, tokio::runtime::Handle::try_current()) {
            runtime.spawn(async move { diag.add_sent(account, bytes).await });
        }
    }
}

/// An answer that is part of a stream: what it sends is counted.
#[derive(Debug)]
pub(crate) struct Counting(Arc<Stream>);

impl Counting {
    pub(crate) fn new(stream: &Arc<Stream>) -> Counting {
        stream.open.fetch_add(1, Ordering::Relaxed);
        *stream.used.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
        Counting(stream.clone())
    }

    pub(crate) fn sent(&self, bytes: usize) {
        self.0.bytes.fetch_add(bytes as u64, Ordering::Relaxed);
    }
}

impl Drop for Counting {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Everything being watched or listened to.
#[derive(Debug, Default)]
pub(crate) struct Watching {
    streams: Mutex<Vec<Weak<Stream>>>,
    /// Songs fetched without a playback, by account and title: nothing else would keep these.
    songs: Mutex<HashMap<(i64, i64), Arc<Stream>>>,
    next: AtomicU64,
    diag: OnceLock<Diag>,
    /// How many games modules have going on.
    games: Games,
}

/// Says how many games are being played, once the modules are there.
#[derive(Default)]
struct Games(OnceLock<Box<dyn Fn() -> usize + Send + Sync>>);

impl std::fmt::Debug for Games {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Games")
    }
}

impl Watching {
    /// Has the statistics count the games too, which only the modules know of.
    pub(crate) fn count_games(&self, games: impl Fn() -> usize + Send + Sync + 'static) {
        let _ = self.games.0.set(Box::new(games));
    }

    /// Lets the statistics count what is going on here, and keeps in them what was sent.
    pub(crate) fn tell(self: &Arc<Self>, diag: &Diag) {
        if self.diag.set(diag.clone()).is_ok() {
            let here = Arc::downgrade(self);
            diag.count_with(move || {
                let here = here.upgrade();
                let games = here.as_ref().and_then(|w| w.games.0.get()).map_or(0, |count| count());
                let list = here.map(|w| w.now()).unwrap_or_default();
                let transcodes = list.iter().filter(|s| s.shown().method == TRANSCODE).count();
                Counts { streams: list.len(), transcodes, games, ..Counts::default() }
            });
        }
    }

    fn streams(&self) -> MutexGuard<'_, Vec<Weak<Stream>>> {
        self.streams.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Someone starts playing something. It lasts as long as what is returned is held.
    pub(crate) fn start(
        &self,
        account: i64,
        item: Option<i64>,
        method: &'static str,
        file: &Path,
        used: Arc<Mutex<Instant>>,
    ) -> Arc<Stream> {
        let stream = Arc::new(Stream {
            id: (self.next.fetch_add(1, Ordering::Relaxed) + 1).to_string(),
            account,
            item,
            started_at: jiff::Timestamp::now().as_second(),
            method,
            file: file.to_path_buf(),
            shown: OnceLock::new(),
            titled: Mutex::default(),
            used,
            open: AtomicU32::new(0),
            bytes: AtomicU64::new(0),
            saved: AtomicU64::new(0),
            rate: Mutex::new(Rate { at: Instant::now(), bytes: 0, kbps: 0 }),
            diag: self.diag.get().cloned(),
        });
        let mut list = self.streams();
        list.retain(|s| s.strong_count() > 0);
        list.push(Arc::downgrade(&stream));
        drop(list);
        if let (Some(diag), Ok(runtime)) = (self.diag.get(), tokio::runtime::Handle::try_current()) {
            let (diag, now) = (diag.clone(), self.now().len());
            runtime.spawn(async move { diag.at_once(now).await });
        }
        stream
    }

    /// A song or a film fetched by its title's address, whose pieces belong together. `shown` says what it is, the first time.
    pub(crate) fn title(&self, account: i64, item: i64, file: &Path) -> (Arc<Stream>, bool) {
        let gone: Vec<Arc<Stream>>;
        let found = {
            let mut songs = self.songs.lock().unwrap_or_else(PoisonError::into_inner);
            let old: Vec<(i64, i64)> = songs.iter().filter(|(_, s)| !s.going()).map(|(k, _)| *k).collect();
            gone = old.iter().filter_map(|k| songs.remove(k)).collect();
            songs.get(&(account, item)).cloned()
        };
        // What they sent is written down as they go, with no lock held.
        drop(gone);
        if let Some(stream) = found {
            return (stream, false);
        }
        let stream = self.start(account, Some(item), DIRECT, file, Arc::new(Mutex::new(Instant::now())));
        self.songs.lock().unwrap_or_else(PoisonError::into_inner).insert((account, item), stream.clone());
        (stream, true)
    }

    /// What is going on now, longest first.
    pub(crate) fn now(&self) -> Vec<Arc<Stream>> {
        // Let go of outside the lock: the last holder of a stream writes down what it sent.
        let all: Vec<Arc<Stream>> = self.streams().iter().filter_map(Weak::upgrade).collect();
        all.into_iter().filter(|s| s.going()).collect()
    }

    /// Writes down what was sent since the last time.
    pub(crate) async fn save(&self) {
        let Some(diag) = self.diag.get() else { return };
        let all: Vec<Arc<Stream>> = self.streams().iter().filter_map(Weak::upgrade).collect();
        for stream in all {
            let bytes = stream.take_unsaved();
            if bytes > 0 {
                diag.add_sent(stream.account, bytes).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_is_there_while_something_is_asked_for_or_sent() {
        let watching = Watching::default();
        let long_ago = Instant::now().checked_sub(GONE * 2).unwrap_or_else(Instant::now);
        let used = Arc::new(Mutex::new(long_ago));
        let stream = watching.start(1, Some(7), DIRECT, Path::new("/somewhere/private/A film.mkv"), used);
        assert!(watching.now().is_empty(), "nobody has asked for it in a while");
        let answer = Counting::new(&stream);
        answer.sent(1000);
        assert_eq!(watching.now().len(), 1);
        assert_eq!((stream.bytes(), stream.take_unsaved(), stream.take_unsaved()), (1000, 1000, 0));
        assert_eq!(stream.shown().title, "A film", "a name, and never its folder");
        drop((answer, stream));
        assert!(watching.now().is_empty(), "it ends with what held it");
    }

    #[test]
    fn the_pieces_of_a_song_are_one_stream() {
        let watching = Watching::default();
        let (first, new) = watching.title(1, 7, Path::new("a.mp3"));
        assert!(new);
        let (again, new) = watching.title(1, 7, Path::new("a.mp3"));
        assert!(!new && Arc::ptr_eq(&first, &again));
        watching.title(2, 7, Path::new("a.mp3"));
        assert_eq!(watching.now().len(), 2, "someone else listening is another");
    }
}
