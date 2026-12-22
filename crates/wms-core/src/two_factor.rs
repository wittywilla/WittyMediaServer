// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Two-factor sign-in: time-based one-time codes (RFC 6238), the kind every authenticator app makes, and recovery codes
//! for a lost phone. And confirming a session with the password again before something that can't be undone.

use std::net::IpAddr;

use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Core, Error, Role, Settings, Turn, Viewer, accounts, accounts::name_key, happened::end_sessions, now};

/// Seconds a code lasts.
const STEP: i64 = 30;
/// Steps either side that are still accepted, for clocks that are a little off.
const WINDOW: i64 = 1;
/// How many recovery codes are made.
const RECOVERY: usize = 8;
/// How long a session stays confirmed.
const CONFIRMED_FOR: i64 = 10 * 60;

/// Whether two-factor sign-in is on for an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TwoFactor {
    /// It's on.
    pub on: bool,
    /// Recovery codes not used yet.
    pub recovery_left: usize,
    /// It can be turned on: adults only.
    pub available: bool,
}

/// What an authenticator app needs.
#[derive(Clone)]
pub struct TwoFactorSetup {
    /// To type in.
    pub secret: String,
    /// An `otpauth` address, for a QR code.
    pub uri: String,
}

impl std::fmt::Debug for TwoFactorSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TwoFactorSetup").finish_non_exhaustive()
    }
}

/// The code for a time step.
fn code_at(secret: &[u8], step: i64) -> String {
    let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(secret).expect("HMAC takes a key of any length");
    mac.update(&step.to_be_bytes());
    let sum = mac.finalize().into_bytes();
    let at = usize::from(sum[sum.len() - 1] & 0x0f);
    let n = u32::from_be_bytes([sum[at], sum[at + 1], sum[at + 2], sum[at + 3]]) & 0x7fff_ffff;
    format!("{:06}", n % 1_000_000)
}

/// The time step a code belongs to, if it's from near now.
fn step_of(secret: &[u8], code: &str, now: i64) -> Option<i64> {
    let current = now / STEP;
    (current - WINDOW..=current + WINDOW)
        .find(|&step| bool::from(code_at(secret, step).as_bytes().ct_eq(code.as_bytes())))
}

/// The code to show now for a secret both sides hold.
pub(crate) fn code_now(secret: &[u8], now: i64) -> String {
    code_at(secret, now / STEP)
}

/// When the code for now is followed by the next one.
pub(crate) fn code_ends(now: i64) -> i64 {
    (now / STEP + 1) * STEP
}

/// Whether this is the code for about now.
pub(crate) fn is_now(secret: &[u8], code: &str, now: i64) -> bool {
    step_of(secret, &tidy(code), now).is_some()
}

/// Authenticator apps show "123 456", and people type recovery codes as "abcde-fghij".
fn tidy(code: &str) -> String {
    let code: String = code.trim().to_lowercase().chars().filter(|c| !matches!(c, ' ' | '-')).collect();
    if code.len() > 32 { String::new() } else { code }
}

/// Recovery codes are long and random, so a fast hash is enough.
fn hash_recovery(code: &str) -> String {
    Sha256::digest(code).iter().map(|b| format!("{b:02x}")).collect()
}

/// New recovery codes, and their hashes as they're kept.
fn new_recovery() -> Result<(Vec<String>, String), Error> {
    let mut codes = Vec::with_capacity(RECOVERY);
    for _ in 0..RECOVERY {
        let word = BASE32_NOPAD.encode(&random(7)?).to_lowercase();
        codes.push(format!("{}-{}", &word[..5], &word[5..10]));
    }
    let hashes: Vec<String> = codes.iter().map(|c| hash_recovery(&tidy(c))).collect();
    let hashes = serde_json::to_string(&hashes).map_err(|e| Error::Kept(e.to_string()))?;
    Ok((codes, hashes))
}

