// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Signing a device in with a code that an adult approves on another one.
//!
//! Nothing here is kept in the database. A code lasts ten minutes, and after a restart the device asks for another.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use subtle::ConstantTimeEq;
use wms_db::rusqlite::OptionalExtension;

use crate::{
    Account, Core, Error, SignedIn, Viewer, accounts, clean_name, guessing::one_caller, now, sessions, setup::letters,
    token,
};

const LIFETIME: Duration = Duration::from_secs(10 * 60);

/// The most codes waiting at once, for one address and altogether.
const ONE_ADDRESS: usize = 10;
const ALTOGETHER: usize = 500;

/// A code to show on a device that wants to sign in.
pub struct Pairing {
    /// Which pairing it is.
    pub id: String,
    /// What to show the person.
    pub code: String,
    /// Proves later that it's the same device asking.
    pub secret: String,
    /// When the code stops working.
    pub expires_at: i64,
}

impl std::fmt::Debug for Pairing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pairing").field("id", &self.id).finish_non_exhaustive()
    }
}

/// A device that's asking, as whoever approves it sees it.
#[derive(Debug, Clone)]
pub struct Asking {
    /// Which pairing it is.
    pub id: String,
    /// What it calls itself.
    pub device: String,
    /// What it says it runs on.
    pub platform: String,
    /// The address it's asking from.
    pub address: IpAddr,
    /// When its code stops working.
    pub expires_at: i64,
}

#[derive(Default)]
pub(crate) struct Pairings {
    waiting: Mutex<HashMap<String, Waiting>>,
}

struct Waiting {
    asking: Asking,
    /// Without the dash.
    code: String,
    secret: Vec<u8>,
    ends: Instant,
    /// The account it was approved for.
    approved: Option<i64>,
}

impl std::fmt::Debug for Pairings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pairings")
    }
}

impl Pairings {
    /// The pairings that haven't run out.
    fn with<T>(&self, work: impl FnOnce(&mut HashMap<String, Waiting>) -> T) -> T {
        let mut waiting = self.waiting.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        waiting.retain(|_, w| w.ends > now);
        work(&mut waiting)
    }

    /// Takes back every approval for an account that hasn't been used.
    pub(crate) fn forget(&self, account: i64) {
        self.with(|waiting| waiting.retain(|_, w| w.approved != Some(account)));
    }
}

fn tidy(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase()
}

impl Core {
    /// A code for a device that wants to sign in. None is given before first-run setup is finished.
    pub async fn start_pairing(&self, device: &str, platform: &str, address: IpAddr) -> Result<Pairing, Error> {
        // Someone will read these to decide, so nothing in them may hide.
        let (device, platform) = (clean_name(device, "/device")?, clean_name(platform, "/platform")?);
        if !self.first_run().await?.complete {
            return Err(Error::SetupUnfinished);
        }
        let (id, secret) = (token(12)?, token(32)?);
        let expires_at = now() + LIFETIME.as_secs() as i64;
        let code = self.inner.pairings.with(|waiting| {
            let caller = one_caller(address);
            let theirs = waiting.values().filter(|w| one_caller(w.asking.address) == caller).count();
            if theirs >= ONE_ADDRESS || waiting.len() >= ALTOGETHER {
                return Err(Error::TooManyTries { wait: Duration::from_secs(60) });
            }
            let code = loop {
                let code = letters(6)?;
                if !waiting.values().any(|w| w.code == code) {
                    break code;
                }
            };
            let asking = Asking { id: id.clone(), device, platform, address, expires_at };
            let (secret, ends) = (sessions::hash(&secret), Instant::now() + LIFETIME);
            waiting.insert(id.clone(), Waiting { asking, code: code.clone(), secret, ends, approved: None });
            Ok(code)
        })?;
        Ok(Pairing { id, code: format!("{}-{}", &code[..3], &code[3..]), secret, expires_at })
    }

    /// Which device is showing a code. Only for adults: the caller checks that.
    pub fn find_pairing(&self, code: &str, address: IpAddr) -> Result<Asking, Error> {
        self.inner.guessing.begin(address, None)?;
        let code = tidy(code);
        let found = self.inner.pairings.with(|waiting| {
            waiting.values().find(|w| w.code == code && w.approved.is_none()).map(|w| w.asking.clone())
        });
        let found = found.ok_or(Error::NotFound)?;
        self.inner.guessing.right(address, None);
        Ok(found)
    }

    /// Lets a device sign in, or refuses it. It's signed in to the account of the person asked, or to a kids' or
    /// guest account they look after.
    pub async fn answer_pairing(
        &self,
        viewer: &Viewer,
        id: &str,
        code: &str,
        approve: bool,
        account: Option<i64>,
        address: IpAddr,
    ) -> Result<(), Error> {
        let account = match account {
            Some(other) if other != viewer.account.id => {
                let asking = viewer.clone();
                let find = self.inner.db.read(move |c| accounts::looked_after(c, &asking, other));
                let account: Account = find.await?;
                // Nobody signs in as another adult without their password, not even an administrator.
                if account.role.is_adult() {
                    return Err(Error::NotAllowed("They have to approve it themselves."));
                }
                other
            }
            _ => {
                // A device signed in as an administrator can do everything for as long as it stays signed in.
                if approve && viewer.is_admin() {
                    viewer.confirmed()?;
                }
                viewer.account.id
            }
        };
        self.inner.guessing.begin(address, None)?;
        let code = tidy(code);
        let device = self.inner.pairings.with(|waiting| {
            let w = waiting.get_mut(id).filter(|w| w.code == code && w.approved.is_none()).ok_or(Error::NotFound)?;
            let device = w.asking.device.clone();
            if approve {
                w.approved = Some(account);
            } else {
                waiting.remove(id);
            }
            Ok::<_, Error>(device)
        })?;
        self.inner.guessing.right(address, None);
        tracing::info!(by = viewer.account.id, account, device, approve, "a device's code was answered");
        Ok(())
    }

    /// Signs the device in if its code was approved, once. `None` while nobody has answered.
    pub async fn claim_pairing(&self, id: &str, secret: &str) -> Result<Option<SignedIn>, Error> {
        let secret = sessions::hash(secret);
        let claimed = self.inner.pairings.with(|waiting| {
            let w = waiting.get(id).filter(|w| bool::from(w.secret.ct_eq(&secret))).ok_or(Error::NotFound)?;
            let Some(account) = w.approved else { return Ok(None) };
            let device = w.asking.device.clone();
            waiting.remove(id);
            Ok::<_, Error>(Some((account, device)))
        })?;
        let Some((id, device)) = claimed else { return Ok(None) };
        let write = self.inner.db.write(move |tx| {
            let sql = format!("SELECT {} FROM accounts a WHERE a.id = ?1", Account::COLUMNS);
            let account = tx.query_row(&sql, [id], Account::read).optional()?.ok_or(Error::NotFound)?;
            sessions::issue(tx, account, &device)
        });
        let signed_in = write.await?;
        tracing::info!(account = id, "signed in with a code");
        Ok(Some(signed_in))
    }
}
