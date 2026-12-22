// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Running conversions (LIB2-111 to LIB2-118): one file at a time through plan, encode, check and swap, with the pacing
//! rules around them. The library gives the engine its hooks (who is playing what, what time it is) and takes what it
//! reports back; nothing here stores anything.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::sync::OnceCell;
use wms_media::hw::{NameList, hardware_family, library_encoder, parse_filters};
use wms_media::{Child, MediaInfo, RunOptions, Tail, Tools, file_input, proc};

use super::Error;
use super::args::{Inputs, OutFiles, cover_args, cover_ext, with_range};
use super::control::RunControl;
use super::encoders::Env;
use super::estimate::SAMPLE_SECONDS;
use super::parts::together;
use super::plan::{Action, Plan, PlanOptions, StepKind, Verdict, decide};
use super::policy::{Output, Policy, Settings};
use super::source::{Sidecar, Source};
use super::state::{DriveRoom, FileState, RunState, Summary};
use super::swap::{self, Journal, Record, SwapMode};
use super::verify::verify;
use crate::hls::filters::tone_map_chain;
use crate::hw::HardwareSelector;

/// Library kinds whose files can be converted (LIB2-118): films, shows, anime, plain and commercial videos, and the
/// creator libraries. Music, books, photos, discs, radio and games never.
pub fn convertible_kind(kind: &str) -> bool {
    matches!(kind, "movies" | "shows" | "anime" | "videos" | "commercials" | "shorts" | "channels" | "musicvideos")
}

/// Where a conversion has got to, for the activity panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// Looking at the file and making room.
    Preparing,
    /// Held: paused, someone is streaming, or it's outside the hours.
    Held,
    /// FFmpeg is working.
    Converting,
    /// Checking the new file.
    Checking,
    /// Waiting for a play to end before swapping.
    Waiting,
    /// Putting the new file in place.
    Swapping,
}

/// What the library gives the engine to know about the world. All of it is cheap and non-blocking.
pub trait Hooks: Send + Sync {
    /// Whether someone is playing this file right now (LIB2-116). A file that's played is never swapped under them.
    fn is_playing(&self, path: &Path) -> bool;
    /// Whether anyone is streaming anything (LIB2-111's pause while streaming).
    fn anyone_streaming(&self) -> bool;
    /// The library's file record at `old` now lives at `new`: a swap that changed the name, or the extension. Called
    /// after the new file is in place and before a Replace run deletes the original.
    fn file_replaced(&self, old: &Path, new: &Path);
    /// The hour of the day (0 to 23) on this server's clock.
    fn hour_now(&self) -> u32;
    /// The time, Unix seconds.
    fn now(&self) -> i64;
    /// Free bytes on the drive holding `dir`; None when it can't be told. The default asks the system on Unix.
    fn free_bytes(&self, dir: &Path) -> Option<u64> {
        free_bytes(dir)
    }
    /// A file's progress: its phase and how far along (0 to 100).
    fn progress(&self, _path: &Path, _phase: Phase, _percent: f64) {}
}

/// Free bytes on the drive holding `dir`. None on a system this can't ask (Windows asks through [`Hooks::free_bytes`]).
pub fn free_bytes(dir: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let s = rustix::fs::statvfs(dir).ok()?;
        Some(s.f_bavail.saturating_mul(s.f_frsize))
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        None
    }
}

/// How often the engine looks around, so a test can make it quick.
#[derive(Debug, Clone, Copy)]
pub struct Timing {
    /// How often a held job looks again.
    pub poll: Duration,
    /// How often a running job checks for a pause or a cancel.
    pub tick: Duration,
    /// How often free space is checked while encoding.
    pub space_check: Duration,
    /// How long a finished file waits for a play to end before it's left for next time.
    pub swap_wait: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Timing {
            poll: Duration::from_secs(5),
            tick: Duration::from_millis(500),
            space_check: Duration::from_secs(30),
            swap_wait: Duration::from_secs(6 * 3600),
        }
    }
}

/// One go at a list of files.
#[derive(Debug, Clone)]
pub struct RunRequest {
    /// The titles, in the order to take them: the file of each, or the parts of a split film, in order.
    pub titles: Vec<Vec<PathBuf>>,
    /// The recipe.
    pub policy: Policy,
    /// What happens to each original.
    pub output: Output,
    /// Look and plan, change nothing.
    pub dry: bool,
    /// A scan started it.
    pub auto: bool,
    /// Files may be written beside the video (the library's Save next to media, or the rule's allow-writes).
    pub sidecars: bool,
}

/// What came of one file.
#[derive(Debug, Clone)]
pub struct FileOutcome {
    /// The file.
    pub path: PathBuf,
    /// Where it ended up.
    pub state: FileState,
    /// A sentence for a person: why it was skipped, refused or failed, or what was done.
    pub message: String,
    /// What was decided.
    pub plan: Option<Plan>,
    /// Size before, bytes.
    pub size_before: i64,
    /// Size of the new file, bytes; 0 if none.
    pub size_after: i64,
    /// The new file.
    pub made: Option<PathBuf>,
    /// What undo needs, when the original was kept.
    pub record: Option<Record>,
    /// It failed for lack of room: not remembered, so a later run tries again.
    pub no_room: bool,
    /// File changed on disk (size, mtime) when it was looked at, for the memo.
    pub seen: Option<(i64, i64)>,
}

impl FileOutcome {
    fn new(path: &Path, state: FileState, message: impl Into<String>) -> FileOutcome {
        FileOutcome {
            path: path.to_path_buf(),
            state,
            message: message.into(),
            plan: None,
            size_before: 0,
            size_after: 0,
            made: None,
            record: None,
            no_room: false,
            seen: None,
        }
    }

    fn become_(&mut self, state: FileState, message: &str) {
        self.state = state;
        message.clone_into(&mut self.message);
    }
}

/// Says the same of every part of a title.
fn all_become(outs: &mut [FileOutcome], state: FileState, message: &str) {
    for o in outs {
        o.become_(state, message);
    }
}

/// A file with what was decided about it.
#[derive(Debug, Clone)]
pub struct Planned {
    /// What is in the file.
    pub source: Source,
    /// What happens to it.
    pub plan: Plan,
    /// What FFprobe says of it.
    pub info: MediaInfo,
}

/// A new file that was made and checked, and isn't in place yet.
struct Made {
    temp: PathBuf,
    exports: Vec<PathBuf>,
    size: i64,
}

/// What a run came to.
#[derive(Debug, Clone)]
pub struct RunReport {
    /// Each file.
    pub files: Vec<FileOutcome>,
    /// Adding it up.
    pub summary: Summary,
    /// How it ended.
    pub state: RunState,
    /// A sentence.
    pub words: String,
}

/// What a sample encode measured.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// Seconds of film that were tried.
    pub seconds: f64,
    /// Seconds that took.
    pub took: f64,
    /// What that much came to, bytes.
    pub bytes: i64,
    /// Seconds of film encoded per second of work.
    pub speed: f64,
    /// The size the whole file would come to, bytes.
    pub est_bytes: i64,
    /// Seconds the whole file would take.
    pub est_sec: f64,
}

/// Facts only a frame carries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FrameLook {
    /// A frame carries HDR10+ scene information.
    pub hdr10_plus: bool,
    /// The mastering display, as x265 takes it.
    pub mastering: Option<String>,
    /// The content light level, as x265 takes it.
    pub content_light: Option<String>,
}

/// The conversion engine.
pub struct Engine {
    tools: Tools,
    selector: Option<HardwareSelector>,
    hooks: Arc<dyn Hooks>,
    settings: RwLock<Settings>,
    /// The H.264 hardware encoders that work and the owner chose, when no `selector` says.
    chosen: RwLock<Vec<String>>,
    filters: OnceCell<NameList>,
    hw_tests: Mutex<HashMap<String, bool>>,
    active: Mutex<HashSet<PathBuf>>,
    timing: Timing,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").field("timing", &self.timing).finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Removes a file's key from the set of files being converted when dropped.
struct Slot<'a> {
    set: &'a Mutex<HashSet<PathBuf>>,
    path: PathBuf,
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        lock(self.set).remove(&self.path);
    }
}

/// A short name for a path's work files, the same each time, so a leftover of an earlier try is written over.
fn work_id(path: &Path) -> String {
    let h = Sha256::digest(path.to_string_lossy().as_bytes());
    h.iter().take(6).map(|b| format!("{b:02x}")).collect()
}

impl Engine {
    /// An engine. `selector` says which hardware encoders work; None keeps to software.
    pub fn new(tools: Tools, selector: Option<HardwareSelector>, hooks: Arc<dyn Hooks>, settings: Settings) -> Engine {
        Engine::with_timing(tools, selector, hooks, settings, Timing::default())
    }

    /// As [`Engine::new`], with the times between looks set (for tests).
    pub fn with_timing(
        tools: Tools,
        selector: Option<HardwareSelector>,
        hooks: Arc<dyn Hooks>,
        settings: Settings,
        timing: Timing,
    ) -> Engine {
        Engine {
            tools,
            selector,
            hooks,
            settings: RwLock::new(settings),
            chosen: RwLock::default(),
            filters: OnceCell::new(),
            hw_tests: Mutex::new(HashMap::new()),
            active: Mutex::new(HashSet::new()),
            timing,
        }
    }

    /// The settings now.
    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Takes new settings; a running job sees them at its next look.
    pub fn set_settings(&self, s: Settings) {
        *self.settings.write().unwrap_or_else(PoisonError::into_inner) = s;
    }

