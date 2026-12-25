// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Browsing by any filter, what there is to filter by, a library's shelves, and arranging its categories.

use wms_api::{Outcome, Problem, server::BrowseApi};
use wms_library as lib;
use wms_pictures::logos::LogoRef;

use super::*;
use crate::api::not_a_letter;
use crate::{App, Caller};

fn values(all: Vec<lib::Facet>) -> Vec<BrowseValue> {
    all.into_iter().map(|f| BrowseValue { value: f.value, label: f.label, count: f.count }).collect()
}

fn category(c: lib::Category) -> Category {
    Category {
        key: c.key,
        name: c.name,
        count: c.count,
        hidden: c.hidden,
        position: c.position,
        merged: c.merged,
        pictures: c.pictures,
    }
}

fn library_of(id: Option<&str>) -> Result<Option<i64>, Problem> {
    id.map(number).transpose()
}

fn order(sort: Option<BrowseOrder>) -> lib::BrowseSort {
    match sort {
        Some(BrowseOrder::Added) => lib::BrowseSort::Added,
        Some(BrowseOrder::Newest) => lib::BrowseSort::Newest,
        Some(BrowseOrder::Oldest) => lib::BrowseSort::Oldest,
        Some(BrowseOrder::Rating) => lib::BrowseSort::Rating,
        Some(BrowseOrder::Quality) => lib::BrowseSort::Quality,
        Some(BrowseOrder::Shuffle) => lib::BrowseSort::Shuffle,
        Some(BrowseOrder::Relevance) => lib::BrowseSort::Relevance,
        Some(BrowseOrder::Title | BrowseOrder::Unknown) | None => lib::BrowseSort::Title,
    }
}

/// The kinds of title asked for, and which discs of them. Nothing when the two can't both be.
fn kinds_of(
    titles: Option<BrowseTitles>,
    holds: Option<BrowseDisc>,
) -> Option<(Vec<lib::ItemKind>, Option<lib::OnDisc>)> {
    use lib::{ItemKind as K, OnDisc};
    let films = vec![K::Movie, K::Video];
    let on = match titles {
        Some(BrowseTitles::Video) => Some(OnDisc::No),
        Some(BrowseTitles::Dvd) => Some(OnDisc::Dvd),
        Some(BrowseTitles::Bluray) => Some(OnDisc::Bluray),
        Some(BrowseTitles::Disc) => Some(OnDisc::Any),
        Some(BrowseTitles::Show | BrowseTitles::Unknown) | None => None,
    };
    let Some(holds) = holds else {
        return Some(match titles {
            None | Some(BrowseTitles::Unknown) => (vec![K::Movie, K::Video, K::Show], None),
            Some(BrowseTitles::Show) => (vec![K::Show], None),
            Some(BrowseTitles::Disc) => (vec![K::Movie, K::Video, K::Track], on),
            Some(_) => (films, on),
        });
    };
    if on == Some(OnDisc::No) || (titles == Some(BrowseTitles::Show) && holds != BrowseDisc::Tv) {
        return None;
    }
    let kinds = match holds {
        BrowseDisc::Movie => films,
        BrowseDisc::Tv => vec![K::Show],
        BrowseDisc::Music => vec![K::Track],
        BrowseDisc::Unknown => return None,
    };
    Some((kinds, on.or(Some(OnDisc::Any))))
}

impl App {
    /// Brands with their logos, as far as they are known: asking here never looks for one.
    async fn with_logos(&self, kind: &str, brands: Vec<lib::Facet>) -> Result<Vec<Brand>, Problem> {
        let refs: Vec<LogoRef> =
            brands.iter().map(|b| LogoRef { kind: kind.to_owned(), name: b.value.clone() }).collect();
        let mut logos: std::collections::HashMap<String, Logo> = self
            .logos
            .lookup(&refs, false)
            .await
            .map_err(|e| Problem::internal(&e))?
            .into_iter()
            .map(|g| (g.name.clone(), logos::logo_of(g)))
            .collect();
        Ok(brands.into_iter().map(|b| Brand { logo: logos.remove(&b.value), name: b.value, count: b.count }).collect())
    }

    async fn category_list(&self, caller: &Caller, library: i64) -> Outcome<CategoryList> {
        let found = self.library.categories(caller.viewer()?, library, true).await.map_err(library_problem)?;
        Ok(CategoryList { categories: found.into_iter().map(category).collect() }.into())
    }
}

