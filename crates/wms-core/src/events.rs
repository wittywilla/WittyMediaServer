// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Live events: what changed, told to every signed-in device that's listening.
//!
//! An event says what to ask for again, and never carries anything its listener couldn't ask for.

use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::sync::broadcast::{self, error::RecvError};

use crate::{Core, Error, Task, Viewer};

/// How many events are kept for devices that come back.
const KEPT: usize = 256;

/// How many a slow device may fall behind before it has to ask for everything again.
const BEHIND: usize = 64;

/// The most streams one session may hold. A browser has one for each tab.
const STREAMS: usize = 8;

/// How often a stream looks again whether its session is still good. Changes are told at once. This is for the time
/// a session runs out, and it keeps one that's in use from running out.
const LOOK_AGAIN: Duration = Duration::from_secs(30 * 60);

/// Something that changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// Some events were missed, or this is the first: ask for everything again.
    Resync,
    /// This account, or its limits.
    Me(i64),
    /// The server's name or settings.
    Server,
    /// The list of accounts.
    Accounts,
    /// A library was added, changed or deleted.
    Libraries(i64),
    /// How a task is doing.
    Task(Box<Task>),
    /// Items in a library were added, changed or removed.
    Items {
        /// The library.
        library: i64,
    },
    /// The play queue of one of an account's sessions changed, to this version.
    Queue {
        /// The account.
        account: i64,
        /// The queue's new version.
        version: i64,
    },
    /// Where an account got to in something it plays, or what it has watched.
    Progress {
        /// The account.
        account: i64,
    },
    /// A module was installed, removed, turned on or off, or updated.
    Module(String),
    /// A module's settings: an account's own, or the server's when there is none.
    ModuleSettings {
        /// The module.
        module: String,
        /// Whose.
        account: Option<i64>,
    },
    /// A copy for keeping on a device is ready.
    Offline {
        /// The account that asked for it.
        account: i64,
        /// The title.
        item: i64,
    },
    /// An account's notifications changed, to this version.
    Notifications {
        /// The account.
        account: i64,
        /// Their new version.
        version: i64,
    },
}

impl Change {
    fn is_for(&self, viewer: &Viewer) -> bool {
        match self {
            Change::Resync | Change::Server | Change::Module(_) => true,
            Change::Me(account) => *account == viewer.account.id,
            Change::Accounts => viewer.account.role.is_adult(),
            Change::Libraries(library) => viewer.limits.allows_library(*library),
            Change::Task(task) => task.is_for(viewer),
            Change::Items { library } => viewer.limits.allows_library(*library),
            Change::ModuleSettings { account: Some(account), .. } => *account == viewer.account.id,
            Change::ModuleSettings { account: None, .. } => viewer.is_admin(),
            Change::Progress { account }
            | Change::Queue { account, .. }
            | Change::Offline { account, .. }
            | Change::Notifications { account, .. } => *account == viewer.account.id,
        }
    }
}

#[derive(Debug)]
struct Sent {
    number: u64,
    change: Change,
}

#[derive(Debug, Clone)]
enum Signal {
    Sent(Arc<Sent>),
    CheckAccount(i64),
    CheckSession(i64),
    Stop,
}

#[derive(Debug)]
pub(crate) struct Hub {
    /// Tells this run's event ids from an earlier run's.
    run: String,
    history: Mutex<History>,
    signals: broadcast::Sender<Signal>,
    streams: Mutex<HashMap<i64, usize>>,
    stopping: AtomicBool,
}

#[derive(Debug, Default)]
struct History {
    last: u64,
    /// The last one that was let go to make room.
    gone: u64,
    kept: VecDeque<Arc<Sent>>,
}

impl Hub {
    pub(crate) fn new(run: String) -> Hub {
        Hub {
            run,
            history: Mutex::default(),
            signals: broadcast::channel(BEHIND).0,
            streams: Mutex::default(),
            stopping: AtomicBool::new(false),
        }
    }

    fn send(&self, change: Change) {
        // Held while sending, so that events are sent in the order of their numbers, and a stream that starts now
        // gets each one either from what's kept or as it's sent.
        let mut history = self.history.lock().unwrap_or_else(PoisonError::into_inner);
        if let Change::Task(task) = &change {
            // Only the latest of each task is worth keeping.
            history.kept.retain(|sent| !matches!(&sent.change, Change::Task(old) if old.id == task.id));
        }
        history.last += 1;
        let sent = Arc::new(Sent { number: history.last, change });
        if history.kept.len() == KEPT {
            history.gone = history.kept.pop_front().map_or(0, |sent| sent.number);
        }
        history.kept.push_back(Arc::clone(&sent));
        // Nobody listening isn't an error.
        let _ = self.signals.send(Signal::Sent(sent));
    }

