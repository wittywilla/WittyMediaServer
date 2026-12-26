// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The live streams that run, and how one is run: piece after piece, by the clock.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use jiff::{SignedDuration, Timestamp};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::{Notify, mpsc, watch},
};
use wms_media::hw::encoder_cap;
use wms_media::{Child, MediaInfo, Tools};
use wms_play::hls::{
    ChoiceRequest, EncoderSelector, HwChoice, HwSource, Level, Load, Quality, Work as Making, step_down,
};

use crate::{
    command::{Facts, Run, Shape, Shrink, Work, command_line, sound_dir},
    feed::Feed,
    rolling::{Rolling, run_dir, written},
    source::{End, Origin, Piece, Squeeze, What, gated},
    tracks::{self, Tracks, cues},
};

/// How often a run's new segments are looked for.
const LOOK: Duration = Duration::from_millis(400);
/// The same until its first one is there, which someone is waiting for.
const FIRST_LOOK: Duration = Duration::from_millis(80);
/// How many seconds a player is given to begin with, so that it doesn't stop again at once, and how long it waits for
/// them once there is something.
const BEGIN_WITH: f64 = 2.0;
const BEGIN_WAIT: Duration = Duration::from_millis(600);
/// How long what a probe found of a source is remembered: someone who goes through the channels comes back to one.
const REMEMBER: Duration = Duration::from_secs(600);
/// The most sources remembered.
const REMEMBERED: usize = 200;
/// How far behind the clock a playout may fall before it skips ahead to where it should be, seconds.
const LATE: f64 = 10.0;
/// How far ahead of the clock a playout is made: what a player holds back from the end of the playlist.
const AHEAD: f64 = 12.0;
/// The same for a copied picture, whose segments are as long as its keyframes are apart. It costs next to nothing.
const AHEAD_COPIED: f64 = 24.0;
/// How long the look-up of a playout's next piece may take: less than [`AHEAD`], so players see nothing of it.
const LOOKUP: Duration = Duration::from_secs(8);
/// How long a playout stays dark before a piece that couldn't be looked up is asked for again, seconds.
const ASK_AGAIN: f64 = 20.0;
/// The least worth a run of its own, seconds.
const SHORT: f64 = 0.5;
/// The shortest credits worth squeezing, seconds: in less, the picture has hardly come to rest.
const LEAST_SQUEEZED: f64 = 5.0;
/// How often a source that drops is opened again before it is given up, unless it played in between.
pub(crate) const TRIES: u32 = 5;
/// How long a source that dropped may be away before players get a dark frame in its place.
const AWAY: Duration = Duration::from_millis(1500);
/// The longest such a dark frame is, seconds: longer than any source is waited for.
const MOST_AWAY: f64 = 600.0;
/// How much of it is made at once, seconds: a segment and a little. More would stand between a player and the source
/// once that is back.
const AHEAD_AWAY: f64 = 2.5;
/// How often a source that is still opening is checked for anyone waiting for it.
const NOBODY_LOOK: Duration = Duration::from_secs(5);
/// How long a run may go without making anything.
const STUCK: Duration = Duration::from_secs(40);
/// How long a player's first request waits for the first segment.
const FIRST_SEGMENT: Duration = Duration::from_secs(25);
/// Bytes of a transport stream waiting for FFmpeg, in pieces of what one read gives.
const WAITING: usize = 64;

/// A place held for a conversion, let go when dropped.
pub type Slot = Box<dyn std::any::Any + Send + Sync>;

/// Gives places for conversions, shared with whatever else converts on this computer, by what each is of.
pub type Room = Arc<dyn Fn(Load) -> Option<Slot> + Send + Sync>;

/// What live streams are made with.
#[derive(Clone)]
pub struct Config {
    /// FFmpeg and ffprobe.
    pub tools: Tools,
    /// The transcode folder.
    pub root: PathBuf,
    /// Chooses the encoder at every start.
    pub selector: Arc<dyn EncoderSelector>,
    /// Whether this is a small computer.
    pub small: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The most streams at once.
    pub most: usize,
    /// A place for one conversion on this computer, or None when it has none left.
    pub room: Room,
    /// How long a stream goes on with nobody asking for it.
    pub idle: Duration,
}

/// The live streams. Clones are the same ones.
#[derive(Clone)]
pub struct Engine(Arc<Inner>);

struct Inner {
    cfg: Config,
    all: Mutex<HashMap<String, Arc<Live>>>,
    known: Known,
}

/// What probes found of sources lately, by how they are opened.
#[derive(Clone, Default)]
struct Known(Arc<Mutex<Found>>);

/// When each source was probed, and what was found.
type Found = HashMap<Vec<std::ffi::OsString>, (Instant, (Facts, Tracks))>;

impl Known {
    fn get(&self, of: &[std::ffi::OsString]) -> Option<(Facts, Tracks)> {
        lock(&self.0).get(of).filter(|(at, _)| at.elapsed() < REMEMBER).map(|(_, found)| found.clone())
    }

    fn keep(&self, of: Vec<std::ffi::OsString>, found: (Facts, Tracks)) {
        let mut all = lock(&self.0);
        all.retain(|_, (at, _)| at.elapsed() < REMEMBER);
        if all.len() >= REMEMBERED {
            all.clear();
        }
        all.insert(of, (Instant::now(), found));
    }

    fn forget(&self, of: &[std::ffi::OsString]) {
        lock(&self.0).remove(of);
    }
}

/// What to change of a running stream.
pub type Limits = Shape;

/// A stream to start.
pub struct Start {
    /// Its id, which names its folder: `clip-` and letters and digits.
    pub id: String,
    /// Where it comes from.
    pub origin: Origin,
    /// How many seconds can be gone back.
    pub window: f64,
    /// How the picture comes out.
    pub shape: Shape,
    /// Take as little of the computer as can be.
    pub low_power: bool,
    /// The place taken for it when it was asked for, when it was certain to be converted.
    pub place: Option<Slot>,
    /// Hears why it ended, once.
    pub on_end: Box<dyn FnOnce(End) + Send>,
}

