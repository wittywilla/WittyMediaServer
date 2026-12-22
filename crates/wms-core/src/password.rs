// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::sync::Arc;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use tokio::sync::Semaphore;

use crate::Error;

/// Hashes and checks passwords with Argon2id, 19 MiB and two passes.
///
/// Only two at once: each takes 19 MiB, and a flood of sign-ins must not use up a small machine's memory.
#[derive(Debug)]
pub(crate) struct Passwords {
    turns: Arc<Semaphore>,
    /// A hash nobody's password has. Checked for a name that doesn't exist, so the answer takes as long.
    nobody: String,
}

impl Passwords {
    pub(crate) async fn new() -> Result<Self, Error> {
        let turns = Arc::new(Semaphore::new(2));
        let nobody = on_thread(&turns, || hash("nobody")).await??;
        Ok(Passwords { turns, nobody })
    }

    pub(crate) async fn hash(&self, password: String) -> Result<String, Error> {
        on_thread(&self.turns, move || hash(&password)).await?
    }

    /// The two keys a code that signs a device in becomes: one to look it up by, and one to prove knowing it. See
    /// `pairing.rs`.
    pub(crate) async fn code_keys(&self, code: String) -> Result<crate::pairing::Keys, Error> {
        on_thread(&self.turns, move || crate::pairing::code_keys(&code)).await?
    }

    /// Whether `password` is the one `stored` was made from. With none stored it takes as long, and is never right.
    pub(crate) async fn check(&self, password: String, stored: Option<String>) -> Result<bool, Error> {
        let exists = stored.is_some();
        let stored = stored.unwrap_or_else(|| self.nobody.clone());
        let right = on_thread(&self.turns, move || {
            let stored = PasswordHash::new(&stored).map_err(|e| Error::Crypto(e.to_string()))?;
            Ok::<bool, Error>(Argon2::default().verify_password(password.as_bytes(), &stored).is_ok())
        });
        Ok(right.await?? && exists)
    }
}

fn hash(password: &str) -> Result<String, Error> {
    let hash = Argon2::default().hash_password(password.as_bytes());
    hash.map(|h| h.to_string()).map_err(|e| Error::Crypto(e.to_string()))
}

async fn on_thread<T: Send + 'static>(
    turns: &Arc<Semaphore>,
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, Error> {
    let stopped = || Error::Crypto("hashing a password was cut off".into());
    let turn = Arc::clone(turns).acquire_owned().await.map_err(|_| stopped())?;
    let work = tokio::task::spawn_blocking(move || {
        // Held by the work and not by whoever waits for it, so giving up waiting doesn't let another one start.
        let _turn = turn;
        work()
    });
    work.await.map_err(|_| stopped())
}
