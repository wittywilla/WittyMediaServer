// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is playing now. Each playback has an address nobody can guess, which stands for the sign-in of whoever started
//! it, so a system player needs no headers. It ends when it is stopped, when it hasn't been used for a long time, and
//! (for a conversion) when the account's screen time runs out.

use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicI64, Ordering},
    },
    time::{Duration, Instant},
};

use wms_api::Problem;
use wms_core::{Playing, QualityMode, QualityProfile, RemoteStreaming};
use wms_media::{
    Tools,
    hw::{check_expert_args, parse_rate, split_args},
};
use wms_play::{
    disc::{Runner, Running},
    hls::{Config, Quality, Sessions, Spec},
    hw::HardwareSelector,
    plan::{Limits, StreamMode, presets_for_source, size_class, smallest, split_total_kbps},
};

use crate::watching::{self, Stream, Watching};

/// What the server needs to convert video: FFmpeg, and a folder to work in.
#[derive(Debug, Clone)]
pub struct Playback {
    /// Where FFmpeg and ffprobe are.
    pub tools: Tools,
    /// Where converted pieces are kept while they play. Folders of the kind a stream makes are cleared at the start.
    pub transcode_dir: PathBuf,
    /// How many conversions run at once.
    pub max_transcodes: usize,
    /// The hardware encoders the owner allows, best first (such as `h264_nvenc`). Empty means software only, and
    /// nothing is tested at the start.
    pub hardware_encoders: Vec<String>,
    /// How the graphics chip is looked for, when hardware encoders are allowed.
    pub probe: wms_media::hw::ProbeOptions,
    /// Where canvases are kept, once made.
    pub canvas_dir: PathBuf,
    /// The machine to convert on. None works it out from this one.
    pub machine: Option<wms_media::hw::Machine>,
    /// This FFmpeg can make the first seconds of a stream faster than the rest.
    pub readrate_burst: bool,
}

impl Playback {
    /// Software encoding in `transcode_dir`, with at most `max_transcodes` conversions at once.
    pub fn new(tools: Tools, transcode_dir: PathBuf, max_transcodes: usize) -> Playback {
        let canvas_dir = transcode_dir.with_file_name("canvases");
        Playback {
            tools,
            transcode_dir,
            max_transcodes,
            hardware_encoders: Vec::new(),
            probe: wms_media::hw::ProbeOptions::default(),
            canvas_dir,
            machine: None,
            readrate_burst: false,
        }
    }

    /// Converts as on `machine`: a small one brings a large picture down.
    #[must_use]
    pub fn with_machine(self, machine: wms_media::hw::Machine) -> Playback {
        Playback { machine: Some(machine), ..self }
    }

    /// Allows every hardware encoder the server knows. The owner's setting narrows the list at each start of a stream.
    #[must_use]
    pub fn with_all_hardware(self) -> Playback {
        let all = wms_play::hls::HARDWARE_ENCODERS.map(String::from).to_vec();
        self.with_hardware(all, wms_media::hw::ProbeOptions::default())
    }

    /// Says whether this FFmpeg can make the first seconds of a stream faster
    /// ([`wms_play::hls::readrate_burst_supported`]).
    #[must_use]
    pub fn with_readrate_burst(self, can: bool) -> Playback {
        Playback { readrate_burst: can, ..self }
    }

    /// Keeps canvases in `dir`.
    #[must_use]
    pub fn with_canvases(self, dir: PathBuf) -> Playback {
        Playback { canvas_dir: dir, ..self }
    }

    /// Allows these hardware encoders, and looks for the chip as `probe` says.
    #[must_use]
    pub fn with_hardware(self, encoders: Vec<String>, probe: wms_media::hw::ProbeOptions) -> Playback {
        Playback { hardware_encoders: encoders, probe, ..self }
    }
}

/// What the owner decided about playing, read from the settings at the start of every playback, so that a change counts
/// from the next one and nothing is kept in step.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlayRules {
    /// Whether a file may be sent as it is.
    pub allow_direct: bool,
    /// The server's streaming mode; a device's own choice wins, and robust applies only away from home.
    pub stream_mode: StreamMode,
    /// What anyone may be sent at most.
    pub limits: Limits,
    /// What a viewer away from home may be sent at most.
    pub remote_limits: Limits,
    /// The rate of converted stereo sound, kbit/s. 0 is the usual one.
    pub audio_kbps: u32,
    /// The most a converted picture may use, kbit/s. 0 is no limit.
    pub video_max_kbps: u32,
    /// The encoder's preset.
    pub preset: &'static str,
    /// Constant quality.
    pub crf: u32,
    /// The owner's own encoder options, which replace the server's.
    pub video_args: Vec<String>,
    /// The owner's own output options.
    pub output_args: Vec<String>,
    /// A weak computer: the least work wherever there's a choice.
    pub low_power: bool,
}

/// The tallest picture a conversion makes on a computer set to low power.
const LOW_POWER_LINES: u32 = 720;

/// The lines a conversion makes on a computer set to low power, when `asked` is the most it would have made.
fn low_power_lines(asked: Option<u32>) -> u32 {
    asked.filter(|lines| *lines > 0).map_or(LOW_POWER_LINES, |lines| lines.min(LOW_POWER_LINES))
}

