// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules play live: a playout list, a tuner's stream through a feature's route, a network stream, a route of
//! the module's own; and recordings of those. The streams are made by `wms-live`; here a request is checked against
//! what the module may do, and each piece of a playout is found, checked for encryption and handed over when it is due.
//!
//! A stream is watched by the person it was started for. A module that shows one stream to several people changes it
//! ([`changeTranscode`](Inner::change_transcode)) while acting for each of them, and so lets them in: one conversion
//! then serves a whole household.

use crate::route_media::Feed;
use crate::{
    Inner, Part, ROUTE_TIME, asked,
    guard::{self, Want},
    host::Call,
    server_calls::account,
    transcode::{
        Also, Bound, ChannelKind, DiscAsk, Kind, MASTER, Owned, PLAYLIST, SERVED_AT, Shown, Title, WORK, busy,
        check_disc_choices, failed, fixed, inside, mismatch, none, not_offered, relative, session_id,
    },
};
use axum::{body::Body, http::Request};
use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Value, json};
use std::{
    net::IpAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError, Weak},
};
use tokio::sync::watch;
use witty_api::{
    Problem,
    host::{
        DiscMedia, PlayoutEntry, RouteSource, Slate, SlateNext, TranscodeLimits, TranscodeOutputFormat,
        TranscodeRequest, TranscodeRequestHdr, TranscodeRequestProfile, TranscodeStream,
    },
    module::RequestContextClock,
};
use wms_live::{
    Beside, Bytestream, End, Fut, Limits, NotYet, Open, Origin, Over, Piece, Pieces, RecordTo, Shape, Squeeze, Start,
    What,
};
use wms_play::hls::Input;
use wms_scan::subtitles::{self, RealFs, find_subtitles};

/// The most entries of a playout.
const MOST_PLAYOUT: usize = 2000;
/// The longest a slate is shown, seconds.
const MOST_SLATE: f64 = 3600.0;
/// The most letters of a slate's text.
const MOST_TEXT: usize = 200;
/// The longest window, seconds: six hours.
const MOST_WINDOW: f64 = 21_600.0;
/// The least of a stream that can still be watched, seconds, however short its window.
const LEAST_WINDOW: f64 = 30.0;
/// The most pixels of a slate's picture.
const MOST_PIXELS: u64 = 50_000_000;

/// A live stream to start.
struct Wanted {
    origin: Origin,
    window: f64,
    shape: Shape,
    low_power: bool,
    channel: Option<ChannelKind>,
    /// The module asked for the picture to be copied.
    asked: bool,
    /// The place among the conversions taken for it beforehand.
    place: Option<wms_live::Slot>,
}

/// Whether a request is one for this file: anything the library's own engine, which makes a film's segments as they are
/// asked for, doesn't do.
pub(crate) fn is_live(b: &TranscodeRequest) -> bool {
    b.live.is_some()
        || b.stream.is_some()
        || b.feature.is_some()
        || (b.route.is_some() && b.media.is_none())
        || b.playout.len() > 1
        || b.playout.first().is_some_and(|e| e.slate.is_some())
}

/// The kind of channel a request plays, if it's one. Whatever comes in live from outside the libraries counts as one
/// from a tuner: a limit holds for a stream that can't be told from television.
fn channel_of(b: &TranscodeRequest) -> Option<ChannelKind> {
    // With media, a route is where an item's bytes are, not a channel.
    if b.stream.is_some() || b.feature.is_some() || (b.route.is_some() && b.media.is_none()) {
        Some(ChannelKind::Tuner)
    } else {
        (!b.playout.is_empty()).then_some(ChannelKind::Library)
    }
}

fn denied(why: String, fix: &str) -> Problem {
    Problem::new(403, "WM2003", "The module may not do this", why).fix(fix)
}

fn channel_off() -> Problem {
    Problem::new(403, "WM4013", "That kind of play is off", "these channels are off for this person")
}

/// A shared copy of the caller, for work that goes on after the call.
fn keep(c: &Call) -> Call {
    Call::of(c.claims.clone(), c.came())
}

impl Inner {
    /// The live engine, once the server gave its FFmpeg.
    pub(crate) fn engine(&self) -> Result<&wms_live::Engine, Problem> {
        self.live.get().ok_or_else(|| Problem::not_answered("transcode"))
    }

    /// `transcode` of something live.
    pub(crate) async fn go_live(&self, c: &Call, b: TranscodeRequest) -> Result<TranscodeStream, Problem> {
        let recording = b.output.as_ref().is_some_and(|o| o.format == TranscodeOutputFormat::Mpegts);
        if b.still == Some(true) {
            return Err(mismatch(
                "still is one picture of an item or a disc: not with live, playout, stream or feature",
            ));
        }
        if b.media.is_some() && (b.item.is_none() || b.title.is_some()) {
            return Err(mismatch("media goes with item, and not with title"));
        }
        if let Some(l) = &b.live
            && !(1.0..=MOST_WINDOW).contains(&l.window)
        {
            return Err(mismatch("live.window is 1 to 21600 seconds (6 hours)"));
        }
        if recording && ((b.stream.is_none() && b.feature.is_none()) || b.live.is_some()) {
            return Err(mismatch(
                "mpegts records a stream or feature source to a file: give stream or feature, and not live",
            ));
        }
        if !recording {
            let other = |o: &witty_api::host::TranscodeOutput| {
                o.format != TranscodeOutputFormat::Hls || o.to.as_deref().is_some_and(|t| t != "stream")
            };
            if b.output.as_ref().is_some_and(other) || b.profile == TranscodeRequestProfile::AudioFile {
                return Err(mismatch("live is a playlist: output hls to stream, and no audio file"));
            }
        }
        match b.hdr {
            Some(TranscodeRequestHdr::Keep) if !recording => {
                return Err(not_offered("hdr keep: a live picture is made in the normal range"));
            }
            Some(TranscodeRequestHdr::Normal) if recording => {
                return Err(not_offered("hdr normal: a recording is what came, as it came"));
            }
            _ => {}
        }
        if recording && b.warm == Some(true) {
            return Err(mismatch("warm is for a stream"));
        }
        let sound = b.profile == TranscodeRequestProfile::AudioHls;
        let convert = b.copy_video == Some(false);
        let asked = b.copy_video == Some(true);
        let shape = Shape { max_height: height(b.max_height)?, sound, convert, ..Shape::default() };
        // Before a tuner is opened for them: a channel their limits leave out, to watch or to record.
        let channel = channel_of(&b);
        if let (Some(channel), Some(person)) = (channel, &c.person)
            && !self.server().await?.channel_allowed(account(&person.id)?, channel).await?
        {
            return Err(channel_off());
        }
        // Nor for one whose screen time is up: the same answer as for a film. A recording is nobody's watching.
        if !recording && let Some(person) = &c.person {
            self.server().await?.time_left(account(&person.id)?).await?;
        }
        // What is certain to be converted is refused at once when there is no room; the rest once it turns out to need it.
        let pieces = b.stream.is_none() && b.feature.is_none() && (b.route.is_none() || b.media.is_some());
        let place = if !recording && !sound && (convert || pieces) {
            let place = self.transcoding()?.sessions.slot(wms_play::hls::Load::default()).ok_or_else(busy)?;
            Some(Box::new(place) as wms_live::Slot)
        } else {
            None
        };
        let to = if recording { Some(self.recording_file(c, &b).await?) } else { None };
        let title = Arc::new(Mutex::new(self.title_of(c, b.item.as_deref()).await));
        let shown = Shown::default();
        let mut broke = None;
        let origin = self.origin(c, &b, &title, &shown, &mut broke).await?;
        self.forget_ended();
        match to {
            Some(to) => self.record(c, origin, to, asked),
            None => {
                let window = b.live.as_ref().map_or(MOST_WINDOW, |l| l.window);
                let wanted =
                    Wanted { origin, window, shape, low_power: b.low_power == Some(true), channel, asked, place };
                let made = self.show(c, wanted, (title, shown))?;
                if let (Some(broke), Some(id), Some(me)) = (broke, &made.session, self.me.upgrade()) {
                    me.watch_broken(id.clone(), broke);
                }
                Ok(made)
            }
        }
    }

