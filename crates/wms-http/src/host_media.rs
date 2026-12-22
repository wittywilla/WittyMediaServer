// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server does for modules that have media of their own: a disc module's plan, a live channel, a file being
//! recorded. Each runs as a playback of the sign-in that asked, with the playback rules of everything else: an address
//! nobody can guess, ended with the sign-in, counted as screen time when it is watched, and stopped on request.

use std::{
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    process::Stdio,
    sync::Arc,
    time::{Duration, SystemTime},
};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use wms_api::Problem;
use wms_core::Viewer;
use wms_media::{
    mpegts::{self, Tuned},
    proc::Child,
};
use wms_play::hls::Input;

use crate::live::{self, LiveOptions, LiveSpec, ToneMap};

use crate::{
    App,
    api::{address, problem, protected},
    play::{Breaks, Engine, Entry, How, LiveRun, Stopper, new_id},
};

/// What a module's route answers, read as a stream.
pub type ModuleBody = Box<dyn AsyncRead + Send + Unpin>;

/// Why a module's route couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// No module provides the feature (or it has no such route).
    NotFound,
    /// The module is there and said no, or failed.
    Failed(String),
}

/// Reads a route of the module that provides a feature, in this process and as the server (a route the provider marks
/// for the host alone). The server uses it for what a module holds back from addresses, such as a tuner's stream:
/// dropping what it returns ends the read, which is how a module learns that it may release what it held.
pub trait ModuleReader: Send + Sync + std::fmt::Debug {
    /// Opens `route` (starting with `/`, relative to the routes of the module that provides `feature`) for reading, on
    /// behalf of `for_person`, the owner of the session that asked.
    fn read_feature<'a>(
        &'a self,
        feature: &'a str,
        route: &'a str,
        for_person: Option<&'a Viewer>,
    ) -> Pin<Box<dyn Future<Output = Result<ModuleBody, ReadError>> + Send + 'a>>;
}

/// One title of a playout, and where in it to begin.
#[derive(Debug, Clone)]
pub struct PlayoutItem {
    /// The library file.
    pub path: PathBuf,
    /// Where in it the schedule has reached, seconds.
    pub start_sec: f64,
}

/// What a live stream is made from.
#[derive(Clone)]
pub enum LiveSource {
    /// Library titles that follow each other, as a channel's schedule has them.
    Playout {
        /// In order, the first one from its `start_sec`.
        items: Vec<PlayoutItem>,
    },
    /// A stream a module provides (an MPEG transport stream, live, not seekable).
    Feature {
        /// The feature, such as `tv.tuner`.
        name: String,
        /// The route, relative to the providing module's routes, such as `/stream/slot1`.
        route: String,
    },
}

impl std::fmt::Debug for LiveSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LiveSource::Playout { items } => f.debug_struct("Playout").field("items", &items.len()).finish(),
            LiveSource::Feature { name, route } => {
                f.debug_struct("Feature").field("name", name).field("route", route).finish_non_exhaustive()
            }
        }
    }
}

/// How soon a source that dropped is opened again, and how long to wait between tries at most: it doubles each time.
#[derive(Debug, Clone, Copy)]
pub struct Backoff {
    /// The wait before the first try.
    pub first: Duration,
    /// The longest wait.
    pub max: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Backoff { first: Duration::from_secs(2), max: Duration::from_secs(30) }
    }
}

/// What is written to a file.
#[derive(Clone)]
pub enum FileSource {
    /// A file of the server.
    Path(PathBuf),
    /// A stream a module provides, as for [`LiveSource::Feature`].
    Feature {
        /// The feature.
        name: String,
        /// The route.
        route: String,
    },
}

impl std::fmt::Debug for FileSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FileSource::Path(p) => f.debug_tuple("Path").field(p).finish(),
            FileSource::Feature { name, route } => {
                f.debug_struct("Feature").field("name", name).field("route", route).finish_non_exhaustive()
            }
        }
    }
}

/// How a file is written.
#[derive(Debug, Clone)]
pub struct FileOptions {
    /// The file to write (a transport stream). Its folder is made when it isn't there.
    pub output: PathBuf,
    /// Add to the file when it is there, as a new session after a drop does; otherwise it starts over.
    pub append: bool,
    /// When to stop on its own.
    pub until: Option<SystemTime>,
    /// When the stream of a module drops, how it is opened again (to add to the same file, until `until`).
    pub retry: Backoff,
}

