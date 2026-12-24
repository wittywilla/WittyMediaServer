// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module notes of who did what in it (`addAudit`, `listAudit`). Each module reads only its own notes.

use crate::{Inner, data::Failed, host::Call, server_calls::account};
use jiff::Timestamp;
use rusqlite::params;
use witty_api::{
    Problem,
    host::{AuditEntry, AuditPage, AuditRow, ListAuditParams},
};

/// The most notes kept for a module: past this the oldest go.
const MOST_NOTES: i64 = 10_000;

/// Whether an action is a lowercase dotted id of at most 64 characters, such as `channel.record`.
fn action_fits(action: &str) -> bool {
    let word = |p: &str| !p.is_empty() && p.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    let first = action.starts_with(|c: char| c.is_ascii_lowercase());
    first && action.len() <= 64 && action.split('.').all(word)
}

impl Inner {
    /// `addAudit`.
    pub(crate) async fn add_audit(&self, c: &Call, b: AuditEntry) -> Result<(), Problem> {
        if !action_fits(&b.action) {
            let why = "action is a lowercase dotted id of at most 64 characters, such as channel.record";
            return Err(Problem::mismatch(why));
        }
        if b.target.as_ref().is_some_and(|t| t.chars().count() > 256) {
            return Err(Problem::mismatch("target is at most 256 characters"));
        }
        if b.detail.as_ref().is_some_and(|d| d.len() > 2048) {
            return Err(Problem::mismatch("detail is at most 2048 bytes"));
        }
        let person = match &b.person {
            Some(p) => Some(self.acting_for(c, p).await?.id),
            None => c.person.as_ref().map(|p| p.id.clone()),
        };
        let person = person.as_deref().map(account).transpose()?;
        let (module, now) = (c.module.clone(), Timestamp::now().as_millisecond());
        let write = move |tx: &rusqlite::Transaction<'_>| -> Result<(), Failed> {
            tx.execute(
                "INSERT INTO module_notes (module, time, action, target, detail, account_id)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![module, now, b.action, b.target, b.detail, person],
            )?;
            tx.execute(
                "DELETE FROM module_notes WHERE module = ?1 AND id <=
                 (SELECT id FROM module_notes WHERE module = ?1 ORDER BY id DESC LIMIT 1 OFFSET ?2)",
                params![module, MOST_NOTES],
            )?;
            Ok(())
        };
        Ok(self.db.write(write).await?)
    }

    /// `listAudit`: the module's own notes, the newest first. They say who did what, and may name titles and people in
    /// any of their words: only the module for itself and an administrator are told.
    pub(crate) async fn list_audit(&self, c: &Call, q: ListAuditParams) -> Result<AuditPage, Problem> {
        if self.person_now(c).await?.is_some_and(|p| !p.admin) {
            let why = "the notes are about everyone, so only an administrator reads them";
            return Err(Problem::new(403, "WM2003", "Not for this person", why));
        }
        let limit = q.limit.unwrap_or(50).clamp(1, 200);
        let before: i64 = match q.cursor.as_deref() {
            None | Some("") => i64::MAX,
            Some(c) => c.parse().map_err(|_| Problem::mismatch("cursor isn't one listAudit gave"))?,
        };
        let module = c.module.clone();
        let read = move |db: &rusqlite::Connection| -> Result<AuditPage, Failed> {
            let sql = "SELECT id, time, action, target, detail, account_id FROM module_notes
                       WHERE module = ?1 AND id < ?2 ORDER BY id DESC LIMIT ?3";
            let mut q = db.prepare_cached(sql)?;
            let one = |r: &rusqlite::Row<'_>| {
                let row = AuditRow {
                    time: Timestamp::from_millisecond(r.get(1)?).unwrap_or(Timestamp::UNIX_EPOCH),
                    action: r.get(2)?,
                    target: r.get(3)?,
                    detail: r.get(4)?,
                    person: r.get::<_, Option<i64>>(5)?.map(|p| p.to_string()),
                };
                Ok((r.get::<_, i64>(0)?, row))
            };
            // One more than asked for says whether there is a next page.
            let all = q.query_map(params![module, before, limit + 1], one)?;
            let mut all = all.collect::<Result<Vec<_>, _>>()?;
            let size = usize::try_from(limit).unwrap_or(usize::MAX);
            let more = all.len() > size;
            all.truncate(size);
            let next = all.last().filter(|_| more).map(|(id, _)| id.to_string());
            Ok(AuditPage { rows: all.into_iter().map(|(_, r)| r).collect(), next })
        };
        Ok(self.db.read(read).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::action_fits;

    #[test]
    fn an_action_is_a_lowercase_dotted_id() {
        for fine in ["record", "channel.record", "channel.record.2"] {
            assert!(action_fits(fine), "{fine}");
        }
        for bad in ["", ".", "Channel", "channel..record", "channel-record", "channel record", "2nd", &"a".repeat(65)] {
            assert!(!action_fits(bad), "{bad}");
        }
    }
}
