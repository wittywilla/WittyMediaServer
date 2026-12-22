// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Shows and single titles through the typed client: a show's page, editing it, its pictures and what stands in for
//! them, a frame at any second, a title's own file, what to watch next, several matches at once, and the credits of
//! free pictures. The media is made here, the services answer from fixtures, and nothing is played.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod support;

use std::path::Path;
use std::time::Duration;

use serde_json::json;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_db::rusqlite::params;

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// A picture of one colour, so that two can be told apart.
fn png(red: u8) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(6, 9, image::Rgba([red, 120, 200, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// An account that may see nothing rated over 7.
async fn child(server: &Server, owner: &Client<Wire>) -> Client<Wire> {
    let account =
        NewAccount { name: "sprout".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    let account = owner.create_account(&account).await.unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Default::default() };
    owner.set_limits(&account.id, &limits).await.unwrap();
    server.sign_in("sprout").await
}

struct New<'a> {
    library: i64,
    parent: Option<i64>,
    kind: &'a str,
    title: &'a str,
    genres: &'a [&'a str],
    year: Option<i64>,
    age: i64,
    number: Option<i64>,
}

const NEW: New<'static> =
    New { library: 1, parent: None, kind: "movie", title: "", genres: &[], year: None, age: 0, number: None };

/// A title as a scan would have left it, and its id.
async fn add(server: &Server, new: New<'_>) -> i64 {
    let genres = json!(new.genres).to_string();
    let (library, parent, kind, title) = (new.library, new.parent, new.kind.to_owned(), new.title.to_owned());
    let (year, age, number) = (new.year, new.age, new.number);
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT OR IGNORE INTO libraries (id, name, kind, created_at) VALUES (?1, 'Library ' || ?1, ?2, 0)",
                params![library, if library == 1 { "movies" } else { "shows" }],
            )?;
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, genres, year, min_age, number,
                   added_at, updated_at) VALUES (?1, ?2, ?3, ?4 || coalesce(?2, 0), ?4, lower(?4), ?5, ?6, ?7, ?8, 0, 0)",
                params![library, parent, kind, title, genres, year, age, number],
            )?;
            Ok::<_, wms_library::Error>(tx.last_insert_rowid())
        })
        .await
        .unwrap()
}

/// A show with one season of `count` episodes: the show's id and the episodes'.
async fn show(server: &Server, title: &str, genres: &[&str], age: i64, count: i64) -> (i64, Vec<i64>) {
    let id = add(server, New { library: 2, kind: "show", title, genres, age, ..NEW }).await;
    let season = New { library: 2, parent: Some(id), kind: "season", title: "Season 1", age, number: Some(1), ..NEW };
    let season = add(server, season).await;
    let mut episodes = Vec::new();
    for n in 1..=count {
        let title = format!("{title} part {n}");
        let one = New { library: 2, parent: Some(season), kind: "episode", title: &title, age, number: Some(n), ..NEW };
        episodes.push(add(server, one).await);
    }
    (id, episodes)
}

async fn picture(server: &Server, item: i64, role: &'static str, location: String) {
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, ?2, 'made', ?3)",
                params![item, role, location],
            )?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
}

async fn file(server: &Server, item: i64, path: &Path, seconds: i64) {
    let path = path.to_string_lossy().into_owned();
    let size = std::fs::metadata(&path).unwrap().len() as i64;
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO media_files (item_id, path, size, modified) VALUES (?1, ?2, ?3, 0)",
                params![item, path, size],
            )?;
            tx.execute("UPDATE items SET runtime_ms = ?2 WHERE id = ?1", params![item, seconds * 1000])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
}

/// Four seconds of video whose picture changes all the time, with no sound.
fn made_video(ffmpeg: &Path, at: &Path) {
    let made = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=4:size=160x90:rate=10", "-y"])
        .arg(at)
        .status()
        .unwrap();
    assert!(made.success());
}

