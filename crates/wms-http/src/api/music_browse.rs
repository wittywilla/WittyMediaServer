// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Browsing music: the lists, an artist's page, likes, and what lies beside a song.

use std::{fs::File, io::Read};

use axum::{
    body::Body,
    response::{IntoResponse, Response},
};
use bytes::Bytes;
use futures_util::stream;
use http::{HeaderValue, StatusCode, header};
use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::MusicApi};
use wms_library as library;

use super::{library_problem, number, screens::sized_copy, when};
use crate::{App, Caller};

/// The largest booklet sent.
const MAX_BOOKLET: u64 = 256 << 20;

fn int(n: Option<i64>) -> Option<i32> {
    n.and_then(|n| i32::try_from(n).ok())
}

fn poster(id: Option<i64>) -> Option<Pictures> {
    Some(Pictures { poster: Some(format!("{}-poster", id?)), backdrop: None, logo: None, thumbnail: None })
}

fn loudness(l: library::Loudness) -> MusicLoudness {
    MusicLoudness {
        track_gain_db: l.track_db,
        album_gain_db: l.album_db,
        track_peak: l.track_peak,
        album_peak: l.album_peak,
    }
}

/// How loud something is, when anything is known of it.
fn known(l: library::Loudness) -> Option<MusicLoudness> {
    (!l.is_empty()).then(|| loudness(l))
}

pub(super) fn song(s: library::Song) -> MusicSong {
    MusicSong {
        id: s.id.to_string(),
        library_id: s.library_id.to_string(),
        album_id: s.album_id.map(|i| i.to_string()),
        artist_id: s.artist_id.map(|i| i.to_string()),
        title: s.title,
        artist: s.artist,
        album: s.album,
        album_artist: s.album_artist,
        number: int(s.number),
        disc: int(s.disc),
        year: int(s.year),
        genres: s.genres,
        runtime_ms: s.runtime_ms,
        added_at: when(s.added_at),
        liked: s.liked,
        play_count: s.play_count,
        position_ms: s.position_ms,
        pictures: poster(s.picture_of),
        loudness: known(s.loudness),
        canvas: s.canvas.map(super::items::canvas),
        video_id: None,
        synopsis: s.synopsis,
        release_date: s.release_date,
    }
}

fn songs(rows: Vec<library::Song>) -> Vec<MusicSong> {
    rows.into_iter().map(song).collect()
}

fn daily(m: &library::DailyMix) -> MusicDaily {
    MusicDaily {
        library_id: m.library.to_string(),
        number: i32::try_from(m.number).unwrap_or(0),
        day: super::accounts::day(i32::try_from(m.day).unwrap_or(0)),
        artists: m.artists.clone(),
        songs: i32::try_from(m.songs.len()).unwrap_or(i32::MAX),
        runtime_ms: m.songs.iter().filter_map(|s| s.runtime_ms).sum(),
        covers: m.covers.iter().filter_map(|c| poster(Some(*c))).collect(),
    }
}

fn album(a: library::Album) -> MusicAlbum {
    MusicAlbum {
        id: a.id.to_string(),
        library_id: a.library_id.to_string(),
        artist_id: a.artist_id.map(|i| i.to_string()),
        title: a.title,
        artist: a.artist,
        year: int(a.year),
        songs: a.songs,
        runtime_ms: a.runtime_ms,
        added_at: when(a.added_at),
        pictures: poster(a.has_picture.then_some(a.id)),
        loudness: known(a.loudness),
    }
}

fn albums(rows: Vec<library::Album>) -> Vec<MusicAlbum> {
    rows.into_iter().map(album).collect()
}

fn artist(a: library::Artist) -> MusicArtist {
    MusicArtist {
        id: a.id.to_string(),
        library_id: a.library_id.to_string(),
        name: a.name,
        pictures: poster(a.picture_of),
        albums: a.albums,
        songs: a.songs,
    }
}

pub(super) fn extra_kind(kind: library::ExtraKind) -> MusicExtraKind {
    match kind {
        library::ExtraKind::Booklet => MusicExtraKind::Booklet,
        library::ExtraKind::Text => MusicExtraKind::Text,
        library::ExtraKind::Picture => MusicExtraKind::Picture,
    }
}

