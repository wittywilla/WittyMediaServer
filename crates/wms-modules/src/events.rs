// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Events for modules: each waits in the outbox of a process that subscribes to its type, and is delivered at least
//! once and in order, as the SDK's witty-host delivers them.
//!
//! Each process's outbox holds at most 1,000 events and 1 MiB of them, for a day. When it is full the oldest go and the
//! log says how many: the SDK has no way to tell a module it missed some. One the module refuses is tried five times.

use crate::{Inner, Modules, Running, State};
use serde_json::Value;
use std::{
    sync::{PoisonError, Weak},
    time::Duration,
};
use witty_api::module::Event;
use witty_hostkit::outbox::{Outbox, Sent};
use witty_manifest::{Manifest, Subscription};

/// How long a module may take to take an event.
const EVENT_TIME: Duration = Duration::from_secs(30);

/// The process that gets the events of a subscription: the one it names, or the module's main one.
pub(crate) fn subscriber<'a>(m: &'a Manifest, s: &'a Subscription) -> &'a str {
    if s.process.is_empty() { m.main().unwrap_or("main") } else { &s.process }
}

/// A new event, now.
pub(crate) fn event(source: &str, kind: String, data: Value) -> Event {
    Event {
        id: witty_hostkit::secret()[..16].into(),
        r#type: kind,
        time: jiff::Timestamp::now(),
        source: source.into(),
        data,
    }
}

/// Who may hear one of the host's events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Audience {
    /// Only the module it is about: [`Modules::publish`] sends none of these.
    Own,
    /// Any module that subscribes.
    Anyone,
    /// A module whose subscribing process was granted this capability.
    Needs(&'static str),
}

/// This server's rule for each kind of the host's events. The SDK's contract names no capability for them, so what an
/// event says decides: what is in the libraries needs `library.read`, and what someone played `history.read`.
fn audience(kind: &str) -> Audience {
    use witty_api::host::events as e;
    match kind {
        e::SETTINGS_CHANGED | e::SESSION_STOPPED | e::TRANSCODE_ENDED | e::WAKE_DUE => Audience::Own,
        // What a scan is doing needs `scans.read`; that one has ended tells nothing of what is in the libraries.
        "library.scan.started" | "library.scan.progress" => Audience::Needs("scans.read"),
        "library.scan.finished" => Audience::Anyone,
        k if k.starts_with("library.") => Audience::Needs("library.read"),
        k if k.starts_with("playback.") => Audience::Needs("history.read"),
        _ => Audience::Anyone,
    }
}

/// The processes of a module that subscribe to a kind of event, and may hear it.
fn subscribers<'a>(m: &'a Running, kind: &str, needs: Option<&str>) -> Vec<&'a str> {
    let may = |name: &str| needs.is_none_or(|c| crate::granted(&m.manifest, name, &m.grants).iter().any(|g| g == c));
    let mut to: Vec<&str> = m
        .manifest
        .events
        .subscribe
        .iter()
        .filter(|s| s.r#type == kind)
        .map(|s| subscriber(&m.manifest, s))
        .filter(|name| may(name))
        .collect();
    to.sort_unstable();
    to.dedup();
    to
}

/// Puts an event in the outbox of each of the module's processes that subscribes to its type, and may hear it.
fn queue(id: &str, m: &Running, e: &Event, needs: Option<&str>) {
    for name in subscribers(m, &e.r#type, needs) {
        match m.outboxes.get(name).map(|o| o.push(e.clone())) {
            Some(Ok(n @ 1..)) => {
                tracing::warn!(module = id, process = name, dropped = n, "too many events wait, so old ones went");
            }
            Some(Err(error)) => {
                tracing::warn!(module = id, process = name, %error, "the waiting events can't be written");
            }
            _ => {}
        }
    }
}

impl Inner {
    /// Tells one module something of the host's, if it subscribes to it.
    pub(crate) fn tell(&self, id: &str, kind: &str, data: Value) {
        let m = self.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
        if let Some(m) = m {
            queue(id, &m, &event("host", kind.into(), data), None);
        }
    }

