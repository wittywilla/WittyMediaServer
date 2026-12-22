// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the app's own player plays for a module without a page: a station, an episode, a live address
//! (`extends.players` with `open: true`, and `playOpen`). The module names routes of its own; the server checks that
//! the person may play what they give, puts a ticket in their addresses, keeps where the person stopped, and says what
//! is on now.
//!
//! The play is one of [`crate::plays`]: counted against their screen time, and over when that is. Its addresses end
//! with it.

use std::{
    sync::{Arc, PoisonError},
    time::{Duration, Instant},
};

use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use rusqlite::{OptionalExtension, params};
use witty_api::{
    Problem,
    host::{PlayStartKind, RatingValue},
    module::{ModuleClient, NowPlaying as Shown, Person, PersonKindsOff, PlayOpen, PlayRef, Playing, PlayingKind},
};
use witty_hostkit::{
    routes::{self, Auth},
    token::Claims,
};
use witty_screens::{Action, PlayRef as PageRef, Stream};

use crate::{
    Asker, Came, Inner, Modules, Running, asked,
    data::Failed,
    failure::explain,
    guard,
    plays::{Kept, NowPlaying, kind_off},
    routes::{PLAY, TICKET, climbs},
    server_calls::{Server, account},
};

/// How long the module has to say what plays.
const WITHIN: Duration = Duration::from_secs(30);

/// How long the address of a stream or its picture is good for, when the module says nothing: 6 hours, the most.
const LASTS: Duration = Duration::from_secs(6 * 3600);

/// The most a queue may have.
const MOST_QUEUE: usize = 500;

/// The most bytes what a player asks a module's route for may be.
const MOST_ANSWER: usize = 16 << 10;

/// The longest a title, a key, or a name of what plays may be.
const MOST_TEXT: usize = 200;

/// The most a person's app plays of modules at once. Opening more ends the oldest, which its player left behind.
const MOST_OPEN: usize = 8;

/// The most keys of a module's a person's places are kept of. The oldest go first.
const MOST_PLACES: i64 = 1000;

/// How long an app that says how far it is may be silent before what it plays no longer counts as playing. It says so
/// every 10 seconds.
const SILENT: Duration = Duration::from_secs(120);

/// What an app's player plays, beside what every play has.
pub(crate) struct Open {
    /// The module's own name of it, when it was opened by one and is no item.
    key: Option<String>,
    /// What plays, without its queue.
    playing: Playing,
    queue: Vec<Playing>,
    /// Which of the queue plays.
    place: usize,
    /// What the app was last told is on: title, subtitle and picture.
    told: Option<(String, Option<String>, Option<String>)>,
    /// How the request came that it was opened with.
    came: Came,
    /// When the app was last heard of, and whether it says how far it is.
    seen: Instant,
    reports: bool,
}

/// How far an app's player is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayReport {
    /// Seconds in.
    pub position: f64,
    /// Whether it was played to the end, when the app says so.
    pub watched: Option<bool>,
    /// Whether it stands still.
    pub paused: bool,
    /// Which of the queue plays now, from 0.
    pub place: Option<usize>,
}

/// What to do with a play when it's looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Going {
    /// It is counted.
    On,
    /// It stands still, or nobody knows: it isn't counted.
    Still,
    /// Its addresses ran out, and nobody asked for new ones.
    Gone,
}

impl Open {
    pub(crate) fn going(&self, paused: bool) -> Going {
        let silent = self.seen.elapsed();
        if silent > lasts(&self.playing) {
            Going::Gone
        } else if paused || (self.reports && silent > SILENT) {
            Going::Still
        } else {
            Going::On
        }
    }
}

fn missing(what: &str, id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no {what} {id:?}"))
}

fn unplayable(why: impl std::fmt::Display) -> Problem {
    Problem::new(502, "WM4058", "There is nothing the player can play", format!("playOpen: {why}"))
}

/// Exactly one of item and key: `Ok` for an item, `Err` for a key.
fn one_of(r: &PlayRef) -> Option<Result<&str, &str>> {
    let good = |s: &&String| (1..=MOST_TEXT).contains(&s.chars().count()) && !s.chars().any(char::is_control);
    match (&r.item, &r.key) {
        (Some(i), None) => Some(i).filter(good).map(|i| Ok(i.as_str())),
        (None, Some(k)) => Some(k).filter(good).map(|k| Err(k.as_str())),
        _ => None,
    }
}

/// How long the addresses of what plays are good for.
fn lasts(p: &Playing) -> Duration {
    p.ttl.and_then(|t| u64::try_from(t).ok()).map_or(LASTS, Duration::from_secs).min(LASTS)
}

