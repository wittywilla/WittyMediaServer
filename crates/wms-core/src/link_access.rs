// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a link someone made may do, when nobody is signed in: who its maker is now, and how fast it may be guessed.

use std::net::IpAddr;

use crate::{Core, Error};

impl Core {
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
