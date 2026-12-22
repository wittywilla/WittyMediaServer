// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Small things kept as settings rows: the owner's legal notice, that it was read, each account's own choices, and
//! the limits for viewers away from home.

use serde::{Deserialize, Serialize};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Core, Error, Role, Viewer, events::Change, now};

const OWNER_NOTICE: &str = "legal-owner-notice";
const OWNER_CONTACT: &str = "legal-owner-contact";
const LEGAL_ACK: &str = "legal-ack";
/// The setting wms-remote keeps the owner's remote access choices in.
const REMOTE_ACCESS: &str = "remoteAccess";

/// Prefix of an account's choice not to see "what's new" (`1` or `0`); the account's id follows. The updater reads it.
pub const WHATS_NEW_HIDDEN: &str = "whatsNewHidden.";
/// Prefix of an account's streaming choices; the account's id follows.
pub const STREAMING: &str = "streaming.";

/// Prefix of what an account chose about how the app looks, on every device; the account's id follows.
pub const INTERFACE: &str = "interface.";

/// Every prefix an account has rows under, so they go when the account does.
const ACCOUNT_ROWS: [&str; 3] = [WHATS_NEW_HIDDEN, STREAMING, INTERFACE];

/// That the legal notice was read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Acknowledged {
    /// The version of the wording that was read; 0 when never.
    pub version: u32,
    /// When, in seconds since 1970.
    pub at: i64,
    /// Which account read it.
    pub by: i64,
}

/// The owner's limits on streams to viewers away from home. 0 is no limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct AwayLimits {
    /// The most lines of picture.
    pub max_height: u32,
    /// The most kbit/s.
    pub max_kbps: u32,
}

fn get(c: &Connection, key: &str) -> Result<Option<String>, Error> {
    let mut query = c.prepare_cached("SELECT value FROM settings WHERE key = ?1")?;
    Ok(query.query_row([key], |r| r.get(0)).optional()?)
}

fn set(c: &Connection, key: &str, value: &str) -> Result<(), Error> {
    let sql = "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
    c.execute(sql, params![key, value])?;
    Ok(())
}

/// Removes what was kept for an account.
pub(crate) fn forget(c: &Connection, account: i64) -> Result<(), Error> {
    for prefix in ACCOUNT_ROWS {
        c.execute("DELETE FROM settings WHERE key = ?1", [format!("{prefix}{account}")])?;
    }
    Ok(())
}

/// A rate such as `4M`, `2.5M` or `800k` in kbit/s. Anything else is no limit.
fn kbps(rate: &str) -> u32 {
    let rate = rate.trim();
    let (number, scale) = match rate.char_indices().next_back() {
        Some((i, 'M' | 'm')) => (&rate[..i], 1000.0),
        Some((i, 'k' | 'K')) => (&rate[..i], 1.0),
        _ => (rate, 0.001),
    };
    // What isn't a number, or is below nothing, comes out as 0: no limit.
    number.parse::<f64>().map_or(0, |n| (n * scale) as u32)
}