    /// Where a request's stream comes from.
    async fn origin(
        &self,
        c: &Call,
        b: &TranscodeRequest,
        title: &Title,
        shown: &Shown,
        broke: &mut Option<Broke>,
    ) -> Result<Origin, Problem> {
        if let Some(s) = &b.stream {
            let home = self.reach(c, &s.url)?;
            let url = s.url.parse().map_err(|_| mismatch("stream.url isn't an address"))?;
            return wms_live::open_address(url, home).await.map_err(|why| match why {
                End::Refused => {
                    Problem::new(422, "WM3002", "That isn't a stream", "the address gives neither HLS nor MPEG-TS")
                }
                _ => Problem::new(502, "WM3005", "No answer", "the stream's server can't be reached"),
            });
        }
        let (mut route, by) = if let Some(f) = &b.feature {
            self.feature_route(c, &f.name, &f.route)?
        } else if let Some(r) = b.route.as_ref().filter(|_| b.media.is_none()) {
            self.own_route(c, r)?
        } else {
            return self.pieces(c, b, title, shown, broke).await;
        };
        if let Some(person) = self.person_now(c).await?
            && !self.part_allowed(&by.part, &person)
        {
            return Err(guard::refused(Want::Operation(&by.op)));
        }
        // Whoever watches is asked about this route for as long as the stream goes on, so another module that comes to
        // provide the feature doesn't take its place. A recording is nobody's to watch.
        if b.output.as_ref().is_none_or(|o| o.format != TranscodeOutputFormat::Mpegts) {
            route.of = Of::Module(by.module);
        }
        shown.lock().unwrap_or_else(PoisonError::into_inner).parts.push(by.part);
        Ok(Origin::Transport(Arc::new(route)))
    }

    /// The playout of a request: its list, or its one item.
    async fn pieces(
        &self,
        c: &Call,
        b: &TranscodeRequest,
        title: &Title,
        shown: &Shown,
        broke: &mut Option<Broke>,
    ) -> Result<Origin, Problem> {
        let mut whole = None;
        let mut lists = Vec::new();
        let mut feeds = Vec::new();
        let list = if let Some(input) = &b.input {
            whole = Some(self.own_file(c, input, b).await?);
            vec![PlayoutEntry::default()]
        } else if let Some(media) = &b.media {
            let (piece, also) = self.disc_piece(c, b, media).await?;
            // The last one is the first stream's.
            *broke = also.feeds.last().map(|f: &Feed| f.source.watch());
            shown.lock().unwrap_or_else(PoisonError::into_inner).parts.extend(also.parts);
            (whole, lists, feeds) = (Some(piece), also.lists, also.feeds);
            shown.lock().unwrap_or_else(PoisonError::into_inner).next(b.item.as_deref());
            vec![PlayoutEntry::default()]
        } else if b.playout.is_empty() {
            let start = b.start.unwrap_or(0.0);
            vec![PlayoutEntry {
                item: b.item.clone(),
                file: self.which_file(c, b).await?,
                from: b.start,
                to: b.length.map(|l| start + l),
                title: b.title,
                ..PlayoutEntry::default()
            }]
        } else {
            b.playout.clone()
        };
        if list.len() > MOST_PLAYOUT {
            return Err(mismatch(format!("playout has more than {MOST_PLAYOUT} entries")));
        }
        if whole.is_none() {
            for (n, e) in list.iter().enumerate() {
                check_entry(n, e)?;
            }
        }
        let root = self.transcoding()?.sessions.config().root.clone();
        let playing = Playing {
            inner: self.me.clone(),
            call: keep(c),
            list,
            dir: root.join(format!("{}-lists", session_id())),
            made: Mutex::new(lists),
            first: Mutex::default(),
            deinterlace: b.deinterlace == Some(true),
            title: title.clone(),
            shown: shown.clone(),
            _feeds: feeds,
        };
        // What is on now is found before the answer, so the module hears at once when it can't be played.
        let first = match whole {
            Some(p) => Ok(p),
            None => playing.find(0).await,
        };
        match first {
            Ok(p) => *playing.first.lock().unwrap_or_else(PoisonError::into_inner) = Some(p),
            Err(p) if playing.list.len() == 1 => return Err(p),
            Err(_) => {}
        }
        Ok(Origin::Playout(Arc::new(playing)))
    }

    /// A disc stream the module described, played from `start` for the length asked for, or to its end, and the folder
    /// of its lists.
    async fn disc_piece(&self, c: &Call, b: &TranscodeRequest, media: &DiscMedia) -> Result<(Piece, Also), Problem> {
        check_disc_choices(b)?;
        let ask = DiscAsk::of(media, b)?;
        let start = b.start.or(media.start_sec).unwrap_or(0.0);
        let length = b.length.unwrap_or(0.0);
        if !(start >= 0.0 && start.is_finite()) || b.length.is_some_and(|l| !(l > 0.0 && l.is_finite())) {
            return Err(mismatch("start is 0 or more, and length more than 0"));
        }
        let item = b.item.as_deref().unwrap_or_default();
        // A route of the module's own in place of files.
        let mut s = match &b.route {
            Some(route) => {
                if b.file.is_some() {
                    return Err(mismatch("give exactly one of input, file or media.route"));
                }
                let me = self.me.upgrade().ok_or_else(|| none("the server"))?;
                me.route_source(c, item, &ask, route, start, length).await?
            }
            None => self.disc_source(&self.found(c, item).await?, &ask, start, length)?,
        };
        if let Err(e) = self.add_second(c, b, item, &mut s).await {
            if let Some(d) = &s.lists {
                let _ = std::fs::remove_dir_all(d);
            }
            s.also.clear();
            return Err(e);
        }
        let over = Over { subtitle: s.disc.subtitle, second: s.second, ..Over::default() };
        let what = What::File {
            input: s.input,
            start: s.start,
            deinterlace: s.deinterlace || b.deinterlace == Some(true),
            aspect: s.disc.aspect,
            over: Box::new(over),
        };
        let mut also = s.also;
        also.parts.extend(s.part);
        also.lists.extend(s.lists);
        also.feeds.extend(s.feed);
        Ok((Piece { what, length: s.length, squeeze: None }, also))
    }

    /// A file of the module's data folder, played from `start` for the length asked for, or to its end.
    async fn own_file(&self, c: &Call, input: &str, b: &TranscodeRequest) -> Result<Piece, Problem> {
        let (start, length) = (b.start.unwrap_or(0.0), b.length);
        if !(start >= 0.0 && start.is_finite()) || length.is_some_and(|l| !(l > 0.0 && l.is_finite())) {
            return Err(mismatch("start is 0 or more, and length more than 0"));
        }
        let path = self.data.join(&c.module).join(relative(input, "input")?);
        if !path.is_file() {
            return Err(none(&format!("the file {input} in the data folder")));
        }
        let checked = wms_guard::check(&path, None)
            .map_err(|r| Problem::new(403, "DISC403", "This media is copy-protected", r.message()))?;
        let info = self.transcoding()?.tools.probe(&path).await.map_err(|error| {
            tracing::info!(module = c.module, %error, "a module's file can't be read");
            Problem::new(422, "WM3002", "The file can't be read", input.to_owned())
        })?;
        let left = info.duration_ms.filter(|d| *d > 0).map(|d| d as f64 / 1000.0 - start);
        let length = match (length, left) {
            (_, Some(l)) if l <= 0.0 => None,
            (Some(asked), Some(l)) => Some(asked.min(l)),
            (asked, l) => asked.or(l),
        };
        let length = length.ok_or_else(|| {
            Problem::new(422, "WM3002", "Nothing is left to play", "start is at or past the end, or give length")
        })?;
        let what = What::File {
            input: Input::file(checked),
            start,
            deinterlace: b.deinterlace == Some(true),
            aspect: None,
            over: Box::default(),
        };
        Ok(Piece { what, length, squeeze: None })
    }

    /// The index of the item's file a request names, by its index or its path.
    async fn which_file(&self, c: &Call, b: &TranscodeRequest) -> Result<Option<i64>, Problem> {
        match (&b.file, &b.item) {
            (None | Some(Value::Null), _) => Ok(None),
            (Some(Value::Number(n)), _) => n.as_i64().map(Some).ok_or_else(|| mismatch("file is an index")),
            (Some(Value::String(p)), Some(item)) => {
                relative(p, "file")?;
                let found = self.library("an item")?.item(item, c.person.as_ref()).await?;
                let found = found.ok_or_else(|| none(&format!("the item {item}")))?;
                let i = found.item.files.iter().position(|f| f.path == *p);
                let i = i.ok_or_else(|| none(&format!("the file {p}")))?;
                Ok(i64::try_from(i).ok())
            }
            _ => Err(mismatch("file is an index or a relative path, and goes with item")),
        }
    }