/// A started stream.
#[derive(Debug, Clone)]
pub struct StartedStream {
    /// The playback's id, which `stop` takes.
    pub id: String,
    /// Where to read it, when it has an address (a live stream); a file being written has none.
    pub url: Option<String>,
    /// Whether it has a picture.
    pub has_video: bool,
    /// A high dynamic range picture is sent as it is, not mapped, because this machine could not map it in time
    /// (LIB2-058). The player shows it in the stream's information.
    pub hdr_left: bool,
}

/// How much of a stream is read before it is looked at.
const HEAD: usize = 188 * 64;

/// How much of a stream is read to find its tables. They come ten times a second, so a fast one sends this much first.
const MOST_HEAD: usize = 188 * 16 * 1024;

/// Tells that a folder has a new file in it.
// TODO: send `Change::Written { path }` here when core adds it.
fn written(_path: &Path) {}

/// Calls [`written`] however the writing ends.
struct Announce(PathBuf);

impl Drop for Announce {
    fn drop(&mut self) {
        written(&self.0);
    }
}

/// What a module's stream starts with, and the rest of it.
struct Feed {
    head: Vec<u8>,
    body: ModuleBody,
}

/// How to open a module's stream again for the same person.
struct Reopen {
    reader: Arc<dyn ModuleReader>,
    viewer: Viewer,
    feature: String,
    route: String,
}

enum Opening {
    /// The guard refused it: that is final.
    Refused,
}

impl Reopen {
    /// Opens it and reads the start, which the guard looks at before FFmpeg is given anything.
    async fn open(&self) -> Result<Feed, Problem> {
        let feed = self.read().await?;
        wms_guard::check_stream("pipe:0", &feed.head, None).map_err(protected)?;
        Ok(feed)
    }

    async fn read(&self) -> Result<Feed, Problem> {
        if !self.route.starts_with('/') || self.route.len() > 512 || self.route.contains("..") {
            return Err(Problem::new(http::StatusCode::BAD_REQUEST, "invalid", "That route isn't allowed"));
        }
        let mut body =
            self.reader.read_feature(&self.feature, &self.route, Some(&self.viewer)).await.map_err(|e| match e {
                ReadError::NotFound => Problem::new(
                    http::StatusCode::FAILED_DEPENDENCY,
                    "no_provider",
                    "No installed module provides that stream",
                ),
                ReadError::Failed(_) => Problem::new(
                    http::StatusCode::BAD_GATEWAY,
                    "source_unavailable",
                    "The module's stream can't be read right now",
                ),
            })?;
        let mut head = Vec::with_capacity(HEAD);
        let read = async {
            let mut enough = HEAD;
            loop {
                match (&mut body).take((enough - head.len()) as u64).read_to_end(&mut head).await {
                    Ok(n) if n > 0 && head.len() < enough => break,
                    Ok(0) | Err(_) => break,
                    Ok(_) if mpegts::has_picture(&head).is_some() || enough >= MOST_HEAD => break,
                    Ok(_) => enough *= 2,
                }
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(10), read).await;
        if head.is_empty() {
            return Err(Problem::new(
                http::StatusCode::BAD_GATEWAY,
                "source_unavailable",
                "The module's stream is empty",
            ));
        }
        Ok(Feed { head, body })
    }

    /// Opens it again after a drop, waiting before each try and longer each time, as long as it takes.
    async fn again(&self, backoff: Backoff) -> Result<Feed, Opening> {
        let mut wait = backoff.first;
        loop {
            tokio::time::sleep(wait).await;
            match self.read().await {
                Ok(feed) if wms_guard::check_stream("pipe:0", &feed.head, None).is_err() => {
                    return Err(Opening::Refused);
                }
                Ok(feed) => return Ok(feed),
                Err(_) => wait = (wait * 2).min(backoff.max),
            }
        }
    }
}

/// Sends the start and the rest of a stream to FFmpeg as it is, until either ends. The read is let go when this
/// returns.
async fn pump(feed: Feed, mut stdin: tokio::process::ChildStdin) {
    let Feed { head, mut body } = feed;
    if stdin.write_all(&head).await.is_ok() {
        let _ = tokio::io::copy(&mut body, &mut stdin).await;
    }
    drop(body);
    let _ = stdin.shutdown().await;
}

/// The same for a stream that is watched: it starts at a picture that can be decoded, and its breaks come on the
/// programme's own streams.
async fn pump_tuned(feed: Feed, mut stdin: tokio::process::ChildStdin) {
    let Feed { head: mut buffer, mut body } = feed;
    let (mut tuned, mut out, mut have) = (Tuned::default(), Vec::new(), buffer.len());
    buffer.resize(have.max(64 * 1024), 0);
    while have > 0 {
        out.clear();
        tuned.push(&buffer[..have], &mut out);
        if stdin.write_all(&out).await.is_err() {
            break;
        }
        have = body.read(&mut buffer).await.unwrap_or(0);
    }
    drop(body);
    let _ = stdin.shutdown().await;
}

/// One title of a playout, checked.
struct Title {
    input: Input,
    /// Where in it to begin, seconds.
    from: f64,
}

/// What a live stream is made from, opened.
enum Opened {
    Titles(Vec<Title>),
    Module(Box<(Input, Feed, Reopen)>),
}

/// What converts a live stream, whatever feeds it.
struct Conversion {
    engine: Arc<Engine>,
    dir: PathBuf,
    spec: LiveSpec,
    /// The tallest picture wanted, as it changes.
    height: tokio::sync::watch::Receiver<Option<u32>>,
    breaks: Breaks,
}

impl Conversion {
    /// The spec of the next run, with the height wanted now.
    fn next(&mut self) -> LiveSpec {
        LiveSpec { max_height: *self.height.borrow_and_update(), ..self.spec.clone() }
    }