/// Why a file of a stream can't be given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotYet {
    /// Nothing is made yet: ask again.
    #[error("the stream is starting")]
    Starting,
    /// It ended with nothing to show.
    #[error("the stream has ended")]
    Over,
}

/// What a stream offers to choose from, and the playlists of the sound tracks.
struct Offer {
    tracks: Tracks,
    sound: Vec<Rolling>,
}

/// The subtitles of a stream: the languages there have been, and those of each run's own files.
#[derive(Default)]
struct Words {
    named: Vec<String>,
    runs: std::collections::BTreeMap<u32, Vec<String>>,
}

/// The most runs whose subtitles are remembered: far more than a playlist holds.
const RUNS_KEPT: usize = 64;

/// A live stream.
pub struct Live {
    words: Mutex<Words>,
    rolling: Mutex<Rolling>,
    /// Decided by the first source that plays; taken after `rolling`, never before it.
    offer: Mutex<Option<Offer>>,
    dir: PathBuf,
    window: f64,
    /// The playlist changed.
    news: Notify,
    seen: Mutex<Instant>,
    /// What its latest run converts with.
    making: Mutex<Making>,
    shape: watch::Sender<Shape>,
    stop: watch::Sender<bool>,
    end: watch::Sender<Option<End>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Live {
    fn see(&self) {
        *lock(&self.seen) = Instant::now();
    }

    /// The playlist, once there is something in it.
    ///
    /// # Errors
    /// [`NotYet`] when nothing was made in time, or ever will be.
    pub async fn playlist(&self) -> Result<String, NotYet> {
        self.once(|r| (!r.is_empty()).then(|| r.text())).await
    }

    /// The playlist that names the picture's and every sound track and subtitle there is to choose from.
    ///
    /// `wanted` is a language to offer whether or not anything has had it yet: the viewer's own.
    ///
    /// # Errors
    /// As [`Live::playlist`].
    pub async fn master(&self, wanted: Option<&str>) -> Result<String, NotYet> {
        self.once(|r| {
            (!r.is_empty()).then(|| {
                let mut named = lock(&self.words).named.clone();
                if let Some(wanted) = wanted {
                    tracks::name_language(&mut named, wanted);
                }
                lock(&self.offer).as_ref().map(|o| o.tracks.clone()).unwrap_or_default().master(&named)
            })
        })
        .await
    }

    /// The playlist of a sound track (`a0.m3u8`) or a subtitle (`s0.m3u8`), or a subtitle's words for one segment
    /// (`s-eng-r1-2.vtt`). `subtitles.json` names the languages of what is being made now, none when it has no
    /// subtitles. None when the name is none of these.
    ///
    /// # Errors
    /// As [`Live::playlist`].
    pub async fn track(&self, name: &str) -> Option<Result<String, NotYet>> {
        let number = |s: &str| s.bytes().all(|b| b.is_ascii_digit()).then(|| s.parse::<usize>().ok())?;
        if let Some(n) = name.strip_prefix('a').and_then(|s| s.strip_suffix(".m3u8")).and_then(number) {
            lock(&self.offer).as_ref()?.sound.get(n)?;
            let list = self.once(|_| {
                let offer = lock(&self.offer);
                offer.as_ref()?.sound.get(n).filter(|r| !r.is_empty()).map(Rolling::text)
            });
            return Some(list.await);
        }
        if name == "subtitles.json" {
            self.see();
            let words = lock(&self.words);
            let now = words.runs.values().next_back().cloned().unwrap_or_default();
            return Some(Ok(serde_json::json!({ "now": now }).to_string()));
        }
        let rest = name.strip_prefix("s-")?;
        let plain = |l: &str| !l.is_empty() && l.len() <= 20 && l.bytes().all(|b| b.is_ascii_alphabetic());
        if let Some(language) = rest.strip_suffix(".m3u8").filter(|l| plain(l)) {
            let prefix = format!("s-{language}-");
            return Some(self.once(|r| (!r.is_empty()).then(|| r.words(&prefix))).await);
        }
        let (language, segment) = rest.split_once("-r")?;
        if !plain(language) {
            return None;
        }
        self.see();
        let (run, from, to) = lock(&self.rolling).span(segment)?;
        let file = lock(&self.words).runs.get(&run).and_then(|have| tracks::words_of(have, language));
        let file = file.map(|n| run_dir(&self.dir, run).join(format!("s{n}.vtt")));
        // No file, no cues: the programme has no words in this language.
        Some(Ok(cues(file.as_deref().unwrap_or(Path::new("")), from, to)))
    }

    /// What `read` makes of the picture's playlist, once it makes something.
    async fn once(&self, read: impl Fn(&Rolling) -> Option<String>) -> Result<String, NotYet> {
        self.see();
        let wait = async {
            let mut began = None;
            loop {
                let news = self.news.notified();
                let over = self.end.borrow().is_some();
                {
                    let r = lock(&self.rolling);
                    if let Some(made) = read(&r) {
                        let left = BEGIN_WAIT.saturating_sub(began.get_or_insert_with(Instant::now).elapsed());
                        if over || r.length() >= BEGIN_WITH || left.is_zero() {
                            return Ok(made);
                        }
                    }
                }
                if over {
                    return Err(NotYet::Over);
                }
                if began.is_some() {
                    let _ = tokio::time::timeout(BEGIN_WAIT, news).await;
                } else {
                    news.await;
                }
            }
        };
        tokio::time::timeout(FIRST_SEGMENT, wait).await.unwrap_or(Err(NotYet::Starting))
    }

    /// Whether there is more than one sound track to choose from, once the first source has been looked at.
    pub fn sound_apart(&self) -> bool {
        lock(&self.offer).as_ref().is_some_and(|o| !o.sound.is_empty())
    }

    /// A file the playlist names.
    pub fn file(&self, name: &str) -> Option<PathBuf> {
        self.see();
        let picture = lock(&self.rolling).file(name);
        picture.or_else(|| lock(&self.offer).as_ref()?.sound.iter().find_map(|r| r.file(name)))
    }

    /// What converts it now, or did last: the encoder, or `copy`. Asking doesn't count as watching.
    pub fn making(&self) -> Making {
        lock(&self.making).clone()
    }

    /// Why it ended, once it has.
    pub fn ended(&self) -> Option<End> {
        *self.end.borrow()
    }
}

impl Engine {
    /// An engine with no streams.
    pub fn new(cfg: Config) -> Engine {
        Engine(Arc::new(Inner { cfg, all: Mutex::default(), known: Known::default() }))
    }

