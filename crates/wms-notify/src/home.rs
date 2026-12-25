// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Home automation: one signed call to an address in the house when a device starts, pauses, goes on with or stops
//! playing, so that a hub there can dim the lights. It is off until an administrator chooses the address.
//!
//! The call is made only to another device on the home network. Which address a name leads to is judged at the moment of
//! connecting, no redirect is followed and no proxy is used. A call that fails says only that it failed, after the same
//! time whatever the reason, so the page can't be used to find out what else is on the network.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex, OnceLock, PoisonError},
    time::Duration,
};

use ring::rand::{SecureRandom, SystemRandom};
use tokio::{sync::mpsc, time::Instant};
use witty_client_api::Secret;
use wms_db::{Db, rusqlite::OptionalExtension};
use wms_net::{AddressFilter, Client, Options, ProxyMode};

use crate::{Error, webhook};

/// How long one call may take, and how long a test that fails always takes.
const TIMEOUT: Duration = Duration::from_secs(5);
/// How long after one test the next may be asked for.
const BETWEEN_TESTS: Duration = Duration::from_secs(10);
/// The shortest secret that is taken.
const SHORTEST_SECRET: usize = 16;
/// A player that skips about pauses for a moment; one that goes on to the next episode stops for a little longer.
const PAUSE_SETTLES: Duration = Duration::from_secs(1);
const STOP_SETTLES: Duration = Duration::from_secs(3);
/// A player says how far it is every ten seconds. One that said so and then went quiet for this long is gone.
const SILENT: Duration = Duration::from_secs(90);

/// How it is set up.
#[derive(Debug, Clone)]
pub struct HomeSetup {
    /// Whether calls are made.
    pub on: bool,
    /// The address in the house.
    pub url: String,
    /// What signs each call. Never shown again.
    pub secret: Secret,
    /// Whether music and audiobooks count too.
    pub music: bool,
}

impl Default for HomeSetup {
    fn default() -> Self {
        HomeSetup { on: false, url: String::new(), secret: Secret::new(""), music: false }
    }
}

/// How the last call went, since the server started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LastCall {
    /// When, in Unix seconds.
    pub at: i64,
    /// Whether it was taken.
    pub ok: bool,
}

/// What plays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Played {
    /// A title of a library.
    Item(i64),
    /// Something a module plays, by its play session, and whether it is only sound.
    Module {
        /// The play session.
        id: String,
        /// Whether it is only sound.
        sound: bool,
    },
}

/// What a player did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// Device `session` starts a title of a library.
    Starts {
        /// This playing of it.
        play: u64,
        /// The device's sign-in.
        session: i64,
        /// The title.
        item: i64,
    },
    /// The player says it is still there, and whether it is paused when it knows. What a module plays begins with this.
    Goes {
        /// The device's sign-in.
        session: i64,
        /// What it plays.
        what: Played,
        /// Whether it is paused.
        paused: Option<bool>,
    },
    /// This playing of it is over.
    Stops {
        /// What [`Heard::Starts`] said.
        play: u64,
    },
    /// What a module plays is over.
    ModuleStops {
        /// The play session.
        id: String,
    },
}

/// What the hub is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Event {
    Started,
    Paused,
    Resumed,
    Stopped,
    Test,
}

impl Event {
    fn as_str(self) -> &'static str {
        match self {
            Event::Started => "started",
            Event::Paused => "paused",
            Event::Resumed => "resumed",
            Event::Stopped => "stopped",
            Event::Test => "test",
        }
    }
}

/// A device, and whether it is about sound alone: the two are told apart, so music that isn't counted never hides a film.
type Place = (i64, bool);

struct Playing {
    place: Place,
    what: Played,
    paused: bool,
    /// When its player last said it was there. A player that never does isn't waited for.
    seen: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Plays,
    Paused,
    Idle,
}

/// What a device was last told to be doing, and since when it does something else.
struct Told {
    state: State,
    other_since: Option<Instant>,
}

