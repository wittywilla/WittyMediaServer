// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is playing now. Each playback has an address nobody can guess, which stands for the sign-in of whoever started
//! it, so a system player needs no headers. It ends when it is stopped, when it hasn't been used for a long time, and
//! (for a conversion) when the account's screen time runs out.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use wms_api::Problem;
use wms_core::Playing;
use wms_media::Tools;
use wms_play::hls::{Config, Sessions};

/// What the server needs to convert video: FFmpeg, and a folder to work in.
#[derive(Debug, Clone)]
pub struct Playback {
    /// Where FFmpeg and ffprobe are.
    pub tools: Tools,
    /// Where converted pieces are kept while they play. Folders of the kind a stream makes are cleared at the start.
    pub transcode_dir: PathBuf,
    /// How many conversions run at once.
    pub max_transcodes: usize,
}

/// The engine that converts.
pub(crate) struct Engine {
    pub tools: Tools,
    pub sessions: Sessions,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

impl Engine {
    /// Needs a runtime: the sessions keep their own watch.
    pub(crate) fn start(p: Playback) -> Engine {
        let mut config = Config::new(p.tools.ffmpeg.clone(), p.transcode_dir);
        config.max_transcodes = p.max_transcodes.max(1);
        Engine { sessions: Sessions::new(config), tools: p.tools }
    }
}

/// How a playback reaches the device.
#[derive(Debug)]
pub(crate) enum How {
    /// The file as it is.
    Direct { path: PathBuf, mime: &'static str },
    /// Converted into HLS pieces by a session of the same name.
    Hls,
}

/// Where a subtitle track comes from.
#[derive(Debug)]
pub(crate) enum Source {
    /// A stream of the file, by its place among the subtitle streams.
    Stream(u32),
    /// A file beside it.
    File(PathBuf),
}

/// One subtitle track of a playback, as the player counts them.
#[derive(Debug)]
pub(crate) struct Subtitle {
    pub source: Source,
    /// Text can be sent as WebVTT; pictures can't.
    pub text: bool,
}

/// One playback.
pub(crate) struct Entry {
    pub account: i64,
    pub how: How,
    /// The file the subtitles inside it are read from.
    pub media: PathBuf,
    pub subtitles: Vec<Subtitle>,
    /// Which subtitle tracks the master playlist lists, in its own order.
    pub renditions: Vec<usize>,
    pub playing: Playing,
    watch: Option<tokio::task::JoinHandle<()>>,
    used: Mutex<Instant>,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry").field("account", &self.account).field("how", &self.how).finish_non_exhaustive()
    }
}

impl Entry {
    pub(crate) fn new(
        account: i64,
        how: How,
        media: PathBuf,
        subtitles: Vec<Subtitle>,
        renditions: Vec<usize>,
        playing: Playing,
    ) -> Entry {
        Entry { account, how, media, subtitles, renditions, playing, watch: None, used: Mutex::new(Instant::now()) }
    }

    /// Stops the session of a conversion when the account's time runs out. Nothing runs for an account without limits.
    pub(crate) fn watch(mut self, id: &str, sessions: &Sessions) -> Entry {
        let (playing, sessions, id) = (self.playing.clone(), sessions.clone(), id.to_owned());
        self.watch = Some(tokio::spawn(async move {
            playing.ended().await;
            sessions.stop(&id).await;
        }));
        self
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        if let Some(watch) = &self.watch {
            watch.abort();
        }
    }
}

/// How long a playback may go unused before its address ends.
const IDLE: Duration = Duration::from_secs(6 * 3600);

/// Everything playing.
#[derive(Default)]
pub(crate) struct Playbacks {
    map: Mutex<HashMap<String, Arc<Entry>>>,
}

impl std::fmt::Debug for Playbacks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Playbacks").finish_non_exhaustive()
    }
}

fn used(entry: &Entry) -> MutexGuard<'_, Instant> {
    entry.used.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Playbacks {
    fn map(&self) -> MutexGuard<'_, HashMap<String, Arc<Entry>>> {
        self.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Adds one. Ones nobody has used for a long time go now, so nothing needs a timer.
    pub(crate) fn insert(&self, id: String, entry: Entry) {
        let mut map = self.map();
        map.retain(|_, e| used(e).elapsed() < IDLE);
        map.insert(id, Arc::new(entry));
    }

    /// The playback at this address, counted as used.
    pub(crate) fn get(&self, id: &str) -> Result<Arc<Entry>, Problem> {
        let entry = self.map().get(id).cloned().ok_or_else(Problem::not_found)?;
        *used(&entry) = Instant::now();
        Ok(entry)
    }

    pub(crate) fn remove(&self, id: &str) -> Option<Arc<Entry>> {
        self.map().remove(id)
    }
}

/// A name nobody can guess, made to be a session's name too.
pub(crate) fn new_id() -> Result<String, Problem> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| Problem::internal(&e))?;
    let mut id = String::from("v-");
    for byte in random {
        id.push_str(&format!("{byte:02x}"));
    }
    Ok(id)
}
