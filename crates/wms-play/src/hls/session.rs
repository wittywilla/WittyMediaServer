// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The on-demand HLS engine: [`Sessions`] holds the sessions (LIB2-030), each with its own folder, FFmpeg run and state.
//!
//! The server writes the playlist itself from the known duration, forces keyframes on segment boundaries and (re)starts
//! FFmpeg at whichever segment a client asks for. That gives instant seeking anywhere without converting the whole file
//! first.
//!
//! Nothing runs when nothing plays. A session's FFmpeg is owned by one task that looks at the segments only while FFmpeg
//! runs (every 250 ms, every 25 ms while a request waits); the sweep sleeps until the next deadline of any session and is
//! woken only when a session or run is added. A rest (far ahead of the viewer, or idle for 45 s) stops FFmpeg, and the
//! next request starts it again.
//!
//! Locks: the manager's map lock may be taken before a session's state lock, never the other way round, and no lock is
//! held across an await.

use std::borrow::Cow;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use tokio::sync::{Notify, watch};
use tokio::time::Instant;
use wms_media::hw::{Machine, encoder_cap};
use wms_media::proc::Child;
use wms_media::{Tail, redact_args};

use super::command::{CommandParams, GROWING_NAME, INIT_NAME, command_line, segment_path};
use super::encoder::{
    ChoiceRequest, EncoderSelector, HwChoice, HwSource, Level, SoftwareSelector, Work, step_down, why_processor,
};
use super::error::HlsError;
use super::limit::{Load, capacity, fits, need};
use super::names::{clean_root, session_dir_name, valid_id};
use super::pace::{self, KEEP_BEHIND_SEGS, Meter, PACE_WINDOW, PRUNE_EVERY, Pace};
use super::playlist::{
    LadderEntry, ladder_playlist, master_playlist, rewrite_growing, segment_count, subtitle_playlist, vod_playlist,
};
use super::spec::Spec;
use super::stuck::{self, processor_has_room};

/// Every duration the engine waits for; tests shorten them.
#[derive(Debug, Clone)]
pub struct Timings {
    /// A viewer who has asked for nothing for this long gives up their place when someone else needs to start a transcode
    /// (they restart on return).
    pub yield_after: Duration,
    /// A session with others watching pauses after this much quiet (LIB2-033).
    pub pause_after: Duration,
    /// A growing stream still being made ends after this much quiet. It can't rest and go on, so this is longer than a
    /// browser lets a hidden, paused page wait between looks: a minute.
    pub growing_after: Duration,
    /// Finished segments stay this long after the last request, for a viewer who comes back (LIB2-032).
    pub clean_after: Duration,
    /// The session itself is kept longer (it costs next to nothing), so a film paused for hours still plays when resumed.
    pub forget_after: Duration,
    /// How long a request waits for a segment being made (LIB2-045). Players give up on one after a minute, so the server
    /// answers first.
    pub segment_wait: Duration,
    /// How long a restart waits for the FFmpeg it stopped to be gone (LIB2-046).
    pub exit_wait: Duration,
    /// A restart within this of the last start is part of a burst of seeks (LIB2-048)...
    pub burst_gap: Duration,
    /// ... and waits this long before starting, which lets a newer seek take its place.
    pub burst_settle: Duration,
    /// A stream made ahead of its viewer ends when nobody has asked for it by then.
    pub unasked_after: Duration,
    /// How long a place taken for a stream is kept while nobody has asked for its first segment.
    pub claim: Duration,
    /// How long a page that went away waits before its stream stops (leave-soon).
    pub gone_grace: Duration,
    /// How long a rung the player has left keeps converting.
    pub sibling_rest: Duration,
    /// The wait for the first segments of a growing playlist.
    pub growing_wait: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Timings {
            yield_after: Duration::from_secs(20),
            pause_after: Duration::from_secs(45),
            growing_after: Duration::from_secs(75),
            clean_after: Duration::from_secs(10 * 60),
            forget_after: Duration::from_secs(24 * 3600),
            segment_wait: Duration::from_secs(50),
            exit_wait: Duration::from_secs(3),
            burst_gap: Duration::from_secs(1),
            burst_settle: Duration::from_millis(250),
            unasked_after: Duration::from_secs(60),
            claim: Duration::from_secs(30),
            gone_grace: Duration::from_secs(3),
            sibling_rest: Duration::from_secs(6),
            growing_wait: Duration::from_secs(45),
        }
    }
}

/// How the engine is set up.
#[derive(Clone)]
pub struct Config {
    /// The transcode folder; only folders of the kind a stream makes are ever removed from it.
    pub root: PathBuf,
    /// FFmpeg's program.
    pub ffmpeg: PathBuf,
    /// FFmpeg processes running at once (LIB2-035): the setting, at least 1.
    pub max_transcodes: usize,
    /// The computer the limit grows with, when nobody said how many at once: conversions then count by their size.
    pub grows: Option<Machine>,
    /// Sessions held at once (LIB2-030).
    pub max_sessions: usize,
    /// Growing streams at once (LIB2-037).
    pub max_growing: usize,
    /// Chooses the encoder at every start.
    pub selector: Arc<dyn EncoderSelector>,
    /// Whether this is a small machine (tiny or small class).
    pub small_machine: Arc<dyn Fn() -> bool + Send + Sync>,
    /// This FFmpeg knows `-readrate_initial_burst` (see [`readrate_burst_supported`]).
    pub readrate_burst: bool,
    /// Processors this process may use.
    pub cpus: u32,
    /// Processors the machine has.
    pub host_cpus: u32,
    /// The waits.
    pub timings: Timings,
}

/// A conversion outside the sessions, counted with them until it is dropped.
#[derive(Debug)]
pub struct Slot {
    outside: Arc<AtomicUsize>,
    units: usize,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.outside.fetch_sub(self.units, Ordering::SeqCst);
    }
}

/// The most jobs of the chip that encodes `w`; None when the processor does.
fn chip_of(w: &Work) -> Option<usize> {
    w.gpu_encode.then(|| encoder_cap(&w.encoder).unwrap_or(usize::MAX))
}

/// Transcodes at once when nothing says otherwise.
pub const DEFAULT_MAX_TRANSCODES: usize = 4;
/// Sessions held at once.
pub const MAX_SESSIONS: usize = 200;
/// Growing streams at once: each runs FFmpeg until it finishes or expires, needs no request to keep going, and a new one
/// starts at every seek past what exists, so they must not be able to pile up.
pub const MAX_GROWING: usize = 8;

/// The limit on running transcodes (LIB2-035): `WMS_MAX_TRANSCODES` when it is a number above 0, else the setting when it
/// is above 0, else 4. At least 1.
pub fn max_transcodes(setting: Option<usize>, env: Option<&str>) -> usize {
    if let Some(v) = env.and_then(|e| e.trim().parse::<usize>().ok()).filter(|v| *v > 0) {
        return v;
    }
    setting.filter(|v| *v > 0).unwrap_or(DEFAULT_MAX_TRANSCODES)
}

impl Config {
    /// The defaults: four transcodes, software encoding, roomy machine.
    pub fn new(ffmpeg: PathBuf, root: PathBuf) -> Config {
        let n = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
        Config {
            root,
            ffmpeg,
            max_transcodes: DEFAULT_MAX_TRANSCODES,
            grows: None,
            max_sessions: MAX_SESSIONS,
            max_growing: MAX_GROWING,
            selector: Arc::new(SoftwareSelector),
            small_machine: Arc::new(|| false),
            readrate_burst: false,
            cpus: n,
            host_cpus: n,
            timings: Timings::default(),
        }
    }
}

/// Whether this FFmpeg takes `-readrate_initial_burst` (asked once at start).
pub async fn readrate_burst_supported(ffmpeg: &Path) -> bool {
    let opts = wms_media::RunOptions { timeout: Some(Duration::from_secs(10)), ..wms_media::RunOptions::default() };
    let args = wms_media::proc::args(["-hide_banner", "-h", "long"]);
    match wms_media::proc::run(ffmpeg, &args, &opts).await {
        Ok(o) => String::from_utf8_lossy(&o.stdout).contains("readrate_initial_burst"),
        Err(_) => false,
    }
}

fn file_ready(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.len() > 0)
}

/// Whether a finished segment has neither picture nor sound in it: FFmpeg found nothing it could read there, wrote the
/// file's first box and ended as if all was well.
fn holds_nothing(p: &Path) -> bool {
    let small = std::fs::metadata(p).is_ok_and(|m| m.len() < 512);
    small && std::fs::read(p).is_ok_and(|b| b.get(4..8) == Some(b"styp") && !b.windows(4).any(|w| w == b"moof"))
}

// ---------------------------------------------------------------------------------------------------------------------
// One run of FFmpeg

