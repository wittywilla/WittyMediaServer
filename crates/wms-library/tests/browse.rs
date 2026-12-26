// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Browsing music and people over a real database and real files.

#![allow(clippy::unwrap_used, missing_docs)]

use std::{
    net::{IpAddr, Ipv4Addr},
    path::{Path, PathBuf},
    sync::Arc,
};

use serde_json::json;
use wms_core::{Core, Role, SettingsChange, Viewer};
use wms_db::{Db, rusqlite::params};
use wms_library::{
    AlbumQuery, AlbumSort, CanvasFrom, CanvasRow, Error, ExtraKind, ExtraOpened, Library, Online, OnlyBooks,
    ProgressInput, SongQuery, SongSort, SongView,
};
use wms_metadata::FixtureFetch;
use wms_pictures::ImageCache;

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nmade-up picture";

struct World {
    dir: tempfile::TempDir,
    db: Db,
    core: Core,
    library: Library,
    admin: Viewer,
}

impl World {
    fn music(&self) -> PathBuf {
        self.dir.path().join("music")
    }

    async fn sql(&self, sql: impl Into<String>) {
        let sql = sql.into();
        self.db.write(move |tx| Ok::<_, Error>(tx.execute_batch(&sql)?)).await.unwrap();
    }

    fn online(&self, fetch: FixtureFetch) -> (Online, Arc<FixtureFetch>) {
        let fetch = Arc::new(fetch);
        (Online::new(fetch.clone(), ImageCache::new(self.dir.path().join("images"))), fetch)
    }

    async fn child(&self) -> Viewer {
        self.core.create_account(&self.admin, "Little", Role::Kids, None, None).await.unwrap();
        let signed = self.core.sign_in("Little", None, None, "test".into(), HERE).await.unwrap();
        self.core.viewer(&signed.token).await.unwrap().unwrap()
    }
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let admin = core.viewer(&signed.token).await.unwrap().unwrap();
    core.finish_first_run("0.10.0").await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let music = dir.path().join("music");
    std::fs::create_dir_all(&music).unwrap();
    let w = World { dir, db, core, library, admin };
    let folder = music.to_string_lossy().into_owned();
    w.db.write(move |tx| {
        tx.execute_batch("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Music', 'music', 0)")?;
        tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [folder])?;
        Ok::<_, Error>(())
    })
    .await
    .unwrap();
    w
}

/// A title of the music tree, as a scan would add it.
#[derive(Default, Clone)]
struct Row {
    kind: &'static str,
    title: String,
    parent: Option<i64>,
    artist: Option<String>,
    album_artist: Option<String>,
    album: Option<String>,
    number: i64,
    year: i64,
    genre: Option<String>,
    age: Option<i64>,
    added: i64,
}

async fn add(w: &World, row: Row) -> i64 {
    w.db.write(move |tx| {
        let genres = serde_json::to_string(&row.genre.iter().collect::<Vec<_>>()).unwrap();
        tx.execute(
            "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, artist, album_artist, album, number,
               disc_number, year, genres, min_age, runtime_ms, added_at, updated_at)
             VALUES (1, ?1, ?2, ?3, ?4, lower(?4), ?5, ?6, ?7, ?8, 1, ?9, ?10, ?11, 200000, ?12, 0)",
            params![
                row.parent,
                row.kind,
                format!("{}-{:?}", row.title, row.parent),
                row.title,
                row.artist,
                row.album_artist,
                row.album,
                row.number,
                row.year,
                genres,
                row.age,
                row.added
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO items_search (rowid, title, original_title, people) VALUES (?1, ?2, '', ?3)",
            params![id, row.title, row.artist.clone().unwrap_or_default()],
        )?;
        Ok::<_, Error>(id)
    })
    .await
    .unwrap()
}

struct Record {
    artist: i64,
    album: i64,
    songs: Vec<i64>,
}

/// An artist's album with its songs; `age` on the last song only.
#[allow(clippy::too_many_arguments)]
async fn record(
    w: &World,
    artist: &str,
    album: &str,
    songs: &[&str],
    year: i64,
    genre: &str,
    added: i64,
    age: Option<i64>,
) -> Record {
    let who = Some(artist.to_owned());
    let existing: Option<i64> = {
        let name = artist.to_owned();
        w.db.read(move |c| {
            Ok::<_, Error>(
                c.query_row("SELECT id FROM items WHERE kind = 'artist' AND title = ?1", [name], |r| r.get(0)).ok(),
            )
        })
        .await
        .unwrap()
    };
    let artist_id = match existing {
        Some(id) => id,
        None => add(w, Row { kind: "artist", title: artist.into(), added, ..Row::default() }).await,
    };
    let album_id = add(
        w,
        Row {
            kind: "album",
            title: album.into(),
            parent: Some(artist_id),
            artist: who.clone(),
            album_artist: who.clone(),
            year,
            added,
            ..Row::default()
        },
    )
    .await;
    let mut ids = Vec::new();
    for (n, song) in songs.iter().enumerate() {
        let row = Row {
            kind: "track",
            title: (*song).into(),
            parent: Some(album_id),
            artist: who.clone(),
            album_artist: who.clone(),
            album: Some(album.into()),
            number: n as i64 + 1,
            year,
            genre: Some(genre.into()),
            age: age.filter(|_| n + 1 == songs.len()),
            added: added + n as i64,
        };
        ids.push(add(w, row).await);
    }
    Record { artist: artist_id, album: album_id, songs: ids }
}

/// Two artists: one with two albums, one whose only album is for grown-ups.
async fn shelf(w: &World) -> (Record, Record, Record) {
    let first = record(w, "Tin Lantern", "Harbour", &["Anchor", "Buoy", "Cable"], 2001, "Folk", 100, None).await;
    let second = record(w, "Tin Lantern", "Meadow", &["Dew", "Elm"], 1999, "Rock", 200, None).await;
    let grown = record(w, "Grey Kettle", "Midnight", &["Fume"], 2010, "Rock", 300, Some(18)).await;
    (first, second, grown)
}