/// A count of rows as the lists take it.
fn limit(n: Option<i32>) -> Option<u32> {
    n.and_then(|n| u32::try_from(n).ok())
}

/// A picture's bytes, never read as anything but the picture they are. The address stays when the picture changes,
/// so a kept copy is asked about before it is shown: 304 when the device holds these bytes.
pub(super) fn picture(caller: &Caller, found: library::PictureData) -> Response {
    super::screens::kept_picture(caller, found.mime, found.data)
}

/// A text file's words, as JSON.
fn words(text: &MusicExtraText) -> Result<Response, Problem> {
    let body = serde_json::to_vec(text).map_err(|e| Problem::internal(&e))?;
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

/// A booklet, a piece at a time, shown inside our own pages.
pub(super) fn booklet(file: File, size: u64) -> Result<Response, Problem> {
    if size > MAX_BOOKLET {
        return Err(Problem::not_found());
    }
    let pieces = stream::unfold(Some(file.take(size)), |file| async move {
        let mut file = file?;
        let read = tokio::task::spawn_blocking(move || {
            let mut piece = vec![0; 64 << 10];
            let got = file.read(&mut piece).map(|n| {
                piece.truncate(n);
                Bytes::from(piece)
            });
            (got, file)
        });
        match read.await {
            Ok((Ok(piece), file)) if !piece.is_empty() => Some((Ok(piece), Some(file))),
            Ok((Ok(_), _)) => None,
            Ok((Err(error), _)) => Some((Err(error), None)),
            Err(error) => Some((Err(std::io::Error::other(error)), None)),
        }
    });
    let mut response = (StatusCode::OK, Body::from_stream(futures_util::StreamExt::fuse(pieces))).into_response();
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/pdf"));
    headers.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("inline"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, no-cache"));
    // A browser's own PDF viewer runs under this page's rules, which would stop it: only who may frame it is said.
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("frame-ancestors 'self'"));
    Ok(response)
}

/// An id that may be left out. One that isn't a number leads nowhere.
fn optional_number(id: Option<&str>) -> Result<Option<i64>, Problem> {
    id.map(number).transpose()
}

impl App {
    /// A person's or artist's picture, made smaller when a width is asked for, in the same fixed sizes as getPicture.
    pub(super) async fn sized_picture(
        &self,
        caller: &Caller,
        found: library::PictureData,
        width: Option<i32>,
    ) -> Result<Response, Problem> {
        let Some(width) = width else { return Ok(picture(caller, found)) };
        let width = u32::try_from(width).unwrap_or(0).clamp(16, 3840);
        let scan = self.scan()?;
        let store = scan.pictures_handle();
        let smaller = tokio::task::spawn_blocking(move || {
            let made = store.path_of(&found.location).and_then(|original| {
                let at = sized_copy(&store, &found.location, original, Some(width), None)?;
                let data = std::fs::read(at).ok()?;
                let mime = wms_scan::music::native::sniff_image(&data)?;
                Some(library::PictureData { mime, data, location: found.location.clone() })
            });
            // What can't be made smaller is sent as it is.
            made.unwrap_or(found)
        })
        .await
        .map_err(|e| Problem::internal(&e))?;
        Ok(picture(caller, smaller))
    }
}

impl MusicApi for App {
    async fn list_music_albums(&self, caller: Caller, query: ListMusicAlbumsQuery) -> Outcome<MusicAlbumPage> {
        let sort = match query.sort {
            Some(MusicAlbumSort::Artist) => library::AlbumSort::Artist,
            Some(MusicAlbumSort::Year) => library::AlbumSort::Year,
            Some(MusicAlbumSort::Added) => library::AlbumSort::Added,
            Some(MusicAlbumSort::Played) => library::AlbumSort::Played,
            _ => library::AlbumSort::Title,
        };
        let asked = library::AlbumQuery {
            library: optional_number(query.library.as_deref())?,
            artist: optional_number(query.artist.as_deref())?,
            search: query.search,
            genre: query.genre,
            sort,
            limit: limit(query.limit),
            cursor: query.cursor,
        };
        let found = self.library.albums(caller.viewer()?, asked).await.map_err(library_problem)?;
        Ok(MusicAlbumPage { items: albums(found.rows), total: found.total, next_cursor: found.next_cursor }.into())
    }

    async fn list_music_artists(&self, caller: Caller, query: ListMusicArtistsQuery) -> Outcome<MusicArtistPage> {
        let found = self
            .library
            .artists(caller.viewer()?, optional_number(query.library.as_deref())?, limit(query.limit), query.cursor)
            .await
            .map_err(library_problem)?;
        let items = found.rows.into_iter().map(artist).collect();
        Ok(MusicArtistPage { items, total: found.total, next_cursor: found.next_cursor }.into())
    }

    async fn list_music_songs(&self, caller: Caller, query: ListMusicSongsQuery) -> Outcome<MusicSongPage> {
        let view = match query.view {
            Some(MusicSongView::Liked) => library::SongView::Liked,
            Some(MusicSongView::MostPlayed) => library::SongView::MostPlayed,
            Some(MusicSongView::Recent) => library::SongView::Recent,
            Some(MusicSongView::Added) => library::SongView::Added,
            _ => library::SongView::All,
        };
        let sort = query.sort.and_then(|sort| match sort {
            MusicSongSort::Title => Some(library::SongSort::Title),
            MusicSongSort::Artist => Some(library::SongSort::Artist),
            MusicSongSort::Album => Some(library::SongSort::Album),
            MusicSongSort::Year => Some(library::SongSort::Year),
            MusicSongSort::Added => Some(library::SongSort::Added),
            MusicSongSort::Runtime => Some(library::SongSort::Runtime),
            MusicSongSort::Released => Some(library::SongSort::Released),
            MusicSongSort::Random => Some(library::SongSort::Random),
            MusicSongSort::Unknown => None,
        });
        let asked = library::SongQuery {
            library: optional_number(query.library.as_deref())?,
            album: optional_number(query.album.as_deref())?,
            artist: optional_number(query.artist.as_deref())?,
            genre: query.genre,
            search: query.search,
            view,
            sort,
            descending: query.descending.unwrap_or(false),
            limit: limit(query.limit),
            cursor: query.cursor,
        };
        let found = self.library.songs(caller.viewer()?, asked).await.map_err(library_problem)?;
        let items = self.with_videos(caller.viewer()?, songs(found.rows)).await?;
        Ok(MusicSongPage { items, total: found.total, next_cursor: found.next_cursor }.into())
    }

    async fn get_music_home(&self, caller: Caller, query: GetMusicHomeQuery) -> Outcome<MusicHome> {
        let library = optional_number(query.library.as_deref())?;
        let home = self.library.music_home(caller.viewer()?, library).await.map_err(library_problem)?;
        let made = self.library.daily_mixes(caller.viewer()?, library).await.map_err(library_problem)?;
        let now = jiff::Timestamp::now().as_second();
        let (back, more) = self.library.music_next(caller.viewer()?, library, now).await.map_err(library_problem)?;
        let mix = |m: library::Mix| MusicMix {
            seed_song_id: m.seed.to_string(),
            artist_id: m.artist_id.to_string(),
            name: m.name,
            pictures: poster(m.picture_of),
        };
        Ok(MusicHome {
            quick: albums(home.quick),
            daily: made.iter().map(daily).collect(),
            back_to: albums(back),
            more_by_artists: albums(more),
            mixes: home.mixes.into_iter().map(mix).collect(),
            newest: albums(home.newest),
            most_played: self.with_videos(caller.viewer()?, songs(home.most_played)).await?,
            recent: self.with_videos(caller.viewer()?, songs(home.recent)).await?,
            liked: self.with_videos(caller.viewer()?, songs(home.liked)).await?,
            your_artists: home.your_artists.into_iter().map(artist).collect(),
            album_count: home.album_count,
            artist_count: home.artist_count,
            song_count: home.song_count,
            liked_count: home.liked_count,
        }
        .into())
    }

    async fn get_daily_mix(&self, caller: Caller, library_id: String, number: String) -> Outcome<MusicDailyMix> {
        let (library, number) = (super::number(&library_id)?, super::number(&number)?);
        let mix = self.library.daily_mix(caller.viewer()?, library, number).await.map_err(library_problem)?;
        let shown = daily(&mix);
        Ok(MusicDailyMix { mix: shown, items: self.with_videos(caller.viewer()?, songs(mix.songs)).await? }.into())
    }

    async fn list_liked_songs(&self, caller: Caller, query: ListLikedSongsQuery) -> Outcome<MusicLikes> {
        let library = optional_number(query.library.as_deref())?;
        let ids = self.library.liked_songs(caller.viewer()?, library).await.map_err(library_problem)?;
        Ok(MusicLikes { ids: ids.into_iter().map(|i| i.to_string()).collect() }.into())
    }

    async fn get_music_artist(&self, caller: Caller, artist_id: String) -> Outcome<MusicArtistDetail> {
        let (online_from, id, viewer) = (self.scan()?, number(&artist_id)?, caller.viewer()?);
        let page = self.library.artist_page(viewer, id).await.map_err(library_problem)?;
        let facts = self.library.artist_facts(viewer, id, online_from.online()).await.map_err(library_problem)?;
        let online = self.core.settings().await.map_err(super::problem)?.music_info_online;
        Ok(MusicArtistDetail {
            artist: artist(page.artist),
            albums: albums(page.albums),
            top_songs: self.with_videos(caller.viewer()?, songs(page.top)).await?,
            songs: self.with_videos(caller.viewer()?, songs(page.songs)).await?,
            genres: page.genres,
            facts: facts.map(|f| MusicFacts { title: f.title, bio: f.bio, url: f.url }),
            online,
        }
        .into())
    }

    async fn get_music_artist_photo(
        &self,
        caller: Caller,
        artist_id: String,
        query: GetMusicArtistPhotoQuery,
    ) -> Outcome<Response> {
        let (scan, id) = (self.scan()?, number(&artist_id)?);
        let found = self.library.artist_picture(caller.viewer()?, id, scan.online()).await;
        Ok(self.sized_picture(&caller, found.map_err(library_problem)?, query.w).await?.into())
    }

    async fn list_song_extras(&self, caller: Caller, song_id: String) -> Outcome<MusicExtraList> {
        let library = &self.library;
        let found = library.song_extras(caller.viewer()?, number(&song_id)?).await.map_err(library_problem)?;
        let files = found
            .into_iter()
            .map(|e| MusicExtra {
                name: e.name,
                kind: extra_kind(e.kind),
                size: i64::try_from(e.size).unwrap_or(i64::MAX),
            })
            .collect();
        Ok(MusicExtraList { files }.into())
    }

    async fn get_song_extra(&self, caller: Caller, song_id: String, query: GetSongExtraQuery) -> Outcome<Response> {
        let library = &self.library;
        let opened =
            library.open_extra(caller.viewer()?, number(&song_id)?, query.name).await.map_err(library_problem)?;
        Ok(match opened {
            library::ExtraOpened::Text(text) => words(&MusicExtraText { text })?,
            library::ExtraOpened::Pdf(file, size) => booklet(file, size)?,
        }
        .into())
    }

    async fn get_song_loudness(&self, caller: Caller, song_id: String) -> Outcome<MusicLoudness> {
        let library = &self.library;
        let said = library.loudness(caller.viewer()?, number(&song_id)?).await.map_err(library_problem)?;
        Ok(loudness(said).into())
    }

    async fn get_song_radio(
        &self,
        caller: Caller,
        song_id: String,
        query: GetSongRadioQuery,
    ) -> Outcome<MusicSongList> {
        let library = &self.library;
        let found = library
            .radio(caller.viewer()?, number(&song_id)?, limit(query.limit).unwrap_or(50))
            .await
            .map_err(library_problem)?;
        Ok(MusicSongList { items: self.with_videos(caller.viewer()?, songs(found)).await? }.into())
    }
}