#[tokio::test]
async fn a_shows_page_has_its_seasons_and_episodes_for_those_who_may_see_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let (garden, episodes) = show(&server, "Moon Garden", &["Drama"], 0, 3).await;
    let (dark, hidden) = show(&server, "Night Garden", &["Drama"], 18, 1).await;
    let inside = |id: String| ListItemsQuery { parent: Some(id), ..Default::default() };
    owner.set_watched(&episodes[0].to_string()).await.unwrap();
    let kid = child(&server, &owner).await;
    for who in [&owner, &kid] {
        assert_eq!(who.get_item(&garden.to_string()).await.unwrap().title, "Moon Garden");
        let seasons = who.list_items(&inside(garden.to_string())).await.unwrap().items;
        assert_eq!(seasons.len(), 1);
        let page = who.list_items(&inside(seasons[0].id.clone())).await.unwrap().items;
        let ids: Vec<String> = page.iter().map(|e| e.id.clone()).collect();
        assert_eq!(ids, episodes.iter().map(i64::to_string).collect::<Vec<_>>());
    }
    let seasons = owner.list_items(&inside(garden.to_string())).await.unwrap().items;
    let page = owner.list_items(&inside(seasons[0].id.clone())).await.unwrap().items;
    let watched = |i: &Item| i.progress.as_ref().is_some_and(|p| p.watched);
    assert_eq!(page.iter().map(watched).collect::<Vec<_>>(), [true, false, false]);
    // A show for adults isn't there for a child, nor is anything in it.
    assert_eq!(code(kid.get_item(&dark.to_string()).await), "not_found");
    assert_eq!(code(kid.get_item(&hidden[0].to_string()).await), "not_found");
}

fn services() -> wms_metadata::FixtureFetch {
    let found = json!({"id": 21, "name": "Moon Garden", "first_air_date": "2019-01-01", "vote_average": 7.0,
        "overview": "Told by the service."});
    let film = json!({"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01",
        "overview": "A lamp that was lit."});
    wms_metadata::FixtureFetch::new()
        .json("/tv/21", found)
        .json("/movie/11", film)
        .bytes("/shown.png", png(1))
        .bytes("/words.png", b"these are only words".to_vec())
}

async fn keyed(owner: &Client<Wire>) {
    let set = SettingsChange { tmdb_key: Some("a-test-key".into_secret()), ..Default::default() };
    owner.change_settings(&set).await.unwrap();
}

#[tokio::test]
async fn an_administrator_edits_a_shows_every_field() {
    let server = Server::start_describing(services()).await;
    let owner = server.sign_in("owner").await;
    let (garden, _) = show(&server, "Moon Garden", &[], 0, 1).await;
    let id = garden.to_string();
    keyed(&owner).await;
    let kid = child(&server, &owner).await;
    let art = server.images().put(&png(9)).unwrap().reference();
    let edit = |fields: &[(&str, &str)]| TitleEdit {
        fields: Some(fields.iter().map(|(n, v)| FieldValue { name: (*n).into(), value: (*v).into() }).collect()),
        ..Default::default()
    };
    let typed = [
        ("title", "The Moon Garden"),
        ("year", "2018"),
        ("overview", "Typed by a person."),
        ("genres", "Drama, Family"),
        ("poster", art.as_str()),
        ("backdrop", art.as_str()),
        ("contentRating", "PG"),
        ("network", "Lantern TV"),
        ("introStart", "5"),
        ("introEnd", "65"),
    ];
    assert_eq!(code(kid.edit_title("show", &id, &edit(&typed)).await), "forbidden");
    let editor = owner.edit_title("show", &id, &edit(&typed)).await.unwrap().editor;
    for (name, value) in typed {
        let field = editor.fields.iter().find(|f| f.name == name).unwrap();
        assert!(field.locked, "{name} is kept from later scans");
        assert_eq!(field.value, value, "{name}");
    }
    assert_eq!(owner.get_item(&id).await.unwrap().title, "The Moon Garden");
    // An intro ends after it starts, a title has a name, and an end of nothing takes the intro away.
    assert_eq!(code(owner.edit_title("show", &id, &edit(&[("introStart", "70")])).await), "invalid");
    assert_eq!(code(owner.edit_title("show", &id, &edit(&[("introStart", "-1")])).await), "invalid");
    assert_eq!(code(owner.edit_title("show", &id, &edit(&[("title", " ")])).await), "invalid");
    let editor = owner.edit_title("show", &id, &edit(&[("introEnd", "0")])).await.unwrap().editor;
    for name in ["introStart", "introEnd"] {
        assert_eq!(editor.fields.iter().find(|f| f.name == name).unwrap().value, "", "{name}");
    }
    // Looked up again by a service's id: what was typed stays, and an id nobody has says so.
    let choice = |id: &str| MatchChoice { source: "tmdb-tv".into(), id: id.into(), fields: None };
    let matched = owner.match_title("show", &id, &choice("21")).await.unwrap().editor;
    assert_eq!(matched.matching.id.as_deref(), Some("21"));
    let overview = |e: &TitleEditor| e.fields.iter().find(|f| f.name == "overview").unwrap().value.clone();
    assert_eq!(overview(&matched), "Typed by a person.");
    assert!(owner.match_title("show", &id, &choice("404")).await.is_err());
    let again = owner.refresh_title("show", &id, &RefreshInput { fields: None }).await.unwrap().editor;
    assert_eq!(overview(&again), "Typed by a person.");
    // The choices for the picker start with what it has now, and are the administrator's.
    for kind in [ArtKind::Poster, ArtKind::Backdrop] {
        let query = ListTitleArtworkQuery { kind };
        let choices = owner.list_title_artwork("show", &id, &query).await.unwrap().candidates;
        assert!(choices.iter().any(|c| c.url == art && c.selected), "{choices:?}");
        assert_eq!(code(kid.list_title_artwork("show", &id, &query).await), "forbidden");
    }
}

