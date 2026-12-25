// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server holds of this crate: the stored notifications and the sender, joined.

use std::{
    future::Future,
    sync::{Arc, OnceLock},
    time::Duration,
};

use wms_db::Db;

use crate::{Home, Notifications, Push, Sender};

/// Told of a profile and its version, each time something changes for it.
type Heard = Arc<dyn Fn(i64, i64) + Send + Sync>;

/// The notifications and the ways they go on, as the HTTP layer and the rest of the server use them. Cloning it is
/// cheap, and it does nothing until something is sent or [`Service::run`] is started.
#[derive(Clone)]
pub struct Service {
    notes: Notifications,
    sender: Sender,
    push: Push,
    home: Home,
    heard: Arc<OnceLock<Heard>>,
}

impl std::fmt::Debug for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Service").finish_non_exhaustive()
    }
}

impl Service {
    /// Joins them over a database that has had this crate's steps: each notification kept for a profile is also queued
    /// for the channels of that profile, if it has any on, and for its devices.
    pub fn new(db: Db) -> Service {
        Service::with_sender(Notifications::new(db.clone()), Sender::new(db))
    }

    /// The same with a sender made another way, such as one that trusts a mail server's own authority (tests).
    pub fn with_sender(notes: Notifications, sender: Sender) -> Service {
        // The one push sends from tells nobody, or it would hold itself.
        let quiet = Notifications::new(notes.db.clone());
        let push = Push::new(quiet);
        let home = Home::new(notes.db.clone());
        let heard: Arc<OnceLock<Heard>> = Arc::default();
        let (queue, devices, hears) = (sender.clone(), push.clone(), Arc::clone(&heard));
        notes.set_out(move |told| {
            if let Some(heard) = hears.get() {
                heard(told.uid, told.version);
            }
            if let Some(note) = &told.note {
                queue.enqueue(told.uid, note.clone());
            }
            devices.enqueue(told);
        });
        Service { notes, sender, push, home, heard }
    }

    /// The profiles' side: the bell and the choices.
    pub fn notes(&self) -> &Notifications {
        &self.notes
    }

    /// The channels' side: the mail server and each administrator's email and webhook.
    pub fn sender(&self) -> &Sender {
        &self.sender
    }

    /// The devices' side: those that sleep.
    pub fn push(&self) -> &Push {
        &self.push
    }

    /// Home automation: the calls to a hub in the house.
    pub fn home(&self) -> &Home {
        &self.home
    }

    /// Sets who hears that a profile's notifications changed, for its devices that are awake. The first one stays.
    pub fn on_change(&self, heard: impl Fn(i64, i64) + Send + Sync + 'static) {
        let _ = self.heard.set(Arc::new(heard));
    }

    /// Sends on what is queued, brings back what was put off and takes away what ran out, until `stop` is ready. Call it once, as the server
    /// starts.
    pub async fn run(&self, stop: impl Future<Output = ()>) {
        tokio::select! {
            () = stop => {}
            _ = async { tokio::join!(self.sender.run(std::future::pending()), self.push.run(), self.home.run(), self.keep_time()) } => {}
        }
    }

    /// Asleep until the next one comes back or runs out.
    async fn keep_time(&self) {
        loop {
            let again = || Some((self.notes.clock)() + 600);
            let back = self.notes.bring_back().await.unwrap_or_else(|error| {
                tracing::warn!(cat = "notify", %error, "notifications that were put off couldn't be brought back");
                again()
            });
            let out = self.notes.run_out().await.unwrap_or_else(|error| {
                tracing::warn!(cat = "notify", %error, "notifications that ran out couldn't be taken away");
                again()
            });
            let next = back.into_iter().chain(out).min();
            let woken = self.notes.put_off.notified();
            match next.map(|at| u64::try_from(at - (self.notes.clock)()).unwrap_or(0).max(1)) {
                Some(wait) => {
                    let _ = tokio::time::timeout(Duration::from_secs(wait), woken).await;
                }
                None => woken.await,
            }
        }
    }
}