fn titles<T>(rows: &[T], title: impl Fn(&T) -> &str) -> Vec<String> {
    rows.iter().map(|r| title(r).to_owned()).collect()
}

async fn albums(w: &World, who: &Viewer, query: AlbumQuery) -> Vec<String> {
    titles(&w.library.albums(who, query).await.unwrap().rows, |a| &a.title)
}

async fn songs(w: &World, who: &Viewer, query: SongQuery) -> Vec<String> {
    titles(&w.library.songs(who, query).await.unwrap().rows, |s| &s.title)
}

async fn play(w: &World, who: &Viewer, song: i64) {
    let done = ProgressInput { position_ms: 200_000, watched: Some(true), made_at: None };
    w.library.save_progress(who, song, done).await.unwrap();
}

#[tokio::test]
async fn albums_are_sorted_searched_and_filtered() {
    let w = world().await;
    let (first, second, _) = shelf(&w).await;
    let of = |kinds| wms_library::Query { kinds, ..Default::default() };
    let all = w.library.items(&w.admin, of(vec![wms_library::ItemKind::Album])).await.unwrap();
    assert_eq!(all.total, 3, "albums are found by their kind, though each is inside its artist");
    let by = |sort| AlbumQuery { sort, ..AlbumQuery::default() };
    assert_eq!(albums(&w, &w.admin, by(AlbumSort::Title)).await, ["Harbour", "Meadow", "Midnight"]);
    assert_eq!(albums(&w, &w.admin, by(AlbumSort::Artist)).await, ["Midnight", "Meadow", "Harbour"]);
    assert_eq!(albums(&w, &w.admin, by(AlbumSort::Year)).await, ["Midnight", "Harbour", "Meadow"]);
    assert_eq!(albums(&w, &w.admin, by(AlbumSort::Added)).await, ["Midnight", "Meadow", "Harbour"]);
    play(&w, &w.admin, first.songs[0]).await;
    assert_eq!(albums(&w, &w.admin, by(AlbumSort::Played)).await, ["Harbour", "Midnight", "Meadow"]);
    let one = AlbumQuery { artist: Some(second.artist), ..AlbumQuery::default() };
    assert_eq!(albums(&w, &w.admin, one).await, ["Harbour", "Meadow"]);
    let rock = AlbumQuery { genre: Some("rock".into()), ..AlbumQuery::default() };
    assert_eq!(albums(&w, &w.admin, rock).await, ["Meadow", "Midnight"]);
    let words = AlbumQuery { search: Some("elm".into()), ..AlbumQuery::default() };
    assert_eq!(albums(&w, &w.admin, words).await, ["Meadow"]);

    let page = w.library.albums(&w.admin, AlbumQuery { limit: Some(2), ..AlbumQuery::default() }).await.unwrap();
    assert_eq!(page.total, Some(3));
    let next = AlbumQuery { limit: Some(2), cursor: page.next_cursor, ..AlbumQuery::default() };
    let next = w.library.albums(&w.admin, next).await.unwrap();
    assert_eq!((next.total, next.next_cursor.clone()), (None, None));
    assert_eq!(next.rows[0].title, "Midnight");
    assert_eq!((page.rows[0].songs, page.rows[0].runtime_ms), (3, 600_000));

    let little = w.child().await;
    assert_eq!(albums(&w, &little, by(AlbumSort::Title)).await, ["Harbour", "Meadow"]);
    let other = w.library.albums(&w.admin, AlbumQuery { library: Some(9), ..AlbumQuery::default() }).await;
    assert!(matches!(other, Err(Error::NotFound)));
    let bad = w.library.albums(&w.admin, AlbumQuery { cursor: Some("nonsense".into()), ..AlbumQuery::default() }).await;
    assert!(matches!(bad, Err(Error::Invalid { .. })));
}

#[tokio::test]
async fn artists_are_those_with_something_to_hear() {
    let w = world().await;
    shelf(&w).await;
    let all = w.library.artists(&w.admin, Some(1), None, None).await.unwrap();
    assert_eq!(titles(&all.rows, |a| &a.name), ["Grey Kettle", "Tin Lantern"]);
    assert_eq!((all.rows[1].albums, all.rows[1].songs), (2, 5));
    let little = w.child().await;
    let some = w.library.artists(&little, None, None, None).await.unwrap();
    assert_eq!(titles(&some.rows, |a| &a.name), ["Tin Lantern"]);
}

#[tokio::test]
async fn an_artist_is_shown_by_a_picture_the_person_may_see() {
    let w = world().await;
    let (first, second, grown) = shelf(&w).await;
    let faces = async |who: &Viewer| w.library.artist_pictures(who, &[first.artist, grown.artist]).await.unwrap();
    assert!(faces(&w.admin).await.is_empty());
    for album in [first.album, second.album, grown.album] {
        w.sql(format!(
            "INSERT INTO item_pictures (item_id, role, source, location) VALUES ({album}, 'cover', 'beside', 'x')"
        ))
        .await;
    }
    // The newest album's cover.
    let all = faces(&w.admin).await;
    assert_eq!((all.get(&first.artist), all.get(&grown.artist)), (Some(&first.album), Some(&grown.album)));
    let some = faces(&w.child().await).await;
    assert_eq!((some.get(&first.artist), some.get(&grown.artist)), (Some(&first.album), None));
    // Their own goes first.
    let own = first.artist;
    w.sql(format!(
        "INSERT INTO item_pictures (item_id, role, source, location) VALUES ({own}, 'poster', 'beside', 'y')"
    ))
    .await;
    assert_eq!(faces(&w.admin).await.get(&own), Some(&own));
}

