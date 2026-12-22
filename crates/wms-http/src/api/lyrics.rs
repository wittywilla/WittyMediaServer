// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Song lyrics (LIB-099): who may see the song, and the contract's words for what `wms-lyrics` answers.

use http::StatusCode;
use witty_client_api::types as api;
use wms_api::{Outcome, Problem, server::LyricsApi};
use wms_library as lib;
use wms_lyrics::{self as ly, online::Provider, service::Asked};

use super::*;
use crate::{App, Caller};

/// An error from lyrics, as the contract says it.
fn lyrics_problem(error: ly::Error) -> Problem {
    match error {
        ly::Error::Invalid(words) => {
            Problem::new(StatusCode::BAD_REQUEST, "invalid", "The request isn't right").detail(words)
        }
        ly::Error::Off(words) => Problem::new(StatusCode::CONFLICT, "conflict", "That can't be done now").detail(words),
        ly::Error::Online(why) => {
            Problem::new(StatusCode::BAD_GATEWAY, "source_failed", "The lyrics source didn't answer")
                .detail(why.to_string())
        }
        e @ (ly::Error::Database(_) | ly::Error::Db(_)) => Problem::internal(&e),
    }
}

/// What is asked about: the song whose lyrics they are, and the offsets of the item being played.
struct Target {
    song: ly::Song,
    asked: Asked,
}

impl App {
    fn lyrics_service(&self) -> Result<&ly::Lyrics, Problem> {
        self.lyrics.as_ref().ok_or_else(|| unavailable("Lyrics aren't available on this server."))
    }

    /// The owner's choices about online lyrics.
    async fn lyrics_settings(&self) -> Result<ly::Settings, Problem> {
        let s = self.core.lyrics_keys().await.map_err(problem)?;
        Ok(ly::Settings {
            online: s.online,
            lrclib: s.lrclib,
            mirror: s.mirror,
            musixmatch_key: wms_metadata::Secret::new(s.musixmatch_key),
        })
    }

    /// The song behind an item the caller may see. A music video tied to a song they may hear shares that song's
    /// lyrics, so what is fetched or corrected from either is there for both.
    async fn lyrics_target(&self, caller: &Caller, item: &str) -> Result<Target, Problem> {
        let viewer = caller.viewer()?;
        let id = number(item)?;
        let asked = self.library.item(viewer, id).await.map_err(library_problem)?;
        let mut song_id = id;
        let mut default_ms = 0;
        match asked.kind {
            lib::ItemKind::Track => {}
            lib::ItemKind::Video
                if self.library.music_role(id).await.map_err(library_problem)? == Some(lib::MusicRole::Video) =>
            {
                for link in self.library.music_links_of(id, true).await.map_err(library_problem)? {
                    if self.library.item(viewer, link.song_id).await.is_ok() {
                        song_id = link.song_id;
                        default_ms = link.sync_ms.unwrap_or(0);
                        break;
                    }
                }
            }
            _ => return Err(Problem::not_found()),
        }
        let song =
            if song_id == id { asked } else { self.library.item(viewer, song_id).await.map_err(library_problem)? };
        let side =
            self.library.music_side(viewer, song_id).await.map_err(library_problem)?.ok_or_else(Problem::not_found)?;
        let file = self.library.media_files(viewer, song_id).await.map_err(library_problem)?.into_iter().next();
        let online_allowed = song.kind == lib::ItemKind::Track
            && self.library.is_music_library(song.library_id).await.map_err(library_problem)?;
        Ok(Target {
            song: ly::Song {
                id: song_id,
                path: file.map(|f| f.path),
                query: ly::online::Query {
                    artist: side.artist,
                    title: song.title,
                    album: side.album,
                    duration_ms: song.runtime_ms,
                },
                online_allowed,
                voice: None,
            },
            asked: Asked { account: viewer.account.id, item: id, default_ms },
        })
    }
}

fn line(l: ly::Line) -> api::LyricsLine {
    api::LyricsLine {
        at_ms: l.at_ms,
        end_ms: l.end_ms,
        text: l.text,
        words: l.words.into_iter().map(|w| api::LyricsWord { at_ms: w.at_ms, text: w.text }).collect(),
    }
}

fn result(f: ly::online::Found) -> api::LyricsResult {
    api::LyricsResult {
        provider: f.provider.id().into(),
        synced: !f.synced.trim().is_empty(),
        instrumental: f.instrumental,
        id: f.id,
        title: f.title,
        artist: f.artist,
        album: (!f.album.is_empty()).then_some(f.album),
        duration_ms: f.duration_ms,
    }
}

