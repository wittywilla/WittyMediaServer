// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The data sources of the catalogue that the library answers, one function each. Every answer is read with the viewer's
//! limits in the query, so what they may not see never reaches a page.

use std::collections::BTreeSet;

use witty_screens::{self as ws, Props, PropsExt};
use wms_library::{
    AlbumQuery, AlbumSort, Browse, BrowseSort, Found, ItemKind, SongQuery, SongView, WatchBy, WatchQuery,
};
use wms_screens::Ask;

use crate::shown::{Shown, encode, kinds_for};
use crate::{Answer, LibrarySources, failed};

/// The fewest cards a row that needs no history is shown with.
const FEWEST: usize = 4;
/// The most albums in the row of those to come back to.
const MOST_BACK: usize = 24;

/// The source types this answers.
pub(crate) const TYPES: &[&str] = &[
    "matchQueue",
    "watchOptions",
    "continueWatching",
    "nextUp",
    "recommended",
    "watchLater",
    "liked",
    "recentlyAdded",
    "server.photos",
    "server.photoPeople",
    "recentlyReleased",
    "topRated",
    "random",
    "browse",
    "genre",
    "studio",
    "tag",
    "collection",
    "collections",
    "featured",
    "libraries",
    "genres",
    "books",
    "formats",
    "albums",
    "artists",
    "songs",
    "games",
    "playlists",
    "musicVideos",
    "brands",
    "continuePlaying",
    "credits",
    "filmography",
    "episodes",
    "tracks",
    "similar",
    "versions",
    "listsFor",
    "newList",
    "year",
    "creators",
    "comments",
    "markers",
    "search",
    "recentSearches",
    "savedView",
    "statistics",
    "server.musicPlaylists",
    "server.musicBuiltInLists",
    "server.continueListening",
    "server.newPlaylistName",
    "server.musicVideos",
    "server.musicQuick",
    "server.musicMixes",
    "server.musicGenreMixes",
    "server.musicNewest",
    "server.musicSongs",
    "server.musicRediscover",
    "server.musicMoreBy",
    "server.musicYourArtists",
    "server.commercials",
];

/// The groups a search's results come in, as (key, label, kinds, the kinds of library they are in, when it is not any).
pub(crate) const GROUPS: &[(&str, &str, &[ItemKind], &[&str])] = &[
    ("films", "Movies", &[ItemKind::Movie], &[]),
    ("videos", "Videos", &[ItemKind::Video], &[]),
    ("shows", "Shows", &[ItemKind::Show], &[]),
    ("episodes", "Episodes", &[ItemKind::Episode], &[]),
    ("artists", "Artists", &[ItemKind::Artist], &[]),
    ("albums", "Albums", &[ItemKind::Album], &["music"]),
    ("songs", "Songs", &[ItemKind::Track], &["music"]),
    ("audiobooks", "Audiobooks", &[ItemKind::Album], &["audiobooks"]),
    ("podcasts", "Podcasts", &[ItemKind::Album], &["podcasts"]),
    ("books", "Books", &[ItemKind::Book], &[]),
    ("comics", "Comics", &[ItemKind::Comic], &[]),
    ("photos", "Photos", &[ItemKind::Photo], &[]),
    // Whatever a games library's module says a game is.
    ("games", "Games", &[], &["games"]),
];

/// What a search group looks in: its kinds of title, and its libraries when they are only some. None for a group the
/// library doesn't have, or has no library of.
pub(crate) fn group_query(
    group: &str,
    libraries: &std::collections::HashMap<i64, wms_core::LibraryKind>,
) -> Option<(Vec<ItemKind>, Vec<i64>)> {
    let (_, _, kinds, only) = GROUPS.iter().find(|(key, ..)| *key == group)?;
    if only.is_empty() {
        return Some((kinds.to_vec(), Vec::new()));
    }
    let mut ids: Vec<i64> = libraries.iter().filter(|(_, k)| only.contains(&k.word())).map(|(id, _)| *id).collect();
    ids.sort_unstable();
    (!ids.is_empty()).then(|| (kinds.to_vec(), ids))
}

/// A list read whole, cut to the page asked for.
pub(crate) fn cut(all: Vec<ws::Item>, req: &ws::SourceRequest) -> ws::SourceResult {
    let total = all.len();
    if req.offset >= total {
        return ws::SourceResult { total, ..ws::SourceResult::default() };
    }
    let mut items: Vec<ws::Item> = all.into_iter().skip(req.offset).collect();
    let more = items.len() > req.limit;
    items.truncate(req.limit);
    ws::SourceResult { items, more, total, ..ws::SourceResult::default() }
}

/// The artists of a mix, except when the only one is what the mix is called already.
fn other_names(artists: &[String], title: &str) -> String {
    if matches!(artists, [only] if only == title) { String::new() } else { artists.join(", ") }
}

/// The titles someone is part way through, each with a way out of the row.
fn can_leave(mut list: Vec<ws::Item>) -> Vec<ws::Item> {
    for item in &mut list {
        item.actions.push(ws::ItemAction {
            id: "leaveContinue".into(),
            label: "Take out of this row".into(),
            icon: "close".into(),
            action: Some(ws::Action::command("continue.leave", item.id.clone())),
            ..ws::ItemAction::default()
        });
    }
    list
}

/// A page of a browse.
pub(crate) fn paged(found: &Found, shown: Vec<ws::Item>, req: &ws::SourceRequest) -> ws::SourceResult {
    ws::SourceResult {
        more: req.offset + shown.len() < found.total,
        total: found.total,
        items: shown,
        ..ws::SourceResult::default()
    }
}

pub(crate) fn number(props: &Props, key: &str) -> Option<i64> {
    Some(props.loose_int(key)).filter(|n| *n > 0)
}

/// A title's number as a page writes it: `3`, or `show-3` as the older pages did.
pub(crate) fn title_id(props: &Props, key: &str) -> Option<i64> {
    let text = props.id(key);
    text.strip_prefix("show-").unwrap_or(&text).parse().ok().filter(|n| *n > 0)
}

/// The most that is asked of a query at once for a page of a list.
pub(crate) fn want(req: &ws::SourceRequest) -> usize {
    req.limit.clamp(1, wms_library::MAX_BROWSE)
}

pub(crate) fn sort_of(word: &str) -> BrowseSort {
    match word {
        "added" => BrowseSort::Added,
        "played" => BrowseSort::Played,
        "plays" => BrowseSort::Plays,
        "albums" => BrowseSort::Albums,
        "album" => BrowseSort::Album,
        "length" => BrowseSort::Length,
        "newest" | "released" | "year" => BrowseSort::Newest,
        "oldest" => BrowseSort::Oldest,
        "rating" => BrowseSort::Rating,
        "shuffle" => BrowseSort::Shuffle,
        "quality" => BrowseSort::Quality,
        "author" | "creator" | "artist" => BrowseSort::Artist,
        "series" => BrowseSort::Series,
        "platform" => BrowseSort::Platform,
        _ => BrowseSort::Title,
    }
}

/// A shuffle that changes every hour, day or week, and differs for each profile.
fn seed(reshuffle: &str, ask: &Ask) -> i64 {
    seed_at(reshuffle, jiff::Timestamp::now().as_second(), ask.viewer.account.id)
}

/// The shuffle of a moment, in seconds since 1970.
fn seed_at(reshuffle: &str, second: i64, account: i64) -> i64 {
    let hours = second / 3600;
    let step = match reshuffle {
        "hourly" => hours,
        "weekly" => hours / 24 / 7,
        _ => hours / 24,
    };
    step + account
}

/// Whether a source has this order: the tabs of a page share one `sort`.
fn has_sort(source: &str, sort: &str) -> bool {
    match source {
        "games" => matches!(sort, "title" | "added" | "year" | "played" | "platform"),
        "playlists" => matches!(sort, "title" | "added"),
        "musicVideos" => matches!(sort, "title" | "artist" | "added" | "year"),
        "albums" | "artists" | "songs" => ws::catalogue::source(source)
            .and_then(|s| s.params.iter().find(|p| p.name == "sort"))
            .is_some_and(|p| p.options.iter().any(|o| o.value == sort)),
        _ => true,
    }
}

/// The library filters that narrow a query, by the names the pages' parameters have.
pub(crate) const NARROWS: [&str; 17] = [
    "genre",
    "studio",
    "network",
    "tag",
    "series",
    "service",
    "audio",
    "subtitle",
    "audioFormat",
    "edition",
    "content",
    "resolution",
    "year",
    "decade",
    "minRating",
    "within",
    "platform",
];

/// A query with what the library filters say (and `watched`), so that they hold together with whatever else it asks,
/// the words searched for among them.
pub(crate) fn narrowed(all: &Props, query: Browse) -> Browse {
    let text = |key: &str| Some(all.text(key).to_owned()).filter(|t| !t.is_empty());
    Browse {
        genre: text("genre"),
        studio: text("studio"),
        network: text("network"),
        tag: text("tag"),
        film_series: text("series"),
        service: text("service"),
        audio: text("audio"),
        subtitles: text("subtitle"),
        audio_format: text("audioFormat"),
        edition: text("edition"),
        content: text("content"),
        platform: text("platform"),
        resolution: text("resolution"),
        year: number(all, "year"),
        decade: number(all, "decade"),
        within: number(all, "within").filter(|m| *m > 0),
        min_rating: Some(all.loose_int("minRating") as f64).filter(|r| *r > 0.0),
        watched: match all.text("watched") {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        },
        ..query
    }
}

/// Words the filters of a page say, over the source's own: the page's filter bar wins.
pub(crate) fn merged(source: &Props, filter: &std::collections::BTreeMap<String, String>) -> Props {
    let mut all = source.clone();
    for (k, v) in filter {
        // An order the source doesn't have is another tab's of the page: its own stands.
        if k == "sort" && !has_sort(source.text("type"), v) {
            continue;
        }
        all.insert(k.clone(), serde_json::Value::String(v.clone()));
    }
    // The page says which way the list runs (1 is descending); a source says whether its order is turned around.
    // So does the way it runs, when the order it came with is another tab's.
    let others = filter.get("sort").is_some_and(|v| !has_sort(source.text("type"), v));
    if let Some(way) = filter.get("desc").filter(|_| !others) {
        let falls = matches!(
            all.text("sort"),
            "added" | "played" | "plays" | "albums" | "released" | "newest" | "year" | "rating" | "quality"
        );
        all.insert("desc".into(), ((way == "1") != falls).into());
    }
    all
}

