// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules play for people (`startSession`): games, or anything else the server doesn't stream itself. Each play
//! is counted against the person's screen time while it isn't paused, and the server ends it, and tells the module
//! (`session.stopped`), once the person may not go on: their time is up, that kind was turned off for them, or they
//! signed out.

use crate::{
    Inner, Modules, guard,
    host::Call,
    server_calls::{Server, account},
};
use serde_json::json;
use std::{
    collections::HashMap,
    future::Future,
    pin::Pin,
    sync::{Arc, MutexGuard, PoisonError},
    time::Duration,
};
use tokio::{sync::Notify, task::AbortHandle};
use witty_api::{
    Problem,
    host::{PlayChange, PlayChangeState, PlaySession, PlayStart, PlayStartKind, events::SESSION_STOPPED},
};

/// The most a module may have playing at once.
pub const MOST_PLAYS: usize = 256;

/// How often a play that goes on is counted: well within the silence that still counts as playing.
const COUNTED: Duration = Duration::from_secs(45);

/// Something a person plays, as the server counts it. It is over when this is dropped.
pub trait Play: Send + Sync {
    /// It still goes on.
    fn goes_on(&self);

    /// Ends when the person's time does.
    fn ended(&self) -> Pin<Box<dyn Future<Output = ()> + Send + '_>>;
}

/// Something a module plays for a person now.
#[derive(Debug, Clone, PartialEq)]
pub struct NowPlaying {
    /// The play session.
    pub session: String,
    /// The module.
    pub module: String,
    /// Who plays.
    pub person: i64,
    /// What kind it is.
    pub kind: PlayStartKind,
    /// The library item, when it is one.
    pub item: Option<String>,
    /// What it's called.
    pub title: String,
    /// Seconds in, or the module's own measure for a game.
    pub position: Option<f64>,
    /// Whether it stands still.
    pub paused: bool,
}

/// A play, and what goes on for it.
pub(crate) struct Kept {
    now: NowPlaying,
    process: String,
    /// The app session of the person's request it was started in.
    session: Option<i64>,
    /// The part of a module it was started through.
    part: Option<crate::Part>,
    /// Rings when what the person may do changed.
    bell: Arc<Notify>,
    task: AbortHandle,
}

impl Drop for Kept {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The plays, by their id.
pub(crate) type Plays = HashMap<String, Kept>;

fn missing(id: &str) -> Problem {
    Problem::new(404, "WM4001", "It isn't there", format!("there is no session {id:?}"))
}

/// Why the server ended a play, as `session.stopped` says it.
fn reason(p: &Problem) -> &'static str {
    match p.code.as_str() {
        "WM4012" => "screen-time",
        "WM4013" => "kind-off",
        // Without an account too, nobody is signed in.
        "WM4014" | "WM4001" => "signed-out",
        _ => "server",
    }
}

fn kind_off() -> Problem {
    Problem::new(403, "WM4013", "This is turned off for them", "the person's limits don't let them play this")
}

impl Inner {
    fn plays(&self) -> MutexGuard<'_, Plays> {
        self.plays.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `startSession`.
    pub(crate) async fn start_session(self: Arc<Self>, c: &Call, b: PlayStart) -> Result<PlaySession, Problem> {
        let person = self.acting_for(c, &b.person).await?;
        let account = account(&person.id)?;
        if b.title.trim().is_empty() || b.title.chars().count() > 200 {
            return Err(Problem::mismatch("title is 1 to 200 characters"));
        }
        // What it says it plays doesn't matter: a module about games is one to play games with.
        if self.module_of(c).is_ok_and(|m| guard::kept_out(&m.manifest, &person)) {
            return Err(kind_off());
        }
        if let Some(item) = &b.item {
            let library = self.library.get().ok_or_else(|| Problem::not_answered("startSession with an item"))?;
            if library.item(item, Some(&person)).await?.is_none() {
                return Err(Problem::new(404, "WM4001", "It isn't there", format!("there is no item {item:?}")));
            }
        }
        let server = self.server().await?;
        let play = server.play(account, b.kind).await?;
        let part = crate::host::token_now().and_then(|t| self.token_for(&t)).and_then(|(_, part)| part);
        let id = format!("play-{}", &witty_hostkit::secret()[..16]);
        let now = NowPlaying {
            session: id.clone(),
            module: c.module.clone(),
            person: account,
            kind: b.kind,
            item: b.item,
            title: b.title,
            position: None,
            paused: false,
        };
        let mut plays = self.plays();
        if !self.process_lives(&c.module, &c.process) {
            return Err(Problem::new(503, "WM5004", "The module is off", format!("{} has stopped", c.process)));
        }
        if plays.values().filter(|p| p.now.module == c.module).count() >= MOST_PLAYS {
            let why = format!("the module may have at most {MOST_PLAYS} play sessions");
            return Err(Problem::new(429, "WM5007", "Too many play sessions", why).fix("End the ones that are over."));
        }
        let bell = Arc::new(Notify::new());
        // It takes the list to end a play, so it can't get ahead of its own entry.
        let task = tokio::spawn(follow(Arc::downgrade(&self), server, id.clone(), account, b.kind, play, bell.clone()));
        let (process, session) = (c.process.clone(), c.session);
        let kept = Kept { now, process, session, part, bell, task: task.abort_handle() };
        plays.insert(id.clone(), kept);
        Ok(PlaySession { session: id })
    }