/// The preset, the constant quality and the rate of the sound that these settings come to.
fn quality_of(p: &wms_core::PlaybackSettings) -> (&'static str, u32, u32) {
    let easy = p.quality_mode == QualityMode::Easy;
    match p.quality_profile {
        _ if easy && p.low_power => ("ultrafast", 23, 160),
        _ if !easy => (p.preset.as_str(), p.crf, p.audio_kbps),
        QualityProfile::Speed => ("superfast", 23, 160),
        QualityProfile::Balanced => ("veryfast", 21, 192),
        QualityProfile::Quality => ("medium", 19, 256),
    }
}

impl PlayRules {
    pub(crate) fn of(settings: &wms_core::Settings) -> PlayRules {
        let p = &settings.playback;
        let easy = p.quality_mode == QualityMode::Easy;
        let (preset, crf, audio_kbps) = quality_of(p);
        let expert = |setting: &str, text: &str| {
            if p.quality_mode != QualityMode::Expert {
                return Vec::new();
            }
            // Checked when it was saved, and again here: a database can come from elsewhere.
            let args = split_args(text);
            match check_expert_args(&args) {
                Ok(()) => args,
                Err(err) => {
                    tracing::warn!(setting, %err, "ignoring the expert FFmpeg options");
                    Vec::new()
                }
            }
        };
        PlayRules {
            allow_direct: p.direct_play,
            stream_mode: match settings.remote_streaming {
                RemoteStreaming::Robust => StreamMode::Robust,
                RemoteStreaming::Standard => StreamMode::Standard,
            },
            limits: Limits { max_height: p.max_height, max_kbps: p.max_kbps },
            remote_limits: Limits { max_height: p.remote_max_height, max_kbps: p.remote_max_kbps },
            audio_kbps,
            video_max_kbps: if easy { 0 } else { p.video_max_kbps },
            preset,
            crf,
            video_args: expert("videoArgs", &p.video_args),
            output_args: expert("outputArgs", &p.output_args),
            low_power: p.low_power,
        }
    }

    /// Holds everyone's limits to what one account may be sent at most, wherever it is.
    pub(crate) fn held_to(mut self, account: wms_core::StreamLimits) -> PlayRules {
        self.limits = Limits {
            max_height: smallest(self.limits.max_height, account.max_height),
            max_kbps: smallest(self.limits.max_kbps, account.max_kbps),
        };
        self
    }

    /// Puts the owner's quality into a conversion that was made from a plan. The plan's own rate stays where it is lower.
    pub(crate) fn apply(&self, spec: &mut Spec) {
        spec.quality.preset = Some(self.preset.to_owned());
        spec.quality.crf = self.crf;
        spec.quality.video_args.clone_from(&self.video_args);
        spec.quality.output_args.clone_from(&self.output_args);
        // Only what is converted anyway: a file sent as it is costs a weak computer nothing.
        if self.low_power && !spec.copy_video {
            spec.max_height = Some(low_power_lines(spec.max_height));
        }
        if self.video_max_kbps > 0 {
            spec.quality.max_rate = Some(format!("{}k", self.video_max_kbps));
            if let Some(rate) = &spec.video_bitrate {
                let kbps = u32::try_from(parse_rate(rate) / 1000).unwrap_or(0);
                spec.video_bitrate = Some(self.video_rate(kbps));
            }
        }
    }

    /// A picture's rate of `kbps`, held to the owner's limit.
    pub(crate) fn video_rate(&self, kbps: u32) -> String {
        format!("{}k", smallest(kbps, self.video_max_kbps))
    }

    /// What anyone, or a viewer away from home, may be sent at most.
    pub(crate) fn limits_for(&self, away: bool) -> Limits {
        let remote = if away { self.remote_limits } else { Limits::default() };
        Limits {
            max_height: smallest(self.limits.max_height, remote.max_height),
            max_kbps: smallest(self.limits.max_kbps, remote.max_kbps),
        }
    }

    /// The conversions on offer of a picture this size, as (lines, kbit/s), largest first: the menu's sizes, none over
    /// the file's own, held to what this viewer may be sent. Lines are of a 16:9 picture, as `quality` takes them.
    pub(crate) fn ladder(&self, away: bool, width: u32, height: u32, kbps: u32) -> Vec<(u32, u32)> {
        if width == 0 || height == 0 {
            return Vec::new();
        }
        let limits = self.limits_for(away);
        let most = if self.low_power { low_power_lines(Some(limits.max_height)) } else { limits.max_height };
        // Never more lines than the file has: a wide picture has fewer than its size class.
        let own = size_class(width, height).min(height);
        let mut steps: Vec<(u32, u32)> = Vec::new();
        let all = presets_for_source(width, height, kbps)
            .into_iter()
            .filter(|p| most == 0 || p.height <= most)
            .map(|p| (p.height > own, (p.height.min(own), smallest(p.kbps, limits.max_kbps))));
        for (cut, step) in all {
            // Two sizes cut to the same lines are one step, the better.
            if !(cut && steps.iter().any(|s| s.0 == step.0)) {
                steps.push(step);
            }
        }
        steps
    }

    /// What a module wants played, held to this height, and made the light way when the owner says the computer is weak.
    pub(crate) fn disc_media(&self, media: &wms_play::disc::Media, height: u32) -> wms_play::disc::Media {
        wms_play::disc::Media {
            max_height: i64::from(height),
            low_power: media.low_power || self.low_power,
            ..media.clone()
        }
    }