impl LibrarySources {
    pub(crate) fn shown<'a>(&'a self, ask: &'a Ask) -> Shown<'a> {
        Shown { library: &self.library, core: &self.core, ask }
    }

    /// The kind of a library the viewer may open, and its number, from what a source names.
    pub(crate) async fn library_of(&self, ask: &Ask, props: &Props) -> Option<(i64, wms_core::LibraryKind)> {
        let id = number(props, "library")?;
        self.shown(ask).library_kinds().await.get(&id).map(|k| (id, *k))
    }

    pub(crate) fn dispatch<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        let kind = req.source.text("type").to_owned();
        match kind.as_str() {
            kind if kind.starts_with("server.sofa") => self.sofa(ask, req),
            kind if crate::room::TYPES.contains(&kind) => self.room_rows(ask, req),
            kind if crate::coming::TYPES.contains(&kind) => self.coming_up(ask, req),
            kind if crate::timeline::TYPES.contains(&kind) => self.timeline_rows(ask, req),
            kind if crate::wishes::TYPES.contains(&kind) => self.wishes(ask, req),
            kind if crate::podcasts::TYPES.contains(&kind) => self.podcast_rows(ask, req),
            kind if crate::house::TYPES.contains(&kind) => self.house_rows(ask, req),
            kind if crate::notes::TYPES.contains(&kind) => self.notes_rows(ask, req),
            kind if crate::disc_places::TYPES.contains(&kind) => self.disc_rows(ask, req),
            kind if crate::morning::TYPES.contains(&kind) => self.morning_rows(ask, req),
            kind if crate::specials::TYPES.contains(&kind) => self.special_rows(ask, req),
            kind if crate::music::TYPES.contains(&kind) => Box::pin(self.music_page(ask, req)),
            "continueWatching" => Box::pin(self.continue_watching(ask, req)),
            "nextUp" => Box::pin(self.next_up(ask, req)),
            "recommended" => Box::pin(self.recommended(ask, req)),
            "watchLater" => Box::pin(self.watch_later(ask, req)),
            "collection" => Box::pin(self.collection(ask, req)),
            "collections" => Box::pin(self.collections(ask, req)),
            "recentlyAdded" => Box::pin(self.recently_added(ask, req)),
            "server.photos" => Box::pin(self.photos(ask, req)),
            "server.photoPeople" => Box::pin(self.photo_people(ask, req)),
            "recentlyReleased" | "topRated" | "random" | "liked" | "featured" => {
                Box::pin(self.discover(ask, req, kind.clone()))
            }
            "browse" | "genre" | "studio" | "tag" => Box::pin(self.browse(ask, req)),
            "libraries" => Box::pin(self.libraries(ask, req)),
            "genres" => Box::pin(self.genres(ask, req)),
            "books" => Box::pin(self.books(ask, req)),
            "formats" => Box::pin(self.formats(ask, req)),
            "albums" | "artists" => Box::pin(self.music(ask, req, kind.clone())),
            "songs" => Box::pin(self.songs(ask, req)),
            "games" => Box::pin(self.games(ask, req)),
            "tracks" => Box::pin(self.tracks(ask, req)),
            "continuePlaying" => Box::pin(self.continue_playing(ask, req)),
            "credits" => Box::pin(self.credits(ask, req)),
            "filmography" => Box::pin(self.filmography(ask, req)),
            "episodes" => Box::pin(self.episodes(ask, req)),
            "similar" => Box::pin(self.similar(ask, req)),
            "versions" => Box::pin(self.versions(ask, req)),
            "listsFor" => Box::pin(self.lists_for(ask, req)),
            "newList" | "server.newPlaylistName" => Box::pin(async {
                Ok(cut(vec![field_row()], &ws::SourceRequest { limit: 1, ..ws::SourceRequest::default() }))
            }),
            "year" => Box::pin(self.year(ask, req)),
            "savedView" => Box::pin(self.saved_view(ask, req)),
            "statistics" => Box::pin(self.statistics(ask, req)),
            "server.musicQuick" | "server.musicYourArtists" | "server.musicNewest" => {
                Box::pin(self.music_row(ask, req, kind.clone()))
            }
            "server.musicMixes" | "server.musicGenreMixes" => Box::pin(self.music_mixes(ask, req, kind.clone())),
            "server.musicSongs" => Box::pin(self.music_songs(ask, req)),
            "server.musicRediscover" | "server.musicMoreBy" => Box::pin(self.music_row(ask, req, kind.clone())),
            // The server's own pages still ask by their names for these two.
            "playlists" | "server.musicPlaylists" => Box::pin(self.playlists(ask, req)),
            "server.continueListening" => Box::pin(self.continue_listening(ask, req)),
            "server.musicBuiltInLists" => Box::pin(self.built_in_lists(ask, req)),
            "musicVideos" | "server.musicVideos" => Box::pin(self.music_videos(ask, req)),
            "server.commercials" => Box::pin(self.commercials(ask, req)),
            "brands" => Box::pin(self.brands(ask, req)),
            "creators" => Box::pin(self.creators(ask, req)),
            "comments" => Box::pin(self.comments(ask, req)),
            "markers" => Box::pin(self.markers(ask, req)),
            "search" => Box::pin(self.search(ask, req)),
            "recentSearches" => Box::pin(self.recent_searches(ask, req)),
            "matchQueue" => Box::pin(self.match_queue(ask, req)),
            "watchOptions" => Box::pin(self.watch_options(ask, req)),
            "transcodeManagerSettings" => self.transcode_manager(ask, req, false),
            "transcodeManagerActions" => self.transcode_manager(ask, req, true),
            // Never an empty answer: the section says it failed, not that there is nothing.
            _ => {
                let other = kind.clone();
                Box::pin(
                    async move { Err(ws::SourceError::Failed(format!("This server doesn't answer {other} yet."))) },
                )
            }
        }
    }

    async fn continue_watching(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let want_media = req.source.text_or("media", "all");
        let library = number(&req.source, "library");
        let kinds = self.shown(ask).library_kinds().await;
        let found = self.library.continue_watching(&ask.viewer, 100).await.map_err(failed)?;
        let kept: Vec<_> = found
            .into_iter()
            .filter(|i| {
                let game = i.module_kind.as_deref() == Some("game")
                    || kinds.get(&i.library_id) == Some(&wms_core::LibraryKind::Games);
                let media = match i.kind {
                    _ if game => "play",
                    ItemKind::Book | ItemKind::Comic => "read",
                    ItemKind::Track => "listen",
                    _ => "watch",
                };
                library.is_none_or(|l| i.library_id == l) && (want_media == "all" || want_media == media)
            })
            .collect();
        let shown = self.shown(ask).items(kept).await.map_err(failed)?;
        Ok(cut(can_leave(shown), &req))
    }

    /// The games part way through, the latest first: what [`Self::continue_watching`] reads, kept to games.
    async fn continue_playing(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let library = number(&req.source, "library");
        let found = self.library.continue_watching(&ask.viewer, 100).await.map_err(failed)?;
        let kinds = self.shown(ask).library_kinds().await;
        let kept: Vec<_> = found
            .into_iter()
            .filter(|i| library.is_none_or(|l| i.library_id == l))
            .filter(|i| {
                i.module_kind.as_deref() == Some("game")
                    || kinds.get(&i.library_id) == Some(&wms_core::LibraryKind::Games)
            })
            .collect();
        let shown = self.shown(ask).items(kept).await.map_err(failed)?;
        Ok(cut(can_leave(shown), &req))
    }

    async fn next_up(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let asked = u32::try_from((req.offset + req.limit + 1).min(100)).unwrap_or(100);
        let found = self.library.next_up(&ask.viewer, asked).await.map_err(failed)?;
        Ok(cut(can_leave(self.shown(ask).items(found).await.map_err(failed)?), &req))
    }

    async fn recommended(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let asked = u32::try_from((req.offset + req.limit).min(50)).unwrap_or(50);
        let (found, because) = self.library.recommended(&ask.viewer, asked).await.map_err(failed)?;
        let mut result = cut(self.shown(ask).items(found).await.map_err(failed)?, &req);
        result.reason = because;
        Ok(result)
    }

    async fn watch_later(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let mine = ask.viewer.account.id;
        let list = self.library.collections(&ask.viewer).await.map_err(failed)?;
        let Some(list) = list.into_iter().find(|c| c.system.as_deref() == Some("watchlater") && c.owner_id == mine)
        else {
            return Ok(ws::SourceResult::default());
        };
        self.collection_page(ask, list.id, list.count, &req).await
    }

    async fn collection(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(id) = number(&req.source, "collection") else { return Ok(ws::SourceResult::default()) };
        let found = self.library.collection(&ask.viewer, id).await.map_err(failed)?;
        self.collection_page(ask, id, found.count, &req).await
    }

    async fn collection_page(
        &self,
        ask: &Ask,
        id: i64,
        count: i64,
        req: &ws::SourceRequest,
    ) -> Result<ws::SourceResult, ws::SourceError> {
        let asked = u32::try_from((req.limit + 1).min(200)).unwrap_or(200);
        let offset = u32::try_from(req.offset).unwrap_or(u32::MAX);
        let mut found = self.library.collection_items(&ask.viewer, id, asked, offset).await.map_err(failed)?;
        let more = found.len() > req.limit;
        found.truncate(req.limit);
        let shown = self.shown(ask).items(found).await.map_err(failed)?;
        Ok(ws::SourceResult {
            more,
            total: usize::try_from(count).unwrap_or(0),
            items: shown,
            ..ws::SourceResult::default()
        })
    }

    /// Every collection the viewer can see; with a library, its film series and those that hold something of it that
    /// they may see.
    async fn collections(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        if number(&req.source, "library").is_none() {
            let list = self.library.collections(&ask.viewer).await.map_err(failed)?;
            let all = list.iter().filter(|c| c.system.is_none()).map(collection_card).collect();
            return Ok(cut(all, &req));
        }
        let Some((library, _)) = self.library_of(ask, &req.source).await else {
            return Ok(ws::SourceResult::default());
        };
        let shelves = self.page_of(ask, library).await.map_err(failed)?;
        let lists = self.library.collections_of(&ask.viewer, library).await.map_err(failed)?;
        // A series someone made a collection of is listed once, as that collection.
        let made = |name: &str| {
            let name = name.to_lowercase();
            lists.iter().any(|l| l.rule.as_ref().is_some_and(|r| r.series.to_lowercase() == name))
        };
        let mut all: Vec<ws::Item> = shelves
            .collections
            .iter()
            .filter(|c| c.collection.is_none() && !made(&c.name))
            .cloned()
            .enumerate()
            .map(|(n, c)| ws::Item {
                id: format!("series-{n}"),
                kind: "collection".into(),
                count: c.count,
                icon: "collection".into(),
                route: format!("/library/{library}?series={}", encode(&c.name)),
                images: c
                    .picture
                    .map(|p| ("backdrop".to_owned(), format!("/api/v2/pictures/{p}")))
                    .into_iter()
                    .collect(),
                title: c.name,
                ..ws::Item::default()
            })
            .collect();
        all.extend(lists.iter().map(collection_card));
        Ok(cut(all, &req))
    }

    async fn recently_added(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let mut query = Browse { sort: BrowseSort::Added, offset: req.offset, limit: want(&req), ..Browse::default() };
        query.added_since = number(&req.source, "days")
            .map(|days| jiff::Timestamp::now().as_second() - days.clamp(1, 366) * 24 * 60 * 60);
        let kinds = self.shown(ask).library_kinds().await;
        // A games library holds whatever its module says a game is: everything at its top is one.
        let mut games = false;
        if let Some(id) = number(&req.source, "library") {
            let Some(kind) = kinds.get(&id) else { return Ok(ws::SourceResult::default()) };
            query.library = Some(id);
            query.kinds = kinds_for(*kind);
            games = *kind == wms_core::LibraryKind::Games;
        } else if let Some(word) = Some(req.source.text("kind")).filter(|w| !w.is_empty()) {
            let of_kind: Vec<i64> = kinds.iter().filter(|(_, k)| k.word() == word).map(|(id, _)| *id).collect();
            let Some(first) = of_kind.first().and_then(|id| kinds.get(id)) else {
                return Ok(ws::SourceResult::default());
            };
            query.libraries = of_kind;
            query.kinds = kinds_for(*first);
        } else {
            query.kinds = vec![
                ItemKind::Movie,
                ItemKind::Show,
                ItemKind::Album,
                ItemKind::Book,
                ItemKind::Comic,
                ItemKind::Video,
            ];
        }
        if query.kinds.is_empty() && !games {
            return Ok(ws::SourceResult::default());
        }
        self.browsed(ask, query, &req).await
    }

    /// Photos by the day they were taken: all of them, or with `then` those of this week in past years.
    async fn photos(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let library = number(&req.source, "library");
        if req.source.text("part") != "then" {
            let query = Browse {
                library,
                kinds: vec![ItemKind::Photo],
                pictured: Some(req.source.text("pictured").to_owned()).filter(|n| !n.is_empty()),
                sort: BrowseSort::Taken,
                offset: req.offset,
                limit: want(&req),
                ..Browse::default()
            };
            return self.browsed(ask, query, &req).await;
        }
        let today = jiff::ZonedDateTime::now().date();
        let found = self.library.photos_then(&ask.viewer, library, today).await.map_err(failed)?;
        let (items, years): (Vec<_>, Vec<i64>) = found.into_iter().unzip();
        let mut shown = self.shown(ask).items(items).await.map_err(failed)?;
        for (item, years) in shown.iter_mut().zip(years) {
            item.title = wms_words::counted("{count} year ago", "{count} years ago", years.unsigned_abs());
        }
        Ok(cut(shown, &req))
    }

    /// The people named in a photo library's files. Pressing one shows the photos they are in.
    async fn photo_people(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(library) = number(&req.source, "library") else { return Ok(ws::SourceResult::default()) };
        let found = self.library.photo_people(&ask.viewer, Some(library)).await.map_err(failed)?;
        let shown = found.into_iter().enumerate().map(|(n, person)| {
            let name: String = person.name.bytes().map(|b| format!("%{b:02X}")).collect();
            let mut item = ws::Item {
                id: format!("photo-person-{n}"),
                kind: "view".into(),
                title: wms_words::isolate(&person.name),
                subtitle: wms_words::counted("{count} photo", "{count} photos", person.photos.unsigned_abs()),
                action: Some(ws::Action::navigate(format!("/library/{library}?pictured={name}"))),
                ..ws::Item::default()
            };
            let url = format!("/api/v2/pictures/{}-poster", person.newest);
            item.images.insert("square".into(), url.clone());
            item.images.insert("poster".into(), url);
            item
        });
        Ok(cut(shown.collect(), &req))
    }

    pub(crate) async fn browsed(
        &self,
        ask: &Ask,
        query: Browse,
        req: &ws::SourceRequest,
    ) -> Result<ws::SourceResult, ws::SourceError> {
        if self.looked_up(ask, &query).await? {
            return Ok(ws::SourceResult::default());
        }
        let found = self.library.browse(&ask.viewer, query).await.map_err(failed)?;
        let shown = self.shown(ask).items(found.items.clone()).await.map_err(failed)?;
        Ok(paged(&found, shown, req))
    }

    /// For a section asked to start at a letter: says how far into this list the letter begins, if the list is in order
    /// of name and nobody said so yet. The section is then drawn again from there.
    pub(crate) async fn looked_up(&self, ask: &Ask, query: &Browse) -> Result<bool, ws::SourceError> {
        let Some(jump) = ask.kept.jump().filter(|j| j.offset().is_none()) else { return Ok(false) };
        let letter = wms_library::Letter::parse(jump.letter.encode_utf8(&mut [0; 4]));
        let (Some(letter), BrowseSort::Title) = (letter, query.sort) else { return Ok(false) };
        jump.found_at(self.library.starts_at(&ask.viewer, query.clone(), letter).await.map_err(failed)?);
        Ok(true)
    }

    /// The sources that are a browse with their own order: newest releases, best scored, a shuffle, what is liked, and
    /// what is worth putting first.
    async fn discover(
        &self,
        ask: &Ask,
        req: ws::SourceRequest,
        kind: String,
    ) -> Result<ws::SourceResult, ws::SourceError> {
        let mut query = Browse {
            library: number(&req.source, "library"),
            kinds: vec![ItemKind::Movie, ItemKind::Show],
            offset: req.offset,
            limit: want(&req),
            ..Browse::default()
        };
        match kind.as_str() {
            "recentlyReleased" => query.sort = BrowseSort::Newest,
            "topRated" => {
                query.sort = BrowseSort::Rating;
                query.min_rating = Some(req.source.int("minRating", 0) as f64).filter(|r| *r > 0.0);
            }
            "random" => {
                query.sort = BrowseSort::Shuffle;
                query.seed = seed(req.source.text("reshuffle"), ask);
                query.watched = match req.source.text("watched") {
                    "yes" => Some(true),
                    "no" => Some(false),
                    _ => None,
                };
            }
            "liked" => {
                query.liked = true;
                query.sort = BrowseSort::Added;
                query.kinds = match req.source.text_or("media", "all") {
                    "watch" => vec![ItemKind::Movie, ItemKind::Show, ItemKind::Episode, ItemKind::Video],
                    "read" => vec![ItemKind::Book, ItemKind::Comic],
                    "listen" => vec![ItemKind::Track, ItemKind::Album],
                    "play" => return Ok(ws::SourceResult::default()),
                    _ => vec![
                        ItemKind::Movie,
                        ItemKind::Show,
                        ItemKind::Episode,
                        ItemKind::Video,
                        ItemKind::Track,
                        ItemKind::Album,
                        ItemKind::Book,
                        ItemKind::Comic,
                    ],
                };
            }
            _ => {
                // Featured: what has a backdrop to put in front, the newest first; what has a poster when none has. A
                // title with neither is never featured, so with none the section is left out.
                query.sort = BrowseSort::Added;
                query.kinds = vec![ItemKind::Movie, ItemKind::Video];
                query.limit = want(&req).min(40);
                let mut with = query.clone();
                with.with_backdrop = true;
                query.with_poster = true;
                let found = self.library.browse(&ask.viewer, with).await.map_err(failed)?;
                let found = if found.items.is_empty() {
                    self.library.browse(&ask.viewer, query).await.map_err(failed)?
                } else {
                    found
                };
                let mut shown = self.shown(ask).items(found.items.clone()).await.map_err(failed)?;
                for (item, out) in found.items.iter().zip(&mut shown) {
                    self.scene_behind(ask, item, out).await?;
                }
                let mut result = paged(&found, shown, &req);
                result.more = false;
                return Ok(result);
            }
        }
        let mut result = self.browsed(ask, query, &req).await?;
        if kind == "random" {
            result.more = false;
        }
        Ok(result)
    }

    /// What a filter bar chose, over what the source says: the library page's own engine.
    async fn browse(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let all = merged(&req.source, &req.filter);
        let text = |key: &str| Some(all.text(key).to_owned()).filter(|t| !t.is_empty());
        let mut query = narrowed(
            &all,
            Browse {
                search: text("search"),
                reading: text("reading"),
                format: text("format"),
                sort: sort_of(all.text("sort")),
                descending: all.flag("desc", false),
                seed: seed("daily", ask),
                offset: req.offset,
                limit: want(&req),
                ..Browse::default()
            },
        );
        query.kinds = vec![ItemKind::Movie, ItemKind::Show];
        let mut games = false;
        if let Some(id) = number(&all, "library") {
            let Some(kind) = self.shown(ask).library_kinds().await.get(&id).copied() else {
                return Ok(ws::SourceResult::default());
            };
            query.library = Some(id);
            query.kinds = kinds_for(kind);
            games = kind == wms_core::LibraryKind::Games;
        }
        // What the page's own source holds, then what the filter bar chose of it.
        match all.text("kind") {
            "video" => {
                query.kinds = vec![ItemKind::Movie, ItemKind::Video];
                query.on_disc = Some(wms_library::OnDisc::No);
            }
            "dvd" => query.on_disc = Some(wms_library::OnDisc::Dvd),
            "bluray" => query.on_disc = Some(wms_library::OnDisc::Bluray),
            "disc" => query.on_disc = Some(wms_library::OnDisc::Any),
            "show" => query.kinds = vec![ItemKind::Show],
            _ => {}
        }
        match all.text("titles") {
            "video" => query.kinds = vec![ItemKind::Movie, ItemKind::Video],
            "show" => query.kinds = vec![ItemKind::Show],
            "disc" => {
                query.kinds = vec![ItemKind::Movie, ItemKind::Video];
                query.on_disc = Some(wms_library::OnDisc::Any);
            }
            _ => {}
        }
        if query.kinds.is_empty() && !games {
            return Ok(ws::SourceResult::default());
        }
        self.browsed(ask, query, &req).await
    }

    /// What a library of commercials that is kept off the menus holds, for whoever looks after the server: each with its
    /// length, and played when it is chosen. Nobody else is told of any.
    async fn commercials(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let library = self.library_of(ask, &req.source).await;
        let Some((library, wms_core::LibraryKind::Commercials)) = library.filter(|_| ask.viewer.is_admin()) else {
            return Ok(ws::SourceResult::default());
        };
        let all = merged(&req.source, &req.filter);
        let query = Browse {
            library: Some(library),
            kinds: kinds_for(wms_core::LibraryKind::Commercials),
            search: Some(all.text("search").to_owned()).filter(|t| !t.is_empty()),
            off_the_menus: true,
            sort: BrowseSort::Title,
            offset: req.offset,
            limit: want(&req),
            ..Browse::default()
        };
        let mut result = self.browsed(ask, query, &req).await?;
        for item in &mut result.items {
            item.kind = "video".into();
            item.icon = "play".into();
            item.trailing =
                if item.runtime_sec > 0.0 { clock((item.runtime_sec * 1000.0) as i64) } else { String::new() };
            // A look at it, from its start: it isn't something to go on with, and it has no page worth opening.
            (item.progress, item.resume_sec) = (0.0, 0.0);
            item.route.clear();
            // The year is in most of their names already.
            item.subtitle.clear();
        }
        Ok(result)
    }

    async fn libraries(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let mut list = self.core.libraries(&ask.viewer).await.map_err(|e| ws::SourceError::Failed(e.to_string()))?;
        list.sort_by_key(|l| !wms_screens::opened_daily(l.kind.word()));
        let want_kind = req.source.text("kind").to_owned();
        let mut all = Vec::new();
        for l in list.into_iter().filter(|l| want_kind.is_empty() || l.kind.word() == want_kind) {
            // Commercials are kept off the menus unless the owner shows them; they can still be opened by number.
            if l.kind == wms_core::LibraryKind::Commercials
                && !self.library.switches(l.id).await.is_ok_and(|s| s.show_main)
            {
                continue;
            }
            // The best scored few: the first of them that has a picture draws the library's card. The browse holds the
            // viewer's limits, so the card never shows what they may not see.
            let query = Browse {
                library: Some(l.id),
                kinds: kinds_for(l.kind),
                sort: BrowseSort::Rating,
                limit: 12,
                ..Browse::default()
            };
            let found = if query.kinds.is_empty() {
                Found::default()
            } else {
                self.library.browse(&ask.viewer, query).await.unwrap_or_default()
            };
            let count = found.total;
            let pictured = self.shown(ask).items(found.items).await.map_err(failed)?;
            let pictured = pictured.into_iter().map(|i| i.images).find(|i| !i.is_empty()).unwrap_or_default();
            let mut images: std::collections::BTreeMap<String, String> = Default::default();
            if let Some(p) = pictured.get("backdrop").or_else(|| pictured.get("poster")) {
                images.insert("backdrop".into(), p.clone());
            }
            if let Some(p) = pictured.get("poster") {
                images.insert("poster".into(), p.clone());
            }
            all.push(ws::Item {
                id: format!("lib{}", l.id),
                kind: "library".into(),
                title: l.name.clone(),
                count: i64::try_from(count).unwrap_or(0),
                icon: ws::library_icon(l.kind.word()).into(),
                route: format!("/library/{}", l.id),
                images,
                ..ws::Item::default()
            });
        }
        Ok(cut(all, &req))
    }

    async fn genres(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(library) = number(&req.source, "library") else { return Ok(ws::SourceResult::default()) };
        let shelves = self.page_of(ask, library).await.map_err(failed)?;
        let all = shelves
            .categories
            .iter()
            .cloned()
            .map(|g| ws::Item {
                id: format!("genre-{}", g.name),
                kind: "genre".into(),
                route: format!("/library/{library}?genre={}", encode(&g.name)),
                count: g.count,
                images: g
                    .pictures
                    .first()
                    .map(|p| ("backdrop".to_owned(), format!("/api/v2/pictures/{p}")))
                    .into_iter()
                    .collect(),
                title: g.name,
                ..ws::Item::default()
            })
            .collect();
        Ok(cut(all, &req))
    }

    async fn books(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let all = merged(&req.source, &req.filter);
        let text = |key: &str| Some(all.text(key).to_owned()).filter(|t| !t.is_empty() && t != "all");
        let Some((library, _)) = self.library_of(ask, &all).await else { return Ok(ws::SourceResult::default()) };
        let query = Browse {
            library: Some(library),
            kinds: vec![ItemKind::Book, ItemKind::Comic],
            series: text("series"),
            artist: text("author"),
            format: text("format"),
            reading: text("reading"),
            // Not through `text`: somebody may well search for "all".
            search: Some(all.text("search").to_owned()).filter(|t| !t.is_empty()),
            year: number(&all, "year"),
            decade: number(&all, "decade"),
            sort: sort_of(all.text("sort")),
            descending: all.flag("desc", false),
            offset: req.offset,
            limit: want(&req),
            ..Browse::default()
        };
        self.browsed(ask, query, &req).await
    }

    async fn formats(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(id) = title_id(&req.source, "item") else { return Ok(ws::SourceResult::default()) };
        let item = self.library.item(&ask.viewer, id).await.map_err(failed)?;
        if !matches!(item.kind, ItemKind::Book | ItemKind::Comic) {
            return Ok(ws::SourceResult::default());
        }
        let files = self.library.formats_of(&ask.viewer, id).await.map_err(failed)?;
        let mut seen = BTreeSet::new();
        let mut all = Vec::new();
        for (n, (format, size)) in files.into_iter().enumerate() {
            if !seen.insert(format.clone()) {
                continue;
            }
            let opens = Some("Opens in the reader").filter(|_| n == 0).map(str::to_owned);
            let subtitle = [opens, size_words(size)].into_iter().flatten().collect::<Vec<_>>().join(" \u{b7} ");
            let mut row = ws::Item {
                id: if n == 0 { "own".into() } else { format!("f-{format}") },
                kind: "view".into(),
                title: format.to_uppercase(),
                icon: "book".into(),
                subtitle,
                ..ws::Item::default()
            };
            if n == 0 {
                row.badges.push("Opens".into());
            }
            all.push(row);
        }
        Ok(cut(all, &req))
    }

    /// The rows of a music library's front page that are titles: the quick tiles, the newest albums, the person's artists
    /// and the albums to come back to.
    async fn music_row(
        &self,
        ask: &Ask,
        req: ws::SourceRequest,
        kind: String,
    ) -> Result<ws::SourceResult, ws::SourceError> {
        let Some((library, _)) = self.library_of(ask, &req.source).await else {
            return Ok(ws::SourceResult::default());
        };
        let ids = match kind.as_str() {
            "server.musicQuick" => self.library.music_quick(&ask.viewer, Some(library)).await,
            // An album is new here only with a song in it that this person may hear.
            "server.musicNewest" => {
                let limit = number(&req.source, "limit").and_then(|n| u32::try_from(n).ok());
                let query =
                    AlbumQuery { library: Some(library), sort: AlbumSort::Added, limit, ..AlbumQuery::default() };
                self.library.albums(&ask.viewer, query).await.map(|l| l.rows.into_iter().map(|a| a.id).collect())
            }
            "server.musicRediscover" => {
                let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
                let now = now.map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
                // What they played most and then left comes first.
                let (back, _) = self.library.music_next(&ask.viewer, Some(library), now).await.map_err(failed)?;
                // Nothing the row of the newest albums shows on the same page.
                let newest = AlbumQuery {
                    library: Some(library),
                    sort: AlbumSort::Added,
                    limit: Some(wms_screens::NEWEST_ALBUMS),
                    ..AlbumQuery::default()
                };
                let newest = self.library.albums(&ask.viewer, newest).await.map_err(failed)?;
                let shown: Vec<i64> = newest.rows.into_iter().map(|a| a.id).collect();
                let mut ids: Vec<i64> = back.into_iter().map(|a| a.id).filter(|id| !shown.contains(id)).collect();
                let besides = shown.into_iter().chain(ids.iter().copied()).collect();
                self.library.music_rediscover(&ask.viewer, Some(library), besides, now).await.map(|more| {
                    ids.extend(more);
                    ids.truncate(MOST_BACK);
                    ids
                })
            }
            "server.musicMoreBy" => {
                let next = self.library.music_next(&ask.viewer, Some(library), 0).await;
                next.map(|(_, more)| more.into_iter().map(|a| a.id).collect())
            }
            _ => self.library.music_your_artists(&ask.viewer, Some(library)).await,
        }
        .map_err(failed)?;
        let found = self.library.items_by_ids(&ask.viewer, ids).await.map_err(failed)?;
        // A row of a few albums to come back to says nothing.
        if kind == "server.musicRediscover" && found.len() < FEWEST {
            return Ok(ws::SourceResult::default());
        }
        Ok(cut(self.shown(ask).items(found).await.map_err(failed)?, &req))
    }

    /// Mixes: of the artists the person plays, or of the library's genres and decades. Pressing one plays its seed
    /// song's station (`params.radio`).
    async fn music_mixes(
        &self,
        ask: &Ask,
        req: ws::SourceRequest,
        kind: String,
    ) -> Result<ws::SourceResult, ws::SourceError> {
        let Some((library, _)) = self.library_of(ask, &req.source).await else {
            return Ok(ws::SourceResult::default());
        };
        let own = kind == "server.musicMixes";
        let mixes = if own {
            self.library.music_made_for_you(&ask.viewer, Some(library)).await
        } else {
            self.library.music_library_mixes(&ask.viewer, Some(library)).await
        }
        .map_err(failed)?;
        if !own && mixes.len() < FEWEST {
            return Ok(ws::SourceResult::default());
        }
        let no_play = self.shown(ask).no_play().await;
        // The mixes made ahead for the day come first; pressing one plays its songs in their order.
        let daily = match own {
            true => self.library.daily_mixes(&ask.viewer, Some(library)).await.map_err(failed)?,
            false => Vec::new(),
        };
        let daily = daily.into_iter().filter_map(|mix| {
            let ids: Vec<String> = mix.songs.iter().map(|s| s.id.to_string()).collect();
            let mut item = ws::Item {
                id: format!("daily-{}", mix.number),
                kind: "mix".into(),
                title: format!("Daily mix {}", mix.number),
                subtitle: mix.artists.join(", "),
                ..ws::Item::default()
            };
            if let Some(picture) = mix.covers.first() {
                let url = format!("/api/v2/pictures/{picture}-poster");
                item.images.insert("poster".into(), url.clone());
                item.images.insert("square".into(), url);
            }
            if !no_play {
                let action = ws::Action::play(ids.first()?.clone()).with("queue", ids).with("start", 0);
                item.action = Some(action.clone());
                item.actions = vec![ws::ItemAction {
                    id: "play".into(),
                    label: "Play".into(),
                    action: Some(action),
                    ..ws::ItemAction::default()
                }];
            }
            Some(item)
        });
        let daily: Vec<ws::Item> = daily.collect();
        let shown = mixes.into_iter().map(|mix| {
            let id = mix.seed.to_string();
            let mut item = ws::Item {
                id: id.clone(),
                kind: "mix".into(),
                subtitle: other_names(&mix.artists, &mix.title),
                title: mix.title,
                ..ws::Item::default()
            };
            if let Some(picture) = mix.picture {
                let url = format!("/api/v2/pictures/{picture}-poster");
                item.images.insert("poster".into(), url.clone());
                item.images.insert("square".into(), url);
            }
            if !no_play {
                let action = ws::Action::play(id).with("radio", true);
                item.action = Some(action.clone());
                item.actions = vec![ws::ItemAction {
                    id: "play".into(),
                    label: "Play".into(),
                    action: Some(action),
                    ..ws::ItemAction::default()
                }];
            }
            item
        });
        Ok(cut(daily.into_iter().chain(shown).collect(), &req))
    }

    /// The songs of a front page's row. Pressing one plays it; its song and album pages are among its actions, and it
    /// shows its album's cover.
    async fn music_songs(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some((library, _)) = self.library_of(ask, &req.source).await else {
            return Ok(ws::SourceResult::default());
        };
        let view = match req.source.text("view") {
            "played" => SongView::MostPlayed,
            "recent" => SongView::Recent,
            "liked" => SongView::Liked,
            _ => return Ok(ws::SourceResult::default()),
        };
        let limit = u32::try_from(number(&req.source, "limit").unwrap_or(24).clamp(1, 100)).unwrap_or(24);
        let query = SongQuery { library: Some(library), view, limit: Some(limit), ..SongQuery::default() };
        let songs = self.library.songs(&ask.viewer, query).await.map_err(failed)?.rows;
        let ids = songs.iter().map(|s| s.id).collect();
        let found = self.library.items_by_ids(&ask.viewer, ids).await.map_err(failed)?;
        let mut shown = self.shown(ask).items(found).await.map_err(failed)?;
        // Pressing a song plays the row from it on.
        let row: Vec<String> = shown.iter().filter(|i| !i.play_id.is_empty()).map(|i| i.play_id.clone()).collect();
        for item in &mut shown {
            let Some(song) = songs.iter().find(|s| s.id.to_string() == item.id) else { continue };
            item.images.remove("poster");
            item.images.remove("square");
            item.poster_titled = false;
            if let Some(picture) = song.picture_of {
                let url = format!("/api/v2/pictures/{picture}-poster");
                item.images.insert("poster".into(), url.clone());
                item.images.insert("square".into(), url);
            }
            let mut links = vec![("song", "Go to song", item.route.clone())];
            if let Some(album) = &song.album {
                let by = song.album_artist.as_deref().or(song.artist.as_deref()).unwrap_or_default();
                let route = format!("/album/{}?artist={}&album={}", song.library_id, encode(by), encode(album));
                links.push(("album", "Go to album", route));
            }
            // Over their screen time, nothing plays: pressing opens the song.
            if !item.play_id.is_empty() {
                let at = row.iter().position(|id| *id == item.play_id).unwrap_or(0);
                let play = ws::Action::play(item.play_id.clone()).with("queue", row.clone()).with("start", at as u64);
                item.action = Some(play.clone());
                item.actions.insert(
                    0,
                    ws::ItemAction {
                        id: "play".into(),
                        label: "Play".into(),
                        action: Some(play),
                        ..ws::ItemAction::default()
                    },
                );
            }
            item.actions.extend(links.into_iter().map(|(id, label, route)| ws::ItemAction {
                id: id.into(),
                label: label.into(),
                action: Some(ws::Action::navigate(route)),
                ..ws::ItemAction::default()
            }));
            item.actions.extend(crate::music::to_playlist(ask, &item.id));
            let by = song.album_artist.as_deref().or(song.artist.as_deref());
            item.actions.extend(crate::music::to_artist(song.library_id, by));
        }
        Ok(cut(shown, &req))
    }

    /// What was begun and not finished in a library: albums, audiobooks and long tracks, the latest first, each with its
    /// artist, how far it is and a Resume. A music library's takes in the audiobooks too.
    async fn continue_listening(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some((library, kind)) = self.library_of(ask, &req.source).await else {
            return Ok(ws::SourceResult::default());
        };
        let mut libraries = vec![library];
        if kind == wms_core::LibraryKind::Music {
            let books = wms_core::LibraryKind::Audiobooks;
            libraries
                .extend(self.shown(ask).library_kinds().await.into_iter().filter(|(_, k)| *k == books).map(|l| l.0));
        }
        let limit = u32::try_from(number(&req.source, "limit").unwrap_or(20).clamp(1, 50)).unwrap_or(20);
        let begun = self.library.begun_listening(&ask.viewer, libraries, limit).await.map_err(failed)?;
        let ids = begun.iter().map(|b| b.item).collect();
        let found = self.library.items_by_ids(&ask.viewer, ids).await.map_err(failed)?;
        let mut shown = self.shown(ask).items(found).await.map_err(failed)?;
        let no_play = self.shown(ask).no_play().await;
        for item in &mut shown {
            let Some(at) = begun.iter().find(|b| b.item.to_string() == item.id) else { continue };
            item.progress = at.percent;
            let percent = format!("{}%", (at.percent * 100.0).floor());
            item.subtitle = if item.artist.is_empty() { percent } else { format!("{} \u{b7} {percent}", item.artist) };
            if no_play {
                continue;
            }
            let resume = ws::Action::play(at.track.to_string()).with("resume", true);
            item.play_id = at.track.to_string();
            item.resume_sec = at.position_ms as f64 / 1000.0;
            item.can = vec!["play".into()];
            item.action = Some(resume.clone());
            let button = |id: &str, label: &str, action: ws::Action| ws::ItemAction {
                id: id.into(),
                label: label.into(),
                action: Some(action),
                ..ws::ItemAction::default()
            };
            item.actions.insert(0, button("resume", "Resume", resume));
            if at.item != at.track {
                item.actions.push(button("album", "Go to album", ws::Action::navigate(item.route.clone())));
            }
        }
        Ok(cut(shown, &req))
    }

    /// The lists a music library has of its own accord: what this person liked, plays most and played lately. One with
    /// no song in it is left out.
    async fn built_in_lists(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some((library, _)) = self.library_of(ask, &req.source).await else {
            return Ok(ws::SourceResult::default());
        };
        let guest = ask.viewer.account.role == wms_core::Role::Guest;
        let lists = [
            ("liked", "Liked songs", "heart", "liked-songs", BrowseSort::Added),
            ("played", "Most played", "fire", "most-played-songs", BrowseSort::Plays),
            ("recent", "Played lately", "clock", "played-lately-songs", BrowseSort::Played),
        ];
        let mut all = Vec::new();
        for (view, title, icon, tab, sort) in lists.into_iter().filter(|l| !(guest && l.0 == "liked")) {
            let query = Browse {
                library: Some(library),
                kinds: vec![ItemKind::Track],
                liked: view == "liked",
                played: view != "liked",
                sort,
                limit: 1,
                ..Browse::default()
            };
            let found = self.library.browse(&ask.viewer, query).await.map_err(failed)?;
            let count = u64::try_from(found.total).unwrap_or(0);
            let Some(first) = self.shown(ask).items(found.items).await.map_err(failed)?.into_iter().next() else {
                continue;
            };
            all.push(ws::Item {
                id: format!("built-in-{view}"),
                kind: "collection".into(),
                title: title.into(),
                subtitle: wms_words::counted("{count} song", "{count} songs", count),
                count: i64::try_from(count).unwrap_or(0),
                icon: icon.into(),
                route: format!("/library/{library}?tab={tab}"),
                images: first.images,
                ..ws::Item::default()
            });
        }
        Ok(cut(all, &req))
    }

    /// Albums and artists of a library.
    async fn music(
        &self,
        ask: &Ask,
        req: ws::SourceRequest,
        kind: String,
    ) -> Result<ws::SourceResult, ws::SourceError> {
        let all = merged(&req.source, &req.filter);
        let Some((library, _)) = self.library_of(ask, &all).await else {
            return Ok(ws::SourceResult::default());
        };
        let artists = kind == "artists";
        let text = |key: &str| Some(all.text(key).to_owned()).filter(|t| !t.is_empty());
        // An album's own page doesn't list it again, whether it was opened by its number or by its names.
        let mut exclude = ask.params.get("item").and_then(|s| s.parse().ok());
        if let (None, false, Some(album)) = (exclude, artists, ask.params.get("album")) {
            let by = ask.params.get("artist").map(String::as_str);
            let own = self.library.named(&ask.viewer, library, ItemKind::Album, album, by).await;
            exclude = own.ok().map(|a| a.id);
        }
        let sort = sort_of(all.text_or("sort", if artists { "title" } else { "added" }));
        // The artist chosen on a library's page, which the catalogue's filters don't carry.
        let chosen = ask.params.get("artist").filter(|_| !artists && all.flag("filterable", false)).cloned();
        let query = Browse {
            library: Some(library),
            kinds: vec![if artists { ItemKind::Artist } else { ItemKind::Album }],
            somebody: artists,
            artist: text("artist").or(chosen.filter(|a| !a.is_empty())),
            genre: text("genre"),
            year: number(&all, "year"),
            decade: number(&all, "decade"),
            search: text("search"),
            sort,
            descending: all.flag("desc", false),
            // What was never played has no place among what was.
            played: matches!(sort, BrowseSort::Played | BrowseSort::Plays),
            exclude,
            offset: req.offset,
            limit: want(&req),
            ..Browse::default()
        };
        self.browsed(ask, query, &req).await
    }

    /// A music library's songs: every one, those the person liked, and what they play.
    async fn songs(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let all = merged(&req.source, &req.filter);
        let Some((library, _)) = self.library_of(ask, &all).await else { return Ok(ws::SourceResult::default()) };
        let text = |key: &str| Some(all.text(key).to_owned()).filter(|t| !t.is_empty());
        let view = all.text_or("view", "all");
        let own = match view {
            "played" => Some(BrowseSort::Plays),
            "recent" => Some(BrowseSort::Played),
            "newest" => Some(BrowseSort::Added),
            _ => None,
        };
        let query = Browse {
            library: Some(library),
            kinds: vec![ItemKind::Track],
            genre: text("genre"),
            year: number(&all, "year"),
            decade: number(&all, "decade"),
            search: text("search"),
            liked: view == "liked",
            played: matches!(view, "played" | "recent"),
            sort: own.unwrap_or_else(|| sort_of(all.text_or("sort", "added"))),
            descending: own.is_none() && all.flag("desc", false),
            offset: req.offset,
            limit: want(&req),
            ..Browse::default()
        };
        if self.looked_up(ask, &query).await? {
            return Ok(ws::SourceResult::default());
        }
        let found = self.library.browse(&ask.viewer, query).await.map_err(failed)?;
        let mut shown = self.shown(ask).items(found.items.clone()).await.map_err(failed)?;
        self.song_actions(ask, &mut shown).await?;
        Ok(paged(&found, shown, &req))
    }

    async fn tracks(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some((library, _)) = self.library_of(ask, &req.source).await else {
            return Ok(ws::SourceResult::default());
        };
        let artist = Some(req.source.text("artist").to_owned()).filter(|a| !a.is_empty());
        let mut query = Browse {
            library: Some(library),
            kinds: vec![ItemKind::Track],
            offset: req.offset,
            limit: want(&req),
            sort: BrowseSort::Number,
            ..Browse::default()
        };
        if req.source.contains_key("album") {
            // One album's songs, in order.
            let album = self
                .library
                .named(&ask.viewer, library, ItemKind::Album, req.source.text("album"), artist.as_deref())
                .await;
            let Ok(album) = album else { return Ok(ws::SourceResult::default()) };
            query.parent = Some(album.id);
        } else {
            // An artist's page: every album's songs, by title.
            query.artist = artist;
            query.sort = BrowseSort::Title;
        }
        self.browsed(ask, query, &req).await
    }

    async fn credits(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(id) = title_id(&req.source, "item").or_else(|| title_id(&req.source, "show")) else {
            return Ok(ws::SourceResult::default());
        };
        let part = req.source.text_or("part", "all");
        let season = req.source.text("season");
        let credits = match season.parse().ok().filter(|_| title_id(&req.source, "item").is_none()) {
            Some(season) => self.library.season_credits(&ask.viewer, id, season).await,
            None => self.library.credits(&ask.viewer, id).await,
        }
        .map_err(failed)?;
        let mut seen = BTreeSet::new();
        let mut all = Vec::new();
        for c in credits.into_iter().filter(|c| wms_library::credit_in_part(c, part)) {
            if !seen.insert((c.person, c.role.clone(), c.job.clone())) {
                continue;
            }
            let group = wms_library::credit_group(&c).to_owned();
            all.push(ws::Item {
                id: format!("{}-{}-{}", c.person, c.role, all.len()),
                kind: "person".into(),
                subtitle: if c.character.is_empty() { c.job.clone() } else { c.character.clone() },
                route: format!("/person/{}", c.person),
                images: crate::shown::person_images(c.person, c.photo),
                group,
                title: c.name,
                ..ws::Item::default()
            });
        }
        Ok(cut(all, &req))
    }

    async fn filmography(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(person) = number(&req.source, "person") else { return Ok(ws::SourceResult::default()) };
        let found = self
            .library
            .filmography(&ask.viewer, person, req.source.text_or("part", "all"), req.offset, want(&req))
            .await
            .map_err(failed)?;
        let shown = self.shown(ask).items(found.items.clone()).await.map_err(failed)?;
        Ok(paged(&found, shown, &req))
    }

    async fn episodes(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(show) = title_id(&req.source, "show") else { return Ok(ws::SourceResult::default()) };
        let season = Some(req.source.text("season")).filter(|s| !s.is_empty()).and_then(|s| s.parse::<i64>().ok());
        let (found, chosen) =
            self.library.season_episodes(&ask.viewer, show, season, req.offset, want(&req)).await.map_err(failed)?;
        let shown = self.shown(ask).items(found.items.clone()).await.map_err(failed)?;
        let mut result = paged(&found, shown, &req);
        if let Some(n) = chosen {
            result.selected = n.to_string();
        }
        Ok(result)
    }

    /// Titles in the same library that share the title's first genre, best scored first.
    async fn similar(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(id) = title_id(&req.source, "item") else { return Ok(ws::SourceResult::default()) };
        let item = self.library.item(&ask.viewer, id).await.map_err(failed)?;
        // An episode's neighbours are its season.
        let Some(genre) = item
            .genres
            .first()
            .cloned()
            .filter(|_| matches!(item.kind, ItemKind::Movie | ItemKind::Show | ItemKind::Video))
        else {
            return Ok(ws::SourceResult::default());
        };
        let query = Browse {
            library: Some(item.library_id),
            kinds: vec![ItemKind::Movie, ItemKind::Show],
            genre: Some(genre),
            sort: BrowseSort::Rating,
            exclude: Some(id),
            offset: req.offset,
            limit: want(&req),
            ..Browse::default()
        };
        self.browsed(ask, query, &req).await
    }

    /// The files a title plays from: its own, then the versions attached to it. One row for a title with one file.
    async fn versions(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(id) = title_id(&req.source, "item") else { return Ok(ws::SourceResult::default()) };
        let item = self.library.item(&ask.viewer, id).await.map_err(failed)?;
        let no_play = self.shown(ask).no_play().await;
        let others =
            self.library.attached_to(&ask.viewer, id, Some(wms_library::Link::Version)).await.map_err(failed)?;
        let line = |parts: &[Option<String>]| {
            parts.iter().flatten().filter(|p| !p.is_empty()).cloned().collect::<Vec<_>>().join(" \u{b7} ")
        };
        // Every row plays the title, and says which of its files; the title's page and its place stay the main one's.
        let play = |copy: Option<i64>| match copy {
            Some(copy) => ws::Action::play(id.to_string()).with("version", copy.to_string()),
            None => ws::Action::play(id.to_string()),
        };
        let mut all = Vec::new();
        let mut row = |key: String, title: String, subtitle: String, copy: Option<i64>, first: bool| {
            let mut r =
                ws::Item { id: key, kind: "video".into(), title, subtitle, icon: "play".into(), ..ws::Item::default() };
            if first {
                r.badges.push("Default".into());
            }
            if !no_play {
                r.action = Some(play(copy));
            }
            all.push(r);
        };
        let quality = |width: Option<i64>, height: Option<i64>| match (width, height) {
            (Some(w), Some(h)) if w >= 3800 || h >= 2100 => Some("4K".to_owned()),
            (Some(w), Some(h)) if w >= 1900 || h >= 1000 => Some("1080p".to_owned()),
            (Some(w), Some(h)) if w >= 1200 || h >= 700 => Some("720p".to_owned()),
            _ => None,
        };
        let own = line(&[
            item.runtime_ms.and_then(|ms| runtime_words(ms / 1000)),
            item.format.clone().map(|f| f.to_uppercase()),
        ]);
        if others.is_empty() {
            row(item.id.to_string(), item.title.clone(), own, None, true);
        } else {
            let about = "The server picks the file that suits this screen and connection.";
            row("auto".into(), "Best for this device".into(), about.into(), None, true);
            let picture = self.library.picture_size(item.id).await.map_err(failed)?;
            let own = line(&[quality(picture.0, picture.1), Some(own)]);
            row(item.id.to_string(), item.title.clone(), own, Some(item.id), false);
        }
        for v in others {
            let title = if v.label.is_empty() { item.title.clone() } else { v.label.clone() };
            let sub = line(&[
                quality(v.width, v.height),
                v.runtime_ms.and_then(|ms| runtime_words(ms / 1000)),
                size_words(v.size),
            ]);
            row(v.id.to_string(), title, sub, Some(v.id), false);
        }
        Ok(cut(all, &req))
    }

    /// The viewer's own lists a title can be in, each a switch: on when the title is in it.
    async fn lists_for(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(id) = title_id(&req.source, "item") else { return Ok(ws::SourceResult::default()) };
        // Watch later is for what is watched or read, not for a song.
        let song = self.library.item(&ask.viewer, id).await.map_err(failed)?.kind == ItemKind::Track;
        let holding = self.library.collections_holding(&ask.viewer, &[id]).await.map_err(failed)?;
        let list = self.library.collections(&ask.viewer).await.map_err(failed)?;
        let mut all = Vec::new();
        for c in list
            .into_iter()
            .filter(|c| c.owner_id == ask.viewer.account.id && c.kind == wms_library::CollectionKind::Manual)
        {
            let on = holding.contains(&c.id);
            let watch_later = c.system.as_deref() == Some("watchlater");
            if song && watch_later {
                continue;
            }
            all.push(ws::Item {
                id: c.id.to_string(),
                kind: "collection".into(),
                title: if watch_later { "Watch later".into() } else { c.name.clone() },
                icon: if watch_later { "clock" } else { "collection" }.into(),
                count: c.count,
                action: Some(
                    ws::Action::command(if on { "collection.remove" } else { "collection.add" }, id.to_string())
                        .with("collection", c.id.to_string()),
                ),
                control: Some(ws::Control {
                    kind: "switch".into(),
                    value: Some(serde_json::Value::Bool(on)),
                    ..ws::Control::default()
                }),
                ..ws::Item::default()
            });
        }
        Ok(cut(all, &req))
    }

    /// What one of the viewer's saved views finds now: its filter, over the library it is of.
    async fn saved_view(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(id) = number(&req.source, "view") else { return Ok(ws::SourceResult::default()) };
        let views = self.core.saved_views(&ask.viewer).await.map_err(|e| ws::SourceError::Failed(e.to_string()))?;
        let Some(view) = views.into_iter().find(|v| v.id == id) else { return Ok(ws::SourceResult::default()) };
        // It keeps the words of the page it was saved from.
        let mut source = Props::new();
        source.insert("library".into(), view.library.to_string().into());
        self.browse(ask, ws::SourceRequest { source, filter: view.filter.into_iter().collect(), ..req }).await
    }

    /// What had the most time: titles, shows or libraries, each saying how long.
    async fn statistics(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let days = match req.source.text_or("period", "month") {
            "week" => 7,
            "year" => 365,
            "all" => 0,
            _ => 30,
        };
        let by = match req.source.text_or("stat", "titles") {
            "shows" => WatchBy::Show,
            "libraries" => WatchBy::Library,
            _ => WatchBy::Title,
        };
        let first =
            jiff::ZonedDateTime::now().date().checked_sub(jiff::Span::new().days(days)).ok().filter(|_| days > 0);
        let query = WatchQuery {
            // Everyone's is an administrator's to see; anyone else asking gets nothing.
            account: (req.source.text("who") != "everyone").then_some(ask.viewer.account.id),
            by,
            from_day: first.map_or(0, wms_library::day_number),
            library: number(&req.source, "library"),
            limit: u32::try_from(req.offset + want(&req) + 1).unwrap_or(500),
        };
        let totals = self.library.most_watched(&ask.viewer, query).await.map_err(failed)?;
        let mut all = Vec::with_capacity(totals.len());
        if by == WatchBy::Library {
            let mut whole = ws::SourceRequest { offset: 0, limit: usize::MAX - 1, ..req.clone() };
            whole.source.remove("kind");
            let libraries = self.libraries(ask, whole).await?.items;
            for t in totals {
                let id = format!("lib{}", t.id);
                if let Some(library) = libraries.iter().find(|l| l.id == id) {
                    all.push(ws::Item { subtitle: hours(t.seconds), ..library.clone() });
                }
            }
        } else {
            let mut found = Vec::with_capacity(totals.len());
            let mut times = Vec::with_capacity(totals.len());
            for t in totals {
                // One that went since it was counted is left out.
                if let Ok(item) = self.library.item(&ask.viewer, t.id).await {
                    found.push(item);
                    times.push(t.seconds);
                }
            }
            let shown = self.shown(ask).items(found).await.map_err(failed)?;
            all.extend(shown.into_iter().zip(times).map(|(i, t)| ws::Item { subtitle: hours(t), ..i }));
        }
        Ok(cut(all, &req))
    }

    /// The viewer's year: the headline numbers, or the top of one part of it.
    async fn year(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let year = Some(req.source.int("year", 0))
            .filter(|y| *y > 0)
            .unwrap_or_else(|| i64::from(jiff::ZonedDateTime::now().year()));
        let review = self.library.year_in_review(&ask.viewer, year).await.map_err(failed)?;
        let top = |list: &[wms_library::ReviewEntry], icon: &str| -> Vec<ws::Item> {
            list.iter()
                .enumerate()
                .map(|(n, e)| ws::Item {
                    id: format!("{icon}-{}", n + 1),
                    kind: "view".into(),
                    title: e.name.clone(),
                    subtitle: e.sub.clone().unwrap_or_default(),
                    trailing: hours(e.seconds),
                    icon: icon.into(),
                    ..ws::Item::default()
                })
                .collect()
        };
        let all = match req.source.text_or("part", "totals") {
            "titles" => top(&review.top_titles, "movie"),
            "shows" => top(&review.top_shows, "show"),
            "artists" => top(&review.top_artists, "artist"),
            "genres" => top(&review.top_genres, "filter"),
            "months" => review
                .by_month
                .iter()
                .enumerate()
                .filter(|(_, s)| **s > 0.0)
                .map(|(m, s)| ws::Item {
                    id: format!("month-{}", m + 1),
                    kind: "view".into(),
                    title: MONTHS[m].into(),
                    // What was watched, listened to and added that month, with pictures.
                    route: crate::timeline::month_address(year, m + 1),
                    trailing: hours(*s),
                    icon: "calendar".into(),
                    ..ws::Item::default()
                })
                .collect(),
            _ if review.items == 0 => Vec::new(),
            _ => {
                let mut rows = vec![
                    row("watched", "Time spent", hours(review.seconds), format!("{} titles", review.items), "clock"),
                    row("days", "Days you came by", review.days.to_string(), String::new(), "calendar"),
                    row("streak", "Longest streak", format!("{} days", review.longest_run), String::new(), "fire"),
                ];
                if review.busiest_seconds > 0.0 {
                    rows.push(row("busiest", "Biggest day", hours(review.busiest_seconds), String::new(), "star"));
                }
                rows
            }
        };
        Ok(cut(all, &req))
    }

    async fn creators(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let query =
            wms_library::CreatorQuery { library: None, search: None, subscribed: req.source.flag("subscribed", false) };
        let list = self.library.creators(&ask.viewer, query).await.map_err(failed)?;
        let one = number(&req.source, "item");
        // A guest follows nobody.
        let follows = ask.viewer.account.role != wms_core::Role::Guest;
        let all = list
            .into_iter()
            .filter(|c| one.is_none_or(|id| id == c.id))
            .map(|c| {
                let mut images = std::collections::BTreeMap::new();
                if c.has_avatar {
                    images.insert("square".to_owned(), format!("/api/v2/creators/{}/art/avatar", c.id));
                }
                let videos = format!("{} video{}", c.videos, if c.videos == 1 { "" } else { "s" });
                let subtitle = [videos, c.platform].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>();
                ws::Item {
                    id: c.id.to_string(),
                    kind: "person".into(),
                    subtitle: subtitle.join(" \u{b7} "),
                    icon: "user".into(),
                    overview: c.description,
                    images,
                    // Its own page doesn't lead to itself.
                    route: if one.is_some() { String::new() } else { format!("/creator/{}", c.id) },
                    trailing: if follows { "Subscribe".into() } else { String::new() },
                    action: follows
                        .then(|| ws::Action::command("creator.subscribe", c.id.to_string()).with("on", !c.subscribed)),
                    control: follows.then(|| ws::Control {
                        kind: "switch".into(),
                        value: Some(serde_json::Value::Bool(c.subscribed)),
                        ..ws::Control::default()
                    }),
                    title: c.name,
                    ..ws::Item::default()
                }
            })
            .collect();
        Ok(cut(all, &req))
    }

    async fn comments(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(id) = title_id(&req.source, "item") else { return Ok(ws::SourceResult::default()) };
        let asked = u32::try_from(want(&req)).unwrap_or(50);
        let offset = u32::try_from(req.offset).unwrap_or(0);
        let (found, total) = self.library.comments(&ask.viewer, id, asked, offset).await.map_err(failed)?;
        let me = &ask.viewer;
        let items: Vec<ws::Item> = found
            .into_iter()
            .map(|c| {
                // Its writer, or an administrator, may take it away.
                let mine = me.is_admin() || c.account_id == Some(me.account.id);
                let action = mine.then(|| {
                    let mut delete = ws::Action::command("comment.delete", c.id.to_string());
                    delete.confirm = "Delete this comment?".into();
                    delete
                });
                ws::Item {
                    id: c.id.to_string(),
                    kind: "view".into(),
                    title: c.author,
                    subtitle: c.body,
                    icon: "comment".into(),
                    trailing: if mine { "Delete".into() } else { String::new() },
                    action,
                    ..ws::Item::default()
                }
            })
            .collect();
        let total = usize::try_from(total).unwrap_or(0);
        Ok(ws::SourceResult { more: req.offset + items.len() < total, total, items, ..ws::SourceResult::default() })
    }

    async fn markers(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let Some(id) = title_id(&req.source, "item") else { return Ok(ws::SourceResult::default()) };
        // The viewer's limits first; then every source of markers, as the player's Skip has them.
        let runtime = self.library.item(&ask.viewer, id).await.map_err(failed)?.runtime_ms;
        let info = self.library.wittyinfo_playback(id).await.map_err(failed)?;
        let merged = self.library.merged_markers(id, &info, runtime).await.map_err(failed)?;
        let all = merged
            .segments
            .iter()
            .enumerate()
            .map(|(n, m)| {
                let from = match m.source.as_str() {
                    "manual" => "Set by an administrator",
                    "chapters" => "From the file's chapters",
                    "detected" => "Found by comparing episodes",
                    "show" => "Set for the whole show",
                    "skip.json" | "edl" => "From a skip file beside the video",
                    _ => "From a .wittyinfo file",
                };
                let kind = m.kind.as_str();
                let mut title = m.label.clone();
                if title.is_empty() {
                    let mut letters = kind.chars();
                    title = letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default();
                }
                ws::Item {
                    id: format!("marker-{n}"),
                    kind: "view".into(),
                    title,
                    subtitle: format!("{} \u{2013} {} \u{b7} {from}", clock(m.start_ms), clock(m.end_ms)),
                    icon: "flag".into(),
                    ..ws::Item::default()
                }
            })
            .collect();
        Ok(cut(all, &req))
    }

    async fn search(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let term: String = req.source.text("query").trim().chars().take(100).collect();
        if term.chars().count() < 2 {
            return Ok(ws::SourceResult::default());
        }
        let all = merged(&req.source, &req.filter);
        let group = req.source.text("group").to_owned();
        let place = req.source.text("in").to_owned();
        if place == "channels" {
            return Ok(ws::SourceResult::default());
        }
        if place == "people" || group == "people" {
            let found =
                self.library.find_people(&ask.viewer, &term, req.offset, req.limit + 1).await.map_err(failed)?;
            let more = found.len() > req.limit;
            let items: Vec<ws::Item> = found
                .into_iter()
                .take(req.limit)
                .map(|p| ws::Item {
                    id: p.id.to_string(),
                    kind: "person".into(),
                    subtitle: p.known_for.clone(),
                    route: format!("/person/{}", p.id),
                    images: crate::shown::person_images(p.id, p.photo),
                    title: p.name,
                    ..ws::Item::default()
                })
                .collect();
            return Ok(ws::SourceResult { more, items, ..ws::SourceResult::default() });
        }
        let kinds = self.shown(ask).library_kinds().await;
        let mut query = narrowed(
            &all,
            Browse {
                search: Some(term.clone()),
                sort: BrowseSort::Relevance,
                offset: req.offset,
                limit: want(&req),
                ..Browse::default()
            },
        );
        if let Some(id) = number(&req.source, "library") {
            let Some(kind) = kinds.get(&id) else { return Ok(ws::SourceResult::default()) };
            query.library = Some(id);
            query.kinds = kinds_for(*kind);
        } else if let Some(found) = group_query(&group, &kinds) {
            (query.kinds, query.libraries) = found;
            // Its libraries are named, and everything in them is meant.
            if !query.libraries.is_empty() {
                return self.browsed(ask, query, &req).await;
            }
        } else {
            return Ok(ws::SourceResult::default());
        }
        if query.kinds.is_empty() {
            return Ok(ws::SourceResult::default());
        }
        let result = self.browsed(ask, query, &req).await?;
        // A search that found something is kept among the profile's recent ones, once, from the page's own search.
        if req.offset == 0 && group.is_empty() && !result.items.is_empty() {
            let _ = self.library.note_search(&ask.viewer, &term).await;
        }
        Ok(result)
    }

    async fn recent_searches(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let list = self.library.recent_searches(&ask.viewer).await.map_err(failed)?;
        let all = list
            .into_iter()
            .enumerate()
            .map(|(n, text)| ws::Item {
                id: format!("search-{n}"),
                kind: "view".into(),
                icon: "search".into(),
                route: format!("/search?q={}", encode(&text)),
                title: text,
                ..ws::Item::default()
            })
            .collect();
        Ok(cut(all, &req))
    }
}

