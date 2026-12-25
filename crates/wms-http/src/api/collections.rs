// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Collections, smart playlists and Watch later. What a person sees of them goes through their limits, in the library.

use wms_api::{Outcome, Problem, server::CollectionsApi};
use wms_library as lib;

use super::*;
use crate::{App, Caller};

/// A title from the words of an address or a body: a number, or `show-` and a number.
pub(super) fn title(text: &str) -> Result<i64, Problem> {
    let bad = || {
        Problem::new(StatusCode::BAD_REQUEST, "invalid", "That didn't work. Reload the page and try again.")
            .detail("A title is a number, or show- and a number.")
            .field("/items")
    };
    text.strip_prefix("show-").unwrap_or(text).parse().ok().filter(|n: &i64| *n > 0).ok_or_else(bad)
}

/// The titles of a body, each once, in order. One to 2000 of them.
fn titles(body: CollectionTitles) -> Result<Vec<i64>, Problem> {
    let mut out = Vec::new();
    for text in body.items.iter().chain(&body.shows).flatten() {
        let id = title(text)?;
        if !out.contains(&id) {
            out.push(id);
        }
    }
    if out.is_empty() || out.len() > lib::MAX_BATCH {
        return Err(Problem::new(
            StatusCode::BAD_REQUEST,
            "invalid",
            "That didn't work. Reload the page and try again.",
        )
        .detail("Name 1 to 2000 titles.")
        .field("/items"));
    }
    Ok(out)
}

fn rule_in(r: CollectionRule) -> lib::CollectionRule {
    lib::CollectionRule {
        libraries: r.libraries.unwrap_or_default(),
        library_types: r.library_types.unwrap_or_default(),
        genres: r.genres.unwrap_or_default(),
        tags: r.tags.unwrap_or_default(),
        series: r.series.unwrap_or_default(),
        director: r.director.unwrap_or_default(),
        search: r.search.unwrap_or_default(),
        artist: r.artist.unwrap_or_default(),
        year_from: r.year_from.map_or(0, i64::from),
        year_to: r.year_to.map_or(0, i64::from),
        rating_min: r.rating_min.unwrap_or_default(),
        runtime_min_sec: r.runtime_min_sec.unwrap_or_default(),
        runtime_max_sec: r.runtime_max_sec.unwrap_or_default(),
        watched: r.watched.unwrap_or_default(),
        liked: r.liked.unwrap_or_default(),
        added_within_days: r.added_within_days.map_or(0, i64::from),
        sort: r.sort.unwrap_or_default(),
        desc: r.desc.unwrap_or_default(),
        limit: r.limit.map_or(0, i64::from),
        episodes: r.episodes.unwrap_or_default(),
    }
}

fn rule_out(r: lib::CollectionRule) -> CollectionRule {
    let text = |t: String| (!t.is_empty()).then_some(t);
    fn list<T>(l: Vec<T>) -> Option<Vec<T>> {
        (!l.is_empty()).then_some(l)
    }
    let number = |n: i64| i32::try_from(n).ok().filter(|n| *n != 0);
    let float = |f: f64| (f != 0.0).then_some(f);
    CollectionRule {
        libraries: list(r.libraries),
        library_types: list(r.library_types),
        genres: list(r.genres),
        tags: list(r.tags),
        series: text(r.series),
        director: text(r.director),
        search: text(r.search),
        artist: text(r.artist),
        year_from: number(r.year_from),
        year_to: number(r.year_to),
        rating_min: float(r.rating_min),
        runtime_min_sec: float(r.runtime_min_sec),
        runtime_max_sec: float(r.runtime_max_sec),
        watched: text(r.watched),
        liked: r.liked.then_some(true),
        added_within_days: number(r.added_within_days),
        sort: text(r.sort),
        desc: r.desc.then_some(true),
        limit: number(r.limit),
        episodes: r.episodes.then_some(true),
    }
}

fn collection(mine: i64, c: lib::Collection) -> Collection {
    Collection {
        id: c.id.to_string(),
        owner_id: c.owner_id.to_string(),
        mine: c.owner_id == mine,
        owner: c.owner,
        name: c.name,
        description: c.description,
        kind: match c.kind {
            lib::CollectionKind::Manual => CollectionKind::Manual,
            lib::CollectionKind::Smart => CollectionKind::Smart,
        },
        rule: c.rule.map(rule_out),
        shared: c.shared,
        system: c.system,
        count: c.count,
        cover_id: c.cover_id.map(|id| id.to_string()),
        updated_at: when(c.updated_at),
    }
}