#[tokio::test]
async fn songs_come_in_views_sorts_and_filters_a_page_at_a_time() {
    let w = world().await;
    let (first, second, grown) = shelf(&w).await;
    let all = SongQuery::default();
    assert_eq!(songs(&w, &w.admin, all.clone()).await, ["Anchor", "Buoy", "Cable", "Dew", "Elm", "Fume"]);
    let turned = SongQuery { sort: Some(SongSort::Title), descending: true, ..all.clone() };
    assert_eq!(songs(&w, &w.admin, turned).await, ["Fume", "Elm", "Dew", "Cable", "Buoy", "Anchor"]);
    let album = SongQuery { album: Some(second.album), ..all.clone() };
    assert_eq!(songs(&w, &w.admin, album).await, ["Dew", "Elm"]);
    let artist = SongQuery { artist: Some(first.artist), ..all.clone() };
    assert_eq!(songs(&w, &w.admin, artist).await, ["Anchor", "Buoy", "Cable", "Dew", "Elm"]);
    let year = SongQuery { sort: Some(SongSort::Year), ..all.clone() };
    assert_eq!(songs(&w, &w.admin, year).await, ["Dew", "Elm", "Anchor", "Buoy", "Cable", "Fume"]);
    let rock = SongQuery { genre: Some("Rock".into()), ..all.clone() };
    assert_eq!(songs(&w, &w.admin, rock).await, ["Dew", "Elm", "Fume"]);
    let words = SongQuery { search: Some("harbour".into()), ..all.clone() };
    assert_eq!(songs(&w, &w.admin, words).await, ["Anchor", "Buoy", "Cable"]);
    for sort in [SongSort::Artist, SongSort::Album, SongSort::Added, SongSort::Runtime, SongSort::Random] {
        let mut seen = Vec::new();
        let mut cursor = None;
        loop {
            let query = SongQuery { sort: Some(sort), limit: Some(2), cursor, ..all.clone() };
            let page = w.library.songs(&w.admin, query).await.unwrap();
            seen.extend(page.rows.iter().map(|s| s.id));
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        seen.sort_unstable();
        let mut every: Vec<i64> = [&first, &second, &grown].iter().flat_map(|r| r.songs.clone()).collect();
        every.sort_unstable();
        assert_eq!(seen, every, "{sort:?} shows each song once");
    }

    play(&w, &w.admin, second.songs[0]).await;
    play(&w, &w.admin, first.songs[1]).await;
    w.sql("UPDATE progress SET play_count = 5, updated_at = updated_at - 100 WHERE play_count > 0 AND item_id IN (SELECT id FROM items WHERE title = 'Dew')").await;
    let view = |view| SongQuery { view, ..SongQuery::default() };
    assert_eq!(songs(&w, &w.admin, view(SongView::MostPlayed)).await, ["Dew", "Buoy"]);
    assert_eq!(songs(&w, &w.admin, view(SongView::Recent)).await, ["Buoy", "Dew"]);
    assert_eq!(songs(&w, &w.admin, view(SongView::Added)).await[0], "Fume");
    w.library.set_reaction(&w.admin, first.songs[2], 1).await.unwrap();
    let liked = w.library.songs(&w.admin, view(SongView::Liked)).await.unwrap();
    assert_eq!(titles(&liked.rows, |s| &s.title), ["Cable"]);
    assert!(liked.rows[0].liked);
    let dew = SongQuery { album: Some(second.album), limit: Some(1), ..SongQuery::default() };
    assert_eq!(w.library.songs(&w.admin, dew).await.unwrap().rows[0].play_count, 5);

    // A child never gets the grown-up song, by any road, and has a history of their own.
    let little = w.child().await;
    assert_eq!(songs(&w, &little, SongQuery::default()).await.len(), 5);
    assert!(songs(&w, &little, view(SongView::Liked)).await.is_empty());
    let by_artist = SongQuery { artist: Some(grown.artist), ..SongQuery::default() };
    assert!(matches!(w.library.songs(&little, by_artist).await, Err(Error::NotFound)));
    let by_album = SongQuery { album: Some(grown.album), ..SongQuery::default() };
    assert!(songs(&w, &little, by_album).await.is_empty());
    assert!(matches!(w.library.set_reaction(&little, grown.songs[0], 1).await, Err(Error::NotFound)));
}

#[tokio::test]
async fn a_podcast_librarys_episodes_come_newest_first() {
    let w = world().await;
    shelf(&w).await;
    w.sql(
        "UPDATE libraries SET kind = 'podcasts'; UPDATE items SET released = '2020-01-0' || (id % 10) WHERE kind = 'track'",
    )
    .await;
    let query = SongQuery { library: Some(1), ..SongQuery::default() };
    let rows = w.library.songs(&w.admin, query).await.unwrap().rows;
    let ids: Vec<i64> = rows.iter().map(|s| s.id % 10).collect();
    let mut newest = ids.clone();
    newest.sort_unstable_by(|a, b| b.cmp(a));
    assert_eq!(ids, newest);
}

#[tokio::test]
async fn blocked_and_hidden_titles_are_left_out_with_what_they_hold() {
    let w = world().await;
    let (first, second, _) = shelf(&w).await;
    let album = second.album;
    w.db.write(move |tx| Ok::<_, Error>(tx.execute("UPDATE items SET hidden = 1 WHERE id = ?1", [album])?))
        .await
        .unwrap();
    assert_eq!(songs(&w, &w.admin, SongQuery::default()).await.len(), 4);
    let mut limited = w.admin.clone();
    limited.limits.blocked.items = [first.album].into_iter().collect();
    assert_eq!(songs(&w, &limited, SongQuery::default()).await, ["Fume"]);
    assert_eq!(albums(&w, &limited, AlbumQuery::default()).await, ["Midnight"]);
}

#[tokio::test]
async fn the_front_page_has_its_shelves() {
    let w = world().await;
    let (first, _, _) = shelf(&w).await;
    play(&w, &w.admin, first.songs[1]).await;
    w.library.set_reaction(&w.admin, first.songs[0], 1).await.unwrap();
    let home = w.library.music_home(&w.admin, None).await.unwrap();
    assert_eq!(titles(&home.quick, |a| &a.title), ["Harbour"]);
    assert_eq!(titles(&home.newest, |a| &a.title), ["Midnight", "Meadow", "Harbour"]);
    assert_eq!(home.your_artists.len(), 1);
    assert_eq!(titles(&home.most_played, |s| &s.title), ["Buoy"]);
    assert_eq!(titles(&home.recent, |s| &s.title), ["Buoy"]);
    assert_eq!(home.liked.len(), 1);
    assert_eq!(home.mixes.len(), 1);
    assert_eq!((home.album_count, home.artist_count, home.song_count, home.liked_count), (3, 2, 6, 1));
    let little = w.child().await;
    let home = w.library.music_home(&little, Some(1)).await.unwrap();
    assert_eq!((home.album_count, home.artist_count, home.song_count, home.liked_count), (2, 1, 5, 0));
}

#[tokio::test]
async fn liked_songs_are_listed_newest_first_and_can_be_unliked() {
    let w = world().await;
    let (first, _, grown) = shelf(&w).await;
    w.library.set_reaction(&w.admin, first.songs[0], 1).await.unwrap();
    w.library.set_reaction(&w.admin, grown.songs[0], 1).await.unwrap();
    w.library.set_reaction(&w.admin, grown.songs[0], 1).await.unwrap();
    w.sql("UPDATE item_reactions SET created_at = created_at - 10 WHERE item_id IN (SELECT id FROM items WHERE title = 'Anchor')").await;
    assert_eq!(w.library.liked_songs(&w.admin, None).await.unwrap(), [grown.songs[0], first.songs[0]]);
    w.library.set_reaction(&w.admin, grown.songs[0], 0).await.unwrap();
    assert_eq!(w.library.liked_songs(&w.admin, Some(1)).await.unwrap(), [first.songs[0]]);
    assert!(matches!(w.library.set_reaction(&w.admin, 999, 1).await, Err(Error::NotFound)));
    // A disliked song is not among the liked ones and stays off the radio.
    w.library.set_reaction(&w.admin, first.songs[1], -1).await.unwrap();
    assert_eq!(w.library.liked_songs(&w.admin, None).await.unwrap(), [first.songs[0]]);
    let station = w.library.radio(&w.admin, first.songs[0], 200).await.unwrap();
    assert!(station.iter().all(|s| s.id != first.songs[1]));
}

#[tokio::test]
async fn an_artists_page_and_a_radio_from_a_song() {
    let w = world().await;
    let (first, second, grown) = shelf(&w).await;
    play(&w, &w.admin, second.songs[1]).await;
    let page = w.library.artist_page(&w.admin, first.artist).await.unwrap();
    assert_eq!((page.artist.name.as_str(), page.artist.songs), ("Tin Lantern", 5));
    assert_eq!(titles(&page.albums, |a| &a.title), ["Meadow", "Harbour"]);
    assert_eq!(titles(&page.top, |s| &s.title), ["Elm"]);
    assert_eq!(titles(&page.songs, |s| &s.title), ["Anchor", "Buoy", "Cable", "Dew", "Elm"]);
    assert_eq!(page.genres, ["Folk", "Rock"]);

    let station = w.library.radio(&w.admin, first.songs[0], 4).await.unwrap();
    assert_eq!(station[0].id, first.songs[0]);
    assert_eq!(station.len(), 4);
    assert!(station[1..].iter().all(|s| s.id != first.songs[0] && s.artist.as_deref() == Some("Tin Lantern")));
    assert_eq!(w.library.radio(&w.admin, first.songs[0], 0).await.unwrap().len(), 2);

    let little = w.child().await;
    assert!(matches!(w.library.artist_page(&little, grown.artist).await, Err(Error::NotFound)));
    assert!(matches!(w.library.radio(&little, grown.songs[0], 10).await, Err(Error::NotFound)));
    let station = w.library.radio(&little, first.songs[0], 200).await.unwrap();
    assert!(station.iter().all(|s| s.id != grown.songs[0]));
    assert!(matches!(w.library.radio(&w.admin, first.album, 10).await, Err(Error::NotFound)));
}

#[tokio::test]
async fn long_lists_walk_an_index() {
    let w = world().await;
    shelf(&w).await;
    let little = w.child().await;
    for who in [&w.admin, &little] {
        for (name, plan) in w.library.explain_music_lists(who).await.unwrap() {
            // Liked and played lists sort only what this account has, found through its own index.
            assert!(!plan.contains("USE TEMP B-TREE FOR ORDER BY"), "{name} sorts everything:\n{plan}");
            assert!(!plan.contains("USE TEMP B-TREE FOR LAST"), "{name} sorts:\n{plan}");
        }
    }
}

/// Puts a song's file (and others beside it) on disk and into the database.
async fn file(w: &World, song: i64, at: &str) -> PathBuf {
    let path = w.music().join(at);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"not really sound").unwrap();
    let kept = path.to_string_lossy().into_owned();
    w.db.write(move |tx| {
        Ok::<_, Error>(tx.execute(
            "INSERT INTO media_files (item_id, path, size, modified) VALUES (?1, ?2, 16, 0)",
            params![song, kept],
        )?)
    })
    .await
    .unwrap();
    path
}

