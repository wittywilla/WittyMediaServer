// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Transcode sessions for modules, and the disc detail of the items a disc module holds.
//!
//! A module asks for an item, a file of its data folder, a disc stream (`media`) or a disc's title to be played, and
//! the host makes ONE FFmpeg session of it with the library's HLS engine (`wms-play`), whatever the source: a title of
//! a disc is asked of the module that holds the disc (`disc.playback`'s `media`), which names the stretches of the
//! disc's files, and those are read straight into the session. Never through the module's own stream, which would
//! encode it twice. Every byte FFmpeg reads has passed the encryption guard first.
//!
//! What runs by the clock (a channel, a tuner, a network stream) and recordings are in [`crate::live`].
//!
//! A session is the module's: only it may end it, and it ends when the module stops.

use crate::route_media::{self, Feed, OwnRoute, Span};
use crate::sound_file::{SoundFile, check_sound_file};
use crate::{Answer, Inner, Running, guard, guard::Want, host::Call, server_calls::account};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeSet, HashMap},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::watch;
use witty_api::{
    Problem,
    host::{
        DiscMedia, DiscTitle, Item, ItemDetailSource, ItemDisc, ItemDiscFormat, PlayoutEntry, RouteSource,
        TranscodeOutput, TranscodeOutputFormat, TranscodeRequest, TranscodeRequestHdr, TranscodeRequestProfile,
        TranscodeStream,
    },
    module::Person,
    rt::Failure,
};
use wms_guard::Range;
use wms_play::hls::{
    Burn, HdrRange, HlsError, Input, Load, Move, Second, SecondPicture, SecondSound, Session, Sessions, Spec, Timed,
    disc::{Listed, Stretch, write_list},
};

/// The shared feature a disc module offers its discs through.
pub const DISC_PLAYBACK: &str = "disc.playback";

/// The names a disc module may provide that feature under. One module provides a name, so DVDs and Blu-rays each have
/// theirs, and both modules can be on.
pub(crate) const DISC_NAMES: [&str; 3] = [DISC_PLAYBACK, "disc.playback.dvd", "disc.playback.bluray"];

/// The most byte ranges of a disc stream.
const MOST_RANGES: usize = 65_536;

/// How long a disc module may take to say what a disc holds.
const DISC_TIME: Duration = Duration::from_secs(30);

/// Where apps play the sessions, below the server's API.
pub(crate) const SERVED_AT: &str = "/api/v2/module-transcodes";

/// The playlist's name in a session's address.
pub const PLAYLIST: &str = "index.m3u8";
/// A live stream's playlist that names its sound tracks and subtitles too.
pub const MASTER: &str = "master.m3u8";

/// The name, beside the playlist, of what the session is converted with, for the player's stream information.
pub const WORK: &str = "work.json";

/// The name of a still picture.
pub const STILL: &str = "still.jpg";

/// How long before it is due the next entry of a playout is asked for, at most.
const EARLY: Duration = Duration::from_secs(120);

/// How long a still is kept, and how many of a module's at once.
const STILL_KEPT: Duration = Duration::from_secs(10 * 60);
const MOST_STILLS: usize = 64;

/// The library, as the Host API reads it for modules: the server gives one with [`crate::Modules::set_library`].
pub trait Library: Send + Sync + 'static {
    /// The item `id` with its detail, as `person` may see it (nobody: as the module itself may), and where its files
    /// are. None when there is no such item they may see.
    fn item<'a>(&'a self, id: &'a str, person: Option<&'a Person>) -> Answer<'a, Option<Found>>;

    /// Where the end credits of the item `id` begin and end, seconds into it: from a mark, or from what was surely
    /// found. None when nothing says, never a guess by its length.
    fn credits<'a>(&'a self, _id: &'a str) -> Answer<'a, Option<(f64, f64)>> {
        Box::pin(async { Ok(None) })
    }
}

/// An item of the library, and where its files are.
#[derive(Debug, Clone, Default)]
pub struct Found {
    /// The item, as `getItem` answers it, with its detail.
    pub item: Item,
    /// What the server itself calls the item, for someone who mayn't be told of the module that made it something else.
    pub own_kind: String,
    /// The module that holds the item's library, if one does. The server may leave it to the module host, which knows
    /// what modules made.
    pub holder: Option<String>,
    /// The module whose scan hook identified the item, if one did.
    pub identified_by: Option<String>,
    /// Where the bytes of each of `item.files` are, in the same order.
    pub places: Vec<Place>,
}

/// Where a file's bytes are: in a file of their own (offset 0), or inside a disc image.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    /// The file on disk.
    pub path: PathBuf,
    /// Where the file's bytes start in it.
    pub offset: u64,
}

/// What the server transcodes with: FFmpeg and the HLS engine. Given with [`crate::Modules::set_transcoding`].
#[derive(Clone)]
pub struct Transcoding {
    /// FFmpeg and ffprobe.
    pub tools: wms_media::Tools,
    /// The HLS engine, shared with the library's own playback.
    pub sessions: Sessions,
}

/// A file of a session, for the server to answer with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Served {
    /// The playlist.
    Playlist(String),
    /// The init segment, or a segment.
    File(PathBuf),
    /// What converts it.
    Work(wms_play::hls::Work),
}

/// Who asks for a file of a module's stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Watcher {
    /// A person, signed in to an app session.
    Session {
        /// Their account.
        account: i64,
        /// The app session.
        session: i64,
    },
    /// The host itself, for its own use, such as a channel it plays out.
    Host,
}

/// Whom a stream is served to: the person whose request made the module start it, in the app session they asked
/// from; or, when nobody's did, the host alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Bound {
    /// A person's: `session` is None when the host doesn't know it, and then nobody is served.
    Person { account: i64, session: Option<i64> },
    /// The module's own, with nobody behind it.
    Module,
}

impl Bound {
    fn serves(self, who: Watcher) -> bool {
        match (self, who) {
            (Bound::Person { account, session: Some(s) }, Watcher::Session { account: a, session }) => {
                account == a && s == session
            }
            (Bound::Module, Watcher::Host) => true,
            _ => false,
        }
    }
}

/// A session a module started.
pub(crate) struct Owned {
    pub(crate) module: String,
    /// Whom it is served to.
    pub(crate) bound: Vec<Bound>,
    /// The folder of its disc lists, which goes with it.
    pub(crate) lists: Option<PathBuf>,
    /// What hands a module's own bytes to FFmpeg, for as long as the stream is there.
    pub(crate) feed: Option<Feed>,
    /// The same for the second streams over it.
    pub(crate) also: Also,
    pub(crate) kind: Kind,
    /// The kind of channel it is, for a parental limit on channels.
    pub(crate) channel: Option<ChannelKind>,
    /// What it is called, for the list of what is being watched.
    pub(crate) title: Title,
    /// What is in it now, for the limits of everyone who watches.
    pub(crate) shown: Shown,
}

/// A stream's name, which goes on changing while a playout does.
pub(crate) type Title = Arc<Mutex<String>>;

/// What is in a stream now, which goes on changing too.
pub(crate) type Shown = Arc<Mutex<InStream>>;

/// The items of the library and the parts of modules a stream is made of: whoever watches has to be allowed each.
#[derive(Debug, Default)]
pub(crate) struct InStream {
    /// The stream's id, once it has one.
    pub(crate) id: String,
    /// Each item, and when the last of it leaves the stream, once something else came after it.
    items: Vec<(String, Option<Instant>)>,
    /// The routes it reads.
    pub(crate) parts: Vec<crate::Part>,
    /// How long what was played can still be watched.
    pub(crate) window: Duration,
}

impl InStream {
    pub(crate) fn of(item: Option<&str>) -> InStream {
        InStream { items: item.map(|i| (i.to_owned(), None)).into_iter().collect(), ..InStream::default() }
    }

    /// Something else comes on: an item, or nothing of the library's.
    pub(crate) fn next(&mut self, item: Option<&str>) {
        let now = Instant::now();
        self.items.retain(|(_, until)| until.is_none_or(|u| u > now));
        // It is said a little before it is due, and what is on now goes on until then.
        let leaves = now + self.window + EARLY;
        for (_, until) in &mut self.items {
            until.get_or_insert(leaves);
        }
        self.items.extend(item.map(|i| (i.to_owned(), None)));
    }

    /// The items that can be watched in it now.
    pub(crate) fn items(&self) -> Vec<String> {
        let now = Instant::now();
        self.items.iter().filter(|(_, until)| until.is_none_or(|u| u > now)).map(|(i, _)| i.clone()).collect()
    }
}

/// A channel, as the limits of an account tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelKind {
    /// One of the server's own, made from its libraries.
    Library,
    /// One from a tuner or internet TV.
    Tuner,
}

/// What makes a session.
pub(crate) enum Kind {
    /// The library's engine: a film's segments, made as they are asked for.
    Film,
    /// The live engine.
    Live,
    /// One picture, made already.
    Still { made: Instant },
    /// A recording to a file: what stops it, and what says the file is finished.
    Recording { stop: watch::Sender<bool>, done: watch::Receiver<bool> },
}

/// What `disc.playback`'s `media` answers.
#[derive(Debug, Deserialize)]
struct MediaAnswer {
    media: DiscMedia,
    start: f64,
    length: f64,
}

/// What `disc.playback`'s `titles` answers.
#[derive(Debug, Deserialize)]
struct Titles {
    kind: String,
    main: i64,
    titles: Vec<TitleRow>,
}

#[derive(Debug, Deserialize)]
struct TitleRow {
    n: i64,
    #[serde(rename = "durationSec")]
    duration: f64,
    chapters: i64,
    #[serde(default)]
    main: bool,
}

/// One input FFmpeg reads, and the stretch of it to play.
pub(crate) struct Source {
    pub(crate) input: Input,
    /// Seconds into the input the stream starts.
    pub(crate) start: f64,
    /// How long the stream is.
    pub(crate) length: f64,
    pub(crate) lists: Option<PathBuf>,
    pub(crate) deinterlace: bool,
    /// What else was asked of a disc's streams.
    pub(crate) disc: DiscLook,
    /// What hands a module's own bytes to FFmpeg.
    pub(crate) feed: Option<Feed>,
    /// The route those bytes come from.
    pub(crate) part: Option<crate::Part>,
    /// A second sound and picture to lay over it, and what they keep.
    pub(crate) second: Second,
    pub(crate) also: Also,
}

/// What second streams keep for as long as what they are laid over.
#[derive(Default)]
pub(crate) struct Also {
    pub(crate) lists: Vec<PathBuf>,
    pub(crate) feeds: Vec<Feed>,
    /// The routes they are read from, which whoever watches has to be allowed too.
    pub(crate) parts: Vec<crate::Part>,
}

