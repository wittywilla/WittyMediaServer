// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Signing a device in with a code: one it shows, which an adult approves on another device, or one an adult made,
//! which is typed on it.
//!
//! A code that a device shows can be passed on by a trick: someone far away asks an adult to approve theirs. So the
//! device also shows a PIN that changes every 30 seconds, unless the settings turn that off. Only somebody who can see
//! the device now knows it.
//!
//! A code that is typed on an app doesn't say which server made it, and the app may know of several. So the app doesn't
//! send it. Both ends turn it into two keys with Argon2id: one says which code is meant, and the other proves knowing
//! it, the server first. A server that didn't make the code learns only the first, and guessing the code from that takes
//! longer than the code lasts. The web app was sent by the server it talks to, so it sends the code itself.
//!
//! Nothing here is kept in the database. A code lasts ten minutes, and after a restart the device asks for another.

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, PoisonError, atomic::Ordering},
    time::{Duration, Instant},
};

use argon2::{Algorithm, Argon2, Params, Version};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use wms_db::rusqlite::OptionalExtension;

use crate::{
    Account, Core, Error, SignedIn, Viewer, accounts, clean_name, first_run, guessing::one_caller, now, sessions,
    setup::letters, token, two_factor,
};

const LIFETIME: Duration = Duration::from_secs(10 * 60);
/// How long the code lasts that a device gets with its place on the list of private connections.
const LISTED_LIFETIME: Duration = Duration::from_secs(5 * 60);

/// The most codes waiting at once, for one address and altogether.
const ONE_ADDRESS: usize = 10;
const ALTOGETHER: usize = 500;

/// How long an app has to answer a challenge, how many a code has at once, and how many wrong answers end it.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);
const CHALLENGES: usize = 8;
const WRONG: u8 = 3;
/// How many wrong PINs a device's code takes, and how long approving that device then waits. The PIN is one of a
/// million and changes every 30 seconds, so nobody guesses it in the ten minutes a code lasts.
const PIN_TRIES: u8 = 5;
const PIN_WAIT: Duration = Duration::from_secs(2 * 60);

/// Changing any of these changes every app's sums as well.
const KEYS_SALT: &[u8] = b"wittymediaserver invite 1";
const PROOF_LABEL: &[u8] = b"wittymediaserver invite proof 1";

/// The PIN a device shows beside its code. It isn't `Debug`, so that it can't end up in a log.
pub struct Pin {
    /// What to show the person.
    pub shown: String,
    /// When it is followed by the next one.
    pub ends_at: i64,
}

/// A code to show on a device that wants to sign in.
pub struct Pairing {
    /// Which pairing it is.
    pub id: String,
    /// What to show the person.
    pub code: String,
    /// Proves later that it's the same device asking.
    pub secret: String,
    /// The PIN to show beside the code, when the settings ask for one.
    pub pin: Option<Pin>,
    /// When the code stops working.
    pub expires_at: i64,
}

/// Where a device's wait stands.
pub enum Claim {
    /// Nobody has answered. The PIN to show now, when the settings ask for one.
    Waiting(Option<Pin>),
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

/// What a code becomes: the key it is looked up by, and the one that proves knowing it, which is never sent.
#[derive(Clone)]
pub struct Keys {
    /// Says which code is meant.
    pub find: [u8; 32],
    /// Proves knowing it.
    pub proof: [u8; 32],
}

impl std::fmt::Debug for Keys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Keys")
    }
}

/// Turns a code into its keys. It takes 32 MiB and some tens of milliseconds, and so does every guess.
pub fn code_keys(code: &str) -> Result<Keys, Error> {
    let bad = |e: argon2::Error| Error::Crypto(e.to_string());
    let params = Params::new(32 * 1024, 2, 1, Some(64)).map_err(bad)?;
    let mut out = [0; 64];
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    argon.hash_password_into(tidy(code).as_bytes(), KEYS_SALT, &mut out).map_err(bad)?;
    let (mut find, mut proof) = ([0; 32], [0; 32]);
    find.copy_from_slice(&out[..32]);
    proof.copy_from_slice(&out[32..]);
    Ok(Keys { find, proof })
}

/// Who proves knowing a code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Proof {
    /// The server that made it, first.
    Server,
    /// The device it's typed on.
    Device,
}