    /// The number of the next piece, and how many seconds there are from piece `from` on.
    async fn made(&self, from: u32) -> (u32, f64) {
        let text = tokio::fs::read_to_string(live::playlist_path(&self.dir)).await.unwrap_or_default();
        live::made_since(&text, from, self.spec.segment())
    }

    /// Notes that a run which begins with this piece follows another. One that made nothing is no break.
    fn mark(&self, piece: u32) {
        let mut breaks = self.breaks.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if piece > 0 && breaks.last() != Some(&piece) {
            breaks.push(piece);
        }
    }

    fn spawn(&self, args: &[std::ffi::OsString], stdin: Stdio) -> Option<Child> {
        let ffmpeg = &self.engine.tools.ffmpeg;
        Child::spawn_with_stdin(ffmpeg, args, false, stdin, Stdio::null(), Stdio::null()).ok()
    }

    /// Waits for a run to end by itself, or ends it when the height changes, which this tells.
    async fn changed(&mut self, mut child: Child, feeding: impl Future<Output = ()>) -> bool {
        let running = async {
            tokio::join!(feeding, async {
                let _ = child.wait().await;
            });
        };
        let changed = tokio::select! {
            () = running => false,
            r = self.height.changed() => r.is_ok(),
        };
        if changed {
            let _ = child.kill().await;
        }
        changed
    }

    /// Plays titles one after another. Each has a run of its own, made for what the title is, so titles of any kind may
    /// follow each other, and the playlist marks each join. It is over when the last one has run through.
    async fn play_out(mut self, titles: Vec<Title>) {
        let began = std::time::Instant::now();
        let (mut made, mut pieces) = (0.0, 0);
        for title in titles {
            let info = self.engine.tools.probe(title.input.path()).await.ok();
            self.spec.look(info.as_ref());
            let mut at = title.from;
            loop {
                let spec = self.next();
                let mut input = if at > 0.0 { vec!["-ss".into(), format!("{at:.3}").into()] } else { Vec::new() };
                input.extend(title.input.args());
                let burst = live::burst(&spec.options, made, began.elapsed().as_secs_f64());
                let args = live::live_args(&spec, input, &self.dir, pieces > 0, burst);
                self.mark(pieces);
                let Some(child) = self.spawn(&args, Stdio::null()) else { return };
                let changed = self.changed(child, async {}).await;
                let (next, secs) = self.made(pieces).await;
                (pieces, made, at) = (next, made + secs, at + secs);
                if !changed {
                    break;
                }
            }
        }
    }

