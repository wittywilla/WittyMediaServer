// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a title's page is about, a show's seasons and the choices of a library's filters.

use witty_screens as ws;
use wms_library::{BrowseSort, ItemKind};
use wms_screens::{Ask, Facet, Item, SourceError, Subject, Titles};

use crate::shown::Shown;
use crate::sources::collection_card;
use crate::{Answer, LibrarySources, failed};

impl LibrarySources {
    fn shown<'a>(&'a self, ask: &'a Ask) -> Shown<'a> {
        Shown { library: &self.library, core: &self.core, ask }
    }

    async fn subject_of(&self, ask: &Ask) -> Result<Subject, SourceError> {
        let param = |key: &str| ask.params.get(key).map(String::as_str).unwrap_or_default();
        let number =
            |key: &str| param(key).strip_prefix("show-").unwrap_or(param(key)).parse::<i64>().ok().filter(|n| *n > 0);
        let viewer = &ask.viewer;
        let kinds = self.shown(ask).library_kinds().await;
        let word = |library: i64| kinds.get(&library).map(|k| k.word().to_owned()).unwrap_or_default();
        let subject = |item: Item, library: i64| Subject {
            library_kind: word(library),
            media_kind: item.kind.clone(),
            item,
            library,
        };
        if !param("person").is_empty() {
            let id = number("person").ok_or(SourceError::NotFound)?;
            let p = self.library.person(viewer, id).await.map_err(failed)?;
            let item = Item {
                id: p.id.to_string(),
                kind: "person".into(),
                title: p.name,
                born: p.born,
                died: p.died,
                known_for: p.known_for,
                count: p.titles,
                route: format!("/person/{id}"),
                ..Item::default()
            };
            return Ok(subject(item, 0));
        }
        if !param("collection").is_empty() {
            let id = number("collection").ok_or(SourceError::NotFound)?;
            let c = self.library.collection(viewer, id).await.map_err(failed)?;
            let mut item = collection_card(&c);
            item.overview = c.description.clone();
            item.subtitle.clear();
            if viewer.limits.can(wms_core::Feature::Sharing) {
                item.can = vec!["share".into()];
            }
            if let Some(cover) = c.cover_id {
                item.images.insert("poster".into(), format!("/api/v2/pictures/{cover}-poster"));
            }
            return Ok(subject(item, 0));
        }
        let by_name = |kind: ItemKind, title: &str, artist: Option<&str>| {
            let library = number("library").unwrap_or(0);
            let (title, artist) = (title.to_owned(), artist.map(str::to_owned));
            async move { self.library.named(viewer, library, kind, &title, artist.as_deref()).await.map(|i| (i, library)) }
        };
        if !param("album").is_empty() {
            let (found, library) =
                by_name(ItemKind::Album, param("album"), Some(param("artist"))).await.map_err(failed)?;
            let first = self
                .library
                .browse(
                    viewer,
                    wms_library::Browse {
                        parent: Some(found.id),
                        kinds: vec![ItemKind::Track],
                        sort: BrowseSort::Number,
                        limit: 1,
                        ..Default::default()
                    },
                )
                .await
                .map_err(failed)?;
            let mut item = self.shown(ask).item(found).await.map_err(failed)?;
            // Play starts at the first song; the album page plays on from there.
            if let Some(first) = first.items.first().filter(|_| item.play_id.is_empty()) {
                item.play_id = first.id.to_string();
                item.can = vec!["play".into()];
                if self.shown(ask).no_play().await {
                    crate::shown::unplayable(&mut item);
                }
            }
            return Ok(subject(item, library));
        }
        if !param("artist").is_empty()
            && param("item").is_empty()
            && param("show").is_empty()
            && param("collection").is_empty()
        {
            let (found, library) = by_name(ItemKind::Artist, param("artist"), None).await.map_err(failed)?;
            let first = self
                .library
                .browse(
                    viewer,
                    wms_library::Browse {
                        library: Some(library),
                        kinds: vec![ItemKind::Track],
                        artist: Some(found.title.clone()),
                        limit: 1,
                        ..Default::default()
                    },
                )
                .await
                .map_err(failed)?;
            let mut item = self.shown(ask).item(found).await.map_err(failed)?;
            if let Some(first) = first.items.first() {
                item.play_id = first.id.to_string();
                item.can = vec!["play".into()];
                if self.shown(ask).no_play().await {
                    crate::shown::unplayable(&mut item);
                }
            }
            return Ok(subject(item, library));
        }
        let id = if param("item").is_empty() { number("show") } else { number("item") }.ok_or(SourceError::NotFound)?;
        let found = self.library.item(viewer, id).await.map_err(failed)?;
        let library = found.library_id;
        let is_show = found.kind == ItemKind::Show;
        let mut item = self.shown(ask).item(found).await.map_err(failed)?;
        if is_show {
            // Play starts the next episode to watch, or the first.
            let (episodes, _) = self.library.season_episodes(viewer, id, None, 0, 500).await.map_err(failed)?;
            let ids: Vec<i64> = episodes.items.iter().map(|e| e.id).collect();
            let kept = self.library.progress_of(viewer, &ids).await.map_err(failed)?;
            let next =
                episodes.items.iter().find(|e| !kept.get(&e.id).is_some_and(|p| p.watched)).or(episodes.items.first());
            if let Some(next) = next {
                item.next_id = next.id.to_string();
                item.can.insert(0, "play".into());
                if self.shown(ask).no_play().await {
                    crate::shown::unplayable(&mut item);
                }
            }
        }
        Ok(subject(item, library))
    }