    /// The H.264 hardware encoders that work here and the owner chose, in the owner's order. Files kept for good are made
    /// in software unless some are chosen: hardware is for speed.
    pub fn set_hardware(&self, encoders: Vec<String>) {
        *self.chosen.write().unwrap_or_else(PoisonError::into_inner) = encoders;
    }

    /// FFmpeg's tools.
    pub fn tools(&self) -> &Tools {
        &self.tools
    }

    // ---------------------------------------------------------------- what this machine offers

    /// What this machine offers right now (LIB2-103): the encoders FFmpeg has, its filters, the hardware encoders that
    /// work (when the owner allows them) and the threads one conversion may use.
    pub async fn env(&self, sidecars: bool) -> Env {
        let filters = self
            .filters
            .get_or_init(|| async { wms_media::hw::decoders::ask(&self.tools.ffmpeg, "-filters", parse_filters).await })
            .await
            .clone();
        let s = self.settings();
        let mut env = Env::new(self.tools.encoders.clone(), Default::default());
        env.has_filter = Arc::new(move |n| filters.has_or_unknown(n));
        env.sidecars = sidecars;
        env.tone_map = Some(tone_map_chain);
        env.threads = s.thread_count(std::thread::available_parallelism().map_or(1, |n| n.get()));
        if s.use_hardware {
            env.hardware = self.working_hardware().await;
        }
        env
    }

    /// The hardware encoders that are present, shown to work by the Transcoding page's tests, and, for H.265 and AV1, by a
    /// short test encode here, kept for next time.
    async fn working_hardware(&self) -> Vec<String> {
        let working: Vec<String> = match &self.selector {
            Some(sel) => {
                sel.hardware_status().0.iter().filter(|s| s.working).map(|s| s.encoder.name.to_string()).collect()
            }
            None => self.chosen.read().unwrap_or_else(PoisonError::into_inner).clone(),
        };
        let mut out = Vec::new();
        for encoder in working {
            let family = hardware_family(&encoder).to_string();
            out.push(encoder);
            for codec in ["hevc", "av1"] {
                let name = format!("{codec}_{family}");
                if self.tools.has_encoder(&name) && self.encoder_works(&name, codec, &family).await {
                    out.push(name);
                }
            }
        }
        out
    }

    async fn encoder_works(&self, name: &str, codec: &str, family: &str) -> bool {
        if let Some(r) = lock(&self.hw_tests).get(name) {
            return *r;
        }
        let e = library_encoder(
            codec,
            family,
            26,
            "balanced",
            240,
            wms_media::hw::video_toolbox_quality(),
            &wms_media::hw::Devices::default(),
        );
        let mut args = proc::args(["-hide_banner", "-nostdin", "-loglevel", "error"]);
        args.extend(e.input_args.iter().map(OsString::from));
        args.extend(proc::args(["-f", "lavfi", "-i", "color=c=black:s=320x240:d=0.4:r=25"]));
        if !e.filters.is_empty() {
            args.extend(proc::args(["-vf".to_string(), e.filters.join(",")]));
        }
        args.extend(proc::args(["-c:v", name]));
        args.extend(e.args.iter().map(OsString::from));
        args.extend(proc::args(["-f", "null", "-"]));
        let opts = RunOptions { timeout: Some(Duration::from_secs(20)), low_priority: true, ..RunOptions::default() };
        let ok = matches!(proc::run(&self.tools.ffmpeg, &args, &opts).await, Ok(o) if o.success());
        lock(&self.hw_tests).insert(name.to_string(), ok);
        ok
    }

    // ---------------------------------------------------------------- planning

    /// Reads a file and decides what would happen to it (LIB2-095), without touching it.
    ///
    /// # Errors
    /// [`Error::Refused`] when the guard finds copy protection; [`Error::Media`] when it can't be read.
    pub async fn plan_file(
        &self,
        path: &Path,
        policy: &Policy,
        env: &Env,
        opt: PlanOptions,
    ) -> Result<(Source, Plan, MediaInfo), Error> {
        let info = self.tools.probe(path).await?;
        wms_guard::check(path, Some(&info)).map_err(|r| Error::Refused(r.message().into()))?;
        let mut src = Source::inspect(path, &info);
        src.add_sidecars(find_sidecars(path));
        self.look_at_frames(&mut src).await;
        let plan = decide(&src, policy, env, opt);
        Ok((src, plan, info))
    }

    /// Reads the files of a title and decides what would happen to each. The parts of a split film are decided on
    /// together (see [`super::parts`]): the picture of all of them is converted to the same thing or of none, and when one
    /// can't be converted they are all left alone.
    ///
    /// # Errors
    /// As [`Engine::plan_file`], for any of them.
    pub async fn plan_title(&self, paths: &[PathBuf], policy: &Policy, env: &Env) -> Result<Vec<Planned>, Error> {
        let split = paths.len() > 1;
        let mut out = Vec::with_capacity(paths.len());
        for path in paths {
            match self.plan_file(path, policy, env, PlanOptions::default()).await {
                Ok((source, plan, info)) => out.push(Planned { source, plan, info }),
                Err(Error::Refused(m)) if split => return Err(Error::Refused(left_together(&m))),
                Err(e) => return Err(e),
            }
        }
        if !split {
            return Ok(out);
        }
        let refused = |plans: &[Planned]| {
            let one = plans.iter().find(|p| p.plan.verdict == Verdict::Refuse);
            one.map(|p| left_together(&p.plan.reason))
        };
        let mut why = refused(&out);
        if why.is_none() {
            let pairs: Vec<(&Source, &Plan)> = out.iter().map(|p| (&p.source, &p.plan)).collect();
            match together(&pairs, policy) {
                Ok(None) => return Ok(out),
                Ok(shared) => {
                    for p in &mut out {
                        p.plan = decide(&p.source, policy, env, PlanOptions { together: shared });
                        p.plan.notes.push(format!(
                            "This is one of {} parts of a split film. The parts are converted together with the same settings and stay separate files.",
                            paths.len()
                        ));
                    }
                    why = refused(&out);
                }
                Err(reason) => why = Some(left_together(&reason)),
            }
        }
        if let Some(why) = why {
            out.iter_mut().for_each(|p| p.plan = Plan::refuse(why.clone()));
        }
        Ok(out)
    }

    /// Looks at the first frame for what only frames say (LIB2-097): HDR10+ scene information and a mastering display that
    /// the stream header didn't give.
    async fn look_at_frames(&self, src: &mut Source) {
        let Some(i) = src.main() else { return };
        let v = &src.video[i];
        if v.range != wms_media::PictureRange::Hdr10 || v.dv {
            return;
        }
        let Ok(checked) = wms_guard::check(&src.path, None) else { return };
        let look = frame_look(&self.tools, &checked, v.index).await;
        let v = &mut src.video[i];
        if look.hdr10_plus && v.dynamic.is_empty() {
            v.dynamic = "HDR10+".into();
        }
        if v.mastering.is_empty() {
            v.mastering = look.mastering.unwrap_or_default();
        }
        if v.content_light.is_empty() {
            v.content_light = look.content_light.unwrap_or_default();
        }
    }

    // ---------------------------------------------------------------- the gate

    /// Waits until a job may start or go on (LIB2-111, LIB2-112): not paused, nobody streaming when that matters, and inside
    /// the hours.
    ///
    /// # Errors
    /// [`Error::Cancelled`] when the run is.
    pub async fn gate(&self, ctl: &RunControl, path: &Path) -> Result<(), Error> {
        loop {
            if ctl.is_cancelled() {
                return Err(Error::Cancelled);
            }
            let s = self.settings();
            let held = ctl.is_paused()
                || (s.pause_while_streaming && self.hooks.anyone_streaming())
                || !s.in_hours(self.hooks.hour_now());
            if !held {
                return Ok(());
            }
            self.hooks.progress(path, Phase::Held, 0.0);
            tokio::select! {
                () = tokio::time::sleep(self.timing.poll) => {}
                () = ctl.cancelled() => return Err(Error::Cancelled),
            }
        }
    }

    // ---------------------------------------------------------------- a run

    /// Runs a request: each file in turn, `max_jobs` at a time (LIB2-111). Files that were being played are tried again
    /// once at the end, and stay postponed if they still are (LIB2-116).
    pub async fn run(self: &Arc<Self>, req: RunRequest, ctl: RunControl) -> RunReport {
        self.run_telling(req, ctl, |_, _| {}).await
    }