    pub(crate) fn check_account(&self, account: i64) {
        let _ = self.signals.send(Signal::CheckAccount(account));
    }

    pub(crate) fn check_session(&self, session: i64) {
        let _ = self.signals.send(Signal::CheckSession(session));
    }

    fn id(&self, number: u64) -> String {
        format!("{}-{number}", self.run)
    }

    /// The events after `last`, when all of them are still known.
    fn after(&self, history: &History, last: &str) -> Option<VecDeque<Arc<Sent>>> {
        let number: u64 = last.strip_prefix(&self.run)?.strip_prefix('-')?.parse().ok()?;
        let complete = (history.gone..=history.last).contains(&number);
        complete.then(|| history.kept.iter().filter(|sent| sent.number > number).cloned().collect())
    }
}

/// One device's stream of events.
#[derive(Debug)]
pub struct Events {
    core: Core,
    viewer: Viewer,
    signals: broadcast::Receiver<Signal>,
    waiting: VecDeque<Arc<Sent>>,
    /// The last event that was passed on or skipped.
    last: u64,
    resync: bool,
    /// Whether to look again at who this is for, before passing on anything more.
    check: bool,
    checked: Instant,
}

impl Core {
    /// Tells every device signed in, that may know, that something changed. Areas outside the core call it too.
    pub fn tell(&self, change: Change) {
        self.inner.hub.send(change);
    }

    /// A stream of what changes from now on, or from after `last`, the id of the last event the device saw.
    pub fn events(&self, viewer: &Viewer, last: Option<&str>) -> Result<Events, Error> {
        let hub = &self.inner.hub;
        {
            let mut streams = hub.streams.lock().unwrap_or_else(PoisonError::into_inner);
            let open = streams.entry(viewer.session).or_insert(0);
            if *open >= STREAMS {
                return Err(Error::Conflict("This device is listening in too many places already."));
            }
            *open += 1;
        }
        let history = hub.history.lock().unwrap_or_else(PoisonError::into_inner);
        let missed = last.and_then(|last| hub.after(&history, last));
        Ok(Events {
            core: self.clone(),
            viewer: viewer.clone(),
            signals: hub.signals.subscribe(),
            resync: missed.is_none(),
            waiting: missed.unwrap_or_default(),
            last: history.last,
            // The session was checked before this began to listen, and may have ended in between.
            check: true,
            checked: Instant::now(),
        })
    }

    /// Whether the server is stopping, for a stream of another kind to end with the rest.
    pub fn is_stopping(&self) -> bool {
        self.inner.hub.stopping.load(Ordering::Acquire)
    }

    /// Done once a session has ended, or the server is stopping: for what's open for as long as someone is signed in.
    pub async fn session_over(&self, session: i64) {
        self.session_over_or(session, |_| false).await;
    }

    /// The same, or once `changed` says that whoever is signed in there isn't as they were, such as in their limits.
    pub async fn session_over_or(&self, session: i64, changed: impl Fn(&Viewer) -> bool) {
        let mut signals = self.inner.hub.signals.subscribe();
        loop {
            if self.is_stopping() || !matches!(self.viewer_of(session).await, Ok(Some(v)) if !changed(&v)) {
                return;
            }
            let look = async {
                loop {
                    match signals.recv().await {
                        Ok(Signal::Sent(_)) => {}
                        Ok(Signal::CheckSession(s)) if s != session => {}
                        _ => return,
                    }
                }
            };
            let _ = tokio::time::timeout(LOOK_AGAIN, look).await;
        }
    }

    /// Ends every stream and asks every task to stop, because the server is stopping.
    pub fn stop(&self) {
        self.inner.hub.stopping.store(true, Ordering::Release);
        let _ = self.inner.hub.signals.send(Signal::Stop);
        self.inner.tasks.stop();
    }
}

/// Waits for the server's name or settings to change. For areas outside the core that follow them, such as finding
/// the server on the home network.
#[derive(Debug)]
pub struct ServerWatch {
    signals: broadcast::Receiver<Signal>,
}

