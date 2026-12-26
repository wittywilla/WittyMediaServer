// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Rooms: a module names one of its programs and the files it needs (`startRoom`), and the host kit starts it in a
//! closed room. The module never starts it itself.
//!
//! What closes a room, holds a start to the manifest and opens its files is the host kit's, behind [`Rooms`] (`kit.rs`). Here is the server's side: which media and native files a module may name (`find.rs`), how many
//! rooms there are in all, that a room ends with the process that asked for it and with the module, that the module
//! hears of each end once, and the list an administrator sees.

mod find;
mod kit;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
    time::Duration,
};

use jiff::Timestamp;
use tokio::{sync::watch, task::JoinHandle};
use witty_api::{
    Problem,
    host::{RoomEnded, RoomEndedWhy, RoomStart, RoomStarted, RoomSupport},
};
use witty_hostkit::process::Process;

pub use find::Finder;
pub use kit::{Doing, Ended, Facts, Find, Owner, Rooms};

use crate::{
    Inner, Modules, Running, events,
    host::Call,
    manage::{Actor, note},
};

/// The most rooms on the server at once, of all modules together.
pub const MOST_ROOMS: usize = 32;
/// How long a module that stops waits for its rooms: longer than a room has to end by itself.
const ENDING: Duration = Duration::from_secs(10);

/// Makes the rooms of a server: with the folder their channels go in, and who hears that one ended.
#[derive(Clone)]
pub struct Making(Arc<dyn Fn(PathBuf, Ended) -> Arc<dyn Rooms> + Send + Sync>);

impl Making {
    /// Makes them with `f`.
    pub fn new(f: impl Fn(PathBuf, Ended) -> Arc<dyn Rooms> + Send + Sync + 'static) -> Making {
        Making(Arc::new(f))
    }
}

impl Default for Making {
    fn default() -> Making {
        Making::new(kit::made)
    }
}

impl std::fmt::Debug for Making {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Making")
    }
}

/// A room as an administrator sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomSeen {
    /// Its id.
    pub id: String,
    /// The module that had it started.
    pub module: String,
    /// That module's name.
    pub module_name: String,
    /// The room's name in the module's manifest.
    pub room: String,
    /// What it is for, as the module says it.
    pub why: String,
    /// Since when it runs.
    pub since: Timestamp,
    /// The most memory it may use, in MB.
    pub memory_mb: u64,
    /// The longest it may run, in seconds.
    pub seconds: u64,
    /// Whether it has the graphics card.
    pub gpu: bool,
}

/// Keeps a module's process from being stopped for having nothing to do.
struct Busy(JoinHandle<()>);