#[tokio::test]
async fn files_beside_a_song_open_only_from_the_list() {
    let w = world().await;
    let (first, _, grown) = shelf(&w).await;
    let song = file(&w, first.songs[0], "Tin Lantern/Harbour/01 Anchor.mp3").await;
    let dir = song.parent().unwrap();
    std::fs::write(dir.join("Booklet.pdf"), b"%PDF-1.4 made up").unwrap();
    std::fs::write(dir.join("Notes.txt"), b"\xef\xbb\xbfRecorded by the sea").unwrap();
    std::fs::write(dir.join("01 Anchor.txt"), b"words of the song").unwrap();
    std::fs::write(dir.join(".hidden.txt"), b"no").unwrap();
    std::fs::write(w.dir.path().join("secret.txt"), b"not yours").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(w.dir.path().join("secret.txt"), dir.join("Link.txt")).unwrap();
    file(&w, grown.songs[0], "Grey Kettle/Midnight/01 Fume.mp3").await;

    let listed = w.library.song_extras(&w.admin, first.songs[0]).await.unwrap();
    assert_eq!(titles(&listed, |e| &e.name), ["Booklet.pdf", "Notes.txt"]);
    assert_eq!(listed[0].kind, ExtraKind::Booklet);
    let open = |name: &str| w.library.open_extra(&w.admin, first.songs[0], name.into());
    assert!(matches!(open("Notes.txt").await, Ok(ExtraOpened::Text(t)) if t == "Recorded by the sea"));
    assert!(matches!(open("Booklet.pdf").await, Ok(ExtraOpened::Pdf(_, 16))));
    for name in ["../../../secret.txt", "Link.txt", "01 Anchor.txt", ".hidden.txt", "01 Anchor.mp3", "/etc/passwd"] {
        assert!(matches!(open(name).await, Err(Error::NotFound)), "{name}");
    }
    let little = w.child().await;
    assert!(matches!(w.library.song_extras(&little, grown.songs[0]).await, Err(Error::NotFound)));
    // A file outside the library's folders offers nothing.
    let outside = w.dir.path().join("elsewhere.mp3");
    std::fs::write(&outside, b"x").unwrap();
    let (id, path) = (first.songs[1], outside.to_string_lossy().into_owned());
    w.db.write(move |tx| {
        Ok::<_, Error>(tx.execute(
            "INSERT INTO media_files (item_id, path, size, modified) VALUES (?1, ?2, 1, 0)",
            params![id, path],
        )?)
    })
    .await
    .unwrap();
    assert!(w.library.song_extras(&w.admin, first.songs[1]).await.unwrap().is_empty());
}

