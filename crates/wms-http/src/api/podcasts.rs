// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Following podcasts: the routes, and the commands of the pages about them.

use serde_json::{Value, json};
use witty_client_api::{Secret, types::*};
use witty_screens as ws;
use wms_api::{Outcome, Problem, server::PodcastsApi};
use wms_words::isolate;

use super::{library_problem, number};
use crate::{App, Caller};

fn podcast(p: wms_library::Podcast) -> Podcast {
    Podcast {
        id: p.id.to_string(),
        library_id: p.library.to_string(),
        title: p.title,
        author: p.author,
        description: p.description,
        url: Secret::new(p.url),
        keep: p.keep,
        episodes: p.episodes,
        kept: p.kept,
        checked_at: jiff::Timestamp::from_second(p.checked_at).ok().filter(|_| p.checked_at > 0).map(|t| t.to_string()),
        failed: (!p.failed.is_empty()).then_some(p.failed),
    }
}

impl App {
    async fn looked_at(&self, viewer: &wms_core::Viewer, id: i64) -> Result<wms_library::Podcast, Problem> {
        let p = self.library.podcast(viewer, id).await.map_err(library_problem)?;
        self.look_at_podcast(&p).await.map_err(library_problem)?;
        self.library.podcast(viewer, id).await.map_err(library_problem)
    }

    /// What the buttons and forms of the podcast pages do. `text` reads a value of the form.
    pub(super) async fn podcast_command(
        &self,
        me: &Caller,
        op: &str,
        item: &str,
        text: impl Fn(&str) -> String,
    ) -> Result<Value, Problem> {
        let viewer = me.viewer()?;
        crate::may_use(wms_api::Auth::Admin, Some(viewer))?;
        let done = |words: String| json!({"refresh": true, "message": words, "tone": "success"});
        Ok(match op {
            "podcast.follow" => {
                let library = text("library");
                let library = number(if library.is_empty() { item } else { &library })?;
                let p = self.follow(viewer, library, &text("url"), text("keep").parse().unwrap_or(0)).await?;
                let go = ws::Action::navigate(format!("/page/podcasts%2Fone%2F{}", p.id));
                json!({"go": go, "message": format!("You follow {} now", isolate(&p.title)), "tone": "success"})
            }
            "podcast.refresh" => {
                let id = number(item)?;
                let before = self.library.podcast(viewer, id).await.map_err(library_problem)?.episodes;
                let p = self.looked_at(viewer, id).await?;
                if !p.failed.is_empty() {
                    return Ok(json!({"refresh": true, "message": p.failed, "tone": "error"}));
                }
                done(match p.episodes - before {
                    n if n <= 0 => "Nothing new".to_owned(),
                    1 => "1 new episode".to_owned(),
                    n => format!("{n} new episodes"),
                })
            }
            "podcast.keep" => {
                let keep = text("keep").parse().unwrap_or(-1);
                self.library.keep_of_podcast(viewer, number(item)?, keep).await.map_err(library_problem)?;
                self.fetch_what_is_due(number(item)?);
                done("Saved".to_owned())
            }
            "podcast.unfollow" => {
                let id = number(item)?;
                let p = self.library.podcast(viewer, id).await.map_err(library_problem)?;
                self.library.unfollow_podcast(viewer, id).await.map_err(library_problem)?;
                let go = ws::Action::navigate(format!("/page/podcasts%2F{}", p.library));
                json!({"go": go, "message": format!("You don't follow {} any more", isolate(&p.title)), "tone": "success"})
            }
            "episode.keep" => {
                // A page's switch says which way it went.
                if text(&format!("kept-{item}")) == "false" {
                    self.drop_one(viewer, number(item)?).await?;
                    return Ok(done("Taken off the server's disk".to_owned()));
                }
                match self.keep_one(viewer, number(item)?).await? {
                    true => done("It's on the server's disk now".to_owned()),
                    // The page isn't drawn again, so that the switch stays as it was put.
                    false => json!({"message": "The episode is still being fetched", "tone": "success"}),
                }
            }
            _ => {
                self.drop_one(viewer, number(item)?).await?;
                done("Taken off the server's disk".to_owned())
            }
        })
    }
}

impl PodcastsApi for App {
    async fn list_podcasts(&self, caller: Caller, library_id: String) -> Outcome<PodcastList> {
        let all = self.library.podcasts(caller.viewer()?, number(&library_id)?).await.map_err(library_problem)?;
        Ok(PodcastList { podcasts: all.into_iter().map(podcast).collect() }.into())
    }

    async fn follow_podcast(&self, caller: Caller, library_id: String, body: PodcastFollow) -> Outcome<Podcast> {
        let (viewer, library) = (caller.viewer()?, number(&library_id)?);
        let made = self.follow(viewer, library, body.url.expose(), body.keep.unwrap_or(0)).await?;
        Ok(podcast(made).into())
    }

    async fn change_podcast(&self, caller: Caller, podcast_id: String, body: PodcastChange) -> Outcome<Podcast> {
        let (viewer, id) = (caller.viewer()?, number(&podcast_id)?);
        let p = self.library.keep_of_podcast(viewer, id, body.keep).await.map_err(library_problem)?;
        self.fetch_what_is_due(id);
        Ok(podcast(p).into())
    }

    async fn unfollow_podcast(&self, caller: Caller, podcast_id: String) -> Outcome<()> {
        let id = number(&podcast_id)?;
        self.library.unfollow_podcast(caller.viewer()?, id).await.map_err(library_problem)?;
        Ok(().into())
    }

    async fn refresh_podcast(&self, caller: Caller, podcast_id: String) -> Outcome<Podcast> {
        Ok(podcast(self.looked_at(caller.viewer()?, number(&podcast_id)?).await?).into())
    }

    async fn keep_episode(&self, caller: Caller, item_id: String) -> Outcome<()> {
        self.keep_one(caller.viewer()?, number(&item_id)?).await?;
        Ok(().into())
    }

    async fn drop_episode(&self, caller: Caller, item_id: String) -> Outcome<()> {
        self.drop_one(caller.viewer()?, number(&item_id)?).await?;
        Ok(().into())
    }
}