    /// As [`Engine::run`], telling what came of each file as it comes: its place in the request, and the outcome. A
    /// postponed file is told again when its second try ends.
    pub async fn run_telling(
        self: &Arc<Self>,
        req: RunRequest,
        ctl: RunControl,
        told: impl Fn(usize, &FileOutcome) + Send + Sync,
    ) -> RunReport {
        let env = Arc::new(self.env(req.sidecars).await);
        let jobs = if req.dry { 4 } else { self.settings().max_jobs.max(1) as usize };
        // Where the files of each title begin in the list of outcomes.
        let mut starts = Vec::with_capacity(req.titles.len());
        let mut total = 0;
        for title in &req.titles {
            starts.push(total);
            total += title.len();
        }
        let mut outcomes: Vec<Option<FileOutcome>> = vec![None; total];
        let mut pending: Vec<usize> = (0..req.titles.len()).filter(|t| !req.titles[*t].is_empty()).collect();
        for pass in 0..2 {
            let mut set = tokio::task::JoinSet::new();
            let mut next = pending.clone().into_iter();
            let mut running = 0usize;
            loop {
                while running < jobs && !ctl.is_cancelled() {
                    let Some(i) = next.next() else { break };
                    let (me, env, req, ctl, paths) =
                        (self.clone(), env.clone(), req.clone(), ctl.clone(), req.titles[i].clone());
                    set.spawn(async move { (i, me.convert_title(&paths, &req, &env, &ctl).await) });
                    running += 1;
                }
                let Some(done) = set.join_next().await else { break };
                running -= 1;
                match done {
                    Ok((i, title)) => {
                        for (n, o) in title.into_iter().enumerate() {
                            told(starts[i] + n, &o);
                            outcomes[starts[i] + n] = Some(o);
                        }
                    }
                    Err(e) => tracing::warn!("a conversion task ended badly: {e}"),
                }
            }
            let postponed = |i: usize| outcomes[i].as_ref().is_some_and(|o| o.state == FileState::Postponed);
            pending = (0..req.titles.len())
                .filter(|t| (starts[*t]..starts[*t] + req.titles[*t].len()).any(postponed))
                .collect();
            if pass == 0 && !pending.is_empty() && !ctl.is_cancelled() && !req.dry {
                continue;
            }
            break;
        }
        let mut summary = Summary::default();
        let mut files = Vec::new();
        for (path, o) in req.titles.iter().flatten().zip(outcomes) {
            let o = o.unwrap_or_else(|| FileOutcome::new(path, FileState::Pending, "Not started."));
            add_outcome(&mut summary, &o);
            files.push(o);
        }
        if req.dry {
            let hooks = self.hooks.clone();
            fill_room(&mut summary, &files, req.output, self.settings().floor_bytes(), |d| hooks.free_bytes(d));
        }
        let state = if ctl.is_cancelled() { RunState::Cancelled } else { RunState::Done };
        let words = summary.words(req.dry);
        RunReport { files, summary, state, words }
    }

    /// Takes one title through plan, encode, check and swap: its file, or all parts of a split film together. Either every
    /// part is converted or none is. An outcome for each part.
    pub async fn convert_title(
        &self,
        paths: &[PathBuf],
        req: &RunRequest,
        env: &Env,
        ctl: &RunControl,
    ) -> Vec<FileOutcome> {
        let mut outs: Vec<FileOutcome> = paths.iter().map(|p| FileOutcome::new(p, FileState::Planned, "")).collect();
        let slots: Vec<Slot<'_>> = paths.iter().map_while(|p| self.take_slot(p)).collect();
        if slots.len() < paths.len() {
            all_become(&mut outs, FileState::Failed, "This file is already being converted.");
            return outs;
        }
        let went = self.convert_inner(paths, req, env, ctl, &mut outs).await;
        for path in paths {
            // Whatever happened, the work folder goes when it holds nothing a restart needs.
            cleanup_work(&swap::work_dir(path), &work_id(path));
        }
        match went {
            Ok(()) => {}
            Err(_) if ctl.is_cancelled() => {
                all_become(&mut outs, FileState::Failed, "The conversion was cancelled, and the file is as it was.");
            }
            Err(Error::Cancelled) => {
                all_become(&mut outs, FileState::Failed, "The conversion was cancelled, and the file is as it was.");
            }
            Err(Error::Refused(m)) => all_become(&mut outs, FileState::Refused, &m),
            Err(Error::InUse) => all_become(&mut outs, FileState::Postponed, IN_USE),
            Err(Error::Failed(m)) if m == NO_ROOM => {
                all_become(
                    &mut outs,
                    FileState::Failed,
                    "The drive ran short of room while converting, so it was stopped and the file is as it was.",
                );
                outs.iter_mut().for_each(|o| o.no_room = true);
            }
            Err(e) => {
                let mut m = e.to_string();
                if paths.len() > 1 {
                    m = format!(
                        "One part of this split film couldn't be converted, so all its parts stay as they are. {m}"
                    );
                }
                all_become(&mut outs, FileState::Failed, &m);
            }
        }
        drop(slots);
        outs
    }