    /// The height and the quality of a disc title, which is converted without a plan.
    pub(crate) fn for_disc(&self, away: bool, asked: Limits) -> (u32, Quality) {
        let mut limits = self.limits_for(away);
        limits.max_kbps = smallest(limits.max_kbps, asked.max_kbps);
        let usual = if self.audio_kbps > 0 { self.audio_kbps } else { 192 };
        let (mut video, mut audio) = (self.video_max_kbps, usual);
        if limits.max_kbps > 0 {
            let (v, a) = split_total_kbps(limits.max_kbps, 0, usual);
            (video, audio) = (smallest(video, v), a);
        }
        let mut quality = Quality {
            preset: Some(self.preset.to_owned()),
            crf: self.crf,
            max_rate: (video > 0).then(|| format!("{video}k")),
            audio_rate: Some(format!("{audio}k")),
            video_args: self.video_args.clone(),
            output_args: self.output_args.clone(),
            ..Quality::default()
        };
        if limits.max_kbps > 0 && !quality.video_args.is_empty() {
            // The owner's options replace the encoder's, never the limit: it comes last and wins.
            quality
                .video_args
                .extend(["-maxrate", &format!("{video}k"), "-bufsize", &format!("{}k", 2 * video)].map(String::from));
        }
        (smallest(asked.max_height, limits.max_height), quality)
    }
}

/// The engine that converts.
pub(crate) struct Engine {
    pub tools: Tools,
    pub sessions: Sessions,
    pub dir: PathBuf,
    pub selector: HardwareSelector,
    /// The hardware encoders a conversion may use.
    pub hardware: Vec<String>,
    pub disc: Runner,
    /// Where canvases are kept.
    pub canvas_dir: PathBuf,
    /// Canvases are made one at a time.
    pub canvas_turn: tokio::sync::Semaphore,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine").finish_non_exhaustive()
    }
}

impl Engine {
    /// The hardware encoders that were tried and work.
    pub(crate) fn working_encoders(&self) -> Vec<String> {
        let (status, _) = self.selector.hardware_status();
        status.into_iter().filter(|s| s.working).map(|s| s.encoder.name.to_owned()).collect()
    }

    /// Needs a runtime: the sessions keep their own watch, and the chip is tested in the background.
    pub(crate) fn start(p: Playback) -> Engine {
        let selector = HardwareSelector::from_tools(&p.tools);
        let mut config = Config::new(p.tools.ffmpeg.clone(), p.transcode_dir.clone());
        // 0 is filled in by what the machine can carry.
        config.max_transcodes = p.max_transcodes;
        config.readrate_burst = p.readrate_burst;
        let machine = p.machine.unwrap_or_else(wms_media::hw::Machine::current);
        wms_play::hw::configure(&mut config, &selector, &machine);
        if !p.hardware_encoders.is_empty() {
            selector.start(p.tools.ffmpeg.clone(), p.probe);
        }
        let settings = wms_play::disc::Settings {
            segment_sec: DISC_SEGMENT_SEC,
            cpus: config.cpus,
            host_cpus: config.host_cpus,
            ..wms_play::disc::Settings::default()
        };
        let disc = Runner::new(Arc::new(p.tools.clone()), settings);
        // Lists of parts left by an earlier run.
        let _ = std::fs::remove_dir_all(p.transcode_dir.join("lists"));
        Engine {
            sessions: Sessions::new(config),
            tools: p.tools,
            dir: p.transcode_dir,
            selector,
            hardware: p.hardware_encoders,
            disc,
            canvas_dir: p.canvas_dir,
            canvas_turn: tokio::sync::Semaphore::new(1),
        }
    }
}

/// How long the pieces of a disc title are, seconds.
pub(crate) const DISC_SEGMENT_SEC: f64 = 4.0;

/// A disc title that is being converted.
#[derive(Debug)]
pub(crate) struct DiscRun {
    pub dir: PathBuf,
    /// The playlist FFmpeg writes as it goes.
    pub playlist: PathBuf,
    running: tokio::sync::Mutex<Option<Running>>,
}

impl DiscRun {
    pub(crate) fn new(dir: PathBuf, running: Running) -> DiscRun {
        DiscRun { playlist: running.playlist.clone(), dir, running: tokio::sync::Mutex::new(Some(running)) }
    }

    pub(crate) async fn stop(&self) {
        if let Some(running) = self.running.lock().await.take() {
            running.stop().await;
        }
    }

    /// Whether the title was stopped at an encrypted unit.
    pub(crate) async fn refused(&self) -> bool {
        self.running.lock().await.as_ref().is_some_and(|r| r.refusal().is_some())
    }
}

