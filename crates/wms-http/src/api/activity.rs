// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an account did and what follows from it: watch statistics, Year in review, what to continue, what is next,
//! what is recommended, the For You feed, likes, plays and recent searches.

use jiff::{Span, ZonedDateTime};
use wms_api::{Outcome, Problem, server::ActivityApi};
use wms_library as lib;

use super::*;
use crate::{App, Caller};

fn entry(e: lib::ReviewEntry) -> ReviewEntry {
    ReviewEntry { id: e.id.map(|i| i.to_string()), name: e.name, sub: e.sub, seconds: e.seconds }
}

fn entries(list: Vec<lib::ReviewEntry>) -> Vec<ReviewEntry> {
    list.into_iter().map(entry).collect()
}

pub(super) fn count(n: Option<i32>, default: u32, most: u32) -> u32 {
    n.and_then(|n| u32::try_from(n).ok()).filter(|n| *n > 0).unwrap_or(default).min(most)
}

impl ActivityApi for App {
    async fn clear_watch_history(&self, caller: Caller) -> Outcome<()> {
        self.library.clear_watch_history(caller.viewer()?).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn get_year_in_review(&self, caller: Caller, query: GetYearInReviewQuery) -> Outcome<YearReview> {
        let year = query.year.map_or_else(|| i64::from(ZonedDateTime::now().year()), i64::from);
        let r = self.library.year_in_review(caller.viewer()?, year).await.map_err(library_problem)?;
        Ok(YearReview {
            year: i32::try_from(r.year).unwrap_or_default(),
            seconds: r.seconds,
            items: r.items,
            days: r.days,
            longest_run: r.longest_run,
            busiest_day: i32::try_from(r.busiest_day).ok().filter(|d| *d != 0),
            busiest_seconds: (r.busiest_seconds > 0.0).then_some(r.busiest_seconds),
            by_type: entries(r.by_type),
            by_month: r.by_month.to_vec(),
            top_titles: entries(r.top_titles),
            top_shows: entries(r.top_shows),
            top_artists: entries(r.top_artists),
            top_creators: entries(r.top_creators),
            top_genres: entries(r.top_genres),
            years: r.years.into_iter().filter_map(|y| i32::try_from(y).ok()).collect(),
        }
        .into())
    }

    async fn list_recommended(&self, caller: Caller, query: ListRecommendedQuery) -> Outcome<Recommended> {
        let (found, because) =
            self.library.recommended(caller.viewer()?, count(query.limit, 20, 50)).await.map_err(library_problem)?;
        Ok(Recommended { items: self.shown(&caller, found).await?, because }.into())
    }

    async fn list_continue_watching(&self, caller: Caller, query: ListContinueWatchingQuery) -> Outcome<ItemList> {
        let found = self
            .library
            .continue_watching(caller.viewer()?, count(query.limit, 20, 100))
            .await
            .map_err(library_problem)?;
        Ok(ItemList { items: self.shown(&caller, found).await? }.into())
    }

    async fn leave_continue_watching(&self, caller: Caller, item_id: String) -> Outcome<()> {
        let viewer = caller.viewer()?;
        self.library.leave_continue_watching(viewer, number(&item_id)?).await.map_err(library_problem)?;
        self.core.tell(wms_core::Change::Progress { account: viewer.account.id });
        Ok(().into())
    }

    async fn list_next_up(&self, caller: Caller, query: ListNextUpQuery) -> Outcome<ItemList> {
        let found =
            self.library.next_up(caller.viewer()?, count(query.limit, 20, 100)).await.map_err(library_problem)?;
        Ok(ItemList { items: self.shown(&caller, found).await? }.into())
    }

    async fn get_watch_stats(&self, caller: Caller, query: GetWatchStatsQuery) -> Outcome<WatchStats> {
        let viewer = caller.viewer()?;
        let everyone = query.everyone.unwrap_or(false);
        if everyone && !viewer.is_admin() {
            return Err(problem(wms_core::Error::NotAllowed("Only an administrator sees everyone's time.")));
        }
        let by = match query.by.as_deref() {
            None | Some("title") => lib::WatchBy::Title,
            Some("show") => lib::WatchBy::Show,
            Some("library") => lib::WatchBy::Library,
            Some(_) => {
                return Err(Problem::new(
                    StatusCode::BAD_REQUEST,
                    "invalid",
                    "That didn't work. Reload the page and try again.",
                )
                .detail("Count by title, show or library.")
                .field("/by"));
            }
        };
        let from_day = query
            .days
            .filter(|d| *d > 0)
            .and_then(|d| ZonedDateTime::now().date().checked_sub(Span::new().days(i64::from(d))).ok())
            .map_or(0, lib::day_number);
        let asked = lib::WatchQuery {
            account: (!everyone).then_some(viewer.account.id),
            by,
            from_day,
            library: query.library.as_deref().map(number).transpose()?,
            limit: count(query.limit, 20, 500),
        };
        let found = self.library.most_watched(viewer, asked).await.map_err(library_problem)?;
        Ok(WatchStats {
            totals: found
                .into_iter()
                .map(|t| WatchTotal {
                    id: t.id.to_string(),
                    name: t.name,
                    seconds: t.seconds,
                    people: t.people,
                    titles: t.titles,
                })
                .collect(),
        }
        .into())
    }

    async fn list_for_you(&self, caller: Caller, library_id: String, query: ListForYouQuery) -> Outcome<ForYouPage> {
        let viewer = caller.viewer()?;
        let offset = query.offset.and_then(|o| u32::try_from(o).ok()).unwrap_or(0);
        let feed = self
            .library
            .for_you(viewer, number(&library_id)?, query.vertical, count(query.limit, 12, 50), offset, query.seed)
            .await
            .map_err(library_problem)?;
        let reasons: Vec<String> = feed.cards.iter().map(|c| c.reason.clone()).collect();
        let shown = self.shown(&caller, feed.cards.into_iter().map(|c| c.item).collect()).await?;
        let cards = shown
            .into_iter()
            .zip(reasons)
            .map(|(item, reason)| ForYouCard { item, reason: (!reason.is_empty()).then_some(reason) })
            .collect();
        Ok(ForYouPage { cards, more: feed.more }.into())
    }

    async fn get_watch_next(&self, caller: Caller, item_id: String) -> Outcome<WatchNext> {
        let viewer = caller.viewer()?;
        let found = self.library.watch_after(viewer, number(&item_id)?).await.map_err(library_problem)?;
        let Some(found) = found else { return Ok(WatchNext { item: None, show: None }.into()) };
        if found.kind != lib::ItemKind::Show {
            return Ok(WatchNext { item: self.shown(&caller, vec![found]).await?.pop(), show: None }.into());
        }
        let episode = self.library.next_episode(viewer, found.id).await.map_err(library_problem)?;
        Ok(WatchNext {
            item: self.shown(&caller, episode.into_iter().collect()).await?.pop(),
            show: self.shown(&caller, vec![found]).await?.pop(),
        }
        .into())
    }

    async fn set_reaction(&self, caller: Caller, item_id: String, body: Reaction) -> Outcome<Reaction> {
        let viewer = caller.viewer()?;
        not_guest(viewer)?;
        self.library.set_reaction(viewer, number(&item_id)?, i64::from(body.value)).await.map_err(library_problem)?;
        Ok(body.into())
    }

    async fn record_view(&self, caller: Caller, item_id: String, body: ViewEvent) -> Outcome<()> {
        self.library
            .record_view(
                caller.viewer()?,
                number(&item_id)?,
                body.seconds.unwrap_or(0.0),
                body.completed.unwrap_or(false),
                body.skipped.unwrap_or(false),
            )
            .await
            .map_err(library_problem)?;
        Ok(().into())
    }

    async fn list_recent_searches(&self, caller: Caller) -> Outcome<RecentSearches> {
        Ok(RecentSearches { recent: self.library.recent_searches(caller.viewer()?).await.map_err(library_problem)? }
            .into())
    }

    async fn remember_search(&self, caller: Caller, body: RememberedSearch) -> Outcome<()> {
        self.library.note_search(caller.viewer()?, &body.q).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn forget_recent_searches(&self, caller: Caller, query: ForgetRecentSearchesQuery) -> Outcome<()> {
        self.library
            .forget_searches(caller.viewer()?, query.q.as_deref().filter(|q| !q.is_empty()))
            .await
            .map_err(library_problem)?;
        Ok(().into())
    }
}
