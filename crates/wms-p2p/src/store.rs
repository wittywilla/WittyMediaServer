// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The area's SQL: the server's key, the devices, the invites and the codes. Nothing here decides anything.

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::Error;

/// How many devices one account may have on the list.
pub const DEVICES_EACH: usize = 32;
/// How many devices the whole server may have on the list.
pub const DEVICES_ALL: usize = 512;

/// A device that may connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// The ID of its key.
    pub id: String,
    /// The account it belongs to.
    pub account_id: i64,
    /// What it is called.
    pub name: String,
    /// `desktop`, `android`, `apple` and so on.
    pub platform: String,
    /// `signed-in` or `invite`.
    pub how: String,
    /// When it was put on the list.
    pub created_at: i64,
    /// When it last connected, or 0.
    pub last_seen: i64,
    /// How it connected then.
    pub last_path: String,
}

const COLUMNS: &str = "id, account_id, name, platform, how, created_at, last_seen, last_path";

fn device(r: &wms_db::rusqlite::Row<'_>) -> wms_db::rusqlite::Result<Device> {
    Ok(Device {
        id: r.get(0)?,
        account_id: r.get(1)?,
        name: r.get(2)?,
        platform: r.get(3)?,
        how: r.get(4)?,
        created_at: r.get(5)?,
        last_seen: r.get(6)?,
        last_path: r.get(7)?,
    })
}

pub fn devices(c: &Connection) -> Result<Vec<Device>, Error> {
    let mut statement = c.prepare(&format!("SELECT {COLUMNS} FROM p2p_devices"))?;
    Ok(statement.query_map([], device)?.collect::<Result<_, _>>()?)
}

/// What a name that came from elsewhere is made fit to show: valid text, no control characters, none of the invisible
/// ones that turn text around (so "Home" can't be made to read as something else beside it), at most `max` bytes cut
/// between characters.
pub fn clean_name(text: &str, max: usize) -> String {
    let cleaned: String = text
        .chars()
        .filter_map(|c| match c {
            c if c.is_control() => Some(' '),
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' => {
                None
            }
            c => Some(c),
        })
        .collect();
    let mut name = cleaned.trim().to_owned();
    if name.len() > max {
        let mut end = max;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
        name = name.trim().to_owned();
    }
    name
}

/// Why a device can't be put on the list.
#[derive(Debug, PartialEq, Eq)]
pub enum Refusal {
    /// Another account has it.
    Theirs,
    /// The list is full.
    Full,
}

impl Refusal {
    pub fn error(self) -> Error {
        Error::Conflict(
            match self {
                Refusal::Theirs => "That device is already on the list for another account.",
                Refusal::Full => "Too many devices are on the list already; remove one you no longer use first.",
            }
            .into(),
        )
    }
}

/// Whether [`add_device`] would take this device for this account, changing nothing: asked before an invite is used, so
/// that a device it can't take leaves the invite good for another.
pub fn can_add(c: &Connection, account: i64, id: &str) -> Result<Result<(), Refusal>, Error> {
    let owner: Option<i64> =
        c.query_row("SELECT account_id FROM p2p_devices WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    match owner {
        Some(owner) if owner != account => return Ok(Err(Refusal::Theirs)),
        Some(_) => return Ok(Ok(())),
        None => {}
    }
    let (mine, all): (i64, i64) =
        c.query_row("SELECT count(CASE WHEN account_id = ?1 THEN 1 END), count(*) FROM p2p_devices", [account], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    Ok(if mine as usize >= DEVICES_EACH || all as usize >= DEVICES_ALL { Err(Refusal::Full) } else { Ok(()) })
}

/// Puts a device on the list for an account. A key already listed stays with the account that has it: nobody takes over
/// someone else's device by naming its key.
pub fn add_device(
    c: &Connection,
    account: i64,
    id: &str,
    name: &str,
    platform: &str,
    how: &str,
    now: i64,
) -> Result<Result<Device, Refusal>, Error> {
    let name = clean_name(name, 60);
    let name = if name.is_empty() { "A device".to_owned() } else { name };
    let platform = clean_name(platform, 24);
    if let Err(refusal) = can_add(c, account, id)? {
        return Ok(Err(refusal));
    }
    let sql = format!("SELECT {COLUMNS} FROM p2p_devices WHERE id = ?1");
    if let Some(have) = c.query_row(&sql, [id], device).optional()? {
        c.execute("UPDATE p2p_devices SET name = ?1, platform = ?2 WHERE id = ?3", params![name, platform, id])?;
        return Ok(Ok(Device { name, platform, ..have }));
    }
    c.execute(
        "INSERT INTO p2p_devices (id, account_id, name, platform, how, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, account, name, platform, how, now],
    )?;
    Ok(Ok(Device {
        id: id.into(),
        account_id: account,
        name,
        platform,
        how: how.into(),
        created_at: now,
        last_seen: 0,
        last_path: String::new(),
    }))
}

pub fn seed(c: &Connection) -> Result<Option<String>, Error> {
    Ok(c.query_row("SELECT seed FROM p2p_identity WHERE id = 1", [], |r| r.get(0)).optional()?)
}

/// When the server's key was made, or 0 while it has none.
pub fn key_made(c: &Connection) -> Result<i64, Error> {
    Ok(c.query_row("SELECT made_at FROM p2p_identity WHERE id = 1", [], |r| r.get(0)).optional()?.unwrap_or(0))
}

/// An invite waiting for its device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InviteRow {
    pub hash: String,
    pub made_by: i64,
    pub session_id: i64,
    pub account_id: i64,
    pub enrol_id: String,
    pub expires_at: i64,
    pub used_by: String,
    pub reshows: i64,
}