impl Drop for DiscRun {
    fn drop(&mut self) {
        // The conversion ends with its handle; its pieces go with it.
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// How a playback reaches the device.
#[derive(Debug)]
pub(crate) enum How {
    /// The file as it is.
    Direct {
        path: PathBuf,
        mime: &'static str,
        /// Where it was recorded is kept from whoever plays it.
        no_places: bool,
    },
    /// A podcast's episode, as its maker's site sends it.
    Far(crate::podcasts::FarSound),
    /// Converted into HLS pieces by a session of the same name.
    Hls,
    /// A disc title converted as it plays.
    Disc(Arc<DiscRun>),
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

/// Ends what converts a playback: the sessions of its stream, or a disc conversion.
pub(crate) type Stopper = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

/// Someone started or stopped playing a title. What modules are told: `playback.started` and `playback.stopped`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlaybackEvent {
    /// True when it started, false when it stopped.
    pub started: bool,
    /// The title.
    pub item: i64,
    /// The account.
    pub user: i64,
    /// The sign-in of the device.
    pub session: i64,
    /// Which playing of it this is.
    pub play: u64,
}

/// Says once that a playback has stopped, however it ended: stopped, its time ran out, let go unused, or its sign-in ended.
pub(crate) struct Announce {
    events: tokio::sync::broadcast::Sender<PlaybackEvent>,
    item: i64,
    user: i64,
    session: i64,
    play: u64,
    stopped: std::sync::atomic::AtomicBool,
}

impl Announce {
    pub(crate) fn finish(&self) {
        if !self.stopped.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let _ = self.events.send(PlaybackEvent {
                started: false,
                item: self.item,
                user: self.user,
                session: self.session,
                play: self.play,
            });
        }
    }
}

/// One playback.
pub(crate) struct Entry {
    /// The title it plays, for the ones that play a title.
    item: Option<i64>,
    /// The request by which a parent lent the title for a while, when only that opens it. Zero: none.
    lent: AtomicI64,
    /// Whether a new conversion of the same title by the same sign-in ends it.
    replaceable: bool,
    announce: Option<Arc<Announce>>,
    time_watch: Option<tokio::task::JoinHandle<()>>,
    /// Whose it is.
    pub account: i64,
    /// The sign-in (session) of the device that started it. The address dies with it.
    pub login: i64,
    pub how: How,
    /// The file the subtitles inside it are read from.
    pub media: PathBuf,
    pub subtitles: Vec<Subtitle>,
    /// Which subtitle tracks the master playlist lists, in its own order.
    pub renditions: Vec<usize>,
    /// The HLS sessions that convert it, one for each step of a ladder (best first).
    pub sessions: Vec<String>,
    /// Which of them a player starts at.
    pub start: usize,
    /// What counts the account's screen time.
    pub playing: Playing,
    /// What the statistics know of it, for what someone watches.
    pub stream: Option<Arc<Stream>>,
    /// The list that joins the parts of a film, removed with the playback.
    list: Option<PathBuf>,
    /// Files written out for this playback, removed with it.
    scratch: Option<tempfile::TempDir>,
    stopper: Option<Stopper>,
    /// Closed with the playback, which ends the answers still being sent.
    pub cut: tokio::sync::watch::Sender<bool>,
    watch: Option<tokio::task::JoinHandle<()>>,
    pub used: Arc<Mutex<Instant>>,
}

impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry").field("account", &self.account).field("how", &self.how).finish_non_exhaustive()
    }
}

impl Entry {
    pub(crate) fn new(account: i64, login: i64, how: How, media: PathBuf, playing: Playing) -> Entry {
        Entry {
            item: None,
            lent: AtomicI64::new(0),
            replaceable: false,
            announce: None,
            time_watch: None,
            account,
            login,
            how,
            media,
            subtitles: Vec::new(),
            renditions: Vec::new(),
            sessions: Vec::new(),
            start: 0,
            playing,
            stream: None,
            list: None,
            scratch: None,
            stopper: None,
            cut: tokio::sync::watch::channel(false).0,
            watch: None,
            used: Arc::new(Mutex::new(Instant::now())),
        }
    }

    /// Resolves when the account's time is up.
    pub(crate) async fn ended(&self) {
        self.playing.ended().await;
    }

    /// The title it plays: modules are told when it starts and stops.
    #[must_use]
    pub(crate) fn item(mut self, item: i64) -> Entry {
        self.item = Some(item);
        self
    }

    /// Another conversion of the same title by the same sign-in ends this one.
    #[must_use]
    pub(crate) fn replaceable(mut self, yes: bool) -> Entry {
        self.replaceable = yes;
        self
    }

    /// Keeps these files for as long as the playback lasts.
    #[must_use]
    pub(crate) fn scratch(mut self, scratch: Option<tempfile::TempDir>) -> Entry {
        self.scratch = scratch;
        self
    }

    #[must_use]
    pub(crate) fn subtitles(mut self, subtitles: Vec<Subtitle>, renditions: Vec<usize>) -> Entry {
        self.subtitles = subtitles;
        self.renditions = renditions;
        self
    }

    /// The sessions that convert it, and which one a player starts at.
    #[must_use]
    pub(crate) fn rungs(mut self, ids: Vec<String>, start: usize) -> Entry {
        self.sessions = ids;
        self.start = start;
        self
    }

    #[must_use]
    pub(crate) fn list(mut self, list: Option<PathBuf>) -> Entry {
        self.list = list;
        self
    }

    /// What ends the conversion. It runs when the playback ends and when the account's time runs out (nothing waits for
    /// that on an account without limits).
    #[must_use]
    pub(crate) fn stopping(mut self, stopper: Stopper) -> Entry {
        let (playing, stop) = (self.playing.clone(), stopper.clone());
        self.watch = Some(tokio::spawn(async move {
            playing.ended().await;
            stop().await;
        }));
        self.stopper = Some(stopper);
        self
    }

    /// Ends what converts it now. The rest goes when nobody holds it any more.
    pub(crate) async fn stop(&self) {
        if let Some(stop) = &self.stopper {
            stop().await;
        }
    }

    /// Which step of the ladder a player asked for: the one it starts at when it said nothing.
    pub(crate) fn rung(&self, asked: Option<i32>) -> Option<usize> {
        let n = match asked {
            None => self.start,
            Some(n) => usize::try_from(n).ok()?,
        };
        (n < self.sessions.len()).then_some(n)
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        if let Some(watch) = &self.time_watch {
            watch.abort();
        }
        if let Some(announce) = &self.announce {
            announce.finish();
        }
        if let Some(watch) = &self.watch {
            watch.abort();
        }
        if let Some(list) = &self.list {
            let _ = std::fs::remove_file(list);
        }
        if let (Some(stop), Ok(runtime)) = (self.stopper.take(), tokio::runtime::Handle::try_current()) {
            runtime.spawn(async move { stop().await });
        }
    }
}