fn proposal(p: lib::CollectionProposal) -> CollectionProposal {
    CollectionProposal {
        key: p.key,
        kind: match p.kind {
            lib::ProposalKind::Series => CollectionProposalKind::Series,
            lib::ProposalKind::Director => CollectionProposalKind::Director,
            lib::ProposalKind::Season => CollectionProposalKind::Season,
        },
        name: p.name,
        count: p.count,
        movies: p
            .movies
            .into_iter()
            .map(|m| ProposedMovie {
                id: m.id.to_string(),
                title: m.title,
                year: m.year.and_then(|y| i32::try_from(y).ok()),
                poster_id: m.poster.then(|| format!("{}-poster", m.id)),
            })
            .collect(),
    }
}

impl CollectionsApi for App {
    async fn list_collection_proposals(&self, caller: Caller) -> Outcome<CollectionProposals> {
        let found = self.library.collection_proposals(caller.viewer()?).await.map_err(library_problem)?;
        Ok(CollectionProposals { proposals: found.into_iter().map(proposal).collect() }.into())
    }

    async fn make_proposed_collection(&self, caller: Caller, body: CollectionProposalAnswer) -> Outcome<Collection> {
        let viewer = caller.viewer()?;
        let made = self.library.make_proposed_collection(viewer, &body.key).await.map_err(library_problem)?;
        Ok(collection(viewer.account.id, made).into())
    }

