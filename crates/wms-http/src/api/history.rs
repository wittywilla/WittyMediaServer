// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an account watched, day by day: its own, and a child's or a guest's for whoever looks after it.

use wms_api::{Outcome, server::HistoryApi};
use wms_library as lib;

use super::*;
use crate::{App, Caller};

fn asked(days: Option<i32>, cursor: Option<String>, limit: Option<i32>) -> lib::HistoryQuery {
    lib::HistoryQuery {
        days: days.and_then(|d| u16::try_from(d).ok()),
        cursor: cursor.filter(|c| !c.is_empty()),
        limit: activity::count(limit, 50, 200),
    }
}

fn shown(h: lib::History) -> WatchHistory {
    let entry = |e: lib::WatchedEntry| {
        let (show_id, show) = e.show.map(|(id, name)| (id.to_string(), name)).unzip();
        WatchHistoryEntry {
            day: accounts::day(i32::try_from(e.day).unwrap_or_default()),
            item_id: e.item.to_string(),
            kind: items::kind(e.kind),
            title: e.title,
            show_id,
            show,
            seconds: e.seconds,
        }
    };
    WatchHistory { entries: h.entries.into_iter().map(entry).collect(), next: h.next }
}

impl HistoryApi for App {
    async fn get_watch_history(&self, caller: Caller, query: GetWatchHistoryQuery) -> Outcome<WatchHistory> {
        let query = asked(query.days, query.cursor, query.limit);
        Ok(shown(self.library.watch_history(caller.viewer()?, query).await.map_err(library_problem)?).into())
    }

    async fn get_account_history(
        &self,
        caller: Caller,
        account_id: String,
        query: GetAccountHistoryQuery,
    ) -> Outcome<WatchHistory> {
        let query = asked(query.days, query.cursor, query.limit);
        let found = self.library.history_of(caller.viewer()?, number(&account_id)?, query).await;
        Ok(shown(found.map_err(library_problem)?).into())
    }

    async fn clear_account_history(&self, caller: Caller, account_id: String) -> Outcome<()> {
        self.library.clear_history_of(caller.viewer()?, number(&account_id)?).await.map_err(library_problem)?;
        Ok(().into())
    }
}
