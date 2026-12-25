// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The sources of the stock pages that are lists of a library's things: games, playlists, music videos and brands.

use witty_screens::{self as ws, PropsExt};
use wms_library::Browse;
use wms_screens::Ask;

use crate::shown::encode;
use crate::sources::{cut, merged, narrowed, number, paged, sort_of, want};
use crate::{LibrarySources, failed, kinds_for};

impl LibrarySources {
    /// The viewer's libraries of these kinds, by number; only the one the source names, when it names one.
    pub(crate) async fn libraries_of(&self, ask: &Ask, props: &ws::Props, of: &[wms_core::LibraryKind]) -> Vec<i64> {
        let kinds = self.shown(ask).library_kinds().await;
        let mut ids: Vec<i64> = kinds.into_iter().filter(|(_, k)| of.contains(k)).map(|(id, _)| id).collect();
        if let Some(named) = number(props, "library") {
            ids.retain(|id| *id == named);
        }
        ids.sort_unstable();
        ids
    }

    /// A games library's games, narrowed to a platform, in an order. Each says its platform.
    pub(crate) async fn games(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let all = merged(&req.source, &req.filter);
        let libraries = self.libraries_of(ask, &all, &[wms_core::LibraryKind::Games]).await;
        // With none, a browse would look everywhere.
        if libraries.is_empty() {
            return Ok(ws::SourceResult::default());
        }
        let query = narrowed(
            &all,
            Browse {
                libraries,
                search: Some(all.text("search").to_owned()).filter(|t| !t.is_empty()),
                sort: sort_of(all.text_or("sort", "title")),
                descending: all.flag("desc", false),
                offset: req.offset,
                limit: want(&req),
                ..Browse::default()
            },
        );
        if self.looked_up(ask, &query).await? {
            return Ok(ws::SourceResult::default());
        }
        let found = self.library.browse(&ask.viewer, query).await.map_err(failed)?;
        let ids: Vec<i64> = found.items.iter().map(|i| i.id).collect();
        let platforms = self.library.platforms_of(&ids).await.map_err(failed)?;
        let mut shown = self.shown(ask).items(found.items.clone()).await.map_err(failed)?;
        for (item, id) in shown.iter_mut().zip(ids) {
            item.console = platforms.get(&id).cloned().unwrap_or_default();
            item.subtitle.clone_from(&item.console);
        }
        Ok(paged(&found, shown, &req))
    }

    /// The playlists with a song of a music library that the person may play, by name or newest first.
    pub(crate) async fn playlists(
        &self,
        ask: &Ask,
        req: ws::SourceRequest,
    ) -> Result<ws::SourceResult, ws::SourceError> {
        let all = merged(&req.source, &req.filter);
        let libraries = self.libraries_of(ask, &all, &[wms_core::LibraryKind::Music]).await;
        if libraries.is_empty() {
            return Ok(ws::SourceResult::default());
        }
        let words = all.text("search").trim().to_lowercase();
        let mut lists = self.library.playlists(&ask.viewer, &libraries).await.map_err(failed)?;
        // A playlist just made holds nothing yet: its maker still sees it here.
        let me = ask.viewer.account.id;
        let own = self.library.collections(&ask.viewer).await.map_err(failed)?;
        lists.extend(own.into_iter().filter(|c| {
            c.owner_id == me && c.system.is_none() && c.count == 0 && c.kind == wms_library::CollectionKind::Manual
        }));
        lists.sort_by_key(|c| (c.name.to_lowercase(), c.id));
        lists.retain(|c| c.name.to_lowercase().contains(&words));
        if all.text("sort") == "added" {
            lists.sort_by_key(|c| std::cmp::Reverse(c.id));
        }
        if all.flag("desc", false) {
            lists.reverse();
        }
        let found = lists
            .into_iter()
            .map(|c| {
                let mut images = std::collections::BTreeMap::new();
                if let Some(cover) = c.cover_id {
                    for role in ["poster", "square"] {
                        images.insert(role.to_owned(), format!("/api/v2/pictures/{cover}-poster"));
                    }
                }
                ws::Item {
                    id: c.id.to_string(),
                    kind: "collection".into(),
                    subtitle: format!("{} song{}", c.count, if c.count == 1 { "" } else { "s" }),
                    count: c.count,
                    icon: "collection".into(),
                    route: format!("/collections/{}", c.id),
                    images,
                    // One that fills itself from a rule says so.
                    badges: (c.kind == wms_library::CollectionKind::Smart)
                        .then(|| "Smart".to_owned())
                        .into_iter()
                        .collect(),
                    title: c.name,
                    ..ws::Item::default()
                }
            })
            .collect();
        Ok(cut(found, &req))
    }

