// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Creators of short videos, channel videos and music videos.

use axum::response::{IntoResponse, Response};
use http::header;
use wms_api::{Outcome, Problem, server::CreatorsApi};
use wms_library as lib;

use super::*;
use crate::{App, Caller};

fn creator(c: lib::Creator) -> Creator {
    let text = |t: String| (!t.is_empty()).then_some(t);
    Creator {
        id: c.id.to_string(),
        library_id: c.library_id.to_string(),
        name: c.name,
        handle: text(c.handle),
        description: text(c.description),
        platform: text(c.platform),
        url: text(c.url),
        has_avatar: c.has_avatar,
        has_banner: c.has_banner,
        videos: c.videos,
        subscribed: c.subscribed,
        subscribers: c.subscribers,
        latest: text(c.latest),
        updated_at: when(c.updated_at),
    }
}

/// How a picture file is told to a browser, from its name.
fn image_type(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

impl CreatorsApi for App {
    async fn list_creators(&self, caller: Caller, query: ListCreatorsQuery) -> Outcome<CreatorList> {
        let query = lib::CreatorQuery {
            library: query.library.as_deref().map(number).transpose()?,
            search: query.search,
            subscribed: query.subscribed.unwrap_or(false),
        };
        let found = self.library.creators(caller.viewer()?, query).await.map_err(library_problem)?;
        Ok(CreatorList { creators: found.into_iter().map(creator).collect() }.into())
    }

    async fn get_creator(&self, caller: Caller, creator_id: String) -> Outcome<CreatorPage> {
        let (found, playlists) =
            self.library.creator(caller.viewer()?, number(&creator_id)?).await.map_err(library_problem)?;
        Ok(CreatorPage {
            creator: creator(found),
            playlists: playlists
                .into_iter()
                .map(|p| CreatorPlaylist { name: p.name, count: p.count, cover_id: p.cover_id.to_string() })
                .collect(),
        }
        .into())
    }

    async fn update_creator(&self, caller: Caller, creator_id: String, body: CreatorChange) -> Outcome<Creator> {
        let change = lib::CreatorChange {
            name: body.name,
            handle: body.handle,
            description: body.description,
            platform: body.platform,
            url: body.url,
        };
        let changed = self
            .library
            .update_creator(caller.viewer()?, number(&creator_id)?, change)
            .await
            .map_err(library_problem)?;
        Ok(creator(changed).into())
    }

    async fn get_creator_art(&self, caller: Caller, creator_id: String, kind: String) -> Outcome<Response> {
        let none = || Problem::new(StatusCode::NOT_FOUND, "not_found", "There's no picture").detail("It has none.");
        let banner = match kind.as_str() {
            "avatar" => false,
            "banner" => true,
            _ => return Err(none()),
        };
        let id = number(&creator_id).map_err(|_| none())?;
        let path =
            self.library.creator_art(caller.viewer()?, id, banner).await.map_err(|_| none())?.ok_or_else(none)?;
        let content_type = image_type(&path).ok_or_else(none)?;
        let bytes = tokio::fs::read(&path).await.map_err(|_| none())?;
        let mut response = bytes.into_response();
        let headers = response.headers_mut();
        headers.insert(header::CONTENT_TYPE, http::HeaderValue::from_static(content_type));
        headers.insert(header::CACHE_CONTROL, http::HeaderValue::from_static("private, max-age=300"));
        Ok(response.into())
    }

    async fn subscribe_to_creator(
        &self,
        caller: Caller,
        creator_id: String,
        body: SubscribeInput,
    ) -> Outcome<Subscription> {
        let viewer = caller.viewer()?;
        not_guest(viewer)?;
        let on = body.on.unwrap_or(true);
        self.library.subscribe(viewer, number(&creator_id)?, on).await.map_err(library_problem)?;
        Ok(Subscription { subscribed: on }.into())
    }
}
