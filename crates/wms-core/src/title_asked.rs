// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Asking for one title from afar: a profile with limits asks in its own words, and whoever looks after it answers on
//! their own device, for this once or for today. Nothing is given by asking, and the asker is never told whether there
//! is such a title: what it hears is the same either way, until a parent says yes.

use std::{sync::Arc, time::Duration};

use wms_db::rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    Change, Core, Error, Happened, Titles, Viewer, accounts, day_number, screen_time::midnight, time_asked::carers,
};

/// How long a request waits for an answer.
const WAITS: i64 = 2 * 3600;
/// How long a no stands for the same words.
const NO_STANDS: i64 = 30 * 60;
/// How many questions a profile's parents are told of in an hour, for time and for titles together.
const AN_HOUR: i64 = 5;
/// How long "this once" waits to be started.
const TO_START: i64 = 24 * 3600;
/// "Today" lasts at least this long, so that a yes late in the evening is one.
const TODAY_AT_LEAST: i64 = 3 * 3600;
/// How long the asker sees what came of it.
const SHOWN: i64 = 24 * 3600;
/// How long a request is kept.
const KEPT: i64 = 30 * 24 * 3600;
/// The longest words, in letters.
pub const MAX_ASKED_WORDS: usize = 100;

const COLUMNS: &str =
    "id, account_id, words, meant, asked_at, ends_at, answer, item_id, is_show, once, begun_at, lent_until";

/// How a request for a title stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Nobody has answered yet.
    Waiting,
    /// Yes, and it can be opened now.
    Yes,
    /// No, for now.
    No,
    /// Nobody answered in time, or what was given is over.
    Ended,
}

/// A request for one title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleAsked {
    /// Its number.
    pub id: i64,
    /// Who asked.
    pub account: i64,
    /// What they call it.
    pub words: String,
    /// The title their screen named, if it did. It may be anything, also nothing that is here: never tell the asker.
    pub meant: Option<i64>,
    /// When, in seconds since 1970.
    pub at: i64,
    /// Until when it waits for an answer.
    pub ends: i64,
    /// The answer, once there is one.
    pub answer: Option<bool>,
    /// What a parent lent.
    pub item: Option<i64>,
    /// Whether that is a show, with all its episodes.
    pub show: bool,
    /// Whether it is for one viewing.
    pub once: bool,
    /// Until when it can be opened.
    pub until: i64,
}

impl TitleAsked {
    fn read(r: &Row<'_>) -> Result<TitleAsked, wms_db::rusqlite::Error> {
        Ok(TitleAsked {
            id: r.get(0)?,
            account: r.get(1)?,
            words: r.get(2)?,
            meant: r.get(3)?,
            at: r.get(4)?,
            ends: r.get(5)?,
            answer: r.get(6)?,
            item: r.get(7)?,
            show: r.get(8)?,
            once: r.get(9)?,
            until: r.get(11)?,
        })
    }

    /// How it stands at a moment, in seconds since 1970.
    pub fn standing(&self, now: i64) -> Standing {
        match self.answer {
            None if now < self.ends => Standing::Waiting,
            Some(true) if now < self.until => Standing::Yes,
            Some(false) => Standing::No,
            _ => Standing::Ended,
        }
    }
}

/// What a parent answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleAnswer {
    /// Not now. After a yes, it takes that back.
    No,
    /// For one viewing, begun within a day.
    Once(i64),
    /// Until midnight.
    Today {
        /// The title.
        item: i64,
        /// Whether it is a show, with all its episodes.
        show: bool,
    },
}

/// What is lent to an account at a moment.
pub(crate) fn lent(c: &Connection, account: i64, now: i64) -> Result<Titles, Error> {
    let mut titles = Titles::default();
    let sql = "SELECT item_id, is_show FROM title_asked
               WHERE account_id = ?1 AND lent_until > ?2 AND answer = 1 AND item_id IS NOT NULL";
    let mut standing = c.prepare_cached(sql)?;
    for row in standing.query_map(params![account, now], |r| Ok((r.get(0)?, r.get(1)?)))? {
        let (item, show): (i64, bool) = row?;
        if show {
            titles.shows.insert(item)
        } else {
            titles.items.insert(item)
        };
    }
    Ok(titles)
}