    fn take_slot(&self, path: &Path) -> Option<Slot<'_>> {
        lock(&self.active).insert(path.to_path_buf()).then(|| Slot { set: &self.active, path: path.to_path_buf() })
    }

    #[allow(clippy::too_many_lines)]
    async fn convert_inner(
        &self,
        paths: &[PathBuf],
        req: &RunRequest,
        env: &Env,
        ctl: &RunControl,
        outs: &mut [FileOutcome],
    ) -> Result<(), Error> {
        for (path, out) in paths.iter().zip(outs.iter_mut()) {
            let meta = tokio::fs::metadata(path).await.map_err(|_| Error::failed("The file isn't there any more."))?;
            let seen = (i64::try_from(meta.len()).unwrap_or(i64::MAX), mtime_secs(&meta));
            out.size_before = seen.0;
            out.seen = Some(seen);
        }
        let planned = self.plan_title(paths, &req.policy, env).await?;
        for (p, out) in planned.iter().zip(outs.iter_mut()) {
            out.message = p.plan.reason.clone();
            out.plan = Some(p.plan.clone());
            match p.plan.verdict {
                Verdict::Skip => out.state = FileState::Skipped,
                Verdict::Refuse => out.state = FileState::Refused,
                _ => {}
            }
        }
        // The parts there is something to do to: a split film can have some that only the others need.
        let work: Vec<usize> = (0..planned.len()).filter(|i| planned[*i].plan.does_work()).collect();
        if req.dry || work.is_empty() {
            return Ok(());
        }
        if paths.iter().any(|p| self.hooks.is_playing(p)) {
            return Err(Error::InUse);
        }
        self.gate(ctl, &paths[0]).await?;
        // Room: the new files, and the floor beside them.
        let s = self.settings();
        let mut needs: HashMap<String, u64> = HashMap::new();
        for &i in &work {
            self.hooks.progress(&paths[i], Phase::Preparing, 0.0);
            let dir = paths[i].parent().unwrap_or_else(|| Path::new("."));
            let need = u64::try_from(planned[i].plan.est_bytes.max(outs[i].size_before / 2)).unwrap_or(0);
            let all = needs.entry(drive_of(dir).0).or_default();
            *all = all.saturating_add(need);
            if let Some(free) = self.hooks.free_bytes(dir)
                && free < all.saturating_add(s.floor_bytes())
            {
                let m = format!(
                    "There isn't enough room on this drive: it would be left with less than {} GB free.",
                    s.min_free_gb
                );
                all_become(outs, FileState::Failed, &m);
                outs.iter_mut().for_each(|o| o.no_room = true);
                return Ok(());
            }
            // Checked again at the swap; here it saves an encode that could never be put in place.
            let will_be = swap::final_name(&paths[i], &planned[i].plan.ext);
            if req.output != Output::Beside && will_be != paths[i] && will_be.exists() {
                return Err(Error::Refused(format!(
                    "There's already a different file called {}, so this one was left alone.",
                    will_be.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                )));
            }
        }
        let mut made: Vec<Made> = Vec::with_capacity(work.len());
        for &i in &work {
            made.push(self.encode(&paths[i], &planned[i], ctl).await?);
            outs[i].size_after = made.last().map_or(0, |m| m.size);
        }
        // Not worth it: a recipe asks for a saving, and this one didn't make it. A split film is weighed as a whole.
        let saving = work.iter().map(|i| planned[*i].plan.min_saving()).max().unwrap_or(0);
        if saving > 0 {
            let before: i64 = work.iter().map(|i| outs[*i].size_before).sum();
            let after: i64 = made.iter().map(|m| m.size).sum();
            if after > before * (100 - i64::from(saving)) / 100 {
                let m = format!(
                    "The new file came out at {} of the old one's size, which isn't enough of a saving, so the old one stays.",
                    percent_words(after, before)
                );
                work.iter().for_each(|i| outs[*i].become_(FileState::NotWorth, &m));
                return Ok(());
            }
        }
        // Never swap a file out from under someone watching it.
        let waited = Instant::now();
        while paths.iter().any(|p| self.hooks.is_playing(p)) {
            self.hooks.progress(&paths[work[0]], Phase::Waiting, 100.0);
            if waited.elapsed() >= self.timing.swap_wait {
                return Err(Error::InUse);
            }
            tokio::select! {
                () = tokio::time::sleep(self.timing.poll) => {}
                () = ctl.cancelled() => return Err(Error::Cancelled),
            }
        }
        ctl.wait_unpaused().await?;
        // A file that changed while we worked: what we made no longer matches it.
        for (path, out) in paths.iter().zip(outs.iter()) {
            match tokio::fs::metadata(path).await {
                Ok(m) if Some((i64::try_from(m.len()).unwrap_or(i64::MAX), mtime_secs(&m))) == out.seen => {}
                _ => {
                    let m = "The file changed while it was being converted, so the new one was thrown away.";
                    work.iter().for_each(|i| outs[*i].become_(FileState::Changed, m));
                    return Ok(());
                }
            }
        }
        self.put_in_place(paths, req, &planned, &work, &made, outs).await
    }

    /// Makes one new file and checks it. Nothing happens to the old one.
    async fn encode(&self, path: &Path, planned: &Planned, ctl: &RunControl) -> Result<Made, Error> {
        let Planned { source: src, plan, info } = planned;
        let work = swap::work_dir(path);
        tokio::fs::create_dir_all(&work).await?;
        let id = work_id(path);
        let temp = work.join(format!("{id}.{}", plan.ext));
        let inputs = Inputs::check(plan, path, Some(info)).map_err(|r| Error::Refused(r.message().into()))?;
        // Covers an MKV carries as attached files are pulled out first.
        let mut covers = Vec::new();
        for (n, st) in plan.cover_steps().into_iter().enumerate() {
            let file = work.join(format!("{id}.cover{n}.{}", cover_ext(&st.tag)));
            let a = cover_args(&inputs.source, st.index, &file);
            let opts =
                RunOptions { timeout: Some(Duration::from_secs(120)), low_priority: true, ..RunOptions::default() };
            match proc::run(&self.tools.ffmpeg, &a, &opts).await {
                Ok(o) if o.success() => covers.push(file),
                _ => {
                    return Err(Error::failed(
                        "A cover picture couldn't be read from the file, so it was left as it is.",
                    ));
                }
            }
        }
        let exports: Vec<PathBuf> =
            plan.exports.iter().enumerate().map(|(n, _)| work.join(format!("{id}.export{n}.sup"))).collect();
        let files = OutFiles { path: temp.clone(), exports: exports.clone(), covers };
        self.run_ffmpeg(&plan.args(&inputs, &files), src.duration, ctl, path).await?;
        // Check the new file before anything else happens to the old one.
        self.hooks.progress(path, Phase::Checking, 100.0);
        verify(&self.tools, src, plan, &temp).await?;
        let size = i64::try_from(tokio::fs::metadata(&temp).await?.len()).unwrap_or(i64::MAX);
        Ok(Made { temp, exports, size })
    }

    /// Puts every new file in its old one's place. When one can't be, those already in place go back.
    async fn put_in_place(
        &self,
        paths: &[PathBuf],
        req: &RunRequest,
        planned: &[Planned],
        work: &[usize],
        made: &[Made],
        outs: &mut [FileOutcome],
    ) -> Result<(), Error> {
        let (now, beside) = (self.hooks.now(), req.output == Output::Beside);
        let mut swaps: Vec<(PathBuf, Option<Record>)> = Vec::with_capacity(work.len());
        for (&i, new) in work.iter().zip(made) {
            let (path, ext) = (&paths[i], &planned[i].plan.ext);
            self.hooks.progress(path, Phase::Swapping, 100.0);
            let final_path = if beside { swap::beside_name(path, ext) } else { swap::final_name(path, ext) };
            let name = path.file_name().map(|n| n.to_owned()).unwrap_or_default();
            let j = Journal {
                swap: swap::mode_for(req.output),
                path: path.clone(),
                temp_path: new.temp.clone(),
                final_path: final_path.clone(),
                kept_path: if beside { PathBuf::new() } else { swap::originals_dir(path).join(name) },
            };
            let size_before = outs[i].size_before;
            let swapped = tokio::task::spawn_blocking(move || {
                if swap::name_taken(&j) {
                    return Err(Error::Refused(format!(
                        "There's already a different file called {}, so the new one was thrown away and both are left alone.",
                        j.final_path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                    )));
                }
                swap::swap(&j, size_before, now)
            })
            .await
            .map_err(|e| Error::failed(e.to_string()))
            .and_then(|r| r);
            match swapped {
                Ok(record) => swaps.push((final_path, record)),
                Err(e) => {
                    for (copy, record) in swaps {
                        let back = match record {
                            Some(rec) => swap::undo(&rec, |_| false),
                            None => std::fs::remove_file(&copy).map_err(Error::from),
                        };
                        if let Err(error) = back {
                            tracing::warn!(%error, file = %copy.display(), "a part of a split film couldn't be put back");
                        }
                    }
                    return Err(e);
                }
            }
        }
        for ((&i, new), (final_path, record)) in work.iter().zip(made).zip(swaps) {
            let (path, plan, out) = (&paths[i], &planned[i].plan, &mut outs[i]);
            // Subtitle files written beside the video.
            for (ex, file) in plan.exports.iter().zip(&new.exports) {
                let target = path.with_file_name(format!(
                    "{}.{}.sup",
                    path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
                    ex.path
                ));
                // Never over a subtitle file that is already there: a free name of its own instead.
                let target = swap::free_name(&target);
                let _ = tokio::fs::rename(file, &target).await;
            }
            if !beside && final_path != *path {
                self.hooks.file_replaced(path, &final_path);
            }
            out.made = Some(final_path);
            out.state = FileState::Done;
            out.message = plan.reason.clone();
            out.record = record.clone();
            // Replace: the original goes now that the library knows.
            if req.output == Output::Replace
                && let Some(rec) = record
            {
                let _ = swap::delete_leftover(&rec, |_| false);
                out.record = None;
            }
        }
        Ok(())
    }

    // ---------------------------------------------------------------- running FFmpeg

    /// Runs FFmpeg for a conversion, watching it (LIB2-111): a cancel ends it, a pause, a stream or the end of the allowed
    /// hours holds it still, and free space is checked every half minute.
    async fn run_ffmpeg(&self, args: &[OsString], length: f64, ctl: &RunControl, path: &Path) -> Result<(), Error> {
        let mut child =
            Child::spawn(&self.tools.ffmpeg, args, self.settings().low_priority, Stdio::piped(), Stdio::piped())?;
        let stdout = child.inner_mut().stdout.take();
        let stderr = child.inner_mut().stderr.take();
        let micros = Arc::new(AtomicU64::new(0));
        let reader = stdout.map(|so| {
            let m = micros.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(so).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(v) = line.strip_prefix("out_time_us=").or_else(|| line.strip_prefix("out_time_ms="))
                        && let Ok(n) = v.trim().parse::<u64>()
                    {
                        m.store(n, Ordering::Relaxed);
                    }
                }
            })
        });
        let errs = stderr.map(|mut se| {
            tokio::spawn(async move {
                let mut tail = Tail::new(512, 2048);
                let mut buf = [0u8; 4096];
                while let Ok(n) = se.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    tail.write(&buf[..n]);
                }
                tail.text()
            })
        });
        let dir = path.parent().unwrap_or_else(|| Path::new(".")).to_path_buf();
        let (mut suspended, mut last_space) = (false, Instant::now());
        let status = loop {
            if let Ok(st) = tokio::time::timeout(self.timing.tick, child.wait()).await {
                break st.map_err(Error::from);
            }
            if ctl.is_cancelled() {
                let _ = child.resume();
                let _ = child.kill().await;
                return Err(Error::Cancelled);
            }
            let s = self.settings();
            let hold = ctl.is_paused()
                || (s.pause_while_streaming && self.hooks.anyone_streaming())
                || !s.in_hours(self.hooks.hour_now());
            if hold && !suspended {
                suspended = child.suspend();
            } else if !hold && suspended {
                child.resume();
                suspended = false;
            }
            let pct = if length > 0.0 {
                (micros.load(Ordering::Relaxed) as f64 / 1_000_000.0 / length * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            self.hooks.progress(path, if suspended { Phase::Held } else { Phase::Converting }, pct);
            if last_space.elapsed() >= self.timing.space_check {
                last_space = Instant::now();
                if let Some(free) = self.hooks.free_bytes(&dir)
                    && free < s.floor_bytes()
                {
                    let _ = child.resume();
                    let _ = child.kill().await;
                    return Err(Error::Failed(NO_ROOM.into()));
                }
            }
        };
        if let Some(r) = reader {
            let _ = r.await;
        }
        let said = match errs {
            Some(e) => e.await.unwrap_or_default(),
            None => String::new(),
        };
        let status = status?;
        if !status.success() {
            let last = said.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
            return Err(Error::failed(format!("FFmpeg stopped with {}: {last}", proc::describe_status(&status))));
        }
        Ok(())
    }

    // ---------------------------------------------------------------- samples

    /// Encodes twenty seconds from the middle of a title's first file to see what the whole would take and weigh (LIB2-105). What it
    /// writes goes to `work`, a folder of the server's own, and is gone when this returns: nothing is written beside the
    /// video.
    ///
    /// # Errors
    /// What stopped it.
    pub async fn sample(
        &self,
        paths: &[PathBuf],
        policy: &Policy,
        sidecars: bool,
        work: &Path,
        ctl: &RunControl,
    ) -> Result<Sample, Error> {
        let env = self.env(sidecars).await;
        let mut planned = self.plan_title(paths, policy, &env).await?;
        planned.truncate(1);
        let (Some(path), Some(Planned { source: src, plan, info })) = (paths.first(), planned.pop()) else {
            return Err(Error::failed("There is no file to try."));
        };
        if !plan.does_work() {
            return Err(Error::failed("Nothing would be converted for this file, so there is nothing to try."));
        }
        let inputs = Inputs::check(&plan, path, Some(&info)).map_err(|r| Error::Refused(r.message().into()))?;
        tokio::fs::create_dir_all(work).await?;
        let id = work_id(path);
        let temp = work.join(format!("{id}.sample.{}", plan.ext));
        // Exports and covers are the whole file's business: a sample is the picture and sound.
        let mut sample_plan = plan.clone();
        sample_plan.exports.clear();
        let files = OutFiles { path: temp.clone(), exports: vec![], covers: vec![] };
        let args = with_range(
            &sample_plan.args(&inputs, &files),
            (src.duration / 2.0 - SAMPLE_SECONDS / 2.0).max(0.0),
            SAMPLE_SECONDS,
        );
        let started = Instant::now();
        let result = self.run_ffmpeg(&args, SAMPLE_SECONDS.min(src.duration), ctl, path).await;
        let took = started.elapsed().as_secs_f64().max(0.001);
        let size = std::fs::metadata(&temp).map(|m| m.len() as f64).unwrap_or(0.0);
        cleanup_work(work, &format!("{id}.sample"));
        let _ = std::fs::remove_dir(work);
        result?;
        let seconds = SAMPLE_SECONDS.min(src.duration).max(1.0);
        let speed = seconds / took;
        Ok(Sample {
            seconds,
            took,
            bytes: size as i64,
            speed,
            est_bytes: (size / seconds * src.duration) as i64,
            est_sec: src.duration / speed,
        })
    }

    // ---------------------------------------------------------------- after

    /// Puts an original back (LIB2-117). Refused while either file is played.
    ///
    /// # Errors
    /// See [`swap::undo`].
    pub fn undo(&self, rec: &Record) -> Result<(), Error> {
        swap::undo(rec, |p| self.hooks.is_playing(p))?;
        if rec.made != rec.was {
            self.hooks.file_replaced(&rec.made, &rec.was);
        }
        Ok(())
    }

    /// Deletes the original a conversion kept (LIB2-117).
    ///
    /// # Errors
    /// See [`swap::delete_leftover`].
    pub fn delete_leftover(&self, rec: &Record) -> Result<(), Error> {
        swap::delete_leftover(rec, |p| self.hooks.is_playing(p))
    }

    /// Makes a converted copy written beside its original the library's file (LIB2-117).
    ///
    /// # Errors
    /// See [`swap::use_copy`].
    pub fn use_copy(&self, original: &Path, copy: &Path, ext: &str, size_before: i64) -> Result<Record, Error> {
        let rec = swap::use_copy(original, copy, ext, size_before, self.hooks.now(), |p| self.hooks.is_playing(p))?;
        self.hooks.file_replaced(original, &rec.made);
        Ok(rec)
    }

    /// Finishes or undoes whatever a crash left half done (LIB2-119). Run on start-up with each library's folders, before
    /// any conversion starts; it tells the library about each swap that had finished. Blocking.
    pub fn recover(&self, root: &Path) -> Vec<swap::Recovered> {
        let got = swap::recover_tree(root);
        for r in &got {
            if let swap::Recovered::Finished(j) = r
                && j.swap == SwapMode::Keep
                && j.final_path != j.path
            {
                self.hooks.file_replaced(&j.path, &j.final_path);
            }
        }
        got
    }
}

