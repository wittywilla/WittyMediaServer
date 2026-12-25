// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, PoisonError},
};

use sha2::{Digest, Sha256};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Account, Core, Error, Limits, Role, Settings, Turn, accounts,
    accounts::name_key,
    events::Change,
    first_run,
    happened::{Happened, end_sessions},
    now, settings, token, two_factor,
};

/// How long a session lasts without being used.
const LIFETIME: i64 = 90 * 24 * 60 * 60;

/// How long a sign-in lasts once its token has crossed the internet without encryption: whoever read it on the way can
/// use it only this long.
const PLAIN_AWAY_LIFETIME: i64 = 24 * 60 * 60;

/// How old "last seen" may get before it's written again, unless the address, place or way of connecting changed.
/// Playing video makes a request every few seconds, which mustn't mean a disk write every few seconds.
const WRITE_EVERY: i64 = 60;

/// How long a sign-in counts as streaming after a request for video or sound.
const STREAM_HOLD: i64 = 30;

/// How many peer-to-peer devices a sign-in remembers being used from. A sign-in belongs to one device; more than one
/// means its token was carried elsewhere, and each of them signs it out when it is ended.
const MAX_P2P_DEVICES: usize = 4;

/// Where a request came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Origin {
    /// The address it came from.
    pub address: IpAddr,
    /// Whether it was made at the server's own computer.
    pub here: bool,
    /// Whether it was made on the home network, or at the server's own computer. Kids and guests without a password
    /// sign in only here.
    pub home: bool,
    /// Whether it came over the encrypted port, or through a private connection, which encrypts it itself.
    pub secure: bool,
    /// Whether another server passed it on (a reverse proxy), which may have taken the encryption off.
    pub proxied: bool,
}

impl Origin {
    /// Where it came from, for the list of signed-in devices: `machine`, `home`, `vpn` or `internet`.
    pub fn place(&self) -> &'static str {
        let vpn = match self.address {
            // 100.64.0.0/10 is what VPNs of the shared-address kind hand out.
            IpAddr::V4(a) => a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 0x40,
            IpAddr::V6(a) => a.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
        };
        match (self.here, self.home, vpn) {
            (true, ..) => "machine",
            (_, true, _) => "home",
            (_, _, true) => "vpn",
            _ => "internet",
        }
    }

    /// How it connected: `https`, `proxy` (passed on by another server) or `http`.
    pub fn via(&self) -> &'static str {
        match (self.secure, self.proxied) {
            (true, _) => "https",
            (_, true) => "proxy",
            _ => "http",
        }
    }

    /// Whether the sign-in's token crossed the internet with nothing to hide it. A proxy is taken to have encrypted
    /// it, as the server can't tell.
    pub fn plain_away(&self) -> bool {
        !self.home && !self.secure && !self.proxied
    }
}

/// Someone signed in. Everything that depends on who's asking takes one.
#[derive(Debug, Clone)]
pub struct Viewer {
    /// Their account.
    pub account: Account,
    /// The session they're using.
    pub session: i64,
    /// What they may see. Every question about libraries and titles asks these.
    pub limits: Limits,
    /// Until when this session may do things that can't be undone without the password again.
    pub(crate) confirmed_until: i64,
    /// Who the server asks for two-factor sign-in: [`Viewer::two_factor_met`].
    pub(crate) rules: crate::TwoFactorRules,
    /// The only device key this session may be used with, or empty.
    pub(crate) only_from: String,
    /// Where what they are refused is written down.
    pub(crate) refusals: crate::activity::Refusals,
}

/// What an account may see, whoever is asking: for telling whether a title may be shown to someone who isn't the
/// caller. `None` when there is no such account.
pub fn limits_of(c: &Connection, account: i64) -> Result<Option<Limits>, Error> {
    let row = c
        .prepare_cached("SELECT role, limits FROM accounts WHERE id = ?1")?
        .query_row([account], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?)))
        .optional()?;
    let Some((role, limits)) = row else { return Ok(None) };
    crate::limits::now(c, account, Role::kept(&role), limits.as_deref()).map(Some)
}

impl Viewer {
    /// Whether they run the server.
    pub fn is_admin(&self) -> bool {
        self.account.role == Role::Admin
    }

    /// Whether their limits let them do something; refused with words to show when not.
    pub fn may(&self, feature: crate::Feature) -> Result<(), Error> {
        if self.limits.can(feature) {
            return Ok(());
        }
        self.was_refused(crate::Refused::Feature(feature));
        Err(Error::FeatureOff(feature))
    }
}

