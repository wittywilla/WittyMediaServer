// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What lies beside an album, a station made from a song, and how loud songs are, for people with and without limits.

#![allow(clippy::unwrap_used)]

mod support;

use http::{StatusCode, header};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nmade up";

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// Two albums of one performer: Harbour (2: songs 3 and 4) for everyone, and Midnight (5: songs 6 and 7) for adults.
async fn shelf(server: &Server) {
    let music = server.data.join("music");
    let mut files = Vec::new();
    for (album, songs) in [("Harbour", [3, 4]), ("Midnight", [6, 7])] {
        let folder = music.join("Tin Lantern").join(album);
        std::fs::create_dir_all(folder.join("Scans")).unwrap();
        for (name, data) in [
            ("Booklet.pdf", b"%PDF-1.4 made up".as_slice()),
            ("Notes.txt", b"By the sea"),
            ("cover.png", PNG),
            ("Scans/back.png", PNG),
            ("Scans/fake.jpg", b"<script>1</script>"),
        ] {
            std::fs::write(folder.join(name), data).unwrap();
        }
        for id in songs {
            let path = folder.join(format!("{id}.mp3"));
            std::fs::write(&path, "sound").unwrap();
            files.push((id, path.to_string_lossy().into_owned()));
        }
    }
    std::fs::write(music.join("secret.txt"), "not an album's").unwrap();
    let (folder, cover) = (
        music.to_string_lossy().into_owned(),
        music.join("Tin Lantern/Harbour/cover.png").to_string_lossy().into_owned(),
    );
    server
        .db
        .write(move |tx| {
            tx.execute_batch(
                "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Music', 'music', 0);
                 INSERT INTO items (id, library_id, kind, key, title, sort_title, added_at, updated_at)
                   VALUES (1, 1, 'artist', 'a', 'Tin Lantern', 'tin lantern', 0, 0);
                 INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, min_age, added_at,
                   updated_at) VALUES (2, 1, 1, 'album', 'b', 'Harbour', 'harbour', 0, 0, 0),
                   (5, 1, 1, 'album', 'e', 'Midnight', 'midnight', 18, 0, 0);
                 INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, artist, number, min_age,
                   runtime_ms, added_at, updated_at) VALUES
                   (3, 1, 2, 'track', 'c', 'Anchor', 'anchor', 'Tin Lantern', 1, 0, 60000, 0, 0),
                   (4, 1, 2, 'track', 'd', 'Buoy', 'buoy', 'Tin Lantern', 2, 0, 60000, 0, 0),
                   (6, 1, 5, 'track', 'f', 'Clock', 'clock', 'Tin Lantern', 1, 18, 60000, 0, 0),
                   (7, 1, 5, 'track', 'g', 'Dark', 'dark', 'Tin Lantern', 2, 18, 60000, 0, 0);",
            )?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [folder])?;
            for (item, path) in files {
                tx.execute(
                    "INSERT INTO media_files (id, item_id, path, size, modified) VALUES (?1, ?1, ?2, 5, 0)",
                    wms_db::rusqlite::params![item, path],
                )?;
            }
            tx.execute(
                "INSERT INTO item_pictures (item_id, role, source, location) VALUES (2, 'cover', 'local', ?1)",
                [cover],
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
}

async fn child(server: &Server, owner: &Client<Wire>) -> Client<Wire> {
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    server.sign_in("Little").await
}