#[tokio::test]
async fn a_shows_pictures_stand_in_for_each_other() {
    let server = Server::start_scanning().await;
    let token = server.token("owner").await;
    let (garden, _) = show(&server, "Moon Garden", &[], 0, 1).await;
    let (bare, episodes) = show(&server, "Bare Garden", &[], 0, 2).await;
    let season: i64 = server
        .db
        .read(move |c| {
            Ok::<_, wms_library::Error>(
                c.query_row("SELECT id FROM items WHERE parent_id = ?1", [garden], |r| r.get(0))?,
            )
        })
        .await
        .unwrap();
    let get = async |id: String| {
        let (status, _, body) = server.fetch_bytes("GET", &format!("/api/v2/pictures/{id}"), token.expose()).await;
        (status.as_u16(), body.to_vec())
    };
    let of_show = server.images().put(&png(1)).unwrap().reference();
    picture(&server, garden, "poster", of_show).await;
    // The backdrop is the poster, and so is a season's unless only its own will do.
    assert_eq!(get(format!("{garden}-backdrop")).await, (200, png(1)));
    assert_eq!(get(format!("{garden}-season-1")).await, (200, png(1)));
    assert_eq!(get(format!("{garden}-season-9")).await, (200, png(1)));
    assert_eq!(get(format!("{garden}-season-1?strict=true")).await.0, 404);
    assert_eq!(get(format!("{garden}-season-x")).await.0, 404);
    let of_season = server.images().put(&png(2)).unwrap().reference();
    picture(&server, season, "poster", of_season).await;
    assert_eq!(get(format!("{garden}-season-1?strict=true")).await, (200, png(2)));
    // A show with none has its first episode's, and nothing when that has none and there is no file to look in.
    assert_eq!(get(format!("{bare}-poster")).await.0, 404);
    let still = server.images().put(&png(3)).unwrap().reference();
    picture(&server, episodes[0], "thumbnail", still).await;
    for role in ["poster", "backdrop", "season-1"] {
        assert_eq!(get(format!("{bare}-{role}")).await, (200, png(3)), "{role}");
    }
    assert_eq!(get(format!("{bare}-logo")).await.0, 404);
}

#[tokio::test]
async fn a_frame_of_a_video_is_shown_at_any_second() {
    let Ok(tools) = wms_media::Tools::locate(wms_media::Locate::from_env()).await else { return };
    let folder = tempfile::tempdir().unwrap();
    let video = folder.path().join("part.mp4");
    made_video(&tools.ffmpeg, &video);
    let server = Server::start_describing_with(services(), Some(tools)).await;
    let owner = server.sign_in("owner").await;
    let film = add(&server, New { title: "Paper Lantern", age: 18, ..NEW }).await;
    let book = add(&server, New { kind: "book", title: "A Book", ..NEW }).await;
    let (bare, episodes) = show(&server, "Bare Garden", &[], 0, 1).await;
    for item in [film, book, episodes[0]] {
        let own = folder.path().join(format!("{item}.mp4"));
        std::fs::copy(&video, &own).unwrap();
        file(&server, item, &own, 4).await;
    }
    child(&server, &owner).await;
    let (token, kid) = (server.token("owner").await, server.token("sprout").await);
    let get = async |id: String, token: &str| {
        let (status, _, body) = server.fetch_bytes("GET", &format!("/api/v2/pictures/{id}"), token).await;
        (status.as_u16(), body.to_vec())
    };
    let (status, first) = get(format!("{film}-scene-0"), token.expose()).await;
    assert_eq!(status, 200);
    assert!(wms_pictures::sniff(&first).is_some_and(|k| k.mime() == "image/jpeg"));
    let last = get(format!("{film}-scene-3"), token.expose()).await;
    assert!(last.0 == 200 && last.1 != first, "another second is another frame");
    assert_eq!(get(format!("{film}-scene-5000"), token.expose()).await, last, "never past the end");
    for id in [format!("{film}-scene-x"), format!("{film}-scene--1"), format!("{book}-scene-0"), "999-scene-0".into()] {
        assert_eq!(get(id.clone(), token.expose()).await.0, 404, "{id}");
    }
    assert_eq!(get(format!("{film}-scene-0"), kid.expose()).await.0, 404);
    // A show with no picture anywhere is a frame of its first episode.
    assert_eq!(get(format!("{bare}-poster"), token.expose()).await.0, 200);
}