/// Which account to switch a device to, and what shows it's allowed.
#[derive(Clone, Default)]
pub struct Switch {
    /// The account's name.
    pub name: String,
    /// Its password, unless it signs in with a tap.
    pub password: Option<String>,
    /// Its two-factor code, when it has that on.
    pub code: Option<String>,
    /// What to call the device.
    pub device: String,
    /// The parents' PIN, to leave a child's account that's kept on its device.
    pub pin: Option<String>,
}

impl std::fmt::Debug for Switch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Switch").field("name", &self.name).field("device", &self.device).finish_non_exhaustive()
    }
}

/// A session that was just made. The token is kept nowhere else.
pub struct SignedIn {
    /// What the device signs its requests with.
    pub token: String,
    /// Whose it is.
    pub account: Account,
}

impl std::fmt::Debug for SignedIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SignedIn").field("account", &self.account).finish_non_exhaustive()
    }
}

/// A device that's signed in.
#[derive(Debug, Clone)]
pub struct Session {
    /// Its number.
    pub id: i64,
    /// Whose it is.
    pub account: i64,
    /// The name of that account.
    pub account_name: String,
    /// What it called itself.
    pub device: String,
    /// When it signed in.
    pub created_at: i64,
    /// When it was last used.
    pub last_seen_at: i64,
    /// When it ends, unless it is used again.
    pub expires_at: i64,
    /// The address it was last used from; empty when that isn't known.
    pub address: String,
    /// Where that is: `machine`, `home`, `vpn` or `internet`; empty when not known.
    pub place: String,
    /// How it connected: `http`, `https` or `proxy`; empty when not known.
    pub via: String,
    /// Whether it asked for video or sound a moment ago.
    pub streaming: bool,
    /// Whether its token crossed the internet without encryption, so it ends within a day.
    pub plain_away: bool,
}

/// An account whose password would fall quickly to guessing, or hasn't been judged yet.
#[derive(Debug, Clone)]
pub struct WeakAccount {
    /// Its number.
    pub id: i64,
    /// The name it signs in with.
    pub name: String,
    /// Whether it's an administrator.
    pub admin: bool,
    /// Nobody has set its password since passwords were judged, so it isn't known.
    pub unknown: bool,
}

/// What administrators should look at to keep the server safe.
#[derive(Debug, Clone)]
pub struct Security {
    /// Accounts to change the password of: adults and administrators with a weak or unjudged one, and kids and guests
    /// with a short PIN.
    pub weak: Vec<WeakAccount>,
    /// How many administrators sign in with a password only.
    pub admins_without_two_factor: u32,
    /// How many sign-ins have crossed the internet without encryption and haven't ended.
    pub plain_sessions: u32,
    /// Who has to wait before signing in again, after wrong passwords or codes. One with neither an address nor a name
    /// is a name that is no account's: it isn't said, as people type passwords there.
    pub lockouts: Vec<crate::Lockout>,
    /// How many sign-ins were refused in the last day, up to 500.
    pub refused: u32,
}

/// What is known of one sign-in's use, held in memory.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    seen_at: i64,
    written_at: i64,
    streamed_at: i64,
    address: String,
    place: &'static str,
    via: &'static str,
    plain: bool,
    p2p: String,
}

/// The use of every sign-in since the server started.
#[derive(Debug, Default)]
pub(crate) struct Activity(Mutex<HashMap<i64, Seen>>);

impl Activity {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<i64, Seen>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn forget(&self, session: i64) {
        self.lock().remove(&session);
    }
}

/// Makes a session for `account`.
pub(crate) fn issue(
    c: &Connection,
    account: Account,
    device: &str,
    origin: Option<&Origin>,
) -> Result<SignedIn, Error> {
    // However the device was let in: an account that has ended signs in nowhere.
    if limits_of(c, account.id)?.is_none_or(|l| l.ended()) {
        return Err(Error::AccountEnded);
    }
    let (token, now) = (token(32)?, now());
    let plain = origin.is_some_and(|o| o.plain_away());
    let lasts = if plain { PLAIN_AWAY_LIFETIME } else { LIFETIME };
    let address = origin.map(|o| o.address.to_string()).unwrap_or_default();
    let (place, via) = origin.map_or(("", ""), |o| (o.place(), o.via()));
    c.execute(
        "INSERT INTO sessions (account_id, token_hash, device, created_at, last_seen_at, expires_at, address, place, via, plain_away)
         VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![account.id, hash(&token), device, now, now + lasts, address, place, via, plain],
    )?;
    Ok(SignedIn { token, account })
}

/// A token is 256 random bits, so a plain hash is enough: there's nothing to guess.
pub(crate) fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token).to_vec()
}