impl Also {
    fn keep(&mut self, mut s: Source) -> Input {
        self.lists.extend(s.lists.take());
        self.feeds.extend(s.feed.take());
        self.parts.extend(s.part.take());
        s.input
    }

    pub(crate) fn clear(&self) {
        for d in &self.lists {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

/// How a disc's streams are shown, beside which ones are read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DiscLook {
    /// The picture's shape, whatever its own header says.
    pub(crate) aspect: Option<(u32, u32)>,
    /// A subtitle was read along, to be drawn into the picture.
    pub(crate) subtitle: bool,
    /// Only the front channels are heard.
    front_only: bool,
}

/// A disc stream as it is asked for: what the module said of it, with the request's own choices in place of the
/// module's, and the subtitle to draw.
pub(crate) struct DiscAsk {
    media: DiscMedia,
    subtitle: Option<i64>,
}

impl DiscAsk {
    /// Puts a request's choices into the media that came with it. The media's bytes are those of the angle already, so
    /// `angle` says nothing more.
    pub(crate) fn of(media: &DiscMedia, b: &TranscodeRequest) -> Result<DiscAsk, Problem> {
        let mut media = media.clone();
        if let Some(a) = &b.audio {
            (media.audio, media.audio_first) = (Some(stream_id("audio", a)?), None);
        }
        if let Some(a) = &b.aspect {
            media.aspect = Some(a.clone());
        }
        let subtitle = b.subtitle.as_deref().map(|s| stream_id("subtitle", s)).transpose()?;
        if subtitle.is_some() && !(media.video > Some(0) && media.audio.is_some() && media.audio_first != Some(true)) {
            return Err(mismatch("a subtitle is drawn into a stream whose media names its video and audio"));
        }
        Ok(DiscAsk { media, subtitle })
    }

    /// The media as a disc module gave it for one of its titles.
    fn plain(media: DiscMedia) -> DiscAsk {
        DiscAsk { media, subtitle: None }
    }

    fn look(&self) -> Result<DiscLook, Problem> {
        let aspect = match self.media.aspect.as_deref() {
            None | Some("") => None,
            Some("4:3") => Some((4, 3)),
            Some("16:9") => Some((16, 9)),
            Some(_) => return Err(mismatch("a disc's aspect is 4:3 or 16:9")),
        };
        Ok(DiscLook { aspect, subtitle: self.subtitle.is_some(), front_only: self.media.front_only == Some(true) })
    }

    /// The streams to read, as FFmpeg names them, in the order picture, sound, subtitle. Empty when the media leaves
    /// that to what the stream has: FFmpeg reads only these once any is named.
    fn streams(&self) -> Vec<Listed> {
        let m = &self.media;
        let (Some(video @ 1..), Some(audio)) = (m.video, m.audio) else { return Vec::new() };
        if m.audio_first == Some(true) {
            return Vec::new();
        }
        let program = m.container.as_deref() != Some("mpegts");
        let name = |id: i64| {
            // A program stream's MPEG picture and sound streams have a leading 1 in FFmpeg: 0xE0 is 0x1E0. The private
            // streams (AC-3 at 0x80, PCM at 0xA0, subtitles at 0x20) go by their own byte.
            let id = u32::try_from(id).ok().filter(|id| *id > 0)?;
            Some(if program && (0xC0..=0xEF).contains(&id) { 0x100 | id } else { id })
        };
        let drawn = if program { "dvd_subtitle" } else { "hdmv_pgs_subtitle" };
        let subtitle = self.subtitle.and_then(name).map(|id| Listed { id, codec: Some(drawn) });
        [video, audio].into_iter().filter_map(name).map(Listed::of).chain(subtitle).collect()
    }
}

/// A stream's id as a request writes it: `0x80`, or in ordinary digits.
fn stream_id(field: &str, said: &str) -> Result<i64, Problem> {
    let id = match said.strip_prefix("0x").or_else(|| said.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16),
        None => said.parse(),
    };
    // A transport stream's ids have 13 bits, and a program stream's fewer.
    id.ok()
        .filter(|id| (1..=0x1FFF).contains(id))
        .ok_or_else(|| mismatch(format!("{field} is a stream's id, such as 0x80")))
}

/// The filter that gives a picture its shape.
fn shape((w, h): (u32, u32)) -> String {
    format!("setdar={w}/{h}")
}

/// The largest picture kept, in bytes, and the most pictures a module's data folder may hold before no more are made.
const MOST_PICTURE: u64 = 32 * 1024 * 1024;
const MOST_PICTURES: usize = 1000;

fn there_already() -> Problem {
    Problem::new(409, "WM4002", "It is there already", "a picture never writes over a file")
}

/// The pictures under `folder`, counted up to `most`. Links aren't followed.
fn pictures_in(folder: &std::path::Path, most: usize) -> usize {
    let (mut found, mut folders) = (0, vec![folder.to_owned()]);
    while let Some(folder) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(folder) else { continue };
        for e in entries.filter_map(Result::ok) {
            let Ok(kind) = e.file_type() else { continue };
            if kind.is_dir() {
                folders.push(e.path());
            } else if kind.is_file()
                && e.path()
                    .extension()
                    .and_then(|x| x.to_str())
                    .is_some_and(|x| ["jpg", "jpeg", "png"].iter().any(|p| x.eq_ignore_ascii_case(p)))
            {
                found += 1;
                if found >= most {
                    return found;
                }
            }
        }
    }
    found
}

/// Copies a picture that was made to `to`, which must be new, if it isn't too large.
async fn keep_picture(made: &std::path::Path, to: &std::path::Path) -> Result<(), Problem> {
    let unwritten =
        |e: std::io::Error| Problem::new(422, "WM3002", "The folder can't be written", e.kind().to_string());
    let size = tokio::fs::metadata(made).await.map_err(unwritten)?.len();
    if size > MOST_PICTURE {
        return Err(Problem::new(422, "WM3002", "The picture is too large", "give a smaller maxHeight"));
    }
    let bytes = tokio::fs::read(made).await.map_err(unwritten)?;
    if let Some(folder) = to.parent() {
        tokio::fs::create_dir_all(folder).await.map_err(unwritten)?;
    }
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .await
        .map_err(|e| if e.kind() == std::io::ErrorKind::AlreadyExists { there_already() } else { unwritten(e) })?;
    let written = async {
        file.write_all(&bytes).await?;
        file.flush().await
    };
    if let Err(e) = written.await {
        let _ = tokio::fs::remove_file(to).await;
        return Err(unwritten(e));
    }
    Ok(())
}

pub(crate) fn mismatch(why: impl Into<String>) -> Problem {
    Problem::mismatch(why)
}

pub(crate) fn none(what: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", what.to_owned())
}

/// The computer converts as much as it may.
pub(crate) fn busy() -> Problem {
    Problem::new(
        503,
        "WM3005",
        "Too much at once",
        "this server converts as many streams as it can. Try again when another has finished; the server's owner can \
         raise the limit (max-transcodes)",
    )
}

/// What a module must hear of rather than miss: this server doesn't do it to a picture or a sound.
pub(crate) fn not_offered(what: &str) -> Problem {
    Problem::new(501, "WM4061", "This server doesn't offer that", format!("this server doesn't do {what}"))
        .fix("Ask again without it, and say what is missing.")
}

/// The most times a second picture moves.
const MOST_MOVES: usize = 32;

/// Whether what is said of a second sound or picture can be done at all.
fn check_seconds(b: &TranscodeRequest) -> Result<(), Problem> {
    let (sound, picture) = (b.second_audio.as_ref(), b.second_video.as_ref());
    if sound.is_none() && picture.is_none() {
        return Ok(());
    }
    if b.media.is_none() || b.still == Some(true) {
        return Err(mismatch("secondAudio and secondVideo go with media, and not with still"));
    }
    let when = |at: Option<f64>| at.is_none_or(|at| at >= 0.0 && at.is_finite());
    if !when(sound.and_then(|s| s.at)) || !when(picture.and_then(|p| p.at)) {
        return Err(mismatch("at is 0 or more"));
    }
    if sound.and_then(|s| s.gain).is_some_and(|g| !(-60.0..=30.0).contains(&g)) {
        return Err(mismatch("secondAudio.gain is -60 to 30 decibels"));
    }
    let ids = sound.map(|s| s.audio).into_iter().chain(picture.map(|p| p.video));
    if ids.into_iter().any(|id| !(1..=0x1FFF).contains(&id)) {
        return Err(mismatch("a second stream is named by its id, such as 0x81"));
    }
    if let Some(p) = picture {
        let share = 0.0..=1.0;
        let inside =
            |x: f64, y: f64, width: f64| share.contains(&x) && share.contains(&y) && width > 0.0 && x + width <= 1.0;
        if !(inside(p.x, p.y, p.width) && p.moves.iter().all(|m| inside(m.x, m.y, m.width))) {
            return Err(mismatch("secondVideo lies within the first: x, y and width are shares of it"));
        }
        // Each move is weighed for every frame, which a small computer has to keep up with.
        if p.moves.len() > MOST_MOVES {
            return Err(mismatch(format!("secondVideo.moves holds at most {MOST_MOVES}")));
        }
        let ordered = p.moves.windows(2).all(|w| w[0].at <= w[1].at);
        if !ordered || p.moves.iter().any(|m| !(m.at >= 0.0 && m.at.is_finite())) {
            return Err(mismatch("secondVideo.moves go by at, from 0 on"));
        }
        if p.see_through.is_some_and(|s| !(0..=255).contains(&s)) {
            return Err(mismatch("secondVideo.seeThrough is 0 to 255"));
        }
        if matches!(b.profile, TranscodeRequestProfile::AudioHls | TranscodeRequestProfile::AudioFile) {
            return Err(mismatch("secondVideo needs a profile with a picture"));
        }
    }
    Ok(())
}

/// Whether a disc's other audio, subtitle, aspect or angle is asked for where there is a disc stream to choose from.
pub(crate) fn check_disc_choices(b: &TranscodeRequest) -> Result<(), Problem> {
    let chosen = b.audio.is_some() || b.subtitle.is_some() || b.aspect.is_some() || b.angle.is_some();
    if chosen && b.media.is_none() {
        return Err(mismatch("audio, subtitle, aspect and angle go with media"));
    }
    if b.angle.is_some_and(|a| a < 1) {
        return Err(mismatch("angle starts at 1"));
    }
    Ok(())
}