pub(crate) const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

impl LibrarySources {
    /// Where a film or show can be streamed, rented or bought in the server's region: a row for each service with its
    /// logo, how it offers the title, and a link that opens the page of offers (none when there is no link).
    async fn watch_options(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        let (Some(lookup), Some(id)) =
            (&self.watch, title_id(&req.source, "item").or_else(|| title_id(&req.source, "show")))
        else {
            return Ok(ws::SourceResult::default());
        };
        let Some(target) = self.library.listing_target(&ask.viewer, id).await.map_err(failed)? else {
            return Ok(ws::SourceResult::default());
        };
        let Some((link, offers)) = lookup.offers(target).await else { return Ok(ws::SourceResult::default()) };
        let items = offers
            .into_iter()
            .map(|o| {
                let words = match o.how.as_str() {
                    "Free" => "Free",
                    "Ads" => "Free with adverts",
                    other => other,
                };
                let action = (!link.is_empty()).then(|| ws::Action {
                    kind: "external".into(),
                    url: link.clone(),
                    ..ws::Action::default()
                });
                ws::Item {
                    id: format!("watch-{}-{}", o.name, o.how),
                    kind: "view".into(),
                    title: o.name,
                    subtitle: words.into(),
                    images: [("logo".to_owned(), o.logo.clone()), ("square".to_owned(), o.logo)]
                        .into_iter()
                        .filter(|(_, u)| !u.is_empty())
                        .collect(),
                    action,
                    ..ws::Item::default()
                }
            })
            .collect();
        let mut result = cut(items, &req);
        // The data's provider asks for a credit wherever it is shown.
        if !result.items.is_empty() {
            result.reason = wms_library::WATCH_CREDIT.into();
        }
        Ok(result)
    }

