// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Whose turn it is. One library at a time has its folders listed; reading files and looking titles up come after,
//! once no library waits to be listed, a short batch at a time and one library after another.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tokio::sync::Notify;

/// A library whose page was opened this lately goes first.
const OPENED: Duration = Duration::from_secs(60);
/// How many batches of one lane run at once on a machine with room to spare.
const WIDTH: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lane {
    /// Listing folders and storing titles: never two at once.
    List,
    /// Reading files: ffprobe and FFmpeg.
    Read,
    /// Looking titles up.
    Look,
}

/// What a scan asks a turn for.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Ask {
    pub library: i64,
    pub lane: Lane,
    /// A small scan of what changed goes ahead of long work.
    pub small: bool,
    /// One batch at a time: a small or saving machine, or somebody is being served.
    pub alone: bool,
}

#[derive(Default)]
struct State {
    waiting: Vec<(u64, Ask)>,
    running: [usize; 3],
    held: usize,
    ticket: u64,
    opened: HashMap<i64, Instant>,
}

impl State {
    fn rank(&self, (ticket, ask): &(u64, Ask)) -> (bool, u64) {
        let opened = self.opened.get(&ask.library).is_some_and(|at| at.elapsed() < OPENED);
        (!(ask.small || opened), *ticket)
    }

    fn listing_waits(&self) -> bool {
        self.waiting.iter().any(|(_, a)| a.lane == Lane::List)
    }

    fn may(&self, ticket: u64) -> bool {
        let Some(me) = self.waiting.iter().find(|w| w.0 == ticket) else { return false };
        let ask = me.1;
        let [list, read, look] = self.running;
        let room = match ask.lane {
            Lane::List => list == 0,
            lane => {
                let here = if lane == Lane::Read { read } else { look };
                !self.listing_waits() && if ask.alone { list + read + look == 0 } else { here < WIDTH }
            }
        };
        let alike = |lane: Lane| lane == ask.lane || ask.alone && ask.lane != Lane::List && lane != Lane::List;
        let mine = self.rank(me);
        self.held == 0 && room && !self.waiting.iter().any(|w| alike(w.1.lane) && self.rank(w) < mine)
    }
}

#[derive(Default)]
pub(crate) struct Turns {
    state: Mutex<State>,
    changed: Notify,
}

impl Turns {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        let out = f(&mut self.state());
        self.changed.notify_waiters();
        out
    }

    /// Waits for a turn; `queued` is called once if it isn't free at once. Dropping the future leaves the queue.
    pub(crate) async fn take(self: &Arc<Self>, ask: Ask, queued: impl FnOnce()) -> Turn {
        let ticket = self.change(|s| {
            s.ticket += 1;
            s.waiting.push((s.ticket, ask));
            s.ticket
        });
        let place = Place { turns: self, ticket };
        let mut queued = Some(queued);
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let got = {
                let mut s = self.state();
                let may = s.may(ticket);
                if may {
                    s.waiting.retain(|w| w.0 != ticket);
                    s.running[ask.lane as usize] += 1;
                }
                may
            };
            if got {
                break;
            }
            if let Some(queued) = queued.take() {
                queued();
            }
            changed.await;
        }
        drop(place);
        Turn { turns: Arc::clone(self), lane: ask.lane }
    }

    /// Whether a library waits to have its folders listed: other work makes way.
    pub(crate) fn listing_waits(&self) -> bool {
        self.state().listing_waits()
    }

    /// How many libraries are listed before this one.
    pub(crate) fn ahead(&self, library: i64) -> usize {
        let s = self.state();
        let listing = |w: &&(u64, Ask)| w.1.lane == Lane::List;
        let Some(mine) = s.waiting.iter().filter(listing).find(|w| w.1.library == library) else { return 0 };
        let mine = s.rank(mine);
        s.running[Lane::List as usize] + s.waiting.iter().filter(listing).filter(|w| s.rank(w) < mine).count()
    }

    /// Somebody has this library's page open.
    pub(crate) fn opened(&self, library: i64) {
        self.change(|s| {
            s.opened.retain(|_, at| at.elapsed() < OPENED);
            s.opened.insert(library, Instant::now());
        });
    }

    /// No turn is given while this is held; it is there once those under way have ended.
    pub(crate) async fn hold(self: &Arc<Self>) -> Held {
        self.change(|s| s.held += 1);
        let held = Held { turns: Arc::clone(self) };
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if self.state().running == [0; 3] {
                return held;
            }
            changed.await;
        }
    }
}

struct Place<'a> {
    turns: &'a Turns,
    ticket: u64,
}

impl Drop for Place<'_> {
    fn drop(&mut self) {
        self.turns.change(|s| s.waiting.retain(|w| w.0 != self.ticket));
    }
}

/// A turn, given back when dropped.
pub(crate) struct Turn {
    turns: Arc<Turns>,
    lane: Lane,
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.turns.change(|s| s.running[self.lane as usize] -= 1);
    }
}

/// Keeps every scan waiting until dropped.
pub struct Held {
    turns: Arc<Turns>,
}

impl std::fmt::Debug for Held {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Held")
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        self.turns.change(|s| s.held -= 1);
    }
}
