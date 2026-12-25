// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Addresses that work for a little while, for one account: a muted clip a page plays by itself, where the player
//! cannot send a header. The query is `a=<account>&exp=<unix seconds>&sig=<base64url>`. The signature is an HMAC-SHA256
//! over `path`, the account and the end, each on its own line, with a key made once with the server's identity.

use std::time::Duration;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use wms_db::rusqlite::{OptionalExtension, params};

use crate::{Account, Core, Error, Viewer, now};

/// The setting holding the key. Its name ends in "key", so backups and logs leave it out.
pub(crate) const ADDRESS_KEY: &str = "address-key";

/// The longest an address works.
pub const MAX_ADDRESS_TTL: Duration = Duration::from_secs(60 * 60);

/// Reads the key as it is kept.
pub(crate) fn decode_key(kept: &str) -> Result<Vec<u8>, Error> {
    let key = URL_SAFE_NO_PAD.decode(kept).map_err(|_| Error::Kept("the key for addresses isn't readable".into()))?;
    if key.len() < 16 {
        return Err(Error::Kept("the key for addresses is too short".into()));
    }
    Ok(key)
}

fn mac(key: &[u8], path: &str, account: i64, exp: i64) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes a key of any length");
    mac.update(format!("{path}\n{account}\n{exp}").as_bytes());
    mac
}

fn refused() -> Error {
    Error::NotAllowed("This address isn't right, or it has run out. Ask again.")
}

impl Core {
    /// The query that lets `account` fetch `path` for `ttl`, which is held to an hour at most.
    pub fn sign_address(&self, path: &str, account: i64, ttl: Duration) -> String {
        self.sign_address_at(path, account, ttl, now())
    }

    pub(crate) fn sign_address_at(&self, path: &str, account: i64, ttl: Duration, at: i64) -> String {
        let exp = at.saturating_add(i64::try_from(ttl.min(MAX_ADDRESS_TTL).as_secs()).unwrap_or(i64::MAX));
        let sig = mac(&self.inner.address_key, path, account, exp).finalize().into_bytes();
        format!("a={account}&exp={exp}&sig={}", URL_SAFE_NO_PAD.encode(sig))
    }

    /// Whose address it is, when `query` was signed for `path` and has not run out.
    pub fn check_address(&self, path: &str, query: &str) -> Result<i64, Error> {
        self.check_address_at(path, query, now())
    }

    pub(crate) fn check_address_at(&self, path: &str, query: &str, at: i64) -> Result<i64, Error> {
        let (mut account, mut exp, mut sig) = (None, None, None);
        for pair in query.trim_start_matches('?').split('&') {
            let slot = match pair.split_once('=') {
                Some(("a", v)) => (&mut account, v),
                Some(("exp", v)) => (&mut exp, v),
                Some(("sig", v)) => (&mut sig, v),
                // Other parts of the query are not ours.
                _ => continue,
            };
            // The same part twice is never one that was signed.
            if slot.0.replace(slot.1).is_some() {
                return Err(refused());
            }
        }
        let account: i64 = account.and_then(|v| v.parse().ok()).ok_or_else(refused)?;
        let exp: i64 = exp.and_then(|v| v.parse().ok()).ok_or_else(refused)?;
        let sig = sig.and_then(|v| URL_SAFE_NO_PAD.decode(v).ok()).ok_or_else(refused)?;
        // `verify_slice` compares in constant time.
        mac(&self.inner.address_key, path, account, exp).verify_slice(&sig).map_err(|_| refused())?;
        if exp < at || exp > at.saturating_add(i64::try_from(MAX_ADDRESS_TTL.as_secs()).unwrap_or(i64::MAX)) {
            return Err(refused());
        }
        Ok(account)
    }
}

impl Core {
    /// Who an address is for, as things are now: their limits are looked at again, so a title that was hidden since
    /// the address was made stays hidden. The viewer has no session of its own.
    pub async fn address_viewer(&self, path: &str, query: &str) -> Result<Viewer, Error> {
        let id = self.check_address(path, query)?;
        self.viewer_for(id).await?.ok_or_else(refused)
    }