/// The proof of knowing a code, for this one conversation with this one server: another server can't pass it on.
pub fn prove(key: &[u8; 32], who: Proof, device_nonce: &[u8; 32], server_nonce: &[u8; 32], server: &str) -> [u8; 32] {
    let who: &[u8] = match who {
        Proof::Server => b"server",
        Proof::Device => b"device",
    };
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes a key of any length");
    for part in [PROOF_LABEL, who, device_nonce, server_nonce, server.as_bytes()] {
        mac.update(&(part.len() as u32).to_be_bytes());
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// The server's half: it knows the code.
#[derive(Debug, Clone)]
pub struct Challenge {
    /// The server's random bytes, to answer with.
    pub nonce: [u8; 32],
    /// Its proof.
    pub proof: [u8; 32],
}

/// Where a code that was made for a device stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteState {
    /// The device that used it, once one did.
    pub used_by: Option<String>,
    /// When it stops working.
    pub expires_at: i64,
}

/// A code that signs a device in once, to type on it.
pub struct Invite {
    /// Which one it is, to ask about it.
    pub id: String,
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
    /// By id.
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
    /// Without the dash.
    code: String,
    /// The connection ID of the one device it is for, when it was sent to that device alone.
    only: Option<String>,
    keys: Keys,
    ends: Instant,
    expires_at: i64,
    /// The random bytes devices were asked to answer, and until when.
    asked: Vec<([u8; 32], Instant)>,
    wrong: u8,
    /// Kept until it would have run out, so that whoever made it sees that it was used.
    used_by: Option<String>,
}

impl Invited {
    fn open(&self) -> bool {
        self.used_by.is_none()
    }

    fn use_up(&mut self, device: &str) -> Approval {
        self.used_by = Some(device.to_owned());
        self.asked.clear();
        self.approval
    }
}

struct Waiting {
    asking: Asking,
    /// Without the dash.
    code: String,
    secret: Vec<u8>,
    ends: Instant,
    approved: Option<Approval>,
    /// Wrong PINs since it last had to wait.
    wrong: u8,
    /// Until when approving it waits, after too many of them.
    held: Option<Instant>,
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
    fn pin(&self) -> Pin {
        let now = now();
        Pin { shown: two_factor::code_now(&self.secret, now), ends_at: two_factor::code_ends(now) }
    }

    /// Checks the PIN somebody typed to approve this device. A few wrong ones make every try wait, a right one too, or
    /// waiting would say which it was. One that is missing isn't a try.
    fn check_pin(&mut self, typed: Option<&str>) -> Result<(), Error> {
        let at = Instant::now();
        if let Some(until) = self.held {
            if until > at {
                return Err(Error::TooManyTries { wait: until - at });
            }
            (self.held, self.wrong) = (None, 0);
        }
        let Some(typed) = typed.filter(|p| !p.trim().is_empty()) else {
            return Err(Error::invalid("/pin", "Enter the PIN the device is showing now."));
        };
        if two_factor::is_now(&self.secret, typed, now()) {
            return Ok(());
        }
        self.wrong = self.wrong.saturating_add(1);
        match PIN_TRIES.saturating_sub(self.wrong) {
            0 => {
                self.held = Some(at + PIN_WAIT);
                Err(Error::TooManyTries { wait: PIN_WAIT })
            }
            left => Err(Error::WrongPairingPin { left }),
        }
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

    /// A code for a device that wants to sign in. None is given before first-run setup is finished.
    pub async fn start_pairing(&self, device: &str, platform: &str, address: IpAddr) -> Result<Pairing, Error> {
        // Someone will read these to decide, so nothing in them may hide.
        let (device, platform) = (clean_name(device, "/device")?, clean_name(platform, "/platform")?);
        if !self.first_run().await?.complete {
            return Err(Error::SetupUnfinished);
        }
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
            let w = Waiting { asking, code: code.clone(), secret, ends, approved: None, wrong: 0, held: None };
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
            if approve && self.asks_pin() {
                w.check_pin(pin)?;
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
        if !self.first_run().await?.complete {
            return Err(Error::SetupUnfinished);
        }
        // Whoever types it is signed in, with nobody asked again, so it's longer than one that is approved.
        let (id, code) = (token(12)?, letters(10)?);
        let keys = self.inner.passwords.code_keys(code.clone()).await?;
        let expires_at = now() + LIFETIME.as_secs() as i64;
        self.inner.pairings.invites(|invites| {
            invites.retain(|_, i| (i.approval.session, i.approval.account) != (approval.session, approval.account));
            if invites.len() >= ALTOGETHER {
                return Err(Error::TooManyTries { wait: Duration::from_secs(60) });
            }
            let ends = Instant::now() + LIFETIME;
            let code = code.clone();
            let made = Invited {
                approval,
                code,
                only: None,
                keys,
                ends,
                expires_at,
                asked: Vec::new(),
                wrong: 0,
                used_by: None,
            };
            invites.insert(id.clone(), made);
            Ok(())
        })?;
        tracing::info!(by = viewer.account.id, account = approval.account, "made a code that signs a device in");
        Ok(Invite { id, code: halves(&code), expires_at })
    }

    /// A code that signs in a device somebody's invite just put on the list of private connections, sent to that device
    /// alone and used by its app. Whether `by` may let it in was asked when the invite was made and when it was shown.
    pub fn invite_listed_device(&self, account: i64, by: i64, device: &str) -> Result<String, Error> {
        let mut keys = Keys { find: [0; 32], proof: [0; 32] };
        // Nobody types it, so nothing is derived from it: these match no code.
        for key in [&mut keys.find, &mut keys.proof] {
            getrandom::fill(key).map_err(|e| Error::Crypto(e.to_string()))?;
        }
        let (id, code) = (token(12)?, letters(20)?);
        let made = Invited {
            // No session made it: it ends with either account's password or removal, or by itself.
            approval: Approval { account, by, session: 0 },
            code: code.clone(),
            only: Some(device.to_owned()),
            keys,
            ends: Instant::now() + LISTED_LIFETIME,
            expires_at: now() + LISTED_LIFETIME.as_secs() as i64,
            asked: Vec::new(),
            wrong: 0,
            used_by: None,
        };
        self.inner.pairings.invites(|invites| {
            if invites.len() >= ALTOGETHER {
                return Err(Error::TooManyTries { wait: Duration::from_secs(60) });
            }
            invites.insert(id, made);
            Ok(code)
        })
    }

    /// Where a code this session made stands. One that ran out, was taken back or ended with a restart isn't there.
    pub fn invite_state(&self, viewer: &Viewer, id: &str) -> Result<InviteState, Error> {
        self.inner.pairings.invites(|invites| {
            let made = invites.get(id).filter(|i| i.approval.session == viewer.session).ok_or(Error::NotFound)?;
            Ok(InviteState { used_by: made.used_by.clone(), expires_at: made.expires_at })
        })
    }

    /// Takes back a code this session made. A device that used it stays signed in.
    pub fn cancel_invite(&self, viewer: &Viewer, id: &str) -> Result<(), Error> {
        self.inner.pairings.invites(|invites| {
            invites.get(id).filter(|i| i.approval.session == viewer.session).ok_or(Error::NotFound)?;
            invites.remove(id);
            Ok(())
        })
    }

    /// Signs a device in with a code that was made for it, once. `from` is the connection ID the request came through the
    /// helper with, if it did: a code made for one listed device is no use to any other.
    pub async fn redeem_invite(
        &self,
        code: &str,
        from: Option<&str>,
        device: &str,
        platform: &str,
        address: IpAddr,
    ) -> Result<SignedIn, Error> {
        let (device, platform) = (clean_name(device, "/device")?, clean_name(platform, "/platform")?);
        self.inner.guessing.begin(address, None)?;
        let code = tidy(code);
        let approval = self.inner.pairings.invites(|invites| {
            let made = invites
                .values_mut()
                .find(|i| i.open() && i.code == code && i.only.as_deref().is_none_or(|only| from == Some(only)));
            made.map(|i| i.use_up(&device)).ok_or(Error::NotFound)
        })?;
        self.inner.guessing.right(address, None);
        tracing::info!(platform, %address, "a device used a code that was made for it");
        self.sign_device_in(approval, device).await
    }

    /// Proves to a device that this server made the code it means, without either end sending it. Not having made it is
    /// no wrong guess: a device asks every server it finds.
    pub fn challenge_invite(&self, find: &[u8; 32], device_nonce: &[u8; 32]) -> Result<Challenge, Error> {
        let mut nonce = [0; 32];
        getrandom::fill(&mut nonce).map_err(|e| Error::Crypto(e.to_string()))?;
        let key = self.inner.pairings.invites(|invites| {
            let made = invites.values_mut().find(|i| i.open() && i.keys.find == *find).ok_or(Error::NotFound)?;
            let now = Instant::now();
            made.asked.retain(|(_, until)| *until > now);
            if made.asked.len() >= CHALLENGES {
                return Err(Error::TooManyTries { wait: ANSWER_WITHIN });
            }
            made.asked.push((nonce, now + ANSWER_WITHIN));
            Ok(made.keys.proof)
        })?;
        let proof = prove(&key, Proof::Server, device_nonce, &nonce, self.server_id());
        Ok(Challenge { nonce, proof })
    }

    /// Signs a device in that proved knowing a code that was made for it, once. Three wrong proofs end the code.
    pub async fn answer_invite(
        &self,
        find: &[u8; 32],
        nonces: (&[u8; 32], &[u8; 32]),
        proof: &[u8; 32],
        (device, platform): (&str, &str),
        address: IpAddr,
    ) -> Result<SignedIn, Error> {
        let (device, platform) = (clean_name(device, "/device")?, clean_name(platform, "/platform")?);
        self.inner.guessing.begin(address, None)?;
        let (device_nonce, server_nonce) = nonces;
        let approval = self.inner.pairings.invites(|invites| {
            let made = invites.values_mut().find(|i| i.open() && i.keys.find == *find).ok_or(Error::NotFound)?;
            let now = Instant::now();
            // Each challenge is answered once, right or wrong.
            let asked = made.asked.iter().position(|(n, until)| n == server_nonce && *until > now);
            made.asked.swap_remove(asked.ok_or(Error::NotFound)?);
            let want = prove(&made.keys.proof, Proof::Device, device_nonce, server_nonce, self.server_id());
            if bool::from(want.ct_eq(proof)) {
                return Ok(made.use_up(&device));
            }
            made.wrong += 1;
            if made.wrong >= WRONG {
                invites.retain(|_, i| i.keys.find != *find);
            }
            Err(Error::NotFound)
        })?;
        self.inner.guessing.right(address, None);
        tracing::info!(platform, %address, "a device proved knowing a code that was made for it");
        self.sign_device_in(approval, device).await
    }

    async fn sign_device_in(&self, approval: Approval, device: String) -> Result<SignedIn, Error> {
        let id = approval.account;
        let write = self.inner.db.write(move |tx| {
            let sql = format!("SELECT {} FROM accounts a WHERE a.id = ?1", Account::COLUMNS);
            let account = tx.query_row(&sql, [id], Account::read).optional()?.ok_or(Error::NotFound)?;
            // However it was let in: no device pairs with a server that is half set up.
            if !first_run::complete(tx)? {
                return Err(Error::SetupUnfinished);
            }
            sessions::issue(tx, account, &device, None)
        });
        let signed_in = write.await?;
        tracing::info!(account = id, by = approval.by, "signed in with a code");
        Ok(signed_in)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrong_pins_are_counted_down_and_then_wait() {
        let asking = Asking {
            id: "a".into(),
            device: "Living room".into(),
            platform: "tv".into(),
            address: IpAddr::from([192, 0, 2, 1]),
            expires_at: 0,
        };
        let (secret, ends) = (sessions::hash("secret"), Instant::now() + LIFETIME);
        let mut w = Waiting { asking, code: "ABCDEF".into(), secret, ends, approved: None, wrong: 0, held: None };
        assert!(matches!(w.check_pin(None), Err(Error::Invalid { .. })), "a missing one isn't a try");
        for left in (1..PIN_TRIES).rev() {
            assert!(matches!(w.check_pin(Some("nope")), Err(Error::WrongPairingPin { left: l }) if l == left));
        }
        assert!(matches!(w.check_pin(Some("nope")), Err(Error::TooManyTries { wait }) if wait == PIN_WAIT));
        let right = w.pin();
        assert!(right.ends_at > now() - 1 && right.ends_at <= now() + 30 && right.ends_at % 30 == 0);
        assert!(matches!(w.check_pin(Some(&right.shown)), Err(Error::TooManyTries { .. })), "the right one waits too");
        w.held = Some(Instant::now());
        let now = w.pin();
        w.check_pin(Some(&now.shown)).expect("after the wait");
        assert_eq!(w.wrong, 0);
    }
}