    /// Administrators: titles whose match is missing or doubtful (or in the state asked for), each opening its match page.
    async fn match_queue(&self, ask: &Ask, req: ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
        if !ask.viewer.is_admin() {
            return Ok(ws::SourceResult::default());
        }
        let state = match req.source.text("state") {
            "" | "attention" => None,
            other => Some(other.to_owned()),
        };
        let found = self
            .library
            .match_queue(wms_library::QueueQuery {
                library: number(&req.source, "library"),
                state,
                search: None,
                limit: Some((req.offset + req.limit + 1).min(500)),
                offset: 0,
            })
            .await
            .map_err(failed)?;
        let words = |state: &str| match state {
            "unmatched" => "Unmatched",
            "low" => "Doubtful",
            "ok" => "Matched",
            "manual" => "By hand",
            "none" => "Left unmatched",
            _ => "",
        };
        let items = found
            .rows
            .iter()
            .map(|r| {
                let reference = if r.kind == "show" { format!("show-{}", r.id) } else { r.id.to_string() };
                let title = match r.year {
                    Some(year) => format!("{} ({year})", r.title),
                    None => r.title.clone(),
                };
                let mut subtitle = match (&r.provider, &r.source_label) {
                    (Some(_), label) => format!("{} \u{b7} {}% sure", label.clone().unwrap_or_default(), r.confidence)
                        .trim_start_matches(" \u{b7} ")
                        .to_owned(),
                    _ => r.file_name.clone(),
                };
                if let Some(why) = r.reasons.first() {
                    subtitle = format!("{subtitle} \u{b7} {why}");
                }
                let route = format!("/manage/match/{reference}");
                ws::Item {
                    action: Some(ws::Action::navigate(route.clone())),
                    route,
                    ..row(&format!("m-{reference}"), &title, words(&r.state).to_owned(), subtitle, "search")
                }
            })
            .collect();
        let mut result = cut(items, &req);
        result.total = found.total;
        Ok(result)
    }
}