fn counted_as(p: &Playing) -> PlayStartKind {
    if matches!(p.kind, PlayingKind::Music) { PlayStartKind::Music } else { PlayStartKind::Video }
}

/// Refused when a kind of play is off for a person.
fn may_kind(person: &Person, kind: PlayStartKind) -> Result<(), Problem> {
    let off = if kind == PlayStartKind::Music { PersonKindsOff::Music } else { PersonKindsOff::Video };
    if person.kinds_off.contains(&off) {
        return Err(Problem::new(403, "WM4013", "That kind of play is off", "it is turned off for this person"));
    }
    Ok(())
}

/// Checks a route the module names for a player: a path, with a query if need be, of a GET route of its own that takes
/// a ticket.
pub(crate) fn play_route(m: &Running, route: &str, most: usize) -> Result<(), String> {
    let (path, query) = route.split_once('?').unwrap_or((route, ""));
    let lower = path.to_ascii_lowercase();
    let bad = route.len() > most
        || !path.starts_with('/')
        || route.contains(['#', '\\'])
        || route.chars().any(|c| !c.is_ascii_graphic())
        || path.split('/').skip(1).any(str::is_empty)
        || climbs(path)
        || ["%2e", "%2f", "%5c"].iter().any(|e| lower.contains(e));
    if bad {
        return Err(format!("{route:?} isn't a path of a route"));
    }
    if query.split('&').any(|p| ["ticket", "signed"].contains(&p.split('=').next().unwrap_or_default())) {
        return Err(format!("{route:?} has a ticket, which the server adds"));
    }
    let op = m.routes.as_ref().and_then(|r| r.find("GET", path));
    let op = op.ok_or_else(|| format!("{path:?} isn't a GET route of the module"))?;
    if routes::auth(op) != Auth::Ticket {
        return Err(format!("the route {} doesn't take a ticket (x-witty-auth: ticket)", op.id));
    }
    routes::confirmed(routes::confirms(op), None)
        .map(drop)
        .map_err(|_| format!("the route {} asks for a password, which no player has", op.id))
}

/// Checks what is to be shown of what plays now.
pub(crate) fn sayable(
    m: &Running,
    title: Option<&str>,
    subtitle: Option<&str>,
    picture: Option<&str>,
) -> Result<(), String> {
    let long = |t: &str| t.chars().count() > MOST_TEXT || t.chars().any(char::is_control);
    if title.is_some_and(|t| t.trim().is_empty() || long(t)) || subtitle.is_some_and(long) {
        return Err("title is 1 to 200 characters, and subtitle at most 200".into());
    }
    match picture.filter(|r| !r.is_empty()) {
        Some(r) => play_route(m, r, 512).map_err(|why| format!("picture {why}")),
        None => Ok(()),
    }
}

/// Checks one stream a module says to play.
fn playable(m: &Running, p: &Playing) -> Result<(), Problem> {
    sayable(m, Some(&p.title), p.subtitle.as_deref(), None).map_err(unplayable)?;
    if [p.duration, p.at].into_iter().flatten().any(|d| !(0.0..=1e9).contains(&d)) {
        return Err(unplayable("the duration and at are seconds, 0 or more"));
    }
    if p.ttl.is_some_and(|t| !(120..=LASTS.as_secs()).contains(&u64::try_from(t).unwrap_or(0))) {
        return Err(unplayable("ttl is 120 to 21600 seconds"));
    }
    play_route(m, &p.stream, 1024).map_err(|why| unplayable(format!("stream {why}")))?;
    for (name, r) in [("picture", &p.picture), ("nowPlaying", &p.now_playing), ("renew", &p.renew)] {
        if let Some(r) = r {
            play_route(m, r, 512).map_err(|why| unplayable(format!("{name} {why}")))?;
        }
    }
    for (name, r) in [("next", &p.next), ("previous", &p.previous)] {
        if r.as_ref().is_some_and(|r| one_of(r).is_none()) {
            return Err(unplayable(format!("{name} is exactly one of item and key")));
        }
    }
    Ok(())
}

/// Checks all a module says to play for `what`, and gives the place of its queue it begins at.
fn checked(m: &Running, what: &PlayRef, p: &Playing) -> Result<usize, Problem> {
    playable(m, p)?;
    if p.item.is_some() && what.item.is_some() && p.item != what.item {
        return Err(unplayable("item is for a key, and names the item whose history it is"));
    }
    let start = usize::try_from(p.start.unwrap_or(0)).unwrap_or(usize::MAX);
    if p.queue.len() > MOST_QUEUE || (start >= p.queue.len() && !(p.queue.is_empty() && start == 0)) {
        return Err(unplayable("start is one of queue, which has at most 500"));
    }
    for q in &p.queue {
        playable(m, q)?;
        if !q.queue.is_empty() {
            return Err(unplayable("what is in a queue has no queue of its own"));
        }
    }
    if p.queue.get(start).is_some_and(|q| q.stream != p.stream) {
        return Err(unplayable("the one of queue at start is what plays"));
    }
    Ok(start)
}