/// How long a playback may go unused before its address ends: a player asks for something every few seconds while it
/// plays, and a paused one is let go after this, then starts again from where it was. Checked when a playback is asked
/// for or another is started, so nothing runs while nothing plays.
pub(crate) const IDLE: Duration = Duration::from_secs(5 * 60);

/// Everything playing.
/// The most addresses one sign-in holds at once.
const MOST_PER_SIGN_IN: usize = 32;

pub(crate) struct Playbacks {
    map: Mutex<HashMap<String, Arc<Entry>>>,
    idle: Duration,
    events: tokio::sync::broadcast::Sender<PlaybackEvent>,
    pub watching: Arc<Watching>,
}

impl Default for Playbacks {
    fn default() -> Self {
        Playbacks::idle_after(IDLE)
    }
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
    pub(crate) fn idle_after(idle: Duration) -> Playbacks {
        Playbacks {
            map: Mutex::new(HashMap::new()),
            idle,
            events: tokio::sync::broadcast::channel(64).0,
            watching: Arc::default(),
        }
    }

    fn map(&self) -> MutexGuard<'_, HashMap<String, Arc<Entry>>> {
        self.map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Ends the conversions this sign-in had of this title. A viewer converts one stream of a title at a time: the one a
    /// player changed from (another size, other tracks) would otherwise go on converting beside the new one (LIB2-034).
    fn leave_others(&self, login: i64, item: i64) {
        let old: Vec<Arc<Entry>> = {
            let mut map = self.map();
            let ids: Vec<String> = map
                .iter()
                .filter(|(_, e)| e.login == login && e.item == Some(item) && e.replaceable)
                .map(|(id, _)| id.clone())
                .collect();
            ids.iter().filter_map(|id| map.remove(id)).collect()
        };
        // Dropped outside the lock: that is what stops them.
        drop(old);
    }

    /// How many titles are being played now.
    pub(crate) fn playing(&self) -> usize {
        self.map().len()
    }

    /// Adds one. Ones nobody has used lately go now, so nothing needs a timer.
    pub(crate) fn insert(&self, id: String, mut entry: Entry) {
        if let (Some(item), How::Hls) = (entry.item, &entry.how) {
            self.leave_others(entry.login, item);
        }
        if let Some(item) = entry.item {
            static PLAYS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let play = PLAYS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let announce = Arc::new(Announce {
                events: self.events.clone(),
                item,
                user: entry.account,
                session: entry.login,
                play,
                stopped: std::sync::atomic::AtomicBool::new(false),
            });
            let _ = self.events.send(PlaybackEvent {
                started: true,
                item,
                user: entry.account,
                session: entry.login,
                play,
            });
            // The account's time running out stops it too, though its address stays until it is let go.
            if tokio::runtime::Handle::try_current().is_ok() {
                let playing = entry.playing.clone();
                let again = announce.clone();
                entry.time_watch = Some(tokio::spawn(async move {
                    playing.ended().await;
                    again.finish();
                }));
            }
            entry.announce = Some(announce);
        }
        let method = match entry.how {
            How::Direct { .. } | How::Far(_) => watching::DIRECT,
            How::Hls | How::Disc(_) => watching::TRANSCODE,
        };
        let stream = self.watching.start(entry.account, entry.item, method, &entry.media, entry.used.clone());
        entry.stream = Some(stream);
        let mut map = self.map();
        map.retain(|_, e| used(e).elapsed() < self.idle);
        // One sign-in can't pile them up: past the most, the one longest unused goes.
        let mut gone = Vec::new();
        loop {
            let mine = map.iter().filter(|(_, e)| e.login == entry.login);
            if mine.clone().count() < MOST_PER_SIGN_IN {
                break;
            }
            let Some(oldest) = mine.min_by_key(|(_, e)| *used(e)).map(|(id, _)| id.clone()) else { break };
            gone.extend(map.remove(&oldest));
        }
        map.insert(id, Arc::new(entry));
        // Dropped outside the lock: that is what stops them.
        drop(map);
        drop(gone);
    }

    /// The playback at exactly this address, counted as used. Nothing else is looked at: not a start of an address, not a
    /// neighbour of it.
    pub(crate) fn get(&self, id: &str) -> Result<Arc<Entry>, Problem> {
        let mut map = self.map();
        let entry = map.get(id).cloned().ok_or_else(Problem::not_found)?;
        if used(&entry).elapsed() >= self.idle {
            map.remove(id);
            return Err(Problem::not_found());
        }
        *used(&entry) = Instant::now();
        Ok(entry)
    }

    /// How long until the playback at this address has gone unused for too long. `None` when there is none, or it was let
    /// go now for that.
    pub(crate) fn left(&self, id: &str) -> Option<Duration> {
        let mut map = self.map();
        let entry = map.get(id)?;
        let left = self.idle.saturating_sub(used(entry).elapsed());
        if left.is_zero() {
            let gone = map.remove(id);
            // Dropped outside the lock: that is what stops it.
            drop(map);
            drop(gone);
            return None;
        }
        Some(left)
    }

    /// Ends every playback of an account, for when what it may watch changes.
    pub(crate) fn end_account(&self, account: i64) {
        let old: Vec<Arc<Entry>> = {
            let mut map = self.map();
            let ids: Vec<String> = map.iter().filter(|(_, e)| e.account == account).map(|(id, _)| id.clone()).collect();
            ids.iter().filter_map(|id| map.remove(id)).collect()
        };
        drop(old);
    }