fn row(id: &str, title: &str, trailing: String, subtitle: String, icon: &str) -> ws::Item {
    ws::Item {
        id: id.into(),
        kind: "view".into(),
        title: title.into(),
        trailing,
        subtitle,
        icon: icon.into(),
        ..ws::Item::default()
    }
}

fn field_row() -> ws::Item {
    ws::Item {
        id: "name".into(),
        kind: "view".into(),
        title: "Name".into(),
        icon: "plus".into(),
        control: Some(ws::Control {
            kind: "field".into(),
            name: "name".into(),
            placeholder: "A name for the list".into(),
            max_length: 60,
            input: "text".into(),
            ..ws::Control::default()
        }),
        ..ws::Item::default()
    }
}

/// A collection as a card.
pub(crate) fn collection_card(c: &wms_library::Collection) -> ws::Item {
    let mut images = std::collections::BTreeMap::new();
    if let Some(cover) = c.cover_id {
        images.insert("backdrop".to_owned(), format!("/api/v2/pictures/{cover}-backdrop"));
    }
    ws::Item {
        id: format!("collection-{}", c.id),
        kind: "collection".into(),
        title: if c.system.as_deref() == Some("watchlater") { "Watch later".into() } else { c.name.clone() },
        subtitle: c.description.clone(),
        count: c.count,
        icon: "collection".into(),
        route: format!("/collections/{}", c.id),
        images,
        ..ws::Item::default()
    }
}