impl Busy {
    fn with(p: Process) -> Busy {
        Busy(tokio::spawn(async move {
            let _lease = p.acquire().await;
            std::future::pending::<()>().await;
        }))
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// What the server itself knows of a room; the rest its maker says ([`Facts`]).
struct Named {
    id: String,
    module: String,
    module_name: String,
    room: String,
    why: String,
}

/// A room, or the place taken for one that is being started.
struct Kept {
    /// Which it is. Its id is empty until it runs.
    seen: Named,
    process: String,
    running: Arc<Running>,
    /// Its process or its module has stopped, so it has to end.
    over: bool,
    /// Its start was answered with an error, so its module isn't told of its end.
    unheard: bool,
    _busy: Option<Busy>,
}

#[derive(Default)]
struct All {
    next: u64,
    rooms: BTreeMap<u64, Kept>,
    /// Rooms that ended before their start was answered, by module and id.
    early: BTreeSet<(String, String)>,
}

/// The rooms there are.
pub(crate) struct Keeper {
    maker: Arc<dyn Rooms>,
    all: Mutex<All>,
    /// Told whenever one is gone.
    gone: watch::Sender<()>,
}

impl Keeper {
    /// The rooms of the server whose modules are `inner`, with their channels in `dir`.
    pub(crate) fn new(making: &Making, dir: PathBuf, inner: Weak<Inner>) -> Keeper {
        let ended: Ended = Arc::new(move |module: &str, how: RoomEnded| {
            if let Some(inner) = inner.upgrade() {
                inner.rooms.ended(module, how);
            }
        });
        Keeper { maker: (making.0)(dir, ended), all: Mutex::default(), gone: watch::Sender::new(()) }
    }

    fn lock(&self) -> MutexGuard<'_, All> {
        self.all.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The folder a module's channels are in, there before the module starts. Its box opens this one and no other.
    pub(crate) fn folder(&self, module: &str) -> std::io::Result<PathBuf> {
        self.maker.folder(module)
    }

    /// A room has ended: it goes off the list, and its module hears of it, once.
    fn ended(&self, module: &str, mut how: RoomEnded) {
        // What is taken off is let go only once the list is free: it may be the last of a module that stopped.
        let _kept = {
            // Taken off and told in one go: a module that stops goes on only after both.
            let mut all = self.lock();
            let its = |k: &Kept| k.seen.module == module && k.seen.id == how.id;
            let key = all.rooms.iter().find(|(_, k)| its(k)).map(|(key, _)| *key);
            let kept = key.and_then(|key| all.rooms.remove(&key));
            let running = match &kept {
                Some(kept) => {
                    // It was ended by itself, for its process.
                    if kept.over && how.why == RoomEndedWhy::Stopped {
                        how.why = RoomEndedWhy::Module;
                    }
                    (!kept.unheard).then(|| kept.running.clone())
                }
                None => {
                    let starting = all.rooms.values().find(|k| k.seen.module == module && k.seen.id.is_empty());
                    let running = starting.map(|k| k.running.clone());
                    running.filter(|_| all.early.insert((module.to_owned(), how.id.clone())))
                }
            };
            tracing::info!(module, id = how.id, why = ?how.why, code = how.code, "a room ended");
            if let Some(running) = &running {
                match serde_json::to_value(&how) {
                    Ok(data) => events::tell_one(module, running, witty_api::host::events::ROOM_ENDED, data),
                    Err(error) => tracing::error!(%error, "how a room ended can't be told"),
                }
            }
            (kept, running)
        };
        self.gone.send_replace(());
    }

    /// Takes a room off the list without a word, such as one that never started.
    fn forget(&self, key: u64) {
        let _kept = {
            let mut all = self.lock();
            let kept = all.rooms.remove(&key);
            if let Some(module) = kept.as_ref().map(|k| &k.seen.module)
                && !all.rooms.values().any(|k| k.seen.module == *module && k.seen.id.is_empty())
            {
                all.early.retain(|(m, _)| m != module);
            }
            kept
        };
        self.gone.send_replace(());
    }

    /// A room was started in the place taken for it. Whether its module still wants it.
    fn started(&self, key: u64, id: &str) -> bool {
        let mut all = self.lock();
        let Some(kept) = all.rooms.get_mut(&key) else { return false };
        kept.seen.id = id.to_owned();
        if kept.over {
            kept.unheard = true;
            return false;
        }
        kept._busy = kept.running.processes.get(&kept.process).cloned().map(Busy::with);
        let at = (kept.seen.module.clone(), id.to_owned());
        if all.early.contains(&at) {
            // It has ended already, and its module was told.
            drop(all);
            self.forget(key);
        }
        true
    }
}

/// A place that was taken for a room. Dropped before the room is there, it is given back.
struct Taken {
    inner: Weak<Inner>,
    key: u64,
    given: bool,
}

impl Drop for Taken {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.upgrade().filter(|_| !self.given) {
            inner.rooms.forget(self.key);
        }
    }
}

fn off(module: &str) -> Problem {
    Problem::new(503, "WM5004", "The module is off", format!("{module} is stopping"))
}

/// Starts a room in the place taken for it. One whose module stopped meanwhile is ended again.
async fn begin(owner: Owner, finder: Finder, mut taken: Taken, start: RoomStart) -> Result<RoomStarted, Problem> {
    let inner = taken.inner.upgrade().ok_or_else(|| off(&owner.module))?;
    let answer = inner.rooms.maker.start(&owner, &finder, start).await?;
    if inner.rooms.started(taken.key, &answer.id) {
        taken.given = true;
        return Ok(answer);
    }
    // By its id: the module may be on again, with other rooms.
    match inner.rooms.maker.stop(&owner.module, &answer.id).await {
        // The place is free once the room has ended, which the module waits for.
        Ok(()) => taken.given = true,
        Err(p) => tracing::debug!(module = owner.module, why = p.detail, "a room that came too late had ended already"),
    }
    Err(off(&owner.module))
}

impl Inner {
    /// `getRoomSupport`.
    pub(crate) async fn room_support(&self) -> RoomSupport {
        self.rooms.maker.support().await
    }