#[tokio::test]
async fn loudness_comes_from_the_file_beside_the_song_then_its_tags() {
    let w = world().await;
    let (first, _, grown) = shelf(&w).await;
    let song = file(&w, first.songs[0], "a/01.flac").await;
    file(&w, first.songs[1], "a/02.flac").await;
    file(&w, first.songs[2], "b/03.opus").await;
    let none = w.library.loudness(&w.admin, first.songs[0]).await.unwrap();
    assert!(none.is_empty());
    let probe =
        r#"{"tags":{"replaygain_track_gain":"-6.50 dB","replaygain_track_peak":"0.98","r128_album_gain":"-1280"}}"#;
    let id = first.songs[2];
    w.db.write(move |tx| {
        Ok::<_, Error>(tx.execute("UPDATE media_files SET probe = ?2 WHERE item_id = ?1", params![id, probe])?)
    })
    .await
    .unwrap();
    let tags = w.library.loudness(&w.admin, first.songs[2]).await.unwrap();
    assert_eq!((tags.track_db, tags.track_peak, tags.album_db), (Some(-6.5), Some(0.98), Some(0.0)));
    let dir = song.parent().unwrap();
    std::fs::write(
        dir.join("album.wittyaudio"),
        r#"{"format":"wittyaudio","version":2,"loudness":{"track":{"integratedLufs":-17},"album":{"integratedLufs":-14}}}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("01.wittyaudio"),
        r#"{"format":"wittyaudio","version":2,"loudness":{"track":{"integratedLufs":-9}}}"#,
    )
    .unwrap();
    let own = w.library.loudness(&w.admin, first.songs[0]).await.unwrap();
    assert_eq!((own.track_db, own.album_db), (Some(-9.0), Some(-4.0)));
    let albums = w.library.loudness(&w.admin, first.songs[1]).await.unwrap();
    assert_eq!((albums.track_db, albums.album_db), (Some(-1.0), Some(-4.0)));
    let little = w.child().await;
    assert!(matches!(w.library.loudness(&little, grown.songs[0]).await, Err(Error::NotFound)));
}

async fn online_on(w: &World) {
    let on = SettingsChange { music_info_online: Some(true), ..SettingsChange::default() };
    w.core.change_settings(on).await.unwrap();
}

fn article() -> FixtureFetch {
    FixtureFetch::new()
        .json(
            "Tin_Lantern",
            json!({"type": "standard", "title": "Tin Lantern", "description": "Made-up band",
                "extract": "Tin Lantern are a band.",
                "thumbnail": {"source": "https://upload.wikimedia.org/lantern.png"}}),
        )
        .bytes("lantern.png", PNG.to_vec())
}

#[tokio::test]
async fn artists_are_looked_up_only_when_turned_on_and_kept() {
    let w = world().await;
    let (first, _, grown) = shelf(&w).await;
    let (online, fetch) = w.online(article());
    assert_eq!(w.library.artist_facts(&w.admin, first.artist, &online).await.unwrap(), None);
    assert!(fetch.requests().is_empty(), "nothing is told to anyone until it's turned on");
    online_on(&w).await;
    let facts = w.library.artist_facts(&w.admin, first.artist, &online).await.unwrap().unwrap();
    assert_eq!(facts.bio, "Tin Lantern are a band.");
    let asked = fetch.requests().len();
    w.library.artist_facts(&w.admin, first.artist, &online).await.unwrap().unwrap();
    assert_eq!(fetch.requests().len(), asked, "kept");
    let picture = w.library.artist_picture(&w.admin, first.artist, &online).await.unwrap();
    assert_eq!((picture.mime, picture.data.as_slice()), ("image/png", PNG));

    // Nothing found is remembered for a month.
    let (nothing, fetch) = w.online(FixtureFetch::new());
    assert_eq!(w.library.artist_facts(&w.admin, grown.artist, &nothing).await.unwrap(), None);
    let asked = fetch.requests().len();
    w.library.artist_facts(&w.admin, grown.artist, &nothing).await.unwrap();
    assert_eq!(fetch.requests().len(), asked);
    w.sql("UPDATE artist_facts SET looked_at = looked_at - 2600000 WHERE found = 0").await;
    w.library.artist_facts(&w.admin, grown.artist, &nothing).await.unwrap();
    assert!(fetch.requests().len() > asked);
    let little = w.child().await;
    let hidden = w.library.artist_facts(&little, grown.artist, &online).await;
    assert!(matches!(hidden, Err(Error::NotFound)));
}