    /// Notes that only what a parent lent opens a playback's title: it ends with that.
    pub(crate) fn lend(&self, id: &str, request: i64) {
        if let Some(entry) = self.map().get(id) {
            entry.lent.store(request, Ordering::Release);
        }
    }

    /// Ends one playback.
    pub(crate) fn end(&self, id: &str) {
        // Dropped here, outside the lock: that is what stops what converts it.
        drop(self.remove(id));
    }

    /// Ends every playback that a title lent for a while was opened by.
    fn end_lent(&self, request: i64) {
        let old: Vec<Arc<Entry>> = {
            let mut map = self.map();
            let by_it = |e: &Entry| e.lent.load(Ordering::Acquire) == request;
            let ids: Vec<String> = map.iter().filter(|(_, e)| by_it(e)).map(|(id, _)| id.clone()).collect();
            ids.iter().filter_map(|id| map.remove(id)).collect()
        };
        drop(old);
    }

    /// Ends an account's playbacks at every change of what it may see or do, however that came about: the one place all
    /// of them pass through.
    pub(crate) fn end_with_limits(self: &Arc<Self>, core: &wms_core::Core) {
        let playbacks = Arc::downgrade(self);
        core.listen(move |h| match (h, playbacks.upgrade()) {
            (wms_core::Happened::LimitsChanged(account), Some(p)) => p.end_account(*account),
            (wms_core::Happened::LendingEnded { request, .. }, Some(p)) => p.end_lent(*request),
            // A sign-in that ends stops what it was playing at once, not when its address is next used.
            (wms_core::Happened::SessionEnded(session), Some(p)) => {
                p.end_session(*session);
            }
            _ => {}
        });
    }

    /// Asked once a playback is in the list: whether whoever it is for still has the limits it was judged by. A change
    /// from here on ends it with the others; one from before then found nothing to end, so it ends now.
    pub(crate) async fn judged(
        &self,
        core: &wms_core::Core,
        viewer: &wms_core::Viewer,
        id: &str,
    ) -> Result<(), Problem> {
        let now = core.viewer_of(viewer.session).await;
        let same = |v: &wms_core::Viewer| v.limits == viewer.limits && v.account.role == viewer.account.role;
        if matches!(&now, Ok(Some(v)) if same(v)) {
            return Ok(());
        }
        // Dropped here: that is what stops what converts it.
        drop(self.remove(id));
        now.map_err(crate::api::problem)?;
        Err(Problem::new(http::StatusCode::CONFLICT, "limits_changed", "What this profile may watch just changed")
            .detail("Start it again."))
    }

    /// Ends every playback that a sign-in (session) started, and what converts them.
    pub(crate) fn end_session(&self, session: i64) -> usize {
        let gone: Vec<Arc<Entry>> = {
            let mut map = self.map();
            let ids: Vec<String> = map.iter().filter(|(_, e)| e.login == session).map(|(id, _)| id.clone()).collect();
            ids.iter().filter_map(|id| map.remove(id)).collect()
        };
        for announce in gone.iter().filter_map(|e| e.announce.as_ref()) {
            announce.finish();
        }
        // Dropped outside the lock: that is what stops them.
        gone.len()
    }

    /// What the statistics know of a playback, without counting this as using it.
    pub(crate) fn stream(&self, id: &str) -> Option<Arc<Stream>> {
        self.map().get(id).and_then(|e| e.stream.clone())
    }

    pub(crate) fn remove(&self, id: &str) -> Option<Arc<Entry>> {
        let entry = self.map().remove(id);
        if let Some(announce) = entry.as_ref().and_then(|e| e.announce.as_ref()) {
            announce.finish();
        }
        entry
    }

    /// Told when titles start and stop playing.
    pub(crate) fn events(&self) -> tokio::sync::broadcast::Receiver<PlaybackEvent> {
        self.events.subscribe()
    }
}

/// A name nobody can guess, made to be a session's name too: 128 random bits from the operating system.
pub(crate) fn new_id() -> Result<String, Problem> {
    let mut random = [0u8; 16];
    getrandom::fill(&mut random).map_err(|e| Problem::internal(&e))?;
    let mut id = String::from("v-");
    for byte in random {
        id.push_str(&format!("{byte:02x}"));
    }
    Ok(id)
}

