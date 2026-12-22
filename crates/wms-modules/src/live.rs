// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules play live: a playout list, a tuner's stream through a feature's route, a network stream, a route of
//! the module's own; and recordings of those. The streams are made by `wms-live`; here a request is checked against
//! what the module may do, and each piece of a playout is found, checked for encryption and handed over when it is due.
//!
//! A stream is watched by the person it was started for. A module that shows one stream to several people changes it
//! ([`changeTranscode`](Inner::change_transcode)) while acting for each of them, and so lets them in: one conversion
//! then serves a whole household.

use crate::{
    Inner, ROUTE_TIME, asked,
    host::Call,
    server_calls::account,
    transcode::{
        Bound, Channel, Kind, Owned, PLAYLIST, SERVED_AT, WORK, failed, inside, later, mismatch, none, relative,
        session_id,
    },
};
use axum::{body::Body, http::Request};
use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Value, json};
use std::{
    net::IpAddr,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, Weak},
};
use tokio::sync::watch;
use witty_api::{
    Problem,
    host::{
        PlayoutEntry, RouteSource, Slate, TranscodeLimits, TranscodeOutputFormat, TranscodeRequest,
        TranscodeRequestProfile, TranscodeStream,
    },
};
use wms_live::{Bytestream, End, Fut, Limits, NotYet, Open, Origin, Piece, Pieces, RecordTo, Shape, Start, What};

/// The most entries of a playout.
const MOST_PLAYOUT: usize = 2000;
/// The longest a slate is shown, seconds.
const MOST_SLATE: f64 = 3600.0;
/// The most letters of a slate's text.
const MOST_TEXT: usize = 200;
/// The longest window, seconds: six hours.
const MOST_WINDOW: f64 = 21_600.0;
/// The most pixels of a slate's picture.
const MOST_PIXELS: u64 = 50_000_000;

/// Whether a request is one for this file: anything the library's own engine, which makes a film's segments as they are
/// asked for, doesn't do.
pub(crate) fn is_live(b: &TranscodeRequest) -> bool {
    b.live.is_some()
        || b.stream.is_some()
        || b.feature.is_some()
        || b.route.is_some()
        || b.playout.len() > 1
        || b.playout.first().is_some_and(|e| e.slate.is_some())
}

/// The kind of channel a request plays, if it's one. Whatever comes in live from outside the libraries counts as one from
/// a tuner: a limit holds for a stream that can't be told from television.
fn channel_of(b: &TranscodeRequest) -> Option<Channel> {
    if b.stream.is_some() || b.feature.is_some() || b.route.is_some() {
        Some(Channel::Tuner)
    } else {
        (!b.playout.is_empty()).then_some(Channel::Library)
    }
}

fn denied(why: String, fix: &str) -> Problem {
    Problem::new(403, "WM2003", "The module may not do this", why).fix(fix)
}

