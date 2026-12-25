// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Relays for everybody, which anyone may run: chosen from a list signed by whoever keeps it. This program comes with
//! no list and no key to check one with, so there are none to choose from until its makers add both.

use wittyrelay_file::list::{BadList, Entry, List};
use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Error, Service, settings::own_relay};

/// The public halves of the keys a list may be signed with, base64. More than one while a key is replaced.
const KEYS: &[&str] = &[];

/// Where a newer list is looked for, once a day while public relays are used. Empty: nowhere.
pub const LIST_AT: &str = "";

/// A key for trying this out, set on the machine.
const TEST_KEY: &str = "WITTY_PUBLIC_RELAYS_KEY";

/// A relay on the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// Its ID.
    pub id: String,
    /// What the list says of it.
    pub entry: Entry,
}

fn keys() -> Vec<[u8; 32]> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let test = std::env::var(TEST_KEY).ok();
    let all = KEYS.iter().copied().chain(test.as_deref());
    all.filter_map(|k| STANDARD.decode(k.trim()).ok()?.try_into().ok()).collect()
}

fn kept(c: &Connection) -> Result<Option<(String, i64)>, Error> {
    let sql = "SELECT signed, made_at FROM p2p_public_relays WHERE id = 1";
    Ok(c.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)
}

/// The relays that may be chosen now. None when there is no list, or it is too old to go by.
pub(crate) fn listed(c: &Connection) -> Result<Vec<Listed>, Error> {
    let Some((signed, _)) = kept(c)? else { return Ok(Vec::new()) };
    let list = List::read(&signed, &keys(), crate::now(), 0).unwrap_or_default();
    let read = |entry: Entry| own_relay(&entry.code).ok().map(|r| Listed { id: r.id, entry });
    Ok(list.relays.into_iter().filter_map(read).collect())
}

impl Service {
    /// The relays for everybody there are to choose from.
    pub async fn public_relays(&self) -> Result<Vec<Listed>, Error> {
        self.db().read(listed).await
    }

    /// Takes a signed list, unless it is older than the one there is.
    pub async fn take_public_list(&self, signed: String) -> Result<(), Error> {
        let had = self.db().read(kept).await?.map_or(0, |(_, made)| made);
        let list = match List::read(&signed, &keys(), crate::now(), had) {
            Ok(list) => list,
            Err(BadList::Old) if had > 0 => return Ok(()),
            Err(e) => return Err(Error::invalid("", e.to_string())),
        };
        if list.made == had {
            return Ok(());
        }
        self.db()
            .write(move |tx| {
                let sql = "INSERT INTO p2p_public_relays (id, signed, made_at) VALUES (1, ?1, ?2) \
                           ON CONFLICT (id) DO UPDATE SET signed = excluded.signed, made_at = excluded.made_at";
                tx.execute(sql, params![signed, list.made])?;
                Ok::<_, Error>(())
            })
            .await?;
        self.refresh().await;
        Ok(())
    }
}