/// Counts one more question a profile's parents are told of, or refuses it when there were enough this hour.
pub(crate) fn count_question(c: &Connection, account: i64, at: i64) -> Result<(), Error> {
    c.execute("DELETE FROM asked_lately WHERE at <= ?1", [at - 3600])?;
    let sql = "SELECT count(*), min(at) FROM asked_lately WHERE account_id = ?1";
    let (asked, first): (i64, Option<i64>) = c.query_row(sql, [account], |r| Ok((r.get(0)?, r.get(1)?)))?;
    if asked >= AN_HOUR {
        let wait = (first.unwrap_or(at) + 3600 - at).clamp(1, 3600);
        return Err(Error::TooManyTries { wait: Duration::from_secs(wait.unsigned_abs()) });
    }
    c.execute("INSERT INTO asked_lately (account_id, at) VALUES (?1, ?2)", params![account, at])?;
    Ok(())
}

/// The asker's words on one line, without what can't be seen or turns the writing around.
fn plain_words(words: &str) -> String {
    let unseen =
        |c: char| matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let words: String = words.chars().map(|c| if c.is_control() { ' ' } else { c }).filter(|c| !unseen(*c)).collect();
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn one(c: &Connection, account: i64, id: i64) -> Result<TitleAsked, Error> {
    let sql = format!("SELECT {COLUMNS} FROM title_asked WHERE id = ?1 AND account_id = ?2");
    c.query_row(&sql, [id, account], TitleAsked::read).optional()?.ok_or(Error::NotFound)
}

fn since(c: &Connection, account: i64, at: i64) -> Result<Vec<TitleAsked>, Error> {
    let sql = format!(
        "SELECT {COLUMNS} FROM title_asked WHERE account_id = ?1 AND (asked_at > ?2 OR lent_until > ?3) ORDER BY id DESC LIMIT 50"
    );
    let mut all = c.prepare_cached(&sql)?;
    Ok(all.query_map(params![account, at - SHOWN, at], TitleAsked::read)?.collect::<Result<_, _>>()?)
}

impl Core {
    fn asking_now(&self) -> i64 {
        self.inner.screen.now().timestamp().as_second()
    }

    /// Asks whoever looks after this person for one title. `meant` is the title their screen named, if any. Gives the
    /// request, and who is to be told of it: nobody when the same is being asked already. Whether there is such a title
    /// is not looked at here, so that the answer can't say it.
    pub async fn request_title(
        &self,
        viewer: &Viewer,
        words: &str,
        meant: Option<i64>,
    ) -> Result<(TitleAsked, Vec<i64>), Error> {
        let words = plain_words(words);
        if words.is_empty() || words.chars().count() > MAX_ASKED_WORDS {
            return Err(Error::invalid("/words", "Write the name of one title, at most 100 letters."));
        }
        let account = viewer.account.clone();
        let at = self.asking_now();
        let asked = self.inner.db.write(move |tx| {
            // The limits as they are now, not as they were when this request came in.
            if !crate::limits::read(tx, &account)?.keeps_titles() {
                return Err(Error::Conflict("No titles are kept from this profile."));
            }
            let same = |t: &TitleAsked| t.words.to_lowercase() == words.to_lowercase();
            for before in since(tx, account.id, at)?.into_iter().filter(same) {
                match before.standing(at) {
                    Standing::Waiting | Standing::Yes => return Ok((before, Vec::new())),
                    Standing::No if at - before.at < NO_STANDS => {
                        return Err(Error::Conflict("The answer was no for now. You can ask again later."));
                    }
                    _ => {}
                }
            }
            let told = carers(tx, &account)?;
            if told.is_empty() {
                return Err(Error::Conflict("Nobody else here can answer."));
            }
            count_question(tx, account.id, at)?;
            tx.execute("DELETE FROM title_asked WHERE asked_at < ?1 AND lent_until < ?2", [at - KEPT, at])?;
            let sql = format!(
                "INSERT INTO title_asked (account_id, words, meant, asked_at, ends_at) VALUES (?1, ?2, ?3, ?4, ?5)
                 RETURNING {COLUMNS}"
            );
            let made = tx.query_row(&sql, params![account.id, words, meant, at, at + WAITS], TitleAsked::read)?;
            Ok((made, told))
        });
        let asked = asked.await?;
        self.tell(Change::Accounts);
        Ok(asked)
    }

    /// What this person, or an account they look after, asked for lately, the newest first, and the moment it stands at.
    pub async fn titles_asked(&self, viewer: &Viewer, account: i64) -> Result<(Vec<TitleAsked>, i64), Error> {
        let viewer = viewer.clone();
        let at = self.asking_now();
        let found = self.inner.db.read(move |c| {
            if account != viewer.account.id {
                accounts::looked_after(c, &viewer, account)?;
            }
            since(c, account, at)
        });
        Ok((found.await?, at))
    }

    /// Answers a request of an account this person looks after. Whoever calls has made sure that the title is one this
    /// person may see. The first answer stands; only a no after a yes changes it, and takes back what was lent.
    pub async fn answer_title(
        &self,
        viewer: &Viewer,
        account: i64,
        request: i64,
        answer: TitleAnswer,
    ) -> Result<TitleAsked, Error> {
        let asking = viewer.clone();
        let now = self.inner.screen.now();
        let at = now.timestamp().as_second();
        let midnight =
            midnight(now.date().tomorrow().unwrap_or(now.date()), now.time_zone()).as_second().max(at + TODAY_AT_LEAST);
        let answered = self.inner.db.write(move |tx| {
            // Nobody answers for themselves.
            if account == asking.account.id {
                return Err(Error::NotFound);
            }
            accounts::looked_after(tx, &asking, account)?;
            let before = one(tx, account, request)?;
            match (before.standing(at), answer) {
                (Standing::Waiting, _) | (Standing::Yes, TitleAnswer::No) => {}
                (Standing::Ended, _) if before.answer.is_none() => {
                    return Err(Error::Conflict("Nobody answered in time, so this has ended. It can be asked again."));
                }
                _ => return Err(Error::Conflict("That's answered already.")),
            }
            match answer {
                // One that was given stays a yes that is over: the history says what happened.
                TitleAnswer::No if before.answer == Some(true) => {
                    tx.execute("UPDATE title_asked SET lent_until = ?2 WHERE id = ?1", [request, at])?;
                }
                TitleAnswer::No => _ = tx.execute("UPDATE title_asked SET answer = 0 WHERE id = ?1", [request])?,
                TitleAnswer::Once(_) | TitleAnswer::Today { .. } => {
                    let (item, show, once, until) = match answer {
                        TitleAnswer::Today { item, show } => (item, show, false, midnight),
                        TitleAnswer::Once(item) => (item, false, true, at + TO_START),
                        TitleAnswer::No => return Err(Error::NotFound),
                    };
                    let sql =
                        "UPDATE title_asked SET answer = 1, item_id = ?2, is_show = ?3, once = ?4, lent_until = ?5
                               WHERE id = ?1";
                    tx.execute(sql, params![request, item, show, once, until])?;
                }
            }
            Ok((one(tx, account, request)?, before.answer == Some(true)))
        });
        let (answered, taken_back) = answered.await?;
        let said = match answer {
            TitleAnswer::No => "no",
            TitleAnswer::Once(_) => "once",
            TitleAnswer::Today { .. } => "today",
        };
        tracing::info!(
            target: "auth", audit = true, account, request, answer = said, by = viewer.account.id,
            "a request for a title was answered"
        );
        if taken_back {
            self.happened(Happened::LendingEnded { account, request });
        }
        self.account_changed(account);
        self.tell(Change::Accounts);
        Ok(answered)
    }

    /// The titles lent to an account now, by the request each came from.
    pub async fn lendings(&self, account: i64) -> Result<Vec<TitleAsked>, Error> {
        let at = self.asking_now();
        let found = self.inner.db.read(move |c| {
            let mut all = since(c, account, at)?;
            all.retain(|t| t.standing(at) == Standing::Yes);
            Ok::<_, Error>(all)
        });
        found.await
    }

    /// Notes that something lent is being played. "This once" is over a while after it was begun: when it has run
    /// (`length`), with time for a break. What plays by it then ends, as it does when "today" is over. Says whether it
    /// is still lent.
    pub async fn play_lent(&self, account: i64, request: i64, length: Option<Duration>) -> Result<bool, Error> {
        let at = self.asking_now();
        let runs = length
            .filter(|l| !l.is_zero())
            .map_or(4 * 3600, |l| i64::try_from(l.as_secs()).unwrap_or(i64::MAX / 4).saturating_mul(3) / 2 + 30 * 60);
        let begun = self.inner.db.write(move |tx| {
            let sql = "UPDATE title_asked SET begun_at = ?2, lent_until = ?3
                       WHERE id = ?1 AND once = 1 AND begun_at = 0 AND answer = 1 AND lent_until > ?2";
            tx.execute(sql, params![request, at, at + runs])?;
            let sql = "SELECT lent_until FROM title_asked WHERE id = ?1 AND answer = 1 AND lent_until > ?2";
            Ok::<_, Error>(tx.query_row(sql, [request, at], |r| r.get::<_, i64>(0)).optional()?)
        });
        let Some(until) = begun.await? else { return Ok(false) };
        let inner = Arc::downgrade(&self.inner);
        tokio::spawn(async move {
            // Its end can't move after this but by taking it back, which is told by itself. An hour at most at a time,
            // so that a turned clock is seen, and nothing is held that keeps a server that stops from going.
            while let Some(core) = inner.upgrade().map(|inner| Core { inner }) {
                let left = until - core.asking_now();
                if left <= 0 {
                    core.happened(Happened::LendingEnded { account, request });
                    return;
                }
                drop(core);
                tokio::time::sleep(Duration::from_secs(left.min(3600).unsigned_abs())).await;
            }
        });
        Ok(true)
    }

    /// Answers a request for time, if it still waits: the first of two parents who press at once is the one who gives.
    pub async fn claim_time(&self, viewer: &Viewer, account: i64, minutes: u16) -> Result<(), Error> {
        let asking = viewer.clone();
        let day = day_number(self.inner.screen.now().date());
        let claimed = self.inner.db.write(move |tx| {
            if account == asking.account.id {
                return Err(Error::NotFound);
            }
            accounts::looked_after(tx, &asking, account)?;
            crate::time_asked::answer(tx, account, day, minutes)
        });
        if claimed.await? { Ok(()) } else { Err(Error::Conflict("That's answered already.")) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_one_plain_line() {
        assert_eq!(plain_words("  A\n\u{202e}film\u{200b}   with  a name "), "A film with a name");
        assert_eq!(plain_words("\u{202e}\u{200f}\t"), "");
    }

    #[test]
    fn it_stands_as_long_as_it_says() {
        let mut t = TitleAsked {
            id: 1,
            account: 2,
            words: "a".into(),
            meant: None,
            at: 100,
            ends: 200,
            answer: None,
            item: None,
            show: false,
            once: false,
            until: 0,
        };
        assert_eq!((t.standing(199), t.standing(200)), (Standing::Waiting, Standing::Ended));
        (t.answer, t.until) = (Some(true), 300);
        assert_eq!((t.standing(299), t.standing(300)), (Standing::Yes, Standing::Ended));
        t.answer = Some(false);
        assert_eq!(t.standing(299), Standing::No);
    }
}
