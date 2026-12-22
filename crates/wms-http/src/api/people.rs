// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The cast and crew: searching, a person's page and their picture.

use axum::response::Response;
use http::StatusCode;
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::PeopleApi};
use wms_library as library;

use super::{music_browse::picture, number};
use crate::{App, Caller};

/// Nobody the viewer may know of, said the same for someone who isn't there at all.
fn not_found(error: library::Error, words: &str) -> Problem {
    match error {
        library::Error::NotFound => Problem::new(StatusCode::NOT_FOUND, "not_found", words),
        other => super::library_problem(other),
    }
}

fn kind(k: library::ItemKind) -> ItemKind {
    serde_json::from_value(k.word().into()).unwrap_or(ItemKind::Video)
}

fn title(t: library::PersonTitle) -> PersonCredit {
    PersonCredit {
        item_id: t.id.to_string(),
        kind: kind(t.kind),
        title: t.title,
        year: t.year.and_then(|y| i32::try_from(y).ok()),
        character: t.character,
        job: t.job,
        episodes: t.episodes,
        guest: t.guest,
        pictures: t.has_picture.then(|| Pictures {
            poster: Some(format!("{}-poster", t.id)),
            backdrop: None,
            logo: None,
            thumbnail: None,
        }),
    }
}

impl PeopleApi for App {
    async fn search_people(&self, caller: Caller, query: SearchPeopleQuery) -> Outcome<PeopleList> {
        let limit = query.limit.and_then(|n| u32::try_from(n).ok()).unwrap_or(20);
        let text = query.search.unwrap_or_default();
        let found = self
            .browsing()?
            .library
            .search_people(caller.viewer()?, text, limit)
            .await
            .map_err(super::library_problem)?;
        let items = found
            .into_iter()
            .map(|p| PeopleMatch { id: p.id.to_string(), name: p.name, has_photo: p.has_photo, titles: p.titles })
            .collect();
        Ok(PeopleList { items }.into())
    }

    async fn get_person(&self, caller: Caller, person_id: String) -> Outcome<PersonDetail> {
        let library = &self.browsing()?.library;
        let page = library
            .person_page(caller.viewer()?, number(&person_id)?)
            .await
            .map_err(|e| not_found(e, "person not found"))?;
        let p = page.person;
        Ok(PersonDetail {
            id: p.id.to_string(),
            name: p.name,
            sort_name: p.sort_name,
            has_photo: p.has_photo,
            birthday: p.birthday,
            deathday: p.deathday,
            birthplace: p.birthplace,
            biography: p.biography,
            known_for: p.known_for,
            ids: p.ids.into_iter().map(|(service, id)| PersonServiceId { service, id }).collect(),
            filmography: page
                .filmography
                .into_iter()
                .map(|g| PersonPart { part: g.part, titles: g.titles.into_iter().map(title).collect() })
                .collect(),
        }
        .into())
    }

    async fn get_person_photo(&self, caller: Caller, person_id: String) -> Outcome<Response> {
        let (browse, id) = (self.browsing()?, number(&person_id)?);
        let found = browse.library.person_photo(caller.viewer()?, id, &browse.online).await;
        Ok(picture(found.map_err(|e| not_found(e, "no photo"))?).into())
    }
}