#[tokio::test]
async fn an_artists_picture_is_their_folders_else_a_cover() {
    let w = world().await;
    let (first, _, grown) = shelf(&w).await;
    let song = file(&w, first.songs[0], "Tin Lantern/Harbour/01 Anchor.mp3").await;
    let (online, _) = w.online(FixtureFetch::new());
    let none = w.library.artist_picture(&w.admin, first.artist, &online).await;
    assert!(matches!(none, Err(Error::NotFound)));
    let cover = song.with_file_name("cover.png");
    std::fs::write(&cover, PNG).unwrap();
    let (album, at) = (first.album, cover.to_string_lossy().into_owned());
    w.db.write(move |tx| {
        Ok::<_, Error>(tx.execute(
            "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'cover', 'beside', ?2)",
            params![album, at],
        )?)
    })
    .await
    .unwrap();
    assert_eq!(w.library.artist_picture(&w.admin, first.artist, &online).await.unwrap().data, PNG);
    let own: Vec<u8> = [PNG, b" of the artist"].concat();
    std::fs::write(w.music().join("Tin Lantern/artist.png"), &own).unwrap();
    assert_eq!(w.library.artist_picture(&w.admin, first.artist, &online).await.unwrap().data, own);
    let little = w.child().await;
    let hidden = w.library.artist_picture(&little, grown.artist, &online).await;
    assert!(matches!(hidden, Err(Error::NotFound)));
}