    /// Plays a module's stream, and opens it again when it is cut, until it is refused or fails too often.
    async fn follow(mut self, input: Input, mut feed: Feed, again: Reopen) {
        let mut restart = false;
        let mut failures = 0u32;
        let options = self.spec.options.clone();
        loop {
            let spec = self.next();
            self.mark(self.made(0).await.0);
            let args = live::live_args(&spec, input.args(), &self.dir, restart, 0);
            let Some(mut child) = self.spawn(&args, Stdio::piped()) else { return };
            let stdin = child.inner_mut().stdin.take();
            let started = std::time::Instant::now();
            let feeding = async {
                if let Some(stdin) = stdin {
                    pump_tuned(feed, stdin).await;
                }
            };
            // A change of the picture's height starts FFmpeg again where the stream is.
            if !self.changed(child, feeding).await {
                if started.elapsed() >= options.ran_well {
                    failures = 0;
                } else {
                    failures += 1;
                    match live::retry_wait(&options, failures) {
                        Some(wait) => tokio::time::sleep(wait).await,
                        None => return,
                    }
                }
            }
            // While the source is away a stand-in picture is shown, if there is one.
            if options.slate.is_some() {
                self.mark(self.made(0).await.0);
            }
            let stand_in = options
                .slate
                .as_ref()
                .and_then(|slate| self.spawn(&live::slate_args(&spec, slate, &self.dir), Stdio::null()));
            let first = options.retry.first.min(Duration::from_secs(1));
            let reopened = again.again(Backoff { first, max: options.retry.max }).await;
            drop(stand_in);
            match reopened {
                Ok(next) => feed = next,
                Err(_) => return,
            }
            restart = true;
        }
    }
}

fn base_args() -> Vec<std::ffi::OsString> {
    ["-nostdin", "-hide_banner", "-loglevel", "error"].map(Into::into).into()
}

impl App {
    /// Lets the server read routes of modules, for the sources that name a feature.
    pub fn with_module_reader(&self, reader: Arc<dyn ModuleReader>) {
        let _ = self.module_reader.set(reader);
    }

    fn reopen(&self, viewer: &Viewer, feature: String, route: String) -> Result<Reopen, Problem> {
        let reader = self.module_reader.get().ok_or_else(|| Problem::internal(&"no module reads are set up"))?.clone();
        Ok(Reopen { reader, viewer: viewer.clone(), feature, route })
    }

    /// Whether a running session is writing this file.
    #[must_use]
    pub fn writing(&self, path: &Path) -> bool {
        self.playbacks.writing(path)
    }

    /// Stops what `start_disc_plan`, `start_live` or `start_file` started for this sign-in.
    pub async fn stop_stream(&self, session: i64, id: &str) {
        let Ok(entry) = self.playbacks.get(id) else { return };
        if entry.login != session {
            return;
        }
        match &entry.how {
            How::Live(run) => run.stop().await,
            How::Disc(run) => run.stop().await,
            _ => {}
        }
        self.playbacks.remove(id);
    }