impl LyricsApi for App {
    async fn get_lyrics(&self, caller: Caller, item_id: String, query: api::GetLyricsQuery) -> Outcome<api::Lyrics> {
        let lyrics = self.lyrics_service()?;
        let mut t = self.lyrics_target(&caller, &item_id).await?;
        // What listening works from, when the singer is already on their own.
        if let Some(path) = t.song.path.clone() {
            t.song.voice = self.separated_voice(t.song.id, path).await;
        }
        let settings = self.lyrics_settings().await?;
        let (fetch, again) = (query.fetch == Some(true), query.again == Some(true));
        let a = lyrics.get(&t.song, t.asked, &settings, fetch, again).await.map_err(lyrics_problem)?;
        let credit = a.source.and_then(ly::Source::credit);
        let (timing, timing_ms) = match a.timing {
            ly::Timing::None => (api::LyricsTiming::None, None),
            ly::Timing::Working => (api::LyricsTiming::Working, None),
            ly::Timing::Kept => (api::LyricsTiming::Kept, None),
            ly::Timing::Set(ms) => (api::LyricsTiming::Set, Some(ms)),
        };
        Ok(api::Lyrics {
            item_id: t.asked.item.to_string(),
            song_id: (t.song.id != t.asked.item).then(|| t.song.id.to_string()),
            start_ms: t.asked.default_ms,
            source: a.source.map_or("", ly::Source::id).into(),
            credit_name: credit.map(|c| c.0.into()),
            credit_url: credit.map(|c| c.1.into()),
            synced: a.doc.synced(),
            lines: a.doc.lines.into_iter().map(line).collect(),
            plain: a.doc.plain,
            instrumental: a.instrumental,
            offset_ms: a.offset_ms,
            timing,
            timing_ms,
            online: a.online,
            can_edit: caller.viewer()?.is_admin(),
            tried: a.tried,
            retry: a.failed == Some(ly::online::OnlineError::Busy),
            failed: a.failed.map(|why| why.to_string()),
        }
        .into())
    }

    async fn save_lyrics(&self, caller: Caller, item_id: String, body: api::LyricsChoice) -> Outcome<()> {
        let lyrics = self.lyrics_service()?;
        let t = self.lyrics_target(&caller, &item_id).await?;
        let (song, by) = (t.song.id, t.asked.account);
        if let Some(provider) = body.provider.filter(|p| !p.is_empty()) {
            let provider = Provider::from_id(&provider)
                .ok_or_else(|| lyrics_problem(ly::Error::Off("that source isn't turned on")))?;
            let settings = self.lyrics_settings().await?;
            lyrics.choose(song, by, &settings, provider, &body.id.unwrap_or_default()).await
        } else if body.instrumental == Some(true) {
            lyrics.save_instrumental(song, by).await
        } else if let Some(text) = body.text {
            lyrics.save_text(song, by, &text).await
        } else {
            Err(ly::Error::Invalid("nothing to save"))
        }
        .map_err(lyrics_problem)?;
        Ok(().into())
    }

    async fn forget_lyrics(&self, caller: Caller, item_id: String) -> Outcome<()> {
        let lyrics = self.lyrics_service()?;
        let t = self.lyrics_target(&caller, &item_id).await?;
        lyrics.forget(t.song.id).await.map_err(lyrics_problem)?;
        Ok(().into())
    }

    async fn clear_lyrics_cache(&self, _: Caller) -> Outcome<()> {
        self.lyrics_service()?.clear_cache().await.map_err(lyrics_problem)?;
        Ok(().into())
    }

    async fn set_lyrics_offset(&self, caller: Caller, item_id: String, body: api::LyricsOffset) -> Outcome<()> {
        let lyrics = self.lyrics_service()?;
        let t = self.lyrics_target(&caller, &item_id).await?;
        if body.shared == Some(true) {
            if !caller.viewer()?.is_admin() {
                return Err(problem(core::Error::NotAllowed("Only an administrator can set everyone's timing.")));
            }
            lyrics.set_shared_offset(t.asked, body.offset_ms).await
        } else {
            match body.offset_ms {
                Some(ms) => lyrics.set_offset(t.song.id, t.asked, ms).await,
                None => lyrics.clear_offset(t.asked).await,
            }
        }
        .map_err(lyrics_problem)?;
        Ok(().into())
    }

    async fn search_lyrics(
        &self,
        caller: Caller,
        item_id: String,
        body: api::LyricsSearch,
    ) -> Outcome<api::LyricsResults> {
        let lyrics = self.lyrics_service()?;
        let t = self.lyrics_target(&caller, &item_id).await?;
        let settings = self.lyrics_settings().await?;
        let found = lyrics.search(&t.song, &settings, body.q.as_deref().unwrap_or("")).await.map_err(lyrics_problem)?;
        Ok(api::LyricsResults { results: found.into_iter().map(result).collect() }.into())
    }
}
