// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::net::IpAddr;

use sha2::{Digest, Sha256};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Account, Core, Error, Role, accounts::name_key, now, token};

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
}

/// Someone signed in. Everything that depends on who's asking takes one.
#[derive(Debug, Clone)]
pub struct Viewer {
    /// Their account.
    pub account: Account,
    /// The session they're using.
    pub session: i64,
}

impl Viewer {
    /// Whether they run the server.
    pub fn is_admin(&self) -> bool {
        self.account.role == Role::Admin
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
fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token).to_vec()
}

impl Core {
    /// Signs in with a name and password.
    pub async fn sign_in(
        &self,
        name: &str,
        password: String,
        device: String,
        address: IpAddr,
    ) -> Result<SignedIn, Error> {
        let key = name_key(name);
        self.inner.guessing.begin(address, Some(&key))?;
        let lookup = key.clone();
        let read = self.inner.db.read(move |c| {
            let sql = format!("SELECT {}, a.password_hash FROM accounts a WHERE a.name_key = ?1", Account::COLUMNS);
            let row = c.query_row(&sql, [lookup], |r| Ok((Account::read(r)?, r.get::<_, String>(4)?)));
            Ok::<_, Error>(row.optional()?)
        });
        let (account, stored) = read.await?.unzip();
        let right = self.inner.passwords.check(password, stored.clone()).await?;
        let (Some(account), Some(stored), true) = (account, stored, right) else {
            tracing::warn!(%address, "a sign-in was refused");
            return Err(Error::WrongPassword);
        };
        self.inner.guessing.right(address, Some(&key));
        let write = self.inner.db.write(move |tx| {
            // The password may have been changed, or the account deleted, while this one was being checked.
            let sql = "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = ?1 AND password_hash = ?2)";
            if !tx.query_row(sql, params![account.id, stored], |r| r.get::<_, bool>(0))? {
                return Err(Error::WrongPassword);
            }
            issue(tx, account, &device)
        });
        let signed_in = write.await?;
        tracing::info!(account = signed_in.account.id, %address, "signed in");
        Ok(signed_in)
    }

    /// Who a token belongs to, if it's still good.
    pub async fn viewer(&self, token: &str) -> Result<Option<Viewer>, Error> {
        let (hash, now) = (hash(token), now());
        let read = self.inner.db.read(move |c| {
            let sql = format!(
                "SELECT {}, s.id, s.last_seen_at FROM sessions s JOIN accounts a ON a.id = s.account_id
                 WHERE s.token_hash = ?1 AND s.expires_at > ?2",
                Account::COLUMNS
            );
            let mut query = c.prepare_cached(&sql)?;
            let row = query.query_row(params![hash, now], |r| {
                Ok((Viewer { account: Account::read(r)?, session: r.get(4)? }, r.get::<_, i64>(5)?))
            });
            Ok::<_, Error>(row.optional()?)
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

    /// Signs out one of this account's devices. Another account's answers "not found".
    pub async fn sign_out(&self, viewer: &Viewer, session: i64) -> Result<(), Error> {
        let account = viewer.account.id;
        let write = self.inner.db.write(move |tx| {
            match tx.execute("DELETE FROM sessions WHERE id = ?1 AND account_id = ?2", [session, account])? {
                0 => Err(Error::NotFound),
                _ => Ok(()),
            }
        });
        write.await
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
        Ok(())
    }
}
