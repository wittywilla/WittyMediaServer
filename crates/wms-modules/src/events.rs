// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Events for modules: each waits in the outbox of a process that subscribes to its type, and is delivered at least
//! once and in order, as the SDK's witty-host delivers them.

use crate::{Inner, Running, State};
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
    Event { id: witty_hostkit::secret()[..16].into(), r#type: kind, time: jiff::Timestamp::now(), source: source.into(), data }
}

/// Puts an event in the outbox of each of the module's processes that subscribes to its type.
fn queue(id: &str, m: &Running, e: &Event) {
    let mut to: Vec<&str> =
        m.manifest.events.subscribe.iter().filter(|s| s.r#type == e.r#type).map(|s| subscriber(&m.manifest, s)).collect();
    to.sort_unstable();
    to.dedup();
    for name in to {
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
            queue(id, &m, &event("host", kind.into(), data));
        }
    }

    /// Sends an event to every module that subscribes to it.
    pub(crate) fn broadcast(&self, e: &Event) {
        let all: Vec<_> =
            self.running.read().unwrap_or_else(PoisonError::into_inner).iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        for (id, m) in all {
            queue(&id, &m, e);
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
                let asked = crate::asked(&inner.signer, &module, &m, None, &process, EVENT_TIME);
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