    /// Whether the module may reach an address, and whether that leads to the home network.
    fn reach(&self, c: &Call, url: &str) -> Result<bool, Problem> {
        let no = |why: &str| {
            Problem::new(403, "WM4011", "The host won't take in that stream", why.to_owned())
                .fix("Ask for network with the stream's host in hosts, or network.listen.lan for one on this network.")
        };
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(mismatch("stream.url must be an http or https address"));
        }
        let uri: axum::http::Uri = url.parse().map_err(|_| mismatch("stream.url isn't an address"))?;
        if uri.authority().is_some_and(|a| a.as_str().contains('@')) {
            return Err(no("an address with a name and password in it"));
        }
        let host = uri.host().unwrap_or_default().trim_matches(['[', ']']).trim_end_matches('.').to_lowercase();
        if host.is_empty() {
            return Err(mismatch("stream.url has no host"));
        }
        let m = self.running(&c.module)?;
        let has = |cap: &str| c.capabilities.iter().any(|x| x == cap);
        let network = m.manifest.permission("network").filter(|_| has("network"));
        let any = network.is_some_and(|p| p.any);
        let home = host == "localhost"
            || host.ends_with(".localhost")
            || host.ends_with(".local")
            || host.parse::<IpAddr>().is_ok_and(|ip| match ip.to_canonical() {
                IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified(),
                IpAddr::V6(a) => {
                    a.is_loopback() || a.is_unspecified() || a.is_unique_local() || a.is_unicast_link_local()
                }
            });
        if home {
            let may = has("network.listen.lan") || any;
            return may.then_some(true).ok_or_else(|| no("that is on this computer or its network"));
        }
        let listed = network.is_some_and(|p| {
            p.hosts.iter().any(|h| match h.strip_prefix("*.") {
                Some(end) => host.strip_suffix(end).is_some_and(|x| x.len() > 1 && x.ends_with('.')),
                None => *h == host,
            })
        });
        // The stream's client checks where the name leads when it connects: a public name can't lead home.
        (any || listed).then_some(false).ok_or_else(|| no("it isn't one of the hosts the module may reach"))
    }

    pub(crate) fn running(&self, module: &str) -> Result<Arc<crate::Running>, Problem> {
        let all = self.running.read().unwrap_or_else(PoisonError::into_inner);
        all.get(module)
            .cloned()
            .ok_or_else(|| Problem::new(503, "WM5004", "The module is off", format!("{module} is off")))
    }

    /// A route of the module that provides a feature, and which it is.
    fn feature_route(&self, c: &Call, name: &str, route: &str) -> Result<(Route, Provider), Problem> {
        let bad = !route.starts_with('/')
            || route.len() > 512
            || route.contains(['?', '#', '\\'])
            || route.chars().any(|c| c.is_control() || c.is_whitespace())
            || crate::routes::climbs(route);
        if bad {
            return Err(mismatch(
                "feature.route starts with / and is at most 512 characters, with no query and no .. segment",
            ));
        }
        let m = self.running(&c.module)?;
        if !m.manifest.uses.iter().any(|u| u.name == name) || !c.capabilities.iter().any(|x| x == "features.use") {
            return Err(denied(
                format!("reading a route of {name} needs it in uses, and the capability features.use"),
                "List the feature in witty.json's uses, and ask for features.use in permissions.",
            ));
        }
        let of = Of::Feature(name.to_owned());
        let r = Route { inner: self.me.clone(), of, path: route.to_owned() };
        let by = r.provider(self);
        let by = by.ok_or_else(|| none(&format!("a module that provides {name}, with the route {route}")))?;
        Ok((r, by))
    }

    /// One of the module's own routes.
    pub(crate) fn own_route(&self, c: &Call, r: &RouteSource) -> Result<(Route, Provider), Problem> {
        let m = self.running(&c.module)?;
        let routes = m.routes.as_ref().ok_or_else(|| mismatch("route: the module has no routes"))?;
        let op = routes.named(&r.operation_id).ok_or_else(|| none(&format!("the route {}", r.operation_id)))?;
        if op.method != "GET" {
            return Err(mismatch(format!("route {} isn't a GET route", op.id)));
        }
        let mut path = op.path.clone();
        for (k, v) in &r.path {
            let hole = format!("{{{k}}}");
            if !path.contains(&hole) {
                return Err(mismatch(format!("route {} has no path parameter {k}", op.id)));
            }
            path = path.replace(&hole, &escaped(v));
        }
        if let Some((_, rest)) = path.split_once('{') {
            return Err(mismatch(format!(
                "route.path needs a value for {}",
                rest.split('}').next().unwrap_or_default()
            )));
        }
        if crate::routes::climbs(&path) {
            return Err(mismatch("route.path has a step up in it"));
        }
        let query: Vec<String> = r.query.iter().map(|(k, v)| format!("{}={}", escaped(k), escaped(v))).collect();
        if !query.is_empty() {
            path = format!("{path}?{}", query.join("&"));
        }
        let route = Route { inner: self.me.clone(), of: Of::Module(c.module.clone()), path };
        let by = route.provider(self).ok_or_else(|| none(&format!("the route {}", r.operation_id)))?;
        Ok((route, by))
    }

    /// Starts a stream apps can play.
    fn show(&self, c: &Call, wanted: Wanted, (title, shown): (Title, Shown)) -> Result<TranscodeStream, Problem> {
        let Wanted { origin, window, shape, low_power, channel, asked, place } = wanted;
        let engine = self.engine()?;
        let id = session_id();
        let bound = vec![Self::bound(c)?];
        {
            let mut s = shown.lock().unwrap_or_else(PoisonError::into_inner);
            (s.id, s.window) = (id.clone(), std::time::Duration::from_secs_f64(window.max(LEAST_WINDOW)));
        }
        let (module, kind) = (c.module.clone(), Kind::Live);
        let owned =
            Owned { module, bound, lists: None, feed: None, also: Also::default(), kind, channel, title, shown };
        self.transcodes.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone(), owned);
        let (inner, ended) = (self.me.clone(), id.clone());
        let on_end = Box::new(move |why: End| {
            let Some(inner) = inner.upgrade() else { return };
            // One that played to its end can still be watched; any other is gone.
            let module = {
                let mut all = inner.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
                let module = all.get(&ended).map(|o| o.module.clone());
                if why != End::Done {
                    all.remove(&ended);
                }
                module
            };
            // A module that ended it itself was told then.
            if let Some(module) = module {
                inner.tell_ended(&module, &ended, why.word());
            }
        });
        if !engine.start(Start { id: id.clone(), origin, window, shape, low_power, place, on_end }) {
            self.transcodes.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
            return Err(Problem::new(
                503,
                "WM3005",
                "Too much at once",
                "this server plays as many live streams as it can",
            ));
        }
        tracing::info!(module = c.module, session = id, "a module's live stream started");
        let copied = asked.then_some(false);
        Ok(TranscodeStream {
            url: format!("{SERVED_AT}/{id}/{PLAYLIST}"),
            session: Some(id),
            video_copied: copied,
            // Each stretch is looked at as it comes, long after this answer.
            video_not_copied: copied.map(|_| "only the parts every player can show are copied".into()),
        })
    }

    pub(crate) fn tell_ended(&self, module: &str, session: &str, why: &str) {
        let ended = json!({ "session": session, "reason": why });
        self.tell(module, witty_api::host::events::TRANSCODE_ENDED, ended);
    }

    // -------------------------------------------------------------------------------------------------- recordings

    /// The file a recording goes to: in the module's data folder, or in the folder an administrator picked for it.
    async fn recording_file(&self, c: &Call, b: &TranscodeRequest) -> Result<RecordTo, Problem> {
        let o = b.output.clone().unwrap_or_default();
        if o.sample_rate.is_some() || o.bits.is_some() || o.channels.is_some() {
            return Err(mismatch("sampleRate, bits and channels are for the audio formats"));
        }
        let append = o.append == Some(true);
        let to = o.to.as_deref().unwrap_or("stream");
        if append && to.starts_with("data:") {
            return Err(mismatch(
                "append goes on at the end of a recording: mpegts to folder:<setting>/<relative path>",
            ));
        }
        let path =
            self.output_file(c, to, "a recording goes to a file: data:<path> or folder:<setting>/<path>").await?;
        if append && !path.is_file() {
            return Err(none("the file to append to"));
        }
        if !append && path.exists() {
            return Err(Problem::new(409, "WM4002", "It is there already", "a recording never writes over a file"));
        }
        if let Some(folder) = path.parent() {
            tokio::fs::create_dir_all(folder)
                .await
                .map_err(|e| Problem::new(422, "WM3002", "The folder can't be written", e.kind().to_string()))?;
        }
        Ok(RecordTo { path, append })
    }

    fn record(&self, c: &Call, origin: Origin, to: RecordTo, asked: bool) -> Result<TranscodeStream, Problem> {
        let tools = self.transcoding()?.tools.clone();
        let id = session_id();
        let (stop, stopped) = watch::channel(false);
        let (over, done) = watch::channel(false);
        let kind = Kind::Recording { stop, done };
        let (module, title, shown) = (c.module.clone(), Title::default(), Shown::default());
        let owned = Owned {
            module,
            bound: Vec::new(),
            lists: None,
            feed: None,
            also: Also::default(),
            kind,
            channel: None,
            title,
            shown,
        };
        self.transcodes.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone(), owned);
        let (inner, ended) = (self.me.clone(), id.clone());
        tracing::info!(module = c.module, session = id, "a module's recording started");
        tokio::spawn(async move {
            let why = wms_live::record(&tools, origin, &to, stopped).await;
            tracing::info!(session = ended, why = why.word(), "a module's recording ended");
            if let Some(inner) = inner.upgrade() {
                let owned = inner.transcodes.lock().unwrap_or_else(PoisonError::into_inner).remove(&ended);
                if let Some(o) = owned {
                    inner.tell_ended(&o.module, &ended, why.word());
                }
            }
            over.send_replace(true);
        });
        // A recording is what came, as it came.
        Ok(TranscodeStream {
            url: String::new(),
            session: Some(id),
            video_copied: asked.then_some(true),
            video_not_copied: None,
        })
    }

    // ------------------------------------------------------------------------------------------------ while it runs

    /// `changeTranscode`: new limits for a stream of the module's own. A person the call acts for may watch the
    /// stream from now on, when their limits let them have what is in it, as if they had started it. Says whether they
    /// are new to it.
    pub(crate) async fn change_transcode(&self, c: &Call, id: &str, b: &TranscodeLimits) -> Result<bool, Problem> {
        if b.max_height.is_none() && b.max_kbps.is_none() {
            return Err(mismatch("give maxHeight, maxKbps or both"));
        }
        if b.max_kbps.is_some_and(|k| !(100..=200_000).contains(&k)) {
            return Err(mismatch("maxKbps is 100 to 200000"));
        }
        // The tallest there is is no limit: a stream without one stays as it is.
        let limits = Limits {
            max_height: height(b.max_height)?.filter(|h| *h < 4320),
            max_kbps: b.max_kbps.and_then(|k| u32::try_from(k).ok()),
            ..Limits::default()
        };
        let gone = || none(&format!("the session {id}"));
        let who = Self::bound(c)?;
        let (shown, channel, joins) = {
            let all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
            let o = all.get(id).filter(|o| o.module == c.module).ok_or_else(gone)?;
            let joins = matches!(who, Bound::Person { session: Some(_), .. }) && !o.bound.contains(&who);
            (o.shown.clone(), o.channel, joins)
        };
        let now = || shown.lock().unwrap_or_else(PoisonError::into_inner).items();
        let mut seen = now();
        if joins {
            self.may_join(c, channel).await?;
        }
        let film = loop {
            if joins {
                let person = self.person_now(c).await?;
                let person = person.ok_or_else(gone)?;
                if !self.shown_allowed(&shown, &person).await {
                    let why = "their limits leave out something that is in this stream now";
                    return Err(Problem::new(403, "WM2003", "Not for this person", why));
                }
            }
            let mut all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
            let o = all.get_mut(id).filter(|o| o.module == c.module).ok_or_else(gone)?;
            let film = match o.kind {
                Kind::Film => true,
                Kind::Live => false,
                Kind::Still { .. } | Kind::Recording { .. } => {
                    return Err(mismatch("a recording or a still has no picture size or bitrate to change"));
                }
            };
            // Something else came on while they were asked about: it is asked about too.
            let next = now();
            if joins && next != seen {
                seen = next;
                continue;
            }
            if film {
                self.change_film(id, b)?;
            }
            if joins {
                o.bound.push(who);
            }
            break film;
        };
        if film || self.engine()?.change(id, limits) { Ok(joins) } else { Err(gone()) }
    }

    /// Whether someone may start watching now, as when a stream is started for them: its kind of channel, and their
    /// screen time.
    async fn may_join(&self, c: &Call, channel: Option<ChannelKind>) -> Result<(), Problem> {
        let Some(person) = &c.person else { return Ok(()) };
        let (server, id) = (self.server().await?, account(&person.id)?);
        if let Some(channel) = channel
            && !server.channel_allowed(id, channel).await?
        {
            return Err(channel_off());
        }
        server.time_left(id).await
    }

    /// New limits for a film's stream: it is made anew from here on, under the same addresses.
    fn change_film(&self, id: &str, b: &TranscodeLimits) -> Result<(), Problem> {
        let sessions = &self.transcoding()?.sessions;
        let gone = || none(&format!("the session {id}"));
        let mut spec = sessions.get(id).ok_or_else(gone)?.spec().clone();
        if spec.no_video {
            return Err(mismatch("a stream of sound has no picture size or bitrate to change"));
        }
        if spec.copy_video {
            // A copy's segments begin at its own keyframes, so what a player has can't go on with converted ones.
            let fits = b.max_kbps.is_none()
                && b.max_height
                    .and_then(|h| u32::try_from(h).ok())
                    .is_none_or(|h| spec.height.is_some_and(|now| h >= now));
            return if fits { Ok(()) } else { Err(fixed("its picture is passed through as it is")) };
        }
        if let Some(h) = b.max_height {
            spec.max_height = u32::try_from(h).ok().filter(|h| *h < 4320);
        }
        if let Some(kbps) = b.max_kbps {
            spec.video_bitrate = Some(format!("{kbps}k"));
            spec.quality.capped = true;
        }
        sessions.cap_for_machine(&mut spec);
        sessions.replace(spec).map_err(|_| gone())
    }

    /// Forgets the streams that have been watched to their end.
    fn forget_ended(&self) {
        let Some(engine) = self.live.get() else { return };
        let mut all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|id, o| !matches!(o.kind, Kind::Live) || engine.get(id).is_some());
    }

    /// The playlist or a file of a live stream.
    pub(crate) async fn live_file(&self, id: &str, name: &str) -> Result<crate::Served, Problem> {
        let s = self.engine()?.get(id).ok_or_else(|| none("the stream"))?;
        let listed = |made: Result<String, NotYet>| {
            made.map(crate::Served::Playlist).map_err(|e| match e {
                NotYet::Starting => Problem::new(503, "WM3005", "Not ready yet", e.to_string()),
                NotYet::Over => none("the stream"),
            })
        };
        if name == PLAYLIST {
            let made = s.playlist().await;
            // With a choice of sound the picture has none of its own: whoever asks here is given the list of both.
            if made.is_ok() && s.sound_apart() {
                return listed(s.master(None).await);
            }
            return listed(made);
        }
        // The picture's playlist, as that list names it.
        if name == "v.m3u8" {
            return listed(s.playlist().await);
        }
        // The same stream with its sound tracks and subtitles named, for a player that lets a person choose;
        // `master-<language>.m3u8` also offers that language before anything has had it.
        if name == MASTER {
            return listed(s.master(None).await);
        }
        if let Some(wanted) = name.strip_prefix("master-").and_then(|n| n.strip_suffix(".m3u8")) {
            return listed(s.master(Some(wanted)).await);
        }
        if let Some(made) = s.track(name).await {
            return listed(made);
        }
        if name == WORK {
            return Ok(crate::Served::Work(s.making()));
        }
        s.file(name).map(crate::Served::File).ok_or_else(|| none("the file"))
    }
}