    /// `startRoom`. That the module has `rooms.run` was looked at with its token.
    pub(crate) async fn start_room(&self, c: &Call, b: RoomStart) -> Result<RoomStarted, Problem> {
        let m = self.module_of(c)?;
        // Data kept from when it was allowed some isn't its to give away.
        if (b.write.is_some() || b.read.iter().any(|r| r.data.is_some())) && !c.capabilities.iter().any(|x| x == "data")
        {
            return Err(find::refused("the module may not keep data"));
        }
        // One without data of its own has nothing to name there: its folder is one that stays empty.
        let data = if c.capabilities.iter().any(|x| x == "data") {
            self.data.join(&c.module)
        } else {
            let none = crate::boxed::own(self.run.path().join(".none"));
            none.map_err(|e| Problem::new(500, "WM5001", "The process didn't start", e.to_string()))?
        };
        // Where the system says on the channel itself who may open it, it is told which box may.
        #[cfg(windows)]
        let sandbox = m.boxes.get(&c.process).map(|b| b.contained.sandbox.clone());
        #[cfg(not(windows))]
        let sandbox = None;
        let owner =
            Owner { module: c.module.clone(), rooms: m.manifest.rooms.clone(), package: m.dir.clone(), data, sandbox };
        let finder = Finder::new(self.me.clone(), c, m.clone());
        let taken = self.take_room(c, &m, &b)?;
        // Apart from the call: one that is given up neither leaves a room nobody knows of nor keeps the place.
        let started = self.tasks.spawn(begin(owner, finder, taken, b)).await;
        started.map_err(|e| {
            Problem::new(
                500,
                "WM3004",
                "The server couldn't do that. Try again, or check Settings, Logs.",
                e.to_string(),
            )
        })?
    }

    /// Takes a place for a room, when the server has one left. Everything is looked at while the list is held, so
    /// starts at the same time can't share the last one, and a module that is stopping gets none.
    fn take_room(&self, c: &Call, m: &Arc<Running>, b: &RoomStart) -> Result<Taken, Problem> {
        let mut all = self.rooms.lock();
        let still = |r: &Arc<Running>| Arc::ptr_eq(r, m);
        if !self.running.read().unwrap_or_else(PoisonError::into_inner).get(&c.module).is_some_and(still)
            || !self.process_lives(&c.module, &c.process)
        {
            return Err(off(&c.module));
        }
        if all.rooms.len() >= MOST_ROOMS {
            let why = format!("the server has {MOST_ROOMS} rooms, the most of all modules together");
            return Err(Problem::new(409, "WM4068", "Too many rooms", why).fix("Stop a room, or start this one later."));
        }
        let listed = m.manifest.rooms.get(&b.room);
        let seen = Named {
            id: String::new(),
            module: c.module.clone(),
            module_name: m.manifest.name.clone(),
            room: b.room.clone(),
            why: listed.map(|r| r.why.clone()).unwrap_or_default(),
        };
        let key = all.next;
        all.next += 1;
        let kept =
            Kept { seen, process: c.process.clone(), running: m.clone(), over: false, unheard: false, _busy: None };
        all.rooms.insert(key, kept);
        Ok(Taken { inner: self.me.clone(), key, given: false })
    }