impl Core {
    /// Signs in with a name and password. Without a password it signs in to a kids' or guest account that has none,
    /// and only at home while the sign-in screen shows profiles there.
    pub async fn sign_in(
        &self,
        name: &str,
        password: Option<String>,
        code: Option<String>,
        device: String,
        origin: Origin,
    ) -> Result<SignedIn, Error> {
        let address = origin.address;
        let key = name_key(name);
        self.inner.guessing.begin(address, Some(&key))?;
        let lookup = key.clone();
        let read = self.inner.db.read(move |c| {
            let sql = format!("SELECT {}, a.password_hash FROM accounts a WHERE a.name_key = ?1", Account::COLUMNS);
            let row = c.query_row(&sql, [lookup], |r| Ok((Account::read(r)?, r.get::<_, String>(Account::WIDTH)?)));
            Ok::<_, Error>((row.optional()?, Settings::read(c)?))
        });
        let (found, settings) = read.await?;
        let (account, stored) = found.unzip();
        let right = match password {
            // An empty hash is no password, and nothing typed matches it.
            Some(password) => {
                let stored = stored.clone().filter(|s| !s.is_empty());
                self.inner.passwords.check(Turn::from_home(origin.home), password, stored).await?
            }
            None => {
                let tap = stored.as_deref() == Some("") && origin.home && settings.shows_profiles(true);
                if !tap {
                    // As long as checking a password, so a refusal doesn't say whether the account has one.
                    self.inner.passwords.check(Turn::from_home(origin.home), String::new(), None).await?;
                }
                tap
            }
        };
        let (Some(account), Some(stored), true) = (account, stored, right) else {
            self.inner.guessing.refused();
            tracing::warn!(%address, "a sign-in was refused");
            return Err(Error::WrongPassword);
        };
        let write = self.inner.db.write(move |tx| {
            // The password may have been changed, or the account deleted, while this one was being checked.
            let sql = "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND password_hash = ?2)";
            if !tx.query_row(sql, params![account.id, stored], |r| r.get::<_, bool>(0))? {
                return Err(Error::WrongPassword);
            }
            if account.role != Role::Admin && !first_run::complete(tx)? {
                return Err(Error::SetupUnfinished);
            }
            if two_factor::is_on(tx, account.id)? {
                let code = code.ok_or(Error::CodeNeeded)?;
                if !two_factor::use_code(tx, account.id, &code)? {
                    return Err(Error::CodeWrong);
                }
            }
            // Who can set it up is let in to do that, and to nothing else. Who can't has nothing to do here.
            if let Err(e @ Error::TwoFactorAway) = crate::TwoFactorRules::read(tx)?.check(&account, origin.home) {
                return Err(e);
            }
            issue(tx, account, &device, Some(&origin))
        });
        let signed_in = write.await.inspect_err(|e| {
            match e {
                Error::WrongPassword | Error::CodeWrong => self.inner.guessing.refused(),
                // They knew the password, so it was no guess.
                Error::TwoFactorAway | Error::AccountEnded => self.inner.guessing.right(address, Some(&key)),
                _ => {}
            }
        })?;
        // Counted as right only once the code is too, so codes can't be guessed faster than passwords.
        self.inner.guessing.right(address, Some(&key));
        tracing::info!(account = signed_in.account.id, %address, "signed in");
        Ok(signed_in)
    }

    /// The accounts to pick from on the sign-in screen, by name, and whether to show them here at all.
    pub async fn profiles(&self, origin: Origin) -> Result<(bool, Vec<Account>), Error> {
        let read = self.inner.db.read(move |c| {
            if !Settings::read(c)?.shows_profiles(origin.home) {
                return Ok((false, Vec::new()));
            }
            let sql = format!("SELECT {} FROM accounts a ORDER BY a.name_key", Account::COLUMNS);
            let mut accounts: Vec<Account> =
                c.prepare_cached(&sql)?.query_map([], Account::read)?.collect::<Result<_, _>>()?;
            // One whose limits can't be read stays to be picked, and says so when it is.
            accounts.retain(|a| !matches!(limits_of(c, a.id), Ok(Some(l)) if l.ended()));
            Ok::<_, Error>((true, accounts))
        });
        read.await
    }