/// The most subtitle files read for one programme, and the largest.
const MOST_BESIDE: usize = 8;
const LARGEST_BESIDE: u64 = 4 << 20;

/// The subtitle files beside an item's file, as words to lay out on a channel's clock. Ones for foreign parts alone
/// come last, and one that can't be read is left out: the programme plays without it.
async fn beside(library: &dyn crate::Library, item: &str, file: Option<i64>) -> Vec<Beside> {
    let Ok(Some(found)) = library.item(item, None).await else { return Vec::new() };
    let file = file.and_then(|f| usize::try_from(f).ok()).unwrap_or(0);
    let Some(place) = found.places.get(file).filter(|p| p.offset == 0).cloned() else { return Vec::new() };
    let read = move || {
        let mut files = find_subtitles(&RealFs, &place.path);
        files.retain(|f| subtitles::reads_itself(f.format));
        files.sort_by_key(|f| f.forced);
        files
            .into_iter()
            .filter(|f| std::fs::metadata(&f.path).is_ok_and(|m| m.is_file() && m.len() <= LARGEST_BESIDE))
            .take(MOST_BESIDE)
            .filter_map(|f| {
                let vtt = subtitles::convert(f.format, &std::fs::read(&f.path).ok()?).ok()?;
                Some(Beside { language: f.language, vtt })
            })
            .collect()
    };
    tokio::task::spawn_blocking(read).await.unwrap_or_default()
}