impl Kept {
    /// Takes what plays from here on.
    fn starts(&mut self, p: &Playing, item: Option<String>, key: Option<String>) {
        self.now.title = p.title.trim().to_owned();
        self.now.subtitle = p.subtitle.clone().filter(|t| !t.is_empty());
        self.now.picture.clone_from(&p.picture);
        self.now.kind = counted_as(p);
        self.now.position = None;
        self.now.paused = false;
        let key = key.filter(|_| p.item.is_none());
        self.now.item = item.or_else(|| p.item.clone());
        if let Some(o) = &mut self.open {
            o.playing = Playing { queue: vec![], start: None, ..p.clone() };
            (o.key, o.told, o.seen) = (key, None, Instant::now());
        }
    }

    /// Takes what a module says is on now. What is left out stays.
    pub(crate) fn says(&mut self, title: Option<String>, subtitle: Option<String>, picture: Option<String>) {
        if let Some(t) = title {
            self.now.title = t.trim().to_owned();
        }
        if let Some(s) = subtitle {
            self.now.subtitle = Some(s).filter(|s| !s.is_empty());
        }
        if let Some(p) = picture {
            let first = self.open.as_ref().and_then(|o| o.playing.picture.clone());
            self.now.picture = Some(p).filter(|p| !p.is_empty()).or(first);
        }
    }
}

impl Inner {
    /// The address of a route with a ticket for a person, good for as long as what plays says, and no longer than the
    /// play itself.
    fn ticketed(&self, module: &str, session: &str, route: &str, person: &Person, p: &Playing) -> String {
        let path = route.split('?').next().unwrap_or_default();
        let claims = Claims {
            module: module.into(),
            process: String::new(),
            person: Some(person.clone()),
            capabilities: vec![format!("{TICKET}{path}"), format!("{PLAY}{session}")],
        };
        let ticket = self.signer.mint(claims, lasts(p)).0;
        format!("{route}{}ticket={ticket}", if route.contains('?') { '&' } else { '?' })
    }

    /// Something to play, as an app's player is given it.
    fn stream(
        &self,
        module: &str,
        session: &str,
        person: &Person,
        p: &Playing,
        at: Option<f64>,
    ) -> Result<Stream, Problem> {
        let ours =
            |route: &str| format!("/api/v2/modules/{module}{}", self.ticketed(module, session, route, person, p));
        let of = |what: &str| format!("/api/v2/playbacks/{session}/{what}");
        let to = |r: &PlayRef| PageRef {
            item: r.item.clone().unwrap_or_default(),
            key: r.key.clone().unwrap_or_default(),
            title: r.title.clone().unwrap_or_default().chars().take(MOST_TEXT).collect(),
        };
        let live = p.live == Some(true);
        let s = Stream {
            url: ours(&p.stream),
            kind: if counted_as(p) == PlayStartKind::Music { "music" } else { "video" }.into(),
            content_type: p.content_type.clone().unwrap_or_default(),
            title: p.title.trim().to_owned(),
            subtitle: p.subtitle.clone().unwrap_or_default(),
            picture: p.picture.as_deref().map(ours).unwrap_or_default(),
            live,
            duration: p.duration.unwrap_or_default(),
            at: at.filter(|_| !live).unwrap_or_default(),
            keep: p.keep == Some(true),
            item: p.item.clone().unwrap_or_default(),
            session: session.to_owned(),
            now_playing: p.now_playing.as_ref().map(|_| of("now")).unwrap_or_default(),
            ttl: u32::try_from(lasts(p).as_secs()).unwrap_or_default(),
            renew: of("renew"),
            cast: p.cast == Some(true),
            muted: p.muted == Some(true),
            next: p.next.as_ref().map(to),
            previous: p.previous.as_ref().map(to),
        };
        if s.sound() { Ok(s) } else { Err(unplayable("an app can't use what it says")) }
    }