    async fn dismiss_collection_proposal(&self, caller: Caller, body: CollectionProposalAnswer) -> Outcome<()> {
        self.library.dismiss_collection_proposal(caller.viewer()?, &body.key).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn list_collections(&self, caller: Caller) -> Outcome<CollectionList> {
        let viewer = caller.viewer()?;
        let found = self.library.collections(viewer).await.map_err(library_problem)?;
        Ok(CollectionList { collections: found.into_iter().map(|c| collection(viewer.account.id, c)).collect() }.into())
    }

    async fn create_collection(&self, caller: Caller, body: CollectionInput) -> Outcome<Collection> {
        let viewer = caller.viewer()?;
        let new = lib::NewCollection {
            name: body.name,
            description: body.description.unwrap_or_default(),
            kind: if body.kind == Some(CollectionKind::Smart) {
                lib::CollectionKind::Smart
            } else {
                lib::CollectionKind::Manual
            },
            shared: body.shared.unwrap_or(false),
            rule: body.rule.map(rule_in),
        };
        let made = self.library.create_collection(viewer, new).await.map_err(library_problem)?;
        Ok(collection(viewer.account.id, made).into())
    }

    async fn get_next_in_collection(
        &self,
        caller: Caller,
        collection_id: String,
        query: GetNextInCollectionQuery,
    ) -> Outcome<NextInCollection> {
        let viewer = caller.viewer()?;
        let after = title(&query.after)?;
        let next =
            self.library.next_in_collection(viewer, number(&collection_id)?, after).await.map_err(library_problem)?;
        Ok(NextInCollection { next_id: next.map(|id| id.to_string()) }.into())
    }

    async fn list_collections_holding(
        &self,
        caller: Caller,
        query: ListCollectionsHoldingQuery,
    ) -> Outcome<CollectionIds> {
        let viewer = caller.viewer()?;
        let ids = [query.item, query.show]
            .into_iter()
            .flatten()
            .filter(|t| !t.is_empty())
            .map(|t| title(&t))
            .collect::<Result<Vec<_>, _>>()?;
        let found = self.library.collections_holding(viewer, &ids).await.map_err(library_problem)?;
        Ok(CollectionIds { ids: found.into_iter().map(|id| id.to_string()).collect() }.into())
    }

    async fn preview_collection_rule(
        &self,
        caller: Caller,
        body: CollectionPreviewInput,
    ) -> Outcome<CollectionPreview> {
        let (found, count) =
            self.library.preview_rule(caller.viewer()?, rule_in(body.rule)).await.map_err(library_problem)?;
        Ok(CollectionPreview { items: self.shown(&caller, found).await?, count }.into())
    }

    async fn add_to_watch_later(&self, caller: Caller, body: CollectionTitles) -> Outcome<CollectionAdded> {
        let viewer = caller.viewer()?;
        not_guest(viewer)?;
        let (list, added) = self.library.add_to_watch_later(viewer, &titles(body)?).await.map_err(library_problem)?;
        Ok(CollectionAdded { added, collection_id: list.to_string() }.into())
    }

    async fn remove_from_watch_later(&self, caller: Caller, body: CollectionTitles) -> Outcome<()> {
        let viewer = caller.viewer()?;
        not_guest(viewer)?;
        self.library.remove_from_watch_later(viewer, &titles(body)?).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn get_collection(
        &self,
        caller: Caller,
        collection_id: String,
        query: GetCollectionQuery,
    ) -> Outcome<CollectionContents> {
        let viewer = caller.viewer()?;
        let id = number(&collection_id)?;
        let limit = query.limit.and_then(|l| u32::try_from(l).ok()).filter(|l| *l > 0).unwrap_or(100).min(200);
        let offset = query.offset.and_then(|o| u32::try_from(o).ok()).unwrap_or(0);
        let found = self.library.collection(viewer, id).await.map_err(library_problem)?;
        let page = self.library.collection_items(viewer, id, limit, offset).await.map_err(library_problem)?;
        let more = page.len() == limit as usize;
        Ok(CollectionContents {
            collection: collection(viewer.account.id, found),
            items: self.shown(&caller, page).await?,
            more,
        }
        .into())
    }

    async fn update_collection(
        &self,
        caller: Caller,
        collection_id: String,
        body: CollectionChange,
    ) -> Outcome<Collection> {
        let viewer = caller.viewer()?;
        let change = lib::CollectionChange {
            name: body.name,
            description: body.description,
            shared: body.shared,
            rule: body.rule.map(rule_in),
        };
        let changed =
            self.library.update_collection(viewer, number(&collection_id)?, change).await.map_err(library_problem)?;
        Ok(collection(viewer.account.id, changed).into())
    }

    async fn delete_collection(&self, caller: Caller, collection_id: String) -> Outcome<()> {
        self.library.delete_collection(caller.viewer()?, number(&collection_id)?).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn add_to_collection(
        &self,
        caller: Caller,
        collection_id: String,
        body: CollectionTitles,
    ) -> Outcome<CollectionAdded> {
        let id = number(&collection_id)?;
        let added =
            self.library.add_to_collection(caller.viewer()?, id, &titles(body)?).await.map_err(library_problem)?;
        Ok(CollectionAdded { added, collection_id: id.to_string() }.into())
    }

    async fn list_titles_held(&self, caller: Caller, collection_id: String, body: TitlesAsked) -> Outcome<TitlesHeld> {
        let id = number(&collection_id)?;
        let asked: Vec<i64> = body.items.iter().filter_map(|t| title(t).ok()).collect();
        let held = self.library.held_by_collection(caller.viewer()?, id, &asked).await.map_err(library_problem)?;
        Ok(TitlesHeld { items: held.into_iter().map(|id| id.to_string()).collect() }.into())
    }

    async fn order_collection(&self, caller: Caller, collection_id: String, body: CollectionTitles) -> Outcome<()> {
        let (id, titles) = (number(&collection_id)?, titles(body)?);
        self.library.order_collection(caller.viewer()?, id, &titles).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn export_collection(&self, caller: Caller, collection_id: String) -> Outcome<CollectionFile> {
        let taken = self.library.list_to_take(caller.viewer()?, number(&collection_id)?).await;
        let (list, titles) = taken.map_err(library_problem)?;
        Ok(CollectionFile {
            format: CollectionFormat::WittyList1,
            name: list.name,
            description: Some(list.description).filter(|d| !d.is_empty()),
            titles: titles.into_iter().map(super::history::written).collect(),
        }
        .into())
    }

    async fn import_collection(&self, caller: Caller, body: CollectionFile) -> Outcome<CollectionRead> {
        let viewer = caller.viewer()?;
        let titles: Vec<lib::Kept> = body.titles.into_iter().map(super::history::read_in).collect();
        let names: Vec<String> = titles.iter().map(super::history::named).collect();
        let description = body.description.unwrap_or_default();
        let made = self.library.take_list_in(viewer, &body.name, &description, titles).await;
        let (made, came) = made.map_err(library_problem)?;
        Ok(CollectionRead {
            collection: made.map(|c| collection(viewer.account.id, c)),
            read: super::history::read(&came, &names),
        }
        .into())
    }

    async fn remove_from_collection(
        &self,
        caller: Caller,
        collection_id: String,
        body: CollectionTitles,
    ) -> Outcome<()> {
        self.library
            .remove_from_collection(caller.viewer()?, number(&collection_id)?, &titles(body)?)
            .await
            .map_err(library_problem)?;
        Ok(().into())
    }
}