#[tokio::test]
async fn a_titles_own_file_is_sent_whole_or_in_pieces() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let kinds = [
        ("movie", "film.mkv", "video/x-matroska"),
        ("video", "clip.mp4", "video/mp4"),
        ("book", "story.epub", "application/epub+zip"),
        ("book", "paper.pdf", "application/pdf"),
        ("comic", "strip.cbz", "application/vnd.comicbook+zip"),
        // What a file's bytes look like changes nothing: a page kept as a book is not sent as a page.
        ("book", "page.html", "application/octet-stream"),
    ];
    child(&server, &owner).await;
    let (token, kid) = (server.token("owner").await, server.token("sprout").await);
    for (kind, name, mime) in kinds {
        let at = folder.path().join(name);
        std::fs::write(&at, b"<html>0123456789").unwrap();
        let item = add(&server, New { kind, title: name, age: 18, ..NEW }).await;
        file(&server, item, &at, 60).await;
        let path = format!("/api/v2/items/{item}/file");
        let (status, headers, body) = server.fetch_bytes("GET", &path, token.expose()).await;
        assert_eq!((status.as_u16(), &body[..]), (200, &b"<html>0123456789"[..]), "{name}");
        assert_eq!(
            (&headers["content-type"], &headers["x-content-type-options"]),
            (&mime.parse().unwrap(), &"nosniff".parse().unwrap())
        );
        let shut = headers["content-security-policy"].to_str().unwrap().contains("sandbox");
        assert_eq!(shut, mime != "application/pdf", "{name}");
        let part = [("range", "bytes=6-8")];
        let (status, headers, body) =
            server.bytes("GET", &path, Some(token.expose()), &part, bytes::Bytes::new()).await;
        assert_eq!((status.as_u16(), &body[..]), (206, &b"012"[..]), "{name}");
        assert_eq!(headers["content-range"], "bytes 6-8/16");
        assert_eq!(server.fetch_bytes("GET", &path, kid.expose()).await.0, 404, "{name}");
    }
    // A song has its own address, a show has no file, and a file that is gone is not there.
    let song = add(&server, New { kind: "track", title: "Song", ..NEW }).await;
    std::fs::write(folder.path().join("song.flac"), b"0123456789").unwrap();
    file(&server, song, &folder.path().join("song.flac"), 60).await;
    let (garden, _) = show(&server, "Moon Garden", &[], 0, 1).await;
    for item in [song, garden, 999] {
        let path = format!("/api/v2/items/{item}/file");
        assert_eq!(server.fetch_bytes("GET", &path, token.expose()).await.0, 404);
    }
}

