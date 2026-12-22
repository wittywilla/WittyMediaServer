// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server holds of this crate: the stored notifications and the sender, joined.

use std::future::Future;

use wms_db::Db;

use crate::{Notifications, Sender};

/// The notifications and the channels they go on to, as the HTTP layer and the rest of the server use them. Cloning it
/// is cheap, and it does nothing until something is sent or [`Service::run`] is started.
#[derive(Debug, Clone)]
pub struct Service {
    notes: Notifications,
    sender: Sender,
}

impl Service {
    /// Joins the two over a database that has had this crate's steps: each notification kept for a profile is also
    /// queued for the channels of that profile, if it has any on.
    pub fn new(db: Db) -> Service {
        Service::with_sender(Notifications::new(db.clone()), Sender::new(db))
    }

    /// The same with a sender made another way, such as one that trusts a mail server's own authority (tests).
    pub fn with_sender(notes: Notifications, sender: Sender) -> Service {
        let queue = sender.clone();
        notes.set_out(move |uid, note| {
            queue.enqueue(uid, note);
        });
        Service { notes, sender }
    }

    /// The profiles' side: the bell and the choices.
    pub fn notes(&self) -> &Notifications {
        &self.notes
    }

    /// The channels' side: the mail server and each administrator's email and webhook.
    pub fn sender(&self) -> &Sender {
        &self.sender
    }

    /// Sends on what is queued for channels until `stop` is ready. Call it once, as the server starts.
    pub async fn run(&self, stop: impl Future<Output = ()>) {
        self.sender.run(stop).await;
    }
}