/// The owner's remote access choices, whole. What can't be read counts as none.
fn remote_access(c: &Connection) -> Result<serde_json::Map<String, serde_json::Value>, Error> {
    Ok(get(c, REMOTE_ACCESS)?.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
}

/// The limits for viewers away from home. They are part of the owner's remote access choices, and kept only there.
pub(crate) fn away_limits(c: &Connection) -> Result<AwayLimits, Error> {
    let kept = remote_access(c)?;
    let height = kept.get("maxHeight").and_then(|h| h.as_u64()).and_then(|h| u32::try_from(h).ok());
    let rate = kept.get("maxBitrate").and_then(|r| r.as_str()).unwrap_or_default();
    Ok(AwayLimits { max_height: height.unwrap_or(0), max_kbps: kbps(rate) })
}

/// Saves those limits, and leaves the other remote access choices as they are.
pub(crate) fn set_away_limits(c: &Connection, limits: AwayLimits) -> Result<(), Error> {
    let mut kept = remote_access(c)?;
    let rate = if limits.max_kbps > 0 { format!("{}k", limits.max_kbps) } else { String::new() };
    kept.insert("maxHeight".into(), limits.max_height.into());
    kept.insert("maxBitrate".into(), rate.into());
    set(c, REMOTE_ACCESS, &serde_json::Value::Object(kept).to_string())
}

impl Core {
    /// The owner's own notice and contact details, empty when none.
    pub async fn owner_notice(&self) -> Result<(String, String), Error> {
        let read = self.inner.db.read(|c| {
            let notice = get(c, OWNER_NOTICE)?.unwrap_or_default();
            Ok::<_, Error>((notice, get(c, OWNER_CONTACT)?.unwrap_or_default()))
        });
        read.await
    }

    /// Saves the owner's notice and contact details, which the caller has checked.
    pub async fn set_owner_notice(&self, notice: String, contact: String) -> Result<(), Error> {
        let write = self.inner.db.write(move |tx| {
            set(tx, OWNER_NOTICE, &notice)?;
            set(tx, OWNER_CONTACT, &contact)
        });
        write.await?;
        self.tell(Change::Server);
        Ok(())
    }

    /// What was last acknowledged.
    pub async fn legal_acknowledged(&self) -> Result<Acknowledged, Error> {
        let kept = self.inner.db.read(|c| get(c, LEGAL_ACK)).await?;
        // One that can't be read asks again.
        Ok(kept.and_then(|v| serde_json::from_str(&v).ok()).unwrap_or_default())
    }

    /// Records that `viewer` read this version of the legal notice.
    pub async fn acknowledge_legal(&self, viewer: &Viewer, version: u32) -> Result<Acknowledged, Error> {
        let account = viewer.account.id;
        let ack = Acknowledged { version, at: now(), by: account };
        let json = serde_json::to_string(&ack).map_err(|e| Error::Kept(e.to_string()))?;
        self.inner.db.write(move |tx| set(tx, LEGAL_ACK, &json)).await?;
        tracing::info!(target: "auth", audit = true, version, account, "the legal notice was acknowledged");
        self.tell(Change::Server);
        Ok(ack)
    }

    /// One of the account's own choices: `prefix` is [`WHATS_NEW_HIDDEN`], [`STREAMING`] or [`INTERFACE`].
    pub async fn my_choice(&self, viewer: &Viewer, prefix: &'static str) -> Result<Option<String>, Error> {
        let key = format!("{prefix}{}", viewer.account.id);
        self.inner.db.read(move |c| get(c, &key)).await
    }

    /// Saves one of the account's own choices.
    pub async fn set_my_choice(&self, viewer: &Viewer, prefix: &'static str, value: String) -> Result<(), Error> {
        let account = viewer.account.id;
        self.inner.db.write(move |tx| set(tx, &format!("{prefix}{account}"), &value)).await?;
        self.tell(Change::Me(account));
        Ok(())
    }

    /// Changes one of the account's own choices from what is kept, so two devices never undo each other's change.
    pub async fn change_my_choice(
        &self,
        viewer: &Viewer,
        prefix: &'static str,
        change: impl FnOnce(Option<String>) -> Result<String, Error> + Send + 'static,
    ) -> Result<String, Error> {
        // A guest's account is whoever is visiting, so it keeps nothing.
        if viewer.account.role == Role::Guest {
            return Err(Error::NotAllowed("A guest can't keep choices."));
        }
        let account = viewer.account.id;
        let write = self.inner.db.write(move |tx| {
            let key = format!("{prefix}{account}");
            let value = change(get(tx, &key)?)?;
            set(tx, &key, &value)?;
            Ok::<_, Error>(value)
        });
        let value = write.await?;
        self.tell(Change::Me(account));
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_are_read_in_any_of_their_forms() {
        let rates = [("4M", 4000), ("2.5M", 2500), ("800k", 800), ("192000", 192), ("", 0), ("fast", 0), ("-1M", 0)];
        for (rate, want) in rates {
            assert_eq!(kbps(rate), want, "{rate}");
        }
    }
}