    /// Music videos: those of the music-video libraries, with a music library's own when it is the one named.
    pub(crate) async fn music_videos(
        &self,
        ask: &Ask,
        req: ws::SourceRequest,
    ) -> Result<ws::SourceResult, ws::SourceError> {
        let all = merged(&req.source, &req.filter);
        let libraries = self.video_libraries(ask, &all).await;
        // With none, a browse would look everywhere.
        if libraries.is_empty() {
            return Ok(ws::SourceResult::default());
        }
        // The server's own tab starts by artist.
        let first = if req.source.text("type") == "musicVideos" { "title" } else { "artist" };
        let text = |key: &str| Some(all.text(key).to_owned()).filter(|t| !t.is_empty());
        let query = Browse {
            libraries,
            kinds: kinds_for(wms_core::LibraryKind::MusicVideos),
            artist: text("artist"),
            search: text("search"),
            sort: sort_of(all.text_or("sort", first)),
            descending: all.flag("desc", false),
            offset: req.offset,
            limit: want(&req),
            ..Browse::default()
        };
        let found = self.library.browse(&ask.viewer, query).await.map_err(failed)?;
        let mut shown = self.shown(ask).items(found.items.clone()).await.map_err(failed)?;
        for (item, video) in shown.iter_mut().zip(&found.items) {
            item.artist = video.artist.clone().or_else(|| video.album_artist.clone()).unwrap_or_default();
            item.subtitle.clone_from(&item.artist);
            // The picture route takes a frame of the video when it has no still of its own.
            item.images.insert("still".into(), format!("/api/v2/pictures/{}-thumbnail", video.id));
            if let Some(song) = self.song_of(ask, video.id).await? {
                item.actions.push(ws::ItemAction {
                    id: "song".into(),
                    label: "Go to the song".into(),
                    action: Some(ws::Action::navigate(song.route)),
                    ..ws::ItemAction::default()
                });
            }
        }
        Ok(paged(&found, shown, &req))
    }

    /// The song a music video is tied to, when the person may see it.
    pub(crate) async fn song_of(&self, ask: &Ask, video: i64) -> Result<Option<ws::Item>, ws::SourceError> {
        let links = self.library.music_links_of(video, true).await.map_err(failed)?;
        for link in links.iter().filter(|l| l.video_id == video) {
            // A song outside their limits is as if there were none.
            let Ok(song) = self.library.item(&ask.viewer, link.song_id).await else { continue };
            let mut shown = self.shown(ask).item(song).await.map_err(failed)?;
            if shown.route.is_empty() {
                shown.route = format!("/item/{}", link.song_id);
            }
            return Ok(Some(shown));
        }
        Ok(None)
    }

    /// Where the music videos of what a source names are: nowhere for a library that isn't theirs or holds no music.
    pub(crate) async fn video_libraries(&self, ask: &Ask, props: &ws::Props) -> Vec<i64> {
        let of_videos = wms_core::LibraryKind::MusicVideos;
        let kinds = self.shown(ask).library_kinds().await;
        let mut ids: Vec<i64> = kinds.iter().filter(|(_, k)| **k == of_videos).map(|(id, _)| *id).collect();
        if let Some(named) = number(props, "library") {
            match kinds.get(&named) {
                Some(wms_core::LibraryKind::Music) => ids.push(named),
                Some(wms_core::LibraryKind::MusicVideos) => ids = vec![named],
                _ => ids.clear(),
            }
        }
        ids.sort_unstable();
        ids
    }

    /// A library's studios, networks or streaming services, those with the most titles the person may see first.
    pub(crate) async fn brands(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some((library, _)) = self.library_of(ask, &req.source).await else {
            return Ok(ws::SourceResult::default());
        };
        let shelves = self.page_of(ask, library).await.map_err(failed)?;
        let (by, found) = match req.source.text_or("kind", "studio") {
            "network" => ("network", &shelves.networks),
            "service" => ("service", &shelves.services),
            _ => ("studio", &shelves.studios),
        };
        let mut logos = match &self.art {
            Some(art) => art.logos(by, found.iter().map(|f| f.value.clone()).collect()).await,
            None => Default::default(),
        };
        let all = found
            .iter()
            .cloned()
            .enumerate()
            .map(|(n, f)| ws::Item {
                id: format!("{by}-{n}"),
                kind: "view".into(),
                subtitle: format!("{} title{}", f.count, if f.count == 1 { "" } else { "s" }),
                count: f.count,
                icon: "globe".into(),
                route: format!("/library/{library}?{by}={}", encode(&f.value)),
                images: logos.remove(&f.value).map(|u| ("logo".to_owned(), u)).into_iter().collect(),
                title: f.label,
                ..ws::Item::default()
            })
            .collect();
        Ok(cut(all, &req))
    }
}
