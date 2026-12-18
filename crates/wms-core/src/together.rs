// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which accounts may control devices that are signed in as other accounts.

use std::collections::BTreeMap;

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Account, Core, Error, Viewer};

/// Where it is kept: `{"<account id>": <when that account was made>}`. The second number is there because an account's
/// id can be given out again after it is deleted, and the new holder must not inherit this.
const OTHERS: &str = "remoteControl.others";

fn read(c: &Connection) -> BTreeMap<String, i64> {
    let kept: Option<String> = c
        .prepare_cached("SELECT value FROM settings WHERE key = ?1")
        .and_then(|mut q| q.query_row([OTHERS], |r| r.get(0)).optional())
        .ok()
        .flatten();
    kept.and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

impl Core {
    /// Whether an administrator has said this account may control devices that are signed in as other accounts. Nobody
    /// has it without being given it, administrators included: what someone else's screen shows is theirs until the
    /// household decides otherwise.
    pub async fn controls_others(&self, account: &Account) -> Result<bool, Error> {
        let (id, made) = (account.id.to_string(), account.created_at);
        self.inner.db.read(move |c| Ok::<_, Error>(read(c).get(&id) == Some(&made))).await
    }

    /// Every account, with whether it may control other accounts' devices. For an administrator.
    pub async fn who_controls_others(&self, viewer: &Viewer) -> Result<Vec<(Account, bool)>, Error> {
        let accounts = self.accounts(viewer).await?;
        let kept = self.inner.db.read(|c| Ok::<_, Error>(read(c))).await?;
        Ok(accounts
            .into_iter()
            .map(|a| {
                let on = kept.get(&a.id.to_string()) == Some(&a.created_at);
                (a, on)
            })
            .collect())
    }

    /// Allows or stops an account controlling other accounts' devices. What is kept is rewritten from the accounts
    /// that exist, so one that was deleted doesn't stay listed. The administrator's own account is no different.
    pub async fn set_controls_others(&self, viewer: &Viewer, account: i64, on: bool) -> Result<Account, Error> {
        if !viewer.is_admin() {
            return Err(Error::NotAllowed("Only an administrator can say who may control other accounts' devices."));
        }
        let made = self
            .inner
            .db
            .write(move |tx| {
                let sql = format!("SELECT {} FROM accounts a WHERE a.id = ?1", Account::COLUMNS);
                let target = tx.query_row(&sql, [account], Account::read).optional()?.ok_or(Error::NotFound)?;
                let was = read(tx);
                let sql = format!("SELECT {} FROM accounts a", Account::COLUMNS);
                let all: Vec<Account> = tx.prepare(&sql)?.query_map([], Account::read)?.collect::<Result<_, _>>()?;
                let mut now: BTreeMap<String, i64> = all
                    .iter()
                    .filter(|a| was.get(&a.id.to_string()) == Some(&a.created_at))
                    .map(|a| (a.id.to_string(), a.created_at))
                    .collect();
                if on {
                    now.insert(target.id.to_string(), target.created_at);
                } else {
                    now.remove(&target.id.to_string());
                }
                let text = serde_json::to_string(&now).map_err(|e| Error::Kept(e.to_string()))?;
                let sql =
                    "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2";
                tx.execute(sql, params![OTHERS, text])?;
                Ok::<_, Error>(target)
            })
            .await?;
        Ok(made)
    }
}
