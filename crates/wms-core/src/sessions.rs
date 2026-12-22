// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::net::IpAddr;

use sha2::{Digest, Sha256};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{
    Account, Core, Error, Limits, Role, Settings, accounts, accounts::name_key, events::Change, now, settings, token,
    two_factor,
};

/// How long a session lasts without being used.
const LIFETIME: i64 = 90 * 24 * 60 * 60;

/// How old "last seen" may get before it's written again. Writing it on every request would keep a disk awake.
const SEEN_EVERY: i64 = 5 * 60;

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
}

impl Viewer {
    /// Whether they run the server.
    pub fn is_admin(&self) -> bool {
        self.account.role == Role::Admin
    }

    /// Whether their limits let them do something; refused with words to show when not.
    pub fn may(&self, feature: crate::Feature) -> Result<(), Error> {
        if self.limits.can(feature) { Ok(()) } else { Err(Error::FeatureOff(feature)) }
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
    /// What it called itself.
    pub device: String,
    /// When it signed in.
    pub created_at: i64,
    /// When it was last used, to within a few minutes.
    pub last_seen_at: i64,
}

/// Makes a session for `account`.
pub(crate) fn issue(c: &Connection, account: Account, device: &str) -> Result<SignedIn, Error> {
    let (token, now) = (token(32)?, now());
    c.execute(
        "INSERT INTO sessions (account_id, token_hash, device, created_at, last_seen_at, expires_at)
         VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
        params![account.id, hash(&token), device, now, now + LIFETIME],
    )?;
    c.execute("DELETE FROM sessions WHERE expires_at <= ?1", [now])?;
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
            Some(password) => self.inner.passwords.check(password, stored.clone().filter(|s| !s.is_empty())).await?,
            None => {
                let tap = stored.as_deref() == Some("") && origin.home && settings.shows_profiles(true);
                if !tap {
                    // As long as checking a password, so a refusal doesn't say whether the account has one.
                    self.inner.passwords.check(String::new(), None).await?;
                }
                tap
            }
        };
        let (Some(account), Some(stored), true) = (account, stored, right) else {
            tracing::warn!(%address, "a sign-in was refused");
            return Err(Error::WrongPassword);
        };
        let write = self.inner.db.write(move |tx| {
            // The password may have been changed, or the account deleted, while this one was being checked.
            let sql = "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND password_hash = ?2)";
            if !tx.query_row(sql, params![account.id, stored], |r| r.get::<_, bool>(0))? {
                return Err(Error::WrongPassword);
            }
            if two_factor::is_on(tx, account.id)? {
                let code = code.ok_or(Error::CodeNeeded)?;
                if !two_factor::use_code(tx, account.id, &code)? {
                    return Err(Error::CodeWrong);
                }
            }
            issue(tx, account, &device)
        });
        let signed_in = write.await?;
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
            let accounts = c.prepare_cached(&sql)?.query_map([], Account::read)?.collect::<Result<_, _>>()?;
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
        let write = self.inner.db.write(move |tx| {
            tx.execute("DELETE FROM sessions WHERE id = ?1", [session])?;
            Ok::<(), Error>(())
        });
        write.await?;
        self.session_ended(session);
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
        if !self.inner.passwords.check(pin, stored).await? {
            tracing::warn!(account = viewer.account.id, %address, "a wrong parents' PIN");
            return Err(Error::WrongPin);
        }
        self.inner.guessing.right(address, Some(&key));
        Ok(())
    }

    /// Who a token belongs to, if it's still good.
    pub async fn viewer(&self, token: &str) -> Result<Option<Viewer>, Error> {
        self.find_viewer("s.token_hash = ?1", hash(token)).await
    }

    /// Who's using a session, as things are now, if it's still good.
    pub(crate) async fn viewer_of(&self, session: i64) -> Result<Option<Viewer>, Error> {
        self.find_viewer("s.id = ?1", session).await
    }

    async fn find_viewer(
        &self,
        which: &'static str,
        value: impl wms_db::rusqlite::ToSql + Send + 'static,
    ) -> Result<Option<Viewer>, Error> {
        let now = now();
        let read = self.inner.db.read(move |c| {
            let sql = format!(
                "SELECT {}, a.limits, s.id, s.last_seen_at, s.confirmed_until FROM sessions s JOIN accounts a ON a.id = s.account_id
                 WHERE {which} AND s.expires_at > ?2",
                Account::COLUMNS
            );
            const NEXT: usize = Account::WIDTH;
            let mut query = c.prepare_cached(&sql)?;
            let row = query.query_row(params![value, now], |r| {
                let limits: Option<String> = r.get(NEXT)?;
                Ok((Account::read(r)?, limits, r.get(NEXT + 1)?, r.get::<_, i64>(NEXT + 2)?, r.get(NEXT + 3)?))
            });
            let Some((account, limits, session, seen, confirmed_until)) = row.optional()? else { return Ok(None) };
            let limits = Limits::kept(account.role, limits.as_deref()).map_err(|e| Error::Kept(e.to_string()))?;
            Ok::<_, Error>(Some((Viewer { account, session, limits, confirmed_until }, seen)))
        });
        let Some((viewer, seen)) = read.await? else { return Ok(None) };
        if now - seen >= SEEN_EVERY {
            let session = viewer.session;
            let write = self.inner.db.write(move |tx| {
                let sql = "UPDATE sessions SET last_seen_at = ?1, expires_at = ?2 WHERE id = ?3";
                tx.execute(sql, params![now, now + LIFETIME, session])?;
                Ok::<(), Error>(())
            });
            write.await?;
        }
        Ok(Some(viewer))
    }

    /// Whether a sign-in (session) is still good: it hasn't been signed out, switched away from or run out. What was
    /// started under it, such as a playback, ends with it.
    pub async fn session_alive(&self, session: i64) -> Result<bool, Error> {
        let now = now();
        let read = self.inner.db.read(move |c| {
            let mut query = c.prepare_cached("SELECT 1 FROM sessions WHERE id = ?1 AND expires_at > ?2")?;
            Ok::<_, Error>(query.exists(params![session, now])?)
        });
        read.await
    }

    /// The devices this account is signed in on, the newest first.
    pub async fn sessions(&self, viewer: &Viewer) -> Result<Vec<Session>, Error> {
        let account = viewer.account.id;
        let read = self.inner.db.read(move |c| {
            let mut query = c.prepare_cached(
                "SELECT id, device, created_at, last_seen_at FROM sessions
                 WHERE account_id = ?1 AND expires_at > ?2 ORDER BY id DESC",
            )?;
            let rows = query.query_map([account, now()], |r| {
                Ok(Session { id: r.get(0)?, device: r.get(1)?, created_at: r.get(2)?, last_seen_at: r.get(3)? })
            })?;
            Ok::<_, Error>(rows.collect::<Result<_, _>>()?)
        });
        read.await
    }

    /// Signs out one of this account's devices. Another account's answers "not found". A child's account that's kept
    /// on its device can't sign out: a parent switches it to another account with the PIN.
    pub async fn sign_out(&self, viewer: &Viewer, session: i64) -> Result<(), Error> {
        if self.kept(viewer).await? {
            return Err(Error::PinNeeded);
        }
        let account = viewer.account.id;
        let write = self.inner.db.write(move |tx| {
            match tx.execute("DELETE FROM sessions WHERE id = ?1 AND account_id = ?2", [session, account])? {
                0 => Err(Error::NotFound),
                _ => Ok(()),
            }
        });
        write.await?;
        self.session_ended(session);
        Ok(())
    }

    /// Signs this account out on every device but this one. A child's account that's kept on its device can't, as for
    /// [`Core::sign_out`].
    pub async fn sign_out_others(&self, viewer: &Viewer) -> Result<(), Error> {
        if self.kept(viewer).await? {
            return Err(Error::PinNeeded);
        }
        let (account, session) = (viewer.account.id, viewer.session);
        let write = self.inner.db.write(move |tx| {
            let mut gone = tx.prepare("DELETE FROM sessions WHERE account_id = ?1 AND id <> ?2 RETURNING id")?;
            let ids = gone.query_map([account, session], |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
            Ok::<_, Error>(ids)
        });
        for ended in write.await? {
            self.session_ended(ended);
        }
        Ok(())
    }

    /// Changes the account's own password, and signs out its other devices.
    pub async fn change_password(
        &self,
        viewer: &Viewer,
        current: String,
        new: String,
        address: IpAddr,
    ) -> Result<(), Error> {
        let (account, session) = (viewer.account.id, viewer.session);
        let key = name_key(&viewer.account.name);
        self.inner.guessing.begin(address, Some(&key))?;
        let read = self.inner.db.read(move |c| {
            let sql = "SELECT password_hash FROM accounts WHERE id = ?1";
            Ok::<Option<String>, Error>(c.query_row(sql, [account], |r| r.get(0)).optional()?)
        });
        let stored = read.await?;
        if !self.inner.passwords.check(current, stored.clone()).await? {
            return Err(Error::WrongPassword);
        }
        self.inner.guessing.right(address, Some(&key));
        let hash = self.inner.passwords.hash(new).await?;
        let write = self.inner.db.write(move |tx| {
            let sql = "UPDATE accounts SET password_hash = ?1 WHERE id = ?2 AND password_hash = ?3";
            if tx.execute(sql, params![hash, account, stored])? == 0 {
                return Err(Error::WrongPassword);
            }
            tx.execute("DELETE FROM sessions WHERE account_id = ?1 AND id <> ?2", [account, session])?;
            Ok(())
        });
        write.await?;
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
        if find.await?.role == Role::Admin {
            viewer.confirmed()?;
        }
        let hash = self.inner.passwords.hash(new).await?;
        let write = self.inner.db.write(move |tx| {
            if tx.execute("UPDATE accounts SET password_hash = ?1 WHERE id = ?2", params![hash, id])? == 0 {
                return Err(Error::NotFound);
            }
            tx.execute("DELETE FROM sessions WHERE account_id = ?1", [id])?;
            Ok(())
        });
        write.await?;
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
    }

    fn session_ended(&self, session: i64) {
        self.inner.pairings.forget_session(session);
        self.inner.hub.check_session(session);
    }
}