fn height(h: Option<i64>) -> Result<Option<u32>, Problem> {
    match h {
        None => Ok(None),
        Some(h) if (144..=4320).contains(&h) => Ok(u32::try_from(h).ok()),
        Some(_) => Err(mismatch("maxHeight is 144 to 4320")),
    }
}

/// A value for a part of an address.
fn escaped(v: &str) -> String {
    v.bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'~' => char::from(b).to_string(),
            // A dot too: a value of two dots is not a step up.
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// What an entry's end credits make room for.
fn squeezed_for(e: &PlayoutEntry) -> Option<&SlateNext> {
    e.squeeze.as_ref().map(|s| &s.next)
}

/// How long before its end a programme with no mark for its credits says what comes next, seconds.
const STRIP: f64 = 20.0;
/// The least of the credits the picture shrinks for, seconds.
const LEAST_CREDITS: f64 = 5.0;

/// When what comes next is said, in seconds into a piece that begins `from` seconds into its title and lasts `length`;
/// and whether as a strip. The picture shrinks only over credits that are `marked`, and no longer than they are.
fn stretch(marked: Option<(f64, f64)>, from: f64, length: f64) -> (f64, f64, bool) {
    if let Some((start, end)) = marked {
        let (a, b) = ((start - from).max(0.0), (end - from).min(length));
        if b - a >= LEAST_CREDITS {
            return (a, b, false);
        }
    }
    ((length - STRIP).max(0.0), length, true)
}

/// Checks what is said of what comes next.
fn check_next(n: usize, next: &SlateNext) -> Result<(), Problem> {
    if next.title.trim().is_empty() || next.title.chars().count() > MOST_TEXT {
        return Err(mismatch(format!("playout[{n}] has a next title that isn't 1 to 200 characters")));
    }
    next.image.as_deref().map_or(Ok(()), |i| relative(i, "next.image").map(|_| ()))
}

/// Checks what an entry says, before anything of it is opened.
fn check_entry(n: usize, e: &PlayoutEntry) -> Result<(), Problem> {
    let at = |why: &str| mismatch(format!("playout[{n}] {why}"));
    let squeeze = squeezed_for(e);
    if e.slate.is_some() && squeeze.is_some() {
        return Err(at("is a slate, which has no credits to squeeze"));
    }
    squeeze.map_or(Ok(()), |next| check_next(n, next))?;
    match (&e.item, &e.slate) {
        (Some(_), None) => {
            if e.seconds.is_some() {
                return Err(at("is an item, which has no seconds"));
            }
            let from = e.from.unwrap_or(0.0);
            if !(from >= 0.0 && from.is_finite()) || e.to.is_some_and(|t| t <= from || !t.is_finite()) {
                return Err(at("needs from of 0 or more, and to after it"));
            }
            Ok(())
        }
        (None, Some(s)) => {
            if e.file.is_some() || e.from.is_some() || e.to.is_some() || e.title.is_some() {
                return Err(at("is a slate, which has no file, from, to or title"));
            }
            if !e.seconds.is_some_and(|s| s > 0.0 && s <= MOST_SLATE) {
                return Err(at("is a slate, shown for more than 0 and at most 3600 seconds"));
            }
            let text = s.text.as_deref().unwrap_or("");
            if text.trim().is_empty() && s.image.is_none() && s.picture.is_none() {
                return Err(at("has a slate with neither text nor picture"));
            }
            if text.chars().count() > MOST_TEXT {
                return Err(at("has slate text of 1 to 200 characters"));
            }
            if let Some(image) = &s.image {
                relative(image, "slate.image")?;
            }
            s.next.as_ref().map_or(Ok(()), |next| check_next(n, next))
        }
        _ => Err(at("is an item or a slate, not both and not neither")),
    }
}

/// A playout list, whose entries are found one by one as they are due.
struct Playing {
    inner: Weak<Inner>,
    call: Call,
    list: Vec<PlayoutEntry>,
    /// Where the slates are drawn.
    dir: PathBuf,
    /// Folders made for it, which go with it.
    made: Mutex<Vec<PathBuf>>,
    /// The first entry, found before the module was answered.
    first: Mutex<Option<Piece>>,
    /// The request said its picture is interlaced.
    deinterlace: bool,
    /// What the stream is called now.
    title: Title,
    /// What is in it now.
    shown: Shown,
    /// What hands a module's own bytes to FFmpeg, for as long as the stream.
    _feeds: Vec<Feed>,
}

/// Says when a module's own bytes stop being usable.
type Broke = watch::Receiver<Option<Problem>>;

impl Drop for Playing {
    fn drop(&mut self) {
        let made = std::mem::take(self.made.get_mut().unwrap_or_else(PoisonError::into_inner));
        for d in made.iter().chain([&self.dir]) {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

impl Inner {
    /// The clock of whoever a call is made for: their zone and hours, or the server's.
    fn clock_of(&self, c: &Call) -> Clock {
        let came = c.came();
        let zone = crate::time_zone(self, c.person.as_ref(), came.zone.as_deref());
        let zone = zone.and_then(|z| TimeZone::get(&z).ok()).unwrap_or_else(wms_settings::clock::zone);
        // A request without the header (a player renewing its list) keeps the form the person last asked in.
        static SAID: Mutex<std::collections::BTreeMap<String, bool>> = Mutex::new(std::collections::BTreeMap::new());
        let h12 = c.person.as_ref().is_some_and(|p| {
            let mut said = SAID.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(form) = came.clock {
                said.insert(p.id.clone(), form == RequestContextClock::H12);
            }
            said.get(&p.id).copied().unwrap_or(false)
        });
        Clock { zone, h12 }
    }
}

impl Playing {
    async fn find(&self, n: usize) -> Result<Piece, Problem> {
        let e = &self.list[n];
        let inner = self.inner.upgrade().ok_or_else(|| none("the server"))?;
        // What was on leaves the stream, whatever becomes of this one.
        self.shown.lock().unwrap_or_else(PoisonError::into_inner).next(None);
        if let Some(s) = &e.slate {
            let what = match self.draw(&inner, n, s).await {
                Ok(p) => What::Still(p),
                Err(problem) => {
                    tracing::info!(module = self.call.module, %problem, "a slate can't be drawn; it stays dark");
                    What::Nothing
                }
            };
            return Ok(Piece { what, length: e.seconds.unwrap_or(0.0), squeeze: None });
        }
        let s = inner.playout_source(&self.call, e).await?;
        self.comes_on(&inner, e.item.as_deref()).await;
        let title = inner.title_of(&self.call, e.item.as_deref()).await;
        *self.title.lock().unwrap_or_else(PoisonError::into_inner) = title;
        self.made.lock().unwrap_or_else(PoisonError::into_inner).extend(s.lists);
        // As long as its place, even where the file turns out shorter: the schedule goes by the clock.
        let length = e.to.map_or(s.length, |t| t - e.from.unwrap_or(0.0));
        // Subtitle files lie beside a title's own file, not beside one inside a disc.
        let beside = match (&e.item, e.title, inner.library.get()) {
            (Some(item), None, Some(library)) => beside(library.as_ref(), item, e.file).await,
            _ => Vec::new(),
        };
        let what = What::File {
            input: s.input,
            start: s.start,
            deinterlace: s.deinterlace || self.deinterlace,
            aspect: s.disc.aspect,
            over: Box::new(Over { beside, ..Over::default() }),
        };
        let squeeze = match squeezed_for(e) {
            Some(next) => {
                // Marks are of the main feature, not of a disc's other title.
                let marked = match (&e.item, e.title, inner.library.get()) {
                    (Some(item), None, Some(library)) => library.credits(item).await.unwrap_or_else(|problem| {
                        tracing::info!(module = self.call.module, %problem, "where the credits are can't be read");
                        None
                    }),
                    _ => None,
                };
                let at = stretch(marked, e.from.unwrap_or(0.0), length);
                self.squeeze(&inner, n, next, at).await
            }
            None => None,
        };
        Ok(Piece { what, length, squeeze })
    }

    /// Notes what comes on, and from then on serves the stream only to those who may see it. The module may have started
    /// it with nobody behind it, and those who watch may have come long after.
    async fn comes_on(&self, inner: &Arc<Inner>, item: Option<&str>) {
        let Some(item) = item else { return };
        // Noted before anyone is asked about, so that whoever joins just now is held to it too.
        let id = {
            let mut s = self.shown.lock().unwrap_or_else(PoisonError::into_inner);
            s.next(Some(item));
            s.id.clone()
        };
        inner.show_only_to_those_allowed(&id, item).await;
    }

    /// What says what comes next, drawn, over the stretch [`stretch`] gave. None when it can't be drawn: the piece
    /// then runs as it is.
    async fn squeeze(
        &self,
        inner: &Inner,
        n: usize,
        next: &SlateNext,
        (from, to, strip): (f64, f64, bool),
    ) -> Option<Squeeze> {
        // A picture that can't be had is no reason to say nothing.
        let art = self.picture(inner, next.picture.as_deref(), next.image.as_deref()).await.unwrap_or_else(|problem| {
            tracing::info!(module = self.call.module, %problem, "the picture of what comes next isn't there");
            None
        });
        let (over, title) = (when(next, &inner.clock_of(&self.call)), next.title.clone());
        let (dir, card) = (self.dir.clone(), self.dir.join(format!("next-{n}.png")));
        let file = card.clone();
        let drawn = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            if strip { draw_strip(&over, &title, &file) } else { draw_card(&over, &title, art.as_deref(), &file) }
        });
        match drawn.await.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(()) => Some(Squeeze { card, from, to, strip }),
            Err(error) => {
                tracing::warn!(module = self.call.module, error, "what comes next can't be drawn beside the credits");
                None
            }
        }
    }

    /// The file of a picture: one the host keeps, by its id, or one in the module's data folder.
    async fn picture(&self, inner: &Inner, id: Option<&str>, image: Option<&str>) -> Result<Option<PathBuf>, Problem> {
        match (id, image) {
            // One the person can't see, or that isn't there, is left out: so is one that somebody watching can't.
            (Some(id), _) => {
                let item = id.rsplit_once('-').map_or(id, |(item, _)| item);
                let stream = self.shown.lock().unwrap_or_else(PoisonError::into_inner).id.clone();
                for account in inner.watching(&stream) {
                    if !inner.may_have(account, item).await {
                        return Ok(None);
                    }
                }
                Ok(inner.picture_file(&self.call, id).await.ok())
            }
            (None, Some(i)) => Ok(Some(inside(inner.data.join(&self.call.module), i, "image").await?)),
            _ => Ok(None),
        }
    }

    /// Draws a slate: the picture of what comes next behind its words, or the slate's own.
    async fn draw(&self, inner: &Inner, n: usize, s: &Slate) -> Result<PathBuf, Problem> {
        let mut under = None;
        let next = s.next.as_ref();
        for (id, image) in [next.map(|x| (&x.picture, &x.image)), Some((&s.picture, &s.image))].into_iter().flatten() {
            under = self.picture(inner, id.as_deref(), image.as_deref()).await?;
            if under.is_some() {
                break;
            }
        }
        let text = s.text.clone().unwrap_or_default();
        let words = match next {
            None => wms_pictures::Slate { over: String::new(), title: text, then: String::new() },
            Some(x) => {
                let clock = inner.clock_of(&self.call);
                let when = when(x, &clock);
                let over = if text.is_empty() { when } else { format!("{text} · {when}") };
                let then = after(&self.list, x)
                    .map_or_else(String::new, |(at, title)| format!("Then {} · {title}", clock.time(at)));
                wms_pictures::Slate { over, title: x.title.clone(), then }
            }
        };
        let (dir, file) = (self.dir.clone(), self.dir.join(format!("slate-{n}.jpg")));
        let to = file.clone();
        let drawn = tokio::task::spawn_blocking(move || {
            let under = under.and_then(|p| std::fs::File::open(p).ok());
            let under = under.and_then(|f| wms_pictures::decode(std::io::BufReader::new(f), MOST_PIXELS).ok());
            let jpeg = wms_pictures::render_slate(&words, under.as_ref()).map_err(|e| e.to_string())?;
            std::fs::create_dir_all(dir).and_then(|()| std::fs::write(to, jpeg)).map_err(|e| e.to_string())
        });
        match drawn.await {
            Ok(Ok(())) => Ok(file),
            Ok(Err(e)) => Err(failed("a slate couldn't be drawn", e)),
            Err(e) => Err(failed("a slate couldn't be drawn", e)),
        }
    }
}

/// When something comes: "Next · 20:30", or "Next" when nobody said.
fn when(next: &SlateNext, clock: &Clock) -> String {
    next.at.map_or_else(|| "Next".into(), |t| format!("Next · {}", clock.time(t)))
}

/// What the list names after `next`: the programme that starts soonest once it has started.
fn after<'a>(list: &'a [PlayoutEntry], next: &SlateNext) -> Option<(Timestamp, &'a str)> {
    let from = next.at?;
    list.iter()
        .filter_map(|e| e.slate.as_ref().and_then(|s| s.next.as_ref()).or_else(|| e.squeeze.as_ref().map(|q| &q.next)))
        .filter_map(|n| n.at.filter(|at| *at > from).map(|at| (at, n.title.as_str())))
        .min_by_key(|(at, _)| *at)
}

