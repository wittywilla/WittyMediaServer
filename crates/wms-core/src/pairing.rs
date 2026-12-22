// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Signing a device in with a code: one it shows, which an adult approves on another device, or one an adult made,
//! which is typed on it.
//!
//! A code that a device shows can be passed on by a trick: someone far away asks an adult to approve theirs. So the
//! device also shows a PIN that changes every 30 seconds, unless the settings turn that off. Only somebody who can see
//! the device now knows it.
//!
//! Nothing here is kept in the database. A code lasts ten minutes, and after a restart the device asks for another.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, PoisonError, atomic::Ordering},
    time::{Duration, Instant},
};

use subtle::ConstantTimeEq;
use wms_db::rusqlite::OptionalExtension;

use crate::{
    Account, Core, Error, SignedIn, Viewer, accounts, clean_name, guessing::one_caller, now, sessions, setup::letters,
    token, two_factor,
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
    /// The PIN to show beside the code, when the settings ask for one.
    pub pin: Option<String>,
    /// When the code stops working.
    pub expires_at: i64,
}

/// Where a device's wait stands.
pub enum Claim {
    /// Nobody has answered. The PIN to show now, when the settings ask for one.
    Waiting(Option<String>),
    /// It's signed in.
    SignedIn(Box<SignedIn>),
}

/// What an adult says to a device that's asking.
#[derive(Debug, Clone, Copy)]
pub struct Answer<'a> {
    /// The code it shows.
    pub code: &'a str,
    /// The PIN it shows, which letting it in takes unless the settings turn that off.
    pub pin: Option<&'a str>,
    /// Whether it may sign in.
    pub approve: bool,
    /// The account to sign it in to, when that isn't the person's own.
    pub account: Option<i64>,
}

/// A code that signs a device in once, to type on it.
pub struct Invite {
    /// What to type.
    pub code: String,
    /// When it stops working.
    pub expires_at: i64,
}

impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invite").field("expires_at", &self.expires_at).finish_non_exhaustive()
    }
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
    /// By code, without the dash.
    invites: Mutex<HashMap<String, Invited>>,
}

/// Which account a device is let in to, and who said so.
#[derive(Clone, Copy)]
struct Approval {
    account: i64,
    by: i64,
    session: i64,
}

struct Invited {
    approval: Approval,
    ends: Instant,
}

struct Waiting {
    asking: Asking,
    /// Without the dash.
    code: String,
    secret: Vec<u8>,
    ends: Instant,
    approved: Option<Approval>,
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

    /// The invites that haven't run out.
    fn invites<T>(&self, work: impl FnOnce(&mut HashMap<String, Invited>) -> T) -> T {
        let mut invites = self.invites.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        invites.retain(|_, i| i.ends > now);
        work(&mut invites)
    }

    /// Takes back every approval and invite for an account, or given by it, that hasn't been used.
    pub(crate) fn forget(&self, account: i64) {
        self.take_back(|a| a.account == account || a.by == account);
    }

    /// Takes back what a session approved, as it has ended.
    pub(crate) fn forget_session(&self, session: i64) {
        self.take_back(|a| a.session == session);
    }

    fn take_back(&self, gone: impl Fn(&Approval) -> bool) {
        self.with(|waiting| waiting.retain(|_, w| !w.approved.as_ref().is_some_and(&gone)));
        self.invites(|invites| invites.retain(|_, i| !gone(&i.approval)));
    }
}

fn tidy(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).collect::<String>().to_ascii_uppercase()
}

impl Waiting {
    /// The PIN the device shows now. It's worked out from its secret, so nobody else can.
    fn pin(&self) -> String {
        two_factor::code_now(&self.secret, now())
    }
}

/// In two halves, to read by.
fn halves(code: &str) -> String {
    let (a, b) = code.split_at(code.len() / 2);
    format!("{a}-{b}")
}

impl Core {
    fn asks_pin(&self) -> bool {
        self.inner.pairing_pin.load(Ordering::Relaxed)
    }

    /// The account a person may sign a device in to: their own, or a kids' or guest account they look after.
    async fn let_in(&self, viewer: &Viewer, account: Option<i64>) -> Result<Approval, Error> {
        let approval = |account| Approval { account, by: viewer.account.id, session: viewer.session };
        match account {
            Some(other) if other != viewer.account.id => {
                let asking = viewer.clone();
                let find = self.inner.db.read(move |c| accounts::looked_after(c, &asking, other));
                let account: Account = find.await?;
                // Nobody signs in as another adult without their password, not even an administrator.
                if account.role.is_adult() {
                    return Err(Error::NotAllowed("They have to approve it themselves."));
                }
                Ok(approval(other))
            }
            _ => {
                // A device signed in as an administrator can do everything for as long as it stays signed in.
                if viewer.is_admin() {
                    viewer.confirmed()?;
                }
                Ok(approval(viewer.account.id))
            }
        }
    }