    /// Which of these a person may play now: by their kind, their rating, and the item whose history each is. With each
    /// comes whether it is known already that they may see it, as the item it is. One with no rating and no item is
    /// held to what the person's limits say of what has none.
    async fn may_hear(
        &self,
        server: &Arc<dyn Server>,
        person: &Person,
        all: &[(&Playing, bool)],
    ) -> Result<Vec<bool>, Problem> {
        let id = account(&person.id)?;
        let mut may: Vec<bool> = all.iter().map(|(p, _)| may_kind(person, counted_as(p)).is_ok()).collect();
        // Anything the server doesn't answer for isn't allowed.
        let mut hold = |places: Vec<usize>, allowed: Vec<bool>| {
            let mut allowed = allowed.into_iter();
            for n in places {
                may[n] &= allowed.next() == Some(true);
            }
        };
        let rated: Vec<(usize, RatingValue)> = all
            .iter()
            .enumerate()
            .filter_map(|(n, (p, _))| {
                let r = p.rating.as_ref()?;
                Some((n, RatingValue { system: r.system.clone(), value: r.value.clone() }))
            })
            .collect();
        if !rated.is_empty() {
            let (places, ratings): (Vec<_>, Vec<_>) = rated.into_iter().unzip();
            hold(places, server.ratings_allowed(id, ratings).await?);
        }
        let items: Vec<(usize, String)> =
            all.iter().enumerate().filter_map(|(n, (p, _))| Some((n, p.item.clone()?))).collect();
        if !items.is_empty() {
            let (places, items): (Vec<_>, Vec<_>) = items.into_iter().unzip();
            hold(places, server.items_allowed(id, items).await?);
        }
        for kind in [PlayStartKind::Video, PlayStartKind::Music] {
            let bare = |(p, known): &(&Playing, bool)| {
                !known && p.item.is_none() && p.rating.is_none() && counted_as(p) == kind
            };
            let places: Vec<usize> = all.iter().enumerate().filter(|(_, p)| bare(p)).map(|(n, _)| n).collect();
            if !places.is_empty() {
                let allowed = server.unrated_allowed(id, kind).await?;
                let every = vec![allowed; places.len()];
                hold(places, every);
            }
        }
        Ok(may)
    }

    /// Why a person may not play something: only their own time and kinds are said, never what is over their limit.
    fn why_not(person: &Person, p: &Playing, what: &PlayRef) -> Problem {
        let hidden = || missing("item", what.item.as_deref().or(what.key.as_deref()).unwrap_or_default());
        may_kind(person, counted_as(p)).err().unwrap_or_else(hidden)
    }

    /// Where a person stopped in an item, when they didn't finish it.
    async fn left_at(&self, person: i64, item: &str) -> Result<Option<f64>, Problem> {
        let watched = self.catalogue()?.watched(vec![item.to_owned()], vec![person]).await?;
        let of_theirs = watched.into_iter().flatten().find(|w| w.person == person.to_string() && !w.done);
        Ok(of_theirs.and_then(|w| w.position))
    }

    /// Where a person stopped in something a module knows by a key.
    async fn left_in(&self, module: &str, person: i64, key: &str) -> Result<Option<f64>, Problem> {
        let (module, key) = (module.to_owned(), key.to_owned());
        let read = self.db.read(move |c| {
            let sql = "SELECT position FROM module_play_places WHERE module = ?1 AND account_id = ?2 AND key = ?3";
            Ok::<_, Failed>(c.query_row(sql, params![module, person, key], |r| r.get(0)).optional()?)
        });
        Ok(read.await?)
    }

    /// Keeps where a person stopped in it, or, with nothing, forgets it.
    async fn keep_place(&self, module: &str, person: i64, key: &str, position: Option<f64>) -> Result<(), Problem> {
        let (module, key) = (module.to_owned(), key.to_owned());
        let write = self.db.write(move |tx| {
            let Some(position) = position else {
                let sql = "DELETE FROM module_play_places WHERE module = ?1 AND account_id = ?2 AND key = ?3";
                tx.execute(sql, params![module, person, key])?;
                return Ok::<_, Failed>(());
            };
            let sql = "INSERT INTO module_play_places (module, account_id, key, position, at)
                       VALUES (?1, ?2, ?3, ?4, unixepoch())
                       ON CONFLICT DO UPDATE SET position = excluded.position, at = excluded.at";
            tx.execute(sql, params![module, person, key, position])?;
            let sql = "DELETE FROM module_play_places WHERE module = ?1 AND account_id = ?2 AND key IN (
                         SELECT key FROM module_play_places WHERE module = ?1 AND account_id = ?2
                         ORDER BY at DESC, key LIMIT -1 OFFSET ?3)";
            tx.execute(sql, params![module, person, MOST_PLACES])?;
            Ok(())
        });
        Ok(write.await?)
    }

    /// Something of a person's that plays now, in an app's player. Once it's over, it is said when that is because
    /// their time is up.
    async fn theirs(&self, session: &str, person: i64) -> Result<UnderWay, Problem> {
        let found = {
            let plays = self.plays();
            plays.get(session).filter(|p| p.now.person == person).and_then(|p| {
                let o = p.open.as_ref()?;
                Some(UnderWay {
                    module: p.now.module.clone(),
                    item: p.now.item.clone(),
                    kind: p.now.kind,
                    position: p.now.position,
                    picture: p.now.picture.clone(),
                    playing: o.playing.clone(),
                    place: o.place,
                    came: o.came.clone(),
                })
            })
        };
        if let Some(found) = found {
            return Ok(found);
        }
        self.server().await?.time_left(person).await?;
        Err(missing("session", session))
    }

    /// Does something with a play that is still there.
    fn still_there<T>(&self, session: &str, f: impl FnOnce(&mut Kept) -> T) -> Result<T, Problem> {
        self.plays().get_mut(session).map(f).ok_or_else(|| missing("session", session))
    }
}