/// Why all parts of a split film are left alone, when it is only one of them that can't be converted.
pub fn left_together(why: &str) -> String {
    format!("One part of this split film can't be converted, so all its parts are left alone. {why}")
}

const IN_USE: &str = "This file is being played, so it was left for next time.";

/// How a failed encode says the drive filled up.
const NO_ROOM: &str = "no-room";

fn percent_words(new: i64, old: i64) -> String {
    if old <= 0 { "100%".into() } else { format!("{}%", new * 100 / old) }
}

fn mtime_secs(m: &std::fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// Removes the work files of one job (and the folder if nothing else is in it).
/// Which drive a folder is on, and what to call it: the highest folder that is still on it.
fn drive_of(dir: &Path) -> (String, String) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Ok(m) = std::fs::metadata(dir) {
            let dev = m.dev();
            let top = dir
                .ancestors()
                .take_while(|p| std::fs::metadata(p).is_ok_and(|m| m.dev() == dev))
                .last()
                .unwrap_or(dir);
            return (dev.to_string(), top.to_string_lossy().into_owned());
        }
    }
    // Elsewhere the drive is the first part of the path.
    let top = dir.components().next().map_or(dir, |c| Path::new(c.as_os_str()));
    let name = if cfg!(windows) { top } else { dir }.to_string_lossy().into_owned();
    (name.clone(), name)
}

/// Adds up the room a run needs on each drive against what is free there (LIB2-106). Kept originals and copies add up;
/// when the original goes at once, only the largest file needs room.
fn fill_room(
    summary: &mut Summary,
    files: &[FileOutcome],
    output: Output,
    floor: u64,
    free: impl Fn(&Path) -> Option<u64>,
) {
    let mut drives: std::collections::BTreeMap<String, DriveRoom> = std::collections::BTreeMap::new();
    let mut known: HashMap<PathBuf, (String, String)> = HashMap::new();
    for f in files {
        let Some(plan) = f.plan.as_ref().filter(|p| p.does_work()) else { continue };
        let dir = f.path.parent().unwrap_or_else(|| Path::new("."));
        let (key, name) = known.entry(dir.to_path_buf()).or_insert_with(|| drive_of(dir)).clone();
        let est = u64::try_from(plan.est_bytes.max(f.size_before / 4)).unwrap_or(0);
        let d =
            drives.entry(key).or_insert_with(|| DriveRoom { folder: name, free: free(dir), needs: 0, enough: true });
        d.needs = if output == Output::Replace { d.needs.max(est) } else { d.needs.saturating_add(est) };
    }
    for mut d in drives.into_values() {
        d.enough = d.free.is_none_or(|f| f >= d.needs.saturating_add(floor));
        summary.needs_bytes = summary.needs_bytes.saturating_add(d.needs);
        summary.drives.push(d);
    }
}

