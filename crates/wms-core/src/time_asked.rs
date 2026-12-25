// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Asking for more screen time from afar: a profile with time rules asks, and whoever looks after it answers on their
//! own device. One request a day stands at a time. Nothing is given by asking.

use wms_db::rusqlite::{Connection, OptionalExtension, params};

use crate::{Account, Core, Error, MAX_ASKED_MINUTES, Viewer, accounts, day_number};

/// Asked again sooner than this, nobody is told a second time.
const TELL_AGAIN: i64 = 10 * 60;
/// How long a request waits for an answer.
const WAITS: i64 = 2 * 3600;
/// How long a no stands.
const NO_STANDS: i64 = 30 * 60;

/// A request for more time today.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeAsked {
    /// How many minutes more were asked for.
    pub minutes: u16,
    /// When, in seconds since 1970.
    pub at: i64,
    /// The minutes given: None while nobody has answered, 0 for no.
    pub answer: Option<u16>,
}

fn read(c: &Connection, account: i64, day: i32) -> Result<Option<TimeAsked>, Error> {
    let sql = "SELECT asked_minutes, asked_at, asked_answer FROM screen_time
               WHERE account_id = ?1 AND day = ?2 AND asked_at > 0";
    let row = |r: &wms_db::rusqlite::Row<'_>| {
        Ok(TimeAsked { minutes: r.get(0)?, at: r.get(1)?, answer: r.get::<_, Option<u16>>(2)? })
    };
    Ok(c.query_row(sql, params![account, day], row).optional()?)
}

/// Notes the answer to what an account asked that day, if nobody answered yet. Says whether there was such a request.
pub(crate) fn answer(c: &Connection, account: i64, day: i32, minutes: u16) -> Result<bool, Error> {
    let sql = "UPDATE screen_time SET asked_answer = ?3
               WHERE account_id = ?1 AND day = ?2 AND asked_at > 0 AND asked_answer IS NULL";
    Ok(c.execute(sql, params![account, day, minutes])? > 0)
}

/// Everyone who looks after `account`, themselves apart.
pub(crate) fn carers(c: &Connection, account: &Account) -> Result<Vec<i64>, Error> {
    let sql = format!("SELECT {} FROM accounts a ORDER BY a.id", Account::COLUMNS);
    let all: Vec<Account> = c.prepare_cached(&sql)?.query_map([], Account::read)?.collect::<Result<_, _>>()?;
    let mut found = Vec::new();
    for a in all.iter().filter(|a| a.id != account.id && a.role.is_adult()) {
        if accounts::manages(c, a.role, &crate::limits::read(c, a)?, account.role)? {
            found.push(a.id);
        }
    }
    Ok(found)
}

impl Core {
    /// Asks whoever looks after this person for more time today. Gives the request, and who is to be told of it: nobody
    /// when the same was asked a moment ago.
    pub async fn request_time(&self, viewer: &Viewer, minutes: u16) -> Result<(TimeAsked, Vec<i64>), Error> {
        if !(1..=MAX_ASKED_MINUTES).contains(&minutes) {
            return Err(Error::invalid("/minutes", "Ask for 1 to 240 minutes."));
        }
        let account = viewer.account.clone();
        let now = self.inner.screen.now();
        let (day, at) = (day_number(now.date()), now.timestamp().as_second());
        let asked = self.inner.db.write(move |tx| {
            // The rules as they are now, not as they were when this request came in.
            if crate::limits::read(tx, &account)?.time.is_none_or(|t| t.is_empty()) {
                return Err(Error::Conflict("This profile has no screen time to add to."));
            }
            let before = read(tx, account.id, day)?;
            match before {
                Some(b) if b.answer == Some(0) && at - b.at < NO_STANDS => {
                    return Err(Error::Conflict("The answer was no for now. You can ask again later."));
                }
                Some(b) if b.answer.is_none() && b.minutes == minutes && at - b.at < TELL_AGAIN => {
                    return Ok((b, Vec::new()));
                }
                _ => {}
            }
            let told = carers(tx, &account)?;
            if told.is_empty() {
                return Err(Error::Conflict("Nobody else here can answer."));
            }
            // Changed a moment after asking, the new number is there to see without telling everyone again.
            let quiet = before.is_some_and(|b| b.answer.is_none() && at - b.at < TELL_AGAIN / 10);
            if !quiet {
                crate::title_asked::count_question(tx, account.id, at)?;
            }
            let sql = "INSERT INTO screen_time (account_id, day, asked_minutes, asked_at) VALUES (?1, ?2, ?3, ?4)
                       ON CONFLICT (account_id, day) DO UPDATE SET asked_minutes = excluded.asked_minutes,
                       asked_at = excluded.asked_at, asked_answer = NULL";
            tx.execute(sql, params![account.id, day, minutes, at])?;
            Ok((TimeAsked { minutes, at, answer: None }, if quiet { Vec::new() } else { told }))
        });
        let asked = asked.await?;
        self.tell(crate::Change::Accounts);
        Ok(asked)
    }

    /// What this person, or an account they look after, asked for today. One nobody answered for two hours is over.
    pub async fn time_asked(&self, viewer: &Viewer, account: i64) -> Result<Option<TimeAsked>, Error> {
        let viewer = viewer.clone();
        let now = self.inner.screen.now();
        let (day, at) = (day_number(now.date()), now.timestamp().as_second());
        let found = self.inner.db.read(move |c| {
            if account != viewer.account.id {
                accounts::looked_after(c, &viewer, account)?;
            }
            Ok(read(c, account, day)?.filter(|a| a.answer.is_some() || at - a.at < WAITS))
        });
        found.await
    }

    /// Says no to what an account this person looks after asked for today. An answer given already stays.
    pub async fn refuse_time(&self, viewer: &Viewer, account: i64) -> Result<(), Error> {
        let asking = viewer.clone();
        let day = day_number(self.inner.screen.now().date());
        let answered = self.inner.db.write(move |tx| {
            if account == asking.account.id {
                return Err(Error::NotFound);
            }
            accounts::looked_after(tx, &asking, account)?;
            answer(tx, account, day, 0)
        });
        if !answered.await? {
            return Err(Error::Conflict("That's answered already."));
        }
        tracing::info!(target: "auth", audit = true, account, by = viewer.account.id, "more screen time was refused");
        self.tell(crate::Change::Accounts);
        Ok(())
    }
}