    /// The stream `id`, while it can be played.
    pub fn get(&self, id: &str) -> Option<Arc<Live>> {
        lock(&self.0.all).get(id).cloned()
    }

    /// Starts a stream. False when as many run as may.
    pub fn start(&self, s: Start) -> bool {
        let dir = self.0.cfg.root.join(format!("{}-r1", s.id));
        let live = Arc::new(Live {
            rolling: Mutex::new(Rolling::new(dir.clone(), s.window, 2)),
            offer: Mutex::default(),
            words: Mutex::default(),
            dir: dir.clone(),
            window: s.window,
            news: Notify::new(),
            seen: Mutex::new(Instant::now()),
            making: Mutex::default(),
            shape: watch::Sender::new(s.shape),
            stop: watch::Sender::new(false),
            end: watch::Sender::new(None),
        });
        {
            let mut all = lock(&self.0.all);
            if all.values().filter(|l| l.ended().is_none()).count() >= self.0.cfg.most {
                return false;
            }
            all.insert(s.id.clone(), live.clone());
        }
        let inner = self.0.clone();
        tokio::spawn(async move {
            let mut maker = Maker {
                cfg: inner.cfg.clone(),
                known: inner.known.clone(),
                live: live.clone(),
                dir: dir.clone(),
                low_power: s.low_power,
                shape: live.shape.subscribe(),
                stop: live.stop.subscribe(),
                began: Instant::now(),
                clock: Timestamp::now(),
                run: 0,
                at: 0.0,
                made: 0.0,
                level: Level::Gpu,
                radio: false,
                slot: s.place,
                switched: None,
                shown: false,
            };
            let why = maker.play(s.origin).await;
            maker.slot = None;
            tracing::info!(session = s.id, why = why.word(), "a live stream ended");
            lock(&live.rolling).over();
            live.end.send_replace(Some(why));
            live.news.notify_waiters();
            (s.on_end)(why);
            // One that came to its own end can be watched to that end.
            if why == End::Done {
                maker.linger().await;
            }
            lock(&inner.all).remove(&s.id);
            let _ = tokio::fs::remove_dir_all(&dir).await;
        });
        true
    }

    /// Ends a stream, and waits until FFmpeg has let go of it.
    pub async fn stop(&self, id: &str) {
        let Some(live) = self.get(id) else { return };
        live.stop.send_replace(true);
        let mut end = live.end.subscribe();
        let _ = tokio::time::timeout(Duration::from_secs(10), end.wait_for(Option::is_some)).await;
        lock(&self.0.all).remove(id);
    }

    /// The computer is to be taken for another size from now on: every picture being converted is started again the
    /// new way. A copied one costs nothing either way.
    pub fn retune(&self) {
        for live in lock(&self.0.all).values().filter(|l| l.ended().is_none()) {
            if live.making().encoder != "copy" {
                live.shape.send_modify(|_| {});
            }
        }
    }

    /// Changes how much of a running stream's picture there is, from the next segment on; whether it must be converted,
    /// and whether there is one, stay as it was started. False when there is no such stream.
    pub fn change(&self, id: &str, limits: Limits) -> bool {
        let Some(live) = self.get(id).filter(|l| l.ended().is_none()) else { return false };
        live.shape.send_if_modified(|s| {
            let next = Shape { convert: s.convert, sound: s.sound, ..limits };
            // Sound alone has no picture to change.
            std::mem::replace(s, next) != next && !s.sound
        });
        true
    }
}

/// How a run ended.
enum Ran {
    /// Its input came to its end.
    Finished,
    /// The limits changed.
    Changed,
    /// The source dropped.
    Dropped,
    /// FFmpeg failed, and what it said.
    Failed(String),
}

/// What makes a stream.
struct Maker {
    cfg: Config,
    known: Known,
    live: Arc<Live>,
    dir: PathBuf,
    low_power: bool,
    shape: watch::Receiver<Shape>,
    stop: watch::Receiver<bool>,
    /// The clock the stream runs by: this moment is its second 0.
    began: Instant,
    clock: Timestamp,
    run: u32,
    /// Where on that clock the next run starts.
    at: f64,
    /// Seconds made in all: the segments' own time stamps go on from one run to the next.
    made: f64,
    /// How much of the graphics chip is still trusted with this stream.
    level: Level,
    /// What a tuner sends now has no picture.
    radio: bool,
    /// Told by an HLS playlist's gate when the picture's codec changes.
    switched: Option<Arc<Notify>>,
    /// Its place among this computer's conversions, while its picture is converted.
    slot: Option<Slot>,
    /// There was something to show already.
    shown: bool,
}

impl Maker {
    async fn play(&mut self, origin: Origin) -> End {
        if let Err(error) = tokio::fs::create_dir_all(&self.dir).await {
            tracing::warn!(%error, "the transcode folder can't be written");
            return End::Disk;
        }
        let r = match origin {
            Origin::Playout(p) => self.playout(p).await,
            Origin::Transport(o) => self.transport(Feed::new(o)).await,
            Origin::Playlist { url, home, dash } => self.playlist(url.as_str(), home, dash).await,
        };
        match r {
            Ok(()) => End::Done,
            Err(why) => why,
        }
    }