fn random(bytes: usize) -> Result<Vec<u8>, Error> {
    let mut random = vec![0; bytes];
    getrandom::fill(&mut random).map_err(|e| Error::Crypto(e.to_string()))?;
    Ok(random)
}

/// Uses a code for an account that has two-factor sign-in on: one from the app, once, or an unused recovery code, which
/// is used up. False when it's wrong, already used, or the account doesn't have it on.
pub(crate) fn use_code(c: &Connection, account: i64, code: &str) -> Result<bool, Error> {
    let code = tidy(code);
    if code.is_empty() {
        return Ok(false);
    }
    let sql = "SELECT totp_secret, totp_last, recovery_codes FROM accounts WHERE id = ?1 AND totp_on = 1";
    let row = c.query_row(sql, [account], |r| {
        Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?, r.get::<_, Option<String>>(2)?))
    });
    let Some((secret, last, recovery)) = row.optional()? else { return Ok(false) };
    if code.len() == 6 {
        let Some(secret) = secret.and_then(|s| BASE32_NOPAD.decode(s.as_bytes()).ok()) else { return Ok(false) };
        let Some(step) = step_of(&secret, &code, now()) else { return Ok(false) };
        if step <= last {
            return Ok(false);
        }
        c.execute("UPDATE accounts SET totp_last = ?1 WHERE id = ?2", params![step, account])?;
        return Ok(true);
    }
    let mut hashes: Vec<String> = recovery.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default();
    let want = hash_recovery(&code);
    let Some(at) = hashes.iter().position(|h| bool::from(h.as_bytes().ct_eq(want.as_bytes()))) else {
        return Ok(false);
    };
    hashes.remove(at);
    let rest = serde_json::to_string(&hashes).map_err(|e| Error::Kept(e.to_string()))?;
    c.execute("UPDATE accounts SET recovery_codes = ?1 WHERE id = ?2", params![rest, account])?;
    Ok(true)
}

/// Whether an account has two-factor sign-in on.
pub(crate) fn is_on(c: &Connection, account: i64) -> Result<bool, Error> {
    let sql = "SELECT totp_on <> 0 FROM accounts WHERE id = ?1";
    Ok(c.query_row(sql, [account], |r| r.get(0)).optional()?.unwrap_or(false))
}

fn clear(c: &Connection, account: i64) -> Result<usize, Error> {
    let sql = "UPDATE accounts SET totp_secret = NULL, totp_on = 0, totp_last = 0, recovery_codes = NULL WHERE id = ?1";
    Ok(c.execute(sql, [account])?)
}

/// Turns off an account's two-factor sign-in, by name, and signs it out everywhere. For `wittymediaserver reset-2fa`,
/// on the server's own computer: the way back for an administrator who lost their phone and their recovery codes.
pub fn reset_two_factor_by_name(c: &Connection, name: &str) -> Result<(), Error> {
    let id: Option<i64> =
        c.query_row("SELECT id FROM accounts WHERE name_key = ?1", [name_key(name)], |r| r.get(0)).optional()?;
    let id = id.ok_or(Error::NotFound)?;
    clear(c, id)?;
    c.execute("DELETE FROM sessions WHERE account_id = ?1", [id])?;
    Ok(())
}

impl Viewer {
    /// Fails unless this session was confirmed with the password a little while ago.
    pub fn confirmed(&self) -> Result<(), Error> {
        if self.confirmed_until > now() { Ok(()) } else { Err(Error::ConfirmNeeded) }
    }
}

impl Core {
    /// Confirms this session with the account's password, and its code when two-factor sign-in is on, so that for a
    /// little while it may do things that can't be undone. Wrong tries count like wrong sign-ins.
    pub async fn confirm(
        &self,
        viewer: &Viewer,
        password: String,
        code: Option<String>,
        address: IpAddr,
    ) -> Result<(), Error> {
        let key = name_key(&viewer.account.name);
        let begin = || self.inner.guessing.begin(address, Some(&key));
        self.own_password(viewer, password, code, address, begin).await?;
        self.inner.guessing.right(address, Some(&key));
        let session = viewer.session;
        let write = self.inner.db.write(move |tx| {
            let sql = "UPDATE sessions SET confirmed_until = ?1 WHERE id = ?2";
            tx.execute(sql, params![now() + CONFIRMED_FOR, session])?;
            Ok::<_, Error>(())
        });
        write.await
    }