/// Credits a person on a title.
async fn credit(
    w: &World,
    person: i64,
    item: i64,
    role: &'static str,
    department: &'static str,
    character: &'static str,
) {
    w.db.write(move |tx| {
        Ok::<_, Error>(tx.execute(
            "INSERT INTO credits (item_id, person_id, source, role, department, job, character, position)
             VALUES (?1, ?2, 'test', ?3, ?4, ?4, ?5, 0)",
            params![item, person, role, department, character],
        )?)
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn people_are_found_and_shown_only_through_titles_one_may_see() {
    let w = world().await;
    w.sql(
        "INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Shows', 'tv', 0);
         INSERT INTO items (id, library_id, kind, key, title, sort_title, year, min_age, added_at, updated_at) VALUES
           (900, 2, 'movie', 'a', 'Gentle Hill', 'gentle hill', 2001, 0, 0, 0),
           (901, 2, 'movie', 'b', 'Dark Cellar', 'dark cellar', 2005, 18, 0, 0),
           (902, 2, 'show', 'c', 'Paper Boats', 'paper boats', 2010, 0, 0, 0);
         INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, number, added_at, updated_at) VALUES
           (903, 2, 902, 'season', 's', 'Season 1', 'season 1', 1, 0, 0),
           (904, 2, 903, 'episode', 'e1', 'One', 'one', 1, 0, 0),
           (905, 2, 903, 'episode', 'e2', 'Two', 'two', 2, 0, 0);
         INSERT INTO people (id, name, key, sort_name, ids, details) VALUES
           (1, 'Ada Quill', 'ada quill', 'Quill, Ada', '{\"tmdb\":\"7\"}', '{\"birthplace\":\"Nowhere\",\"knownFor\":\"Acting\"}'),
           (2, 'Bo Quill', 'bo quill', 'Quill, Bo', '{}', '{}');",
    )
    .await;
    credit(&w, 1, 900, "cast", "", "Miller").await;
    credit(&w, 1, 901, "cast", "", "Ghost").await;
    credit(&w, 1, 900, "crew", "Directing", "").await;
    credit(&w, 1, 904, "guest", "", "Baker").await;
    credit(&w, 1, 905, "guest", "", "Baker").await;
    credit(&w, 2, 901, "cast", "", "Stranger").await;

    let found = w.library.search_people(&w.admin, "quill".into(), 20).await.unwrap();
    assert_eq!(titles(&found, |p| &p.name), ["Ada Quill", "Bo Quill"]);
    assert_eq!(found[0].titles, 3);
    assert!(w.library.search_people(&w.admin, "q".into(), 20).await.unwrap().is_empty());
    assert_eq!(w.library.search_people(&w.admin, "quill".into(), 1).await.unwrap().len(), 1);

    let page = w.library.person_page(&w.admin, 1).await.unwrap();
    assert_eq!(page.person.birthplace.as_deref(), Some("Nowhere"));
    assert_eq!(page.filmography.len(), 2);
    let acting = &page.filmography[0];
    assert_eq!(titles(&acting.titles, |t| &t.title), ["Paper Boats", "Dark Cellar", "Gentle Hill"]);
    assert_eq!((acting.titles[0].episodes, acting.titles[0].guest), (2, true));
    assert_eq!(page.filmography[1].part, "directing");

    let little = w.child().await;
    let found = w.library.search_people(&little, "Quill".into(), 20).await.unwrap();
    assert_eq!(titles(&found, |p| &p.name), ["Ada Quill"]);
    let page = w.library.person_page(&little, 1).await.unwrap();
    assert!(page.filmography.iter().flat_map(|g| &g.titles).all(|t| t.title != "Dark Cellar"));
    assert!(matches!(w.library.person_page(&little, 2).await, Err(Error::NotFound)));
    assert!(matches!(w.library.person_page(&w.admin, 77).await, Err(Error::NotFound)));

    // Pictures: a web address is fetched once and kept; a path outside every library is refused.
    let fetch = FixtureFetch::new().bytes("face.png", PNG.to_vec());
    let (online, fetch) = w.online(fetch);
    let none = w.library.person_picture(&w.admin, 1, &online).await;
    assert!(matches!(none, Err(Error::NotFound)));
    w.sql("UPDATE people SET photo = 'https://images.example/face.png'").await;
    assert_eq!(w.library.person_picture(&w.admin, 1, &online).await.unwrap().data, PNG);
    assert_eq!(w.library.person_picture(&w.admin, 1, &online).await.unwrap().data, PNG);
    assert_eq!(fetch.requests().len(), 1);
    assert!(matches!(w.library.person_picture(&little, 2, &online).await, Err(Error::NotFound)));
    let outside: &Path = &w.dir.path().join("face.png");
    std::fs::write(outside, PNG).unwrap();
    let at = outside.to_string_lossy().into_owned();
    w.db.write(move |tx| Ok::<_, Error>(tx.execute("UPDATE people SET photo = ?1", [at])?)).await.unwrap();
    assert!(matches!(w.library.person_picture(&w.admin, 1, &online).await, Err(Error::NotFound)));
}

#[tokio::test]
async fn the_front_pages_own_rows_are_held_to_the_persons_limits() {
    let w = world().await;
    let (first, _, grown) = shelf(&w).await;
    let little = w.child().await;
    play(&w, &w.admin, grown.songs[0]).await;
    play(&w, &w.admin, first.songs[1]).await;
    let home = w.library.music_home(&w.admin, None).await.unwrap();
    assert_eq!((home.quick.len(), home.mixes.len(), home.your_artists.len()), (2, 2, 2));
    assert_eq!((home.most_played.len(), home.recent.len(), home.liked.len()), (2, 2, 0));
    // What they never played gives them no rows of their own.
    let home = w.library.music_home(&little, None).await.unwrap();
    assert!(home.quick.is_empty() && home.mixes.is_empty() && home.your_artists.is_empty() && home.recent.is_empty());
    // Played by them, but over their limits now: left out of every row.
    w.sql(
        "INSERT INTO progress (account_id, item_id, position_ms, watched, play_count, updated_at)
           SELECT a.id, p.item_id, 0, 1, 3, p.updated_at FROM progress p, accounts a WHERE a.name = 'Little'",
    )
    .await;
    let home = w.library.music_home(&little, None).await.unwrap();
    assert!(home.quick.iter().all(|a| a.id != grown.album));
    assert!(home.mixes.iter().all(|m| m.artist_id != grown.artist && m.seed != grown.songs[0]));
    assert!(home.your_artists.iter().all(|a| a.id != grown.artist));
    assert!(home.most_played.iter().chain(&home.recent).all(|s| s.id != grown.songs[0]));
    assert!(!home.quick.is_empty() && !home.mixes.is_empty());
    // A library that is kept from them holds nothing at all.
    let mut shut = little.clone();
    shut.limits.libraries = Some([999].into_iter().collect());
    assert!(w.library.music_quick(&shut, None).await.unwrap().is_empty());
    assert!(w.library.music_made_for_you(&shut, None).await.unwrap().is_empty());
    assert!(w.library.music_library_mixes(&shut, None).await.unwrap().is_empty());
    assert!(w.library.music_your_artists(&shut, None).await.unwrap().is_empty());
    assert!(w.library.music_rediscover(&shut, None, Vec::new(), 0).await.unwrap().is_empty());
}

#[tokio::test]
async fn mixes_are_made_ahead_and_held_to_the_persons_limits() {
    let w = world().await;
    let (first, _, grown) = shelf(&w).await;
    let little = w.child().await;
    let library = w.library.item(&w.admin, first.album).await.unwrap().library_id;
    assert!(w.library.daily_mixes_due(&w.admin, 20_261_225).await.unwrap().is_empty(), "nothing was played");
    // Songs enough for a mix, half of them by the artist the child may not hear.
    for (from, times) in [(first.songs[0], 12), (grown.songs[0], 12)] {
        w.sql(&format!(
            "WITH RECURSIVE n (n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM n WHERE n < {times})
             INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, artist, album_artist, album, genres,
               min_age, added_at, updated_at)
             SELECT library_id, parent_id, kind, key || '-more-' || n, title || n, sort_title || n, artist, album_artist,
               album, genres, min_age, 0, 0 FROM items, n WHERE id = {from}"
        ))
        .await;
    }
    play(&w, &w.admin, grown.songs[0]).await;
    play(&w, &w.admin, first.songs[0]).await;
    w.sql(
        "INSERT INTO progress (account_id, item_id, position_ms, watched, play_count, updated_at)
           SELECT a.id, p.item_id, 0, 1, 3, p.updated_at FROM progress p, accounts a WHERE a.name = 'Little'",
    )
    .await;
    for viewer in [&w.admin, &little] {
        assert_eq!(w.library.daily_mixes_due(viewer, 20_261_225).await.unwrap(), [library]);
        assert!(w.library.make_daily_mixes(viewer, library, 20_261_225).await.unwrap() > 0);
        assert!(w.library.daily_mixes_due(viewer, 20_261_225).await.unwrap().is_empty(), "once a day");
        assert_eq!(w.library.daily_mixes_due(viewer, 20_261_226).await.unwrap(), [library]);
        let all = w.library.daily_mixes(viewer, None).await.unwrap();
        let ids: Vec<i64> = all.iter().flat_map(|m| m.songs.iter().map(|s| s.id)).collect();
        assert_eq!(ids.len(), ids.iter().collect::<std::collections::HashSet<_>>().len(), "no song twice");
        assert_eq!(w.library.daily_mix(viewer, library, 1).await.unwrap(), all[0]);
    }
    let theirs = |all: Vec<wms_library::DailyMix>| {
        all.into_iter().flat_map(|m| m.songs).any(|s| s.artist_id == Some(grown.artist))
    };
    assert!(theirs(w.library.daily_mixes(&w.admin, None).await.unwrap()));
    assert!(!theirs(w.library.daily_mixes(&little, None).await.unwrap()));
    // A mix made before a limit came is held to the limit too.
    w.sql("UPDATE daily_mixes SET songs = (SELECT songs FROM daily_mixes d WHERE d.number = 1 ORDER BY account_id LIMIT 1)")
        .await;
    assert!(!theirs(w.library.daily_mixes(&little, None).await.unwrap()));
    // Nothing rests yet; after months both do, and what they never played by an artist they play is offered.
    let now = jiff::Timestamp::now().as_second();
    assert!(w.library.music_next(&w.admin, None, now).await.unwrap().0.is_empty());
    let later = now + 100 * 24 * 3600;
    let back: Vec<i64> = w.library.music_next(&w.admin, None, later).await.unwrap().0.iter().map(|a| a.id).collect();
    assert!(back.contains(&first.album) && back.contains(&grown.album), "{back:?}");
    let back = w.library.music_next(&little, None, later).await.unwrap().0;
    assert!(back.iter().all(|a| a.id != grown.album));
}

#[tokio::test]
async fn a_title_says_which_canvas_it_has() {
    let w = world().await;
    let (first, _, _) = shelf(&w).await;
    let (song, other) = (first.songs[0], first.songs[1]);
    let row =
        |from, key: &str, ready: Option<&str>| CanvasRow { from, key: key.into(), ready: ready.map(str::to_owned) };
    assert_eq!(w.library.item(&w.admin, song).await.unwrap().canvas, None);
    // The album's covers its songs, until a song has its own.
    w.library.set_canvas_row(first.album, Some(row(CanvasFrom::Own, "aa", Some("ready-aa.mp4")))).await.unwrap();
    let mark = w.library.item(&w.admin, song).await.unwrap().canvas.unwrap();
    assert_eq!((mark.owner, mark.from, mark.ready), (first.album, CanvasFrom::Album, true));
    w.library.set_canvas_row(song, Some(row(CanvasFrom::Own, "bb", None))).await.unwrap();
    let mark = w.library.item(&w.admin, song).await.unwrap().canvas.unwrap();
    assert_eq!((mark.owner, mark.from, mark.key.as_str(), mark.ready), (song, CanvasFrom::Own, "bb", false));
    let listed = w.library.songs(&w.admin, SongQuery::default()).await.unwrap().rows;
    assert_eq!(listed.iter().find(|s| s.id == other).unwrap().canvas.as_ref().unwrap().from, CanvasFrom::Album);
    assert_eq!(w.library.canvas_pending(10).await.unwrap(), [song]);
    w.library.set_canvas_ready("bb".into(), "ready-bb.mp4".into()).await.unwrap();
    assert!(w.library.item(&w.admin, song).await.unwrap().canvas.unwrap().ready);
}

#[tokio::test]
async fn a_seasons_guests_are_those_who_are_not_in_the_cast() {
    let w = world().await;
    w.sql(
        "INSERT INTO libraries (id, name, kind, created_at) VALUES (2, 'Shows', 'tv', 0);
         INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at) VALUES
           (902, 2, 'show', 'c', 'Paper Boats', 'paper boats', 0, 0);
         INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, number, added_at, updated_at) VALUES
           (903, 2, 902, 'season', 's', 'Season 1', 'season 1', 1, 0, 0),
           (904, 2, 903, 'episode', 'e1', 'One', 'one', 1, 0, 0);
         INSERT INTO people (id, name, key, sort_name, ids, details) VALUES
           (1, 'Ada Quill', 'ada quill', 'Quill, Ada', '{}', '{}'), (2, 'Bo Quill', 'bo quill', 'Quill, Bo', '{}', '{}');",
    )
    .await;
    credit(&w, 1, 902, "cast", "", "Baker").await;
    credit(&w, 1, 904, "guest", "", "Baker").await;
    credit(&w, 2, 904, "guest", "", "Miller").await;
    let all = w.library.season_credits(&w.admin, 902, 1).await.unwrap();
    let said: Vec<_> = all.iter().map(|c| (c.name.as_str(), c.role.as_str())).collect();
    assert_eq!(said, [("Ada Quill", "cast"), ("Bo Quill", "guest")]);
}