/// Breaks a title into at most `lines` lines of about `long` letters. A longer word stays whole.
fn in_lines(title: &str, long: usize, lines: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in title.split_whitespace() {
        match out.last_mut() {
            Some(l) if l.chars().count() + 1 + w.chars().count() <= long => {
                l.push(' ');
                l.push_str(w);
            }
            _ => out.push(w.to_owned()),
        }
    }
    out.truncate(lines);
    out
}

/// The size a slate draws a single line of words at, and the rows of the slate it stands in.
const DRAWN: f32 = 68.0;
const ROWS: (u32, u32) = (315, 405);

/// A slate that says `words`.
fn slate(words: &str) -> Result<image::DynamicImage, String> {
    let s = wms_pictures::Slate { over: String::new(), title: words.to_owned(), then: String::new() };
    let jpeg = wms_pictures::render_slate(&s, None).map_err(|e| e.to_string())?;
    wms_pictures::decode(std::io::Cursor::new(jpeg), MOST_PIXELS).map_err(|e| e.to_string())
}

/// A line cut out of its slate. One of very wide letters may have been broken in two there.
fn line(words: &str) -> Result<Option<image::DynamicImage>, String> {
    let drawn = slate(words)?;
    let lit = drawn.to_rgb8();
    let mut around = (u32::MAX, ROWS.0, 0, ROWS.1);
    for (x, y, _) in lit.enumerate_pixels().filter(|(_, _, p)| p.0[0] > 90) {
        around = (around.0.min(x), around.1.min(y), around.2.max(x + 1), around.3.max(y + 1));
    }
    let (x0, y0, x1, y1) = around;
    Ok((x0 < x1).then(|| drawn.crop_imm(x0, y0, x1 - x0, y1 - y0)))
}