    /// Starts a live stream for this sign-in. Whether it has a picture is what the stream's start shows, so radio is
    /// sound only. A stream of a module that is cut is opened again with the same address, and the playlist marks the
    /// break; five failures in a row end it.
    ///
    /// # Errors
    /// A [`Problem`] when the account's time is up, the source can't be read, or this server can't convert video.
    pub async fn start_live(
        &self,
        viewer: &Viewer,
        source: LiveSource,
        options: &LiveOptions,
    ) -> Result<StartedStream, Problem> {
        let engine = self.engine()?.clone();
        let mut options = options.clone();
        if options.small_machine.is_none() && self.core.settings().await.map_err(problem)?.playback.low_power {
            options.small_machine = Some(live::SmallMachine::default());
        }
        let playing = self.core.start_playing(viewer).await.map_err(problem)?;
        let id = new_id()?;
        let dir = engine.dir.join(format!("live-{}", id.trim_start_matches("v-")));
        tokio::fs::create_dir_all(&dir).await.map_err(|e| Problem::internal(&e))?;
        let mut spec = LiveSpec::new(options.clone());
        let from = match source {
            LiveSource::Playout { items } => {
                let titles = items.iter().map(|item| {
                    let input = Input::file(wms_guard::check(&item.path, None).map_err(protected)?);
                    Ok(Title { input, from: item.start_sec })
                });
                let titles = titles.collect::<Result<Vec<_>, Problem>>()?;
                if let Some(title) = titles.first() {
                    spec.look(engine.tools.probe(title.input.path()).await.ok().as_ref());
                }
                Opened::Titles(titles)
            }
            LiveSource::Feature { name, route } => {
                let again = self.reopen(viewer, name, route)?;
                let feed = again.open().await?;
                spec.look(engine.tools.probe_bytes(&feed.head, Some("mpegts")).await.ok().as_ref());
                // A picture that a probe can read may be seconds away, but the tables name it.
                if let Some(picture) = mpegts::has_picture(&feed.head) {
                    spec.has_video = picture;
                }
                // The start of a stream may hold no sound yet, so what it shows of that decides nothing.
                (spec.feed, spec.has_sound) = (true, true);
                let checked = wms_guard::check_stream("pipe:0", &feed.head, None).map_err(protected)?;
                Opened::Module(Box::new((Input::file(checked), feed, again)))
            }
        };
        let has_video = spec.has_video;
        let hdr_left = spec.tone_map() == ToneMap::Left;
        if hdr_left {
            tracing::info!(target: "transcode", "a high dynamic range picture is left as it is: this machine could not map it fast enough (hdr_left)");
        }
        let playlist = live::playlist_path(&dir);
        let (height, wanted) = tokio::sync::watch::channel(options.max_height);
        let (hold_back_sec, idle_stop) = (spec.hold_back_sec(), options.idle_stop);
        let breaks = Breaks::default();
        let conversion = Conversion { engine, dir: dir.clone(), spec, height: wanted, breaks: breaks.clone() };
        let task = tokio::spawn(async move {
            match from {
                Opened::Titles(titles) => conversion.play_out(titles).await,
                Opened::Module(module) => {
                    let (input, feed, again) = *module;
                    conversion.follow(input, feed, again).await;
                }
            }
        });
        let run = Arc::new(LiveRun {
            dir,
            playlist,
            hold_back_sec,
            breaks,
            height,
            task: tokio::sync::Mutex::new(Some(task)),
        });
        let stopper: Stopper = {
            let run = run.clone();
            Arc::new(move || {
                let run = run.clone();
                Box::pin(async move { run.stop().await })
            })
        };
        let entry = Entry::new(viewer.account.id, viewer.session, How::Live(run), PathBuf::new(), playing)
            .idle_after(idle_stop)
            .stopping(stopper);
        // TODO: tell core that a stream ended through idleness (a transcode-ended change) when core has one.
        self.playbacks.insert(id.clone(), entry);
        Ok(StartedStream { url: Some(address(&id, "master.m3u8")), id, has_video, hdr_left })
    }

    /// Changes the tallest picture of a running live stream; FFmpeg goes on from where the stream is and the playlist
    /// marks the break.
    pub fn change_live(&self, session: i64, id: &str, max_height: Option<u32>) -> bool {
        let Ok(entry) = self.playbacks.get(id) else { return false };
        if entry.login != session {
            return false;
        }
        match &entry.how {
            How::Live(run) => run.height.send(max_height).is_ok(),
            _ => false,
        }
    }