/// What every device plays now, and what of it was told.
#[derive(Default)]
struct Devices {
    plays: HashMap<String, Playing>,
    told: HashMap<Place, Told>,
}

impl Devices {
    fn starts(&mut self, key: String, session: i64, what: Played, sound: bool) {
        self.plays.insert(key, Playing { place: (session, sound), what, paused: false, seen: None });
    }

    fn goes(&mut self, session: i64, what: &Played, paused: Option<bool>, now: Instant) {
        for p in self.plays.values_mut().filter(|p| p.place.0 == session && p.what == *what) {
            p.seen = Some(now);
            p.paused = paused.unwrap_or(p.paused);
        }
    }

    fn stops(&mut self, key: &str) {
        self.plays.remove(key);
    }

    /// What a device does. A title that was only made ready says nothing beside one whose player is heard of.
    fn state(&self, place: Place) -> State {
        let here = || self.plays.values().filter(|p| p.place == place);
        let heard = here().any(|p| p.seen.is_some());
        let counted: Vec<bool> = here().filter(|p| !heard || p.seen.is_some()).map(|p| p.paused).collect();
        match counted.iter().all(|paused| *paused) {
            _ if counted.is_empty() => State::Idle,
            true => State::Paused,
            false => State::Plays,
        }
    }

    /// What is to be told now.
    fn news(&mut self, now: Instant) -> Vec<(Place, Event)> {
        self.plays.retain(|_, p| p.paused || p.seen.is_none_or(|s| now.duration_since(s) < SILENT));
        let mut places: Vec<Place> = self.plays.values().map(|p| p.place).chain(self.told.keys().copied()).collect();
        places.sort_unstable();
        places.dedup();
        let mut news = Vec::new();
        for place in places {
            let state = self.state(place);
            let Some(told) = self.told.get_mut(&place) else {
                if state == State::Plays {
                    self.told.insert(place, Told { state, other_since: None });
                    news.push((place, Event::Started));
                }
                continue;
            };
            if state == told.state {
                told.other_since = None;
                continue;
            }
            let since = *told.other_since.get_or_insert(now);
            if now.duration_since(since) < settles(state) {
                continue;
            }
            (told.state, told.other_since) = (state, None);
            news.push((
                place,
                match state {
                    State::Plays => Event::Resumed,
                    State::Paused => Event::Paused,
                    State::Idle => Event::Stopped,
                },
            ));
            if state == State::Idle {
                self.told.remove(&place);
            }
        }
        news
    }

    /// When to look again though nothing is heard. `None` while nothing plays.
    fn next(&self) -> Option<Instant> {
        let settling = self.told.iter().filter_map(|(place, t)| Some(t.other_since? + settles(self.state(*place))));
        let silent = self.plays.values().filter(|p| !p.paused).filter_map(|p| Some(p.seen? + SILENT));
        settling.chain(silent).min()
    }
}

fn settles(state: State) -> Duration {
    match state {
        State::Plays => Duration::ZERO,
        State::Paused => PAUSE_SETTLES,
        State::Idle => STOP_SETTLES,
    }
}

/// Says what's wrong with an address, if anything. A name isn't looked up here: where it leads is judged at each call.
fn check_url(url: &str, reaches: &dyn Fn(IpAddr) -> bool) -> Result<(), Error> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err(Error::bad("the address must start with http:// or https://"));
    }
    let uri = webhook::check_url(url)?;
    if uri.port_u16().is_some_and(|p| p < 1024 && p != 80 && p != 443) {
        return Err(Error::bad("give a port from 1024 up, or 80 or 443"));
    }
    let host = uri.host().unwrap_or_default().trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase();
    let elsewhere = match host.parse::<IpAddr>() {
        Ok(ip) => reaches(ip),
        Err(_) => host != "localhost" && !host.ends_with(".localhost"),
    };
    if !elsewhere {
        return Err(Error::bad("give the address of another device on your home network, not of this server"));
    }
    Ok(())
}