/// The range to map to the normal one, for what was asked of a picture in high dynamic range.
fn tone(b: &TranscodeRequest, facts: Option<&wms_live::Facts>) -> Result<Option<HdrRange>, Problem> {
    let Some(asked) = b.hdr else { return Ok(None) };
    let facts = facts.ok_or_else(|| not_offered("hdr with a picture it can't look at first"))?;
    match (facts.range(), asked) {
        (None, _) => Ok(None),
        (Some(_), TranscodeRequestHdr::Keep) => Err(not_offered("hdr keep: it makes pictures in the normal range")),
        (Some(_), _) if b.still == Some(true) => Err(not_offered("hdr with still")),
        (range, TranscodeRequestHdr::Normal) => Ok(range),
    }
}

/// A running stream can't be changed this way.
pub(crate) fn fixed(why: &str) -> Problem {
    Problem::new(422, "WM3002", "The stream can't be changed this way", why)
        .fix("End it, and start another with the limits it should have.")
}

/// The guard's refusal, in the words every disc module uses for an encrypted disc.
fn refused(r: &wms_guard::Refused) -> Problem {
    Problem::new(403, "DISC403", "This media is copy-protected", r.message())
}

pub(crate) fn failed(what: &str, e: impl std::fmt::Display) -> Problem {
    tracing::warn!(error = %e, "{what}");
    Problem::new(500, "WM3004", "The server couldn't do that. Try again, or check Settings, Logs.", what.to_owned())
}

/// A path that stays inside its folder: relative, with `/` between names, no `..`, no drive.
pub(crate) fn relative<'a>(path: &'a str, what: &str) -> Result<&'a str, Problem> {
    let bad = path.is_empty()
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path.split('/').any(|p| p == ".." || p.is_empty());
    if bad {
        return Err(Problem::new(
            400,
            "WM4010",
            "A path leaves its folder",
            format!("{what}: {path:?} isn't a relative path inside its folder"),
        ));
    }
    Ok(path)
}

/// The real path of what a module named in a folder it may use, which `path` leads to by its name. A module can put a
/// link in its folder, and the server, which isn't in its box, would follow it: what leads outside is refused. It may
/// be a file that isn't there yet.
pub(crate) async fn inside(folder: PathBuf, path: &str, what: &str) -> Result<PathBuf, Problem> {
    let full = folder.join(relative(path, what)?);
    let real = tokio::task::spawn_blocking(move || {
        let (folder, full) = (real_path(&folder)?, real_path(&full)?);
        Ok::<_, std::io::Error>(Some(full).filter(|f| f.starts_with(&folder)))
    });
    match real.await {
        Ok(Ok(Some(real))) => Ok(real),
        // A link to nowhere, or one that can't be followed, is as bad as one that leads outside.
        _ => Err(Problem::new(
            400,
            "WM4010",
            "A path leaves its folder",
            format!("{what}: {path:?} leads out of its folder, or nowhere"),
        )),
    }
}