/// What plays in an app's player, for a moment outside the list.
struct UnderWay {
    module: String,
    item: Option<String>,
    kind: PlayStartKind,
    position: Option<f64>,
    picture: Option<String>,
    playing: Playing,
    place: usize,
    came: Came,
}

impl Modules {
    /// Plays an item or a key of a module's in the app's own player, as a `play` action of a stream: the module says
    /// what it is with `playOpen`, and a play begins. `at` is where the person asked to begin; without it, it is where
    /// they stopped. Refused when they may not see or play it, when the module has no player that opens it, and when
    /// the player can't play what the module says (WM4058). Nothing goes on then.
    pub async fn open_play(
        &self,
        module: &str,
        who: &Asker,
        what: &PlayRef,
        at: Option<f64>,
    ) -> Result<Action, Problem> {
        let which =
            one_of(what).ok_or_else(|| Problem::mismatch("give one of item and key, of 1 to 200 characters"))?;
        if at.is_some_and(|a| !(0.0..=1e9).contains(&a)) {
            return Err(Problem::mismatch("at is in seconds, 0 or more"));
        }
        let (inner, m) = (&self.0, self.on(module)?);
        let server = inner.server().await?;
        let id = account(&who.person.id)?;
        // As they are now. What is refused here, the module isn't asked.
        let person = server.person(id).await?;
        server.time_left(id).await?;
        if guard::kept_out(&m.manifest, &person) {
            return Err(kind_off());
        }
        // A player that is off for them opens nothing.
        let theirs = m.guards.manifest_for(&m.manifest, &guard::parts_off(&person));
        let opens = |kind: Option<&str>| {
            let of_kind = |p: &witty_manifest::Opens| kind.is_none_or(|k| p.media_kinds.iter().any(|m| m == k));
            theirs.extends.players.iter().any(|p| p.open && of_kind(p))
        };
        let mut kind = PlayStartKind::Video;
        let (takes, left) = match which {
            Ok(item) => {
                let found = inner.library("an item")?.item(item, Some(&person)).await?;
                let found = found.ok_or_else(|| missing("item", item))?.item;
                if let Some(group) = witty_manifest::media_group(&found.kind) {
                    if group == "music" {
                        kind = PlayStartKind::Music;
                    }
                    may_kind(&person, kind)?;
                }
                (opens(Some(&found.kind)), inner.left_at(id, item).await?)
            }
            Err(key) => (opens(None), inner.left_in(module, id, key).await?),
        };
        if !takes {
            return Err(Problem::not_answered("playing this: no extends.players entry with open: true takes it"));
        }
        let main = m.manifest.main().unwrap_or("main").to_owned();
        let process = m.processes.get(&main).ok_or_else(|| missing("module", module))?;
        let lease = process.acquire().await?;
        let now = NowPlaying {
            session: format!("play-{}", &witty_hostkit::secret()[..16]),
            module: module.to_owned(),
            person: id,
            kind,
            item: what.item.clone(),
            title: String::new(),
            subtitle: None,
            picture: None,
            position: None,
            paused: false,
        };
        let session = now.session.clone();
        let came = Came { confirmed: false, ..who.came.clone() };
        let open = Open {
            key: what.key.clone(),
            playing: Playing::default(),
            queue: vec![],
            place: 0,
            told: None,
            came: came.clone(),
            seen: Instant::now(),
            reports: false,
        };
        // It is there before the module is asked, so what is on can be told at once.
        inner.make_room(module, id, came.session);
        Arc::clone(inner).begin_play(&server, now, &main, came.session, Some(open)).await?;
        let opened = async {
            let ask =
                PlayOpen { item: what.item.clone(), key: what.key.clone(), session: session.clone(), at: at.or(left) };
            let mut asked = asked(inner, module, &m, Some(person.clone()), came, &main, WITHIN);
            if !who.locale.is_empty() {
                asked.context.locale = Some(who.locale.clone());
            }
            let (client, began) = (ModuleClient(lease.client(&asked)?.0.within(WITHIN)), Instant::now());
            let p = match client.play_open(&ask).await {
                Ok(p) => p,
                Err(e) => return Err(explain(process, began, WITHIN, e).await),
            };
            let start = checked(&m, what, &p)?;
            // Asked again: what a person may do can have changed while the module thought.
            let person = server.person(id).await?;
            let mut all = vec![(&p, what.item.is_some())];
            all.extend(p.queue.iter().enumerate().map(|(n, q)| (q, n == start && what.item.is_some())));
            let may = inner.may_hear(&server, &person, &all).await?;
            if !may[0] {
                return Err(Inner::why_not(&person, &p, what));
            }
            // What they may not play is as if the module hadn't listed it.
            let (mut queue, mut place) = (vec![], 0);
            for (n, q) in p.queue.iter().enumerate() {
                if n == start {
                    place = queue.len();
                    // It is what plays, which was checked.
                    queue.push(Playing { queue: vec![], start: None, ..p.clone() });
                } else if may[n + 1] {
                    queue.push(q.clone());
                }
            }
            let left = match p.item.as_deref().filter(|_| what.item.is_none()) {
                Some(item) => inner.left_at(id, item).await?,
                None => None,
            };
            let first = inner.stream(module, &session, &person, &p, p.at.or(at).or(left).or(ask.at))?;
            let mut list = Vec::with_capacity(queue.len());
            for (n, q) in queue.iter().enumerate() {
                let one = if n == place { first.clone() } else { inner.stream(module, &session, &person, q, q.at)? };
                list.push(one);
            }
            // They may have signed out, or their time have run out, while the module thought.
            inner.still_there(&session, |play| {
                play.starts(&p, what.item.clone(), what.key.clone());
                if let Some(o) = &mut play.open {
                    (o.queue, o.place) = (queue, place);
                }
            })?;
            if list.is_empty() {
                return Ok(Action::stream(first));
            }
            Action::streams(&list, place).ok_or_else(|| unplayable("nothing in its queue may be played"))
        }
        .await;
        if opened.is_err() {
            inner.plays().remove(&session);
        }
        opened
    }