    /// Checks the password of whoever is signed in, and their code when two-factor sign-in is on, for one request that
    /// came with them. The session isn't confirmed by it.
    ///
    /// Wrong tries are counted for the account alone, apart from sign-ins: guesses here never keep anyone from signing
    /// in, and guesses at sign-in never keep someone who is signed in from confirming. Only the right password, with
    /// the right code where there is one, ends the count.
    pub async fn check_password(
        &self,
        viewer: &Viewer,
        password: String,
        code: Option<String>,
        address: IpAddr,
    ) -> Result<(), Error> {
        let account = viewer.account.id;
        let begin = || self.inner.confirming.begin_account(account);
        self.own_password(viewer, password, code, address, begin).await?;
        self.inner.confirming.right_account(account);
        Ok(())
    }

    /// Whether these are the password, and the code when two-factor sign-in is on, of whoever is signed in. `begin`
    /// counts the try before the password is looked at, or refuses it.
    async fn own_password(
        &self,
        viewer: &Viewer,
        password: String,
        code: Option<String>,
        address: IpAddr,
        begin: impl FnOnce() -> Result<(), Error> + Send,
    ) -> Result<(), Error> {
        let account = viewer.account.id;
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT password_hash FROM accounts WHERE id = ?1";
            let stored: Option<String> = c.query_row(sql, [account], |r| r.get(0)).optional()?;
            Ok::<_, Error>((stored.filter(|s| !s.is_empty()), is_on(c, account)?))
        });
        let (stored, two_factor) = read.await?;
        // It's their own account, so saying it has two-factor sign-in gives nothing away, and isn't a try.
        if two_factor && code.is_none() {
            return Err(Error::CodeNeeded);
        }
        begin()?;
        if !self.inner.passwords.check(Turn::SignedIn, password, stored).await? {
            tracing::warn!(account, %address, "a confirmation was refused");
            return Err(Error::WrongPassword);
        }
        if let (true, Some(code)) = (two_factor, code) {
            let used = self.inner.db.write(move |tx| use_code(tx, account, &code));
            if !used.await? {
                return Err(Error::CodeWrong);
            }
        }
        Ok(())
    }

    /// Whether two-factor sign-in is on for this account.
    pub async fn two_factor(&self, viewer: &Viewer) -> Result<TwoFactor, Error> {
        let (account, available) = (viewer.account.id, viewer.account.role.is_adult());
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT totp_on <> 0, recovery_codes FROM accounts WHERE id = ?1";
            let (on, recovery) = c.query_row(sql, [account], |r| Ok((r.get(0)?, r.get::<_, Option<String>>(1)?)))?;
            let left = recovery.and_then(|r| serde_json::from_str::<Vec<String>>(&r).ok()).map_or(0, |h| h.len());
            Ok::<_, Error>(TwoFactor { on, recovery_left: left, available })
        });
        read.await
    }

    /// A new secret for an authenticator app. Nothing changes for signing in until [`Core::turn_on_two_factor`] sees a
    /// code made from it. Takes a confirmed session.
    pub async fn start_two_factor(&self, viewer: &Viewer) -> Result<TwoFactorSetup, Error> {
        if !viewer.account.role.is_adult() {
            return Err(Error::NotAllowed("Two-factor sign-in is for adults' accounts."));
        }
        viewer.confirmed()?;
        let secret = BASE32_NOPAD.encode(&random(20)?);
        let (account, name, kept) = (viewer.account.id, viewer.account.name.clone(), secret.clone());
        let write = self.inner.db.write(move |tx| {
            if is_on(tx, account)? {
                return Err(Error::Conflict("Two-factor sign-in is already on. Turn it off first."));
            }
            let sql = "UPDATE accounts SET totp_secret = ?1, totp_on = 0, totp_last = 0, recovery_codes = NULL
                       WHERE id = ?2";
            tx.execute(sql, params![kept, account])?;
            Ok(Settings::read(tx)?.server_name)
        });
        let server = write.await?;
        let issuer = if server.trim().is_empty() { "WittyMediaServer".to_owned() } else { server };
        let label = format!("{}:{}", escape(&issuer), escape(&name));
        let uri = format!(
            "otpauth://totp/{label}?secret={secret}&issuer={}&algorithm=SHA1&digits=6&period={STEP}",
            escape(&issuer)
        );
        Ok(TwoFactorSetup { secret, uri })
    }

    /// Turns two-factor sign-in on, once a code from the new secret works. Answers the recovery codes, shown only now,
    /// and signs out every other device.
    pub async fn turn_on_two_factor(&self, viewer: &Viewer, code: &str, address: IpAddr) -> Result<Vec<String>, Error> {
        let key = format!("code:{}", viewer.account.id);
        self.inner.guessing.begin(address, Some(&key))?;
        let (codes, hashes) = new_recovery()?;
        let (account, session, code) = (viewer.account.id, viewer.session, tidy(code));
        let write = self.inner.db.write(move |tx| {
            let sql = "SELECT totp_secret, totp_on <> 0 FROM accounts WHERE id = ?1";
            let (secret, on): (Option<String>, bool) = tx.query_row(sql, [account], |r| Ok((r.get(0)?, r.get(1)?)))?;
            if on {
                return Err(Error::Conflict("Two-factor sign-in is already on."));
            }
            let secret = secret.and_then(|s| BASE32_NOPAD.decode(s.as_bytes()).ok());
            let secret = secret.ok_or(Error::Conflict("Start setting up two-factor sign-in again."))?;
            let step = step_of(&secret, &code, now()).ok_or(Error::CodeWrong)?;
            let sql = "UPDATE accounts SET totp_on = 1, totp_last = ?1, recovery_codes = ?2 WHERE id = ?3";
            tx.execute(sql, params![step, hashes, account])?;
            end_sessions(tx, "account_id = ?1 AND id <> ?2", [account, session])
        });
        self.sessions_ended(&write.await?);
        self.inner.guessing.right(address, Some(&key));
        tracing::info!(account = viewer.account.id, "two-factor sign-in was turned on");
        self.account_changed(viewer.account.id);
        self.tell(crate::Change::Accounts);
        Ok(codes)
    }

    /// Makes new recovery codes in place of the old ones, which stop working. Two-factor sign-in stays on. Takes the
    /// password and a code, both, as turning it off does. Wrong tries count like wrong sign-ins, and leave the old codes
    /// as they were.
    pub async fn renew_recovery_codes(
        &self,
        viewer: &Viewer,
        password: String,
        code: String,
        address: IpAddr,
    ) -> Result<Vec<String>, Error> {
        const OFF: Error = Error::Conflict("Two-factor sign-in is off, so it has no recovery codes.");
        let account = viewer.account.id;
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT password_hash FROM accounts WHERE id = ?1";
            let stored: Option<String> = c.query_row(sql, [account], |r| r.get(0)).optional()?;
            Ok::<_, Error>((stored.filter(|s| !s.is_empty()), is_on(c, account)?))
        });
        let (stored, on) = read.await?;
        if !on {
            return Err(OFF);
        }
        let key = name_key(&viewer.account.name);
        self.inner.guessing.begin(address, Some(&key))?;
        if !self.inner.passwords.check(Turn::SignedIn, password, stored.clone()).await? {
            tracing::warn!(account, %address, "new recovery codes were refused");
            return Err(Error::WrongPassword);
        }
        let (codes, hashes) = new_recovery()?;
        let write = self.inner.db.write(move |tx| {
            // The password may have been changed while this one was being checked.
            let sql = "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND password_hash = ?2)";
            if !tx.query_row(sql, params![account, stored], |r| r.get::<_, bool>(0))? {
                return Err(Error::WrongPassword);
            }
            if !use_code(tx, account, &code)? {
                return Err(Error::CodeWrong);
            }
            let sql = "UPDATE accounts SET recovery_codes = ?1 WHERE id = ?2 AND totp_on = 1";
            if tx.execute(sql, params![hashes, account])? == 0 { Err(OFF) } else { Ok(()) }
        });
        write.await.inspect_err(|e| {
            if matches!(e, Error::CodeWrong) {
                tracing::warn!(account, %address, "new recovery codes were refused");
            }
        })?;
        self.inner.guessing.right(address, Some(&key));
        tracing::info!(target: "auth", audit = true, account, "new recovery codes were made");
        self.tell(crate::Change::Me(account));
        Ok(codes)
    }

    /// Turns two-factor sign-in off, and forgets the secret and recovery codes. Takes a confirmed session.
    pub async fn turn_off_two_factor(&self, viewer: &Viewer) -> Result<(), Error> {
        viewer.confirmed()?;
        let account = viewer.account.id;
        self.inner.db.write(move |tx| clear(tx, account)).await?;
        tracing::info!(account, "two-factor sign-in was turned off");
        self.account_changed(account);
        self.tell(crate::Change::Accounts);
        Ok(())
    }

    /// Turns off someone else's two-factor sign-in, for a lost phone and lost recovery codes, and signs them out
    /// everywhere. Not one's own, and not another administrator's: that's done on the server's own computer.
    pub async fn reset_two_factor(&self, viewer: &Viewer, id: i64) -> Result<(), Error> {
        if id == viewer.account.id {
            return Err(Error::Conflict("Turn your own two-factor sign-in off from your account."));
        }
        let asking = viewer.clone();
        let write = self.inner.db.write(move |tx| {
            let account = accounts::looked_after(tx, &asking, id)?;
            if account.role == Role::Admin {
                return Err(Error::NotAllowed(
                    "Another administrator's is turned off on the server's own computer, with wittymediaserver reset-2fa.",
                ));
            }
            clear(tx, id)?;
            end_sessions(tx, "account_id = ?1", [id])
        });
        self.sessions_ended(&write.await?);
        tracing::warn!(account = id, by = viewer.account.id, "two-factor sign-in was reset");
        self.account_changed(id);
        self.tell(crate::Change::Accounts);
        Ok(())
    }
}

/// Percent-escapes everything but letters, digits and `-._~`, for an otpauth address.
fn escape(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The code an authenticator app would show now, for tests.
#[doc(hidden)]
pub fn current_code(secret: &str) -> String {
    BASE32_NOPAD.decode(secret.as_bytes()).map(|s| code_at(&s, now() / STEP)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc_6238_codes() {
        // The RFC's SHA-1 key, and its times, cut to six digits.
        let key = b"12345678901234567890";
        assert_eq!(code_at(key, 59 / STEP), "287082");
        assert_eq!(code_at(key, 1_111_111_109 / STEP), "081804");
        assert_eq!(code_at(key, 2_000_000_000 / STEP), "279037");
    }

    #[test]
    fn codes_near_now_are_accepted() {
        let key = b"12345678901234567890";
        let now = 1_111_111_109;
        assert_eq!(step_of(key, &code_at(key, now / STEP - 1), now), Some(now / STEP - 1));
        assert_eq!(step_of(key, &code_at(key, now / STEP - 2), now), None);
        assert_eq!(tidy(" 123 456 "), "123456");
        assert_eq!(tidy("ABCDE-FGHIJ"), "abcdefghij");
    }
}