    /// Writes a source to a file for this sign-in, with no picture shown and no screen time counted. When a module's
    /// stream drops it is opened again and added to the same file, until the stop time.
    ///
    /// # Errors
    /// A [`Problem`] when the source can't be read, the file can't be opened, or this server can't convert video.
    pub async fn start_file(
        &self,
        viewer: &Viewer,
        source: FileSource,
        options: &FileOptions,
    ) -> Result<StartedStream, Problem> {
        let engine = self.engine()?.clone();
        let id = new_id()?;
        if options.output.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
            return Err(Problem::new(http::StatusCode::BAD_REQUEST, "invalid", "That file's place isn't allowed"));
        }
        if let Some(folder) = options.output.parent() {
            tokio::fs::create_dir_all(folder).await.map_err(|e| Problem::internal(&e))?;
        }
        let file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(options.append)
            .truncate(!options.append)
            .open(&options.output)
            .await
            .map_err(|e| Problem::internal(&e))?;
        let (input, first, again) = match source {
            FileSource::Path(path) => (Input::file(wms_guard::check(&path, None).map_err(protected)?), None, None),
            FileSource::Feature { name, route } => {
                let again = self.reopen(viewer, name, route)?;
                let feed = again.open().await?;
                let checked = wms_guard::check_stream("pipe:0", &feed.head, None).map_err(protected)?;
                (Input::file(checked), Some(feed), Some(again))
            }
        };
        let mut args = base_args();
        if first.is_some() {
            args.extend(live::feed_input());
        }
        args.extend(input.args());
        args.extend(["-map", "0", "-c", "copy", "-f", "mpegts", "pipe:1"].map(Into::into));
        let ffmpeg = engine.tools.ffmpeg.clone();
        let until = options.until.and_then(|t| t.duration_since(SystemTime::now()).ok());
        let announce = Announce(options.output.clone());
        let playbacks = self.playbacks.clone();
        let key = id.clone();
        let (output, retry) = (options.output.clone(), options.retry);
        let task = tokio::spawn(async move {
            let _announce = announce;
            let mut file = file;
            let mut feed = first;
            let session = async {
                loop {
                    let piped = feed.is_some();
                    let spawned = Child::spawn_with_stdin(
                        &ffmpeg,
                        &args,
                        true,
                        if piped { Stdio::piped() } else { Stdio::null() },
                        Stdio::piped(),
                        Stdio::piped(),
                    );
                    let mut child = match spawned {
                        Ok(child) => child,
                        Err(e) => {
                            tracing::warn!(target: "transcode", error = %e, "a recording's FFmpeg did not start");
                            return;
                        }
                    };
                    let mut said = child.inner_mut().stderr.take();
                    let stdin = child.inner_mut().stdin.take();
                    let Some(mut out) = child.inner_mut().stdout.take() else { return };
                    let feeding = async {
                        if let (Some(feed), Some(stdin)) = (feed.take(), stdin) {
                            pump(feed, stdin).await;
                        }
                    };
                    let writing = async {
                        let mut buffer = vec![0u8; 64 * 1024];
                        loop {
                            match out.read(&mut buffer).await {
                                Ok(0) | Err(_) => return true,
                                Ok(n) => {
                                    if file.write_all(&buffer[..n]).await.is_err() {
                                        return false;
                                    }
                                }
                            }
                        }
                    };
                    let (_, wrote) = tokio::join!(feeding, writing);
                    let _ = file.flush().await;
                    let status = child.wait().await;
                    let mut text = String::new();
                    if let Some(e) = said.as_mut() {
                        let mut bytes = Vec::new();
                        let _ =
                            tokio::time::timeout(Duration::from_secs(1), e.take(4096).read_to_end(&mut bytes)).await;
                        text = String::from_utf8_lossy(&bytes).into_owned();
                    }
                    tracing::debug!(target: "transcode", status = ?status.ok(), stderr = %text, "a recording's FFmpeg ended");
                    // Not the stream but the file: opening the stream again can't help a disk that is full.
                    let Some(again) = &again else { return };
                    if !wrote {
                        return;
                    }
                    match again.again(retry).await {
                        Ok(next) => feed = Some(next),
                        Err(_) => return,
                    }
                    match tokio::fs::OpenOptions::new().append(true).open(&output).await {
                        Ok(f) => file = f,
                        Err(_) => return,
                    }
                }
            };
            match until {
                Some(limit) => {
                    let _ = tokio::time::timeout(limit, session).await;
                }
                None => session.await,
            }
            // It is over, however it ended: nothing writes the file any more.
            playbacks.remove(&key);
        });
        let run = Arc::new(LiveRun {
            dir: PathBuf::new(),
            playlist: PathBuf::new(),
            hold_back_sec: 0,
            breaks: Breaks::default(),
            height: tokio::sync::watch::channel(None).0,
            task: tokio::sync::Mutex::new(Some(task)),
        });
        let stopper: Stopper = {
            let run = run.clone();
            Arc::new(move || {
                let run = run.clone();
                Box::pin(async move { run.stop().await })
            })
        };
        // What runs is held by the stopper and ends with the playback, whatever way that ends.
        let entry =
            Entry::writing(viewer.account.id, viewer.session, How::Write, options.output.clone()).stopping(stopper);
        self.playbacks.insert(id.clone(), entry);
        Ok(StartedStream { id, url: None, has_video: false, hdr_left: false })
    }
}