    /// Goes on to what comes next, or back to what came before: through the queue, and past its ends to what the module
    /// said (`next` and `previous`), for which it is asked again. `None` when nothing comes. Within the queue the play
    /// stays the same; otherwise it ends once the other has begun.
    pub async fn play_on(&self, session: &str, who: &Asker, forward: bool) -> Result<Option<Action>, Problem> {
        let (inner, id) = (&self.0, account(&who.person.id)?);
        let play = inner.theirs(session, id).await?;
        let place = if forward { play.place.checked_add(1) } else { play.place.checked_sub(1) };
        let next = place.and_then(|n| {
            let plays = inner.plays();
            Some((n, plays.get(session)?.open.as_ref()?.queue.get(n)?.clone()))
        });
        if let Some((n, p)) = next {
            let server = inner.server().await?;
            let person = server.person(id).await?;
            server.time_left(id).await?;
            if inner.may_hear(&server, &person, &[(&p, false)]).await? != [true] {
                return Err(Inner::why_not(&person, &p, &PlayRef::default()));
            }
            let left = match &p.item {
                Some(item) => inner.left_at(id, item).await?,
                None => None,
            };
            let stream = inner.stream(&play.module, session, &person, &p, p.at.or(left))?;
            inner.still_there(session, |play| play.goes_to(n, &p))?;
            return Ok(Some(Action::stream(stream)));
        }
        // Past an end of the queue it is what the one there says.
        let Some(what) = (if forward { play.playing.next } else { play.playing.previous }) else { return Ok(None) };
        let opened = self.open_play(&play.module, who, &what, None).await?;
        inner.stop_play(session, "stopped");
        Ok(Some(opened))
    }