/// A shared copy of the caller, for work that goes on after the call.
fn keep(c: &Call) -> Call {
    Call { claims: c.claims.clone(), session: c.session }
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
            if b.profile == TranscodeRequestProfile::AudioHls {
                return Err(later("live streams with sound alone"));
            }
        }
        let shape =
            Shape { max_height: height(b.max_height)?, convert: b.copy_video == Some(false), ..Shape::default() };
        // Before a tuner is opened for them: a channel their limits leave out, to watch or to record.
        let channel = channel_of(&b);
        if let (Some(channel), Some(person)) = (channel, &c.person)
            && !self.server().await?.channel_allowed(account(&person.id)?, channel).await?
        {
            return Err(Problem::new(
                403,
                "WM4013",
                "That kind of play is off",
                "these channels are off for this person",
            ));
        }
        let to = if recording { Some(self.recording_file(c, &b).await?) } else { None };
        let origin = self.origin(c, &b).await?;
        self.forget_ended();
        match to {
            Some(to) => self.record(c, origin, to),
            None => {
                let window = b.live.as_ref().map_or(MOST_WINDOW, |l| l.window);
                self.show(c, origin, window, shape, b.low_power == Some(true), channel)
            }
        }
    }

    /// Where a request's stream comes from.
    async fn origin(&self, c: &Call, b: &TranscodeRequest) -> Result<Origin, Problem> {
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
        let route = if let Some(f) = &b.feature {
            self.feature_route(c, &f.name, &f.route)?
        } else if let Some(r) = &b.route {
            self.own_route(c, r)?
        } else {
            return self.pieces(c, b).await;
        };
        Ok(Origin::Transport(Arc::new(route)))
    }

    /// The playout of a request: its list, or its one item.
    async fn pieces(&self, c: &Call, b: &TranscodeRequest) -> Result<Origin, Problem> {
        let list = if b.playout.is_empty() {
            if b.input.is_some() || b.media.is_some() {
                return Err(later("a file or a disc's media with a live window"));
            }
            let start = b.start.unwrap_or(0.0);
            vec![PlayoutEntry {
                item: b.item.clone(),
                file: b.file.as_ref().and_then(Value::as_i64),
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
        for (n, e) in list.iter().enumerate() {
            check_entry(n, e)?;
        }
        let root = self.transcoding()?.sessions.config().root.clone();
        let playing = Playing {
            inner: self.me.clone(),
            call: keep(c),
            list,
            dir: root.join(format!("{}-lists", session_id())),
            made: Mutex::default(),
            first: Mutex::default(),
        };
        // What is on now is found before the answer, so the module hears at once when it can't be played.
        let first = playing.find(0).await;
        match first {
            Ok(p) => *playing.first.lock().unwrap_or_else(PoisonError::into_inner) = Some(p),
            Err(p) if playing.list.len() == 1 => return Err(p),
            Err(_) => {}
        }
        Ok(Origin::Playout(Arc::new(playing)))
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

    fn running(&self, module: &str) -> Result<Arc<crate::Running>, Problem> {
        let all = self.running.read().unwrap_or_else(PoisonError::into_inner);
        all.get(module)
            .cloned()
            .ok_or_else(|| Problem::new(503, "WM5004", "The module is off", format!("{module} is off")))
    }

    /// A route of the module that provides a feature.
    fn feature_route(&self, c: &Call, name: &str, route: &str) -> Result<Route, Problem> {
        let bad = !route.starts_with('/')
            || route.len() > 512
            || route.contains(['?', '#', '\\'])
            || route.chars().any(|c| c.is_control() || c.is_whitespace())
            || route.split('/').any(|s| s.to_ascii_lowercase().replace("%2e", ".") == "..");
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
        r.provider(self).ok_or_else(|| none(&format!("a module that provides {name}, with the route {route}")))?;
        Ok(r)
    }

    /// One of the module's own routes.
    fn own_route(&self, c: &Call, r: &RouteSource) -> Result<Route, Problem> {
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
        let query: Vec<String> = r.query.iter().map(|(k, v)| format!("{}={}", escaped(k), escaped(v))).collect();
        if !query.is_empty() {
            path = format!("{path}?{}", query.join("&"));
        }
        Ok(Route { inner: self.me.clone(), of: Of::Module(c.module.clone()), path })
    }

    /// Whom a stream started by this call is for.
    fn bound(c: &Call) -> Result<Bound, Problem> {
        Ok(match &c.person {
            Some(p) => Bound::Person { account: account(&p.id)?, session: c.session },
            None => Bound::Module,
        })
    }

    /// Starts a stream apps can play.
    fn show(
        &self,
        c: &Call,
        origin: Origin,
        window: f64,
        shape: Shape,
        low: bool,
        channel: Option<Channel>,
    ) -> Result<TranscodeStream, Problem> {
        let engine = self.engine()?;
        let id = session_id();
        let owned =
            Owned { module: c.module.clone(), bound: vec![Self::bound(c)?], lists: None, kind: Kind::Live, channel };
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
                inner.tell_ended(&module, &ended, why);
            }
        });
        if !engine.start(Start { id: id.clone(), origin, window, shape, low_power: low, on_end }) {
            self.transcodes.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
            return Err(Problem::new(
                503,
                "WM3005",
                "Too much at once",
                "this server plays as many live streams as it can",
            ));
        }
        tracing::info!(module = c.module, session = id, "a module's live stream started");
        Ok(TranscodeStream { url: format!("{SERVED_AT}/{id}/{PLAYLIST}"), session: Some(id) })
    }

    pub(crate) fn tell_ended(&self, module: &str, session: &str, why: End) {
        let ended = json!({ "session": session, "reason": why.word() });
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
        let may = |cap: &str, what: &str| {
            c.capabilities.iter().any(|x| x == cap).then_some(()).ok_or_else(|| {
                denied(
                    format!("{what} needs the capability {cap}"),
                    &format!("Ask for {cap} in witty.json's permissions."),
                )
            })
        };
        let path = if let Some(p) = to.strip_prefix("data:") {
            if append {
                return Err(mismatch(
                    "append goes on at the end of a recording: mpegts to folder:<setting>/<relative path>",
                ));
            }
            may("data", "writing to the data folder")?;
            inside(self.data.join(&c.module), p, "output.to").await?
        } else if let Some((setting, rest)) = to.strip_prefix("folder:").and_then(|t| t.split_once('/')) {
            let m = self.running(&c.module)?;
            let p = m.settings.as_ref().map_or(Value::Null, |s| s.0["properties"][setting].clone());
            if p["format"] != "folder" || p["x-witty-access"] != "write" {
                return Err(mismatch(format!(
                    "{setting} isn't a folder setting the module writes (format folder, x-witty-access write)"
                )));
            }
            may("files.write", "writing to a picked folder")?;
            let (module, schema) = (c.module.clone(), m.settings.clone());
            let now = self.db.read(move |db| crate::data::settings(db, &module, schema.as_deref(), None)).await?;
            let picked = now.values.get(setting).and_then(Value::as_str).filter(|v| !v.is_empty());
            let folder = picked.map_or_else(|| self.data.join(&c.module), PathBuf::from);
            inside(folder, rest, "output.to").await?
        } else {
            return Err(mismatch("a recording goes to a file: data:<path> or folder:<setting>/<path>"));
        };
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

    fn record(&self, c: &Call, origin: Origin, to: RecordTo) -> Result<TranscodeStream, Problem> {
        let tools = self.transcoding()?.tools.clone();
        let id = session_id();
        let (stop, stopped) = watch::channel(false);
        let (over, done) = watch::channel(false);
        let kind = Kind::Recording { stop, done };
        let owned = Owned { module: c.module.clone(), bound: Vec::new(), lists: None, kind, channel: None };
        self.transcodes.lock().unwrap_or_else(PoisonError::into_inner).insert(id.clone(), owned);
        let (inner, ended) = (self.me.clone(), id.clone());
        tracing::info!(module = c.module, session = id, "a module's recording started");
        tokio::spawn(async move {
            let why = wms_live::record(&tools, origin, &to, stopped).await;
            tracing::info!(session = ended, why = why.word(), "a module's recording ended");
            if let Some(inner) = inner.upgrade() {
                let owned = inner.transcodes.lock().unwrap_or_else(PoisonError::into_inner).remove(&ended);
                if let Some(o) = owned {
                    inner.tell_ended(&o.module, &ended, why);
                }
            }
            over.send_replace(true);
        });
        Ok(TranscodeStream { url: String::new(), session: Some(id) })
    }

    // ------------------------------------------------------------------------------------------------ while it runs

    /// `changeTranscode`: new limits for a live stream of the module's own. A person the call acts for may watch the
    /// stream from now on.
    pub(crate) fn change_transcode(&self, c: &Call, id: &str, b: &TranscodeLimits) -> Result<(), Problem> {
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
        {
            let mut all = self.transcodes.lock().unwrap_or_else(PoisonError::into_inner);
            let o = all.get_mut(id).filter(|o| o.module == c.module).ok_or_else(gone)?;
            if !matches!(o.kind, Kind::Live) {
                return Err(later("other limits for a stream that isn't live"));
            }
            let who = Self::bound(c)?;
            if matches!(who, Bound::Person { session: Some(_), .. }) && !o.bound.contains(&who) {
                o.bound.push(who);
            }
        }
        if self.engine()?.change(id, limits) { Ok(()) } else { Err(gone()) }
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
        if name == PLAYLIST {
            return s.playlist().await.map(crate::Served::Playlist).map_err(|e| match e {
                NotYet::Starting => Problem::new(503, "WM3005", "Not ready yet", e.to_string()),
                NotYet::Over => none("the stream"),
            });
        }
        if name == WORK {
            return Ok(crate::Served::Work(s.making()));
        }
        s.file(name).map(crate::Served::File).ok_or_else(|| none("the file"))
    }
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

/// Checks what an entry says, before anything of it is opened.
fn check_entry(n: usize, e: &PlayoutEntry) -> Result<(), Problem> {
    let at = |why: &str| mismatch(format!("playout[{n}] {why}"));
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
            let title = s.next.as_ref().map_or("-", |n| n.title.as_str());
            if text.chars().count() > MOST_TEXT || title.trim().is_empty() || title.chars().count() > MOST_TEXT {
                return Err(at("has slate text of 1 to 200 characters"));
            }
            for image in [s.image.as_deref(), s.next.as_ref().and_then(|n| n.image.as_deref())].into_iter().flatten() {
                relative(image, "slate.image")?;
            }
            Ok(())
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
}

impl Drop for Playing {
    fn drop(&mut self) {
        let made = std::mem::take(self.made.get_mut().unwrap_or_else(PoisonError::into_inner));
        for d in made.iter().chain([&self.dir]) {
            let _ = std::fs::remove_dir_all(d);
        }
    }
}

impl Playing {
    async fn find(&self, n: usize) -> Result<Piece, Problem> {
        let e = &self.list[n];
        let inner = self.inner.upgrade().ok_or_else(|| none("the server"))?;
        if let Some(s) = &e.slate {
            let what = match self.draw(&inner, n, s).await {
                Ok(p) => What::Still(p),
                Err(problem) => {
                    tracing::info!(module = self.call.module, %problem, "a slate can't be drawn; it stays dark");
                    What::Nothing
                }
            };
            return Ok(Piece { what, length: e.seconds.unwrap_or(0.0) });
        }
        let s = inner.playout_source(&self.call, e).await?;
        self.made.lock().unwrap_or_else(PoisonError::into_inner).extend(s.lists);
        // As long as its place, even where the file turns out shorter: the schedule goes by the clock.
        let length = e.to.map_or(s.length, |t| t - e.from.unwrap_or(0.0));
        let what = What::File { input: s.input, start: s.start, deinterlace: s.deinterlace };
        Ok(Piece { what, length })
    }

    /// Draws a slate: the picture of what comes next behind its words, or the slate's own.
    async fn draw(&self, inner: &Inner, n: usize, s: &Slate) -> Result<PathBuf, Problem> {
        let data = inner.data.join(&self.call.module);
        let mut under = None;
        let next = s.next.as_ref();
        for (id, image) in [next.map(|x| (&x.picture, &x.image)), Some((&s.picture, &s.image))].into_iter().flatten() {
            under = match (id, image) {
                (Some(id), _) => inner.picture_file(&self.call, id).await.ok(),
                (None, Some(i)) => Some(inside(data.clone(), i, "slate.image").await?),
                _ => None,
            };
            if under.is_some() {
                break;
            }
        }
        let text = s.text.clone().unwrap_or_default();
        let words = match next {
            None => wms_pictures::Slate { over: String::new(), title: text },
            Some(x) => {
                let at = x.at.map(|t| format!("Next · {}", clock(t)));
                let over = [Some(text).filter(|t| !t.is_empty()), at.or_else(|| Some("Next".into()))];
                let over = over.into_iter().flatten().collect::<Vec<_>>().join(" · ");
                wms_pictures::Slate { over, title: x.title.clone() }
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

/// A time of day here, as 20:30.
fn clock(t: Timestamp) -> String {
    t.to_zoned(TimeZone::system()).strftime("%H:%M").to_string()
}

impl Pieces for Playing {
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
                    let length = e.to.map_or(0.0, |t| t - e.from.unwrap_or(0.0));
                    tracing::info!(module = self.call.module, entry = n, %problem, "an entry can't be played; it stays dark");
                    Some(Piece { what: What::Nothing, length })
                }
            }
        })
    }
}

/// Whose route is read.
enum Of {
    /// Whichever module provides a feature, now.
    Feature(String),
    /// The module's own.
    Module(String),
}

/// A route of a module's, read by the host itself as a transport stream.
struct Route {
    inner: Weak<Inner>,
    of: Of,
    path: String,
}

impl Route {
    /// The module that answers, its id, and the process that does.
    fn provider(&self, inner: &Inner) -> Option<(String, Arc<crate::Running>, String)> {
        let path = self.path.split('?').next().unwrap_or_default();
        let answers = |id: &str, m: &Arc<crate::Running>| {
            let op = m.routes.as_ref()?.find("GET", path)?;
            let process = match witty_hostkit::routes::process(op) {
                "" => m.manifest.main().unwrap_or("main"),
                p => p,
            };
            Some((id.to_owned(), m.clone(), process.to_owned()))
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
        let (id, m, process) = self.provider(&inner).ok_or(End::Unreachable)?;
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