/// Time watched as the pages write it.
pub(crate) fn hours(seconds: f64) -> String {
    if seconds >= 36_000.0 { format!("{:.0} hr", seconds / 3600.0) } else { ws::format_runtime(seconds) }
}

/// A length as every card writes it: 1 hr 38 min.
pub(crate) fn runtime_words(seconds: i64) -> Option<String> {
    Some(ws::format_runtime(seconds as f64)).filter(|w| !w.is_empty())
}

/// A size in bytes as the pages write it.
pub(crate) fn size_words(bytes: i64) -> Option<String> {
    match bytes {
        b if b <= 0 => None,
        b if b >= 1 << 30 => Some(format!("{:.0} GB", b as f64 / f64::from(1u32 << 30))),
        b => Some(format!("{:.0} MB", (b as f64 / f64::from(1u32 << 20)).max(1.0))),
    }
}

fn clock(ms: i64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pages_way_is_the_way_the_list_runs() {
        let source = Props::from_iter([("sort".to_owned(), "released".into())]);
        let turned = |filter: &[(&str, &str)]| {
            let filter = filter.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
            merged(&source, &filter).flag("desc", false)
        };
        assert!(!turned(&[]) && !turned(&[("desc", "1")]) && turned(&[("desc", "0")]), "a date starts with the latest");
        assert!(!turned(&[("sort", "title"), ("desc", "0")]) && turned(&[("sort", "title"), ("desc", "1")]));
    }

    #[test]
    fn a_shuffle_stays_for_its_hour_day_or_week() {
        const HOUR: i64 = 3600;
        // The start of a week as the shuffle counts them.
        let start = 2_900 * 7 * 24 * HOUR;
        for (word, lasts) in [("hourly", HOUR), ("daily", 24 * HOUR), ("", 24 * HOUR), ("weekly", 7 * 24 * HOUR)] {
            let first = seed_at(word, start, 1);
            assert_eq!(seed_at(word, start + lasts - 1, 1), first, "{word:?} stays until its time is up");
            assert_ne!(seed_at(word, start + lasts, 1), first, "{word:?} changes then");
            assert_ne!(seed_at(word, start, 2), first, "{word:?} differs for each profile");
        }
    }
}