    /// Signs this device in to another account, and out of this one. If it fails, the device stays as it was.
    pub async fn switch_profile(&self, viewer: &Viewer, to: Switch, origin: Origin) -> Result<SignedIn, Error> {
        let Switch { name, password, code, device, pin } = to;
        let name = name.as_str();
        if name_key(name) == name_key(&viewer.account.name) {
            return Err(Error::Conflict("This device is already signed in to that account."));
        }
        // A child can't leave an account that's kept on the device. A parent shows they're there with the PIN, or by
        // signing in with a password, which only the other account's owner knows.
        if self.kept(viewer).await? {
            match (&pin, &password) {
                (Some(pin), _) => self.check_parents_pin(viewer, pin.clone(), origin.address).await?,
                (None, Some(_)) => {}
                (None, None) => return Err(Error::PinNeeded),
            }
        }
        let signed_in = self.sign_in(name, password, code, device, origin).await?;
        let session = viewer.session;
        let write = self.inner.db.write(move |tx| end_sessions(tx, "id = ?1", [session]));
        self.sessions_ended(&write.await?);
        tracing::info!(from = viewer.account.id, to = signed_in.account.id, "a device switched account");
        Ok(signed_in)
    }

    /// Whether this is a child's account that's kept on its device: leaving it takes the parents' PIN.
    pub(crate) async fn kept(&self, viewer: &Viewer) -> Result<bool, Error> {
        let kept = !viewer.account.role.is_adult() && viewer.limits.kept_on_device;
        Ok(kept && self.inner.db.read(settings::parents_pin).await?.is_some())
    }

    /// Checks the parents' PIN. Wrong tries are counted for the account and the address, like wrong passwords.
    pub(crate) async fn check_parents_pin(&self, viewer: &Viewer, pin: String, address: IpAddr) -> Result<(), Error> {
        let key = format!("pin:{}", viewer.account.id);
        self.inner.guessing.begin(address, Some(&key))?;
        let stored = self.inner.db.read(settings::parents_pin).await?;
        if !self.inner.passwords.check(Turn::SignedIn, pin, stored).await? {
            tracing::warn!(account = viewer.account.id, %address, "a wrong parents' PIN");
            return Err(Error::WrongPin);
        }
        self.inner.guessing.right(address, Some(&key));
        Ok(())
    }

    /// Who a token belongs to, if it's still good. What the server's rules ask of them ([`Viewer::two_factor_met`]) is
    /// for the caller to look at, which knows where the request came from.
    pub async fn viewer(&self, token: &str) -> Result<Option<Viewer>, Error> {
        Ok(self.find_viewer("s.token_hash = ?1", hash(token)).await?.map(|(viewer, _)| viewer))
    }