impl BrowseApi for App {
    async fn browse_titles(&self, caller: Caller, q: BrowseTitlesQuery) -> Outcome<BrowsePage> {
        let viewer = caller.viewer()?;
        let library = library_of(q.library.as_deref())?;
        if library.is_some_and(|l| !viewer.limits.allows_library(l)) {
            return Err(Problem::not_found());
        }
        let ids_only = matches!(q.fields, Some(BrowseFields::Ids));
        let Some((kinds, on_disc)) = kinds_of(q.titles, q.disc) else {
            let offset = q.starts_at.map(|_| 0);
            return Ok(BrowsePage { items: Vec::new(), total: 0, offset, ids: ids_only.then(Vec::new) }.into());
        };
        let some = |text: Option<String>| text.filter(|t| !t.trim().is_empty());
        let pictured = some(q.pictured);
        let kinds = if pictured.is_some() { vec![lib::ItemKind::Photo] } else { kinds };
        let sort = if pictured.is_some() && q.sort.is_none() { lib::BrowseSort::Taken } else { order(q.sort) };
        let mut query = lib::Browse {
            library,
            kinds,
            on_disc,
            search: some(q.search),
            genre: some(q.genre),
            studio: some(q.studio),
            network: some(q.network),
            year: q.year.map(i64::from),
            decade: q.decade.map(i64::from),
            within: q.within.map(i64::from),
            content: some(q.content),
            min_rating: q.min_rating.filter(|r| *r > 0.0),
            resolution: some(q.resolution),
            audio: some(q.audio),
            subtitles: some(q.subtitles),
            audio_format: some(q.audio_format),
            tag: some(q.tag),
            edition: some(q.edition),
            film_series: some(q.series),
            watched: q.watched,
            service: some(q.service),
            person: q.person.as_deref().map(number).transpose()?,
            pictured,
            sort,
            descending: q.reverse.unwrap_or(false),
            seed: q.seed.map_or(1, i64::from),
            limit: q.limit.and_then(|l| usize::try_from(l).ok()).unwrap_or(120),
            offset: q.offset.and_then(|o| usize::try_from(o).ok()).unwrap_or(0),
            ..Default::default()
        };
        let mut began = None;
        if let Some(text) = &q.starts_at {
            let letter = lib::Letter::parse(text).ok_or_else(not_a_letter)?;
            query.offset = self.library.starts_at(viewer, query.clone(), letter).await.map_err(library_problem)?;
            began = Some(i64::try_from(query.offset).unwrap_or(i64::MAX));
        }
        if ids_only {
            let (found, total) = self.library.browse_ids(viewer, query).await.map_err(library_problem)?;
            return Ok(BrowsePage {
                items: Vec::new(),
                total: i64::try_from(total).unwrap_or(i64::MAX),
                offset: began,
                ids: Some(found.into_iter().map(|id| id.to_string()).collect()),
            }
            .into());
        }
        let found = self.library.browse(viewer, query).await.map_err(library_problem)?;
        let told = self.told_modules(viewer);
        let ids: Vec<i64> = found.items.iter().map(|i| i.id).collect();
        let mut kept = self.library.progress_of(viewer, &ids).await.map_err(library_problem)?;
        let secret = self.spoilers(viewer, &found.items).await;
        let items = found
            .items
            .into_iter()
            .map(|i| {
                let started = kept.remove(&i.id).map(items::progress);
                items::item(items::untold(i, started.as_ref(), secret), started, told.as_deref())
            })
            .collect();
        let total = i64::try_from(found.total).unwrap_or(i64::MAX);
        Ok(BrowsePage { items, total, offset: began, ids: None }.into())
    }

    async fn get_browse_filters(&self, caller: Caller, q: GetBrowseFiltersQuery) -> Outcome<BrowseFilters> {
        let library = library_of(q.library.as_deref())?;
        let f = self.library.facets(caller.viewer()?, library).await.map_err(library_problem)?;
        Ok(BrowseFilters {
            genres: values(f.genres),
            studios: values(f.studios),
            networks: values(f.networks),
            decades: values(f.decades),
            years: values(f.years),
            content: values(f.contents),
            resolutions: values(f.resolutions),
            audio: values(f.audio),
            subtitles: values(f.subtitles),
            audio_formats: values(f.audio_formats),
            tags: values(f.tags),
            editions: values(f.editions),
            series: values(f.series),
            titles: values(f.kinds),
            services: values(f.services),
        }
        .into())
    }

    async fn get_browse_shelves(&self, caller: Caller, q: GetBrowseShelvesQuery) -> Outcome<BrowseShelves> {
        let viewer = caller.viewer()?;
        let hidden = q.hidden.unwrap_or(false) && viewer.is_admin();
        let library = library_of(q.library.as_deref())?;
        let s = self.library.shelves(viewer, library, hidden).await.map_err(library_problem)?;
        Ok(BrowseShelves {
            categories: s.categories.into_iter().map(category).collect(),
            studios: self.with_logos("studio", s.studios).await?,
            networks: self.with_logos("network", s.networks).await?,
            collections: s
                .collections
                .into_iter()
                .map(|c| ShelfCollection {
                    id: c.collection.map(|id| id.to_string()),
                    name: c.name,
                    count: c.count,
                    picture: c.picture,
                })
                .collect(),
            services: values(s.services),
        }
        .into())
    }

    async fn list_brands(&self, caller: Caller, q: ListBrandsQuery) -> Outcome<BrandList> {
        let networks = q.kind == BrandKind::Network;
        let library = library_of(q.library.as_deref())?;
        let found = self.library.brands(caller.viewer()?, networks, library).await.map_err(library_problem)?;
        let brands = self.with_logos(if networks { "network" } else { "studio" }, found).await?;
        Ok(BrandList { brands }.into())
    }

    async fn arrange_categories(
        &self,
        caller: Caller,
        library_id: String,
        body: CategoryArrangement,
    ) -> Outcome<CategoryList> {
        let library = number(&library_id)?;
        let mut changes = Vec::new();
        for c in body.changes.unwrap_or_default() {
            let art_item = match c.picture_item.as_deref() {
                None => None,
                Some("") => Some(0),
                Some(id) => Some(number(id)?),
            };
            changes.push(lib::CategoryChange {
                key: c.key,
                name: c.name,
                hidden: c.hidden,
                merge_into: c.merge_into,
                art_item,
            });
        }
        let order = body.order.unwrap_or_default();
        self.library.change_categories(library, changes, order).await.map_err(library_problem)?;
        self.core.tell(wms_core::Change::Items { library });
        self.category_list(&caller, library).await
    }

    async fn reset_categories(&self, caller: Caller, library_id: String) -> Outcome<CategoryList> {
        let library = number(&library_id)?;
        self.library.reset_categories(library).await.map_err(library_problem)?;
        self.core.tell(wms_core::Change::Items { library });
        self.category_list(&caller, library).await
    }
}