    /// An account as things are now, with no session of its own: for work done for it later, such as a copy that is
    /// being made, or for what it left behind, such as a share link. `None` when the account is gone or has ended. Never use it to
    /// answer a request as that account: nobody has signed in.
    pub async fn viewer_for(&self, id: i64) -> Result<Option<Viewer>, Error> {
        let found = self
            .inner
            .db
            .read(move |c| {
                let sql = format!("SELECT {}, a.limits FROM accounts a WHERE a.id = ?1", Account::COLUMNS);
                let row = c
                    .query_row(&sql, params![id], |r| {
                        let limits: Option<String> = r.get(Account::WIDTH)?;
                        Ok((Account::read(r)?, limits))
                    })
                    .optional()?;
                let row = match row {
                    Some((account, kept)) => {
                        let limits = crate::limits::now(c, account.id, account.role, kept.as_deref())?;
                        Some((account, limits))
                    }
                    None => None,
                };
                Ok::<_, Error>((row, crate::TwoFactorRules::read(c)?))
            })
            .await?;
        let (found, rules) = found;
        let Some((account, limits)) = found else { return Ok(None) };
        if limits.ended() {
            return Ok(None);
        }
        Ok(Some(Viewer {
            only_from: String::new(),
            account,
            session: 0,
            limits,
            confirmed_until: 0,
            rules,
            refusals: crate::activity::Refusals::new(self),
        }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    async fn core() -> (Core, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let db = wms_db::Db::open(dir.path()).unwrap();
        (Core::new(db).await.unwrap(), dir)
    }

    #[tokio::test]
    async fn an_address_works_for_its_path_and_account_until_it_runs_out() {
        let (core, _dir) = core().await;
        let q = core.sign_address_at("/api/v2/items/7/motion", 3, Duration::from_secs(120), 1_000);
        assert!(q.starts_with("a=3&exp=1120&sig="));
        assert_eq!(core.check_address_at("/api/v2/items/7/motion", &q, 1_100).unwrap(), 3);
        // A leading question mark and other parts of the query are fine.
        assert_eq!(core.check_address_at("/api/v2/items/7/motion", &format!("?w=1&{q}"), 1_100).unwrap(), 3);
        // It has run out.
        assert!(core.check_address_at("/api/v2/items/7/motion", &q, 1_121).is_err());
        // Another path, another account, another end or a changed signature does not work.
        assert!(core.check_address_at("/api/v2/items/8/motion", &q, 1_100).is_err());
        assert!(core.check_address_at("/api/v2/items/7/motion", &q.replace("a=3", "a=4"), 1_100).is_err());
        assert!(core.check_address_at("/api/v2/items/7/motion", &q.replace("exp=1120", "exp=1121"), 1_100).is_err());
        let broken = format!("{}A", q);
        assert!(core.check_address_at("/api/v2/items/7/motion", &broken, 1_100).is_err());
        // Parts missing, repeated or not numbers are refused.
        for bad in ["", "a=3", "a=x&exp=1&sig=", &format!("{q}&a=3")] {
            assert!(core.check_address_at("/api/v2/items/7/motion", bad, 1_100).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn an_address_never_lasts_longer_than_an_hour() {
        let (core, _dir) = core().await;
        let q = core.sign_address_at("/p", 1, Duration::from_secs(10 * 24 * 3600), 5_000);
        assert!(q.contains("exp=8600"), "{q}");
        assert!(core.check_address_at("/p", &q, 8_599).is_ok());
        assert!(core.check_address_at("/p", &q, 8_601).is_err());
        // One signed far in the future by someone who had the key is still refused.
        let far = core.sign_address_at("/p", 1, Duration::from_secs(3600), 5_000).replace("exp=8600", "exp=99999");
        assert!(core.check_address_at("/p", &far, 5_000).is_err());
    }

    #[tokio::test]
    async fn the_key_is_made_once_with_the_identity_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let first = Core::new(wms_db::Db::open(dir.path()).unwrap()).await.unwrap();
        let q = first.sign_address_at("/p", 9, Duration::from_secs(60), 100);
        // A restart on the same data checks what was signed before.
        drop(first);
        let again = Core::new(wms_db::Db::open(dir.path()).unwrap()).await.unwrap();
        assert_eq!(again.check_address_at("/p", &q, 110).unwrap(), 9);
        // Another server's key does not.
        let (other, _keep) = core().await;
        assert!(other.check_address_at("/p", &q, 110).is_err());
        // It is a secret setting, so backups and logs leave it out.
        assert!(ADDRESS_KEY.ends_with("key"));
    }
}