    /// Whether an account is signed in anywhere.
    pub async fn is_signed_in(&self, account: i64) -> Result<bool, Error> {
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT EXISTS (SELECT 1 FROM sessions WHERE account_id = ?1 AND expires_at > ?2)";
            Ok::<_, Error>(c.prepare_cached(sql)?.query_row([account, now()], |r| r.get(0))?)
        });
        read.await
    }

    /// Who's using a session, as things are now, if it's still good. Nobody, while the server's rules ask them for
    /// two-factor sign-in where they last were, and they don't have it on.
    pub async fn viewer_of(&self, session: i64) -> Result<Option<Viewer>, Error> {
        let found = self.find_viewer("s.id = ?1", session).await?;
        Ok(found.filter(|(v, home)| v.rules.check(&v.account, *home).is_ok()).map(|(viewer, _)| viewer))
    }

    /// The viewer, and whether they were at home when they last asked for something.
    async fn find_viewer(
        &self,
        which: &'static str,
        value: impl wms_db::rusqlite::ToSql + Send + 'static,
    ) -> Result<Option<(Viewer, bool)>, Error> {
        let (now, refusals) = (now(), crate::activity::Refusals::new(self));
        let read = self.inner.db.read(move |c| {
            let sql = format!(
                "SELECT {}, a.limits, s.id, s.confirmed_until, s.place IN ('machine', 'home'), s.only_from FROM sessions s JOIN accounts a ON a.id = s.account_id
                 WHERE {which} AND s.expires_at > ?2",
                Account::COLUMNS
            );
            const NEXT: usize = Account::WIDTH;
            let mut query = c.prepare_cached(&sql)?;
            let row = query.query_row(params![value, now], |r| {
                let limits: Option<String> = r.get(NEXT)?;
                Ok((Account::read(r)?, limits, r.get(NEXT + 1)?, r.get(NEXT + 2)?, r.get(NEXT + 3)?, r.get(NEXT + 4)?))
            });
            let Some((account, limits, session, confirmed_until, home, only_from)) = row.optional()? else { return Ok(None) };
            let limits = crate::limits::now(c, account.id, account.role, limits.as_deref())?;
            if limits.ended() {
                return Ok(None);
            }
            let rules = crate::TwoFactorRules::read(c)?;
            Ok::<_, Error>(Some((Viewer { account, session, limits, confirmed_until, rules, only_from, refusals }, home)))
        });
        read.await
    }

    /// Whether a sign-in (session) is still good: it hasn't been signed out, switched away from or run out. What was
    /// started under it, such as a playback, ends with it, and when the server's rules begin to ask for two-factor
    /// sign-in they don't have.
    pub async fn session_alive(&self, session: i64) -> Result<bool, Error> {
        Ok(self.viewer_of(session).await?.is_some())
    }

    /// The sign-in just made with this token, when its account should hear of it on its other devices: it has some, and
    /// none of them is this device at this address. Gives the account, the sign-in and the device's name.
    pub async fn newcomer(&self, token: &str) -> Result<Option<(i64, i64, String)>, Error> {
        let (hash, now) = (hash(token), now());
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT s.account_id, s.id, s.device FROM sessions s JOIN accounts a ON a.id = s.account_id
                       WHERE s.token_hash = ?1 AND a.role <> 'guest'
                         AND EXISTS (SELECT 1 FROM sessions o
                                     WHERE o.account_id = s.account_id AND o.id <> s.id AND o.expires_at > ?2)
                         AND NOT EXISTS (SELECT 1 FROM sessions o
                                         WHERE o.account_id = s.account_id AND o.id <> s.id AND o.expires_at > ?2
                                           AND o.device = s.device AND o.address = s.address AND s.address <> '')";
            let row = c.query_row(sql, params![hash, now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
            Ok::<_, Error>(row.optional()?)
        });
        read.await
    }

    /// Notes that a sign-in was just used, from where and how, and whether for video or sound. Written to the
    /// database at most once a minute unless the address, place or way of connecting changed, and the sign-in's
    /// lifetime starts over, unless its token crossed the internet without encryption: then it ends within a day.
    pub async fn touch(&self, session: i64, origin: &Origin, streaming: bool) -> Result<(), Error> {
        let now = now();
        let (address, place, via) = (origin.address.to_string(), origin.place(), origin.via());
        let plain = origin.plain_away();
        let (write, mark) = {
            let mut active = self.inner.activity.lock();
            if active.len() > 4096 {
                active.retain(|_, s| now - s.seen_at < 60 * 60);
            }
            let seen = active.entry(session).or_default();
            let write = now - seen.written_at >= WRITE_EVERY
                || seen.address != address
                || seen.place != place
                || seen.via != via;
            let mark = plain && !seen.plain;
            seen.seen_at = now;
            if streaming {
                seen.streamed_at = now;
            }
            if write {
                seen.written_at = now;
                seen.address = address.clone();
                seen.place = place;
                seen.via = via;
            }
            seen.plain |= mark;
            (write, mark)
        };
        if !write && !mark {
            return Ok(());
        }
        let done = self.inner.db.write(move |tx| {
            if mark {
                let sql = "UPDATE sessions SET plain_away = 1, expires_at = min(expires_at, ?1) WHERE id = ?2";
                tx.execute(sql, params![now + PLAIN_AWAY_LIFETIME, session])?;
            }
            if write {
                let sql = "UPDATE sessions SET last_seen_at = ?1, address = ?2, place = ?3, via = ?4,
                           expires_at = CASE WHEN plain_away = 1 THEN expires_at ELSE ?5 END WHERE id = ?6";
                tx.execute(sql, params![now, address, place, via, now + LIFETIME, session])?;
            }
            Ok::<(), Error>(())
        });
        done.await?;
        if mark {
            tracing::warn!(session, "a sign-in crossed the internet without encryption, so it ends within a day");
        }
        Ok(())
    }

    /// The devices this account is signed in on, the most recently used first. An administrator sees everyone's.
    pub async fn sessions(&self, viewer: &Viewer) -> Result<Vec<Session>, Error> {
        // 0 is no account's number: it means all of them.
        let account = if viewer.is_admin() { 0 } else { viewer.account.id };
        let now = now();
        let read = self.inner.db.read(move |c| {
            let mut query = c.prepare_cached(
                "SELECT s.id, s.account_id, a.name, s.device, s.created_at, s.last_seen_at, s.expires_at, s.address,
                        s.place, s.via, s.plain_away
                 FROM sessions s JOIN accounts a ON a.id = s.account_id
                 WHERE (?1 = 0 OR s.account_id = ?1) AND s.expires_at > ?2
                 ORDER BY s.last_seen_at DESC, s.id DESC LIMIT 500",
            )?;
            let rows = query.query_map(params![account, now], |r| {
                Ok(Session {
                    id: r.get(0)?,
                    account: r.get(1)?,
                    account_name: r.get(2)?,
                    device: r.get(3)?,
                    created_at: r.get(4)?,
                    last_seen_at: r.get(5)?,
                    expires_at: r.get(6)?,
                    address: r.get(7)?,
                    place: r.get(8)?,
                    via: r.get(9)?,
                    streaming: false,
                    plain_away: r.get(10)?,
                })
            })?;
            Ok::<_, Error>(rows.collect::<Result<Vec<_>, _>>()?)
        });
        let mut sessions = read.await?;
        // What was used since it was last written is newer.
        let active = self.inner.activity.lock();
        for s in &mut sessions {
            if let Some(seen) = active.get(&s.id) {
                s.last_seen_at = s.last_seen_at.max(seen.seen_at);
                s.streaming = seen.streamed_at > 0 && now - seen.streamed_at < STREAM_HOLD;
                if !seen.address.is_empty() {
                    s.address = seen.address.clone();
                    s.place = seen.place.into();
                    s.via = seen.via.into();
                }
            }
        }
        Ok(sessions)
    }

    /// Signs out one of this account's devices; an administrator may sign out anyone's. Another account's answers "not
    /// found". A child's account that's kept on its device can't sign out: a parent switches it to another account
    /// with the PIN.
    pub async fn sign_out(&self, viewer: &Viewer, session: i64) -> Result<(), Error> {
        if self.kept(viewer).await? {
            return Err(Error::PinNeeded);
        }
        let (account, admin) = (viewer.account.id, viewer.is_admin());
        let write = self.inner.db.write(move |tx| {
            let ended = end_sessions(tx, "id = ?1 AND (account_id = ?2 OR ?3)", params![session, account, admin])?;
            if ended.is_empty() { Err(Error::NotFound) } else { Ok(ended) }
        });
        self.sessions_ended(&write.await?);
        Ok(())
    }

    /// Signs this device out of a child's account that's kept on it, with the parents' PIN. Wrong tries are counted, and
    /// leave the device as it was.
    pub async fn leave_kept(&self, viewer: &Viewer, pin: String, address: IpAddr) -> Result<(), Error> {
        if !self.kept(viewer).await? {
            return Err(Error::Conflict("This profile isn't kept on this device. Sign out as usual."));
        }
        self.check_parents_pin(viewer, pin, address).await?;
        let (account, session) = (viewer.account.id, viewer.session);
        let write = self.inner.db.write(move |tx| end_sessions(tx, "id = ?1 AND account_id = ?2", [session, account]));
        self.sessions_ended(&write.await?);
        tracing::info!(target: "auth", audit = true, account, %address, "a kept profile was signed out with the parents' PIN");
        Ok(())
    }

    /// Signs the account out everywhere except on the device asking, and says how many it ended. A child's account
    /// that's kept on its device can't.
    pub async fn sign_out_others(&self, viewer: &Viewer) -> Result<usize, Error> {
        if self.kept(viewer).await? {
            return Err(Error::PinNeeded);
        }
        let (account, session) = (viewer.account.id, viewer.session);
        let write = self.inner.db.write(move |tx| end_sessions(tx, "account_id = ?1 AND id <> ?2", [account, session]));
        let ids = write.await?;
        self.sessions_ended(&ids);
        Ok(ids.len())
    }

    /// What an administrator should look at: weak passwords, administrators with no second factor, and sign-ins whose
    /// token crossed the internet without encryption.
    pub async fn security(&self, viewer: &Viewer) -> Result<Security, Error> {
        if !viewer.is_admin() {
            return Err(Error::NotAllowed("Only an administrator can see this."));
        }
        let now = now();
        let (lockouts, refused) = self.inner.guessing.standing();
        let read = self.inner.db.read(move |c| {
            let mut query = c.prepare(
                "SELECT id, name, role, password_weak FROM accounts
                 WHERE (role IN ('admin', 'adult') AND (password_weak IS NULL OR password_weak = 1))
                    OR (role IN ('kids', 'guest') AND password_hash <> '' AND password_weak = 1)
                 ORDER BY role <> 'admin', name_key",
            )?;
            let weak = query
                .query_map([], |r| {
                    let role: String = r.get(2)?;
                    let weak: Option<bool> = r.get(3)?;
                    Ok(WeakAccount { id: r.get(0)?, name: r.get(1)?, admin: role == "admin", unknown: weak.is_none() })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let sql = "SELECT count(*) FROM accounts WHERE role = 'admin' AND totp_on = 0";
            let admins_without_two_factor = c.query_row(sql, [], |r| r.get::<_, u32>(0))?;
            let sql = "SELECT count(*) FROM sessions WHERE plain_away = 1 AND expires_at > ?1";
            let plain_sessions = c.query_row(sql, [now], |r| r.get::<_, u32>(0))?;
            let lockouts = crate::security::known_names(c, lockouts)?;
            Ok::<_, Error>(Security { weak, admins_without_two_factor, plain_sessions, lockouts, refused })
        });
        read.await
    }

    /// How many sign-ins have crossed the internet without encryption and haven't ended.
    pub async fn plain_sessions(&self) -> Result<u32, Error> {
        let now = now();
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT count(*) FROM sessions WHERE plain_away = 1 AND expires_at > ?1";
            Ok::<_, Error>(c.query_row(sql, [now], |r| r.get::<_, u32>(0))?)
        });
        read.await
    }

    /// Signs out every sign-in whose token crossed the internet without encryption, and says how many it ended.
    pub async fn end_plain_away(&self, viewer: &Viewer) -> Result<usize, Error> {
        if !viewer.is_admin() {
            return Err(Error::NotAllowed("Only an administrator can do this."));
        }
        let write = self.inner.db.write(move |tx| end_sessions(tx, "plain_away = 1", []));
        let ids = write.await?;
        self.sessions_ended(&ids);
        tracing::info!(
            count = ids.len(),
            by = viewer.account.id,
            "sign-ins that crossed the internet unencrypted were ended"
        );
        Ok(ids.len())
    }

    /// Whether a sign-in may be used by this device (`None`: none is named). The first web page that uses one keeps it for
    /// itself, so that a token taken from the page is worth nothing anywhere else.
    pub async fn may_use_from(&self, viewer: &Viewer, device: Option<&str>, web: bool) -> Result<bool, Error> {
        if !viewer.only_from.is_empty() {
            return Ok(device == Some(viewer.only_from.as_str()));
        }
        let Some(device) = device.filter(|_| web).map(str::to_owned) else { return Ok(true) };
        let session = viewer.session;
        let write = self.inner.db.write(move |tx| {
            tx.execute(
                "UPDATE sessions SET only_from = ?1 WHERE id = ?2 AND only_from = ''",
                params![device, session],
            )?;
            let sql = "SELECT EXISTS (SELECT 1 FROM sessions WHERE id = ?2 AND only_from = ?1)";
            Ok::<_, Error>(tx.query_row(sql, params![device, session], |r| r.get(0))?)
        });
        write.await
    }

    /// Notes that a sign-in was used over a private connection from this device, so that taking the device off the
    /// list signs it out. A sign-in remembers up to four.
    pub async fn mark_p2p_device(&self, session: i64, device: &str) -> Result<(), Error> {
        if device.is_empty() || device.contains(',') {
            return Ok(());
        }
        if self.inner.activity.lock().get(&session).is_some_and(|s| s.p2p == device) {
            return Ok(());
        }
        let device_name = device.to_owned();
        let write = self.inner.db.write(move |tx| {
            let have: Option<String> =
                tx.query_row("SELECT p2p_devices FROM sessions WHERE id = ?1", [session], |r| r.get(0)).optional()?;
            let Some(have) = have else { return Ok::<_, Error>(()) };
            let mut list: Vec<&str> = have.split(',').filter(|d| !d.is_empty()).collect();
            if !list.contains(&device_name.as_str()) {
                list.push(&device_name);
                let skip = list.len().saturating_sub(MAX_P2P_DEVICES);
                let kept = list[skip..].join(",");
                tx.execute("UPDATE sessions SET p2p_devices = ?1 WHERE id = ?2", params![kept, session])?;
            }
            Ok(())
        });
        write.await?;
        self.inner.activity.lock().entry(session).or_default().p2p = device.to_owned();
        Ok(())
    }

    /// Signs out every sign-in that was used from a private-connection device, and says how many it ended.
    pub async fn end_p2p_device(&self, device: &str) -> Result<usize, Error> {
        if device.is_empty() || device.contains(',') {
            return Ok(0);
        }
        let device = device.to_owned();
        let write = self.inner.db.write(move |tx| {
            const MATCH: &str = "instr(',' || p2p_devices || ',', ',' || ?1 || ',') > 0";
            end_sessions(tx, MATCH, [&device])
        });
        let ids = write.await?;
        self.sessions_ended(&ids);
        Ok(ids.len())
    }

    /// Changes the account's own password, and signs out its other devices. Wrong tries count as in
    /// [`Core::check_password`].
    pub async fn change_password(
        &self,
        viewer: &Viewer,
        current: String,
        new: String,
        address: IpAddr,
    ) -> Result<(), Error> {
        let (account, session) = (viewer.account.id, viewer.session);
        self.inner.confirming.begin_account(account)?;
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT password_hash FROM accounts WHERE id = ?1";
            Ok::<Option<String>, Error>(c.query_row(sql, [account], |r| r.get(0)).optional()?)
        });
        let stored = read.await?;
        if !self.inner.passwords.check(Turn::SignedIn, current, stored.clone()).await? {
            tracing::warn!(account, %address, "a new password was refused");
            return Err(Error::WrongPassword);
        }
        self.inner.confirming.right_account(account);
        accounts::check_password(viewer.account.role, &new, "/new")?;
        let weak = accounts::is_weak_password(&viewer.account.name, &new);
        let hash = self.inner.passwords.hash(Turn::SignedIn, new).await?;
        let write = self.inner.db.write(move |tx| {
            let sql = "UPDATE accounts SET password_hash = ?1, password_weak = ?4 WHERE id = ?2 AND password_hash = ?3";
            if tx.execute(sql, params![hash, account, stored, weak])? == 0 {
                return Err(Error::WrongPassword);
            }
            end_sessions(tx, "account_id = ?1 AND id <> ?2", [account, session])
        });
        self.sessions_ended(&write.await?);
        tracing::info!(account, "a password was changed");
        self.account_changed(account);
        Ok(())
    }

    /// Gives an account this person looks after a new password, and signs it out everywhere. Changing another
    /// administrator's takes a confirmed session.
    pub async fn reset_password(&self, viewer: &Viewer, id: i64, new: String) -> Result<(), Error> {
        if id == viewer.account.id {
            return Err(Error::Conflict("Change your own password with the one you have now."));
        }
        let asking = viewer.clone();
        let find = self.inner.db.read(move |c| accounts::looked_after(c, &asking, id));
        // Taking over another administrator is what a stolen session would want.
        let target = find.await?;
        if target.role == Role::Admin {
            viewer.confirmed()?;
        }
        accounts::check_password(target.role, &new, "/password")?;
        let weak = accounts::is_weak_password(&target.name, &new);
        let hash = self.inner.passwords.hash(Turn::SignedIn, new).await?;
        let write = self.inner.db.write(move |tx| {
            let sql = "UPDATE accounts SET password_hash = ?1, password_weak = ?3 WHERE id = ?2";
            if tx.execute(sql, params![hash, id, weak])? == 0 {
                return Err(Error::NotFound);
            }
            end_sessions(tx, "account_id = ?1", [id])
        });
        self.sessions_ended(&write.await?);
        tracing::info!(account = id, by = viewer.account.id, "a password was reset");
        self.account_changed(id);
        Ok(())
    }

    /// Something about an account changed: its open streams look again at who they're for, and devices that were
    /// approved but haven't signed in yet have to ask again.
    pub(crate) fn account_changed(&self, account: i64) {
        self.inner.pairings.forget(account);
        self.tell(Change::Me(account));
        self.inner.hub.check_account(account);
        self.happened(Happened::AccountChanged(account));
    }

    /// A sign-in ended: what was kept for it goes, its open streams close, and everyone who listens hears it.
    pub(crate) fn session_ended(&self, session: i64) {
        self.inner.pairings.forget_session(session);
        self.inner.activity.forget(session);
        self.inner.hub.check_session(session);
        self.happened(Happened::SessionEnded(session));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origin(address: &str, here: bool, home: bool, secure: bool, proxied: bool) -> Origin {
        Origin { address: address.parse().unwrap_or(IpAddr::from([0, 0, 0, 0])), here, home, secure, proxied }
    }

    #[test]
    fn where_and_how_a_request_came_are_named() {
        assert_eq!(origin("127.0.0.1", true, true, false, false).place(), "machine");
        assert_eq!(origin("192.168.1.9", false, true, false, false).place(), "home");
        assert_eq!(origin("100.100.1.2", false, false, false, false).place(), "vpn");
        assert_eq!(origin("fd7a:115c:a1e0::1", false, false, false, false).place(), "vpn");
        assert_eq!(origin("100.200.1.2", false, false, false, false).place(), "internet", "outside 100.64.0.0/10");
        assert_eq!(origin("203.0.113.9", false, false, false, false).place(), "internet");
        assert_eq!(origin("203.0.113.9", false, false, true, false).via(), "https");
        assert_eq!(origin("203.0.113.9", false, false, false, true).via(), "proxy");
        assert_eq!(origin("203.0.113.9", false, false, false, false).via(), "http");
    }

    #[test]
    fn only_an_unprotected_request_from_away_is_plain() {
        assert!(origin("203.0.113.9", false, false, false, false).plain_away());
        assert!(!origin("203.0.113.9", false, false, true, false).plain_away(), "encrypted");
        assert!(!origin("203.0.113.9", false, false, false, true).plain_away(), "a proxy is taken to encrypt");
        assert!(!origin("192.168.1.9", false, true, false, false).plain_away(), "at home");
    }
}