/// Hides a playback's address in a path, for logs: the address is all the credential a player has.
pub(crate) fn redact(path: &str) -> std::borrow::Cow<'_, str> {
    let Some(at) = path.find("/playbacks/") else { return path.into() };
    let from = at + "/playbacks/".len();
    let end = path[from..].find('/').map_or(path.len(), |n| from + n);
    if from == end {
        return path.into();
    }
    format!("{}<redacted>{}", &path[..from], &path[end..]).into()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    /// A disc is converted without a plan, so the limits are worked out for it: the lower of the two away from home, and
    /// over the owner's own options too.
    #[test]
    fn a_disc_is_held_to_the_limits() {
        let mut rules = PlayRules {
            allow_direct: true,
            stream_mode: StreamMode::Standard,
            limits: Limits { max_height: 480, max_kbps: 0 },
            remote_limits: Limits { max_height: 360, max_kbps: 1000 },
            audio_kbps: 256,
            video_max_kbps: 0,
            preset: "fast",
            crf: 20,
            video_args: Vec::new(),
            output_args: Vec::new(),
            low_power: false,
        };
        let media = |low_power| wms_play::disc::Media { low_power, ..Default::default() };
        assert!(!rules.disc_media(&media(false), 480).low_power);
        assert!(rules.disc_media(&media(true), 480).low_power, "a module may ask for it");
        rules.low_power = true;
        let made = rules.disc_media(&media(false), 480);
        assert!(made.low_power && made.max_height == 480, "and the owner decides it for every disc");
        let lines = |max_height| Limits { max_height, max_kbps: 0 };
        let (height, quality) = rules.for_disc(false, lines(0));
        assert_eq!((height, quality.max_rate, quality.audio_rate.as_deref()), (480, None, Some("256k")));
        let (height, quality) = rules.for_disc(true, lines(720));
        assert_eq!(
            (height, quality.max_rate.as_deref(), quality.audio_rate.as_deref()),
            (360, Some("872k"), Some("128k"))
        );
        assert_eq!(rules.for_disc(true, lines(240)).0, 240, "a module may ask for less");
        let (_, asked) = rules.for_disc(true, Limits { max_height: 0, max_kbps: 600 });
        assert_eq!(asked.max_rate.as_deref(), Some("472k"), "a viewer may ask for less");
        let (_, asked) = rules.for_disc(true, Limits { max_height: 0, max_kbps: 9000 });
        assert_eq!(asked.max_rate.as_deref(), Some("872k"), "but not for more");
        rules.video_args = vec!["-crf".into(), "18".into()];
        assert_eq!(
            rules.for_disc(true, lines(0)).1.video_args,
            ["-crf", "18", "-maxrate", "872k", "-bufsize", "1744k"]
        );
    }

    #[test]
    fn the_ladder_stops_at_the_file_and_at_the_viewers_limits() {
        let rules = PlayRules {
            allow_direct: true,
            stream_mode: StreamMode::Standard,
            limits: Limits { max_height: 720, max_kbps: 0 },
            remote_limits: Limits { max_height: 480, max_kbps: 1000 },
            audio_kbps: 0,
            video_max_kbps: 0,
            preset: "fast",
            crf: 20,
            video_args: Vec::new(),
            output_args: Vec::new(),
            low_power: false,
        };
        assert_eq!(rules.ladder(false, 1920, 1080, 0), [(720, 4000), (480, 1500), (360, 800)]);
        assert_eq!(rules.ladder(true, 1920, 1080, 0), [(480, 1000), (360, 800)]);
        assert_eq!(rules.ladder(false, 640, 360, 0), [(360, 800)]);
        assert!(rules.ladder(false, 0, 0, 0).is_empty());
        // A wide film of 800 lines is offered none over them.
        let free = PlayRules { limits: Limits::default(), ..rules };
        let wide = free.ladder(false, 1920, 800, 0);
        assert_eq!((wide[0].0, wide[1].0), (800, 720), "{wide:?}");
        assert!(free.ladder(false, 1920, 600, 0).iter().all(|(lines, _)| *lines <= 600));
    }

    #[test]
    fn low_power_makes_at_most_720_lines() {
        assert_eq!([None, Some(0), Some(1080), Some(480)].map(low_power_lines), [720, 720, 720, 480]);
    }

    /// A weak computer gets the least work there is, unless the owner has set the encoder up in person.
    #[test]
    fn low_power_takes_the_quickest_preset_and_leaves_the_owners_own_alone() {
        let mut p = wms_core::PlaybackSettings { quality_mode: QualityMode::Easy, ..Default::default() };
        p.quality_profile = QualityProfile::Quality;
        assert_eq!(quality_of(&p), ("medium", 19, 256));
        p.low_power = true;
        assert_eq!(quality_of(&p), ("ultrafast", 23, 160));
        p.quality_mode = QualityMode::Advanced;
        assert_eq!(quality_of(&p), (p.preset.as_str(), p.crf, p.audio_kbps));
    }

    /// A program that says it has two encoders, and starts nothing else: what the start-up tests of the graphics chip run.
    #[cfg(unix)]
    async fn fake_ffmpeg(dir: &std::path::Path) -> Tools {
        use std::os::unix::fs::PermissionsExt as _;
        let fake = dir.join("ffmpeg");
        let script = "#!/bin/sh\ncase \"$*\" in\n *-encoders*) printf ' V....D libx264 x\\n V....D h264_nvenc n\\n' ;;\nesac\nexit 0\n";
        std::fs::write(&fake, script).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let find = wms_media::Locate {
            ffmpeg: Some(fake.clone()),
            ffprobe: Some(fake),
            search_dirs: Vec::new(),
            path_var: Some(String::new().into()),
            probe_slots: 1,
        };
        wms_media::Tools::locate(find).await.unwrap()
    }

    /// The engine tests the chip once and uses what works; with nothing allowed it is software only and tests nothing.
    #[cfg(unix)]
    #[tokio::test]
    async fn the_engine_uses_the_hardware_that_works_and_software_otherwise() {
        let dir = tempfile::tempdir().unwrap();
        let tools = fake_ffmpeg(dir.path()).await;
        let nvidia = wms_media::hw::GpuDevice {
            path: "/dev/nvidia0".into(),
            vendor: "nvidia".into(),
            driver: "nvidia".into(),
            usable: true,
            group: 0,
            ..Default::default()
        };
        let opts = wms_media::hw::ProbeOptions {
            gpus: Some(vec![nvidia]),
            container: Some(false),
            vainfo: None,
            apple: false,
            unix_gpu: true,
            limits: vec![Duration::from_secs(20)],
        };
        let on = Engine::start(
            Playback::new(tools.clone(), dir.path().join("t"), 1).with_hardware(vec!["h264_nvenc".into()], opts),
        );
        assert_eq!(on.hardware, ["h264_nvenc"], "what the owner allows goes to every conversion");
        for _ in 0..200 {
            if on.selector.hardware_status().1 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let (status, done) = on.selector.hardware_status();
        assert!(done);
        assert!(status.iter().any(|s| s.encoder.name == "h264_nvenc" && s.working), "{status:?}");
        // Software is what is left for the rest: nothing else was found working.
        assert!(!status.iter().any(|s| s.working && s.encoder.name != "h264_nvenc"));

        let off = Engine::start(Playback::new(tools, dir.path().join("t2"), 1));
        assert!(off.hardware.is_empty());
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!off.selector.hardware_status().1, "nothing is tested when no hardware encoder is allowed");
    }

    use super::redact;

    /// What a sign-in started ends with it, and nothing else does.
    #[tokio::test]
    async fn ending_a_sign_in_ends_what_it_started() {
        let folder = tempfile::tempdir().unwrap();
        let core = wms_core::Core::new(wms_db::Db::open(folder.path()).unwrap()).await.unwrap();
        let here = wms_core::Origin {
            address: std::net::Ipv4Addr::LOCALHOST.into(),
            here: true,
            home: true,
            secure: false,
            proxied: false,
        };
        let made = core.create_first_account("owner", "a long enough password".into(), "one".into(), None, here).await;
        let token = made.unwrap().token;
        let viewer = core.viewer(&token).await.unwrap().unwrap();
        let playbacks = Playbacks::default();
        let mut sending = Vec::new();
        for (id, login) in [("v-a", viewer.session), ("v-b", viewer.session), ("v-c", viewer.session + 1)] {
            let playing = core.start_playing(&viewer).await.unwrap();
            let entry = Entry::new(1, login, How::Hls, PathBuf::new(), playing);
            sending.push(entry.cut.subscribe());
            playbacks.insert(id.into(), entry);
        }
        assert_eq!(playbacks.end_session(viewer.session), 2);
        // What was being sent for them is told to stop; the other goes on.
        assert!(sending[0].has_changed().is_err() && sending[1].has_changed().is_err());
        assert!(sending[2].has_changed().is_ok());
        assert!(playbacks.get("v-a").is_err() && playbacks.get("v-b").is_err());
        assert!(playbacks.get("v-c").is_ok(), "another sign-in's playback goes on");
    }

    /// Whatever changes the limits ends what the account plays; and what was judged by the old ones, but only entered
    /// after that, doesn't live on.
    #[tokio::test]
    async fn a_play_ends_with_the_limits_it_was_judged_by() {
        let folder = tempfile::tempdir().unwrap();
        let core = wms_core::Core::new(wms_db::Db::open(folder.path()).unwrap()).await.unwrap();
        let here = wms_core::Origin {
            address: std::net::Ipv4Addr::LOCALHOST.into(),
            here: true,
            home: true,
            secure: false,
            proxied: false,
        };
        let password = || "a long enough password".to_owned();
        let made = core.create_first_account("owner", password(), "one".into(), None, here).await.unwrap();
        let owner = core.viewer(&made.token).await.unwrap().unwrap();
        core.finish_first_run("0.10.0").await.unwrap();
        let sam = core.create_account(&owner, "Sam", wms_core::Role::Adult, Some(password()), None).await.unwrap().id;
        let token = core.sign_in("Sam", Some(password()), None, "two".into(), here).await.unwrap().token;
        let playbacks = Arc::new(Playbacks::default());
        playbacks.end_with_limits(&core);
        let enter = async |viewer: &wms_core::Viewer, id: &str| {
            let playing = core.start_playing(viewer).await.unwrap();
            let entry = Entry::new(viewer.account.id, viewer.session, How::Hls, PathBuf::new(), playing);
            playbacks.insert(id.into(), entry);
            playbacks.judged(&core, viewer, id).await
        };
        enter(&owner, "v-owner").await.unwrap();
        let mut limits = wms_core::Limits::default();
        for (n, way) in ["limits", "switch"].into_iter().enumerate() {
            let before = core.viewer(&token).await.unwrap().unwrap();
            let (first, late) = (format!("v-{n}a"), format!("v-{n}b"));
            enter(&before, &first).await.unwrap();
            assert!(playbacks.get(&first).is_ok());
            if way == "limits" {
                limits.off.insert(wms_core::Feature::Games);
                core.set_limits(&owner, sam, limits.clone()).await.unwrap();
            } else {
                core.set_module_switches(&owner, sam, vec![("tv.live".into(), true)]).await.unwrap();
            }
            assert!(playbacks.get(&first).is_err(), "{way}: ended");
            assert!(enter(&before, &late).await.is_err(), "{way}: judged by the old limits");
            assert!(playbacks.get(&late).is_err(), "{way}: it doesn't live on");
        }
        let now = core.viewer(&token).await.unwrap().unwrap();
        enter(&now, "v-now").await.unwrap();
        assert!(playbacks.get("v-owner").is_ok(), "nobody else's ends");
    }

    #[test]
    fn a_playback_address_is_hidden_in_logs() {
        assert_eq!(redact("/api/v2/playbacks/v-0123/segments/4.m4s"), "/api/v2/playbacks/<redacted>/segments/4.m4s");
        assert_eq!(redact("/api/v2/playbacks/v-0123"), "/api/v2/playbacks/<redacted>");
        assert_eq!(redact("/api/v2/items/4/playbacks"), "/api/v2/items/4/playbacks");
        assert_eq!(redact("/api/v2/playbacks/"), "/api/v2/playbacks/");
    }
}
