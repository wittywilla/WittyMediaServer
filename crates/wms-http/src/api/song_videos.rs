// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A song's music video: said in song lists, and set or cleared by hand.

use witty_client_api::types::{MusicSong, SongVideo, SongVideoChange};
use wms_api::server::SongVideosApi;
use wms_api::{Outcome, Problem};
use wms_core::Viewer;

use crate::api::{library_problem, number};
use crate::{App, Caller};

impl App {
    /// The songs, each with the video it is tied to when this person may see that video.
    pub(super) async fn with_videos(
        &self,
        viewer: &Viewer,
        mut songs: Vec<MusicSong>,
    ) -> Result<Vec<MusicSong>, Problem> {
        let ids = songs.iter().filter_map(|s| s.id.parse().ok()).collect();
        let videos = self.library.videos_of(viewer, ids).await.map_err(library_problem)?;
        for song in &mut songs {
            song.video_id = song.id.parse().ok().and_then(|id: i64| videos.get(&id)).map(ToString::to_string);
        }
        Ok(songs)
    }
}

impl SongVideosApi for App {
    async fn set_song_video(&self, caller: Caller, song_id: String, body: SongVideoChange) -> Outcome<SongVideo> {
        let viewer = caller.viewer()?;
        let song = number(&song_id)?;
        let video = body.item_id.as_deref().map(number).transpose()?;
        self.library.set_song_video(song, video, &viewer.account.name).await.map_err(library_problem)?;
        Ok(SongVideo { video_id: video.map(|v| v.to_string()) }.into())
    }
}