/// One run of FFmpeg: from a segment on, until it ends or is stopped.
struct Job {
    start_seg: u32,
    hw: HwChoice,
    encoder: String,
    /// Ended on purpose: how it exits says nothing.
    stopped: AtomicBool,
    /// Where in the code it was ended on purpose, for the log.
    stopped_by: OnceLock<&'static std::panic::Location<'static>>,
    /// The newest finished segment, kept current by the run's own task.
    last_seg: AtomicI64,
    /// Told whenever `last_seg` moves.
    progress: watch::Sender<i64>,
    /// True once FFmpeg is gone.
    done: watch::Sender<bool>,
    kill: Notify,
    stderr: Mutex<Tail>,
    failed: AtomicBool,
    meter: Mutex<Meter>,
    slow_since: Mutex<Option<Instant>>,
    /// Given up because the graphics chip kept it waiting: the stream's next run is the processor's.
    chip_stuck: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Job {
    fn new(start_seg: u32, hw: HwChoice, encoder: String) -> Arc<Job> {
        Arc::new(Job {
            start_seg,
            hw,
            encoder,
            stopped: AtomicBool::new(false),
            stopped_by: OnceLock::new(),
            last_seg: AtomicI64::new(i64::from(start_seg) - 1),
            progress: watch::channel(i64::from(start_seg) - 1).0,
            done: watch::channel(false).0,
            kill: Notify::new(),
            stderr: Mutex::new(Tail::new(1 << 10, 8 << 10)),
            failed: AtomicBool::new(false),
            meter: Mutex::new(Meter::new(Instant::now())),
            slow_since: Mutex::new(None),
            chip_stuck: AtomicBool::new(false),
        })
    }

    fn finished(&self) -> bool {
        *self.done.borrow()
    }

    /// It ended in failure, and wasn't stopped on purpose.
    fn broke(&self) -> bool {
        self.failed.load(Ordering::Relaxed) && !self.stopped.load(Ordering::Relaxed)
    }

    fn last(&self) -> i64 {
        self.last_seg.load(Ordering::Relaxed)
    }

    /// Asks FFmpeg to end now; how it exits then says nothing.
    #[track_caller]
    fn stop(&self) {
        let _ = self.stopped_by.set(std::panic::Location::caller());
        if !self.finished() {
            self.stopped.store(true, Ordering::Relaxed);
            self.kill.notify_one();
        }
    }

    /// Waits up to `d` for FFmpeg to be gone. A stopped run is waited for before the next starts, so the two never write in
    /// the same folder at once.
    async fn wait_gone(&self, d: Duration) {
        let mut rx = self.done.subscribe();
        let _ = tokio::time::timeout(d, rx.wait_for(|g| *g)).await;
    }

    fn said(&self, max: usize) -> String {
        let t = lock(&self.stderr).text();
        let t = t.trim();
        if t.len() > max {
            let mut i = t.len() - max;
            while !t.is_char_boundary(i) {
                i += 1;
            }
            return t[i..].to_string();
        }
        t.to_string()
    }

    /// Says how far FFmpeg got before a wait for segment `n` ran out, which tells a machine too busy to keep up (some
    /// finished) from a conversion that never got going (none). A job still running that finished one lately is
    /// [`HlsError::StillMaking`]. What FFmpeg said is for the log, not for viewers.
    fn too_slow(&self, n: u32) -> HlsError {
        let last = self.last();
        let got = if last >= i64::from(self.start_seg) {
            format!("{} to {last}", self.start_seg)
        } else {
            "none of them yet".to_string()
        };
        let text =
            format!("timed out waiting for segment {n}: FFmpeg started at {} and had finished {got}", self.start_seg);
        if !self.finished() && last >= i64::from(self.start_seg) && i64::from(n) > last {
            HlsError::StillMaking(text)
        } else {
            HlsError::TooSlow(text)
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// A session

struct State {
    job: Option<Arc<Job>>,
    last_used: Instant,
    last_start: Option<Instant>,
    pruned_to: u32,
    last_prune: Option<Instant>,
    /// Who has been watching lately (several accounts can share one stream), so one of them leaving doesn't end it for the
    /// others.
    viewers: HashMap<String, Instant>,
    /// Until when a place is kept for this stream's first run.
    held: Option<Instant>,
    /// The manager let go of this session: nothing starts FFmpeg in it again. A segment request that was waiting when its
    /// viewer left (the page's last one, still open while the page went) restarted the run the goodbye had just stopped, in
    /// a session no sweep could see any more.
    ended: bool,
    /// Its segments were cleaned up for idleness.
    cleaned: bool,
    log_id: String,
}

impl State {
    /// Its FFmpeg runs and has not come to its end.
    fn making(&self) -> bool {
        self.job.as_ref().is_some_and(|j| !j.finished())
    }
}

/// How far a stream's conversion is, as its run tells it: for a list of what the server is doing.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct News {
    /// The stream is made up to the end of this many segments, of [`Session::segment_count`].
    pub ready: u32,
    /// Seconds of film made in a second; 0 while that isn't known.
    pub speed: f64,
    /// What converts it, once FFmpeg was started: `libx264`, `h264_nvenc`, `copy`.
    pub encoder: String,
    /// FFmpeg is running; otherwise the stream rests, far enough ahead of its player, or is made to its end.
    pub running: bool,
    /// The stream was let go: nothing more is told.
    pub over: bool,
}

/// The screen-time hook: asked at every segment read whether the viewer may still watch.
pub type StillAllowed = Box<dyn FnMut() -> bool + Send>;

/// A running or idle conversion: its folder, its FFmpeg and its state.
pub struct Session {
    spec: Spec,
    dir: PathBuf,
    mgr: Weak<Manager>,
    state: Mutex<State>,
    /// The newest segment a viewer asked for; FFmpeg rests once it is far ahead of this.
    last_asked: AtomicI64,
    /// Segment requests waiting on this stream now.
    asking: AtomicU32,
    /// Numbers the requests that needed FFmpeg started somewhere else; the newest wins.
    starts: AtomicU64,
    /// How much of the graphics chip this stream's next jobs use ([`Level`] as a number).
    fallback: AtomicU32,
    /// The encoder that kept this stream waiting, and for how long, until the processor's first piece says whose fault it
    /// was.
    waited_for: Mutex<Option<(String, Duration)>>,
    /// The player's playback rate as f64 bits (0 = never said, which is 1x).
    rate: AtomicU64,
    /// How many times the stream went to a faster setting to keep up with its player.
    pace_step: AtomicU32,
    /// The most bitrate the picture has from now on, when that changed since the stream was made.
    bitrate: Mutex<Option<String>>,
    allowed: Mutex<Option<StillAllowed>>,
    news: watch::Sender<News>,
    /// It was made ahead of its viewer, and nobody has asked for anything of it yet.
    unasked: AtomicBool,
    /// Whether it is over for good.
    over: watch::Sender<bool>,
}

fn level_from(n: u32) -> Level {
    match n {
        0 => Level::Gpu,
        1 => Level::CpuDecode,
        _ => Level::Software,
    }
}

fn level_to(l: Level) -> u32 {
    match l {
        Level::Gpu => 0,
        Level::CpuDecode => 1,
        Level::Software => 2,
    }
}

/// Stops its run when the last handle goes; the session folder is removed by the manager (stop, sweep, next start).
impl Drop for Session {
    fn drop(&mut self) {
        if let Some(j) = lock(&self.state).job.take() {
            j.stop();
        }
    }
}

struct AskGuard<'a>(&'a AtomicU32);

impl<'a> AskGuard<'a> {
    fn new(c: &'a AtomicU32) -> Self {
        c.fetch_add(1, Ordering::Relaxed);
        AskGuard(c)
    }
}

impl Drop for AskGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl Session {
    /// What was asked for.
    pub fn spec(&self) -> &Spec {
        &self.spec
    }

    /// The session's folder.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn mgr(&self) -> Result<Arc<Manager>, HlsError> {
        self.mgr.upgrade().ok_or(HlsError::Ended)
    }

    fn st(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn seg_sec(&self) -> f64 {
        self.spec.segment_len()
    }

    fn seg_path(&self, n: u32) -> PathBuf {
        segment_path(&self.dir, n)
    }

    /// The number of segments for the duration.
    pub fn segment_count(&self) -> u32 {
        segment_count(self.spec.duration, self.seg_sec())
    }

    /// The session this stream logs under.
    pub fn log_session(&self) -> String {
        self.st().log_id.clone()
    }

    /// Moves the stream's logging to another session: a stream outlives the disc session that made it, and the next one to
    /// open that disc takes it over.
    pub fn tie_to(&self, id: &str) {
        if !id.is_empty() {
            self.st().log_id = id.to_string();
        }
    }

    /// Sets the screen-time hook: called at every segment read; false stops the session.
    pub fn set_still_allowed(&self, f: StillAllowed) {
        *lock(&self.allowed) = Some(f);
    }

    /// How far the conversion is, told each time a run starts, finishes a segment or ends. Nothing is looked at in
    /// between, so listening costs nothing while the stream rests.
    pub fn news(&self) -> watch::Receiver<News> {
        self.news.subscribe()
    }

    /// Turns true when the stream is over for good: it was stopped, forgotten, or another took its place.
    pub fn over(&self) -> watch::Receiver<bool> {
        self.over.subscribe()
    }

    fn touch(&self) {
        self.unasked.store(false, Ordering::Relaxed);
        let mut st = self.st();
        st.last_used = Instant::now();
        st.cleaned = false;
    }

    /// Records who is using a stream.
    pub fn see(&self, viewer: &str) {
        self.unasked.store(false, Ordering::Relaxed);
        let now = Instant::now();
        let mut st = self.st();
        st.viewers.insert(viewer.to_string(), now);
        st.last_used = now;
        st.cleaned = false;
        if st.viewers.len() > 32 {
            st.viewers.retain(|_, seen| now.saturating_duration_since(*seen) < Duration::from_secs(24 * 3600));
        }
    }

    // --- the player's rate and the pace -----------------------------------------------------------------------------

    /// The player's playback rate, 1 when no player has said.
    pub fn rate(&self) -> f64 {
        match self.rate.load(Ordering::Relaxed) {
            0 => 1.0,
            b => f64::from_bits(b),
        }
    }

    /// Records the player's playback rate (1 = normal speed) for this stream and the other rungs of its ladder. Rates out
    /// of range are clamped; 0 or less is ignored (paused). A rate much faster than before wakes a resting stream whose
    /// lead has become short.
    pub fn set_rate(self: &Arc<Self>, r: f64) {
        let Some(r) = pace::clamp_rate(r) else { return };
        self.store_rate(r);
        if let (Some(g), Some(m)) = (&self.spec.group, self.mgr.upgrade()) {
            for o in m.group(g) {
                if !Arc::ptr_eq(&o, self) {
                    o.store_rate(r);
                }
            }
        }
    }

    fn store_rate(self: &Arc<Self>, r: f64) {
        let old = self.rate();
        self.rate.store(r.to_bits(), Ordering::Relaxed);
        let started = self.st().last_start.is_some();
        if r > old * 1.2 && started && !self.spec.growing {
            // Faster: the lead that was enough may not be now. A resting stream starts again if what is made falls short of
            // the new lead (wake looks), as it would at the next segment. A stream nothing has asked for yet waits for its
            // first request.
            let n = self.last_asked.load(Ordering::Relaxed);
            if n >= 0 {
                let me = self.clone();
                tokio::spawn(async move { me.wake(n as u32).await });
            }
        }
    }

    fn wake_ahead(&self) -> u32 {
        pace::pieces(pace::wake_ahead(self.rate()), self.seg_sec())
    }

    fn rest_ahead(&self) -> u32 {
        pace::pieces(pace::rest_ahead(self.rate()), self.seg_sec())
    }

    /// The faster setting this stream's jobs use: the steps it took itself, or, on a small machine, the first one from the
    /// start: waiting to find out cost the first film after every start of the server.
    fn step(&self) -> u32 {
        let st = self.pace_step.load(Ordering::Relaxed);
        if st < self.last_step() && self.known_too_much() {
            return self.last_step();
        }
        if st == 0 && self.small() && self.faster_helps() {
            return 1;
        }
        st
    }

    /// The last of the faster settings this stream has: a faster preset for libx264, then fewer pictures for a source with
    /// many a second.
    fn last_step(&self) -> u32 {
        u32::from(self.faster_helps()) + u32::from(self.fewer().is_some())
    }

    /// The rate that is left of a source with many pictures a second when some are left out, where that may be done.
    fn fewer(&self) -> Option<(u32, u32)> {
        let s = &self.spec;
        if s.copy_video || s.no_video || s.low_latency || !s.quality.video_args.is_empty() {
            return None;
        }
        let (n, d) = s.frame_rate?;
        pace::keep_every((n, d)).map(|every| (n, d * every))
    }

    /// Whether this machine is known not to convert this many pixels a second as fast as they play: Apple's chips by what
    /// they can do, and any by a stream that fell behind a little while ago.
    fn known_too_much(&self) -> bool {
        let (Some(m), Some(pixels)) = (self.mgr.upgrade(), self.spec.pixels()) else { return false };
        if lock(&m.too_much).is_some_and(|(most, at)| pixels >= most && at.elapsed() < pace::REMEMBER_SLOW) {
            return true;
        }
        pixels > pace::APPLE_PIXELS
            && self.choose(&m, self.spec.preset.clone()).encoder.codec.ends_with("_videotoolbox")
    }

    fn small(&self) -> bool {
        self.mgr.upgrade().is_some_and(|m| (m.cfg.small_machine)())
    }

    /// The faster setting changes something for this stream: a hardware encoder has presets of its own and the expert
    /// options are the owner's; libx264 is where the time goes.
    fn faster_helps(&self) -> bool {
        let Some(m) = self.mgr.upgrade() else { return false };
        self.spec.quality.video_args.is_empty() && self.choose(&m, self.spec.preset.clone()).encoder.codec == "libx264"
    }

    /// The libx264 preset this stream's next job uses: its own, or the profile's, made faster for a stream that couldn't
    /// keep up. None leaves it to the profile.
    pub fn preset(&self) -> Option<String> {
        if self.step() == 0 || !self.faster_helps() {
            return self.spec.preset.clone();
        }
        let p = self.spec.preset.clone().or_else(|| self.spec.quality.preset.clone()).unwrap_or_default();
        // Two steps: veryfast to ultrafast, about two and a half times faster again for libx264.
        Some(pace::faster_preset(&p, 2))
    }

    fn hw_source(&self) -> HwSource {
        let s = &self.spec;
        HwSource {
            codec: s.video_codec.clone(),
            pix_fmt: s.pix_fmt.clone(),
            video_filter: s.video_filter.clone(),
            tone_map: s.tone_map,
            subs: s.burn.is_some(),
            cpu_only: s.copy_video
                || s.no_video
                || s.hold_last_frame
                || !s.holes.is_empty()
                || !s.quality.video_args.is_empty(),
            target_codec: s.target_codec.clone(),
            // Not from `spec_now`, which asks what this chooses.
            cap_rate: match lock(&self.bitrate).clone() {
                Some(rate) => Spec { video_bitrate: Some(rate), ..self.spec.clone() }.cap_rate(),
                None => self.spec.cap_rate(),
            },
        }
    }

    fn choose(&self, m: &Manager, preset: Option<String>) -> HwChoice {
        let level = level_from(self.fallback.load(Ordering::Relaxed));
        m.cfg.selector.choose(&ChoiceRequest {
            level,
            preset: preset.as_deref(),
            quality: &self.spec.quality,
            source: self.hw_source(),
        })
    }

    /// How the stream's conversion is keeping up with its player (LIB2-049).
    pub fn pace(&self) -> Pace {
        let job = self.st().job.clone();
        let rate = self.rate();
        let mut p = Pace {
            speed: 0.0,
            rate,
            lead_sec: 0.0,
            keeping_up: true,
            fastest: self.step() >= self.last_step(),
            preparing: job.as_ref().is_some_and(|j| {
                j.last() < i64::from(j.start_seg) && (!j.finished() || j.chip_stuck.load(Ordering::Relaxed))
            }),
        };
        if self.spec.growing || self.spec.copy_video {
            return p;
        }
        let asked = self.last_asked.load(Ordering::Relaxed);
        if let Some(j) = job {
            p.lead_sec = (((j.last() - asked) as f64) * self.seg_sec()).max(0.0);
            if !j.finished() {
                p.speed = (lock(&j.meter).speed() * 100.0).round() / 100.0;
                p.keeping_up = pace::judge(p.speed, rate, p.lead_sec, self.seg_sec());
            }
        }
        p
    }

    /// What the stream's latest job uses, or what its next one would (LIB2-058).
    pub fn work(&self) -> Work {
        let job = self.st().job.clone();
        let copy = self.spec.copy_video || self.spec.no_video;
        if let Some(j) = job {
            let mut w = j.hw.work(copy);
            w.running = !j.finished();
            return w;
        }
        match self.mgr.upgrade() {
            Some(m) => self.choose(&m, self.spec.preset.clone()).work(copy),
            None => Work::default(),
        }
    }

    /// What converting it takes, as far as its size goes.
    fn load(&self) -> Load {
        let s = &self.spec;
        let (lines, light) = (s.height.unwrap_or(0), s.copy_video || s.no_video);
        Load { lines, tone_map: s.tone_map.is_some(), light, chip: None }
    }

    /// Whether a place is kept for it still.
    fn held(&self) -> bool {
        self.st().held.is_some_and(|until| Instant::now() < until)
    }

    /// Whether FFmpeg is running for this session.
    pub fn active(&self) -> bool {
        self.st().job.as_ref().is_some_and(|j| !j.finished())
    }

    // --- playlists --------------------------------------------------------------------------------------------------

    /// The VOD playlist (LIB2-036). `init_url` names the init segment, `seg_url(n)` segment `n`.
    pub fn playlist(&self, init_url: &str, seg_url: impl Fn(u32) -> String) -> String {
        self.touch();
        vod_playlist(self.spec.duration, self.seg_sec(), init_url, seg_url)
    }

    /// The master playlist: the stream and its subtitle renditions (LIB2-038). `subs(i)` names rendition `i`'s playlist.
    pub fn master_playlist(&self, media: &str, subs: impl Fn(usize) -> String) -> String {
        master_playlist(self.spec.variant.as_ref(), media, subs)
    }

    /// A master playlist offering several rungs of the same stream, the first being where players start (LIB2-039).
    pub fn ladder_playlist(&self, rungs: &[LadderEntry], subs: impl Fn(usize) -> String) -> String {
        ladder_playlist(self.spec.variant.as_ref(), rungs, subs)
    }

    /// The media playlist of one subtitle rendition: the whole track as a single WebVTT file.
    pub fn subtitle_playlist(&self, vtt: &str) -> String {
        self.touch();
        subtitle_playlist(self.spec.duration, self.spec.start_sec, vtt)
    }

    /// FFmpeg's playlist of a growing stream as it stands, segments renamed by `seg_url` (`None` for the init segment)
    /// (LIB2-037). It waits until the first segments exist: players give up on a nearly empty playlist.
    pub async fn growing_playlist(&self, seg_url: impl Fn(Option<u32>) -> String) -> Result<String, HlsError> {
        self.touch();
        let m = self.mgr()?;
        let p = self.dir.join(GROWING_NAME);
        let deadline = Instant::now() + m.cfg.timings.growing_wait;
        loop {
            let job = self.st().job.clone();
            let done = job.as_ref().is_some_and(|j| j.finished());
            // The list of a job that failed never grows again and has no end: a player would wait at it for good.
            if let Some(j) = job.as_ref().filter(|j| done && j.broke()) {
                return Err(HlsError::Failed { segment: 0, said: j.said(2000) });
            }
            let text = tokio::fs::read_to_string(&p).await.ok();
            if let Some(t) = text.as_deref().filter(|t| t.matches("#EXTINF").count() >= 3 || done) {
                return Ok(rewrite_growing(t, seg_url));
            }
            if done {
                let said = job.map(|j| j.said(800)).unwrap_or_default();
                return Err(HlsError::TooSlow(format!("remux ended before the stream started: {said}")));
            }
            if Instant::now() >= deadline {
                return Err(HlsError::TooSlow("timed out waiting for the stream".to_string()));
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    /// The init segment of a growing stream, once FFmpeg has written it.
    pub async fn init_segment(&self) -> Result<PathBuf, HlsError> {
        self.wait_file(self.dir.join(INIT_NAME)).await
    }

    async fn wait_file(&self, p: PathBuf) -> Result<PathBuf, HlsError> {
        self.touch();
        let m = self.mgr()?;
        let deadline =
            Instant::now() + Duration::from_secs(60).min(m.cfg.timings.segment_wait + Duration::from_secs(10));
        while Instant::now() < deadline {
            if file_ready(&p) {
                return Ok(p);
            }
            let job = self.st().job.clone();
            match job {
                Some(j) if !j.finished() => {
                    let mut rx = j.done.subscribe();
                    let _ = tokio::time::timeout(poll_every(deadline), rx.wait_for(|g| *g)).await;
                }
                _ => {
                    return if file_ready(&p) { Ok(p) } else { Err(HlsError::Gone) };
                }
            }
        }
        Err(HlsError::TooSlow("timed out waiting for segment".to_string()))
    }

    // --- segments ---------------------------------------------------------------------------------------------------

    fn check_allowed(&self) -> bool {
        match lock(&self.allowed).as_mut() {
            Some(f) => f(),
            None => true,
        }
    }

    /// The path of segment `n`, starting or restarting FFmpeg as needed and waiting (up to the segment wait) until the file
    /// is complete (LIB2-045). Every read first asks the screen-time hook whether the viewer may still watch; if not, the
    /// session ends. A segment with nothing in it is a failure, except the last, where a file may end a little early.
    pub async fn segment(self: &Arc<Self>, n: u32) -> Result<PathBuf, HlsError> {
        let p = self.made_segment(n).await?;
        if !self.spec.growing && n + 1 < self.segment_count() && holds_nothing(&p) {
            return Err(HlsError::Failed { segment: n, said: "nothing in this part could be read".into() });
        }
        Ok(p)
    }

    async fn made_segment(self: &Arc<Self>, n: u32) -> Result<PathBuf, HlsError> {
        let mgr = self.mgr()?;
        if !self.check_allowed() {
            mgr.stop(&self.spec.id).await;
            return Err(HlsError::NotAllowed);
        }
        self.touch();
        let _asking = AskGuard::new(&self.asking);
        if self.spec.growing {
            return self.wait_file(self.seg_path(n)).await;
        }
        if n >= self.segment_count() {
            return Err(HlsError::OutOfRange);
        }
        self.last_asked.store(i64::from(n), Ordering::Relaxed);
        self.rest_siblings(&mgr);
        let p = self.seg_path(n);
        if file_ready(&p) {
            self.prune(n);
            self.wake(n).await;
            return Ok(p);
        }
        // A stream that holds its last frame (DVD menus and interactive clips) is never entered part-way: such clips often
        // carry a second of video and then minutes of sound over that one picture, so a seek past the last frame leaves
        // nothing to show and the segments come out empty. It is converted from the start, which is quick for these short,
        // simple clips, and later segments wait for it.
        let from = if self.spec.hold_last_frame { 0 } else { n };
        let mut j = self.start_for(n, from).await?;
        let deadline = Instant::now() + mgr.cfg.timings.segment_wait;
        loop {
            // Subscribe before looking, so a segment that lands in between is not missed.
            let mut progress = j.progress.subscribe();
            let mut done = j.done.subscribe();
            if file_ready(&p) {
                return Ok(p);
            }
            if *done.borrow() {
                if file_ready(&p) {
                    return Ok(p);
                }
                if j.stopped.load(Ordering::Relaxed) {
                    // Stopped on purpose, which says nothing about this segment: usually a seek elsewhere took the stream
                    // over. Wait for whatever runs now if it will get here, and give way to the newer request if not.
                    j = self.after_stop(n, from).await?;
                    continue;
                }
                if level_to(j.hw.level) < self.fallback.load(Ordering::Relaxed) {
                    // It failed using the chip (see hw_exit): the same again with less of it.
                    j = self.start_for(n, from).await?;
                    continue;
                }
                return Err(HlsError::Failed { segment: n, said: j.said(2000) });
            }
            tokio::select! {
                _ = progress.changed() => {}
                _ = done.wait_for(|d| *d) => {}
                () = tokio::time::sleep_until(deadline) => {
                    if file_ready(&p) {
                        return Ok(p);
                    }
                    // What FFmpeg said goes to the log only: the error reaches viewers, and a cut-off path in it would get
                    // past what hides paths from them.
                    tracing::warn!(target: "transcode", session = %self.log_session(), segment = n, ffmpeg = %j.said(500), "a segment took too long");
                    return Err(j.too_slow(n));
                }
            }
        }
    }

    /// Seeks: starts FFmpeg at the segment holding `sec` unless a run will get there soon, and returns that segment's
    /// number, which is keyframe-aligned (keyframes are forced at every segment start) (LIB2-046). The newest seek wins: an
    /// older request waiting for another place gives way ([`HlsError::Superseded`]). Ask for the segment itself next.
    pub async fn seek(self: &Arc<Self>, sec: f64) -> Result<u32, HlsError> {
        self.touch();
        let _asking = AskGuard::new(&self.asking);
        let n = ((sec.max(0.0) / self.seg_sec()) as u32).min(self.segment_count() - 1);
        if self.spec.growing {
            return Ok(n);
        }
        self.last_asked.store(i64::from(n), Ordering::Relaxed);
        let from = if self.spec.hold_last_frame { 0 } else { n };
        self.start_for(n, from).await?;
        Ok(n)
    }

    /// Whether the running job (if any) won't reach segment `n` soon.
    fn wants_start(&self, st: &State, n: u32) -> bool {
        match &st.job {
            None => true,
            Some(j) => {
                j.finished()
                    || n < j.start_seg
                    || (!self.spec.hold_last_frame
                        && i64::from(n) > j.last() + i64::from(pace::pieces(6, self.seg_sec())))
            }
        }
    }

    /// Ends the running FFmpeg, if any, and returns its job so the caller can wait for it to be gone (it doesn't wait
    /// itself: the caller holds the session's lock).
    #[track_caller]
    fn stop_locked(st: &mut State) -> Option<Arc<Job>> {
        let j = st.job.take()?;
        j.stop();
        Some(j)
    }

    /// Stops the running FFmpeg (the limit on transcodes, a rest).
    #[track_caller]
    pub fn stop_run(&self) {
        Self::stop_locked(&mut self.st());
    }

    /// Returns a job that will produce segment `n` for a request that gives up when its future is dropped, starting FFmpeg
    /// at segment `from` if nothing running will get there soon.
    ///
    /// Seeks come in bursts (a viewer pressing skip five times, or dragging along the timeline), and each one would
    /// otherwise stop FFmpeg and start another. The newest request wins: one that finds a newer one asked for a start
    /// meanwhile gives way ([`HlsError::Superseded`]) without starting anything, and one whose viewer has gone starts
    /// nothing either. A run that is stopped is waited for before the next one starts.
    async fn start_for(self: &Arc<Self>, n: u32, from: u32) -> Result<Arc<Job>, HlsError> {
        let mgr = self.mgr()?;
        let t = &mgr.cfg.timings;
        let (mine, old, burst) = {
            let mut st = self.st();
            if st.ended {
                return Err(HlsError::Ended);
            }
            if !self.wants_start(&st, n) {
                return st.job.clone().ok_or(HlsError::Ended);
            }
            let mine = self.starts.fetch_add(1, Ordering::SeqCst) + 1;
            let old = Self::stop_locked(&mut st);
            let burst = st.last_start.is_some_and(|t0| Instant::now().saturating_duration_since(t0) < t.burst_gap);
            (mine, old, burst)
        };
        if let Some(old) = old {
            old.wait_gone(t.exit_wait).await;
        }
        if burst {
            // FFmpeg was started a moment ago: another seek is likely on its way, and starting FFmpeg for a place the viewer
            // is already leaving costs more than this short wait.
            tokio::time::sleep(t.burst_settle).await;
        }
        // Without the session's lock: both look at the other sessions.
        self.spare_slow_chip(&mgr);
        mgr.make_room(self)?;
        loop {
            let running = {
                let mut st = self.st();
                if !self.wants_start(&st, n) {
                    // Another request for this stream got here first.
                    return st.job.clone().ok_or(HlsError::Ended);
                }
                if self.starts.load(Ordering::SeqCst) != mine {
                    return Err(HlsError::Superseded);
                }
                if st.ended {
                    // Let go of while this request waited for the old run to go.
                    return Err(HlsError::Ended);
                }
                let running = Self::stop_locked(&mut st);
                match running {
                    Some(r) if !r.finished() => r,
                    _ => return self.start_locked(&mgr, &mut st, from),
                }
            };
            // Something else (a resumed run) started meanwhile: let it go first, as above.
            running.wait_gone(t.exit_wait).await;
        }
    }

    /// What a request waiting for segment `n` does when the run it waited on was stopped on purpose: wait on the run that
    /// replaced it if that will make `n`, start one if nothing runs (a rest, or the limit on transcodes, stopped it), and
    /// give way to a newer request if that moved the stream elsewhere.
    async fn after_stop(self: &Arc<Self>, n: u32, from: u32) -> Result<Arc<Job>, HlsError> {
        let moved = {
            let st = self.st();
            let moved = st.job.as_ref().is_some_and(|j| !j.finished());
            if moved && !self.wants_start(&st, n) {
                return st.job.clone().ok_or(HlsError::Ended);
            }
            moved
        };
        if moved || self.last_asked.load(Ordering::Relaxed) != i64::from(n) {
            return Err(HlsError::Superseded);
        }
        self.start_for(n, from).await
    }

    /// Starts FFmpeg again when it rested (far ahead, or paused) and the viewer is nearing the end of what is ready.
    async fn wake(self: &Arc<Self>, n: u32) {
        if self.spec.hold_last_frame {
            return;
        }
        // A job that ended by itself reached the end, or failed.
        if self.st().job.is_some() {
            return;
        }
        let end = (n + self.wake_ahead()).min(self.segment_count());
        for i in (n + 1)..end {
            if !file_ready(&self.seg_path(i)) {
                if let Err(e) = self.start_for(i, i).await {
                    self.log_failed_start("could not resume a transcode", &e);
                }
                return;
            }
        }
    }

    /// Removes segments far behind the viewer, so a long film doesn't fill a small disk with what was watched an hour ago.
    fn prune(&self, n: u32) {
        let (from, to) = {
            let mut st = self.st();
            if st.last_prune.is_some_and(|t| Instant::now().saturating_duration_since(t) < PRUNE_EVERY) {
                return;
            }
            st.last_prune = Some(Instant::now());
            let to = n.saturating_sub(pace::pieces(KEEP_BEHIND_SEGS, self.seg_sec()));
            let from = st.pruned_to;
            st.pruned_to = st.pruned_to.max(to);
            (from, to)
        };
        for i in from..to {
            let _ = std::fs::remove_file(self.seg_path(i));
        }
    }

    /// Starts FFmpeg on the first segment in the background (if nothing has been produced yet) so a stream the viewer is
    /// about to see is ready sooner.
    pub async fn warm(self: &Arc<Self>) {
        let busy = self.st().job.is_some() || file_ready(&self.seg_path(0));
        if busy {
            return;
        }
        if let Err(e) = self.start_for(0, 0).await {
            self.log_failed_start("could not start a transcode ahead of the viewer", &e);
        }
    }

    /// Starts FFmpeg at the segment holding `sec`, if nothing there is made or being made, so that a stream a player is
    /// about to fetch is ready sooner: the player still has the master playlist, the media playlist and the segment to ask
    /// for, each a round trip, which on a slow connection is a second or more.
    pub async fn warm_at(self: &Arc<Self>, sec: f64) {
        let n = (sec / self.seg_sec()) as i64;
        if self.spec.growing || self.spec.hold_last_frame || n < 0 || n >= i64::from(self.segment_count()) {
            return;
        }
        let n = n as u32;
        // A stream already converting is someone's: starting it at another place would take it away from them.
        let busy = self.st().job.as_ref().is_some_and(|j| !j.finished()) || file_ready(&self.seg_path(n));
        if busy {
            return;
        }
        self.last_asked.store(i64::from(n), Ordering::Relaxed);
        if let Err(e) = self.start_for(n, n).await {
            self.log_failed_start("could not start a transcode ahead of the viewer", &e);
        }
    }

    /// For starts nobody is waiting on, so nobody receives the error. A server at its limit will try again when the viewer
    /// gets there.
    fn log_failed_start(&self, msg: &str, e: &HlsError) {
        let id = self.log_session();
        if matches!(e, HlsError::Busy | HlsError::Superseded | HlsError::Ended) {
            tracing::debug!(target: "transcode", session = %id, err = %e, "{msg}");
        } else {
            tracing::warn!(target: "transcode", session = %id, err = %e, "{msg}");
        }
    }

    /// Lets the other rungs of this stream's ladder rest once nobody asks for them: a player takes one rung at a time, and
    /// a rung it left would otherwise run on far ahead, for nobody, taking the processor the new rung needs.
    fn rest_siblings(self: &Arc<Self>, mgr: &Arc<Manager>) {
        let Some(g) = &self.spec.group else { return };
        let asked = Instant::now();
        for o in mgr.group(g) {
            if Arc::ptr_eq(&o, self) || !o.active() {
                continue;
            }
            let rest = mgr.cfg.timings.sibling_rest;
            tokio::spawn(async move {
                tokio::time::sleep(rest).await;
                if o.st().last_used < asked {
                    tracing::debug!(target: "transcode", session = %o.log_session(), "resting: the player moved to another rung");
                    o.stop_run();
                }
            });
        }
    }

    /// Stops the run and removes the segments. It waits for the process to go: an open file can't be deleted on Windows, and
    /// a process that is still writing would put files back in the folder.
    async fn stop_and_clean(&self, wait: Duration) {
        let job = {
            let mut st = self.st();
            st.pruned_to = 0;
            st.cleaned = true;
            Self::stop_locked(&mut st)
        };
        if let Some(j) = job {
            j.wait_gone(wait).await;
        }
        self.news.send_modify(|n| n.over = true);
        let _ = tokio::fs::remove_dir_all(&self.dir).await;
    }

    fn end(&self) {
        self.st().ended = true;
        self.news.send_modify(|n| n.over = true);
        self.over.send_replace(true);
    }

    // --- FFmpeg -----------------------------------------------------------------------------------------------------

    /// Starts FFmpeg from segment `from`. Called with the session's lock held, which it takes as `st`.
    fn start_locked(self: &Arc<Self>, mgr: &Arc<Manager>, st: &mut State, from: u32) -> Result<Arc<Job>, HlsError> {
        // The segments of an idle session may have been cleaned up.
        if let Err(e) = std::fs::create_dir_all(&self.dir) {
            tracing::warn!(target: "transcode", session = %st.log_id, dir = %self.dir.display(), err = %e, "could not make the stream's folder");
        }
        let hw = self.choose(mgr, self.preset());
        let params = CommandParams {
            dir: &self.dir,
            hw: &hw,
            rate: self.rate(),
            readrate_burst: mgr.cfg.readrate_burst,
            cpus: mgr.cfg.cpus,
            host_cpus: mgr.cfg.host_cpus,
        };
        let cmd = command_line(&self.spec_now(), from, &params);
        let id = st.log_id.clone();
        if let Some(why) = why_processor(&self.spec, &hw, mgr.cfg.selector.report().as_ref()) {
            // Why not the graphics chip, in words: what an owner with one needs to put right. Said once per run.
            tracing::info!(target: "transcode", session = %id, segment = from, encoder = %cmd.encoder, height = self.spec.max_height.unwrap_or(0), level = ?hw.level, why_not_gpu = %why, "transcode started");
        } else {
            tracing::info!(target: "transcode", session = %id, segment = from, encoder = %cmd.encoder, height = self.spec.max_height.unwrap_or(0), gpu_pipeline = hw.on_gpu(), gpu_tone_map = hw.placebo, level = ?hw.level, "transcode started");
        }
        // The folder is named by the stream's id, which for a playback is its address: it is not written out.
        let cmdline = hide_stream_name(redact_args(&cmd.args), &self.dir);
        tracing::debug!(target: "transcode", session = %id, args = %cmdline, "ffmpeg command");
        let job = Job::new(from, hw, cmd.encoder.clone());
        let child = Child::spawn(&mgr.cfg.ffmpeg, &cmd.args, true, Stdio::null(), Stdio::piped()).map_err(|e| {
            tracing::error!(target: "transcode", session = %id, err = %e, args = %cmdline, "ffmpeg could not start");
            // The place kept for it is free again.
            st.held = None;
            HlsError::Spawn(e.to_string())
        })?;
        st.held = None;
        st.job = Some(job.clone());
        st.last_start = Some(Instant::now());
        st.cleaned = false;
        self.news.send_modify(|n| {
            *n = News { ready: from, encoder: job.encoder.clone(), running: true, over: st.ended, ..News::default() };
        });
        mgr.cfg.selector.started(&job.encoder);
        mgr.sweep_wake.notify_one();
        tokio::spawn(run_job(self.clone(), mgr.clone(), job.clone(), child, cmdline, from));
        Ok(job)
    }

    /// A job that used the chip, or its encoder, ended in failure. The stream's next jobs use less of it (see
    /// [`step_down`]), and when the job failed before it made anything, for a reason other than the chip being full, other
    /// streams of the same kind don't try that either.
    fn hw_exit(&self, mgr: &Manager, j: &Job) {
        if !j.broke() {
            return;
        }
        // A picture that is copied, or left out, never came near the chip.
        if self.spec.copy_video || self.spec.no_video {
            return;
        }
        let said = j.said(4000);
        let early = !file_ready(&self.seg_path(j.start_seg));
        let (next, forget) = step_down(&j.hw, early, &said);
        let cur = level_to(j.hw.level);
        if level_to(next) <= cur
            || self.fallback.compare_exchange(cur, level_to(next), Ordering::SeqCst, Ordering::SeqCst).is_err()
        {
            return;
        }
        if let (true, Some(k)) = (forget, &j.hw.key) {
            mgr.cfg.selector.forget(k);
        }
        let tail = if said.len() > 500 { &said[said.len() - 500..] } else { &said[..] };
        tracing::warn!(target: "transcode", session = %self.log_session(), encoder = %j.hw.encoder.codec, gpu_pipeline = j.hw.on_gpu(), gpu_tone_map = j.hw.placebo, level = ?next, for_all = forget, ffmpeg = %tail, "FFmpeg failed using the graphics chip: the stream goes on with less of it");
    }

    /// Whether the processor could make this stream as fast as it plays, beside what it makes now. Call without a session's
    /// lock.
    fn processor_could(&self, mgr: &Manager) -> bool {
        let cores = usize::try_from(mgr.cfg.cpus).unwrap_or(1);
        let small = (mgr.cfg.small_machine)();
        !self.known_too_much() && processor_has_room(small, cores, mgr.on_processor(self), self.load())
    }

    /// The run uses the graphics chip and nothing of it came for `waited` beyond the time the file takes to read. If the
    /// processor can do it, the stream goes on with that: true, and the run is to end.
    fn chip_is_stuck(&self, mgr: &Manager, j: &Job, waited: Duration) -> bool {
        if !self.processor_could(mgr) {
            return false;
        }
        self.fallback.store(level_to(Level::Software), Ordering::SeqCst);
        *lock(&self.waited_for) = Some((j.encoder.clone(), waited));
        j.chip_stuck.store(true, Ordering::Relaxed);
        tracing::warn!(target: "transcode", session = %self.log_session(), segment = j.start_seg, encoder = %j.hw.encoder.codec, waited_ms = waited.as_millis() as u64, "the graphics chip gave nothing in time: the stream goes on with the processor");
        true
    }

    /// The processor's first piece after a chip that gave none in time: when it came sooner, the chip was what was slow,
    /// and other streams the processor can make don't wait for it for a while.
    fn judge_chip(&self, mgr: &Manager, took: Duration) {
        if let Some((encoder, waited)) = lock(&self.waited_for).take()
            && took < waited
        {
            lock(&mgr.slow_chips).insert(encoder, Instant::now());
        }
    }

    /// Before a run: a chip that kept another stream waiting a moment ago isn't asked when the processor can do it.
    fn spare_slow_chip(&self, mgr: &Manager) {
        if self.fallback.load(Ordering::Relaxed) == level_to(Level::Software)
            || self.spec.copy_video
            || self.spec.no_video
            || self.spec.growing
        {
            return;
        }
        let encoder = self.choose(mgr, self.spec.preset.clone()).encoder.codec;
        let slow = {
            let mut chips = lock(&mgr.slow_chips);
            chips.retain(|_, at| at.elapsed() < stuck::REMEMBER);
            chips.contains_key(&encoder)
        };
        if slow && self.processor_could(mgr) {
            self.fallback.store(level_to(Level::Software), Ordering::SeqCst);
        }
    }

    /// The watch's look at a running job's speed: a job that is slower than the player while the player is close behind it
    /// is restarted with the faster setting, once (LIB2-050).
    fn check_pace(self: &Arc<Self>, j: &Arc<Job>, now: Instant) {
        if self.spec.hold_last_frame || self.spec.copy_video || self.spec.low_latency {
            return;
        }
        let seg_sec = self.seg_sec();
        let speed = lock(&j.meter).note(now, j.last(), seg_sec);
        if speed == 0.0 {
            return;
        }
        let rate = self.rate();
        let lead = j.last() - self.last_asked.load(Ordering::Relaxed);
        if speed >= rate * pace::KEEP_UP_MARGIN || lead >= i64::from(self.wake_ahead()) {
            return;
        }
        {
            let mut slow = lock(&j.slow_since);
            match *slow {
                Some(since) if now.saturating_duration_since(since) < PACE_WINDOW / 2 => return,
                None => {
                    // Behind: say so once, and give it half a window more before acting, so a moment's hiccup (another
                    // stream starting, a scan) doesn't change anything.
                    *slow = Some(now);
                    tracing::info!(target: "transcode", session = %self.log_session(), speed = (speed * 100.0).round() / 100.0, rate, ahead_segments = lead, step = self.step(), "the conversion is slower than the player");
                    return;
                }
                Some(_) => {}
            }
        }
        let step = self.step();
        if step >= self.last_step() || self.pace_step.fetch_max(step + 1, Ordering::SeqCst) > step {
            return;
        }
        if step + 1 == self.last_step()
            && self.fewer().is_some()
            && let (Some(m), Some(pixels)) = (self.mgr.upgrade(), self.spec.pixels())
        {
            // The next stream as big starts with fewer pictures instead of finding out.
            let mut most = lock(&m.too_much);
            let kept = most.filter(|(_, at)| at.elapsed() < pace::REMEMBER_SLOW).map_or(pixels, |(p, _)| p.min(pixels));
            *most = Some((kept, now));
        }
        let from = (j.last() + 1).max(0) as u32;
        tracing::warn!(target: "transcode", session = %self.log_session(), speed = (speed * 100.0).round() / 100.0, rate, from_segment = from, preset = ?self.preset(), "the conversion can't keep up with the player: going on with a faster setting");
        let me = self.clone();
        tokio::spawn(async move {
            if let Err(e) = me.ensure_restart(from).await {
                me.log_failed_start("could not restart a transcode with a faster setting", &e);
            }
        });
    }

    /// What was asked for, with the bitrate as it is now.
    fn spec_now(&self) -> Cow<'_, Spec> {
        let bitrate = lock(&self.bitrate).clone();
        let fewer = self.fewer().filter(|_| self.step() >= self.last_step());
        if bitrate.is_none() && fewer.is_none() {
            return Cow::Borrowed(&self.spec);
        }
        let mut spec = self.spec.clone();
        spec.video_bitrate = bitrate.or(spec.video_bitrate);
        spec.keep_rate = fewer;
        Cow::Owned(spec)
    }

    /// Holds the picture to another bitrate, in kilobits a second, from the segment after the one a player asked for last.
    /// What was made further ahead is made again. False when this stream has no bitrate of its own to change: its picture
    /// is passed through, there is none, or the owner's expert options set it.
    pub async fn set_bitrate(self: &Arc<Self>, kbps: u32) -> Result<bool, HlsError> {
        let s = &self.spec;
        if s.copy_video || s.no_video || s.growing || s.hold_last_frame || !s.quality.video_args.is_empty() {
            return Ok(false);
        }
        let rate = Some(format!("{kbps}k"));
        if self.spec_now().video_bitrate == rate {
            return Ok(true);
        }
        *lock(&self.bitrate) = rate;
        let mgr = self.mgr()?;
        let (old, started) = {
            let mut st = self.st();
            if st.ended {
                return Err(HlsError::Ended);
            }
            (Self::stop_locked(&mut st), st.last_start.is_some())
        };
        if !started {
            return Ok(true); // nothing was made yet
        }
        let running = old.is_some();
        if let Some(old) = old {
            old.wait_gone(mgr.cfg.timings.exit_wait).await;
        }
        // A player may be fetching the next segment this moment, so that one stays as it is.
        let from = u32::try_from(self.last_asked.load(Ordering::Relaxed) + 2).unwrap_or(0);
        for n in from..self.segment_count() {
            let _ = std::fs::remove_file(self.seg_path(n));
        }
        // The next one may not be made yet: then it is the first to make.
        let next = if from > 0 && !file_ready(&self.seg_path(from - 1)) { from - 1 } else { from };
        if running && next < self.segment_count() {
            match self.start_for(next, next).await {
                // A player's own request got there first, or its next one starts it.
                Ok(_) | Err(HlsError::Superseded | HlsError::Busy) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }

    /// Stops the running job and starts one at segment `from`, with what the stream's settings are now.
    async fn ensure_restart(self: &Arc<Self>, from: u32) -> Result<(), HlsError> {
        let mgr = self.mgr()?;
        let old = {
            let mut st = self.st();
            match &st.job {
                Some(j) if !j.finished() && from < self.segment_count() => Self::stop_locked(&mut st),
                _ => return Ok(()),
            }
        };
        if let Some(old) = old {
            old.wait_gone(mgr.cfg.timings.exit_wait).await;
        }
        self.start_for(from, from).await.map(|_| ())
    }
}

/// How often a request waiting for a growing stream's file looks for it: often at first (a stream's first segment is usually
/// there within a second or two), then less.
fn poll_every(deadline: Instant) -> Duration {
    if deadline.saturating_duration_since(Instant::now()) > Duration::from_secs(47) {
        Duration::from_millis(20)
    } else {
        Duration::from_millis(100)
    }
}

/// The wait for a run's first piece from the graphics chip.
struct ChipWait {
    started: Instant,
    /// How long the file takes to give what the piece needs, once that is known.
    needs: Arc<OnceLock<Duration>>,
}

impl ChipWait {
    /// None for a run the chip has no part in, and for one whose source can't be timed: nothing is concluded then.
    fn new(s: &Session, job: &Job, started: Instant) -> Option<ChipWait> {
        let spec = &s.spec;
        let chip = job.hw.encoder.is_hardware() || job.hw.pipe.is_some() || job.hw.placebo;
        if !chip || spec.copy_video || spec.no_video || spec.growing || job.hw.level == Level::Software {
            return None;
        }
        let [input] = spec.inputs.as_slice() else { return None };
        let path = input.single_file()?.to_path_buf();
        let (length, duration) = (s.seg_sec(), spec.duration);
        let at = f64::from(job.start_seg) * length;
        let needs = Arc::new(OnceLock::new());
        let told = needs.clone();
        tokio::task::spawn_blocking(move || {
            if let Some(d) = stuck::reading(&path, at, length, duration) {
                let _ = told.set(d);
            }
        });
        Some(ChipWait { started, needs })
    }

    /// How long it has been, once that is too long.
    fn over(&self) -> Option<Duration> {
        let waited = self.started.elapsed();
        (waited > self.needs.get()?.saturating_add(stuck::PATIENCE)).then_some(waited)
    }
}

/// Owns one run of FFmpeg: reads what it says, looks at the segments it makes, rests it when it is far enough ahead, and
/// sees it out. Ends with the process; while nothing runs, nothing runs here.
/// The text with the stream folder's own name taken out; where the folder lies stays readable.
fn hide_stream_name(text: String, dir: &std::path::Path) -> String {
    match dir.file_name() {
        Some(name) => text.replace(&*name.to_string_lossy(), "(stream)"),
        None => text,
    }
}

async fn run_job(s: Arc<Session>, mgr: Arc<Manager>, job: Arc<Job>, mut child: Child, cmdline: String, from: u32) {
    let started = Instant::now();
    let err_task = child.inner_mut().stderr.take().map(|mut r| {
        let job = job.clone();
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            let mut buf = [0u8; 8 << 10];
            while let Ok(n) = r.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                lock(&job.stderr).write(&buf[..n]);
            }
        })
    });
    let count = s.segment_count();
    let mut chip = ChipWait::new(&s, &job, started);
    let status = loop {
        let wait =
            if s.asking.load(Ordering::Relaxed) > 0 { Duration::from_millis(25) } else { Duration::from_millis(250) };
        tokio::select! {
            st = child.wait() => break st.ok(),
            () = job.kill.notified() => {
                let _ = child.kill().await;
                break child.wait().await.ok();
            }
            () = tokio::time::sleep(wait) => {}
        }
        // Tracks the newest finished segment so a request can tell "coming soon" from "needs a restart".
        let mut last = job.last();
        let mut n = (last + 1).max(0) as u32;
        while n < count && file_ready(&s.seg_path(n)) {
            last = i64::from(n);
            n += 1;
        }
        if last != job.last() {
            if job.last() < i64::from(job.start_seg) {
                s.judge_chip(&mgr, started.elapsed());
            }
            job.last_seg.store(last, Ordering::Relaxed);
            job.progress.send_replace(last);
        }
        if last >= i64::from(job.start_seg) {
            chip = None;
        } else if let Some(waited) = chip.as_ref().and_then(ChipWait::over) {
            chip = None;
            if s.chip_is_stuck(&mgr, &job, waited) {
                let _ = child.kill().await;
                break child.wait().await.ok();
            }
        }
        let moved = i64::from(s.news.borrow().ready) != last + 1;
        s.check_pace(&job, Instant::now());
        if moved {
            s.news.send_modify(|n| {
                n.ready = u32::try_from(last + 1).unwrap_or(0);
                n.speed = lock(&job.meter).speed();
            });
        }
        // Far enough ahead of the viewer: rest (wake starts it again).
        if !s.spec.hold_last_frame && last - s.last_asked.load(Ordering::Relaxed) > i64::from(s.rest_ahead()) {
            tracing::debug!(target: "transcode", session = %s.log_session(), at = last, "resting: far ahead of the viewer");
            {
                let mut st = s.st();
                if st.job.as_ref().is_some_and(|j| Arc::ptr_eq(j, &job)) {
                    st.job = None;
                }
            }
            let _ = job.stopped_by.set(std::panic::Location::caller());
            job.stopped.store(true, Ordering::Relaxed);
            let _ = child.kill().await;
            break child.wait().await.ok();
        }
    };
    if let Some(t) = err_task {
        let _ = tokio::time::timeout(Duration::from_secs(2), t).await;
    }
    let ok = status.as_ref().is_some_and(std::process::ExitStatus::success);
    job.failed.store(!ok, Ordering::Relaxed);
    mgr.cfg.selector.ended(&job.encoder);
    s.hw_exit(&mgr, &job);
    // One last look: segments finished just before the end count.
    let mut last = job.last();
    let mut n = (last + 1).max(0) as u32;
    while n < count && file_ready(&s.seg_path(n)) {
        last = i64::from(n);
        n += 1;
    }
    job.last_seg.store(last, Ordering::Relaxed);
    job.progress.send_replace(last);
    // Before the run counts as gone, so that what the next one says comes after.
    s.news.send_modify(|n| {
        n.ready = u32::try_from(last + 1).unwrap_or(0);
        n.running = false;
    });
    job.done.send_replace(true);
    let stuck = job.chip_stuck.load(Ordering::Relaxed);
    if stuck && s.asking.load(Ordering::Relaxed) == 0 {
        // Nobody waits on it this moment (a request that does starts the next run itself): go on for the next one.
        let me = s.clone();
        tokio::spawn(async move {
            if let Err(e) = me.start_for(from, from).await {
                me.log_failed_start("could not go on with the processor", &e);
            }
        });
    }
    let stopped = stuck || job.stopped.load(Ordering::Relaxed);
    let said = hide_stream_name(job.said(1500), &s.dir);
    let reason =
        status.as_ref().map_or_else(|| "could not be waited for".to_string(), wms_media::proc::describe_status);
    let id = s.log_session();
    let ran = started.elapsed();
    // A run that ends before it made its first piece leaves a request without an answer: that is always said.
    let nothing = job.last() < i64::from(job.start_seg);
    if nothing && stopped {
        let by = job.stopped_by.get().map_or_else(|| "the graphics chip gave nothing".to_string(), ToString::to_string);
        tracing::info!(target: "transcode", session = %id, process = "ffmpeg", reason = %reason, segment = from, ran_ms = ran.as_millis() as u64, stopped_by = %by, stderr = %said, "a conversion was stopped before its first piece");
    } else if nothing && ok {
        tracing::warn!(target: "transcode", session = %id, process = "ffmpeg", reason = %reason, segment = from, ran_ms = ran.as_millis() as u64, stderr = %said, args = %cmdline, "a conversion ended without making anything");
    } else if stopped {
        tracing::debug!(target: "transcode", session = %id, process = "ffmpeg", reason = %reason, segment = from, ran_ms = ran.as_millis() as u64, stderr = %said, "process ended");
    } else if !ok {
        tracing::warn!(target: "transcode", session = %id, process = "ffmpeg", reason = %reason, segment = from, ran_ms = ran.as_millis() as u64, stderr = %said, args = %cmdline, "process ended");
    } else if !said.is_empty() {
        // It finished, but had something to say: a damaged file often ends like this.
        tracing::info!(target: "transcode", session = %id, process = "ffmpeg", reason = %reason, segment = from, ran_ms = ran.as_millis() as u64, stderr = %said, "process ended");
    } else {
        tracing::debug!(target: "transcode", session = %id, process = "ffmpeg", reason = %reason, segment = from, ran_ms = ran.as_millis() as u64, "process ended");
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// The manager

struct Manager {
    cfg: Config,
    map: Mutex<HashMap<String, Arc<Session>>>,
    dir_seq: AtomicU64,
    /// Pixels a second that a stream fell behind with, and when.
    too_much: Mutex<Option<(f64, Instant)>>,
    /// The graphics chips' encoders that kept a stream waiting which the processor then made at once, and when.
    slow_chips: Mutex<HashMap<String, Instant>>,
    /// Conversions running outside the sessions.
    outside: Arc<AtomicUsize>,
    sweep_wake: Arc<Notify>,
}

impl Drop for Manager {
    fn drop(&mut self) {
        self.sweep_wake.notify_one(); // the sweep sees nothing to upgrade and ends
    }
}

/// The sessions: at most [`Config::max_sessions`], each with its folder, its FFmpeg and its state (LIB2-030).
#[derive(Clone)]
pub struct Sessions {
    inner: Arc<Manager>,
}

impl Sessions {
    /// Starts the engine: clears what an earlier run left in the transcode folder (only folders of the kind a stream
    /// makes), makes the folder, and starts the sweep. Needs a tokio runtime.
    pub fn new(mut cfg: Config) -> Sessions {
        cfg.max_transcodes = cfg.max_transcodes.max(1);
        cfg.root = std::path::absolute(&cfg.root).unwrap_or(cfg.root);
        clean_root(&cfg.root);
        if let Err(e) = std::fs::create_dir_all(&cfg.root) {
            tracing::error!(target: "transcode", dir = %cfg.root.display(), err = %e, "could not make the transcode folder");
        }
        let inner = Arc::new(Manager {
            cfg,
            map: Mutex::new(HashMap::new()),
            dir_seq: AtomicU64::new(0),
            too_much: Mutex::new(None),
            slow_chips: Mutex::default(),
            outside: Arc::default(),
            sweep_wake: Arc::new(Notify::new()),
        });
        tokio::spawn(sweeper(Arc::downgrade(&inner)));
        Sessions { inner }
    }

    /// The setup.
    pub fn config(&self) -> &Config {
        &self.inner.cfg
    }

    /// The session with this id, if there is one.
    pub fn get(&self, id: &str) -> Option<Arc<Session>> {
        self.inner.get(id)
    }

    /// How many sessions are held.
    pub fn len(&self) -> usize {
        lock(&self.inner.map).len()
    }

    /// Whether no session is held.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many streams are being converted right now, so slow background work can give way to them.
    pub fn active_count(&self) -> usize {
        let map = lock(&self.inner.map);
        map.values().filter(|s| s.active()).count()
    }

    /// What a stream made to this spec would use, before any job runs, or what the session of that id uses now
    /// (LIB2-058).
    pub fn plan_work(&self, spec: &Spec) -> Work {
        if let Some(s) = self.get(&spec.id) {
            return s.work();
        }
        let level = Level::Gpu;
        let src = HwSource {
            codec: spec.video_codec.clone(),
            pix_fmt: spec.pix_fmt.clone(),
            video_filter: spec.video_filter.clone(),
            tone_map: spec.tone_map,
            subs: spec.burn.is_some(),
            cpu_only: spec.copy_video
                || spec.no_video
                || spec.hold_last_frame
                || !spec.holes.is_empty()
                || !spec.quality.video_args.is_empty(),
            target_codec: spec.target_codec.clone(),
            cap_rate: spec.cap_rate(),
        };
        let hc = self.inner.cfg.selector.choose(&ChoiceRequest {
            level,
            preset: spec.preset.as_deref(),
            quality: &spec.quality,
            source: src,
        });
        hc.work(spec.copy_video || spec.no_video)
    }

    /// A place for a conversion outside the sessions, such as a live stream or a still: they count against the same
    /// limit. None when there is no room.
    pub fn slot(&self, load: Load) -> Option<Slot> {
        let mut map = lock(&self.inner.map);
        self.inner.room(&mut map, None, load).then(|| {
            let units = self.inner.cost(load);
            self.inner.outside.fetch_add(units, Ordering::SeqCst);
            Slot { outside: self.inner.outside.clone(), units }
        })
    }

    /// Takes a stream's place as its request is accepted, so that two asked for at once aren't both promised the last one.
    /// It is kept until the first run starts, or given back after [`Timings::claim`] when nobody comes. False when there
    /// is no room.
    pub fn hold(&self, s: &Arc<Session>) -> bool {
        if s.spec.growing {
            return true;
        }
        let load = Load { chip: chip_of(&s.work()), ..s.load() };
        let mut map = lock(&self.inner.map);
        if s.active() || s.held() {
            return true;
        }
        let fits = self.inner.room(&mut map, Some(s), load);
        if fits {
            s.st().held = Some(Instant::now() + self.inner.cfg.timings.claim);
        }
        fits
    }

    /// Brings a conversion down on a small machine (LIB2-051): see [`pace::cap_for_machine`]. Says whether it did.
    pub fn cap_for_machine(&self, spec: &mut Spec) -> bool {
        let small = (self.inner.cfg.small_machine)();
        let hardware = small && spec.height.unwrap_or(0) > 0 && self.plan_work(spec).gpu_encode;
        pace::cap_for_machine(spec, small, hardware)
    }

    /// The session with this spec's id, making it if needed. A growing stream is started at once (a remux needs no
    /// request to keep going, and its playlist waits for it). The oldest session gives way when the limit is reached.
    ///
    /// # Errors
    /// [`HlsError::BadName`] when the id isn't one whose folder the clean-up would recognise.
    pub async fn ensure(&self, spec: Spec) -> Result<Arc<Session>, HlsError> {
        let (s, created) = self.inner.ensure(spec)?;
        if created && s.spec.growing {
            s.warm().await; // without the manager's lock: starting FFmpeg takes time, and other streams wait on it
        }
        Ok(s)
    }

    /// As [`Sessions::ensure`], for a stream somebody is likely to play next: its first segment is made at once. Until
    /// it is asked for it takes nobody's place, gives way to a stream that is, and ends after
    /// [`Timings::unasked_after`].
    ///
    /// # Errors
    /// [`HlsError::Busy`] when there is no room for it, and otherwise whatever kept it from starting. It is gone then.
    pub async fn ensure_ahead(&self, spec: Spec) -> Result<Arc<Session>, HlsError> {
        if self.len() >= self.inner.cfg.max_sessions {
            return Err(HlsError::Busy);
        }
        let (s, created) = self.inner.ensure(spec)?;
        if !created {
            return Ok(s);
        }
        s.unasked.store(true, Ordering::Relaxed);
        self.inner.sweep_wake.notify_one();
        if let Err(e) = s.start_for(0, 0).await {
            self.stop(&s.spec.id).await;
            return Err(e);
        }
        Ok(s)
    }

    /// Puts a stream made to `spec` in the place of the one running under its id: the same addresses, made anew from
    /// the next request on.
    ///
    /// # Errors
    /// [`HlsError::Ended`] when there is no stream with that id.
    pub fn replace(&self, spec: Spec) -> Result<(), HlsError> {
        let old = self.inner.replace(spec)?;
        old.end();
        let wait = self.inner.cfg.timings.exit_wait;
        tokio::spawn(async move {
            old.stop_and_clean(wait).await;
            let _ = std::fs::remove_dir_all(&old.dir);
        });
        Ok(())
    }

    /// Ends and deletes a session.
    pub async fn stop(&self, id: &str) {
        self.inner.stop(id).await;
    }

    /// Ends every session (shutdown).
    pub async fn stop_all(&self) {
        let all: Vec<Arc<Session>> = std::mem::take(&mut *lock(&self.inner.map)).into_values().collect();
        for s in all {
            s.end();
            s.stop_and_clean(self.inner.cfg.timings.exit_wait).await;
        }
    }

    /// One viewer is done with a stream; it stops when nobody else has used it lately (LIB2-033). A ladder's rungs are left
    /// together.
    pub async fn leave(&self, id: &str, viewer: &str) {
        let Some(s) = self.get(id) else { return };
        if let Some(g) = &s.spec.group {
            for o in self.inner.group(g) {
                self.inner.leave(&o, viewer).await;
            }
            return;
        }
        self.inner.leave(&s, viewer).await;
    }

    /// As [`Sessions::leave`] for a page that is going away (the tab closed, reloaded, or went to another address): the
    /// request saying so can reach the server after the next page has already opened the same stream, and stopping it then
    /// cut that page's conversion off part way. So it waits a moment, and leaves only if nothing has asked for the stream
    /// since and no request is still waiting on it (LIB2-034).
    pub fn leave_soon(&self, id: &str, viewer: &str) {
        let Some(s) = self.get(id) else { return };
        let at = Instant::now();
        let this = self.clone();
        let (id, viewer) = (id.to_string(), viewer.to_string());
        let grace = self.inner.cfg.timings.gone_grace;
        tokio::spawn(async move {
            tokio::time::sleep(grace).await;
            let same = this.get(&id).is_some_and(|c| Arc::ptr_eq(&c, &s));
            if !same || s.st().last_used > at || s.asking.load(Ordering::Relaxed) > 0 {
                return;
            }
            this.leave(&id, &viewer).await;
        });
    }

    /// One viewer has moved to the stream `keep`: every other stream whose id starts with `prefix` (the same film in another
    /// size or with other tracks) that this viewer used is left, and stops now unless someone else is watching it. A viewer
    /// converts one stream of a film at a time: on a small machine the stream a player stepped down from, still converting
    /// next to the new one, kept both slower than the film and the picture black. Streams of a ladder are left together,
    /// and growing streams are left alone (LIB2-034).
    pub async fn leave_others(&self, viewer: &str, prefix: &str, keep: &str) {
        if viewer.is_empty() || prefix.is_empty() {
            return;
        }
        let group = self.get(keep).and_then(|k| k.spec.group.clone());
        let others: Vec<Arc<Session>> = {
            let map = lock(&self.inner.map);
            map.iter()
                .filter(|(id, s)| {
                    id.as_str() != keep
                        && id.starts_with(prefix)
                        && !(group.is_some() && s.spec.group == group)
                        && !s.spec.growing
                        && s.st().viewers.contains_key(viewer)
                })
                .map(|(_, s)| s.clone())
                .collect()
        };
        for s in others {
            self.inner.leave(&s, viewer).await;
        }
    }

    /// Sweeps once: idle streams rest, idle sessions are cleaned, old ones are forgotten (LIB2-032). The timer does this by
    /// itself; this is for tests and for a caller that wants it now.
    pub async fn sweep_once(&self) {
        self.inner.sweep_once().await;
    }
}

async fn sweeper(weak: Weak<Manager>) {
    loop {
        let Some(m) = weak.upgrade() else { return };
        m.sweep_once().await;
        let deadline = m.next_deadline();
        let wake = m.sweep_wake.clone();
        // Drop the strong handle while asleep: when the last `Sessions` goes, so does the sweep.
        let notified = wake.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        drop(m);
        match deadline {
            Some(at) => {
                tokio::select! {
                    () = tokio::time::sleep_until(at) => {}
                    () = &mut notified => {}
                }
            }
            None => notified.await,
        }
    }
}

impl Manager {
    fn get(&self, id: &str) -> Option<Arc<Session>> {
        lock(&self.map).get(id).cloned()
    }

    fn group(&self, name: &str) -> Vec<Arc<Session>> {
        lock(&self.map).values().filter(|s| s.spec.group.as_deref() == Some(name)).cloned().collect()
    }

    /// Swaps the stream under an id for a new one, and gives the old. Nobody looking meanwhile finds the id empty.
    fn replace(self: &Arc<Self>, spec: Spec) -> Result<Arc<Session>, HlsError> {
        let mut map = lock(&self.map);
        let old = map.remove(&spec.id).ok_or(HlsError::Ended)?;
        match self.add(&mut map, spec) {
            Ok(_) => Ok(old),
            Err(e) => {
                map.insert(old.spec.id.clone(), old);
                Err(e)
            }
        }
    }

    fn ensure(self: &Arc<Self>, spec: Spec) -> Result<(Arc<Session>, bool), HlsError> {
        let mut map = lock(&self.map);
        if let Some(s) = map.get(&spec.id) {
            return Ok((s.clone(), false));
        }
        self.add(&mut map, spec).map(|s| (s, true))
    }

    /// Makes a stream and keeps it. Call with the map locked.
    fn add(
        self: &Arc<Self>,
        map: &mut HashMap<String, Arc<Session>>,
        mut spec: Spec,
    ) -> Result<Arc<Session>, HlsError> {
        if !valid_id(&spec.id) {
            return Err(HlsError::BadName(spec.id));
        }
        if map.len() >= self.cfg.max_sessions {
            Self::drop_oldest(map);
        }
        if spec.segment_sec <= 0.0 {
            spec.segment_sec = spec.segment_len();
        }
        let log_id = spec.log_session.clone().unwrap_or_else(|| spec.id.clone());
        // Its own folder, never the one a stopped stream with this id may still be clearing.
        let seq = self.dir_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let dir = self.cfg.root.join(session_dir_name(&spec.id, seq));
        let rate = if spec.rate > 0.0 { pace::clamp_rate(spec.rate).map_or(0, f64::to_bits) } else { 0 };
        let growing = spec.growing;
        let id = spec.id.clone();
        let _ = std::fs::create_dir_all(&dir); // tried again before FFmpeg starts, which logs a failure
        let s = Arc::new(Session {
            spec,
            dir,
            mgr: Arc::downgrade(self),
            state: Mutex::new(State {
                job: None,
                last_used: Instant::now(),
                last_start: None,
                pruned_to: 0,
                last_prune: None,
                viewers: HashMap::new(),
                held: None,
                ended: false,
                cleaned: false,
                log_id,
            }),
            last_asked: AtomicI64::new(0),
            asking: AtomicU32::new(0),
            starts: AtomicU64::new(0),
            fallback: AtomicU32::new(0),
            waited_for: Mutex::new(None),
            rate: AtomicU64::new(rate),
            pace_step: AtomicU32::new(0),
            bitrate: Mutex::new(None),
            allowed: Mutex::new(None),
            news: watch::channel(News::default()).0,
            unasked: AtomicBool::new(false),
            over: watch::channel(false).0,
        });
        if growing {
            self.evict_growing(map, self.cfg.max_growing.saturating_sub(1));
        }
        map.insert(id, s.clone());
        self.sweep_wake.notify_one();
        Ok(s)
    }

    /// Ends the least recently used stream. Call with the map locked.
    fn drop_oldest(map: &mut HashMap<String, Arc<Session>>) {
        let oldest = map.iter().min_by_key(|(_, s)| s.st().last_used).map(|(k, _)| k.clone());
        if let Some(s) = oldest.and_then(|k| map.remove(&k)) {
            s.end();
            s.stop_run();
            let _ = std::fs::remove_dir_all(&s.dir);
        }
    }

    /// Ends the longest-unused growing streams, leaving at most `keep`. A viewer still on one gets a 404 and opens it again.
    fn evict_growing(&self, map: &mut HashMap<String, Arc<Session>>, keep: usize) {
        loop {
            let growing: Vec<(&String, Instant)> =
                map.iter().filter(|(_, s)| s.spec.growing).map(|(k, s)| (k, s.st().last_used)).collect();
            if growing.len() <= keep {
                return;
            }
            let Some(oldest) = growing.iter().min_by_key(|(_, t)| *t).map(|(k, _)| (*k).clone()) else { return };
            if let Some(s) = map.remove(&oldest) {
                s.end();
                s.stop_run();
                let _ = std::fs::remove_dir_all(&s.dir);
            }
        }
    }

    async fn stop(&self, id: &str) {
        let s = lock(&self.map).remove(id);
        if let Some(s) = s {
            s.end();
            s.stop_and_clean(self.cfg.timings.exit_wait).await;
        }
    }

    async fn leave(&self, s: &Arc<Session>, viewer: &str) {
        let others = {
            let mut st = s.st();
            st.viewers.remove(viewer);
            let now = Instant::now();
            st.viewers.values().any(|seen| now.saturating_duration_since(*seen) < self.cfg.timings.pause_after)
        };
        if !others {
            self.stop(&s.spec.id).await;
        }
    }

    /// Called before starting FFmpeg for session `s`. When the limit is reached, the transcode nobody has asked anything of
    /// for the longest time gives way; if everyone is watching, `s` has to wait ([`HlsError::Busy`]) (LIB2-035). One made
    /// ahead of its viewer ends before that, and takes no place itself.
    fn make_room(&self, s: &Arc<Session>) -> Result<(), HlsError> {
        if s.spec.growing {
            return Ok(()); // growing streams copy, and have their own limit
        }
        let load = Load { chip: chip_of(&s.work()), ..s.load() };
        let mut map = lock(&self.map);
        if s.held() || self.room(&mut map, Some(s), load) { Ok(()) } else { Err(HlsError::Busy) }
    }

    /// What the processor converts now for others than `me`, in halves of a place.
    fn on_processor(&self, me: &Session) -> usize {
        let map = lock(&self.map);
        let others = map.values().filter(|o| !std::ptr::eq(o.as_ref(), me));
        others
            .filter(|o| o.st().job.as_ref().is_some_and(|j| !j.finished() && !j.hw.encoder.is_hardware()))
            .map(|o| o.load().halves())
            .sum::<usize>()
            + self.outside.load(Ordering::SeqCst)
    }

    /// What `load` takes of the limit: one of so many, or its size when the limit grows with the computer.
    fn cost(&self, load: Load) -> usize {
        self.cfg.grows.as_ref().map_or(1, |m| need(m, load))
    }

    /// Whether one more conversion fits, for session `s` or for something outside the sessions, making room when streams
    /// made ahead of their viewers or an idle one can give way. Call with the map locked.
    fn room(&self, map: &mut HashMap<String, Arc<Session>>, s: Option<&Arc<Session>>, load: Load) -> bool {
        let group = s.and_then(|s| s.spec.group.as_ref());
        let mut used = self.outside.load(Ordering::SeqCst);
        let mut oldest: Option<(Arc<Session>, Instant)> = None;
        let mut unasked: Vec<(Arc<Session>, Instant)> = Vec::new(); // made ahead of their viewers
        let mut siblings: Vec<Arc<Session>> = Vec::new(); // other rungs of s's ladder
        let mut theirs = 0;
        for o in map.values() {
            if s.is_some_and(|s| Arc::ptr_eq(o, s)) || o.spec.growing {
                continue;
            }
            let (active, last_used) = {
                let st = o.st();
                (st.job.as_ref().is_some_and(|j| !j.finished()), st.last_used)
            };
            if active && group.is_some() && o.spec.group.as_ref() == group {
                theirs += self.cost(o.load());
                siblings.push(o.clone());
                continue;
            }
            if active || o.held() {
                used += self.cost(o.load());
            }
            if active && o.unasked.load(Ordering::Relaxed) {
                unasked.push((o.clone(), last_used));
            } else if active && oldest.as_ref().is_none_or(|(_, t)| last_used < *t) {
                oldest = Some((o.clone(), last_used));
            }
        }
        let more = self.cost(load);
        let most = self.cfg.grows.as_ref().map_or(self.cfg.max_transcodes, |m| capacity(m, load));
        if fits(used + theirs, more, most) {
            return true;
        }
        // Another rung of the same ladder gives way first: the player has moved on from it (rest_siblings would rest it
        // shortly), and it mustn't keep the rung it moved to waiting.
        for o in &siblings {
            o.stop_run();
        }
        if fits(used, more, most) {
            return true;
        }
        // One made ahead of its viewer takes nobody else's place.
        if s.is_some_and(|s| s.unasked.load(Ordering::Relaxed)) {
            return false;
        }
        let idle_for = |t: Instant| Instant::now().saturating_duration_since(t);
        let idle = oldest.filter(|(_, t)| idle_for(*t) > self.cfg.timings.yield_after);
        let ahead: usize = unasked.iter().map(|(o, _)| self.cost(o.load())).sum();
        let frees = ahead + idle.as_ref().map_or(0, |(o, _)| self.cost(o.load()));
        // None gives way when that still leaves no room.
        if !fits(used.saturating_sub(frees), more, most) {
            return false;
        }
        unasked.sort_by_key(|(_, t)| *t);
        for (o, _) in unasked {
            if fits(used, more, most) {
                return true;
            }
            tracing::info!(target: "transcode", session = %o.log_session(), "transcode limit reached: ending a stream made ahead of its viewer");
            used = used.saturating_sub(self.cost(o.load()));
            map.remove(&o.spec.id);
            o.end();
            o.stop_run();
            let _ = std::fs::remove_dir_all(&o.dir);
        }
        if !fits(used, more, most)
            && let Some((o, last_used)) = idle
        {
            tracing::info!(target: "transcode", session = %o.log_session(), idle_s = idle_for(last_used).as_secs(), "transcode limit reached: pausing an idle stream");
            o.stop_run();
        }
        true
    }

    async fn sweep_once(&self) {
        let t = &self.cfg.timings;
        let now = Instant::now();
        let mut clean = Vec::new();
        {
            let mut map = lock(&self.map);
            let ids: Vec<String> = map.keys().cloned().collect();
            for id in ids {
                let Some(s) = map.get(&id).cloned() else { continue };
                let (idle, cleaned, running, making) = {
                    let st = s.st();
                    (now.saturating_duration_since(st.last_used), st.cleaned, st.job.is_some(), st.making())
                };
                let growing = s.spec.growing;
                // A growing stream can't continue where it was stopped: it ends with its conversion, and is opened again. One
                // that is all made costs nothing, and stays for a viewer who comes back.
                let growing_out = growing && idle > if making { t.growing_after } else { t.clean_after };
                let unasked = s.unasked.load(Ordering::Relaxed) && idle > t.unasked_after;
                if unasked || idle > t.forget_after || growing_out {
                    s.end();
                    map.remove(&id);
                    clean.push(s);
                } else if idle > t.clean_after {
                    if !cleaned {
                        clean.push(s);
                    }
                } else if idle > t.pause_after && !growing && running {
                    s.stop_run();
                }
            }
        }
        for s in clean {
            // Waiting for FFmpeg to go must not hold up other streams.
            s.stop_and_clean(t.exit_wait).await;
        }
    }

    /// When the sweep next has something to do: the soonest moment a session's rest, clean-up or forgetting falls due. None
    /// when there are no sessions, so an idle server sleeps until one is made.
    fn next_deadline(&self) -> Option<Instant> {
        let t = &self.cfg.timings;
        let now = Instant::now();
        let map = lock(&self.map);
        let mut best: Option<Instant> = None;
        for s in map.values() {
            let st = s.st();
            let lu = st.last_used;
            let mut due = Vec::new();
            if s.unasked.load(Ordering::Relaxed) {
                due.push(lu + t.unasked_after);
            } else if s.spec.growing {
                due.push(lu + if st.making() { t.growing_after } else { t.clean_after });
            } else {
                if st.job.is_some() {
                    due.push(lu + t.pause_after);
                }
                if !st.cleaned {
                    due.push(lu + t.clean_after);
                }
                due.push(lu + t.forget_after);
            }
            for d in due {
                // The thresholds are strict ("idle for more than"), so look a moment after.
                let d = (d + Duration::from_millis(5)).max(now + Duration::from_millis(50));
                best = Some(best.map_or(d, |b| b.min(d)));
            }
        }
        best
    }
}

// Test hooks: fake runs and clock moves, for the tests of the rules that need no FFmpeg.
#[cfg(test)]
impl Session {
    /// Gives the session a run that looks like a live FFmpeg and ends when told to.
    fn fake_run(self: &Arc<Self>) -> Arc<Job> {
        let mgr = self.mgr.upgrade().expect("manager");
        let hw = self.choose(&mgr, None);
        let job = Job::new(0, hw, "libx264".to_string());
        self.st().job = Some(job.clone());
        let j = job.clone();
        tokio::spawn(async move {
            j.kill.notified().await;
            j.done.send_replace(true);
        });
        job
    }

    fn has_job(&self) -> bool {
        self.st().job.is_some()
    }
}

#[cfg(test)]
mod tests;