/// Draws the strip that says what comes next over a picture: a small card low on the left, the rest clear.
fn draw_strip(over: &str, title: &str, to: &Path) -> Result<(), String> {
    /// The frame it is drawn for, its edge, the widest its words may be, and the air around them.
    const FRAME: (u32, u32) = (1280, 720);
    const EDGE: u32 = 64;
    const ROOM: u32 = 520;
    const AIR: u32 = 18;
    const GAP: u32 = 10;

    let dark = slate("")?.to_rgb8().get_pixel(0, 0).0;
    let mut parts = Vec::new();
    for (words, size) in [(over, 22.0), (in_lines(title, 34, 1).first().map_or("", String::as_str), 32.0)] {
        if let Some(l) = line(words)? {
            let scale = (size / DRAWN).min(ROOM as f32 / l.width().max(1) as f32);
            let fit = |n: u32| ((n as f32 * scale) as u32).max(1);
            parts.push(l.thumbnail_exact(fit(l.width()).min(ROOM), fit(l.height())).to_rgb8());
        }
    }
    let wide = parts.iter().map(image::RgbImage::width).max().unwrap_or(0) + 2 * AIR;
    let tall = parts.iter().map(|p| p.height() + GAP).sum::<u32>() + 2 * AIR - GAP.min(parts.len() as u32 * GAP);
    let top = FRAME.1.saturating_sub(tall + EDGE);
    let mut strip = image::RgbaImage::new(FRAME.0, FRAME.1);
    for y in top..(top + tall).min(FRAME.1) {
        for x in EDGE..(EDGE + wide).min(FRAME.0) {
            strip.put_pixel(x, y, image::Rgba([dark[0], dark[1], dark[2], 225]));
        }
    }
    let mut y0 = top + AIR;
    for part in &parts {
        for (x, y, p) in part.enumerate_pixels() {
            let (x, y) = (EDGE + AIR + x, y0 + y);
            if x < FRAME.0 && y < FRAME.1 && p.0[0] > dark[0].saturating_add(8) {
                strip.put_pixel(x, y, image::Rgba([p.0[0], p.0[1], p.0[2], 255]));
            }
        }
        y0 += part.height() + GAP;
    }
    strip.save(to).map_err(|e| e.to_string())
}

/// Draws the card that squeezed end credits stand on, as a PNG: a plain dark ground, and right of where the picture
/// comes to rest ([`wms_live::Shrink`]) the poster or logo of what comes next, when it comes, and its title. The words
/// are drawn as a slate's are, one line at a time.
fn draw_card(over: &str, title: &str, art: Option<&Path>, to: &Path) -> Result<(), String> {
    /// Where the words and the picture stand, and how wide they may be.
    const LEFT: u32 = 846;
    const ROOM: u32 = 394;
    /// The tallest a poster is.
    const ART: u32 = 330;
    const GAP: u32 = 26;
    /// The size of the small line and of the title.
    const SMALL: f32 = 26.0;
    const BIG: f32 = 38.0;

    let mut card = slate("")?.to_rgb8();
    let mut parts = Vec::new();
    let art = art.and_then(|p| std::fs::File::open(p).ok());
    let art = art.and_then(|f| wms_pictures::decode(std::io::BufReader::new(f), MOST_PIXELS).ok());
    if let Some(a) = art {
        parts.push((a.thumbnail(ROOM.min(a.width()), ART.min(a.height())), GAP));
    }
    let mut titles = Vec::new();
    for l in in_lines(title, 18, 3) {
        titles.extend(line(&l)?);
    }
    // One size for all of the title: the one its widest line fits in.
    let fits = |wide: u32, size: f32| (size / DRAWN).min(ROOM as f32 / wide.max(1) as f32);
    let big = fits(titles.iter().map(|l| l.width()).max().unwrap_or(0), BIG);
    let small = line(over)?;
    let small = small.map(|l| (fits(l.width(), SMALL), l, GAP / 4));
    for (scale, l, gap) in small.into_iter().chain(titles.into_iter().map(|l| (big, l, 0))) {
        let to = |n: u32| ((n as f32 * scale) as u32).max(1);
        parts.push((l.thumbnail_exact(to(l.width()).min(ROOM), to(l.height())), gap));
    }

    let tall: u32 = parts.iter().map(|(p, gap)| p.height() + gap).sum();
    let mut top = card.height().saturating_sub(tall) / 2;
    for (part, gap) in &parts {
        for (x, y, p) in part.to_rgba8().enumerate_pixels() {
            let (x, y) = (LEFT + x, top + y);
            if x < card.width() && y < card.height() {
                let under = card.get_pixel_mut(x, y);
                let solid = u16::from(p.0[3]);
                for (u, c) in under.0.iter_mut().zip(p.0) {
                    *u = ((u16::from(c) * solid + u16::from(*u) * (255 - solid)) / 255) as u8;
                }
            }
        }
        top += part.height() + gap;
    }
    card.save(to).map_err(|e| e.to_string())
}

/// How someone reads the time of day.
struct Clock {
    zone: TimeZone,
    h12: bool,
}

impl Clock {
    /// As 20:30, or 8:30 PM.
    fn time(&self, t: Timestamp) -> String {
        let form = if self.h12 { "%-I:%M %p" } else { "%H:%M" };
        t.to_zoned_datetime(self.zone.clone()).strftime(form).to_string()
    }
}

impl Pieces for Playing {
    fn length(&self, n: usize) -> Option<f64> {
        self.list.get(n).map(place)
    }

    fn piece(&self, n: usize) -> Fut<'_, Option<Piece>> {
        Box::pin(async move {
            let e = self.list.get(n)?;
            if n == 0
                && let Some(p) = self.first.lock().unwrap_or_else(PoisonError::into_inner).take()
            {
                return Some(p);
            }
            match self.find(n).await {
                Ok(p) => Some(p),
                Err(problem) => {
                    // It keeps its place in the schedule.
                    let length = place(e);
                    tracing::info!(module = self.call.module, entry = n, %problem, "an entry can't be played; it stays dark");
                    Some(Piece { what: What::Nothing, length, squeeze: None })
                }
            }
        })
    }
}

/// How long an entry's place in the schedule is, as the list alone says: nothing when it runs to its file's end.
fn place(e: &PlayoutEntry) -> f64 {
    e.to.map_or_else(|| e.seconds.unwrap_or(0.0), |t| t - e.from.unwrap_or(0.0))
}

/// Whose route is read.
enum Of {
    /// Whichever module provides a feature, now.
    Feature(String),
    /// The module's own.
    Module(String),
}

/// A route of a module's, read by the host itself as a transport stream.
pub(crate) struct Route {
    inner: Weak<Inner>,
    of: Of,
    pub(crate) path: String,
}

/// Whichever module answers a route.
pub(crate) struct Provider {
    module: String,
    running: Arc<crate::Running>,
    process: String,
    /// The route's operation, and the same as what a parental switch may turn off.
    op: String,
    part: Part,
}

impl Route {
    /// The module that answers.
    fn provider(&self, inner: &Inner) -> Option<Provider> {
        let path = self.path.split('?').next().unwrap_or_default();
        let answers = |id: &str, m: &Arc<crate::Running>| {
            let op = m.routes.as_ref()?.find("GET", path)?;
            let process = match witty_hostkit::routes::process(op) {
                "" => m.manifest.main().unwrap_or("main"),
                p => p,
            };
            Some(Provider {
                module: id.to_owned(),
                running: m.clone(),
                process: process.to_owned(),
                op: op.id.clone(),
                part: m.guards.keep(Want::Operation(&op.id)),
            })
        };
        let all = inner.running.read().unwrap_or_else(PoisonError::into_inner);
        match &self.of {
            Of::Module(id) => answers(id, all.get(id)?),
            Of::Feature(name) => all
                .iter()
                .filter(|(_, m)| m.manifest.provides.iter().any(|p| p.name == *name))
                .find_map(|(i, m)| answers(i, m)),
        }
    }

