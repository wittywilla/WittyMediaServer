// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Songs people chose to have ready to sing to, before they sing them: the list, in the order it is worked through.

use wms_core::Viewer;
use wms_db::rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::{Error, Library, Song, browse_music::heard, queue::expand::fill};

/// The most songs one person can have waiting.
pub const MAX_AHEAD: usize = 500;

/// How far a chosen song is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ahead {
    /// It has yet to be made.
    Waiting,
    /// It is there.
    Ready,
    /// It couldn't be made.
    Failed,
}

impl Ahead {
    /// The word for it, here and in the contract.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Ahead::Waiting => "waiting",
            Ahead::Ready => "ready",
            Ahead::Failed => "failed",
        }
    }

    fn parse(word: &str) -> Ahead {
        match word {
            "ready" => Ahead::Ready,
            "failed" => Ahead::Failed,
            _ => Ahead::Waiting,
        }
    }
}

/// A chosen song.
#[derive(Debug, Clone, PartialEq)]
pub struct AheadSong {
    /// The song.
    pub song: Song,
    /// How far it is.
    pub state: Ahead,
    /// Why it couldn't be made, as karaoke names it.
    pub reason: String,
}

fn list(c: &Connection, viewer: &Viewer) -> Result<Vec<AheadSong>, Error> {
    let mut q =
        c.prepare_cached("SELECT item_id, state, reason FROM karaoke_ahead WHERE account_id = ?1 ORDER BY number")?;
    let rows: Vec<(i64, String, String)> =
        q.query_map([viewer.account.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    let ids: Vec<i64> = rows.iter().map(|r| r.0).collect();
    // What they may no longer hear, or what is gone for now, isn't named.
    let mut found: std::collections::HashMap<i64, Song> =
        heard(c, viewer, &ids)?.into_iter().map(|s| (s.id, s)).collect();
    let shown = rows.into_iter().filter_map(|(id, state, reason)| {
        Some(AheadSong { song: found.remove(&id)?, state: Ahead::parse(&state), reason })
    });
    Ok(shown.collect())
}

impl Library {
    /// The songs a person chose, in the order they are made.
    pub async fn karaoke_chosen(&self, viewer: &Viewer) -> Result<Vec<AheadSong>, Error> {
        let viewer = viewer.clone();
        self.db.read(move |c| list(c, &viewer)).await
    }

    /// Adds songs, or the songs of albums and artists, to those a person chose. One that couldn't
    /// be made is tried again, and so is one that was cleared; one that waits already keeps its place. Says how many wait that didn't before.
    pub async fn karaoke_choose(&self, viewer: &Viewer, wanted: Vec<i64>) -> Result<usize, Error> {
        let viewer = viewer.clone();
        let of = viewer.account.id;
        let found = self
            .db
            .read(move |c| {
                let all = fill(c, &viewer, &wanted)?;
                Ok::<_, Error>(heard(c, &viewer, &all)?.into_iter().map(|s| s.id).collect::<Vec<_>>())
            })
            .await?;
        if found.is_empty() {
            return Err(Error::NotFound);
        }
        let add = move |tx: &Transaction<'_>| -> Result<usize, Error> {
            let sql = "SELECT count(*) FROM karaoke_ahead WHERE account_id = ?1 AND state = 'waiting'";
            let waiting: i64 = tx.query_row(sql, [of], |r| r.get(0))?;
            let room = MAX_AHEAD.saturating_sub(usize::try_from(waiting).unwrap_or(MAX_AHEAD));
            let mut next: i64 = tx.query_row("SELECT coalesce(max(number), 0) FROM karaoke_ahead", [], |r| r.get(0))?;
            let mut added = 0;
            for id in found {
                if added == room {
                    break;
                }
                next += 1;
                added += tx.execute(
                    "INSERT INTO karaoke_ahead (item_id, account_id, number) VALUES (?1, ?2, ?3)
                     ON CONFLICT (account_id, item_id) DO UPDATE SET number = excluded.number,
                       state = 'waiting', reason = '' WHERE state <> 'waiting'",
                    params![id, of, next],
                )?;
            }
            Ok(added)
        };
        self.db.write(add).await
    }

    /// Takes one song off a person's list, or with none named all of them. What was made stays until its place is
    /// needed.
    pub async fn karaoke_unchoose(&self, account: i64, song: Option<i64>) -> Result<(), Error> {
        let sql = "DELETE FROM karaoke_ahead WHERE account_id = ?1 AND (?2 IS NULL OR item_id = ?2)";
        self.db.write(move |tx| Ok::<_, Error>(tx.execute(sql, params![account, song])?)).await?;
        Ok(())
    }

    /// The song to make next and who chose it.
    pub async fn karaoke_next(&self) -> Result<Option<(i64, i64)>, Error> {
        let sql = "SELECT k.item_id, k.account_id FROM karaoke_ahead k JOIN items i ON i.id = k.item_id
                   WHERE k.state = 'waiting' AND i.missing = 0 ORDER BY k.number LIMIT 1";
        self.db.read(move |c| Ok(c.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?))).optional()?)).await
    }

    /// Notes what became of a song, for everybody who chose it.
    pub async fn karaoke_note(&self, song: i64, state: Ahead, reason: &str) -> Result<(), Error> {
        let (sql, reason) = ("UPDATE karaoke_ahead SET state = ?2, reason = ?3 WHERE item_id = ?1", reason.to_owned());
        self.db.write(move |tx| Ok::<_, Error>(tx.execute(sql, params![song, state.word(), reason])?)).await?;
        Ok(())
    }
}