    /// Waits until a finished stream has been left.
    async fn linger(&mut self) {
        while !*self.stop.borrow() && lock(&self.live.seen).elapsed() < self.cfg.idle {
            let _ = tokio::time::timeout(Duration::from_secs(5), self.stop.changed()).await;
        }
    }

    fn elapsed(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }

    // --------------------------------------------------------------------------------------------------- playouts

    async fn playout(&mut self, pieces: Arc<dyn crate::Pieces>) -> Result<(), End> {
        let mut due = 0.0;
        let mut n = 0;
        loop {
            if let Some(found) = self.look_up(&pieces, n).await? {
                let Some(piece) = found else { break };
                let until = due + piece.length.max(0.0);
                self.one(&piece, due, until).await?;
                due = until;
                n += 1;
            } else {
                // The channel doesn't wait for it: dark for a while, then it is asked for again while its place lasts.
                let Some(length) = pieces.length(n) else { break };
                let until = due + length.max(0.0);
                tracing::warn!(entry = n, "looking up a piece of a channel takes too long; it stays dark");
                let dark = Piece { what: What::Nothing, length, squeeze: None };
                self.one(&dark, due, until.min(self.at.max(self.elapsed()) + ASK_AGAIN)).await?;
                if until - self.at < SHORT {
                    due = until;
                    n += 1;
                }
            }
        }
        Ok(())
    }

    /// Looks up piece `n`, apart, so that a look-up that hangs, even one that holds its thread, can't hold the channel.
    /// None when it didn't answer in time, or broke.
    async fn look_up(&mut self, pieces: &Arc<dyn crate::Pieces>, n: usize) -> Result<Option<Option<Piece>>, End> {
        let pieces = pieces.clone();
        let mut looking = Opening(tokio::spawn(async move { pieces.piece(n).await }));
        let mut stop = self.stop.clone();
        tokio::select! {
            biased;
            () = told(&mut stop) => Err(End::Stopped),
            found = tokio::time::timeout(LOOKUP, &mut looking.0) => Ok(found.ok().and_then(Result::ok)),
        }
    }

    /// Plays a piece that is on from `due` to `until`.
    async fn one(&mut self, piece: &Piece, due: f64, until: f64) -> Result<(), End> {
        let mut what = piece.what.clone();
        let mut squeeze = piece.squeeze.as_ref();
        let mut facts = None;
        let mut tracks = Tracks::default();
        let mut failures = 0;
        loop {
            let now = self.elapsed();
            if now - self.at > LATE {
                self.at = now; // it fell behind: go on where the schedule is
            }
            if until - self.at < SHORT {
                return Ok(());
            }
            let into = (self.at - due).max(0.0);
            // A run ends where what is said of the next begins or ends.
            let (saying, ends) = part(squeeze, into, until - due);
            let ends = due + ends;
            let left = ends - self.at;
            let work = match &what {
                What::File { input, start, deinterlace, aspect, over } => {
                    let facts = match facts {
                        Some(f) => f,
                        None => {
                            let args = input.args();
                            let (f, t) = match self.known.get(&args) {
                                Some(known) => known,
                                None => match self.cfg.tools.probe_input(&args).await {
                                    Ok(info) => {
                                        let found = (Facts::from(&info), Tracks::of(&info));
                                        self.known.keep(args, found.clone());
                                        found
                                    }
                                    Err(_) => Default::default(),
                                },
                            };
                            tracks = t;
                            *facts.insert(f)
                        }
                    };
                    let squeeze =
                        saying.map(|s| Shrink { card: &s.card, since: (into - s.from).max(0.0), strip: s.strip });
                    Work::File {
                        input,
                        start: start + into,
                        facts,
                        deinterlace: *deinterlace,
                        aspect: *aspect,
                        squeeze,
                        over,
                        into,
                    }
                }
                What::Still(p) => Work::Still(p),
                What::Nothing => Work::Nothing,
            };
            let before = self.at;
            // A second sound drawn into it leaves nothing to choose, and a dark frame has nothing of its own.
            let have = match &work {
                Work::File { over, .. } if over.second.sound.is_none() => Some(&tracks),
                _ => None,
            };
            let ran = self.run(work, have, Some(left), None, None, None).await?;
            let gap = until - self.at;
            match ran {
                Ran::Changed => {}
                // A file that ended early, or was copied and can't hold its last picture: dark until the next is due.
                Ran::Finished | Ran::Dropped => {
                    // It got where this part ends: the piece goes on.
                    if ends < until && ends - self.at < 1.0 {
                        continue;
                    }
                    if matches!(what, What::Nothing) && self.at - before < SHORT {
                        return Ok(());
                    }
                    if gap >= 1.0 {
                        what = What::Nothing;
                    } else {
                        return Ok(());
                    }
                }
                Ran::Failed(said) => {
                    failures += 1;
                    // Another go, on the processor when it was the chip; then dark, so the schedule holds.
                    if failures > 1 && squeeze.take().is_some() {
                        // The credits themselves come before what is said beside them.
                        tracing::warn!(said, "end credits can't be squeezed; they run as they are");
                        failures = 0;
                        continue;
                    }
                    if failures > 2 || (failures > 1 && matches!(what, What::Nothing)) {
                        if matches!(what, What::Nothing) {
                            tracing::warn!(said, "a dark frame can't be made");
                            return Err(End::Refused);
                        }
                        tracing::warn!(said, "a piece of a channel can't be played; it stays dark");
                        what = What::Nothing;
                        failures = 0;
                    }
                }
            }
        }
    }