/// Whether an address is another device in the house. With this computer's own addresses unknown, none is.
fn in_the_house(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    let home = match ip {
        IpAddr::V4(a) => a.is_private(),
        IpAddr::V6(a) => a.is_unique_local(),
    };
    home && if_addrs::get_if_addrs().is_ok_and(|own| own.iter().all(|i| i.ip().to_canonical() != ip))
}

struct Inner {
    db: Db,
    reaches: Arc<dyn Fn(IpAddr) -> bool + Send + Sync>,
    client: OnceLock<Client>,
    heard: mpsc::Sender<Heard>,
    waiting: Mutex<Option<mpsc::Receiver<Heard>>>,
    last: Mutex<Option<LastCall>>,
    tested: Mutex<Option<Instant>>,
}

/// Makes the calls. Cloning it is cheap, and it does nothing while nothing plays.
#[derive(Clone)]
pub struct Home {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Home {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Home").finish_non_exhaustive()
    }
}

impl Home {
    pub(crate) fn new(db: Db) -> Home {
        Home::reaching(db, in_the_house)
    }

    /// One that may call the addresses `reaches` says yes to.
    fn reaching(db: Db, reaches: impl Fn(IpAddr) -> bool + Send + Sync + 'static) -> Home {
        let (heard, waiting) = mpsc::channel(256);
        Home {
            inner: Arc::new(Inner {
                db,
                reaches: Arc::new(reaches),
                client: OnceLock::new(),
                heard,
                waiting: Mutex::new(Some(waiting)),
                last: Mutex::new(None),
                tested: Mutex::new(None),
            }),
        }
    }

    /// Hears what a player did. It never waits.
    pub fn heard(&self, h: Heard) {
        if self.inner.heard.try_send(h).is_err() {
            tracing::debug!(cat = "notify", "home automation missed what a player did");
        }
    }

    /// How it is set up, secret included.
    pub async fn setup(&self) -> Result<HomeSetup, Error> {
        let read = self.inner.db.read(|c| {
            let sql = "SELECT is_on, url, secret, music FROM notify_home";
            let row = c.query_row(sql, [], |r| {
                Ok(HomeSetup {
                    on: r.get::<_, i64>(0)? == 1,
                    url: r.get(1)?,
                    secret: Secret::new(r.get::<_, String>(2)?),
                    music: r.get::<_, i64>(3)? == 1,
                })
            });
            Ok::<_, Error>(row.optional()?.unwrap_or_default())
        });
        read.await
    }

    /// Keeps a new setup, once it is checked. An empty secret keeps the one there.
    pub async fn set_up(&self, mut s: HomeSetup) -> Result<(), Error> {
        s.url = s.url.trim().to_owned();
        if s.secret.expose().is_empty() {
            s.secret = self.setup().await?.secret;
        }
        if !s.url.is_empty() {
            check_url(&s.url, &*self.inner.reaches)?;
        }
        let long = s.secret.expose().chars().count();
        if long > 200 || (long > 0 && long < SHORTEST_SECRET) {
            return Err(Error::bad("a signing secret has 16 to 200 characters"));
        }
        if s.on && s.url.is_empty() {
            return Err(Error::bad("give the address to call"));
        }
        if s.on && long == 0 {
            return Err(Error::bad("give a signing secret, and the same one to your hub"));
        }
        let kept = self.inner.db.write(move |tx| {
            tx.execute(
                "INSERT INTO notify_home (one, is_on, url, secret, music) VALUES (1, ?1, ?2, ?3, ?4)
                 ON CONFLICT (one) DO UPDATE SET is_on = excluded.is_on, url = excluded.url, secret = excluded.secret,
                                                 music = excluded.music",
                (i64::from(s.on), s.url, s.secret.expose(), i64::from(s.music)),
            )?;
            Ok::<_, Error>(())
        });
        kept.await?;
        *self.inner.last.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }

    /// Forgets the address and the secret, and makes no more calls.
    pub async fn forget(&self) -> Result<(), Error> {
        self.inner.db.write(|tx| Ok::<_, Error>(tx.execute("DELETE FROM notify_home", [])?)).await?;
        *self.inner.last.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }

    /// How the last call went.
    pub fn last(&self) -> Option<LastCall> {
        *self.inner.last.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes a call that says it is a test, on or off. A failure takes the same time and has the same words, whatever
    /// the reason.
    pub async fn test(&self) -> Result<(), Error> {
        let setup = self.setup().await?;
        if setup.url.is_empty() || setup.secret.expose().is_empty() {
            return Err(Error::bad("save an address and a signing secret first"));
        }
        let now = Instant::now();
        {
            let mut tested = self.inner.tested.lock().unwrap_or_else(PoisonError::into_inner);
            if tested.is_some_and(|t| now.duration_since(t) < BETWEEN_TESTS) {
                return Err(Error::bad("wait ten seconds before the next test"));
            }
            *tested = Some(now);
        }
        if self.call(&setup, Event::Test, None).await {
            return Ok(());
        }
        tokio::time::sleep_until(now + TIMEOUT).await;
        Err(Error::Delivery("the address didn't take the call".into()))
    }

    fn client(&self) -> Option<&Client> {
        if let Some(c) = self.inner.client.get() {
            return Some(c);
        }
        let mut options = Options::new("WittyMediaServer-home");
        options.connect_timeout = TIMEOUT;
        options.read_timeout = TIMEOUT;
        // A proxy would look the name up itself, past the rule below.
        options.proxy = ProxyMode::Off;
        let reaches = Arc::clone(&self.inner.reaches);
        options.address_filter = Some(AddressFilter::new(move |ip| reaches(ip)));
        let made = Client::new(options).ok()?;
        Some(self.inner.client.get_or_init(|| made))
    }

    /// Makes one call. Whether it was taken; the reason why not is nobody's to see but the log's, without the address.
    async fn call(&self, setup: &HomeSetup, event: Event, place: Option<Place>) -> bool {
        let taken = self.try_call(setup, event, place).await;
        let ok = taken.is_ok();
        let before = {
            let last = LastCall { at: jiff::Timestamp::now().as_second(), ok };
            self.inner.last.lock().unwrap_or_else(PoisonError::into_inner).replace(last)
        };
        if !ok && before.is_none_or(|b| b.ok) {
            tracing::warn!(cat = "notify", "the home automation address didn't take a call");
        }
        ok
    }

    async fn try_call(&self, setup: &HomeSetup, event: Event, place: Option<Place>) -> Result<(), Error> {
        let failed = || Error::Delivery("the call couldn't be made".into());
        check_url(&setup.url, &*self.inner.reaches)?;
        let mut id = [0_u8; 16];
        SystemRandom::new().fill(&mut id).map_err(|_| failed())?;
        let mut body = serde_json::json!({
            "event": event.as_str(),
            // New for each call, and signed with it: a hub can refuse one it has had, or an old one.
            "id": data_encoding::HEXLOWER.encode(&id),
            "at": jiff::Timestamp::now().as_second(),
        });
        if let Some((session, sound)) = place {
            let name = self.inner.db.read(move |c| {
                let sql = "SELECT device FROM sessions WHERE id = ?1";
                Ok::<_, Error>(c.query_row(sql, [session], |r| r.get::<_, String>(0)).optional()?)
            });
            // A device that signed out as it stopped has no name left.
            let name = name.await?.unwrap_or_default();
            body["media"] = if sound { "audio" } else { "video" }.into();
            body["device"] = serde_json::json!({"id": session.to_string(), "name": name});
        }
        let body = serde_json::to_vec(&body).map_err(|_| failed())?;
        let sent = webhook::post(&setup.url, setup.secret.expose(), body, self.client().ok_or_else(failed)?);
        tokio::time::timeout(TIMEOUT, sent).await.map_err(|_| failed())?
    }

    /// Whether a title is only listened to.
    async fn is_sound(&self, item: i64) -> bool {
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT kind FROM items WHERE id = ?1";
            Ok::<_, Error>(c.query_row(sql, [item], |r| r.get::<_, String>(0)).optional()?)
        });
        matches!(read.await, Ok(Some(kind)) if matches!(kind.as_str(), "track" | "album" | "artist" | "book"))
    }

    /// Follows the players and makes the calls, in order, for as long as the server runs. A second call returns at once.
    pub(crate) async fn run(&self) {
        let taken = self.inner.waiting.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some(heard) = taken else { return };
        // A hub that is slow holds up its own calls, never what is heard of the players.
        let (out, calls) = mpsc::channel(32);
        tokio::join!(self.follow(heard, out), self.pass_on(calls));
    }

    async fn follow(&self, mut heard: mpsc::Receiver<Heard>, out: mpsc::Sender<(Place, Event)>) {
        let mut devices = Devices::default();
        loop {
            let next = devices.next();
            let wake = async {
                match next {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                h = heard.recv() => match h {
                    Some(Heard::Starts { play, session, item }) => {
                        let sound = self.is_sound(item).await;
                        devices.starts(play.to_string(), session, Played::Item(item), sound);
                    }
                    Some(Heard::Goes { session, what, paused }) => {
                        if let Played::Module { id, sound } = &what && !devices.plays.contains_key(id) {
                            devices.starts(id.clone(), session, what.clone(), *sound);
                        }
                        devices.goes(session, &what, paused, Instant::now());
                    }
                    Some(Heard::Stops { play }) => devices.stops(&play.to_string()),
                    Some(Heard::ModuleStops { id }) => devices.stops(&id),
                    None => return,
                },
                () = wake => {}
            }
            for told in devices.news(Instant::now()) {
                if out.try_send(told).is_err() {
                    tracing::debug!(cat = "notify", "a home automation call was left out, as too many wait");
                }
            }
        }
    }

    async fn pass_on(&self, mut calls: mpsc::Receiver<(Place, Event)>) {
        while let Some((place, event)) = calls.recv().await {
            let Ok(setup) = self.setup().await else { continue };
            if setup.on && (setup.music || !place.1) {
                self.call(&setup, event, Some(place)).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    const FILM: (i64, bool) = (1, false);

    fn film(devices: &mut Devices, key: &str, item: i64) {
        devices.starts(key.into(), 1, Played::Item(item), false);
    }

    #[test]
    fn one_call_for_each_thing_that_really_happened() {
        let (mut d, t) = (Devices::default(), Instant::now());
        let after = |s: f64| t + Duration::from_secs_f64(s);
        film(&mut d, "a", 7);
        assert_eq!(d.news(t), [(FILM, Event::Started)]);
        // Skipping about pauses for a moment.
        d.goes(1, &Played::Item(7), Some(true), after(1.0));
        assert!(d.news(after(1.0)).is_empty());
        d.goes(1, &Played::Item(7), Some(false), after(1.5));
        assert!(d.news(after(1.5)).is_empty());
        d.goes(1, &Played::Item(7), Some(true), after(3.0));
        assert!(d.news(after(3.0)).is_empty());
        assert_eq!(d.next(), Some(after(4.0)));
        assert_eq!(d.news(after(4.0)), [(FILM, Event::Paused)]);
        // A pause may last.
        assert!(d.news(after(4000.0)).is_empty());
        d.goes(1, &Played::Item(7), None, after(4001.0));
        assert!(d.news(after(4001.0)).is_empty(), "it didn't say that it plays again");
        d.goes(1, &Played::Item(7), Some(false), after(4002.0));
        assert_eq!(d.news(after(4002.0)), [(FILM, Event::Resumed)]);
        // The next episode comes at once: nothing stopped.
        d.stops("a");
        assert!(d.news(after(4003.0)).is_empty());
        film(&mut d, "b", 8);
        assert!(d.news(after(4005.0)).is_empty());
        d.stops("b");
        assert!(d.news(after(4006.0)).is_empty());
        assert_eq!(d.news(after(4009.0)), [(FILM, Event::Stopped)]);
        assert!(d.next().is_none() && d.told.is_empty() && d.plays.is_empty(), "nothing is waited for");
    }

    #[test]
    fn a_player_that_went_away_has_stopped_and_one_made_ready_says_nothing() {
        let (mut d, t) = (Devices::default(), Instant::now());
        let after = |s: u64| t + Duration::from_secs(s);
        film(&mut d, "a", 7);
        d.news(t);
        assert!(d.news(after(3600)).is_empty(), "a player that never says anything isn't given up on");
        d.goes(1, &Played::Item(7), Some(false), after(3600));
        film(&mut d, "ready", 8);
        d.goes(1, &Played::Item(7), Some(true), after(3601));
        d.news(after(3601));
        assert_eq!(d.news(after(3602)), [(FILM, Event::Paused)], "the one made ready doesn't count as playing");
        d.stops("ready");
        d.goes(1, &Played::Item(7), Some(false), after(3610));
        assert_eq!(d.news(after(3610)), [(FILM, Event::Resumed)]);
        assert_eq!(d.next(), Some(after(3700)));
        assert!(d.news(after(3700)).is_empty());
        assert_eq!(d.news(after(3703)), [(FILM, Event::Stopped)]);
        // Another device, and sound beside a film, are told apart.
        film(&mut d, "a", 7);
        d.starts("m".into(), 1, Played::Item(9), true);
        d.starts("x".into(), 2, Played::Item(7), false);
        let news = d.news(after(4000));
        assert_eq!(news, [((1, false), Event::Started), ((1, true), Event::Started), ((2, false), Event::Started)]);
    }

    #[test]
    fn only_another_device_in_the_house_is_called() {
        let house = |ip: IpAddr| in_the_house(ip);
        for good in ["http://10.255.254.3:8123/api/webhook/x", "https://hub.local/x", "http://[fd00:1:2::9]:8080/"] {
            assert!(check_url(good, &house).is_ok(), "{good}");
        }
        for bad in [
            "http://127.0.0.1:8123/x",
            "http://[::1]:8123/x",
            "http://localhost:8123/",
            "http://hub.localhost.:8123/",
            "http://[::ffff:127.0.0.1]:8123/",
            "http://0.0.0.0:8123/",
            "http://169.254.169.254/latest",
            "http://[fe80::1]:8123/",
            "http://100.64.0.9:8123/",
            "http://93.184.215.14/x",
            "http://[2001:db8::1]/x",
            "http://10.255.254.3:22/",
            "http://me:pw@10.255.254.3/",
            "ftp://10.255.254.3/",
            "10.255.254.3",
        ] {
            assert!(check_url(bad, &house).is_err(), "{bad} was allowed");
        }
        for own in if_addrs::get_if_addrs().expect("addresses") {
            assert!(!in_the_house(own.ip()), "this computer's own address was allowed");
        }
    }

    /// A hub that gives one answer and hands over what it was sent.
    async fn hub(answer: &'static str) -> (String, tokio::task::JoinHandle<String>) {
        let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let url = format!("http://{}/hook", at.local_addr().expect("its address"));
        let heard = tokio::spawn(async move {
            let (mut s, _) = at.accept().await.expect("a call");
            let (mut all, mut some) = (Vec::new(), [0; 4096]);
            loop {
                let n = s.read(&mut some).await.expect("read");
                all.extend_from_slice(&some[..n]);
                let text = String::from_utf8_lossy(&all).into_owned();
                if n == 0 || text.split_once("\r\n\r\n").is_some_and(|(_, body)| body.ends_with('}')) {
                    s.write_all(answer.as_bytes()).await.expect("answer");
                    return text;
                }
            }
        });
        (url, heard)
    }

    async fn made(reaches: fn(IpAddr) -> bool) -> (Home, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("folder");
        let db = Db::open(dir.path()).expect("database");
        db.steps(crate::AREA, crate::STEPS).await.expect("steps");
        (Home::reaching(db, reaches), dir)
    }

    fn setup(url: &str) -> HomeSetup {
        HomeSetup { on: true, url: url.into(), secret: Secret::new("a secret of some length"), music: false }
    }

    #[tokio::test]
    async fn a_call_is_signed_and_names_no_title() {
        let (home, _dir) = made(|ip| ip.is_loopback()).await;
        // `localhost` is refused by name even here, so the address is given as a number.
        let (url, heard) = hub("HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n").await;
        home.set_up(setup(&url)).await.expect("kept");
        home.test().await.expect("taken");
        let text = heard.await.expect("heard");
        let (head, body) = text.split_once("\r\n\r\n").expect("a request");
        let signed = webhook::sign("a secret of some length", body.as_bytes());
        assert!(head.starts_with("POST /hook ") && head.contains(&signed), "{head}");
        let body: serde_json::Value = serde_json::from_str(body).expect("JSON");
        assert_eq!((&body["event"], body["id"].as_str().map(str::len)), (&"test".into(), Some(32)));
        assert!(home.last().is_some_and(|l| l.ok));
        assert!(matches!(home.test().await, Err(Error::BadChannel(_))), "not again at once");
    }

    #[tokio::test]
    async fn a_failed_test_says_nothing_of_why_and_takes_as_long_whatever_it_was() {
        let closed = {
            let at = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
            format!("http://{}/", at.local_addr().expect("its address"))
        };
        let (refuses, _heard) = hub("HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n").await;
        let moved = "HTTP/1.1 302 Found\r\nlocation: http://127.0.0.1:1/\r\ncontent-length: 0\r\n\r\n";
        let (moves, _heard) = hub(moved).await;
        let mut said = Vec::new();
        for url in [closed, refuses, moves] {
            let (home, _dir) = made(|ip| ip.is_loopback()).await;
            home.set_up(setup(&url)).await.expect("kept");
            let began = Instant::now();
            said.push(home.test().await.expect_err("it failed").to_string());
            let took = began.elapsed();
            assert!(took >= TIMEOUT && took < TIMEOUT * 2, "{took:?}");
        }
        assert!(said.iter().all(|s| *s == said[0]), "{said:?}");
    }

    #[tokio::test]
    async fn an_address_that_is_no_longer_in_the_house_is_not_called() {
        let (home, _dir) = made(|ip| ip.is_loopback()).await;
        let (url, heard) = hub("HTTP/1.1 200 OK\r\ncontent-length: 0\r\n\r\n").await;
        home.set_up(setup(&url)).await.expect("kept");
        // The same setup, on a server that asks for another device.
        let strict = Home::reaching(home.inner.db.clone(), in_the_house);
        assert!(!strict.call(&strict.setup().await.expect("setup"), Event::Started, None).await);
        // A name that leads to this computer is found out as the connection is made.
        let named = HomeSetup { url: url.replace("127.0.0.1", "localhost"), ..setup(&url) };
        let sent = webhook::post(&named.url, "s", b"{}".to_vec(), strict.client().expect("client")).await;
        assert!(sent.is_err() && !heard.is_finished(), "nothing reached it");
    }

    #[tokio::test]
    async fn it_is_off_until_an_address_and_a_secret_are_given() {
        let (home, _dir) = made(in_the_house).await;
        assert!(!home.setup().await.expect("setup").on);
        let secret = |s: &str| HomeSetup { secret: Secret::new(s), ..setup("http://10.255.254.3:8123/x") };
        assert!(home.set_up(secret("")).await.is_err(), "no secret");
        assert!(home.set_up(secret("short")).await.is_err());
        assert!(home.set_up(setup("")).await.is_err(), "no address");
        home.set_up(setup("http://10.255.254.3:8123/x")).await.expect("kept");
        home.set_up(secret("")).await.expect("the secret there is kept");
        assert_eq!(home.setup().await.expect("setup").secret.expose(), "a secret of some length");
        home.forget().await.expect("forgotten");
        let after = home.setup().await.expect("setup");
        assert!(!after.on && after.url.is_empty() && after.secret.expose().is_empty());
    }
}