    /// `stopRoom`. Another module's room answers as one that isn't there.
    pub(crate) async fn stop_room(&self, c: &Call, id: &str) -> Result<(), Problem> {
        self.rooms.maker.stop(&c.module, id).await
    }

    /// Ends the rooms a process of a module had started, as that process has stopped.
    pub(crate) fn end_rooms_of(&self, module: &str, process: &str) {
        let ids: Vec<String> = {
            let mut all = self.rooms.lock();
            let its = all.rooms.values_mut().filter(|k| k.seen.module == module && k.process == process && !k.over);
            its.map(|k| {
                k.over = true;
                k.seen.id.clone()
            })
            .filter(|id| !id.is_empty())
            .collect()
        };
        let (maker, module) = (self.rooms.maker.clone(), module.to_owned());
        if !ids.is_empty() {
            self.tasks.spawn(async move {
                for id in ids {
                    if let Err(p) = maker.stop(&module, &id).await {
                        tracing::debug!(module, why = p.detail, "a room had ended already");
                    }
                }
            });
        }
    }

    /// Ends the rooms of a module that is going, and waits until they are gone. It is off the list of those that run
    /// already, so no other room of its starts; one that is being started ends as soon as it has.
    pub(crate) async fn end_rooms(&self, module: &str) {
        let mut gone = self.rooms.gone.subscribe();
        self.rooms.lock().rooms.values_mut().filter(|k| k.seen.module == module).for_each(|k| k.over = true);
        let all_gone = async {
            self.rooms.maker.end(module).await;
            while self.rooms.lock().rooms.values().any(|k| k.seen.module == module) {
                if gone.changed().await.is_err() {
                    return;
                }
            }
        };
        if tokio::time::timeout(ENDING, all_gone).await.is_err() {
            tracing::error!(module, "a room of a module that stopped doesn't end");
            // The module may start again with the same list of events, so nothing of the old one writes there any more.
            let _left: Vec<Kept> = {
                let mut all = self.rooms.lock();
                all.rooms.extract_if(.., |_, k| k.seen.module == module).map(|(_, k)| k).collect()
            };
        }
    }
}

impl Modules {
    /// Whether this server can close a room, and what it lacks.
    pub async fn room_support(&self) -> RoomSupport {
        self.0.room_support().await
    }

    /// The rooms that run now, the oldest first.
    pub fn rooms(&self) -> Vec<RoomSeen> {
        let there = self.0.rooms.maker.list();
        let all = self.0.rooms.lock();
        // One its maker no longer has is about to be taken off.
        let seen = all.rooms.values().filter_map(|k| {
            let is = there.iter().find(|f| f.id == k.seen.id)?;
            Some(RoomSeen {
                id: is.id.clone(),
                module: k.seen.module.clone(),
                module_name: k.seen.module_name.clone(),
                room: k.seen.room.clone(),
                why: k.seen.why.clone(),
                since: is.since,
                memory_mb: is.memory_mb,
                seconds: is.seconds,
                gpu: is.gpu,
            })
        });
        seen.collect()
    }

    /// Ends a room for an administrator, and keeps a line of who did. Whether there was such a room.
    pub async fn end_room(&self, id: &str, by: &Actor) -> Result<bool, crate::Error> {
        let Some(room) = self.rooms().into_iter().find(|r| r.id == id) else { return Ok(false) };
        match self.0.rooms.maker.stop(&room.module, id).await {
            Ok(()) => {}
            Err(p) if p.status == 404 => return Ok(false),
            Err(p) => return Err(crate::Error::Invalid(p.detail)),
        }
        let by = by.clone();
        let line =
            move |tx: &rusqlite::Transaction<'_>| note(tx, &room.module, "room-ended", None, &by, Some(&room.room));
        self.0.db.write(line).await?;
        Ok(true)
    }
}

/// The folder all channels are under: the server's own, which no module's box opens.
pub(crate) fn channels(run: &Path) -> PathBuf {
    // No module's id has a dot in front.
    run.join(".rooms")
}