    // ----------------------------------------------------------------------------------------------- live sources

    async fn transport(&mut self, mut feed: Feed) -> Result<(), End> {
        let mut tries = 0;
        // How long to leave a source that was lost before it is opened again.
        let mut lost = None;
        loop {
            let opening = async move {
                tokio::time::sleep(lost.unwrap_or_default()).await;
                let head = feed.head().await;
                (feed, head)
            };
            let (back, head) = self.opened(lost.is_some(), opening).await?;
            feed = back;
            lost = None;
            let head = match head {
                Ok(h) => h,
                Err(End::Unreachable) => {
                    lost = Some(self.again(&mut tries, End::Unreachable)?);
                    continue;
                }
                Err(why) => return Err(why),
            };
            self.at = self.at.max(self.elapsed());
            let before = self.at;
            self.radio = head.radio;
            let chosen = lock(&self.live.offer).as_ref().is_some_and(|o| o.tracks.audio.is_empty())
                && lock(&self.live.words).named.is_empty();
            let info = if head.hevc || !chosen { self.look_at(&head.bytes).await } else { None };
            let facts = match &info {
                Some(i) if head.hevc => Facts::of_head(i),
                _ => Facts::default(),
            };
            let have = info.as_ref().map(Tracks::of);
            let work = Work::Transport { picture: head.picture, facts };
            match self.run(work, have.as_ref(), None, Some((&mut feed, head.bytes)), None, None).await? {
                Ran::Changed => {}
                Ran::Finished | Ran::Dropped => {
                    if self.at - before > 20.0 {
                        tries = 0;
                    }
                    lost = Some(self.again(&mut tries, End::Unreachable)?);
                }
                Ran::Failed(said) => {
                    tracing::info!(said, "a live conversion failed");
                    lost = Some(self.again(&mut tries, End::Refused)?);
                }
            }
        }
    }

    /// Probes the start of a transport stream. One that can't be read is taken for an ordinary picture.
    async fn look_at(&self, head: &[u8]) -> Option<MediaInfo> {
        let p = self.dir.join("head.ts");
        tokio::fs::write(&p, head).await.ok()?;
        let info = self.cfg.tools.probe(&p).await;
        let _ = tokio::fs::remove_file(&p).await;
        info.ok()
    }

    async fn playlist(&mut self, address: &str, home: bool, dash: bool) -> Result<(), End> {
        let (_gate, input, refused, switched) = gated(address, home, dash).await?;
        self.switched = Some(switched);
        // The gate has another address each time.
        let source = vec![std::ffi::OsString::from(address)];
        let mut tries = 0;
        let mut lost = None;
        loop {
            let mut said_no = refused.subscribe();
            let options: Vec<std::ffi::OsString> = input.iter().map(Into::into).collect();
            let (tools, known) = (self.cfg.tools.clone(), self.known.get(&source));
            let opening = async move {
                tokio::time::sleep(lost.unwrap_or_default()).await;
                if let Some(found) = known {
                    return Ok(found);
                }
                tokio::select! {
                    biased;
                    why = no(&mut said_no) => Err(why),
                    p = tokio::time::timeout(FIRST_SEGMENT, tools.probe_input(&options)) => {
                        p.ok().and_then(Result::ok).map(|i| (Facts::from(&i), Tracks::of(&i))).ok_or(End::Unreachable)
                    }
                }
            };
            let found = self.opened(lost.is_some(), opening).await?;
            lost = None;
            let (facts, have) = match found {
                Ok(f) => f,
                Err(End::Unreachable) => {
                    lost = Some(self.again(&mut tries, End::Unreachable)?);
                    continue;
                }
                Err(why) => return Err(why),
            };
            self.at = self.at.max(self.elapsed());
            let before = self.at;
            let work = Work::Playlist { input: &input, facts };
            self.radio = work.sound_alone(Shape::default());
            self.known.keep(source.clone(), (facts, have.clone()));
            let ran = self.run(work, Some(&have), None, None, Some(&refused), None).await;
            // Something may be different about it now, unless it was simply left: the next time it is looked at anew.
            if self.at <= before || !matches!(ran, Err(End::Stopped)) {
                self.known.forget(&source);
            }
            match ran? {
                Ran::Changed => {}
                Ran::Finished | Ran::Dropped | Ran::Failed(_) => {
                    if self.at - before > 20.0 {
                        tries = 0;
                    }
                    lost = Some(self.again(&mut tries, End::Unreachable)?);
                }
            }
        }
    }

    /// How long to wait before a source is opened again; gives up in the end.
    fn again(&self, tries: &mut u32, or: End) -> Result<Duration, End> {
        *tries += 1;
        if *tries >= TRIES {
            return Err(or);
        }
        self.left().map(|()| pause(*tries))
    }

    /// Waits for a source to open. When one was `lost` while the stream played and isn't back at once, players get a
    /// dark frame meanwhile: one that is given nothing new stops.
    async fn opened<T: Send + 'static>(
        &mut self,
        lost: bool,
        opening: impl Future<Output = T> + Send + 'static,
    ) -> Result<T, End> {
        let mut opening = Opening(tokio::spawn(opening));
        let mut cover = lost && self.made > 0.0;
        loop {
            let mut stop = self.stop.clone();
            tokio::select! {
                biased;
                () = told(&mut stop) => return Err(End::Stopped),
                got = &mut opening.0 => return got.map_err(|_| End::Unreachable),
                () = tokio::time::sleep(AWAY), if cover => {}
                () = tokio::time::sleep(NOBODY_LOOK), if !cover => {
                    self.left()?;
                    continue;
                }
            }
            self.at = self.at.max(self.elapsed());
            let back = || opening.0.is_finished();
            let ran = self.run(Work::Nothing, None, Some(MOST_AWAY), None, None, Some(&back)).await?;
            cover = !matches!(ran, Ran::Failed(_));
        }
    }