impl ServerWatch {
    /// Waits until the server's name or settings changed, and says so with `true`. `false` when the server is stopping.
    /// Asleep until then; a change made between two calls is not lost.
    pub async fn changed(&mut self) -> bool {
        loop {
            match self.signals.recv().await {
                Ok(Signal::Sent(sent)) if sent.change == Change::Server => return true,
                Ok(Signal::Stop) | Err(RecvError::Closed) => return false,
                // Some were missed, and one of them may have been this.
                Err(RecvError::Lagged(_)) => return true,
                Ok(_) => {}
            }
        }
    }
}

impl Core {
    /// Starts watching for changes to the server's name or settings, from now on.
    pub fn watch_server(&self) -> ServerWatch {
        ServerWatch { signals: self.inner.hub.signals.subscribe() }
    }
}

impl Events {
    /// The next event for this device, with its id. `None` when the stream is over: the session ended, or the server
    /// is stopping.
    ///
    /// It can be given up on at any time, and asked again, without missing anything.
    pub async fn next(&mut self) -> Result<Option<(String, Change)>, Error> {
        loop {
            if self.core.inner.hub.stopping.load(Ordering::Acquire) {
                return Ok(None);
            }
            if self.check || self.checked.elapsed() >= LOOK_AGAIN {
                // Still to be done if this is given up on half-way.
                self.check = true;
                match self.core.viewer_of(self.viewer.session).await? {
                    Some(viewer) => self.viewer = viewer,
                    None => return Ok(None),
                }
                self.check = false;
                self.checked = Instant::now();
            }
            if self.resync {
                self.resync = false;
                return Ok(Some((self.core.inner.hub.id(self.last), Change::Resync)));
            }
            if let Some(sent) = self.waiting.front().cloned() {
                let mut shown = sent.change.is_for(&self.viewer);
                if shown && matches!(sent.change, Change::Task(_)) && !self.viewer.is_admin() {
                    shown = self.core.sees_tasks(&self.viewer).await?;
                }
                // Only now, so that it isn't lost when this is given up on half-way.
                self.waiting.pop_front();
                if shown {
                    let change = match sent.change.clone() {
                        Change::Task(task) => Change::Task(Box::new(task.seen_by(&self.viewer))),
                        other => other,
                    };
                    return Ok(Some((self.core.inner.hub.id(sent.number), change)));
                }
                continue;
            }
            match self.signals.recv().await {
                Ok(Signal::Sent(sent)) if sent.number > self.last => {
                    self.last = sent.number;
                    self.waiting.push_back(sent);
                }
                Ok(Signal::Sent(_)) => {}
                Ok(Signal::CheckAccount(account)) => self.check |= account == self.viewer.account.id,
                Ok(Signal::CheckSession(session)) => self.check |= session == self.viewer.session,
                Ok(Signal::Stop) | Err(RecvError::Closed) => return Ok(None),
                Err(RecvError::Lagged(_)) => {
                    // Something missed may have been the end of this session.
                    self.check = true;
                    self.resync = true;
                    let history = self.core.inner.hub.history.lock().unwrap_or_else(PoisonError::into_inner);
                    self.last = history.last;
                }
            }
        }
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        let mut streams = self.core.inner.hub.streams.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(open) = streams.get_mut(&self.viewer.session) {
            *open -= 1;
            if *open == 0 {
                streams.remove(&self.viewer.session);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbers(hub: &Hub, last: &str) -> Option<Vec<u64>> {
        let history = hub.history.lock().expect("history");
        hub.after(&history, last).map(|sent| sent.iter().map(|s| s.number).collect())
    }

    #[test]
    fn a_device_that_comes_back_gets_what_it_missed() {
        let hub = Hub::new("run".into());
        assert_eq!(numbers(&hub, "run-0"), Some(vec![]));
        for _ in 0..3 {
            hub.send(Change::Server);
        }
        assert_eq!(numbers(&hub, "run-1"), Some(vec![2, 3]));
        assert_eq!(numbers(&hub, "run-3"), Some(vec![]));
        for wrong in ["run-4", "other-1", "run-", "run", "", "run--1"] {
            assert_eq!(numbers(&hub, wrong), None, "{wrong}");
        }
        for _ in 0..KEPT {
            hub.send(Change::Server);
        }
        assert_eq!(numbers(&hub, "run-2"), None, "too long ago");
        assert_eq!(numbers(&hub, "run-258"), Some(vec![259]));
    }

    #[test]
    fn news_of_one_task_does_not_push_out_the_rest() {
        let hub = Hub::new("run".into());
        hub.send(Change::Accounts);
        for percent in 0..=100 {
            hub.send(Change::Task(Box::new(Task::example(7, percent))));
        }
        assert_eq!(numbers(&hub, "run-0"), Some(vec![1, 102]));
    }
}