/// Where a path leads, with every link followed, when the end of it needn't be there yet.
fn real_path(path: &Path) -> std::io::Result<PathBuf> {
    for a in path.ancestors() {
        // The entry itself, so that a link to what isn't there is seen.
        match std::fs::symlink_metadata(a) {
            Ok(_) => {
                let rest = path.strip_prefix(a).unwrap_or(Path::new(""));
                let real = dunce::canonicalize(a)?;
                return Ok(if rest.as_os_str().is_empty() { real } else { real.join(rest) });
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::NotFound.into())
}

/// A new session's id: one the HLS engine's clean-up knows as its own, and that nobody can guess (24 characters of a
/// 256-bit random secret: more than 128 bits).
pub(crate) fn session_id() -> String {
    let random: String = witty_hostkit::secret().chars().filter(char::is_ascii_alphanumeric).take(24).collect();
    format!("clip-{random}")
}

/// Forgets a module's stills that are old, and the oldest while there are too many for one more.
fn forget_stills(all: &mut HashMap<String, Owned>, module: &str) {
    let mut kept: Vec<(Instant, String)> = all
        .iter()
        .filter(|(_, o)| o.module == module)
        .filter_map(|(id, o)| match o.kind {
            Kind::Still { made } => Some((made, id.clone())),
            _ => None,
        })
        .collect();
    kept.sort();
    let over = (kept.len() + 1).saturating_sub(MOST_STILLS);
    for (n, (made, id)) in kept.into_iter().enumerate() {
        if (n < over || made.elapsed() >= STILL_KEPT)
            && let Some(dir) = all.remove(&id).and_then(|o| o.lists)
        {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// The parts of a disc stream read from a route: each its seconds and its spans; every span; and whether the
/// container is a transport stream.
#[allow(clippy::type_complexity)]
fn route_spans(media: &DiscMedia) -> Result<(Vec<(f64, Vec<Span>)>, Vec<Span>, bool), Problem> {
    if media.extents.is_empty() || media.extents.len() > MOST_RANGES {
        return Err(mismatch(format!("media.extents has 1 to {MOST_RANGES} ranges")));
    }
    let transport = match media.container.as_deref() {
        None | Some("" | "mpeg") => false,
        Some("mpegts") => true,
        Some(_) => return Err(mismatch("media.container is mpeg or mpegts")),
    };
    let mut pieces = Vec::with_capacity(media.extents.len());
    for (n, e) in media.extents.iter().enumerate() {
        let &[file, offset, length] = e.as_slice() else {
            return Err(mismatch(format!("media.extents[{n}] is [file, offset, length]")));
        };
        let length = u64::try_from(length).map_err(|_| mismatch("an extent has a negative length"))?;
        let range = match (file, offset) {
            (0, -1) => None,
            (0, o) if o >= 0 => Some(Range { file: PathBuf::new(), offset: o.unsigned_abs(), length }),
            _ => return Err(mismatch(format!("media.extents[{n}] is of the route, file 0, from 0 or more"))),
        };
        pieces.push((length, range));
    }
    let (stretches, _) = shared(pieces, media)?;
    let span = |r: &Range| Span { offset: r.offset, length: r.length };
    let parts: Vec<(f64, Vec<Span>)> = stretches
        .iter()
        .map(|s| (s.duration, s.ranges.iter().filter(|r| r.length > 0).map(span).collect::<Vec<_>>()))
        .filter(|(_, spans)| !spans.is_empty())
        .collect();
    let all: Vec<Span> = parts.iter().flat_map(|(_, s)| s.iter().copied()).collect();
    if all.is_empty() {
        return Err(mismatch("media.extents has no bytes"));
    }
    Ok((parts, all, transport))
}

/// The stretches of a disc stream, and every range FFmpeg reads.
fn stretches(found: &Found, media: &DiscMedia) -> Result<(Vec<Stretch>, Vec<Range>), Problem> {
    if media.extents.len() > MOST_RANGES {
        return Err(mismatch(format!("media.extents has more than {MOST_RANGES} ranges")));
    }
    if !media.container.as_deref().is_none_or(|c| ["", "mpeg", "mpegts"].contains(&c)) {
        return Err(mismatch("media.container is mpeg or mpegts"));
    }
    let mut files = Vec::with_capacity(media.files.len());
    for name in &media.files {
        relative(name, "media.files")?;
        let i =
            found.item.files.iter().position(|f| f.path == *name).ok_or_else(|| none(&format!("the file {name}")))?;
        let place = found.places.get(i).ok_or_else(|| none(&format!("the file {name}")))?;
        files.push((place, u64::try_from(found.item.files[i].size).unwrap_or(0)));
    }
    // Each extent: its bytes, and the range they are read from (none for a range the disc doesn't record).
    let mut pieces: Vec<(u64, Option<Range>)> = Vec::with_capacity(media.extents.len());
    for (n, e) in media.extents.iter().enumerate() {
        let &[file, offset, length] = e.as_slice() else {
            return Err(mismatch(format!("media.extents[{n}] is [file, offset, length]")));
        };
        let (place, size) = usize::try_from(file)
            .ok()
            .and_then(|f| files.get(f))
            .ok_or_else(|| mismatch(format!("media.extents[{n}] names a file that media.files doesn't have")))?;
        let length =
            u64::try_from(length).map_err(|_| mismatch(format!("media.extents[{n}] has a negative length")))?;
        let range = match offset {
            -1 => None,
            o if o >= 0 => {
                let o = o.unsigned_abs();
                if o.checked_add(length).is_none_or(|end| end > *size) {
                    return Err(mismatch(format!("media.extents[{n}] reaches past the end of its file")));
                }
                Some(Range { file: place.path.clone(), offset: place.offset + o, length })
            }
            _ => {
                return Err(mismatch(format!("media.extents[{n}] has a negative offset (-1 is a range not recorded)")));
            }
        };
        pieces.push((length, range));
    }
    shared(pieces, media)
}

/// The extents, each its bytes and where they are read from, shared out among the media's segments in order.
fn shared(pieces: Vec<(u64, Option<Range>)>, media: &DiscMedia) -> Result<(Vec<Stretch>, Vec<Range>), Problem> {
    let all: Vec<Range> = pieces.iter().filter_map(|(_, r)| r.clone()).collect();
    if media.segments.is_empty() {
        let duration = media.duration_sec.unwrap_or(0.0);
        return Ok((vec![Stretch { ranges: all.clone(), duration }], all));
    }
    // The segments share out the extents' bytes, in order.
    let mut out = Vec::with_capacity(media.segments.len());
    let mut at = pieces.into_iter();
    let mut held: Option<(u64, Option<Range>)> = None;
    for (n, s) in media.segments.iter().enumerate() {
        let mut want =
            u64::try_from(s.bytes).map_err(|_| mismatch(format!("media.segments[{n}].bytes is negative")))?;
        let mut ranges = Vec::new();
        while want > 0 {
            let Some((left, range)) = held.take().or_else(|| at.next()) else {
                return Err(mismatch("media.segments have more bytes than media.extents"));
            };
            let take = left.min(want);
            if let Some(r) = &range {
                ranges.push(Range { length: take, ..r.clone() });
            }
            if take < left {
                held =
                    Some((left - take, range.map(|r| Range { offset: r.offset + take, length: r.length - take, ..r })));
            }
            want -= take;
        }
        out.push(Stretch { ranges, duration: s.duration_sec.max(0.0) });
    }
    Ok((out, all))
}

impl Inner {
    pub(crate) fn transcoding(&self) -> Result<&Transcoding, Problem> {
        self.transcoding.get().ok_or_else(|| Problem::not_answered("transcode"))
    }

    pub(crate) fn library(&self, what: &str) -> Result<&Arc<dyn Library>, Problem> {
        self.library.get().ok_or_else(|| Problem::not_answered(what))
    }

    /// An item the caller may see.
    pub(crate) async fn found(&self, c: &Call, id: &str) -> Result<Found, Problem> {
        let library = self.library("an item")?;
        let mut found = library.item(id, c.person.as_ref()).await?.ok_or_else(|| none(&format!("the item {id}")))?;
        if found.holder.is_none() {
            found.holder = self.holder(&found.item.library).await?.or_else(|| found.identified_by.clone());
        }
        if found.item.module.is_none() {
            found.item.module.clone_from(&found.holder);
        }
        Ok(found)
    }

    /// The disc module that holds an item, while it's on.
    fn disc_module(&self, found: &Found) -> Option<Arc<Running>> {
        let holder = found.holder.as_deref()?;
        let m = self.running.read().unwrap_or_else(PoisonError::into_inner).get(holder).cloned()?;
        m.manifest.provides.iter().any(|p| DISC_NAMES.contains(&&*p.name)).then_some(m)
    }

    /// Asks a disc module one of `disc.playback`'s calls, acting for the caller's person.
    async fn ask_disc(&self, c: &Call, m: &Running, call: &str, body: &Value) -> Result<Value, Problem> {
        let id = m.manifest.id.clone();
        let p = m.manifest.provides.iter().find(|p| DISC_NAMES.contains(&&*p.name));
        let p = p.ok_or_else(|| none(DISC_PLAYBACK))?;
        let process = if p.process.is_empty() { m.manifest.main().unwrap_or("main") } else { &p.process };
        let proc = m.processes.get(process).ok_or_else(|| none(&format!("{id}'s process {process}")))?;
        let person = self.person_now(c).await?;
        let l = proc.acquire().await?;
        let asked = crate::asked(self, &id, m, person, c.came(), process, DISC_TIME);
        l.client(&asked)?.answer_feature(&p.name, call, body).await
    }

    /// The disc detail of an item a disc module holds: what its `titles` says, kept until the item changes.
    async fn disc_detail(&self, c: &Call, id: &str, found: &Found) -> Option<ItemDisc> {
        let m = self.disc_module(found)?;
        if let Some(d) = self.discs.lock().unwrap_or_else(PoisonError::into_inner).get(id) {
            return Some(d.clone());
        }
        let disc = match self.ask_disc(c, &m, "titles", &json!({ "item": id })).await {
            Ok(v) => match serde_json::from_value::<Titles>(v) {
                Ok(t) => {
                    let main = t.titles.iter().find(|r| r.n == t.main).or_else(|| t.titles.iter().find(|r| r.main));
                    ItemDisc {
                        format: if t.kind == "bluray" { ItemDiscFormat::Bluray } else { ItemDiscFormat::Dvd },
                        main_title: main.map(|r| r.n),
                        chapters: main.map(|r| r.chapters),
                        encrypted: false,
                        titles: t.titles.iter().map(|r| DiscTitle { id: r.n, duration: r.duration }).collect(),
                    }
                }
                Err(error) => {
                    tracing::warn!(module = m.manifest.id, item = id, %error, "a disc's titles don't fit");
                    return None;
                }
            },
            Err(p) if p.code == "DISC403" => ItemDisc { encrypted: true, ..ItemDisc::default() },
            Err(problem) => {
                tracing::info!(module = m.manifest.id, item = id, %problem, "a disc's titles couldn't be read");
                return None;
            }
        };
        self.discs.lock().unwrap_or_else(PoisonError::into_inner).insert(id.to_owned(), disc.clone());
        Some(disc)
    }

    /// Forgets the disc detail kept for an item.
    pub(crate) fn forget_disc(&self, item: &str) {
        self.discs.lock().unwrap_or_else(PoisonError::into_inner).remove(item);
    }

    /// Forgets every disc detail kept: a module came or went.
    pub(crate) fn forget_discs(&self) {
        self.discs.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// `getItem`: the item as the library has it, with the disc's titles from the module that holds it.
    pub(crate) async fn get_item(&self, c: &Call, id: &str, detail: bool) -> Result<Item, Problem> {
        let found = self.found(c, id).await?;
        let disc = if detail { self.disc_detail(c, id, &found).await } else { None };
        let mut item = found.item;
        let told_of = self.told_of(c).await;
        self.add_holders(std::slice::from_mut(&mut item), told_of.as_deref()).await?;
        if told_of.is_some() && item.module.is_none() {
            item.kind = found.own_kind;
        }
        if !detail {
            item.detail = None;
        } else if let Some(d) = disc {
            item.detail.get_or_insert_default().disc = Some(d);
        }
        Ok(item)
    }

    /// The input of a disc stream, from `start` for `length` seconds (0: to its end).
    pub(crate) fn disc_source(&self, found: &Found, ask: &DiscAsk, start: f64, length: f64) -> Result<Source, Problem> {
        let (media, look) = (&ask.media, ask.look()?);
        let (stretches, ranges) = stretches(found, media)?;
        let total: f64 = stretches.iter().map(|s| s.duration).sum();
        let length = if length > 0.0 { length } else { total - start };
        if !(length > 0.0 && length.is_finite()) {
            return Err(Problem::new(
                422,
                "WM3002",
                "The stream's length isn't known",
                "give length, or media with the durations of its segments",
            ));
        }
        let t = self.transcoding()?;
        let dir = t.sessions.config().root.join(format!("{}-lists", session_id()));
        let list = write_list(&dir, "disc", &stretches, &ask.streams()).map_err(|e| {
            let _ = std::fs::remove_dir_all(&dir);
            Problem::new(422, "WM3002", "The disc stream can't be read", e.to_string())
        })?;
        let checked = wms_guard::check_ranges(&list, &ranges).map_err(|r| {
            let _ = std::fs::remove_dir_all(&dir);
            refused(&r)
        })?;
        Ok(Source {
            input: Input::concat(checked),
            start,
            length,
            lists: Some(dir),
            deinterlace: media.deinterlace == Some(true),
            disc: look,
            feed: None,
            part: None,
            second: Second::default(),
            also: Also::default(),
        })
    }

    /// The input of a disc's title, from the module that holds the disc: `from` and `to` are seconds into the title.
    async fn title_source(
        &self,
        c: &Call,
        item: &str,
        title: i64,
        from: Option<f64>,
        to: Option<f64>,
    ) -> Result<Source, Problem> {
        if title < 0 {
            return Err(mismatch("title is the disc's own title id, 0 for the main one"));
        }
        let found = self.found(c, item).await?;
        let m = self
            .disc_module(&found)
            .ok_or_else(|| mismatch(format!("title: the item {item} isn't held by a disc module that is on")))?;
        let mut ask = json!({ "item": item, "ttn": title });
        if let Some(f) = from {
            ask["from"] = json!(f);
        }
        if let Some(t) = to {
            ask["to"] = json!(t);
        }
        let v = self.ask_disc(c, &m, "media", &ask).await?;
        let a: MediaAnswer = serde_json::from_value(v).map_err(|e| {
            Problem::new(502, "WM3006", "The answer doesn't match the contract", format!("disc.playback.media: {e}"))
        })?;
        if !(a.start >= 0.0 && a.start.is_finite() && a.length >= 0.0 && a.length.is_finite()) {
            return Err(Problem::new(502, "WM3006", "The answer doesn't match the contract", "a bad start or length"));
        }
        self.disc_source(&found, &DiscAsk::plain(a.media), a.start, a.length)
    }

    /// Reads the second sound and picture a request asks for, held to the same as the first: the item's own files or
    /// the module's route, looked at by the encryption guard.
    pub(crate) async fn add_second(
        &self,
        c: &Call,
        b: &TranscodeRequest,
        item: &str,
        s: &mut Source,
    ) -> Result<(), Problem> {
        if let Some(a) = &b.second_audio {
            let other = a.media.as_ref();
            let input = self.second_stream(c, b, item, other, &mut s.also, |m| m.audio = Some(a.audio)).await?;
            // The same media goes on in step with the first; another starts at its own beginning.
            let skip = if other.is_none() { s.start } else { 0.0 };
            let timed = Timed { input, skip, at: a.at.unwrap_or(0.0) };
            s.second.sound = Some(SecondSound { timed, gain: a.gain.unwrap_or(0.0) });
        }
        if let Some(v) = &b.second_video {
            let other = v.media.as_ref();
            let input = self.second_stream(c, b, item, other, &mut s.also, |m| m.video = Some(v.video)).await?;
            let skip = if other.is_none() { s.start } else { 0.0 };
            let timed = Timed { input, skip, at: v.at.unwrap_or(0.0) };
            let moves = v.moves.iter().map(|m| Move { at: m.at, x: m.x, y: m.y, width: m.width }).collect();
            let see_through = v.see_through.and_then(|s| u8::try_from(s).ok()).unwrap_or(0);
            s.second.picture = Some(SecondPicture { timed, x: v.x, y: v.y, width: v.width, moves, see_through });
        }
        Ok(())
    }

    async fn second_stream(
        &self,
        c: &Call,
        b: &TranscodeRequest,
        item: &str,
        other: Option<&DiscMedia>,
        also: &mut Also,
        choose: impl FnOnce(&mut DiscMedia),
    ) -> Result<Input, Problem> {
        let mut media = other.or(b.media.as_ref()).cloned().ok_or_else(|| mismatch("give media"))?;
        (media.audio_first, media.front_only) = (None, None);
        choose(&mut media);
        if !(media.video > Some(0) && media.audio > Some(0)) {
            return Err(mismatch("a second stream is picked out of a media that names its video and audio"));
        }
        let ask = DiscAsk { media, subtitle: None };
        // It plays to its own end, or the first's: a length of its own is not asked of it.
        let source = match &b.route {
            Some(route) => {
                let me = self.me.upgrade().ok_or_else(|| none("the server"))?;
                me.route_source(c, item, &ask, route, 0.0, 1.0).await?
            }
            None => self.disc_source(&self.found(c, item).await?, &ask, 0.0, 1.0)?,
        };
        Ok(also.keep(source))
    }

    /// A disc stream whose bytes come from a GET route of the calling module, in place of files. The extents count in
    /// the route's bytes, as file 0.
    pub(crate) async fn route_source(
        &self,
        c: &Call,
        item: &str,
        ask: &DiscAsk,
        route: &RouteSource,
        start: f64,
        length: f64,
    ) -> Result<Source, Problem> {
        let (media, look) = (&ask.media, ask.look()?);
        let path = self.own_route(c, route)?.0.path;
        if !media.files.is_empty() {
            return Err(mismatch("give media.files or media.route, not both"));
        }
        // Whoever it is for must be someone, and be able to see the item.
        if c.person.is_none() {
            return Err(mismatch("media.route plays an item for a person"));
        }
        self.found(c, item).await?;
        let running = self.running.read().unwrap_or_else(PoisonError::into_inner).get(&c.module).cloned();
        let running = running.ok_or_else(|| none("the module"))?;
        let person = self.person_now(c).await?.ok_or_else(|| mismatch("media.route plays an item for a person"))?;
        let bare = path.split('?').next().unwrap_or_default();
        let op = running.routes.as_ref().and_then(|r| r.find("GET", bare)).ok_or_else(|| none("the route"))?;
        let part = running.guards.keep(Want::Operation(&op.id));
        if !self.part_allowed(&part, &person) {
            return Err(guard::refused(Want::Operation(&op.id)));
        }
        let process = match witty_hostkit::routes::process(op) {
            "" => running.manifest.main().unwrap_or("main"),
            p => p,
        }
        .to_owned();
        let (stretches, spans, transport) = route_spans(media)?;
        let total: f64 = stretches.iter().map(|s| s.0).sum();
        let length = if length > 0.0 { length } else { total - start };
        if !(length > 0.0 && length.is_finite()) {
            return Err(mismatch("give length, or media with the durations of its segments"));
        }
        let bytes = OwnRoute {
            inner: self.me.clone(),
            module: c.module.clone(),
            running,
            process,
            path,
            part: part.clone(),
            person: account(&person.id)?,
            came: c.came(),
        };
        let source = route_media::Source::open(Box::new(bytes), &spans, transport).await?;
        let parts = stretches.iter().map(|s| s.1.clone()).collect();
        let feed = Feed::start(source, parts).await.map_err(|e| failed("the stream couldn't start", e))?;
        let t = self.transcoding()?;
        let dir = t.sessions.config().root.join(format!("{}-lists", session_id()));
        let mut list = String::from("ffconcat version 1.0\n");
        for id in ask.streams() {
            list += &id.lines();
        }
        for (url, stretch) in feed.urls.iter().zip(&stretches) {
            list += &format!("file '{url}'\n");
            if stretch.0 > 0.0 {
                list += &format!("duration {:.6}\n", stretch.0);
            }
        }
        let at = dir.join("route.ffconcat");
        std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(&at, list))
            .map_err(|e| failed("the stream couldn't start", e))?;
        // The list names only the server's own addresses, and they hand on only what the guard passed.
        let checked = wms_guard::check_ranges(&at, &[]).map_err(|r| refused(&r))?;
        Ok(Source {
            input: Input::served(checked),
            start,
            length,
            lists: Some(dir),
            deinterlace: media.deinterlace == Some(true),
            disc: look,
            feed: Some(feed),
            part: Some(part),
            second: Second::default(),
            also: Also::default(),
        })
    }

    /// The input of a plain file, from `start` for `length` seconds (None: to its end).
    async fn file_source(
        &self,
        path: &Path,
        runtime: Option<f64>,
        start: f64,
        length: Option<f64>,
    ) -> Result<Source, Problem> {
        let checked = wms_guard::check(path, None).map_err(|r| refused(&r))?;
        let total = match runtime.filter(|r| *r > 0.0) {
            Some(r) => r,
            None => {
                let info = self.transcoding()?.tools.probe(path).await.map_err(|e| {
                    Problem::new(
                        422,
                        "WM3002",
                        "The file can't be read",
                        e.to_string().replace(&*path.to_string_lossy(), "…"),
                    )
                })?;
                info.duration_ms.unwrap_or(0) as f64 / 1000.0
            }
        };
        let length = length.unwrap_or(total - start);
        if length.is_nan() || length <= 0.0 || (total > 0.0 && start >= total) {
            return Err(Problem::new(422, "WM3002", "Nothing is left to play", "start is at or past the end"));
        }
        Ok(Source {
            input: Input::file(checked),
            start,
            length,
            lists: None,
            deinterlace: false,
            disc: DiscLook::default(),
            feed: None,
            part: None,
            second: Second::default(),
            also: Also::default(),
        })
    }

    /// The input of an item's file: `which` is its index or path, the first when null.
    async fn item_source(
        &self,
        c: &Call,
        item: &str,
        which: &Value,
        start: f64,
        length: Option<f64>,
    ) -> Result<Source, Problem> {
        let found = self.found(c, item).await?;
        // A disc as a whole is its main feature, which only its module can tell from the rest of its files.
        if which.is_null() && self.is_whole_disc(c, &found) {
            let from = (start > 0.0).then_some(start);
            let mut source = self.title_source(c, item, 0, from, None).await?;
            if let Some(length) = length.filter(|l| *l > 0.0) {
                source.length = source.length.min(length);
            }
            return Ok(source);
        }
        let i = match which {
            Value::Null => 0,
            Value::Number(n) => {
                n.as_u64().and_then(|n| usize::try_from(n).ok()).ok_or_else(|| mismatch("file is an index"))?
            }
            Value::String(p) => {
                relative(p, "file")?;
                found.item.files.iter().position(|f| f.path == *p).ok_or_else(|| none(&format!("the file {p}")))?
            }
            _ => return Err(mismatch("file is an index or a relative path")),
        };
        let (file, place) = found.item.files.get(i).zip(found.places.get(i)).ok_or_else(|| none("the item's file"))?;
        let runtime = found.item.detail.as_ref().and_then(|d| d.runtime);
        if place.offset == 0 {
            return self.file_source(&place.path, runtime, start, length).await;
        }
        // A file inside a disc image: read as a stretch of the image.
        let size = file.size.max(0);
        let media = DiscMedia {
            files: vec![file.path.clone()],
            extents: vec![vec![0, 0, size]],
            duration_sec: runtime,
            ..DiscMedia::default()
        };
        self.disc_source(&found, &DiscAsk::plain(media), start, length.unwrap_or(0.0))
    }

    /// Whether an item is a disc image or folder that a disc module which is on holds. That module itself reads its
    /// files as they are.
    fn is_whole_disc(&self, c: &Call, found: &Found) -> bool {
        let source = found.item.detail.as_ref().and_then(|d| d.source.as_ref());
        matches!(source, Some(ItemDetailSource::DiscImage | ItemDetailSource::DiscFolder))
            && found.places.first().is_some_and(|p| p.offset == 0)
            && self.disc_module(found).is_some_and(|m| m.manifest.id != c.module)
    }

    /// `transcode`: one FFmpeg session for what the module asks, and where apps play it.
    pub(crate) async fn transcode(&self, c: &Call, b: TranscodeRequest) -> Result<TranscodeStream, Problem> {
        let length = b.length;
        let sources = [
            b.item.is_some(),
            b.input.is_some(),
            !b.playout.is_empty(),
            b.stream.is_some(),
            b.feature.is_some(),
            // With media it is where the item's bytes are.
            b.route.is_some() && b.media.is_none(),
        ];
        if sources.iter().filter(|x| **x).count() != 1 {
            return Err(mismatch("give exactly one of item, input, route, playout, stream or feature"));
        }
        check_seconds(&b)?;
        if crate::live::is_live(&b) {
            return self.go_live(c, b).await;
        }
        let still = b.still == Some(true);
        if b.warm == Some(true) && (still || b.profile == TranscodeRequestProfile::AudioFile) {
            return Err(mismatch("warm is for a stream"));
        }
        let picture =
            |o: &&TranscodeOutput| matches!(o.format, TranscodeOutputFormat::Jpeg | TranscodeOutputFormat::Png);
        let picture = b.output.as_ref().filter(picture);
        if still
            && (length.is_some() || b.item.is_none() && b.input.is_none() || b.output.is_some() && picture.is_none())
        {
            return Err(mismatch(
                "still is one picture of an item, a disc or a file: no length, and only a jpeg or png output",
            ));
        }
        if picture.is_some() && !still {
            return Err(mismatch("jpeg and png are one picture, only with still"));
        }
        let sound = b.output.as_ref().filter(|o| SoundFile::of(o.format).is_some());
        if let Some(o) = sound {
            check_sound_file(&b, o)?;
        } else if b.profile == TranscodeRequestProfile::AudioFile {
            return Err(mismatch("an audio file needs output aac, flac, opus or wav, to a file"));
        } else if picture.is_none() {
            match &b.output {
                Some(o) if o.format == TranscodeOutputFormat::Mpegts => {
                    return Err(mismatch("mpegts records a stream or feature source: give one of those"));
                }
                Some(o) if o.to.as_deref().is_some_and(|t| t != "stream") => {
                    return Err(mismatch("an hls stream is played through its session: output.to is stream"));
                }
                _ => {}
            }
        }
        check_disc_choices(&b)?;
        let start = b.start.unwrap_or(0.0);
        if !(start >= 0.0 && start.is_finite()) || length.is_some_and(|l| !(l > 0.0 && l.is_finite())) {
            return Err(mismatch("start is 0 or more, and length more than 0"));
        }
        if b.max_height.is_some_and(|h| h < 1) {
            return Err(mismatch("maxHeight starts at 1"));
        }
        if (b.media.is_some() || b.title.is_some() || b.file.is_some()) && b.item.is_none() {
            return Err(mismatch("media, title and file go with item"));
        }
        // A film isn't started for someone whose screen time is up.
        if !still && let Some(person) = &c.person {
            self.server().await?.time_left(account(&person.id)?).await?;
        }
        let file = match picture {
            Some(o) => Some(self.picture_to(c, o).await?),
            None => None,
        };
        let sound_to = match sound {
            Some(o) => Some(self.sound_to(c, o).await?),
            None => None,
        };
        let to = length.map(|l| start + l);
        let source = match (&b.item, &b.input) {
            (Some(item), _) => match (&b.media, b.title) {
                (Some(_), Some(_)) => return Err(mismatch("give media or title, not both")),
                (Some(media), None) => {
                    let start = if b.start.is_some() { start } else { media.start_sec.unwrap_or(0.0) };
                    let length = length.unwrap_or(0.0);
                    let ask = DiscAsk::of(media, &b)?;
                    if let Some(route) = &b.route {
                        self.route_source(c, item, &ask, route, start, length).await?
                    } else {
                        self.disc_source(&self.found(c, item).await?, &ask, start, length)?
                    }
                }
                (None, Some(title)) => self.title_source(c, item, title, b.start, to).await?,
                (None, None) => {
                    let file = b.file.clone().unwrap_or(Value::Null);
                    self.item_source(c, item, &file, start, length).await?
                }
            },
            (None, Some(input)) => {
                // A file of the data folder, or of a folder the module was given to write, such as a recording's.
                let path = if input.starts_with("folder:") {
                    self.output_file(c, input, "input is a file of the data folder, or folder:<setting>/<path>").await?
                } else {
                    inside(self.data.join(&c.module), input, "input").await?
                };
                if !path.is_file() {
                    return Err(none(&format!("the file {input} in the data folder")));
                }
                self.file_source(&path, None, start, length).await?
            }
            (None, None) => {
                let [e] = b.playout.as_slice() else { return Err(mismatch("playout has no entries")) };
                self.playout_source(c, e).await?
            }
        };
        let mut source = source;
        if let (Some(item), Some(_)) = (&b.item, &b.media)
            && let Err(e) = self.add_second(c, &b, item, &mut source).await
        {
            if let Some(d) = &source.lists {
                let _ = std::fs::remove_dir_all(d);
            }
            source.also.clear();
            return Err(e);
        }
        if let (Some(to), Some(o)) = (sound_to, sound) {
            return self.sound_file(c, source, o, to);
        }
        let look = b.hdr.is_some() || (b.copy_video == Some(true) && !still);
        let facts = if look { self.facts(&source).await } else { None };
        let range = tone(&b, facts.as_ref()).inspect_err(|_| {
            if let Some(d) = &source.lists {
                let _ = std::fs::remove_dir_all(d);
            }
        })?;
        if still {
            return self.still(c, source, b.item.as_deref(), b.max_height, file, b.copy_video == Some(true)).await;
        }
        self.begin(c, source, &b, facts, range).await
    }

    /// One frame as a picture, for whoever asked. It is kept for a little while.
    async fn still(
        &self,
        c: &Call,
        s: Source,
        item: Option<&str>,
        max_height: Option<i64>,
        to: Option<PathBuf>,
        copy: bool,
    ) -> Result<TranscodeStream, Problem> {
        let t = self.transcoding()?;
        let Some(_slot) = t.sessions.slot(Load { light: true, ..Load::default() }) else {
            if let Some(lists) = &s.lists {
                let _ = std::fs::remove_dir_all(lists);
            }
            return Err(busy());
        };
        let id = session_id();
        let dir = t.sessions.config().root.join(format!("{id}-still"));
        let png = to.as_ref().is_some_and(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("png")));
        let out = dir.join(if png { "still.png" } else { STILL });
        // Square pixels, and no taller than asked for.
        let height = max_height.map_or_else(|| "ih".to_owned(), |h| format!("min(ih\\,{h})"));
        let scale = format!("scale=trunc(iw*sar/2)*2:ih,setsar=1,scale=-2:{height}");
        let first = s.deinterlace.then(|| "yadif".to_owned()).into_iter().chain(s.disc.aspect.map(shape));
        let scale = first.chain([scale]).collect::<Vec<_>>().join(",");
        // A seek can land between key frames, and what decodes from there is grey blocks: the picture is the next key
        // frame. Where none follows, whatever is at that time.
        let args = |keys_only: bool| {
            let mut args = wms_media::proc::args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
            if keys_only {
                args.extend(wms_media::proc::args(["-skip_frame", "nokey"]));
            }
            if s.start > 0.0 {
                args.extend(wms_media::proc::args(["-ss", &format!("{:.3}", s.start)]));
            }
            args.extend(s.input.args());
            args.extend(wms_media::proc::args(["-map", "0:v:0", "-an", "-sn", "-frames:v", "1", "-vf", &scale]));
            args.extend(wms_media::proc::args(["-q:v", "3"]));
            args.push(out.clone().into());
            args
        };
        let made = async {
            tokio::fs::create_dir_all(&dir).await.map_err(|e| failed("a still couldn't be made", e))?;
            for keys_only in [true, false] {
                let child =
                    wms_media::Child::spawn(&t.tools.ffmpeg, &args(keys_only), false, Stdio::null(), Stdio::null());
                let mut child = child.map_err(|e| failed("a still couldn't be made", e))?;
                let done = tokio::time::timeout(DISC_TIME, child.wait()).await;
                if done.is_err() {
                    let _ = child.kill().await;
                }
                if matches!(done, Ok(Ok(status)) if status.success()) && out.is_file() {
                    return Ok(());
                }
                // One that ran out of time would only do so again.
                if done.is_err() {
                    break;
                }
            }
            Err(Problem::new(422, "WM3002", "The picture can't be made", "there is no picture at that time"))
        };
        let made = made.await;
        if let Some(lists) = &s.lists {
            let _ = std::fs::remove_dir_all(lists);
        }
        if let Err(problem) = made {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(problem);
        }
        let copied = copy.then_some(false);
        if let Some(to) = to {
            let kept = keep_picture(&out, &to).await;
            let _ = std::fs::remove_dir_all(&dir);
            kept?;
            return Ok(TranscodeStream {
                url: String::new(),
                session: None,
                video_copied: copied,
                video_not_copied: copied.map(|_| "a still is a picture made from the video".into()),
            });
        }
        let bound = vec![Self::bound(c)?];
        let owned = Owned {
            module: c.module.clone(),
            bound,
            lists: Some(dir),
            feed: None,
            also: Also::default(),
            kind: Kind::Still { made: Instant::now() },
            channel: None,
            title: Title::default(),
            shown: Arc::new(Mutex::new(InStream::of(item))),
        };
        let mut all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
        forget_stills(&mut all, &c.module);
        all.insert(id.clone(), owned);
        Ok(TranscodeStream {
            url: format!("{SERVED_AT}/{id}/{STILL}"),
            session: None,
            video_copied: copied,
            video_not_copied: copied.map(|_| "a still is a picture made from the video".into()),
        })
    }

    /// Where a picture a module keeps goes: a new file of its data folder, of the format asked for.
    async fn picture_to(&self, c: &Call, o: &TranscodeOutput) -> Result<PathBuf, Problem> {
        if o.sample_rate.is_some() || o.bits.is_some() || o.channels.is_some() || o.append.is_some() {
            return Err(mismatch("sampleRate, bits, channels and append are not for a picture"));
        }
        let to = o.to.as_deref().unwrap_or("stream");
        let other = "a jpeg or png goes to a file: data:<path> or folder:<setting>/<path>. A still without output has an \
                     address";
        let file = self.output_file(c, to, other).await?;
        let ends: &[&str] = if o.format == TranscodeOutputFormat::Png { &["png"] } else { &["jpg", "jpeg"] };
        if !file.extension().and_then(|e| e.to_str()).is_some_and(|e| ends.iter().any(|x| e.eq_ignore_ascii_case(x))) {
            return Err(mismatch(format!("output.to ends in .{}", ends.join(" or ."))));
        }
        if file.exists() {
            return Err(there_already());
        }
        // The count keeps a module's own folder from filling the disk. A picked folder has its owner's pictures in it.
        let folder = self.data.join(&c.module);
        let own = to.starts_with("data:");
        let kept = tokio::task::spawn_blocking(move || if own { pictures_in(&folder, MOST_PICTURES) } else { 0 });
        if kept.await.map_err(|e| failed("a still couldn't be made", e))? >= MOST_PICTURES {
            return Err(Problem::new(
                422,
                "WM3002",
                "Too many pictures",
                format!("the module's data folder holds {MOST_PICTURES} pictures or more"),
            )
            .fix("Delete some of them."));
        }
        Ok(file)
    }

    /// The source of an entry of a playout: an item or a disc's title, from `from` to `to`.
    pub(crate) async fn playout_source(&self, c: &Call, e: &PlayoutEntry) -> Result<Source, Problem> {
        let Some(item) = &e.item else { return Err(mismatch("the entry has no item")) };
        if e.slate.is_some() || e.seconds.is_some() {
            return Err(mismatch("an entry is an item or a slate, not both"));
        }
        let (from, to) = (e.from, e.to);
        if from.is_some_and(|f| !(f >= 0.0 && f.is_finite())) || to.is_some_and(|t| !(t >= 0.0 && t.is_finite())) {
            return Err(mismatch("from and to are seconds, 0 or more"));
        }
        match e.title {
            _ if to.is_some_and(|t| t <= from.unwrap_or(0.0)) => {
                Err(Problem::new(422, "WM3002", "A bad range", "to is before from"))
            }
            // The entry's end is its place in the schedule, which counts whole seconds and may be past the title's own
            // end: the disc module is asked from where to play, and the place is filled as with a file.
            Some(title) => {
                let mut source = self.title_source(c, item, title, from, None).await?;
                if let Some(length) = to.map(|t| t - from.unwrap_or(0.0)) {
                    source.length = if source.length > 0.0 { source.length.min(length) } else { length };
                }
                Ok(source)
            }
            None => {
                let start = from.unwrap_or(0.0);
                let file = e.file.map_or(Value::Null, Value::from);
                self.item_source(c, item, &file, start, to.map(|t| t - start)).await
            }
        }
    }

    /// What a source's picture and sound are.
    async fn facts(&self, s: &Source) -> Option<wms_live::Facts> {
        let info = self.transcoding.get()?.tools.probe_input(&s.input.args()).await.ok()?;
        Some(wms_live::Facts::from(&info))
    }

    /// Whether a stream's picture can be passed through: `copyVideo` asks for it, and the server converts it when it
    /// can't, for the reason answered. It can when every player shows it as it is and nothing has to be done to it, for
    /// a file from its start: a copy begins at a keyframe alone, which may be seconds before the place asked for.
    fn copied(
        s: &Source,
        b: &TranscodeRequest,
        facts: Option<wms_live::Facts>,
    ) -> Result<(wms_live::Facts, u32), &'static str> {
        if b.profile == TranscodeRequestProfile::AudioHls {
            return Err("only the sound was asked for");
        }
        if s.deinterlace || b.deinterlace == Some(true) {
            return Err("the picture is deinterlaced");
        }
        if s.lists.is_some() {
            return Err("a disc's picture is made anew");
        }
        if s.start > 0.0 {
            return Err("a copy can only begin where the file does");
        }
        let facts = facts.ok_or("the picture couldn't be looked at")?;
        if b.max_height.and_then(|h| u32::try_from(h).ok()).is_some_and(|h| h < facts.height()) {
            return Err("the picture is taller than maxHeight");
        }
        let index = facts.copyable().ok_or("not every player shows this picture as it is")?;
        Ok((facts, index))
    }

    async fn begin(
        &self,
        c: &Call,
        s: Source,
        b: &TranscodeRequest,
        facts: Option<wms_live::Facts>,
        range: Option<HdrRange>,
    ) -> Result<TranscodeStream, Problem> {
        let t = self.transcoding()?;
        let id = session_id();
        let copied = (b.copy_video == Some(true)).then(|| Self::copied(&s, b, facts));
        let mut spec = Spec::new(id.clone(), s.input, s.length);
        spec.tone_map = range;
        if let Some(Ok((facts, index))) = copied {
            // Its playlist grows as the picture is copied: where its segments begin is where the keyframes are.
            spec.video_index = index;
            spec.height = Some(facts.height());
            spec.copy_video = true;
            spec.growing = true;
            if !facts.has_audio() {
                spec.audio = None;
            }
        } else {
            // Its limits may change while it plays.
            spec.inline_headers = true;
            if let Some(Err(why)) = copied {
                tracing::debug!(module = c.module, session = id, why, "the picture can't be passed through");
            }
        }
        spec.stretch = Some(s.start);
        spec.max_height = b.max_height.and_then(|h| u32::try_from(h).ok());
        spec.no_video = b.profile == TranscodeRequestProfile::AudioHls;
        let combed = s.deinterlace || b.deinterlace == Some(true);
        let first = combed.then(|| "yadif".to_owned()).into_iter().chain(s.disc.aspect.map(shape));
        spec.video_filter = Some(first.collect::<Vec<_>>().join(",")).filter(|f| !f.is_empty());
        spec.second = s.second.clone();
        if s.disc.subtitle && !spec.no_video {
            spec.burn = Some(Burn { index: 0, text: false, file: None });
        }
        if s.disc.front_only
            && let Some(sound) = &mut spec.audio
        {
            sound.filter = Some("pan=stereo|FL=FL|FR=FR".into());
        }
        if b.low_power == Some(true) {
            spec.preset = Some("ultrafast".into());
        }
        t.sessions.cap_for_machine(&mut spec);
        // Warm: the first segment is made at once, before anyone asks.
        let warm = b.warm == Some(true);
        let started = if warm { t.sessions.ensure_ahead(spec).await } else { t.sessions.ensure(spec).await };
        let session = match started {
            Ok(session) => session,
            Err(e) => {
                if let Some(d) = &s.lists {
                    let _ = std::fs::remove_dir_all(d);
                }
                if warm && matches!(e, HlsError::Busy) {
                    return Err(Problem::from(Failure::Busy(Duration::from_secs(60)))
                        .detail("there is no room to make a stream ahead now"));
                }
                return Err(failed("the transcode couldn't start", e));
            }
        };
        // Its place is taken now: two asked for at once can't both be promised the last one. One made ahead runs already.
        if !warm && !t.sessions.hold(&session) {
            t.sessions.stop(&id).await;
            if let Some(d) = &s.lists {
                let _ = std::fs::remove_dir_all(d);
            }
            return Err(busy());
        }
        let bound = Self::bound(c)?;
        let item = b.item.as_deref().or_else(|| b.playout.first().and_then(|e| e.item.as_deref()));
        let title = Arc::new(Mutex::new(self.title_of(c, item).await));
        let parts = s.part.into_iter().chain(s.also.parts.iter().cloned()).collect();
        let shown = InStream { id: id.clone(), parts, ..InStream::of(item) };
        let owned = Owned {
            module: c.module.clone(),
            bound: vec![bound],
            lists: s.lists,
            feed: s.feed,
            also: s.also,
            kind: Kind::Film,
            channel: None,
            title,
            shown: Arc::new(Mutex::new(shown)),
        };
        let bytes = owned.feed.as_ref().map(|f| f.source.clone());
        self.transcodes.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone(), owned);
        self.see_out(t.sessions.clone(), id.clone(), bytes);
        tracing::info!(module = c.module, session = id, "a module's transcode started");
        Ok(TranscodeStream {
            url: format!("{SERVED_AT}/{id}/{PLAYLIST}"),
            session: Some(id),
            video_copied: copied.as_ref().map(Result::is_ok),
            video_not_copied: copied.and_then(Result::err).map(Into::into),
        })
    }

    /// Clears up after a film's stream once it is over, and tells its module: when the engine let go of it, or when the
    /// module's own `bytes` stopped being usable. One that was ended here is gone from the list already.
    fn see_out(&self, sessions: Sessions, id: String, bytes: Option<Arc<route_media::Source>>) {
        let me = self.me.clone();
        tokio::spawn(async move {
            let why = loop {
                // New limits put another stream under the same id.
                let Some(mut over) = sessions.get(&id).map(|s| s.over()) else { break "stopped" };
                let breaks = async {
                    match &bytes {
                        Some(b) => b.breaks().await,
                        None => std::future::pending().await,
                    }
                };
                tokio::select! {
                    _ = over.wait_for(|over| *over) => {}
                    why = breaks => break why,
                }
            };
            let Some(inner) = me.upgrade() else { return };
            let owned = inner.transcodes.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
            if let Some(owned) = owned {
                let module = owned.module.clone();
                inner.end(&id, owned).await;
                inner.tell_ended(&module, &id, why);
            }
        });
    }

    /// Whom a stream started by this call is for.
    pub(crate) fn bound(c: &Call) -> Result<Bound, Problem> {
        Ok(match &c.person {
            Some(p) => Bound::Person { account: account(&p.id)?, session: c.session },
            None => Bound::Module,
        })
    }

    /// What a stream is called: the item's title when it plays one the caller may see, and else the module's name.
    pub(crate) async fn title_of(&self, c: &Call, item: Option<&str>) -> String {
        if let (Some(id), Some(library)) = (item, self.library.get())
            && let Ok(Some(found)) = library.item(id, c.person.as_ref()).await
            && !found.item.title.is_empty()
        {
            return found.item.title;
        }
        let all = self.running.read().unwrap_or_else(PoisonError::into_inner);
        all.get(&c.module).map_or_else(|| c.module.clone(), |m| m.manifest.name.clone())
    }

    /// What a stream is called now, and whether it is a live one.
    pub(crate) fn stream_shown(&self, id: &str) -> Option<(String, bool)> {
        let all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
        let o = all.get(id)?;
        let title = o.title.lock().unwrap_or_else(PoisonError::into_inner).clone();
        Some((title, matches!(o.kind, Kind::Live)))
    }

    /// Ends the session, and says so, when the module's own bytes behind it stop being usable.
    pub(crate) fn watch_broken(self: &Arc<Self>, id: String, mut broke: watch::Receiver<Option<Problem>>) {
        let inner = Arc::downgrade(self);
        tokio::spawn(async move {
            // It errs when the source is gone, which is the stream having ended some other way.
            let Ok(why) = broke.wait_for(Option::is_some).await.map(|p| p.clone()) else { return };
            let (Some(inner), Some(why)) = (inner.upgrade(), why) else { return };
            let owned = inner.transcodes.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
            let Some(owned) = owned else { return };
            let module = owned.module.clone();
            inner.end(&id, owned).await;
            let reason = if why.code == "DISC403" { "encrypted" } else { "source" };
            inner.tell_ended(&module, &id, reason);
        });
    }

    /// Ends one session and what went with it.
    async fn end(&self, id: &str, owned: Owned) {
        match owned.kind {
            Kind::Film => {
                if let Some(t) = self.transcoding.get() {
                    t.sessions.stop(id).await;
                }
            }
            Kind::Live => {
                if let Some(l) = self.live.get() {
                    l.stop(id).await;
                }
            }
            Kind::Still { .. } => {}
            Kind::Recording { stop, mut done } => {
                stop.send_replace(true);
                let _ = tokio::time::timeout(DISC_TIME, done.wait_for(|d| *d)).await;
            }
        }
        if let Some(d) = owned.lists {
            let _ = std::fs::remove_dir_all(d);
        }
        owned.also.clear();
    }

    /// `getTranscode`: whether a session this module started runs. Asking doesn't keep it going.
    pub(crate) fn runs(&self, c: &Call, id: &str) -> Result<(), Problem> {
        let runs = {
            let all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
            all.get(id).filter(|o| o.module == c.module).is_some_and(|o| match &o.kind {
                Kind::Film => self.transcoding.get().is_some_and(|t| t.sessions.get(id).is_some()),
                Kind::Live => self.live.get().and_then(|l| l.get(id)).is_some_and(|l| l.ended().is_none()),
                Kind::Still { .. } => false,
                Kind::Recording { done, .. } => !*done.borrow(),
            })
        };
        // Another module's is as one that isn't there.
        if runs { Ok(()) } else { Err(none(&format!("the session {id}"))) }
    }

    /// `endTranscode`: the module ends a session of its own, and hears that it ended.
    pub(crate) async fn end_transcode(&self, c: &Call, id: &str) -> Result<(), Problem> {
        let owned = {
            let mut all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
            match all.get(id) {
                Some(o) if o.module == c.module => all.remove(id),
                _ => None,
            }
        };
        let owned = owned.ok_or_else(|| none(&format!("the session {id}")))?;
        self.end(id, owned).await;
        self.tell_ended(&c.module, id, "stopped");
        Ok(())
    }

    /// Ends every session of a module that stops.
    pub(crate) async fn end_transcodes(&self, module: &str) {
        let gone: Vec<(String, Owned)> = {
            let mut all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
            let ids: Vec<String> = all.iter().filter(|(_, o)| o.module == module).map(|(k, _)| k.clone()).collect();
            ids.into_iter().filter_map(|k| all.remove(&k).map(|o| (k, o))).collect()
        };
        for (id, owned) in gone {
            self.end(&id, owned).await;
        }
    }

    /// Ends every stream bound to an app session that ended, unless someone else watches it too.
    pub(crate) async fn end_bound(&self, session: i64) {
        let gone: Vec<(String, Owned)> = {
            let mut all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
            let theirs = |b: &Bound| matches!(b, Bound::Person { session: Some(s), .. } if *s == session);
            let mut ids: Vec<String> = Vec::new();
            for (id, o) in all.iter_mut().filter(|(_, o)| o.bound.iter().any(theirs)) {
                o.bound.retain(|b| !theirs(b));
                if o.bound.is_empty() {
                    ids.push(id.clone());
                }
            }
            ids.into_iter().filter_map(|k| all.remove(&k).map(|o| (k, o))).collect()
        };
        for (id, owned) in gone {
            let module = owned.module.clone();
            self.end(&id, owned).await;
            self.tell_ended(&module, &id, "stopped");
        }
    }

    /// Ends a person's streams they may not have any more, once what they may do changed: those of an item their limits
    /// keep from them, and those asked for through a part of a module that is off now. When it can't be told who they
    /// are now, all of them.
    pub(crate) async fn end_refused(&self, account: i64) {
        let theirs = |b: &Bound| match b {
            Bound::Person { account: a, session } if *a == account => *session,
            _ => None,
        };
        let watched: Vec<(String, i64)> = {
            let all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
            all.iter().flat_map(|(id, o)| o.bound.iter().filter_map(theirs).map(|s| (id.clone(), s))).collect()
        };
        if watched.is_empty() {
            return;
        }
        let person = match self.server().await {
            Ok(server) => server.person(account).await.ok(),
            Err(_) => None,
        };
        for (id, session) in watched {
            let asked = {
                let all = self.streams.lock().unwrap_or_else(PoisonError::into_inner);
                all.get(&id).and_then(|s| s.get(&session)).cloned()
            };
            let shown = {
                let all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
                all.get(&id).map(|o| (o.shown.clone(), o.channel))
            };
            let may = match (&person, shown) {
                (None, _) => false,
                (Some(_), None) => continue,
                (Some(p), Some((shown, channel))) => {
                    let (part, items) = asked.map(|a| (a.part, a.items)).unwrap_or_default();
                    let mut may = part.is_none_or(|part| self.part_allowed(&part, p));
                    for item in &items {
                        may = may && self.item_allowed(Some(item), p).await;
                    }
                    may && self.channel_allowed(account, channel).await && self.shown_allowed(&shown, p).await
                }
            };
            if !may && let Some(owned) = self.keep_from(&id, |b| theirs(b) == Some(session)) {
                let module = owned.module.clone();
                self.end(&id, owned).await;
                self.tell_ended(&module, &id, "stopped");
            }
        }
    }

    /// Whether someone may still watch the kind of channel a stream is. Off when it can't be told.
    async fn channel_allowed(&self, account: i64, channel: Option<ChannelKind>) -> bool {
        let Some(channel) = channel else { return true };
        match self.server().await {
            Ok(server) => server.channel_allowed(account, channel).await.unwrap_or(false),
            Err(_) => false,
        }
    }

    /// Asked once a stream is served to whoever a call is for: whether they still may have it. What they may do can have
    /// changed after it was looked at and before this, when there was nothing of theirs to end yet.
    pub(crate) async fn judged(&self, c: &Call, id: &str) -> Result<(), Problem> {
        let Some(person) = c.person.as_ref().filter(|_| self.server.get().is_some()) else { return Ok(()) };
        let account = account(&person.id)?;
        self.end_refused(account).await;
        if self.watching(id).contains(&account) {
            return Ok(());
        }
        Err(Problem::new(403, "WM4013", "This is turned off for them", "what this person may have has just changed"))
    }

    /// Whether someone may see everything that is in a stream now.
    pub(crate) async fn shown_allowed(&self, shown: &Shown, person: &Person) -> bool {
        let (items, parts) = {
            let s = shown.lock().unwrap_or_else(PoisonError::into_inner);
            (s.items(), s.parts.clone())
        };
        if !parts.iter().all(|p| self.part_allowed(p, person)) {
            return false;
        }
        for item in &items {
            if !self.item_allowed(Some(item), person).await {
                return false;
            }
        }
        true
    }

    /// Serves a stream no longer to those `who` names. Gives it back when that leaves it nobody: it is to be ended.
    fn keep_from(&self, id: &str, who: impl Fn(&Bound) -> bool) -> Option<Owned> {
        let mut all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
        let o = all.get_mut(id)?;
        let before = o.bound.len();
        o.bound.retain(|b| !who(b));
        if o.bound.is_empty() && before > 0 { all.remove(id) } else { None }
    }

    /// An item comes on in a stream that is being watched: whoever may not see it, or can't be asked about, gets no more
    /// of the stream. It ends when nobody is left.
    pub(crate) async fn show_only_to_those_allowed(self: &Arc<Self>, id: &str, item: &str) {
        for account in self.watching(id) {
            if self.may_have(account, item).await {
                continue;
            }
            tracing::info!(session = id, account, "a stream goes on without someone who may not see what comes");
            let theirs = |b: &Bound| matches!(b, Bound::Person { account: a, .. } if *a == account);
            if let Some(owned) = self.keep_from(id, theirs) {
                // Not waited for: it is the stream itself that asks what comes next.
                let (inner, id) = (self.clone(), id.to_owned());
                tokio::spawn(async move {
                    let module = owned.module.clone();
                    inner.end(&id, owned).await;
                    inner.tell_ended(&module, &id, "stopped");
                });
                return;
            }
        }
    }

    /// Everyone a stream is served to, by their accounts.
    pub(crate) fn watching(&self, id: &str) -> BTreeSet<i64> {
        let all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
        let of = |b: &Bound| match b {
            Bound::Person { account, .. } => Some(*account),
            Bound::Module => None,
        };
        all.get(id).map(|o| o.bound.iter().filter_map(of).collect()).unwrap_or_default()
    }

    /// Whether an account may see an item, by its limits as they are now. What can't be told is no.
    pub(crate) async fn may_have(&self, account: i64, item: &str) -> bool {
        let person = match self.server().await {
            Ok(server) => server.person(account).await.ok(),
            Err(_) => None,
        };
        match person {
            Some(p) => self.item_allowed(Some(item), &p).await,
            None => false,
        }
    }

    /// Whether a person's limits let them have an item. No item is allowed; what can't be told isn't.
    pub(crate) async fn item_allowed(&self, item: Option<&str>, person: &Person) -> bool {
        let Some(item) = item else { return true };
        match self.library.get() {
            Some(library) => matches!(library.item(item, Some(person)).await, Ok(Some(_))),
            None => false,
        }
    }

    /// A session of a module's, while it runs, for `who` (anyone, when None).
    fn session(&self, id: &str, who: Option<Watcher>) -> Option<Arc<Session>> {
        {
            let all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
            let o = all.get(id).filter(|o| matches!(o.kind, Kind::Film))?;
            if who.is_some_and(|w| !o.bound.iter().any(|b| b.serves(w))) {
                return None;
            }
        }
        self.transcoding.get()?.sessions.get(id)
    }

    /// Whether a stream is there for `who`. A recording is nobody's to watch.
    pub(crate) fn there_for(&self, id: &str, who: Watcher) -> bool {
        let all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(id).is_some_and(|o| !matches!(o.kind, Kind::Recording { .. }) && o.bound.iter().any(|b| b.serves(who)))
    }

    /// The playlist, init segment or a segment of a module's session, for whom it is bound to: to anyone else it
    /// isn't there.
    pub(crate) async fn served(&self, id: &str, name: &str, who: Watcher) -> Result<Served, Problem> {
        let live = {
            let all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
            let theirs = all.get(id).filter(|o| o.bound.iter().any(|b| b.serves(who)));
            if let Some(Owned { kind: Kind::Still { .. }, lists: Some(dir), .. }) = theirs {
                return match name {
                    STILL => Ok(Served::File(dir.join(STILL))),
                    _ => Err(none("the file")),
                };
            }
            // A module's own bytes that stopped being usable end the stream, and say why.
            if let Some(why) = theirs.and_then(|o| o.feed.as_ref()).and_then(|f| f.source.broken()) {
                return Err(why);
            }
            theirs.is_some_and(|o| matches!(o.kind, Kind::Live))
        };
        if live {
            return self.live_file(id, name).await;
        }
        let s = self.session(id, Some(who)).ok_or_else(|| none("the stream"))?;
        let hls = |e: wms_play::hls::HlsError| match e.meaning() {
            wms_play::hls::Meaning::Retry => Problem::new(503, "WM3005", "Not ready yet", e.to_string()),
            wms_play::hls::Meaning::Over => none("the segment"),
            wms_play::hls::Meaning::Failure => failed("a segment couldn't be made", e),
        };
        if name == PLAYLIST && s.spec().growing {
            let named = |n: Option<u32>| match n {
                Some(n) => format!("seg{n}.m4s"),
                None => wms_play::hls::INIT_NAME.to_owned(),
            };
            return s.growing_playlist(named).await.map(Served::Playlist).map_err(hls);
        }
        if name == PLAYLIST {
            return Ok(Served::Playlist(s.playlist(wms_play::hls::INIT_NAME, |n| format!("seg{n}.m4s"))));
        }
        if name == WORK {
            return Ok(Served::Work(s.work()));
        }
        if name == wms_play::hls::INIT_NAME {
            if !s.active() {
                s.warm().await;
            }
            return s.init_segment().await.map(Served::File).map_err(hls);
        }
        let n = name.strip_prefix("seg").and_then(|r| r.strip_suffix(".m4s")).and_then(|n| n.parse::<u32>().ok());
        let n = n.ok_or_else(|| none("the file"))?;
        s.segment(n).await.map(Served::File).map_err(hls)
    }

    /// The spec of a module's session, for tests.
    pub(crate) fn spec(&self, id: &str) -> Option<Spec> {
        self.session(id, None).map(|s| s.spec().clone())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod disc_tests {
    use super::*;

    fn dvd() -> DiscMedia {
        DiscMedia { video: Some(0xE0), audio: Some(0x80), aspect: Some("16:9".into()), ..DiscMedia::default() }
    }

    fn ids(ask: &DiscAsk) -> Vec<u32> {
        ask.streams().iter().map(|l| l.id).collect()
    }

    #[test]
    fn a_disc_stream_is_read_by_ffmpegs_names_for_what_was_asked() {
        let plain = TranscodeRequest::default();
        let ask = DiscAsk::of(&dvd(), &plain).unwrap();
        assert_eq!(ids(&ask), [0x1E0, 0x80], "an MPEG picture has a leading 1");
        assert_eq!(ask.look().unwrap().aspect, Some((16, 9)));

        for (audio, read) in [("0x81", 0x81), ("129", 0x81), ("0xC0", 0x1C0), ("0xA0", 0xA0)] {
            let b = TranscodeRequest { audio: Some(audio.into()), aspect: Some("4:3".into()), ..plain.clone() };
            let ask = DiscAsk::of(&dvd(), &b).unwrap();
            assert_eq!(ids(&ask), [0x1E0, read], "{audio}");
            assert_eq!(ask.look().unwrap().aspect, Some((4, 3)), "the request's before the module's");
        }
        for bad in ["", "0", "0x", "-1", "0x2000", "a:0", "0x80 "] {
            let b = TranscodeRequest { audio: Some(bad.into()), ..plain.clone() };
            assert!(DiscAsk::of(&dvd(), &b).is_err(), "{bad:?}");
        }

        let b = TranscodeRequest { subtitle: Some("0x21".into()), ..plain.clone() };
        let ask = DiscAsk::of(&dvd(), &b).unwrap();
        assert!(ask.look().unwrap().subtitle);
        assert_eq!(ask.streams()[2], Listed { id: 0x21, codec: Some("dvd_subtitle") });
        assert!(DiscAsk::of(&DiscMedia::default(), &b).is_err(), "nothing says which picture it is drawn into");

        let blu = DiscMedia { container: Some("mpegts".into()), video: Some(0x1011), audio: Some(0xE0), ..dvd() };
        assert_eq!(ids(&DiscAsk::of(&blu, &plain).unwrap()), [0x1011, 0xE0], "a transport stream's go by their own");

        let menu = DiscMedia { audio_first: Some(true), ..dvd() };
        assert!(DiscAsk::of(&menu, &plain).unwrap().streams().is_empty(), "whichever sound comes first");
        let silent = DiscMedia { audio: Some(0), ..dvd() };
        assert_eq!(ids(&DiscAsk::of(&silent, &plain).unwrap()), [0x1E0], "0 is none");
    }
}