    async fn read(&self) -> Result<Bytestream, End> {
        let inner = self.inner.upgrade().ok_or(End::Stopped)?;
        let Provider { module: id, running: m, process, .. } = self.provider(&inner).ok_or(End::Unreachable)?;
        let lost = |problem: Problem| {
            tracing::info!(module = id, %problem, "a module's stream couldn't be read");
            End::Unreachable
        };
        let lease = m.processes.get(&process).ok_or(End::Unreachable)?.acquire().await.map_err(lost)?;
        // Nobody is behind it: the host reads for itself.
        let asked = asked(&inner, &id, &m, None, None, &process, ROUTE_TIME);
        let r = Request::get(&self.path).body(Body::empty()).map_err(|_| End::Refused)?;
        let a = witty_hostkit::routes::forward(lease, &asked, r).await.map_err(lost)?;
        match a.status().as_u16() {
            200 => Ok(Box::pin(futures_util::StreamExt::map(a.into_body().into_data_stream(), |b| {
                b.map_err(std::io::Error::other)
            }))),
            // A tuner module that knows the channel is encrypted says so.
            403 => Err(End::Encrypted),
            status => {
                tracing::info!(module = id, status, "a module's stream didn't open");
                Err(End::Unreachable)
            }
        }
    }
}

impl Open for Route {
    fn open(&self) -> Fut<'_, Result<Bytestream, End>> {
        Box::pin(self.read())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn next(title: &str) -> SlateNext {
        SlateNext { title: title.into(), ..SlateNext::default() }
    }

    #[test]
    fn a_time_of_day_is_said_in_the_persons_zone_and_hours() {
        let at: Timestamp = "2026-12-24T20:30:00Z".parse().unwrap();
        let zone = TimeZone::get("Europe/Berlin").unwrap();
        assert_eq!(Clock { zone: zone.clone(), h12: false }.time(at), "21:30");
        assert_eq!(Clock { zone, h12: true }.time(at), "9:30 PM");
    }

    #[test]
    fn a_title_is_broken_between_its_words() {
        assert_eq!(in_lines("The Paper Lantern Goes Out at Night", 18, 3), ["The Paper Lantern", "Goes Out at Night"]);
        assert_eq!(in_lines("  Extraordinarilylongword  a ", 18, 3), ["Extraordinarilylongword", "a"]);
        assert_eq!(in_lines(&"word ".repeat(40), 18, 3).len(), 3);
        assert!(in_lines(" ", 18, 3).is_empty());
    }

    #[test]
    fn the_picture_shrinks_only_over_marked_credits() {
        // Two hours, joined 36 minutes before the end, with no mark: nothing but a strip in the last 20 seconds.
        assert_eq!(stretch(None, 5040.0, 2160.0), (2140.0, 2160.0, true));
        // Marked credits, whatever the piece starts at, and no longer than they are.
        assert_eq!(stretch(Some((6900.0, 7100.0)), 5040.0, 2160.0), (1860.0, 2060.0, false));
        // Already in them.
        assert_eq!(stretch(Some((6900.0, 7200.0)), 7000.0, 200.0), (0.0, 200.0, false));
        // A part that ends before the credits begin.
        assert_eq!(stretch(Some((6900.0, 7200.0)), 0.0, 3000.0), (2980.0, 3000.0, true));
        assert_eq!(stretch(None, 0.0, 12.0), (0.0, 12.0, true));
    }

    #[test]
    fn what_comes_next_is_checked() {
        assert!(check_next(0, &next("A test pattern")).is_ok());
        assert!(check_next(0, &next(&"x".repeat(200))).is_ok());
        assert_eq!(check_next(0, &next(" ")).unwrap_err().code, "WM3002");
        assert_eq!(check_next(0, &next(&"x".repeat(201))).unwrap_err().code, "WM3002");
        for image in ["../x.png", "/etc/x.png", "a\\b.png", "c:x.png", ""] {
            let next = SlateNext { image: Some(image.into()), ..next("A test pattern") };
            assert_eq!(check_next(0, &next).unwrap_err().code, "WM4010", "{image}");
        }
    }

    #[tokio::test]
    async fn a_file_with_a_live_window_is_checked_before_it_is_played() {
        let dir = tempfile::tempdir().unwrap();
        let db = wms_db::Db::open(dir.path()).unwrap();
        let m = crate::Modules::open(db, dir.path(), "0.10.0-alpha").await.unwrap();
        // With nothing to convert with, every ask is turned away before its path is looked at.
        let Ok(tools) = wms_media::Tools::locate(wms_media::Locate::from_env()).await else {
            eprintln!("skipped: no FFmpeg here");
            return;
        };
        let sessions =
            wms_play::hls::Sessions::new(wms_play::hls::Config::new(tools.ffmpeg.clone(), dir.path().join("t")));
        m.set_transcoding(crate::Transcoding { tools, sessions }).unwrap();
        let call = || {
            let claims = witty_hostkit::token::Claims {
                module: "tv".into(),
                process: "main".into(),
                person: None,
                capabilities: vec!["transcode".into()],
            };
            Call::of(claims, crate::Came::default())
        };
        let own = |input: &str| TranscodeRequest {
            input: Some(input.into()),
            live: Some(witty_api::host::LiveWindow { window: 60.0, ..Default::default() }),
            ..TranscodeRequest::default()
        };
        let of = |file: Value| TranscodeRequest { input: None, item: Some("1".into()), file: Some(file), ..own("") };
        for (ask, want) in [
            (own("../../wms.db"), "WM4010"),
            (own("/etc/hosts"), "WM4010"),
            (own("no/such.mkv"), "WM4001"),
            (TranscodeRequest { start: Some(-1.0), ..own("a.mkv") }, "WM3002"),
            (TranscodeRequest { start: Some(f64::NAN), ..own("a.mkv") }, "WM3002"),
            (TranscodeRequest { length: Some(0.0), ..own("a.mkv") }, "WM3002"),
            (TranscodeRequest { length: Some(f64::INFINITY), ..own("a.mkv") }, "WM3002"),
            (TranscodeRequest { live: Some(Default::default()), ..own("a.mkv") }, "WM3002"),
            (TranscodeRequest { profile: TranscodeRequestProfile::AudioFile, ..own("a.mkv") }, "WM3002"),
            (TranscodeRequest { media: Some(Default::default()), title: Some(1), ..of(Value::Null) }, "WM3002"),
            (of(json!("../a.mkv")), "WM4010"),
            (of(json!(1.5)), "WM3002"),
            (of(json!([1])), "WM3002"),
        ] {
            let said = m.0.go_live(&call(), ask.clone()).await.err().map(|p| p.code);
            assert_eq!(said.as_deref(), Some(want), "{ask:?}");
        }
        assert!(m.0.transcodes.lock().unwrap().is_empty(), "nothing was started");
    }

    #[test]
    fn a_card_says_what_comes_next_right_of_the_picture() {
        let dir = tempfile::tempdir().unwrap();
        let poster = dir.path().join("poster.jpg");
        let words = wms_pictures::TitlePoster { title: "A".into(), line: String::new(), hue: Some(10), frame: false };
        std::fs::write(&poster, wms_pictures::render_title_poster(&words, None).unwrap()).unwrap();
        let drawn = |title: &str, art: Option<&Path>| {
            let to = dir.path().join("card.png");
            draw_card("Next · 20:30", title, art, &to).unwrap();
            wms_pictures::decode(std::io::Cursor::new(std::fs::read(to).unwrap()), MOST_PIXELS).unwrap().to_rgb8()
        };
        let long = "Extraordinarily ".repeat(12);
        for (title, art) in [
            ("A test pattern", None),
            ("A test pattern", Some(poster.as_path())),
            (long.as_str(), Some(poster.as_path())),
            ("WWWW WWWW WWWW WWW", None),
            // A picture that isn't there leaves the words.
            ("A test pattern", Some(Path::new("/no/such.png"))),
        ] {
            let card = drawn(title, art);
            assert_eq!(card.dimensions(), wms_pictures::SLATE_SIZE);
            let lit = |x0: u32, x1: u32| {
                card.enumerate_pixels().filter(|(x, _, p)| (x0..x1).contains(x) && p.0[0] > 150).count()
            };
            assert_eq!(lit(0, 846), 0, "nothing under the film: {title}");
            assert!(lit(846, 1240) > 300, "{title}");
            assert_eq!(lit(1240, 1280), 0, "{title}");
        }
        let nowhere = dir.path().join("no/such/card.png");
        assert!(draw_card("Next", "A test pattern", None, &nowhere).is_err());
    }
}
