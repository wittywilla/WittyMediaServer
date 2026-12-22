// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Creators of short videos, channel videos and music videos.

use axum::response::{IntoResponse, Response};
use http::header;
use wms_api::{Outcome, Problem, server::CreatorsApi};
use wms_library as lib;

use super::activity::count;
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

fn video(item: Item, v: lib::Video) -> Video {
    let text = |t: String| (!t.is_empty()).then_some(t);
    let custom: Vec<VideoDetail> = v.custom.into_iter().map(|(name, value)| VideoDetail { name, value }).collect();
    Video {
        item,
        creator_id: v.creator_id.to_string(),
        creator: v.creator,
        has_avatar: v.has_avatar,
        platform: text(v.platform),
        source_url: text(v.source_url),
        upload_date: text(v.upload_date),
        playlist: text(v.playlist),
        vertical: v.vertical,
        views: v.views,
        orig_views: v.orig_views,
        likes: v.likes,
        orig_likes: v.orig_likes,
        comments: v.comments,
        reaction: i32::try_from(v.reaction).unwrap_or(0),
        custom: (!custom.is_empty()).then_some(custom),
    }
}

impl App {
    async fn videos_shown(&self, caller: &Caller, found: Vec<lib::Video>) -> Result<Vec<Video>, Problem> {
        let items = self.shown(caller, found.iter().map(|v| v.item.clone()).collect()).await?;
        Ok(items.into_iter().zip(found).map(|(item, v)| video(item, v)).collect())
    }

    async fn video_shown(&self, caller: &Caller, found: lib::Video) -> Outcome<Video> {
        let mut shown = self.videos_shown(caller, vec![found]).await?;
        shown.pop().map(Into::into).ok_or_else(|| library_problem(lib::Error::NotFound))
    }
}

impl CreatorsApi for App {
    async fn list_videos(&self, caller: Caller, q: ListVideosQuery) -> Outcome<VideoPage> {
        let query = lib::VideoQuery {
            library: q.library.as_deref().map(number).transpose()?,
            creator: q.creator.as_deref().map(number).transpose()?,
            playlist: q.playlist,
            tag: q.tag,
            platform: q.platform,
            search: q.search,
            vertical: q.vertical,
            long: q.long,
            subscribed: q.subscribed.unwrap_or(false),
            liked: q.liked.unwrap_or(false),
            history: q.history.unwrap_or(false),
            sort: match q.sort {
                None | Some(VideoOrder::Latest | VideoOrder::Unknown) => lib::VideoSort::Latest,
                Some(VideoOrder::Oldest) => lib::VideoSort::Oldest,
                Some(VideoOrder::Popular) => lib::VideoSort::Popular,
                Some(VideoOrder::Title) => lib::VideoSort::Title,
                Some(VideoOrder::Creator) => lib::VideoSort::Creator,
            },
            limit: count(q.limit, 40, 200),
            offset: q.offset.and_then(|o| u32::try_from(o).ok()).unwrap_or(0),
        };
        let (found, more) = self.library.videos(caller.viewer()?, query).await.map_err(library_problem)?;
        Ok(VideoPage { videos: self.videos_shown(&caller, found).await?, more }.into())
    }

    async fn list_video_tags(&self, caller: Caller, q: ListVideoTagsQuery) -> Outcome<VideoTags> {
        let tags = self.library.video_tags(caller.viewer()?, number(&q.library)?, 30).await.map_err(library_problem)?;
        Ok(VideoTags { tags }.into())
    }

    async fn get_video(&self, caller: Caller, item_id: String) -> Outcome<Video> {
        let found = self.library.video(caller.viewer()?, number(&item_id)?).await.map_err(library_problem)?;
        self.video_shown(&caller, found).await
    }

    async fn edit_video(&self, caller: Caller, item_id: String, body: VideoChange) -> Outcome<Video> {
        let change = lib::VideoChange {
            platform: body.platform,
            source_url: body.source_url,
            upload_date: body.upload_date,
            tags: body.tags,
            playlist: body.playlist,
            creator: body.creator,
            custom: body.custom.map(|all| all.into_iter().map(|d| (d.name, d.value)).collect()),
        };
        let found =
            self.library.edit_video(caller.viewer()?, number(&item_id)?, change).await.map_err(library_problem)?;
        self.video_shown(&caller, found).await
    }

    async fn list_related_videos(
        &self,
        caller: Caller,
        item_id: String,
        q: ListRelatedVideosQuery,
    ) -> Outcome<VideoPage> {
        let found = self
            .library
            .related_videos(caller.viewer()?, number(&item_id)?, count(q.limit, 20, 60))
            .await
            .map_err(library_problem)?;
        Ok(VideoPage { videos: self.videos_shown(&caller, found).await?, more: false }.into())
    }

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
        let on = body.on;
        self.library.subscribe(viewer, number(&creator_id)?, on).await.map_err(library_problem)?;
        Ok(Subscription { subscribed: on }.into())
    }
}