    /// New addresses for what plays, before those it has run out. Whether the person may still play it is asked again.
    /// The module is asked when it said where (`Playing.renew`); otherwise the same routes get a new ticket.
    pub async fn renew_play(&self, session: &str, person: i64) -> Result<Stream, Problem> {
        let inner = &self.0;
        let play = inner.theirs(session, person).await?;
        let m = self.on(&play.module)?;
        let server = inner.server().await?;
        server.time_left(person).await?;
        let known = server.person(person).await?;
        let mut p = play.playing.clone();
        if let Some(route) = p.renew.clone() {
            let bytes = self.ask_route(&play, &route, &known).await?;
            let bytes = bytes.ok_or_else(|| unplayable("renew answered nothing"))?;
            let new: Playing = serde_json::from_slice(&bytes).map_err(unplayable)?;
            playable(&m, &new)?;
            (p.stream, p.content_type, p.ttl) = (new.stream, new.content_type.or(p.content_type), new.ttl);
            p.picture = new.picture.or(p.picture);
        }
        let item = play.item.is_some();
        // The item it is of may have been taken from them since.
        let of_item = Playing { item: play.item.clone().or(p.item.clone()), ..p.clone() };
        let may = inner.may_hear(&server, &known, &[(&of_item, item)]).await?;
        if may_kind(&known, play.kind).is_err() || may != [true] {
            inner.stop_play(session, "server");
            return Err(missing("session", session));
        }
        // What is on now may have a picture of its own.
        let shown = if play.picture == play.playing.picture { p.picture.clone() } else { play.picture };
        let now = Playing { picture: shown.clone(), ..p.clone() };
        let stream = inner.stream(&play.module, session, &known, &now, play.position)?;
        inner.still_there(session, |play| {
            play.now.picture = shown;
            if let Some(o) = &mut play.open {
                (o.playing, o.seen) = (p, Instant::now());
            }
        })?;
        Ok(stream)
    }

    /// What is on now, as an app asks every 15 seconds: the module's route is asked when it named one
    /// (`Playing.nowPlaying`), and what `changeSession` said counts without one. What stayed is left out; `None` when
    /// nothing changed since it was last asked.
    pub async fn play_shows(&self, session: &str, person: i64) -> Result<Option<Shown>, Problem> {
        let inner = &self.0;
        let play = inner.theirs(session, person).await?;
        let known = inner.server().await?.person(person).await?;
        let mut said = None;
        if let Some(route) = &play.playing.now_playing
            && let Some(bytes) = self.ask_route(&play, route, &known).await?
        {
            let now: Shown = serde_json::from_slice(&bytes).map_err(unplayable)?;
            let m = self.on(&play.module)?;
            sayable(&m, now.title.as_deref(), now.subtitle.as_deref(), now.picture.as_deref()).map_err(unplayable)?;
            said = Some(now);
        }
        let news = inner.still_there(session, |kept| {
            // Something else of the queue may have begun meanwhile: that wasn't asked about.
            if kept.open.as_ref().is_some_and(|o| o.place == play.place)
                && let Some(now) = said
            {
                kept.says(now.title, now.subtitle, now.picture);
            }
            let now = (kept.now.title.clone(), kept.now.subtitle.clone(), kept.now.picture.clone());
            let o = kept.open.as_mut()?;
            o.seen = Instant::now();
            let line = o.playing.subtitle.clone().filter(|s| !s.is_empty());
            let first = || (o.playing.title.trim().to_owned(), line, o.playing.picture.clone());
            let was = o.told.clone().unwrap_or_else(first);
            o.told = Some(now.clone());
            (was != now).then(|| Shown {
                title: (was.0 != now.0).then_some(now.0),
                // An empty one says that there is none any more.
                subtitle: (was.1 != now.1).then(|| now.1.unwrap_or_default()),
                picture: (was.2 != now.2).then(|| now.2.unwrap_or_default()),
            })
        })?;
        Ok(news.map(|s| {
            let address = |r: String| {
                let ours = || inner.ticketed(&play.module, session, &r, &known, &play.playing);
                if r.is_empty() { r } else { format!("/api/v2/modules/{}{}", play.module, ours()) }
            };
            Shown { picture: s.picture.map(address), ..s }
        }))
    }

    /// Takes how far an app's player is. With `keep`, that is where it begins the next time: in the item's history, or
    /// beside the key.
    pub async fn play_moved(&self, session: &str, person: i64, r: PlayReport) -> Result<(), Problem> {
        if !(0.0..=1e9).contains(&r.position) {
            return Err(Problem::mismatch("position is in seconds, 0 or more"));
        }
        let inner = &self.0;
        let play = inner.theirs(session, person).await?;
        let (module, item, key, keeps) = inner.still_there(session, |kept| {
            if let Some(n) = r.place.filter(|n| *n != play.place) {
                let next = kept.open.as_ref().and_then(|o| o.queue.get(n)).cloned();
                let next = next.ok_or_else(|| Problem::mismatch("place is one of the queue"))?;
                kept.goes_to(n, &next);
            }
            kept.now.position = Some(r.position);
            if kept.now.paused != r.paused {
                kept.now.paused = r.paused;
                kept.bell.notify_one();
            }
            let (module, item) = (kept.now.module.clone(), kept.now.item.clone());
            let o = kept.open.as_mut().ok_or_else(|| missing("session", session))?;
            (o.seen, o.reports) = (Instant::now(), true);
            let keeps = o.playing.keep == Some(true) && o.playing.live != Some(true);
            Ok::<_, Problem>((module, item, o.key.clone(), keeps))
        })??;
        if !keeps {
            return Ok(());
        }
        match (item, key) {
            (Some(item), _) => inner.catalogue()?.set_watched(person, item, Some(r.position), r.watched).await,
            (None, Some(key)) => {
                // A guest keeps nothing.
                let guest = inner.server().await?.person(person).await?.profile.as_deref() == Some("guest");
                let place = Some(r.position).filter(|_| r.watched != Some(true));
                if guest { Ok(()) } else { inner.keep_place(&module, person, &key, place).await }
            }
            (None, None) => Ok(()),
        }
    }