const INVITE: &str = "hash, made_by, session_id, account_id, enrol_id, expires_at, used_by, reshows";

fn invite(r: &wms_db::rusqlite::Row<'_>) -> wms_db::rusqlite::Result<InviteRow> {
    Ok(InviteRow {
        hash: r.get(0)?,
        made_by: r.get(1)?,
        session_id: r.get(2)?,
        account_id: r.get(3)?,
        enrol_id: r.get(4)?,
        expires_at: r.get(5)?,
        used_by: r.get(6)?,
        reshows: r.get(7)?,
    })
}

pub fn invite_get(c: &Connection, hash: &str) -> Result<Option<InviteRow>, Error> {
    Ok(c.query_row(&format!("SELECT {INVITE} FROM p2p_invites WHERE hash = ?1"), [hash], invite).optional()?)
}

pub fn invite_insert(c: &Connection, row: &InviteRow) -> Result<(), Error> {
    c.execute(
        &format!("INSERT INTO p2p_invites ({INVITE}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"),
        params![
            row.hash,
            row.made_by,
            row.session_id,
            row.account_id,
            row.enrol_id,
            row.expires_at,
            row.used_by,
            row.reshows
        ],
    )?;
    Ok(())
}

/// Forgets invites that ran out a minute ago or more, and the codes that stood for them.
pub fn invites_purge(c: &Connection, now: i64) -> Result<(), Error> {
    c.execute("DELETE FROM p2p_invites WHERE expires_at < ?1", [now - 60])?;
    Ok(())
}

pub fn invites_open(c: &Connection, now: i64) -> Result<usize, Error> {
    let n: i64 = c.query_row("SELECT count(*) FROM p2p_invites WHERE expires_at >= ?1", [now], |r| r.get(0))?;
    Ok(n as usize)
}

/// The enrol keys of the invites still open: not used, not run out.
pub fn invite_enrol_ids(c: &Connection, now: i64) -> Result<Vec<String>, Error> {
    let mut statement = c.prepare("SELECT enrol_id FROM p2p_invites WHERE used_by = '' AND expires_at >= ?1")?;
    Ok(statement.query_map([now], |r| r.get(0))?.collect::<Result<_, _>>()?)
}

/// A code waiting for its device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinRow {
    pub find: String,
    pub proof: String,
    pub invite: String,
    pub expires_at: i64,
    pub wrong: i64,
}

pub fn joins_live(c: &Connection, now: i64) -> Result<Vec<JoinRow>, Error> {
    let sql = "SELECT j.find, j.proof, j.invite, j.expires_at, j.wrong FROM p2p_joins j JOIN p2p_invites i ON i.hash = j.invite \
               WHERE j.expires_at >= ?1 AND i.used_by = ''";
    let mut statement = c.prepare(sql)?;
    let rows = statement.query_map([now], |r| {
        Ok(JoinRow { find: r.get(0)?, proof: r.get(1)?, invite: r.get(2)?, expires_at: r.get(3)?, wrong: r.get(4)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn join_get(c: &Connection, find: &str, now: i64) -> Result<Option<JoinRow>, Error> {
    let sql = "SELECT find, proof, invite, expires_at, wrong FROM p2p_joins WHERE find = ?1 AND expires_at >= ?2";
    let row = c.query_row(sql, params![find, now], |r| {
        Ok(JoinRow { find: r.get(0)?, proof: r.get(1)?, invite: r.get(2)?, expires_at: r.get(3)?, wrong: r.get(4)? })
    });
    Ok(row.optional()?)
}

pub fn join_insert(c: &Connection, row: &JoinRow) -> Result<(), Error> {
    c.execute(
        "INSERT OR REPLACE INTO p2p_joins (find, proof, invite, expires_at, wrong) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![row.find, row.proof, row.invite, row.expires_at, row.wrong],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_from_elsewhere_is_made_fit_to_show() {
        assert_eq!(clean_name("  Living room TV \n", 60), "Living room TV");
        assert_eq!(clean_name("Ho\u{202e}me", 60), "Home", "nothing that turns text around");
        assert_eq!(clean_name("a\u{0007}b", 60), "a b", "no control characters");
        assert_eq!(clean_name(&"é".repeat(100), 9), "éééé", "cut between characters");
        assert_eq!(clean_name("\u{200e}\u{feff}", 60), "");
    }
}