    /// A code for a device that wants to sign in.
    pub fn start_pairing(&self, device: &str, platform: &str, address: IpAddr) -> Result<Pairing, Error> {
        // Someone will read these to decide, so nothing in them may hide.
        let (device, platform) = (clean_name(device, "/device")?, clean_name(platform, "/platform")?);
        let (id, secret) = (token(12)?, token(32)?);
        let expires_at = now() + LIFETIME.as_secs() as i64;
        let (code, pin) = self.inner.pairings.with(|waiting| {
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
            let w = Waiting { asking, code: code.clone(), secret, ends, approved: None };
            let pin = self.asks_pin().then(|| w.pin());
            waiting.insert(id.clone(), w);
            Ok((code, pin))
        })?;
        Ok(Pairing { id, code: halves(&code), secret, pin, expires_at })
    }

    /// Whether approving a device takes the PIN it shows.
    pub fn pairing_needs_pin(&self) -> bool {
        self.asks_pin()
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
    /// guest account they look after. Letting it in takes the PIN it shows, unless the settings turn that off.
    pub async fn answer_pairing(
        &self,
        viewer: &Viewer,
        id: &str,
        answer: Answer<'_>,
        address: IpAddr,
    ) -> Result<(), Error> {
        let Answer { code, pin, approve, account } = answer;
        let approval = if approve { Some(self.let_in(viewer, account).await?) } else { None };
        self.inner.guessing.begin(address, None)?;
        let code = tidy(code);
        let device = self.inner.pairings.with(|waiting| {
            let w = waiting.get_mut(id).filter(|w| w.code == code && w.approved.is_none()).ok_or(Error::NotFound)?;
            let device = w.asking.device.clone();
            if approve && self.asks_pin() && !pin.is_some_and(|p| two_factor::is_now(&w.secret, p, now())) {
                return Err(Error::invalid("/pin", "That isn't the PIN the device is showing now."));
            }
            if approve {
                w.approved = approval;
            } else {
                waiting.remove(id);
            }
            Ok::<_, Error>(device)
        })?;
        self.inner.guessing.right(address, None);
        let account = approval.map(|a| a.account);
        tracing::info!(by = viewer.account.id, account, device, approve, "a device's code was answered");
        Ok(())
    }

    /// Signs the device in if its code was approved, once.
    pub async fn claim_pairing(&self, id: &str, secret: &str) -> Result<Claim, Error> {
        let secret = sessions::hash(secret);
        let claimed = self.inner.pairings.with(|waiting| {
            let w = waiting.get(id).filter(|w| bool::from(w.secret.ct_eq(&secret))).ok_or(Error::NotFound)?;
            let Some(approval) = w.approved else { return Ok(Err(self.asks_pin().then(|| w.pin()))) };
            let device = w.asking.device.clone();
            waiting.remove(id);
            Ok::<_, Error>(Ok((approval, device)))
        })?;
        match claimed {
            Err(pin) => Ok(Claim::Waiting(pin)),
            Ok((approval, device)) => Ok(Claim::SignedIn(Box::new(self.sign_device_in(approval, device).await?))),
        }
    }

    /// A code to type on a device, which signs it in to this person's account, or to a kids' or guest account they
    /// look after. A new one for the same account replaces the one before.
    pub async fn invite_device(&self, viewer: &Viewer, account: Option<i64>) -> Result<Invite, Error> {
        let approval = self.let_in(viewer, account).await?;
        // Whoever types it is signed in, with nobody asked again, so it's longer than one that is approved.
        let code = letters(10)?;
        self.inner.pairings.invites(|invites| {
            invites.retain(|_, i| (i.approval.session, i.approval.account) != (approval.session, approval.account));
            if invites.len() >= ALTOGETHER {
                return Err(Error::TooManyTries { wait: Duration::from_secs(60) });
            }
            invites.insert(code.clone(), Invited { approval, ends: Instant::now() + LIFETIME });
            Ok(())
        })?;
        tracing::info!(by = viewer.account.id, account = approval.account, "made a code that signs a device in");
        Ok(Invite { code: halves(&code), expires_at: now() + LIFETIME.as_secs() as i64 })
    }

    /// Signs a device in with a code that was made for it, once.
    pub async fn redeem_invite(
        &self,
        code: &str,
        device: &str,
        platform: &str,
        address: IpAddr,
    ) -> Result<SignedIn, Error> {
        let (device, platform) = (clean_name(device, "/device")?, clean_name(platform, "/platform")?);
        self.inner.guessing.begin(address, None)?;
        let code = tidy(code);
        let invited = self.inner.pairings.invites(|invites| invites.remove(&code)).ok_or(Error::NotFound)?;
        self.inner.guessing.right(address, None);
        tracing::info!(platform, %address, "a device used a code that was made for it");
        self.sign_device_in(invited.approval, device).await
    }

    async fn sign_device_in(&self, approval: Approval, device: String) -> Result<SignedIn, Error> {
        let id = approval.account;
        let write = self.inner.db.write(move |tx| {
            let sql = format!("SELECT {} FROM accounts a WHERE a.id = ?1", Account::COLUMNS);
            let account = tx.query_row(&sql, [id], Account::read).optional()?.ok_or(Error::NotFound)?;
            sessions::issue(tx, account, &device)
        });
        let signed_in = write.await?;
        tracing::info!(account = id, by = approval.by, "signed in with a code");
        Ok(signed_in)
    }
}
