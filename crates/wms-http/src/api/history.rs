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

fn numbers(ids: std::collections::BTreeMap<String, String>) -> Option<Vec<HistoryNumber>> {
    let list: Vec<_> = ids.into_iter().map(|(catalogue, id)| HistoryNumber { catalogue, id }).collect();
    (!list.is_empty()).then_some(list)
}

fn by_catalogue(ids: Option<Vec<HistoryNumber>>) -> std::collections::BTreeMap<String, String> {
    ids.unwrap_or_default().into_iter().map(|n| (n.catalogue, n.id)).collect()
}

/// A title of a history as its file tells it.
pub(crate) fn written(k: lib::Kept) -> HistoryTitle {
    let whole = |n: Option<i64>| n.and_then(|n| i32::try_from(n).ok());
    HistoryTitle {
        kind: lib::ItemKind::from_word(&k.kind).map_or(ItemKind::Video, items::kind),
        title: k.title,
        year: whole(k.year),
        ids: numbers(k.ids),
        show: k.show,
        show_ids: numbers(k.show_ids),
        season: whole(k.season),
        number: whole(k.number),
        artist: k.artist,
        album: k.album,
        watched: k.watched.then_some(true),
        plays: whole(Some(k.plays)).filter(|n| *n > 0),
        position_ms: (k.position_ms > 0).then_some(k.position_ms),
        at: k.at,
        liked: (k.reaction != 0).then_some(k.reaction > 0),
        later: k.later.then_some(true),
        days: (!k.days.is_empty()).then(|| {
            k.days
                .into_iter()
                .map(|(day, seconds)| HistoryDay { day: i32::try_from(day).unwrap_or_default(), seconds })
                .collect()
        }),
    }
}

/// What a title of a file is called, for the list of those that aren't here.
pub(crate) fn named(k: &lib::Kept) -> String {
    match (&k.show, &k.artist) {
        (Some(show), _) if k.kind == "episode" => {
            let number = |n: Option<i64>| n.map_or_else(|| "?".to_owned(), |n| n.to_string());
            format!("{show} · {} × {} · {}", number(k.season), number(k.number), k.title)
        }
        (Some(show), _) => format!("{show} · {}", k.title),
        (None, Some(artist)) => format!("{artist} · {}", k.title),
        (None, None) => k.year.map_or_else(|| k.title.clone(), |y| format!("{} ({y})", k.title)),
    }
}

/// What came of reading a file's titles in, by their names.
pub(crate) fn read(came: &lib::TakenIn, names: &[String]) -> HistoryRead {
    const NAMED: usize = 500;
    HistoryRead {
        found: i32::try_from(came.found).unwrap_or(i32::MAX),
        missing: came.missing.iter().take(NAMED).filter_map(|at| names.get(*at).cloned()).collect(),
        more: i32::try_from(came.missing.len().saturating_sub(NAMED)).unwrap_or(i32::MAX),
    }
}

/// A title of a history's file, to be looked for here.
pub(crate) fn read_in(t: HistoryTitle) -> lib::Kept {
    let word = serde_json::to_value(t.kind).ok().and_then(|v| v.as_str().map(str::to_owned));
    lib::Kept {
        kind: word.unwrap_or_default(),
        title: t.title,
        year: t.year.map(i64::from),
        ids: by_catalogue(t.ids),
        show: t.show,
        show_ids: by_catalogue(t.show_ids),
        season: t.season.map(i64::from),
        number: t.number.map(i64::from),
        artist: t.artist,
        album: t.album,
        watched: t.watched.unwrap_or(false),
        plays: t.plays.unwrap_or(0).into(),
        position_ms: t.position_ms.unwrap_or(0),
        at: t.at,
        reaction: t.liked.map_or(0, |l| if l { 1 } else { -1 }),
        later: t.later.unwrap_or(false),
        days: t.days.unwrap_or_default().into_iter().map(|d| (d.day.into(), d.seconds)).collect(),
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

    async fn export_my_history(&self, caller: Caller) -> Outcome<HistoryFile> {
        let viewer = caller.viewer()?;
        let titles = self.library.history_to_take(viewer).await.map_err(library_problem)?;
        let file = HistoryFile {
            format: HistoryFormat::WittyHistory1,
            name: Some(viewer.account.name.clone()),
            saved_at: Some(when(jiff::Timestamp::now().as_second())),
            titles: titles.into_iter().map(written).collect(),
        };
        Ok(file.into())
    }

    async fn import_my_history(&self, caller: Caller, body: HistoryFile) -> Outcome<HistoryRead> {
        let viewer = caller.viewer()?;
        let list: Vec<lib::Kept> = body.titles.into_iter().map(read_in).collect();
        let names: Vec<String> = list.iter().map(named).collect();
        let came = self.library.take_history_in(viewer, list).await.map_err(library_problem)?;
        self.core.tell(wms_core::Change::Progress { account: viewer.account.id });
        Ok(read(&came, &names).into())
    }

    async fn read_watched_from_nfo(&self, caller: Caller) -> Outcome<()> {
        let viewer = caller.viewer()?.clone();
        viewer.may(wms_core::Feature::Activity).map_err(problem)?;
        let account = viewer.account.id;
        let spec = wms_core::TaskSpec {
            key: Some(account.to_string()),
            by: Some(account),
            admin_only: false,
            private: true,
            ..wms_core::TaskSpec::new("watchedFromNfo", "Reading watched marks from NFO files")
        };
        let (library, core, notify) = (self.library.clone(), self.core.clone(), self.notify.clone());
        let started = self.core.start_task(spec, move |progress| async move {
            let count = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
            let looked = library.watched_from_nfo(&viewer, |done, all| {
                progress.report_count(count(done), count(all), "titles");
                progress.check().is_ok()
            });
            let marked = looked.await.map_err(|e| wms_core::Unfinished::Failed(e.to_string()))?;
            progress.check()?;
            core.tell(wms_core::Change::Progress { account });
            let words = wms_words::counted(
                "{count} title marked as watched",
                "{count} titles marked as watched",
                u64::try_from(marked).unwrap_or(u64::MAX),
            );
            if let Some(service) = &notify {
                let mut note = wms_notify::Note::new(wms_notify::Kind::People, words.clone());
                note.body = "From the NFO files beside your movies and episodes.".into();
                let again = wms_notify::Join::again("watched-nfo");
                if let Err(error) = service.notes().send_joined(&[account], note, "", Some(again)).await {
                    tracing::warn!(%error, "nobody was told what the NFO files said");
                }
            }
            Ok(words)
        });
        started.await.map_err(problem)?;
        Ok(().into())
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