    async fn seasons_of(&self, ask: &Ask, show: String) -> Result<Vec<Item>, SourceError> {
        let id: i64 = show.strip_prefix("show-").unwrap_or(&show).parse().map_err(|_| SourceError::NotFound)?;
        let rows = match self.library.seasons(&ask.viewer, id).await {
            Ok(rows) => rows,
            // A show that isn't theirs to see has no seasons for them.
            Err(wms_library::Error::NotFound) => return Ok(Vec::new()),
            Err(e) => return Err(failed(e)),
        };
        Ok(rows
            .into_iter()
            .map(|s| {
                let title = match (s.title.is_empty(), s.number) {
                    (false, _) => s.title.clone(),
                    (true, 0) => "Specials".to_owned(),
                    (true, n) => format!("Season {n}"),
                };
                Item {
                    id: format!("season-{}", s.number),
                    kind: "season".into(),
                    season: s.number,
                    title,
                    count: s.episodes,
                    unwatched: s.unwatched,
                    ..Item::default()
                }
            })
            .collect())
    }

    async fn facets_of(&self, ask: &Ask, library: String, fields: Vec<String>) -> Result<Vec<Facet>, SourceError> {
        let option = |value: &str, label: &str| ws::EnumOption { value: value.into(), label: label.into() };
        let min_rating = Facet {
            id: "minRating".into(),
            label: "Score".into(),
            options: [9, 8, 7, 6, 5].iter().map(|n| option(&n.to_string(), &format!("{n}+"))).collect(),
        };
        let year_now = i64::from(jiff::Zoned::now().year());
        if library.is_empty() {
            // A page that isn't a library's: years back from this one, and a score.
            return Ok(fields
                .iter()
                .filter_map(|f| match f.as_str() {
                    "year" => Some(Facet {
                        id: "year".into(),
                        label: "Year".into(),
                        options: (0..60)
                            .map(|n| year_now - n)
                            .map(|y| option(&y.to_string(), &y.to_string()))
                            .collect(),
                    }),
                    "minRating" => Some(min_rating.clone()),
                    _ => None,
                })
                .collect());
        }
        let Ok(id) = library.parse::<i64>() else { return Ok(Vec::new()) };
        let kinds = self.shown(ask).library_kinds().await;
        let Some(kind) = kinds.get(&id) else { return Ok(Vec::new()) };
        let found = self.library.facets(&ask.viewer, id).await.map_err(failed)?;
        let list = |values: &[String], most: usize| -> Vec<ws::EnumOption> {
            values.iter().take(most).map(|v| option(v, v)).collect()
        };
        let mut out = Vec::new();
        for field in &fields {
            let facet =
                |label: &str, options: Vec<ws::EnumOption>| Facet { id: field.clone(), label: label.into(), options };
            match field.as_str() {
                "genre" => out.push(facet("Genre", list(&found.genres, 60))),
                "decade" => out.push(facet(
                    "Decade",
                    found.decades.iter().take(20).map(|d| option(&d.to_string(), &format!("{d}s"))).collect(),
                )),
                "year" => out.push(facet(
                    "Year",
                    found.years.iter().take(80).map(|y| option(&y.to_string(), &y.to_string())).collect(),
                )),
                "content" => out.push(facet("Rating", list(&found.contents, 30))),
                "resolution" => out.push(facet("Resolution", list(&found.resolutions, 8))),
                "studio" => out.push(facet("Studio", list(&found.studios, 60))),
                "network" => out.push(facet("Network", list(&found.networks, 60))),
                "tag" => out.push(facet("Tag", list(&found.tags, 60))),
                "reading" if kind.word() == "books" => out.push(facet(
                    "Reading",
                    vec![option("reading", "Reading"), option("finished", "Finished"), option("unread", "Not started")],
                )),
                "format" if kind.word() == "books" => {
                    out.push(facet(
                        "Format",
                        vec![option("epub", "Books"), option("pdf", "PDFs"), option("cbz", "Comics")],
                    ));
                }
                "minRating" => out.push(min_rating.clone()),
                "watched" => out.push(facet("Watched", vec![option("no", "Unwatched"), option("yes", "Watched")])),
                _ => {}
            }
        }
        Ok(out.into_iter().filter(|f| !f.options.is_empty()).collect())
    }
}

impl Titles for LibrarySources {
    fn subject<'a>(&'a self, ask: &'a Ask) -> Answer<'a, Subject> {
        Box::pin(self.subject_of(ask))
    }

    fn seasons<'a>(&'a self, ask: &'a Ask, show: String) -> Answer<'a, Vec<Item>> {
        Box::pin(self.seasons_of(ask, show))
    }

    fn facets<'a>(&'a self, ask: &'a Ask, library: String, fields: Vec<String>) -> Answer<'a, Vec<Facet>> {
        Box::pin(self.facets_of(ask, library, fields))
    }
}