    /// Ends a stream nobody has asked for in a while.
    fn left(&self) -> Result<(), End> {
        if lock(&self.live.seen).elapsed() > self.cfg.idle { Err(End::Stopped) } else { Ok(()) }
    }

    // ------------------------------------------------------------------------------------------------------- a run

    fn encoder(&self, small: bool) -> HwChoice {
        let quality = Quality::default();
        let preset = match (self.low_power, small) {
            (true, _) | (_, true) => Some("ultrafast"),
            _ => None,
        };
        // Decoded on the processor: a live source changes size and streams in ways the chips' decoders stop at.
        let source = HwSource { cpu_only: true, target_codec: "h264".into(), ..HwSource::default() };
        self.cfg.selector.choose(&ChoiceRequest { level: self.level, preset, quality: &quality, source })
    }

    /// Runs FFmpeg once, and takes its segments as they come. With `enough`, it is a stand-in until that says so.
    async fn run(
        &mut self,
        work: Work<'_>,
        // The tracks its source has, when it is one that can offer them.
        have: Option<&Tracks>,
        length: Option<f64>,
        mut feed: Option<(&mut Feed, Vec<u8>)>,
        refused: Option<&watch::Sender<Option<End>>>,
        enough: Option<&(dyn Fn() -> bool + Send + Sync)>,
    ) -> Result<Ran, End> {
        let mut shape = *self.shape.borrow_and_update();
        shape.sound |= self.radio;
        let small = (self.cfg.small)();
        // Sound costs next to nothing either.
        let copies = work.sound_alone(shape) || work.copies(shape);
        let paced = length.is_some();
        let hw = self.encoder(small);
        // A dark frame or a picture costs next to nothing, and keeps whatever place the stream has.
        if !matches!(work, Work::Still(_) | Work::Nothing) {
            if copies {
                // A channel keeps its place: the next piece may have to be converted, and by then it may be taken.
                if !paced {
                    self.slot = None;
                }
            } else if self.slot.is_none() {
                let (lines, tone_map) = work.size();
                let chip = hw.work(false).gpu_encode.then(|| encoder_cap(&hw.encoder.codec).unwrap_or(usize::MAX));
                match (self.cfg.room)(Load { lines, tone_map, light: false, chip }) {
                    Some(place) => self.slot = Some(place),
                    // A channel that is on already goes dark for this piece and goes on; it doesn't end.
                    None if paced && self.made > 0.0 => return Ok(Ran::Failed("no room to convert it".into())),
                    None => return Err(End::Refused),
                }
            }
        }
        let run = self.run;
        self.run += 1;
        let dir = run_dir(&self.dir, run);
        tokio::fs::create_dir_all(&dir).await.map_err(|_| End::Disk)?;
        // Short ones are ready sooner, which a small computer needs.
        let segment = if paced && !small && enough.is_none() { 4.0 } else { 2.0 };
        let picks = {
            let mut offer = lock(&self.live.offer);
            if offer.is_none()
                && !work.sound_alone(shape)
                && let Some(have) = have
            {
                let tracks = have.clone().offered();
                let sound = (0..tracks.audio.len())
                    .map(|n| {
                        let base = self.live.dir.join(format!("a{n}"));
                        Rolling::named(base, format!("a{n}-"), self.live.window, 2)
                    })
                    .collect();
                *offer = Some(Offer { tracks, sound });
            }
            if !copies {
                lock(&self.live.rolling).expect(segment);
                offer.iter_mut().flat_map(|o| &mut o.sound).for_each(|r| r.expect(segment));
            }
            let none = Tracks::default();
            offer.as_ref().map(|o| o.tracks.picks(have.unwrap_or(&none)))
        };
        // The words of this run: those inside its source, then those beside it.
        let mut languages: Vec<String> = have.map_or_else(Vec::new, |h| h.languages().map(str::to_owned).collect());
        if let Work::File { over, start, .. } = &work {
            for beside in &over.beside {
                let path = dir.join(format!("s{}.vtt", languages.len()));
                let words = tracks::moved(&beside.vtt, *start, self.made, length);
                tokio::fs::write(path, words).await.map_err(|_| End::Disk)?;
                languages.push(beside.language.clone());
            }
        }
        {
            let mut words = lock(&self.live.words);
            for l in &languages {
                tracks::name_language(&mut words.named, l);
            }
            words.runs.insert(run, languages);
            while words.runs.len() > RUNS_KEPT {
                words.runs.pop_first();
            }
        }
        let sounds = picks.as_ref().map_or(0, |p| p.audio.len());
        for n in 0..sounds {
            tokio::fs::create_dir_all(sound_dir(&dir, n)).await.map_err(|_| End::Disk)?;
        }
        let args = command_line(&Run {
            extra: picks.as_ref(),
            work,
            length,
            offset: self.made,
            burst: match (enough, paced) {
                (Some(_), _) => AHEAD_AWAY,
                (None, true) => burst(copies, self.at - self.elapsed()),
                (None, false) => AHEAD,
            },
            dir: &dir,
            hw: &hw,
            shape,
            segment,
            small,
        });
        tracing::debug!(args = ?wms_media::redact_args(&args), "a live run starts");
        let ffmpeg = &self.cfg.tools.ffmpeg;
        let spawned = if feed.is_some() {
            Child::spawn_with_stdin(ffmpeg, &args, false, Stdio::piped(), Stdio::null(), Stdio::piped())
        } else {
            Child::spawn(ffmpeg, &args, false, Stdio::null(), Stdio::piped())
        };
        let mut child = spawned.map_err(|error| {
            tracing::warn!(%error, "FFmpeg couldn't be started");
            End::Refused
        })?;
        let _making = Converting::new(&self.live, Making { running: true, ..hw.work(copies) });
        let _used = (!copies).then(|| Used::new(&self.cfg.selector, &hw.encoder.codec));
        let said = listen(&mut child);
        let mut pipe = feed.as_ref().and_then(|_| feeder(&mut child));
        let mut waiting = feed.as_mut().map(|(_, head)| std::mem::take(head));
        let mut taken = None;
        // For each sound track: its last segment taken, and how long its segments of this run are so far.
        let mut heard = vec![(None, 0.0); sounds];
        let started = self.at;
        let mut fresh = Instant::now();
        let mut look = tokio::time::interval(FIRST_LOOK);
        look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut dropped = false;
        let mut stop = self.stop.clone();
        let mut shapes = self.shape.clone();
        let switched = self.switched.clone();
        let ran = loop {
            let feeding = async {
                match (&mut feed, &pipe) {
                    (Some((f, _)), Some(to)) => feed_one(f, to, &mut waiting).await,
                    _ => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                () = told(&mut stop) => {
                    let _ = child.kill().await;
                    return Err(End::Stopped);
                }
                Ok(()) = shapes.changed() => {
                    let _ = child.kill().await;
                    break Ran::Changed;
                }
                // A clean start on the new codec.
                () = async {
                    match &switched {
                        Some(s) => s.notified().await,
                        None => std::future::pending().await,
                    }
                } => {
                    let _ = child.kill().await;
                    break Ran::Changed;
                }
                _ = look.tick() => {
                    let first = taken.is_none();
                    self.take_sound(run, started, &mut heard).await;
                    if self.take(run, &dir, &mut taken).await {
                        fresh = Instant::now();
                        // The next few come quickly too, and are waited for as well.
                        if first {
                            look = tokio::time::interval_at((fresh + FIRST_LOOK).into(), LOOK);
                            look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                        }
                    }
                    if enough.is_some_and(|e| e()) {
                        let _ = child.kill().await;
                        break Ran::Changed;
                    }
                    if let Some(why) = refused.and_then(|r| *r.borrow()) {
                        let _ = child.kill().await;
                        return Err(why);
                    }
                    if let Err(why) = self.left() {
                        let _ = child.kill().await;
                        return Err(why);
                    }
                    if fresh.elapsed() > STUCK {
                        let _ = child.kill().await;
                        break Ran::Failed("it made nothing for a while".into());
                    }
                }
                status = child.wait() => {
                    let said = tokio::time::timeout(Duration::from_secs(1), said).await;
                    let said = said.ok().and_then(Result::ok).unwrap_or_default();
                    break match status {
                        _ if dropped => Ran::Dropped,
                        Ok(s) if s.success() => Ran::Finished,
                        _ if said.contains("No space left on device") => return Err(End::Disk),
                        _ => {
                            self.level = step_down(&hw, taken.is_none(), &said).0;
                            Ran::Failed(said)
                        }
                    };
                }
                fed = feeding => match fed {
                    Fed::More => {}
                    // A clean start on the new one.
                    Fed::Switched => {
                        let _ = child.kill().await;
                        break Ran::Changed;
                    }
                    // FFmpeg finishes what it has, and ends.
                    Fed::End => {
                        dropped = true;
                        pipe = None;
                    }
                    Fed::Never(why) => {
                        let _ = child.kill().await;
                        return Err(why);
                    }
                },
            }
        };
        self.take_sound(run, started, &mut heard).await;
        self.take(run, &dir, &mut taken).await;
        if taken.is_none() {
            let _ = tokio::fs::remove_dir_all(&dir).await;
            for n in 0..sounds {
                let _ = tokio::fs::remove_dir_all(sound_dir(&dir, n)).await;
            }
        }
        tracing::debug!(run, seconds = self.at - started, "a live run ended");
        Ok(ran)
    }

    /// Takes the segments of the sound tracks that a run has finished since the last look.
    async fn take_sound(&mut self, run: u32, started: f64, heard: &mut [(Option<u32>, f64)]) {
        for (n, (taken, long)) in heard.iter_mut().enumerate() {
            let list = sound_dir(&run_dir(&self.dir, run), n).join("list.m3u8");
            let Ok(list) = tokio::fs::read_to_string(list).await else { continue };
            let mut offer = lock(&self.live.offer);
            let Some(rolling) = offer.as_mut().and_then(|o| o.sound.get_mut(n)) else { continue };
            let last = *taken;
            for w in written(&list).into_iter().filter(|w| last.is_none_or(|t| w.n > t)) {
                let on = self.clock.checked_add(SignedDuration::from_secs_f64(started + *long)).unwrap_or(self.clock);
                rolling.push(run, w, on, 0.0);
                *long += w.length;
                *taken = Some(w.n);
            }
        }
    }

    /// Takes the segments a run has finished since the last look. True when there were some.
    async fn take(&mut self, run: u32, dir: &Path, taken: &mut Option<u32>) -> bool {
        let Ok(list) = tokio::fs::read_to_string(dir.join("list.m3u8")).await else { return false };
        let mut any = false;
        {
            let mut rolling = lock(&self.live.rolling);
            let last = *taken;
            for w in written(&list).into_iter().filter(|w| last.is_none_or(|t| w.n > t)) {
                let on = self.clock.checked_add(SignedDuration::from_secs_f64(self.at)).unwrap_or(self.clock);
                rolling.push(run, w, on, self.made);
                self.at += w.length;
                self.made += w.length;
                *taken = Some(w.n);
                any = true;
            }
        }
        if any {
            self.live.news.notify_waiters();
            if !self.shown {
                self.shown = true;
                let session = self.dir.file_name().map(|n| n.to_string_lossy()).unwrap_or_default();
                let ms = self.began.elapsed().as_millis();
                tracing::info!(session = %session, ms = %ms, "a live stream's first pictures are ready");
            }
        }
        any
    }
}

/// How long a source that dropped is left before it is opened again: longer each time.
pub(crate) fn pause(tries: u32) -> Duration {
    Duration::from_millis(500 << tries.min(4))
}

/// A source being opened, which stops once nobody waits for it.
struct Opening<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for Opening<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// What is said of the next at `into` seconds of a piece of `length`, and where that stretch of the piece ends.
fn part(squeeze: Option<&Squeeze>, into: f64, length: f64) -> (Option<&Squeeze>, f64) {
    let Some(s) = squeeze else { return (None, length) };
    let (from, to) = (s.from.max(0.0), s.to.min(length));
    // Too short to be worth it.
    if to - from < LEAST_SQUEEZED || into + SHORT >= to {
        (None, length)
    } else if into + SHORT >= from {
        (Some(s), to)
    } else {
        (None, from)
    }
}

/// How many seconds a playout's run makes at once, when `made` seconds are ready ahead of the clock already.
fn burst(copies: bool, made: f64) -> f64 {
    (if copies { AHEAD_COPIED } else { AHEAD }) - made
}

/// Waits until a stream is told to stop.
pub(crate) async fn told(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|s| *s).await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// Waits until the gate refuses a stream.
async fn no(refused: &mut watch::Receiver<Option<End>>) -> End {
    let why = refused.wait_for(Option::is_some).await.map(|why| why.unwrap_or(End::Refused));
    match why {
        Ok(why) => why,
        Err(_) => std::future::pending().await,
    }
}

/// Says what a run converts with while it runs.
struct Converting(Arc<Live>);

impl Converting {
    fn new(live: &Arc<Live>, with: Making) -> Converting {
        *lock(&live.making) = with;
        Converting(live.clone())
    }
}

impl Drop for Converting {
    fn drop(&mut self) {
        lock(&self.0.making).running = false;
    }
}

/// Counts a job of an encoder while it runs.
struct Used(Arc<dyn EncoderSelector>, String);

impl Used {
    fn new(selector: &Arc<dyn EncoderSelector>, encoder: &str) -> Used {
        selector.started(encoder);
        Used(selector.clone(), encoder.to_owned())
    }
}

impl Drop for Used {
    fn drop(&mut self) {
        self.0.ended(&self.1);
    }
}

/// Keeps the end of what FFmpeg says.
fn listen(child: &mut Child) -> tokio::task::JoinHandle<String> {
    let err = child.inner_mut().stderr.take();
    tokio::spawn(async move {
        let mut said = Vec::new();
        let Some(mut err) = err else { return String::new() };
        let mut buf = [0; 2048];
        while let Ok(n @ 1..) = err.read(&mut buf).await {
            said.extend_from_slice(&buf[..n]);
            if said.len() > 16 << 10 {
                said.drain(..said.len() - (4 << 10));
            }
        }
        String::from_utf8_lossy(&said).trim().to_owned()
    })
}

/// Writes what it is sent into the program, so a slow program never holds up the loop that watches it.
fn feeder(child: &mut Child) -> Option<mpsc::Sender<Vec<u8>>> {
    let mut to = child.inner_mut().stdin.take()?;
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(WAITING);
    tokio::spawn(async move {
        while let Some(b) = rx.recv().await {
            if to.write_all(&b).await.is_err() {
                return;
            }
        }
    });
    Some(tx)
}

enum Fed {
    More,
    /// The picture's codec changed.
    Switched,
    End,
    Never(End),
}

/// Passes on one read of a feed. Nothing is lost when it is dropped half way: what was read waits in `waiting`.
async fn feed_one(feed: &mut Feed, to: &mpsc::Sender<Vec<u8>>, waiting: &mut Option<Vec<u8>>) -> Fed {
    if waiting.is_none() {
        match feed.next().await {
            Ok(Some(_)) if feed.switched() => return Fed::Switched,
            Ok(Some(b)) => *waiting = Some(b),
            Ok(None) | Err(End::Unreachable) => return Fed::End,
            Err(why) => return Fed::Never(why),
        }
    }
    let Ok(place) = to.reserve().await else { return Fed::End };
    if let Some(b) = waiting.take() {
        place.send(b);
    }
    Fed::More
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lost_source_is_left_longer_each_time_and_not_for_ever() {
        let waits: Vec<u64> = (1..=6).map(|n| pause(n).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 8, 8]);
        assert_eq!(pause(u32::MAX), pause(4));
    }

    #[test]
    fn what_comes_next_is_said_over_its_own_stretch_alone() {
        let s = Squeeze { card: "c.png".into(), from: 5400.0, to: 5700.0, strip: false };
        let at = |into| {
            let (said, ends) = part(Some(&s), into, 6000.0);
            (said.is_some(), ends)
        };
        // Joined in the middle of the film, long before the credits: the picture stays.
        assert_eq!(at(3000.0), (false, 5400.0));
        assert_eq!(at(5400.0), (true, 5700.0));
        assert_eq!(at(5500.0), (true, 5700.0));
        // What follows the credits is the film again.
        assert_eq!(at(5700.0), (false, 6000.0));
        assert_eq!(part(None, 10.0, 60.0).1, 60.0);
    }

    #[test]
    fn a_playout_starts_with_what_a_player_holds_back() {
        assert!((burst(false, 0.0) - 12.0).abs() < 1e-9);
        assert!((burst(true, 0.0) - 24.0).abs() < 1e-9, "a copied picture costs next to nothing");
        // The next piece only makes up for what was played meanwhile.
        assert!((burst(false, 9.5) - 2.5).abs() < 1e-9);
    }
}