#[tokio::test]
async fn an_albums_files_open_with_their_addresses_and_only_for_who_may_see_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    shelf(&server).await;
    let files = owner.list_album_extras("2").await.unwrap().files;
    let names: Vec<_> = files.iter().map(|f| (f.name.as_str(), f.kind)).collect();
    // The cover the album is shown with isn't listed.
    assert_eq!(
        names,
        [
            ("Booklet.pdf", MusicExtraKind::Booklet),
            ("Notes.txt", MusicExtraKind::Text),
            ("Scans/back.png", MusicExtraKind::Picture),
            ("Scans/fake.jpg", MusicExtraKind::Picture),
        ]
    );
    let open = |url: String| {
        let server = &server;
        async move { server.bytes("GET", &url, None, &[], Default::default()).await }
    };
    for (at, kind) in [(0, "application/pdf"), (1, "text/plain; charset=utf-8"), (2, "image/png")] {
        let (status, headers, _) = open(files[at].url.clone()).await;
        assert_eq!(status, StatusCode::OK, "{}", files[at].name);
        assert_eq!(headers[header::CONTENT_TYPE], kind);
        assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    }
    // What only calls itself a picture isn't sent, nor is anything that wasn't listed.
    assert_eq!(open(files[3].url.clone()).await.0, StatusCode::NOT_FOUND);
    for other in ["..%2F..%2Fsecret.txt", "3.mp3", "cover.png", "%2Fetc%2Fpasswd"] {
        let url = files[1].url.replace("Notes.txt", other);
        assert_eq!(open(url).await.0, StatusCode::NOT_FOUND, "{other}");
    }
    // An address is for its own album, and can't be changed.
    let adult = owner.list_album_extras("5").await.unwrap().files;
    assert_eq!(open(files[0].url.replace("/albums/2/", "/albums/5/")).await.0, StatusCode::FORBIDDEN);
    assert_eq!(open(files[0].url.replace("exp=", "exp=9")).await.0, StatusCode::FORBIDDEN);

    // A child sees the one album and not the other, even with the right name for it.
    let little = child(&server, &owner).await;
    assert_eq!(little.list_album_extras("2").await.unwrap().files.len(), 4);
    assert_eq!(code(little.list_album_extras("5").await), "not_found");
    assert_eq!(open(adult[0].url.clone()).await.0, StatusCode::OK);
    // The limits are looked at again when an address is used.
    let mine = little.list_album_extras("2").await.unwrap().files.remove(0).url;
    assert_eq!(open(mine.clone()).await.0, StatusCode::OK);
    server
        .db
        .write(|tx| tx.execute("UPDATE items SET min_age = 18 WHERE id IN (2, 3, 4)", []).map_err(wms_db::Error::from))
        .await
        .unwrap();
    assert_eq!(open(mine).await.0, StatusCode::NOT_FOUND);
    // Nobody signed in lists nothing.
    assert!(server.client().list_album_extras("2").await.is_err());
}

#[tokio::test]
async fn a_station_starts_with_its_song_and_keeps_to_the_limits() {
    let server = Server::start().await;
    let owner = server.owner().await;
    shelf(&server).await;
    let start = |song: &str| StationStart { song_id: song.into(), limit: None };
    let at = |version| StartStationQuery { version };
    let queue = owner.start_station(&at(Some(0)), &start("3")).await.unwrap();
    let mut ids: Vec<_> = queue.items.iter().map(|e| e.item_id.as_str()).collect();
    assert_eq!((ids[0], queue.current.as_deref()), ("3", Some(queue.items[0].entry_id.as_str())));
    ids.sort_unstable();
    assert_eq!(ids, ["3", "4", "6", "7"]);
    // The rules of the queue's versions are the queue's.
    assert_eq!(code(owner.start_station(&at(None), &start("3")).await), "version_needed");
    assert_eq!(code(owner.start_station(&at(Some(0)), &start("3")).await), "stale_queue");
    let few = StationStart { song_id: "3".into(), limit: Some(2) };
    assert_eq!(owner.start_station(&at(Some(queue.version)), &few).await.unwrap().items.len(), 2);

    let little = child(&server, &owner).await;
    let theirs = little.get_queue().await.unwrap().version;
    let queue = little.start_station(&at(Some(theirs)), &start("3")).await.unwrap();
    assert_eq!(queue.items.iter().map(|e| e.item_id.as_str()).collect::<Vec<_>>(), ["3", "4"]);
    assert_eq!(code(little.start_station(&at(Some(queue.version)), &start("6")).await), "not_found");
}

#[tokio::test]
async fn a_measured_song_says_how_loud_it_is_and_an_album_once_all_are() {
    let server = Server::start().await;
    let owner = server.owner().await;
    shelf(&server).await;
    let measured = |file: i64, gain: f64| {
        server.db.write(move |tx| {
            tx.execute(
                "INSERT INTO file_loudness (file_id, size, modified, source, track_db, track_peak)
                 VALUES (?1, 5, 0, 'measured', ?2, 0.5)",
                wms_db::rusqlite::params![file, gain],
            )
            .map_err(wms_db::Error::from)
        })
    };
    measured(3, -6.0).await.unwrap();
    let said = owner.get_song_loudness("3").await.unwrap();
    assert_eq!((said.track_gain_db, said.album_gain_db, said.track_peak), (Some(-6.0), None, Some(0.5)));
    measured(4, -6.0).await.unwrap();
    assert_eq!(owner.get_song_loudness("3").await.unwrap().album_gain_db, Some(-6.0));
    let artist = owner.get_music_artist("1").await.unwrap();
    let album = artist.albums.iter().find(|a| a.id == "2").unwrap();
    assert_eq!(album.loudness.as_ref().unwrap().album_gain_db, Some(-6.0));
    // A file that changed is measured again, and what was kept no longer counts.
    server
        .db
        .write(|tx| tx.execute("UPDATE media_files SET size = 6 WHERE id = 3", []).map_err(wms_db::Error::from))
        .await
        .unwrap();
    assert_eq!(owner.get_song_loudness("3").await.unwrap().track_gain_db, None);
}