    /// Ends what an app's player plays, as when the person closes it. Whether there was such a play of theirs.
    pub fn stop_open(&self, session: &str, person: i64) -> bool {
        let of_theirs = |p: &Kept| p.now.person == person && p.open.is_some();
        let theirs = self.0.plays().get(session).is_some_and(of_theirs);
        if theirs {
            self.0.stop_play(session, "stopped");
        }
        theirs
    }

    /// What a route of the module's answers a player for a person: `None` for 204.
    async fn ask_route(&self, play: &UnderWay, route: &str, person: &Person) -> Result<Option<Vec<u8>>, Problem> {
        let ask = Request::get(route).body(Body::empty()).map_err(unplayable)?;
        // The server's own question: the route was checked to be one that takes a ticket.
        let answer = self.pass_on(&play.module, Some(person.clone()), play.came.clone(), ask, true).await?;
        if answer.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        if !answer.status().is_success() {
            return Err(unplayable(format!("a route answered {}", answer.status())));
        }
        let read = tokio::time::timeout(WITHIN, to_bytes(answer.into_body(), MOST_ANSWER)).await;
        let bytes = read.map_err(|_| unplayable("a route took too long"))?.map_err(unplayable)?;
        Ok(Some(bytes.to_vec()))
    }
}

impl Kept {
    /// Goes on to another of the queue. Each has its own history, and none is the key's that began the queue.
    fn goes_to(&mut self, place: usize, p: &Playing) {
        self.starts(p, None, None);
        if let Some(o) = &mut self.open {
            o.place = place;
        }
        self.bell.notify_one();
    }
}

impl Inner {
    /// Ends the oldest an app plays of a module's when it would have too many.
    fn make_room(&self, module: &str, person: i64, app: Option<i64>) {
        let mut theirs: Vec<(Instant, String)> = {
            let plays = self.plays();
            let same = |p: &&Kept| p.now.module == module && p.now.person == person && p.session == app;
            let open = plays.values().filter(same).filter_map(|p| Some((p.open.as_ref()?.seen, p.now.session.clone())));
            open.collect()
        };
        theirs.sort_unstable();
        let over = (theirs.len() + 1).saturating_sub(MOST_OPEN);
        theirs.iter().take(over).for_each(|(_, id)| self.stop_play(id, "stopped"));
    }

    /// Whether a play whose ticket names it still goes on.
    pub(crate) fn play_there(&self, session: &str) -> bool {
        self.plays.lock().unwrap_or_else(PoisonError::into_inner).contains_key(session)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exactly_one_of_item_and_key_is_named() {
        let of = |item: Option<&str>, key: Option<&str>| PlayRef {
            item: item.map(Into::into),
            key: key.map(Into::into),
            ..Default::default()
        };
        assert_eq!(one_of(&of(Some("7"), None)), Some(Ok("7")));
        assert_eq!(one_of(&of(None, Some("station/7"))), Some(Err("station/7")));
        let long = "k".repeat(201);
        for bad in [of(None, None), of(Some("7"), Some("k")), of(None, Some("")), of(None, Some(&long))] {
            assert_eq!(one_of(&bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_play_nobody_hears_of_stops_counting_and_then_ends() {
        let ago = |secs: u64| Instant::now().checked_sub(Duration::from_secs(secs));
        let open = |seen: Instant, reports: bool| Open {
            key: None,
            playing: Playing { ttl: Some(600), ..Default::default() },
            queue: vec![],
            place: 0,
            told: None,
            came: Came::default(),
            seen,
            reports,
        };
        // A machine that just started has no such long ago.
        let (Some(short), Some(long)) = (ago(130), ago(610)) else { return };
        assert_eq!(open(Instant::now(), true).going(false), Going::On);
        assert_eq!(open(Instant::now(), true).going(true), Going::Still);
        assert_eq!(open(short, true).going(false), Going::Still, "it said how far it was, and stopped saying so");
        assert_eq!(open(short, false).going(false), Going::On, "one that never does is taken to play");
        assert_eq!(open(long, false).going(true), Going::Gone);
    }
}