fn cleanup_work(work: &Path, id: &str) {
    if let Ok(entries) = std::fs::read_dir(work) {
        for e in entries.flatten() {
            let keep = e.file_name().to_string_lossy().ends_with(".journal");
            if e.file_name().to_string_lossy().starts_with(id) && !keep {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let _ = std::fs::remove_dir(work);
}

fn add_outcome(s: &mut Summary, o: &FileOutcome) {
    s.files += 1;
    s.bytes_before += o.size_before;
    if let Some(p) = &o.plan {
        match p.verdict {
            Verdict::Convert => s.convert += 1,
            Verdict::Remux => s.remux += 1,
            Verdict::Skip => s.skip += 1,
            Verdict::Refuse => s.refuse += 1,
        }
        if p.does_work() {
            s.est_bytes += p.est_bytes;
            s.est_sec += p.est_sec;
        } else {
            s.est_bytes += o.size_before;
        }
    } else if o.state == FileState::Refused {
        s.refuse += 1;
    }
    match o.state {
        FileState::Done => {
            s.done += 1;
            s.bytes_after += o.size_after;
        }
        FileState::Failed => s.failed += 1,
        FileState::NotWorth => s.not_worth += 1,
        FileState::Postponed => s.postponed += 1,
        FileState::Changed => s.changed += 1,
        _ => {}
    }
}

/// Subtitle files beside a video: `Film.en.srt`, `Film.fr.forced.srt`, `Film.sdh.srt`, `Film.en.sup`.
pub fn find_sidecars(video: &Path) -> Vec<Sidecar> {
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem().map(|s| s.to_string_lossy().into_owned())) else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some(rest) = name.strip_prefix(&stem).and_then(|r| r.strip_prefix('.')) else { continue };
        let mut parts: Vec<&str> = rest.split('.').collect();
        let Some(ext) = parts.pop().map(str::to_ascii_lowercase) else { continue };
        let (codec, text) = match ext.as_str() {
            "srt" => ("subrip", true),
            "ass" => ("ass", true),
            "ssa" => ("ssa", true),
            "vtt" => ("webvtt", true),
            "sup" => ("hdmv_pgs_subtitle", false),
            _ => continue,
        };
        let (mut language, mut forced, mut sdh) = (String::new(), false, false);
        for p in parts {
            match p.to_ascii_lowercase().as_str() {
                "forced" => forced = true,
                "sdh" | "hi" | "cc" => sdh = true,
                l if (2..=3).contains(&l.len())
                    && l.chars().all(|c| c.is_ascii_alphabetic())
                    && language.is_empty() =>
                {
                    language = l.to_string()
                }
                _ => {}
            }
        }
        out.push(Sidecar { path: e.path(), codec: codec.into(), language, forced, sdh, text });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Reads the first frame's side data: what ffprobe says of HDR10+ and the mastering display.
pub async fn frame_look(tools: &Tools, input: &wms_guard::Checked, video_index: u32) -> FrameLook {
    let mut args = proc::args([
        "-v",
        "error",
        "-select_streams",
        &video_index.to_string(),
        "-show_frames",
        "-read_intervals",
        "%+#1",
        "-print_format",
        "json",
    ]);
    args.extend(file_input(input.as_path()));
    // ffprobe takes the input as the last argument, with no `-i` of its own.
    let last = args.pop();
    args.retain(|a| a != "-i");
    args.extend(last);
    let opts = RunOptions { timeout: Some(Duration::from_secs(60)), low_priority: true, ..RunOptions::default() };
    match proc::run(&tools.ffprobe, &args, &opts).await {
        Ok(o) if o.success() => frame_look_from(&o.stdout),
        _ => FrameLook::default(),
    }
}

/// Reads ffprobe's `-show_frames` JSON.
pub fn frame_look_from(json: &[u8]) -> FrameLook {
    let mut look = FrameLook::default();
    let Ok(v) = serde_json::from_slice::<Value>(json) else { return look };
    let Some(list) = v.pointer("/frames/0/side_data_list").and_then(Value::as_array) else { return look };
    for sd in list {
        let kind = sd.get("side_data_type").and_then(Value::as_str).unwrap_or("");
        let lower = kind.to_ascii_lowercase();
        if lower.contains("hdr dynamic metadata smpte2094-40") || lower.contains("hdr10+") {
            look.hdr10_plus = true;
        } else if lower.contains("mastering display") {
            look.mastering = wms_media::mastering_display(sd);
        } else if lower.contains("content light level") {
            look.content_light = wms_media::content_light(sd);
        }
    }
    look
}

/// Whether FFmpeg took this clip's picture as written by a plan step with an encoder (used by tests and the library).
pub fn converts_picture(plan: &Plan) -> bool {
    plan.steps.iter().any(|s| s.kind == StepKind::Video && s.action == Action::Convert)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicUsize};

    #[derive(Default)]
    struct World {
        playing: AtomicBool,
        streaming: AtomicBool,
        hour: AtomicUsize,
        replaced: Mutex<Vec<(PathBuf, PathBuf)>>,
        free: AtomicU64,
        phases: Mutex<Vec<Phase>>,
    }

    impl Hooks for World {
        fn is_playing(&self, _: &Path) -> bool {
            self.playing.load(Ordering::SeqCst)
        }
        fn anyone_streaming(&self) -> bool {
            self.streaming.load(Ordering::SeqCst)
        }
        fn file_replaced(&self, old: &Path, new: &Path) {
            lock(&self.replaced).push((old.to_path_buf(), new.to_path_buf()));
        }
        fn hour_now(&self) -> u32 {
            self.hour.load(Ordering::SeqCst) as u32
        }
        fn now(&self) -> i64 {
            1_000
        }
        fn free_bytes(&self, _: &Path) -> Option<u64> {
            Some(self.free.load(Ordering::SeqCst))
        }
        fn progress(&self, _: &Path, phase: Phase, _: f64) {
            let mut p = lock(&self.phases);
            if p.last() != Some(&phase) {
                p.push(phase);
            }
        }
    }

    fn world() -> Arc<World> {
        let w = World::default();
        w.free.store(1 << 40, Ordering::SeqCst);
        w.hour.store(12, Ordering::SeqCst);
        Arc::new(w)
    }

    fn quick() -> Timing {
        Timing {
            poll: Duration::from_millis(20),
            tick: Duration::from_millis(20),
            space_check: Duration::from_millis(20),
            swap_wait: Duration::from_millis(300),
        }
    }

    fn settings() -> Settings {
        Settings { enabled: true, acknowledged: true, min_free_gb: 1, ..Settings::default() }
    }

    /// The FFmpeg on this machine, or None to skip the test.
    pub(crate) async fn test_tools() -> Option<Tools> {
        let find = |n: &str| -> Option<PathBuf> {
            let on_path = std::env::var_os("PATH")
                .and_then(|p| std::env::split_paths(&p).map(|d| d.join(n)).find(|f| f.is_file()));
            on_path.or_else(|| {
                ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
                    .iter()
                    .map(|d| PathBuf::from(d).join(n))
                    .find(|f| f.is_file())
            })
        };
        let (ffmpeg, ffprobe) = (find("ffmpeg")?, find("ffprobe")?);
        Tools::locate(wms_media::Locate { ffmpeg: Some(ffmpeg), ffprobe: Some(ffprobe), ..Default::default() })
            .await
            .ok()
    }

    /// A 3 second muted clip: MPEG-4 video in an AVI, so any recipe has something to do.
    async fn clip(dir: &Path, name: &str) -> Option<(Tools, PathBuf)> {
        clip_of(dir, name, 3).await
    }

    /// The same, `seconds` long.
    async fn clip_of(dir: &Path, name: &str, seconds: u32) -> Option<(Tools, PathBuf)> {
        let tools = test_tools().await?;
        let path = dir.join(name);
        let args = proc::args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc2=size=640x360:rate=25:duration={seconds}"),
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=44100:cl=stereo",
            "-t",
            &seconds.to_string(),
            "-c:v",
            "mpeg4",
            "-q:v",
            "3",
            "-c:a",
            "mp3",
            "-metadata",
            "title=The Paper Lantern",
        ]);
        let mut args = args;
        args.push(path.as_os_str().to_owned());
        let o = proc::run(
            &tools.ffmpeg,
            &args,
            &RunOptions { timeout: Some(Duration::from_secs(60)), ..RunOptions::default() },
        )
        .await
        .ok()?;
        o.success().then_some((tools, path))
    }

    /// The drive fills up while a conversion runs: it stops, says there is no room, and leaves the file alone
    /// (LIB2-115).
    #[tokio::test]
    async fn a_drive_that_fills_up_stops_a_running_conversion() {
        let dir = tempfile::tempdir().unwrap();
        let Some((tools, path)) = clip_of(dir.path(), "The Paper Lantern (2011).avi", 60).await else { return };
        let w = world();
        let eng = Arc::new(Engine::with_timing(tools, None, w.clone(), settings(), quick()));
        // Plenty of room to begin with, so the check before the start passes; the room goes while it runs.
        let filler = {
            let w = w.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(150)).await;
                w.free.store(1 << 20, Ordering::SeqCst);
            })
        };
        let began = Instant::now();
        let r = eng.run(request(&path, Output::Keep), RunControl::new()).await;
        filler.await.unwrap();
        let f = &r.files[0];
        assert!(f.state == FileState::Failed && f.no_room, "{:?} {}", f.state, f.message);
        // It was stopped part-way, not allowed to finish a minute of film.
        assert!(began.elapsed() < Duration::from_secs(50));
        assert!(path.exists() && !swap::work_dir(&path).exists());
    }

    fn request(path: &Path, output: Output) -> RunRequest {
        let mut policy = super::super::policy::preset_policy(super::super::policy::PresetId::Compatible).unwrap();
        policy.video.skip_below_kbps = 0;
        policy.video.constant_rate = false; // a 3 second clip has a rate that wobbles by a few percent
        RunRequest { titles: vec![vec![path.to_path_buf()]], policy, output, dry: false, auto: false, sidecars: true }
    }

    #[test]
    fn kinds_and_sidecars() {
        for k in ["movies", "shows", "anime", "videos", "commercials", "shorts", "channels", "musicvideos"] {
            assert!(convertible_kind(k), "{k}");
        }
        for k in ["music", "audiobooks", "podcasts", "books", "photos", "discs", "radio", "games"] {
            assert!(!convertible_kind(k), "{k}");
        }
        let dir = tempfile::tempdir().unwrap();
        let v = dir.path().join("The Paper Lantern (2011).mkv");
        for n in [
            "The Paper Lantern (2011).en.srt",
            "The Paper Lantern (2011).fr.forced.srt",
            "The Paper Lantern (2011).sdh.srt",
            "The Paper Lantern (2011).en.sup",
            "Other.en.srt",
            "The Paper Lantern (2011).nfo",
        ] {
            std::fs::write(dir.path().join(n), b"x").unwrap();
        }
        let found = find_sidecars(&v);
        assert_eq!(found.len(), 4);
        let fr = found.iter().find(|s| s.language == "fr").unwrap();
        assert!(fr.forced && fr.text && fr.codec == "subrip");
        assert!(found.iter().any(|s| s.sdh && s.language.is_empty()));
        assert!(found.iter().any(|s| s.codec == "hdmv_pgs_subtitle" && !s.text));
    }

    #[test]
    fn frames_carry_what_headers_do_not() {
        let json = br#"{"frames":[{"side_data_list":[
            {"side_data_type":"Mastering display metadata","red_x":"34000/50000","red_y":"16000/50000","green_x":"13250/50000","green_y":"34500/50000","blue_x":"7500/50000","blue_y":"3000/50000","white_point_x":"15635/50000","white_point_y":"16450/50000","min_luminance":"1/10000","max_luminance":"10000000/10000"},
            {"side_data_type":"Content light level metadata","max_content":1000,"max_average":400},
            {"side_data_type":"HDR Dynamic Metadata SMPTE2094-40 (HDR10+)"}]}]}"#;
        let look = frame_look_from(json);
        assert!(look.hdr10_plus);
        assert_eq!(
            look.mastering.as_deref(),
            Some("G(13250,34500)B(7500,3000)R(34000,16000)WP(15635,16450)L(10000000,1)")
        );
        assert_eq!(look.content_light.as_deref(), Some("1000,400"));
        assert_eq!(frame_look_from(b"{}"), FrameLook::default());
        assert_eq!(frame_look_from(b"nonsense"), FrameLook::default());
    }

    #[test]
    fn work_ids_are_stable() {
        assert_eq!(work_id(Path::new("/m/a.mkv")), work_id(Path::new("/m/a.mkv")));
        assert_ne!(work_id(Path::new("/m/a.mkv")), work_id(Path::new("/m/b.mkv")));
        assert_eq!(percent_words(50, 200), "25%");
    }

    /// Real end to end: a tiny generated clip is converted, checked and swapped (LIB2-110, LIB2-106).
    #[tokio::test]
    async fn real_conversion_keeps_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let Some((tools, path)) = clip(dir.path(), "The Paper Lantern (2011).avi").await else { return };
        let w = world();
        let eng = Arc::new(Engine::with_timing(tools, None, w.clone(), settings(), quick()));
        let report = eng.run(request(&path, Output::Keep), RunControl::new()).await;
        let f = &report.files[0];
        assert_eq!(f.state, FileState::Done, "{}", f.message);
        let made = f.made.clone().unwrap();
        assert_eq!(made.extension().unwrap(), "mp4");
        assert!(made.exists() && !path.exists(), "the new file has the name now");
        let rec = f.record.clone().unwrap();
        assert!(rec.moved.exists() && rec.moved.starts_with(swap::originals_dir(&path)), "the original is kept");
        assert_eq!(lock(&w.replaced).as_slice(), [(path.clone(), made.clone())]);
        assert!(!swap::work_dir(&path).exists(), "the work folder is gone");
        // The new file really plays, and has the picture and sound.
        let info = eng.tools().probe(&made).await.unwrap();
        assert!(info.video().is_some() && info.audio().count() >= 1);
        assert!(report.summary.done == 1 && report.words.starts_with("Converted 1 of 1 file"), "{}", report.words);
        // Undo puts the original back.
        eng.undo(&rec).unwrap();
        assert!(path.exists() && !made.exists());
    }

    /// A muted clip of this size, rate and codec, 3 seconds long.
    async fn part(tools: &Tools, path: &Path, size: &str, rate: u32, codec: &str) {
        let source = format!("testsrc2=size={size}:rate={rate}:duration=3");
        let mut args = proc::args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", &source]);
        args.extend(proc::args(["-f", "lavfi", "-i", "anullsrc=r=44100:cl=stereo", "-t", "3", "-c:v", codec]));
        args.extend(proc::args(["-pix_fmt", "yuv420p", "-c:a", "aac"]));
        args.push(path.as_os_str().to_owned());
        let opts = RunOptions { timeout: Some(Duration::from_secs(60)), ..RunOptions::default() };
        assert!(proc::run(&tools.ffmpeg, &args, &opts).await.unwrap().success());
    }

    /// The parts of a split film come out alike, though they were not and one of them needed nothing, so that they join
    /// without converting; and all of them are converted or none.
    #[tokio::test]
    async fn real_parts_of_a_split_film_become_alike() {
        let Some(tools) = test_tools().await else { return };
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = (dir.path().join("Kite Weather cd1.avi"), dir.path().join("Kite Weather cd2.mp4"));
        part(&tools, &one, "320x240", 24, "mpeg4").await;
        part(&tools, &two, "640x360", 30, "libx264").await;
        let was = (std::fs::read(&one).unwrap(), std::fs::read(&two).unwrap());
        let w = world();
        let eng = Arc::new(Engine::with_timing(tools.clone(), None, w.clone(), settings(), quick()));
        // Alone, the second needs nothing.
        assert_eq!(eng.run(request(&two, Output::Keep), RunControl::new()).await.files[0].state, FileState::Skipped);
        let both = |output| {
            let mut req = request(&one, output);
            req.titles = vec![vec![one.clone(), two.clone()]];
            req
        };

        // The name the first would get is another file's: neither is touched.
        let taken = dir.path().join("Kite Weather cd1.mp4");
        std::fs::write(&taken, b"another film").unwrap();
        let r = eng.run(both(Output::Keep), RunControl::new()).await;
        assert!(r.files.iter().all(|f| f.state == FileState::Refused), "{:?}", r.files);
        assert!((std::fs::read(&one).unwrap(), std::fs::read(&two).unwrap()) == was);
        std::fs::remove_file(&taken).unwrap();

        let told = Mutex::new(Vec::new());
        let r = eng.run_telling(both(Output::Keep), RunControl::new(), |i, o| lock(&told).push((i, o.state))).await;
        assert!(r.files.iter().all(|f| f.state == FileState::Done), "{:?}", r.files);
        assert_eq!(*lock(&told), [(0, FileState::Done), (1, FileState::Done)]);
        let mut seen = Vec::new();
        for f in &r.files {
            assert!(f.plan.as_ref().unwrap().notes.iter().any(|n| n.contains("one of 2 parts")));
            let made = f.made.clone().unwrap();
            let info = eng.tools().probe(&made).await.unwrap();
            let s = Source::inspect(&made, &info);
            let v = s.video[0].clone();
            seen.push((v.codec, v.profile, v.pix_fmt, v.width, v.height, v.pixel, v.fps.round() as u32));
        }
        assert_eq!(seen[0], seen[1]);
        assert_eq!((seen[0].3, seen[0].4, seen[0].6), (640, 360, 30));
        // Joined as they are, they play through.
        let list = dir.path().join("list.ffconcat");
        let names = ["Kite Weather cd1.mp4", "Kite Weather cd2.mp4"].map(|n| format!("file '{n}'\n"));
        std::fs::write(&list, format!("ffconcat version 1.0\n{}", names.concat())).unwrap();
        let joined = dir.path().join("joined.mp4");
        let mut args = proc::args(["-hide_banner", "-loglevel", "error", "-y", "-f", "concat", "-safe", "0", "-i"]);
        args.push(list.into_os_string());
        args.extend(proc::args(["-c", "copy"]));
        args.push(joined.clone().into_os_string());
        assert!(proc::run(&tools.ffmpeg, &args, &RunOptions::default()).await.unwrap().success());
        let length = Source::inspect(&joined, &tools.probe(&joined).await.unwrap()).duration;
        assert!((length - 6.0).abs() < 0.5, "{length}");
        decodes_all(&tools, &joined).await;

        // Each original can go back.
        for f in &r.files {
            eng.undo(f.record.as_ref().unwrap()).unwrap();
        }
        assert!((std::fs::read(&one).unwrap(), std::fs::read(&two).unwrap()) == was);
    }

    /// Reads a whole file, frame by frame, with nothing wrong in it.
    async fn decodes_all(tools: &Tools, path: &Path) {
        let mut args = proc::args(["-hide_banner", "-loglevel", "error", "-xerror", "-i"]);
        args.push(path.as_os_str().to_owned());
        args.extend(proc::args(["-map", "0:v:0", "-f", "null", "-"]));
        let out = proc::run(&tools.ffmpeg, &args, &RunOptions::default()).await.unwrap();
        assert!(out.success(), "the joined parts don't decode");
    }

    /// One part that can't be read, or one that can't be put in place, leaves every part as it was.
    #[tokio::test]
    async fn real_one_bad_part_leaves_all_parts_alone() {
        let Some(tools) = test_tools().await else { return };
        let dir = tempfile::tempdir().unwrap();
        let (one, two) = (dir.path().join("Tin Boat cd1.avi"), dir.path().join("Tin Boat cd2.avi"));
        part(&tools, &one, "320x240", 24, "mpeg4").await;
        std::fs::write(&two, b"this is no film").unwrap();
        let was = std::fs::read(&one).unwrap();
        let w = world();
        let eng = Arc::new(Engine::with_timing(tools.clone(), None, w.clone(), settings(), quick()));
        let mut req = request(&one, Output::Replace);
        req.titles = vec![vec![one.clone(), two.clone()]];
        let r = eng.run(req, RunControl::new()).await;
        assert!(
            r.files.iter().all(|f| f.state == FileState::Failed && f.message.contains("One part")),
            "{:?}",
            r.files
        );
        assert_eq!(std::fs::read(&one).unwrap(), was);
        assert!(lock(&w.replaced).is_empty() && !swap::work_dir(&one).exists());

        // The second swap fails after the first is done: the first goes back.
        std::fs::remove_file(&two).unwrap();
        part(&tools, &two, "320x240", 24, "mpeg4").await;
        let paths = vec![one.clone(), two.clone()];
        let req = RunRequest { titles: vec![paths.clone()], ..request(&one, Output::Keep) };
        let planned = eng.plan_title(&paths, &req.policy, &eng.env(true).await).await.unwrap();
        let mut made = Vec::new();
        for (path, planned) in paths.iter().zip(&planned) {
            made.push(eng.encode(path, planned, &RunControl::new()).await.unwrap());
        }
        std::fs::write(dir.path().join("Tin Boat cd2.mp4"), b"another film").unwrap();
        let mut outs: Vec<FileOutcome> = paths.iter().map(|p| FileOutcome::new(p, FileState::Planned, "")).collect();
        let went = eng.put_in_place(&paths, &req, &planned, &[0, 1], &made, &mut outs).await;
        assert!(matches!(went, Err(Error::Refused(_))), "{went:?}");
        assert_eq!(std::fs::read(&one).unwrap(), was);
        assert!(!dir.path().join("Tin Boat cd1.mp4").exists() && two.exists());
        assert!(lock(&w.replaced).is_empty(), "the library was told nothing");
    }

    /// Replace deletes the original once the library has been told; Beside leaves it alone.
    #[tokio::test]
    async fn real_replace_and_beside() {
        let dir = tempfile::tempdir().unwrap();
        let Some((tools, path)) = clip(dir.path(), "The Paper Lantern (2011).avi").await else { return };
        let w = world();
        let eng = Arc::new(Engine::with_timing(tools, None, w.clone(), settings(), quick()));
        let beside = eng.run(request(&path, Output::Beside), RunControl::new()).await;
        let f = &beside.files[0];
        assert_eq!(f.state, FileState::Done, "{}", f.message);
        assert!(path.exists() && f.made.as_ref().unwrap().to_string_lossy().contains(".wms-converted."));
        assert!(lock(&w.replaced).is_empty(), "nothing replaced the library's file");
        // The copy can be made the real file.
        let rec = eng.use_copy(&path, f.made.as_ref().unwrap(), "mp4", 1).unwrap();
        assert!(rec.made.exists() && rec.moved.exists() && !path.exists());
        assert_eq!(lock(&w.replaced).len(), 1);
        // Replace on another clip.
        let sub = dir.path().join("two");
        std::fs::create_dir(&sub).unwrap();
        let (_, path2) = clip(&sub, "The Glass Orchard (2014).avi").await.unwrap();
        let rep = eng.run(request(&path2, Output::Replace), RunControl::new()).await;
        let f = &rep.files[0];
        assert_eq!(f.state, FileState::Done, "{}", f.message);
        assert!(!path2.exists() && f.made.as_ref().unwrap().exists());
        assert!(!swap::originals_dir(&path2).exists(), "nothing is kept");
        assert!(lock(&w.replaced).iter().any(|(o, _)| *o == path2));
    }

    /// A dry run changes nothing; skipped files and files being played are left alone (LIB2-116).
    #[tokio::test]
    async fn real_dry_run_skip_and_playing() {
        let dir = tempfile::tempdir().unwrap();
        let Some((tools, path)) = clip(dir.path(), "The Paper Lantern (2011).avi").await else { return };
        let before = std::fs::metadata(&path).unwrap().len();
        let w = world();
        let eng = Arc::new(Engine::with_timing(tools, None, w.clone(), settings(), quick()));
        let mut req = request(&path, Output::Keep);
        req.dry = true;
        let r = eng.run(req, RunControl::new()).await;
        assert_eq!(r.files[0].state, FileState::Planned);
        assert_eq!(r.files[0].plan.as_ref().unwrap().verdict, Verdict::Convert);
        assert!(r.words.starts_with("Looked at 1 files: 1 to convert"));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), before);
        assert!(!swap::work_dir(&path).exists());
        // Playing: postponed, nothing touched, tried again at the end and still postponed.
        w.playing.store(true, Ordering::SeqCst);
        let r = eng.run(request(&path, Output::Keep), RunControl::new()).await;
        assert_eq!(r.files[0].state, FileState::Postponed);
        assert_eq!(r.summary.postponed, 1);
        assert!(path.exists());
        w.playing.store(false, Ordering::SeqCst);
        // Nothing to do once converted to the recipe: skipped.
        let r = eng.run(request(&path, Output::Beside), RunControl::new()).await;
        let made = r.files[0].made.clone().unwrap();
        let again = eng.run(request(&made, Output::Keep), RunControl::new()).await;
        assert_eq!(again.files[0].state, FileState::Skipped, "{:?}", again.files[0].plan.as_ref().map(|p| &p.steps));
    }

    /// The new file waits while someone plays the old one, then swaps; a play that doesn't end postpones.
    #[tokio::test]
    async fn real_waits_while_played() {
        let dir = tempfile::tempdir().unwrap();
        let Some((tools, path)) = clip(dir.path(), "The Paper Lantern (2011).avi").await else { return };
        let w = world();
        let eng = Arc::new(Engine::with_timing(
            tools,
            None,
            w.clone(),
            settings(),
            Timing { swap_wait: Duration::from_millis(100), ..quick() },
        ));
        // Starts playing as soon as the encode is under way.
        let ww = w.clone();
        let flip = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(5)).await;
            ww.playing.store(true, Ordering::SeqCst);
        });
        let mut req = request(&path, Output::Keep);
        let r = eng.run(req, RunControl::new()).await;
        flip.await.unwrap();
        // Either it finished before the play started (fast machine) or it waited and gave up: never both files changed.
        let f = &r.files[0];
        assert!(matches!(f.state, FileState::Done | FileState::Postponed), "{:?} {}", f.state, f.message);
        if f.state == FileState::Postponed {
            assert!(path.exists() && !swap::work_dir(&path).exists());
        }
    }

    /// Not enough room, a file that changes, a cancel, and files FFmpeg can't read.
    #[tokio::test]
    async fn real_failures_leave_the_file_alone() {
        let dir = tempfile::tempdir().unwrap();
        let Some((tools, path)) = clip(dir.path(), "The Paper Lantern (2011).avi").await else { return };
        let w = world();
        let eng = Arc::new(Engine::with_timing(tools, None, w.clone(), settings(), quick()));
        // No room: failed, and flagged so it isn't remembered.
        w.free.store(1 << 20, Ordering::SeqCst);
        let r = eng.run(request(&path, Output::Keep), RunControl::new()).await;
        assert!(r.files[0].state == FileState::Failed && r.files[0].no_room, "{}", r.files[0].message);
        assert!(path.exists() && !swap::work_dir(&path).exists());
        w.free.store(1 << 40, Ordering::SeqCst);
        // Cancelled before it starts.
        let ctl = RunControl::new();
        ctl.cancel();
        let r = eng.run(request(&path, Output::Keep), ctl).await;
        assert_eq!(r.state, RunState::Cancelled);
        assert!(path.exists());
        // Not a video at all.
        let junk = dir.path().join("junk.mkv");
        std::fs::write(&junk, b"this is not a film").unwrap();
        let r = eng.run(request(&junk, Output::Keep), RunControl::new()).await;
        assert_eq!(r.files[0].state, FileState::Failed);
        assert!(junk.exists());
        // Gone.
        let r = eng.run(request(&dir.path().join("nothing.mkv"), Output::Keep), RunControl::new()).await;
        assert_eq!(r.files[0].state, FileState::Failed);
    }

    /// Hours, streaming and a pause hold a job; releasing them lets it go (LIB2-111, LIB2-112).
    #[tokio::test]
    async fn the_gate_holds_and_releases() {
        let tools_dir = tempfile::tempdir().unwrap();
        let Some((tools, path)) = clip(tools_dir.path(), "a.avi").await else { return };
        let w = world();
        let mut s = settings();
        (s.hours_on, s.hours_from, s.hours_to) = (true, 1, 7);
        let eng = Arc::new(Engine::with_timing(tools, None, w.clone(), s, quick()));
        let ctl = RunControl::new();
        // Noon is outside 1 to 7.
        let held = tokio::time::timeout(Duration::from_millis(150), eng.gate(&ctl, &path)).await;
        assert!(held.is_err(), "outside the hours it waits");
        w.hour.store(3, Ordering::SeqCst);
        eng.gate(&ctl, &path).await.unwrap();
        w.streaming.store(true, Ordering::SeqCst);
        assert!(
            tokio::time::timeout(Duration::from_millis(100), eng.gate(&ctl, &path)).await.is_err(),
            "streaming holds it"
        );
        let mut s2 = eng.settings();
        s2.pause_while_streaming = false;
        eng.set_settings(s2);
        eng.gate(&ctl, &path).await.unwrap();
        ctl.pause();
        assert!(tokio::time::timeout(Duration::from_millis(100), eng.gate(&ctl, &path)).await.is_err());
        ctl.cancel();
        assert!(matches!(eng.gate(&ctl, &path).await, Err(Error::Cancelled)));
        assert!(lock(&w.phases).contains(&Phase::Held));
    }

    /// A sample encode measures speed and size from twenty seconds (LIB2-105).
    #[tokio::test]
    async fn real_sample() {
        let dir = tempfile::tempdir().unwrap();
        let Some((tools, path)) = clip(dir.path(), "The Paper Lantern (2011).avi").await else { return };
        let eng = Arc::new(Engine::with_timing(tools, None, world(), settings(), quick()));
        let mut req = request(&path, Output::Keep);
        req.policy.video.skip_below_kbps = 0;
        let work = dir.path().join("cache");
        let s = eng.sample(std::slice::from_ref(&path), &req.policy, true, &work, &RunControl::new()).await.unwrap();
        assert!(s.speed > 0.0 && s.est_bytes > 0 && s.est_sec > 0.0, "{s:?}");
        assert!(s.seconds > 0.0 && s.took > 0.0 && s.bytes > 0, "{s:?}");
        assert!(!swap::work_dir(&path).exists() && !work.exists());
    }

    /// Copy-protected files are refused with the guard's sentence (LIB2-107).
    #[tokio::test]
    async fn real_protected_files_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let Some((tools, path)) = clip(dir.path(), "a.avi").await else { return };
        let eng = Arc::new(Engine::with_timing(tools, None, world(), settings(), quick()));
        let enc = dir.path().join("protected.m4v");
        // A file that says it is encrypted in its first bytes.
        std::fs::write(
            &enc,
            [b"\0\0\0\x18ftypM4V \0\0\0\0M4V mp42isom".as_slice(), &[0u8; 64], b"\0\0\0\x10sinf\0\0\0\x08frma"]
                .concat(),
        )
        .unwrap();
        let _ = path;
        let r = eng.run(request(&enc, Output::Keep), RunControl::new()).await;
        let f = &r.files[0];
        assert!(matches!(f.state, FileState::Refused | FileState::Failed), "{:?}", f.state);
        assert!(enc.exists());
    }

    /// After a crash the restart finishes what had finished and undoes what hadn't (LIB2-119).
    #[tokio::test]
    async fn recovery_tells_the_library() {
        let dir = tempfile::tempdir().unwrap();
        let Some((tools, _)) = clip(dir.path(), "a.avi").await else { return };
        let w = world();
        let eng = Engine::with_timing(tools, None, w.clone(), settings(), quick());
        let path = dir.path().join("The Paper Lantern (2011).avi");
        std::fs::write(&path, b"old").unwrap();
        let work = swap::work_dir(&path);
        std::fs::create_dir_all(&work).unwrap();
        let temp = work.join("job.mp4");
        std::fs::write(&temp, b"new").unwrap();
        let j = Journal {
            swap: SwapMode::Keep,
            path: path.clone(),
            temp_path: temp.clone(),
            final_path: swap::final_name(&path, "mp4"),
            kept_path: swap::originals_dir(&path).join(path.file_name().unwrap()),
        };
        std::fs::write(swap::journal_path(&temp), serde_json::to_vec(&j).unwrap()).unwrap();
        std::fs::create_dir_all(swap::originals_dir(&path)).unwrap();
        std::fs::rename(&path, &j.kept_path).unwrap();
        std::fs::rename(&temp, &j.final_path).unwrap();
        let got = eng.recover(dir.path());
        assert!(matches!(got[0], swap::Recovered::Finished(_)));
        assert_eq!(lock(&w.replaced).as_slice(), [(path, j.final_path)]);
    }
}