    /// Does something with one of the calling module's plays: a call for a person reaches only that person's.
    fn with_play<T>(&self, c: &Call, id: &str, f: impl FnOnce(&mut Plays) -> T) -> Result<T, Problem> {
        let mut plays = self.plays();
        let theirs =
            |p: &Kept| p.now.module == c.module && c.person.as_ref().is_none_or(|a| a.id == p.now.person.to_string());
        if !plays.get(id).is_some_and(theirs) {
            return Err(missing(id));
        }
        Ok(f(&mut plays))
    }

    /// `changeSession`.
    pub(crate) fn change_session(&self, c: &Call, id: &str, b: &PlayChange) -> Result<(), Problem> {
        if b.position.is_some_and(|p| !p.is_finite() || p < 0.0) {
            return Err(Problem::mismatch("position is 0 or more"));
        }
        if b.title.as_ref().is_some_and(|t| t.trim().is_empty() || t.chars().count() > 200) {
            return Err(Problem::mismatch("title is 1 to 200 characters"));
        }
        self.with_play(c, id, |plays| {
            let Some(p) = plays.get_mut(id) else { return };
            p.now.position = b.position.or(p.now.position);
            if let Some(t) = &b.title {
                p.now.title = t.trim().to_owned();
            }
            if let Some(s) = b.state {
                p.now.paused = s == PlayChangeState::Paused;
                p.bell.notify_one();
            }
        })
    }

    /// `endSession`.
    pub(crate) fn end_session(&self, c: &Call, id: &str) -> Result<(), Problem> {
        self.with_play(c, id, |plays| drop(plays.remove(id)))
    }

    /// The server ends a play, and tells its module why.
    fn stop_play(&self, id: &str, why: &str) {
        let Some(p) = self.plays().remove(id) else { return };
        self.tell(&p.now.module, SESSION_STOPPED, json!({ "session": id, "reason": why }));
    }

    /// Ends what a process that stopped was playing: nobody is left to tell.
    pub(crate) fn end_plays(&self, module: &str, process: &str) {
        self.plays().retain(|_, p| p.now.module != module || p.process != process);
    }

    /// Ends what was started in an app session that ended. The others look whether their person may still play: this
    /// may have been where they were signed in.
    pub(crate) fn end_plays_of(&self, session: i64) {
        let over: Vec<String> = {
            let plays = self.plays();
            plays.values().filter(|p| p.session.is_none()).for_each(|p| p.bell.notify_one());
            plays.iter().filter(|(_, p)| p.session == Some(session)).map(|(id, _)| id.clone()).collect()
        };
        over.iter().for_each(|id| self.stop_play(id, "signed-out"));
    }

    /// Whether the person of a play may go on with what they play: the item, and the part of the module they started it
    /// through. Whether they may play at all is [`Server::play`]'s to say.
    async fn plays_on(&self, id: &str) -> Result<(), Problem> {
        let asked = self.plays().get(id).map(|p| (p.now.clone(), p.part.clone()));
        let Some((now, part)) = asked else { return Ok(()) };
        let person = self.server().await?.person(now.person).await?;
        let m = self.running.read().unwrap_or_else(PoisonError::into_inner).get(&now.module).cloned();
        let may = m.is_some_and(|m| !guard::kept_out(&m.manifest, &person))
            && part.is_none_or(|part| self.part_allowed(&part, &person))
            && self.item_allowed(now.item.as_deref(), &person).await;
        if may { Ok(()) } else { Err(kind_off()) }
    }

    fn paused(&self, id: &str) -> bool {
        self.plays().get(id).is_none_or(|p| p.now.paused)
    }
}

/// Counts a play while it goes on, and ends it once the server says its person may not go on.
async fn follow(
    inner: std::sync::Weak<Inner>,
    server: Arc<dyn Server>,
    id: String,
    person: i64,
    kind: PlayStartKind,
    mut play: Arc<dyn Play>,
    bell: Arc<Notify>,
) {
    loop {
        let paused = match inner.upgrade() {
            Some(i) => i.paused(&id),
            None => return,
        };
        // Paused, it waits without waking up.
        let count = async { if paused { std::future::pending().await } else { tokio::time::sleep(COUNTED).await } };
        tokio::select! {
            () = count => {
                play.goes_on();
                continue;
            }
            () = play.ended() => {}
            () = bell.notified() => {}
        }
        // What they may do changed, or their time seems to be up: ask again. The old one is let go only then, so that
        // nobody hears that playing stopped in between.
        let may = match inner.upgrade() {
            Some(i) => i.plays_on(&id).await,
            None => return,
        };
        let next = match may {
            Ok(()) => server.play(person, kind).await,
            Err(p) => Err(p),
        };
        match next {
            Ok(next) => play = next,
            Err(p) => {
                if let Some(i) = inner.upgrade() {
                    i.stop_play(&id, reason(&p));
                }
                return;
            }
        }
    }
}

impl Modules {
    /// What a person may do changed: what modules play and stream for them, and the sockets open for them, go on only if
    /// they still may.
    pub fn person_changed(&self, person: i64) {
        self.0.people.send_replace(());
        let inner = Arc::clone(&self.0);
        tokio::spawn(async move { inner.end_refused(person).await });
        self.0.plays().values().filter(|p| p.now.person == person).for_each(|p| p.bell.notify_one());
    }

    /// What modules play for people now.
    pub fn now_playing(&self) -> Vec<NowPlaying> {
        self.0.plays().values().map(|p| p.now.clone()).collect()
    }
}
