// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is playing now. Each playback has an address nobody can guess, which stands for the sign-in of whoever started
//! it, so a system player needs no headers. It ends when it is stopped, when it hasn't been used for a long time, and
//! (for a conversion) when the account's screen time runs out.

use std::{
    collections::HashMap,
    future::Future,
    path::{Path, PathBuf},
    pin::Pin,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use wms_api::Problem;
use wms_core::{Playing, QualityMode, QualityProfile, RemoteStreaming, SoundCodec};
use wms_media::{
    Tools,
    hw::{check_expert_args, parse_rate, split_args},
};
use wms_play::{
    disc::{Runner, Running},
    hls::{Config, Quality, Sessions, Spec},
    hw::HardwareSelector,
    plan::{Limits, StreamMode, smallest, split_total_kbps},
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
    /// Converted sound is MP3 where the device plays it.
    pub mp3_sound: bool,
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
            mp3_sound: p.sound_codec == SoundCodec::Mp3,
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
        config.max_transcodes = p.max_transcodes.max(1);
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

/// The numbers of the pieces of a live stream that come after a break.
pub(crate) type Breaks = Arc<std::sync::Mutex<Vec<u32>>>;

/// A live stream that is running: FFmpeg writing a short window of pieces, and what feeds it.
#[derive(Debug)]
pub(crate) struct LiveRun {
    pub dir: PathBuf,
    pub playlist: PathBuf,
    /// How far from the end a player is told to start, seconds.
    pub hold_back_sec: u32,
    /// The first pieces of the runs of FFmpeg that followed another one.
    pub breaks: Breaks,
    /// The tallest picture wanted; changing it starts FFmpeg again where it was.
    pub height: tokio::sync::watch::Sender<Option<u32>>,
    pub task: tokio::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl LiveRun {
    pub(crate) fn breaks(&self) -> Vec<u32> {
        self.breaks.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }

    pub(crate) async fn stop(&self) {
        if let Some(task) = self.task.lock().await.take() {
            // The task owns FFmpeg (killed when dropped) and the read of the source (released when dropped).
            task.abort();
            let _ = task.await;
        }
    }
}

impl Drop for LiveRun {
    fn drop(&mut self) {
        if let Ok(mut task) = self.task.try_lock()
            && let Some(task) = task.take()
        {
            task.abort();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// How a playback reaches the device.
#[derive(Debug)]
pub(crate) enum How {
    /// The file as it is.
    Direct { path: PathBuf, mime: &'static str },
    /// Converted into HLS pieces by a session of the same name.
    Hls,
    /// A disc title converted as it plays.
    Disc(Arc<DiscRun>),
    /// A live stream, as HLS pieces in a window that slides.
    Live(Arc<LiveRun>),
    /// A file being written (`Entry::media`) from a source.
    Write,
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
}

/// Says once that a playback has stopped, however it ended: stopped, its time ran out, let go unused, or its sign-in ended.
pub(crate) struct Announce {
    events: tokio::sync::broadcast::Sender<PlaybackEvent>,
    item: i64,
    user: i64,
    stopped: std::sync::atomic::AtomicBool,
}

impl Announce {
    pub(crate) fn finish(&self) {
        if !self.stopped.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let _ = self.events.send(PlaybackEvent { started: false, item: self.item, user: self.user });
        }
    }
}

/// One playback.
pub(crate) struct Entry {
    /// The title it plays, for the ones that play a title.
    item: Option<i64>,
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
    /// What counts the account's screen time; none for what only writes a file.
    pub playing: Option<Playing>,
    /// Not let go when nobody asks for it: a recording goes on until it is stopped.
    pub keep: bool,
    /// How long it may go unasked for, where that isn't the usual time (a live stream).
    pub idle: Option<Duration>,
    /// What the statistics know of it, for what someone watches.
    pub stream: Option<Arc<Stream>>,
    /// The list that joins the parts of a film, removed with the playback.
    list: Option<PathBuf>,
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
        Entry::build(account, login, how, media, Some(playing))
    }

    fn build(account: i64, login: i64, how: How, media: PathBuf, playing: Option<Playing>) -> Entry {
        Entry {
            item: None,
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
            keep: false,
            idle: None,
            stream: None,
            list: None,
            stopper: None,
            cut: tokio::sync::watch::channel(false).0,
            watch: None,
            used: Arc::new(Mutex::new(Instant::now())),
        }
    }

    /// One that writes a file and plays nothing: no screen time, and it lasts until it is stopped.
    pub(crate) fn writing(account: i64, login: i64, how: How, file: PathBuf) -> Entry {
        let mut entry = Entry::build(account, login, how, file, None);
        entry.keep = true;
        entry
    }

    /// Resolves when the account's time is up; never for what isn't counted.
    pub(crate) async fn ended(&self) {
        match &self.playing {
            Some(p) => p.ended().await,
            None => std::future::pending().await,
        }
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

    /// It ends when nothing has asked for it for this long.
    #[must_use]
    pub(crate) fn idle_after(mut self, idle: Duration) -> Entry {
        self.idle = Some(idle);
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
        if let Some(playing) = self.playing.clone() {
            let stop = stopper.clone();
            self.watch = Some(tokio::spawn(async move {
                playing.ended().await;
                stop().await;
            }));
        }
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

    /// How many titles are being played now: what only writes a file isn't one.
    pub(crate) fn playing(&self) -> usize {
        self.map().values().filter(|e| e.playing.is_some()).count()
    }

    /// Adds one. Ones nobody has used lately go now, so nothing needs a timer.
    pub(crate) fn insert(&self, id: String, mut entry: Entry) {
        if let (Some(item), How::Hls) = (entry.item, &entry.how) {
            self.leave_others(entry.login, item);
        }
        if let Some(item) = entry.item {
            let announce = Arc::new(Announce {
                events: self.events.clone(),
                item,
                user: entry.account,
                stopped: std::sync::atomic::AtomicBool::new(false),
            });
            let _ = self.events.send(PlaybackEvent { started: true, item, user: entry.account });
            // The account's time running out stops it too, though its address stays until it is let go.
            if let (Some(playing), true) = (entry.playing.clone(), tokio::runtime::Handle::try_current().is_ok()) {
                let again = announce.clone();
                entry.time_watch = Some(tokio::spawn(async move {
                    playing.ended().await;
                    again.finish();
                }));
            }
            entry.announce = Some(announce);
        }
        if entry.playing.is_some() {
            let method = match entry.how {
                How::Direct { .. } => watching::DIRECT,
                How::Live(_) => watching::LIVE,
                How::Hls | How::Disc(_) | How::Write => watching::TRANSCODE,
            };
            let stream = self.watching.start(entry.account, entry.item, method, &entry.media, entry.used.clone());
            entry.stream = Some(stream);
        }
        let mut map = self.map();
        map.retain(|_, e| e.keep || used(e).elapsed() < e.idle.unwrap_or(self.idle));
        map.insert(id, Arc::new(entry));
    }

    /// The playback at exactly this address, counted as used. Nothing else is looked at: not a start of an address, not a
    /// neighbour of it.
    pub(crate) fn get(&self, id: &str) -> Result<Arc<Entry>, Problem> {
        let mut map = self.map();
        let entry = map.get(id).cloned().ok_or_else(Problem::not_found)?;
        if !entry.keep && used(&entry).elapsed() >= entry.idle.unwrap_or(self.idle) {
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
        let idle = entry.idle.unwrap_or(self.idle);
        let left = if entry.keep { idle } else { idle.saturating_sub(used(entry).elapsed()) };
        if left.is_zero() {
            let gone = map.remove(id);
            // Dropped outside the lock: that is what stops it.
            drop(map);
            drop(gone);
            return None;
        }
        Some(left)
    }

    /// Ends every playback that a sign-in (session) started, and what converts them.
    // TODO: call this from the `core.subscribe()` match arm for `Change::SessionEnded { session }` when core adds it. Until
    // then `App::playback` asks core whether the sign-in is still good each time an address is used.
    #[allow(dead_code)]
    pub(crate) fn end_session(&self, session: i64) -> usize {
        let mut map = self.map();
        let before = map.len();
        map.retain(|_, e| e.login != session);
        before - map.len()
    }

    /// What the statistics know of a playback, without counting this as using it.
    pub(crate) fn stream(&self, id: &str) -> Option<Arc<Stream>> {
        self.map().get(id).and_then(|e| e.stream.clone())
    }

    /// Whether a running session is writing this file.
    pub(crate) fn writing(&self, path: &Path) -> bool {
        self.map().values().any(|e| matches!(e.how, How::Write) && e.media == path)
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
            mp3_sound: false,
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

    /// A live stream goes when nothing has asked for it for its own short time, though the others wait longer (LIB2-085).
    #[tokio::test]
    async fn a_live_stream_ends_after_its_own_idle_time() {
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
        let viewer = core.viewer(&made.unwrap().token).await.unwrap().unwrap();
        let playbacks = Playbacks::default();
        for (id, idle) in [("v-live", Some(Duration::from_millis(50))), ("v-film", None)] {
            let playing = core.start_playing(&viewer).await.unwrap();
            let entry = Entry::new(1, viewer.session, How::Hls, PathBuf::new(), playing);
            playbacks.insert(id.into(), if let Some(idle) = idle { entry.idle_after(idle) } else { entry });
        }
        assert!(playbacks.get("v-live").is_ok());
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert!(playbacks.get("v-live").is_err(), "the live stream went");
        assert!(playbacks.get("v-film").is_ok(), "the film waits its usual time");
    }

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

    #[test]
    fn a_playback_address_is_hidden_in_logs() {
        assert_eq!(redact("/api/v2/playbacks/v-0123/segments/4.m4s"), "/api/v2/playbacks/<redacted>/segments/4.m4s");
        assert_eq!(redact("/api/v2/playbacks/v-0123"), "/api/v2/playbacks/<redacted>");
        assert_eq!(redact("/api/v2/items/4/playbacks"), "/api/v2/items/4/playbacks");
        assert_eq!(redact("/api/v2/playbacks/"), "/api/v2/playbacks/");
    }
}
