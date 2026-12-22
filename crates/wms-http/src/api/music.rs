// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Songs tied to their music videos (LIB-099): what a song or video is tied to, the suggestions to look at, ties and
//! parts by hand, and a round of matching now.

use witty_client_api::types as api;
use wms_api::Problem;
use wms_core::Viewer;
use wms_library as lib;

use super::*;
use crate::{App, Caller};

fn matched_out(m: lib::Matched) -> api::MusicMatched {
    api::MusicMatched {
        tied: i32::try_from(m.tied).unwrap_or(i32::MAX),
        suggested: i32::try_from(m.suggested).unwrap_or(i32::MAX),
    }
}

fn side_out(s: lib::MusicSide) -> api::MusicLinkSide {
    api::MusicLinkSide {
        id: s.id.to_string(),
        library_id: s.library_id.to_string(),
        title: s.title,
        artist: s.artist,
        album: (!s.album.is_empty()).then_some(s.album),
        runtime_sec: s.runtime_sec,
        updated_at: s.updated_at,
    }
}

impl App {
    /// The links with what is at both ends, leaving out any link to something this person may not see.
    async fn music_views(
        &self,
        viewer: &Viewer,
        links: Vec<lib::MusicLink>,
    ) -> Result<Vec<api::MusicLinkView>, Problem> {
        let mut out = Vec::with_capacity(links.len());
        for l in links {
            let song = self.library.music_side(viewer, l.song_id).await.map_err(library_problem)?;
            let video = self.library.music_side(viewer, l.video_id).await.map_err(library_problem)?;
            let (Some(song), Some(video)) = (song, video) else { continue };
            out.push(api::MusicLinkView {
                song_id: l.song_id.to_string(),
                video_id: l.video_id.to_string(),
                state: l.state,
                how: l.how,
                sync_ms: l.sync_ms,
                by: (!l.by.is_empty()).then_some(l.by),
                song: side_out(song),
                video: side_out(video),
            });
        }
        Ok(out)
    }

    pub(super) async fn music_links_for(&self, caller: &Caller, item: &str) -> Result<api::MusicLinks, Problem> {
        let viewer = caller.viewer()?;
        let id = number(item)?;
        self.library.item(viewer, id).await.map_err(library_problem)?;
        let role = self.library.music_role(id).await.map_err(library_problem)?;
        let admin = viewer.is_admin();
        let mut out = api::MusicLinks {
            item_id: id.to_string(),
            role: match role {
                Some(lib::MusicRole::Song) => "song".into(),
                Some(lib::MusicRole::Video) => "video".into(),
                None => String::new(),
            },
            tied: vec![],
            suggested: vec![],
            can_edit: admin,
        };
        if role.is_none() {
            return Ok(out);
        }
        let links = self.library.music_links_of(id, !admin).await.map_err(library_problem)?;
        for v in self.music_views(viewer, links).await? {
            if v.state == "tied" {
                out.tied.push(v);
            } else {
                out.suggested.push(v);
            }
        }
        Ok(out)
    }

    pub(super) async fn music_suggestions_for(
        &self,
        caller: &Caller,
        limit: Option<i32>,
    ) -> Result<Vec<api::MusicLinkView>, Problem> {
        let viewer = caller.viewer()?;
        let links = self
            .library
            .music_suggestions(limit.and_then(|n| usize::try_from(n).ok()).unwrap_or(0))
            .await
            .map_err(library_problem)?;
        self.music_views(viewer, links).await
    }

    /// Both ends must be ones this person may see, or it is "not found".
    async fn both_visible(&self, viewer: &Viewer, song: i64, video: i64) -> Result<(), Problem> {
        for id in [song, video] {
            if id <= 0 {
                return Err(Problem::not_found());
            }
            self.library.item(viewer, id).await.map_err(library_problem)?;
        }
        Ok(())
    }

    pub(super) async fn tie_music_pair(
        &self,
        caller: &Caller,
        body: api::MusicTie,
    ) -> Result<api::MusicLinkView, Problem> {
        let viewer = caller.viewer()?;
        let (song, video) = (number(&body.song_id)?, number(&body.video_id)?);
        self.both_visible(viewer, song, video).await?;
        let keep = body.sync_ms.is_none() && body.no_sync != Some(true);
        self.library.tie_music(song, video, body.sync_ms, keep, &viewer.account.name).await.map_err(library_problem)?;
        let link =
            self.library.music_link(song, video).await.map_err(library_problem)?.ok_or_else(Problem::not_found)?;
        self.music_views(viewer, vec![link]).await?.pop().ok_or_else(Problem::not_found)
    }

    pub(super) async fn untie_music_pair(&self, caller: &Caller, song: &str, video: &str) -> Result<(), Problem> {
        let viewer = caller.viewer()?;
        let (song, video) = (number(song)?, number(video)?);
        self.both_visible(viewer, song, video).await?;
        self.library.untie_music(song, video, &viewer.account.name).await.map_err(library_problem)
    }

    pub(super) async fn music_candidates_for(
        &self,
        caller: &Caller,
        item: &str,
        q: Option<String>,
        limit: Option<i32>,
    ) -> Result<Vec<api::MusicLinkSide>, Problem> {
        let viewer = caller.viewer()?;
        let id = number(item)?;
        let me = self.library.item(viewer, id).await.map_err(library_problem)?;
        let q = q.map(|q| q.trim().to_owned()).filter(|q| !q.is_empty()).unwrap_or(me.title);
        if q.chars().count() > 200 {
            return Err(Problem::new(http::StatusCode::BAD_REQUEST, "invalid", "That search is too long"));
        }
        let ids = self
            .library
            .music_candidates(id, &q, limit.and_then(|n| usize::try_from(n).ok()).unwrap_or(0))
            .await
            .map_err(library_problem)?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(side) = self.library.music_side(viewer, id).await.map_err(library_problem)? {
                out.push(side_out(side));
            }
        }
        Ok(out)
    }

    pub(super) async fn music_videos_for(
        &self,
        caller: &Caller,
        query: api::ListMusicVideosQuery,
    ) -> Result<api::MusicVideoList, Problem> {
        let viewer = caller.viewer()?;
        let count = |n: Option<i32>| n.and_then(|n| usize::try_from(n).ok()).unwrap_or(0);
        let (ids, more) = self
            .library
            .music_videos(
                viewer,
                query.search.as_deref().unwrap_or(""),
                query.sort.as_deref() == Some("latest"),
                count(query.limit),
                count(query.offset),
            )
            .await
            .map_err(library_problem)?;
        let mut videos = Vec::with_capacity(ids.len());
        for id in ids {
            let Some(video) = self.library.music_side(viewer, id).await.map_err(library_problem)? else { continue };
            // The song it is tied to, when this person may see that song.
            let mut song = None;
            let mut sync_ms = None;
            if let Some(link) = self.library.music_links_of(id, true).await.map_err(library_problem)?.into_iter().next()
                && let Some(s) = self.library.music_side(viewer, link.song_id).await.map_err(library_problem)?
            {
                song = Some(side_out(s));
                sync_ms = link.sync_ms;
            }
            let song_id = song.as_ref().map(|s: &api::MusicLinkSide| s.id.clone());
            videos.push(api::MusicVideoCard { video: side_out(video), song, song_id, sync_ms });
        }
        Ok(api::MusicVideoList { videos, more })
    }

    pub(super) async fn match_music_now(&self) -> Result<api::MusicMatched, Problem> {
        self.library.rematch_music().await.map(matched_out).map_err(library_problem)
    }
}