/// A books library is called comics or documents by what this person may see of it, never by what is kept from them.
#[tokio::test]
async fn a_books_library_of_one_kind_says_so_for_each_person() {
    let w = world().await;
    let child = w.child().await;
    let only = async |who: &Viewer| w.library.only_books(who, 1).await.unwrap();
    assert_eq!(only(&w.admin).await, None, "an empty one is neither");
    w.sql(
        "INSERT INTO items (id, library_id, kind, key, title, sort_title, min_age, added_at, updated_at) VALUES
           (501, 1, 'comic', 'a', 'A', 'a', 0, 0, 0), (502, 1, 'book', 'b', 'B', 'b', 18, 0, 0);
         INSERT INTO media_files (item_id, path, size, modified) VALUES (501, '/b/a.cbz', 1, 0), (502, '/b/b.PDF', 1, 0)",
    )
    .await;
    assert_eq!(only(&w.admin).await, Some(OnlyBooks::Comics), "a comic may be a PDF");
    w.sql("UPDATE media_files SET path = '/b/b.epub' WHERE item_id = 502").await;
    assert_eq!(only(&w.admin).await, None, "a book beside comics");
    assert_eq!(only(&child).await, Some(OnlyBooks::Comics), "a book kept from someone isn't told of");
    let endings = async |who: &Viewer, library: i64| {
        let of = ["cbz", "epub", "pdf"].map(str::to_owned).into();
        let found = w.library.file_endings(who, library, of).await.unwrap();
        found.into_iter().collect::<Vec<_>>().join(" ")
    };
    assert_eq!(endings(&w.admin, 1).await, "cbz epub");
    assert_eq!(endings(&child, 1).await, "cbz", "nor are its files");
    assert_eq!(endings(&w.admin, 2).await, "", "another library's");
    w.sql("UPDATE media_files SET path = '/b/b.PDF' WHERE item_id = 502").await;
    w.sql("DELETE FROM items WHERE id = 501").await;
    assert_eq!((only(&w.admin).await, only(&child).await), (Some(OnlyBooks::Documents), None));
    w.sql("UPDATE media_files SET path = '/b/b.epub' WHERE item_id = 502").await;
    assert_eq!(only(&w.admin).await, None);
}