    /// Sends an event to every module that subscribes to it.
    pub(crate) fn broadcast(&self, e: &Event) {
        let all: Vec<_> = self
            .running
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (id, m) in all {
            queue(&id, &m, e, None);
        }
    }
}

impl Modules {
    /// Sends one of the host's events, such as `user.deleted` or `library.item.added`, to every module that is on and
    /// subscribes to `kind` in its manifest, and may hear it: what is in the libraries (`library.*`) needs
    /// `library.read`, and what someone played (`playback.*`) `history.read`. `data` is the event's own, as the SDK's
    /// host API describes it. Each module gets it at least once, in the order published, through the outbox of each
    /// subscribing process. When no module listens it costs a look at the manifests and nothing more.
    ///
    /// A change to an item (`library.item.changed` or `removed`) also drops the disc detail kept for it.
    ///
    /// Events about one module only (`settings.changed`, `session.stopped`, `transcode.ended`, `wake.due`) are the
    /// host's own to send, and are not sent from here.
    pub fn publish(&self, kind: &str, data: Value) {
        use witty_api::host::events as e;
        if (kind == e::LIBRARY_ITEM_CHANGED || kind == e::LIBRARY_ITEM_REMOVED)
            && let Some(item) = data.get("item").and_then(Value::as_str)
        {
            self.0.forget_disc(item);
        }
        // The module that removes a library of its own isn't told of it.
        let not_to = data
            .get("library")
            .and_then(Value::as_str)
            .filter(|_| kind == e::LIBRARY_REMOVED)
            .and_then(|l| self.0.removing.lock().unwrap_or_else(PoisonError::into_inner).get(l).cloned());
        let needs = match audience(kind) {
            Audience::Own => {
                tracing::warn!(kind, "an event about one module was published to all, and was not sent");
                return;
            }
            Audience::Anyone => None,
            Audience::Needs(c) => Some(c),
        };
        let to: Vec<_> = {
            let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
            running
                .iter()
                .filter(|(id, m)| not_to.as_ref() != Some(id) && !subscribers(m, kind, needs).is_empty())
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        if to.is_empty() {
            return;
        }
        let e = event("host", kind.into(), data);
        for (id, m) in to {
            queue(&id, &m, &e, needs);
        }
    }
}

/// Delivers what waits for one process, for as long as the module is on.
pub(crate) async fn deliver(inner: Weak<Inner>, module: String, process: String, outbox: Outbox) {
    let one = |e: Event| {
        let (inner, module, process) = (inner.clone(), module.clone(), process.clone());
        async move {
            let Some(inner) = inner.upgrade() else { return Sent::Asleep };
            let m = inner.running.read().unwrap_or_else(PoisonError::into_inner).get(&module).cloned();
            let Some(m) = m else { return Sent::Asleep };
            let Some(p) = m.processes.get(&process) else { return Sent::Asleep };
            let wakes = m.manifest.events.subscribe.iter().any(|s| s.r#type == e.r#type && s.wake);
            if !wakes && p.state() != State::Running {
                return Sent::Asleep;
            }
            let answer = async {
                let l = p.acquire().await?;
                let asked = crate::asked(&inner, &module, &m, None, None, &process, EVENT_TIME);
                l.client(&asked)?.deliver_event(&e).await
            }
            .await;
            match answer {
                Ok(()) => Sent::Yes,
                // The supervisor's problems and no answer at all are about the process, not the event.
                Err(p) if p.code.starts_with("WM5") || p.code == "WM3005" => Sent::Unreachable,
                Err(problem) => {
                    tracing::info!(module, process, kind = e.r#type, %problem, "a module didn't take an event");
                    Sent::Refused
                }
            }
        }
    };
    let (m, p) = (module.clone(), process.clone());
    outbox.run(one, move |line| tracing::warn!(module = m, process = p, "{line}")).await;
}