#[tokio::test]
async fn one_title_is_picked_to_watch_next() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let film = |title: &'static str, genres: &'static [&'static str], year: i64, age: i64| New {
        title,
        genres,
        year: Some(year),
        age,
        ..NEW
    };
    let first = add(&server, film("Swamptale", &["Comedy", "Family"], 2001, 0)).await;
    let near = add(&server, film("Kite Flyers", &["Comedy", "Family"], 2003, 0)).await;
    let sequel = add(&server, film("Swamptale 2", &["Comedy"], 2012, 18)).await;
    let far = add(&server, film("Slow Boats", &["Drama"], 1960, 0)).await;
    let kid = child(&server, &owner).await;
    let next = async |who: &Client<Wire>, id: i64| who.get_watch_next(&id.to_string()).await.unwrap();
    let id = |i: &Option<Item>| i.as_ref().map(|i| i.id.parse::<i64>().unwrap());
    // One of the same series first, then what shares the most; never what this account watched or may not see.
    let picked = next(&owner, first).await;
    assert_eq!((id(&picked.item), id(&picked.show)), (Some(sequel), None));
    assert_eq!(id(&next(&kid, first).await.item), Some(near));
    owner.set_watched(&sequel.to_string()).await.unwrap();
    assert_eq!(id(&next(&owner, first).await.item), Some(near));
    owner.set_watched(&near.to_string()).await.unwrap();
    assert_eq!(id(&next(&owner, first).await.item), Some(far));
    owner.set_watched(&far.to_string()).await.unwrap();
    assert_eq!(id(&next(&owner, first).await.item), None);
    assert_eq!(code(kid.get_watch_next(&sequel.to_string()).await), "not_found");

    // After an episode: another show with something left, and the episode to start it with.
    let (_, garden) = show(&server, "Moon Garden", &["Drama", "Family"], 0, 2).await;
    let (tale, tales) = show(&server, "Tall Tale", &["Drama", "Family"], 0, 2).await;
    let (other, others) = show(&server, "Other Tale", &["Quiz"], 0, 1).await;
    owner.set_watched(&tales[0].to_string()).await.unwrap();
    let picked = next(&owner, garden[1]).await;
    assert_eq!((id(&picked.item), id(&picked.show)), (Some(tales[1]), Some(tale)));
    owner.set_watched(&tales[1].to_string()).await.unwrap();
    let picked = next(&owner, garden[1]).await;
    assert_eq!((id(&picked.item), id(&picked.show)), (Some(others[0]), Some(other)));
}

#[tokio::test]
async fn several_matches_are_accepted_at_once() {
    let server = Server::start_describing(services()).await;
    let owner = server.sign_in("owner").await;
    keyed(&owner).await;
    let film = add(&server, New { title: "Paper Lantern", ..NEW }).await;
    let (garden, _) = show(&server, "Moon Garden", &[], 0, 1).await;
    let choice = |target: &str, id: i64, source: &str, source_id: &str| TitleMatchChoice {
        target: target.into(),
        id: id.to_string(),
        source: source.into(),
        source_id: source_id.into(),
    };
    let choices = MatchChoices {
        choices: vec![
            choice("item", film, "tmdb", "11"),
            choice("item", 999, "tmdb", "11"),
            choice("item", garden, "tmdb-tv", "21"),
            choice("show", garden, "tmdb-tv", "21"),
        ],
    };
    let kid = child(&server, &owner).await;
    assert_eq!(code(kid.accept_matches(&choices).await), "forbidden");
    let done = owner.accept_matches(&choices).await.unwrap();
    assert_eq!((done.done, done.batches.len(), done.failed.len()), (2, 2, 2), "{done:?}");
    for (target, id, matched) in [("item", film, "11"), ("show", garden, "21")] {
        let editor = owner.get_title_editor(target, &id.to_string()).await.unwrap();
        assert_eq!(editor.matching.id.as_deref(), Some(matched));
    }
    // Each is undone on its own.
    owner.undo_meta_batch(&UndoInput { batch: done.batches[0].clone() }).await.unwrap();
    assert!(owner.get_title_editor("item", &film.to_string()).await.unwrap().matching.id.is_none());
    assert!(owner.get_title_editor("show", &garden.to_string()).await.unwrap().matching.id.is_some());
    // From one to a hundred.
    assert!(owner.accept_matches(&MatchChoices { choices: Vec::new() }).await.is_err());
    let many = MatchChoices { choices: vec![choice("item", film, "tmdb", "11"); 101] };
    assert!(owner.accept_matches(&many).await.is_err());
}

