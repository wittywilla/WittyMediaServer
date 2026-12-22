// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a link someone made may do, when nobody is signed in: who its maker is now, and how fast it may be guessed.

use std::net::IpAddr;

use crate::{Account, Core, Error, Limits, Viewer, accounts, limits};

impl Core {
    /// An account as it is now, with its limits, for acting on what it left behind, such as a share link. None once
    /// the account is gone. Never use it to answer a request as that account: nobody has signed in.
    pub async fn stand_in(&self, account: i64) -> Result<Option<Viewer>, Error> {
        let read = self.inner.db.read(move |c| {
            let sql = format!("SELECT {} FROM accounts a WHERE a.id = ?1", Account::COLUMNS);
            let mut query = c.prepare_cached(&sql)?;
            let Some(account) = accounts::optional(query.query_row([account], Account::read))? else { return Ok(None) };
            let limits: Limits = limits::read(c, &account)?;
            Ok::<_, Error>(Some(Viewer { account, session: 0, limits, confirmed_until: 0 }))
        });
        read.await
    }

    /// Refuses an address that has guessed wrong link secrets too often lately. Counts nothing, so a page with many
    /// pictures isn't slowed down by being right.
    pub fn link_try(&self, address: IpAddr) -> Result<(), Error> {
        self.inner.links.waiting(address)
    }

    /// Counts a secret that led nowhere. Past a few, each one doubles the address's wait. Kept apart from sign-in
    /// tries, so an old link somebody keeps opening doesn't keep them from signing in.
    pub fn link_miss(&self, address: IpAddr) -> Result<(), Error> {
        self.inner.links.begin(address, None)
    }
}