#[tokio::test]
async fn pictures_are_credited_and_looked_at_before_they_are_chosen() {
    let server = Server::start_describing(services()).await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let films = folder.path().join("films");
    std::fs::create_dir_all(&films).unwrap();
    let input = LibraryInput {
        name: "Films".into(),
        kind: LibraryKind::Movies,
        folders: vec![films.to_string_lossy().into_owned()],
    };
    let library = owner.create_library(&input).await.unwrap().id;
    // The scan of the empty folder ends first: it would take what is added below for files that have gone.
    for _ in 0..200 {
        let scan = owner.get_scan(&library).await.unwrap();
        if !scan.scanning && scan.result.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let open = add(&server, New { title: "Paper Lantern", ..NEW }).await;
    let dark = add(&server, New { title: "Night Heron", age: 18, ..NEW }).await;
    let credit =
        |n: u8| json!({"page": format!("https://commons.example/{n}"), "license": "CC BY 4.0", "credit": "A. Person"});
    let said = json!({"artCredits": {"poster": credit(1), "backdrop": credit(2)}}).to_string();
    server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET extra = ?1", [said])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap();
    let kid = child(&server, &owner).await;
    let seen = |c: &ArtworkCredits| {
        c.pictures.iter().map(|p| (p.id.parse::<i64>().unwrap(), p.kind.clone())).collect::<Vec<_>>()
    };
    let word = |s: &str| s.to_owned();
    let all = owner.get_artwork_credits().await.unwrap();
    assert_eq!(
        seen(&all),
        [(dark, word("backdrop")), (dark, word("poster")), (open, word("backdrop")), (open, word("poster"))]
    );
    let one = &all.pictures[3];
    assert_eq!((one.target.as_str(), one.title.as_str(), one.license.as_str()), ("item", "Paper Lantern", "CC BY 4.0"));
    assert_eq!((one.page.as_str(), one.credit.as_deref()), ("https://commons.example/1", Some("A. Person")));
    let theirs = kid.get_artwork_credits().await.unwrap();
    assert_eq!(seen(&theirs), [(open, word("backdrop")), (open, word("poster"))]);

    // A picture from the web, from the server's own store and from a library; nothing else.
    std::fs::write(films.join("poster.png"), png(5)).unwrap();
    std::fs::write(films.join("notes.png"), b"these are only words").unwrap();
    std::fs::write(folder.path().join("outside.png"), png(6)).unwrap();
    let kept = server.images().put(&png(4)).unwrap().reference();
    let (token, small) = (server.token("owner").await, server.token("sprout").await);
    let look = async |src: &str, token: &str| {
        let src: String = src.bytes().map(|b| format!("%{b:02X}")).collect();
        let (status, headers, body) =
            server.fetch_bytes("GET", &format!("/api/v2/artwork/preview?src={src}"), token).await;
        let kind = headers.get("content-type").map(|t| t.to_str().unwrap().to_owned()).unwrap_or_default();
        (status.as_u16(), kind, body.to_vec())
    };
    let at = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
    // One from the web is written again before it is kept, so only its kind is known.
    let (status, kind, body) = look("https://pictures.example/shown.png", token.expose()).await;
    assert_eq!((status, kind.as_str()), (200, "image/jpeg"));
    assert!(wms_pictures::sniff(&body).is_some());
    for (src, shown) in [(kept.clone(), png(4)), (at(films.join("poster.png")), png(5))] {
        assert_eq!(look(&src, token.expose()).await, (200, "image/png".to_owned(), shown), "{src}");
    }
    for src in [
        "https://pictures.example/words.png".to_owned(),
        at(films.join("notes.png")),
        at(folder.path().join("outside.png")),
        "/etc/passwd".to_owned(),
        "cache:nothing".to_owned(),
        String::new(),
    ] {
        assert_eq!(look(&src, token.expose()).await.0, 400, "{src}");
    }
    assert_eq!(look(&kept, small.expose()).await.0, 403);
}

#[tokio::test]
async fn when_the_listings_were_agreed_to_is_kept() {
    let server = Server::start_scanning().await;
    let owner = server.sign_in("owner").await;
    keyed(&owner).await;
    let before = owner.get_listings().await.unwrap();
    assert!(before.accepted_at.is_none() && before.accepted.is_empty());
    let choice = ListingChoice { enabled: true, region: "NL".into(), accepted: Some(before.statements) };
    let on = owner.set_listings(&choice).await.unwrap();
    assert!(on.enabled && !on.accepted.is_empty());
    let when = on.accepted_at.expect("when it was agreed to");
    // Turning them off and on again asks nothing and keeps the first answer's time.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    for enabled in [false, true] {
        let choice = ListingChoice { enabled, region: "NL".into(), accepted: None };
        assert_eq!(owner.set_listings(&choice).await.unwrap().accepted_at, Some(when.clone()));
    }
}
