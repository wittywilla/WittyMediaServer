// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A games library scanned by its module, and a film library whose disc images a module takes: this test program,
//! started again as the module, over real folders.

#![allow(clippy::unwrap_used)]

#[path = "../../wms-modules/tests/support/package.rs"]
mod package;
mod support;

use std::path::Path;
use std::time::Duration;

use axum::http::HeaderMap;
use serde_json::json;
use support::{IntoSecret, Server, Wire};
use witty::{Cx, Module, Problem, host::ReadScanFileParams};
use witty_client_api::{Client, Error, types::*};
use wms_modules::{Identified, Identify};

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var_os("WITTY_PROCESS").is_none() {
        return;
    }
    let _ = Module::new().identify(identify).run().await;
}

/// Takes roms and discs. The discs of one game are a group, and each brings its sheet. It can't read one rom, and
/// stops altogether on another.
async fn identify(cx: Cx, f: Identify) -> Result<Identified, Problem> {
    if f.kind == "movies" {
        return image(cx, f).await;
    }
    assert_eq!(f.kind, "games");
    assert!(f.size.is_some() && f.modified.is_some());
    let name = f.path.rsplit('/').next().unwrap_or_default();
    let (stem, ending) = name.rsplit_once('.').unwrap_or((name, ""));
    match (stem, ending) {
        ("Torn Map", _) => Err(Problem::new(422, "ROM422", "That rom can't be read", "")),
        ("Trapdoor", _) => std::process::exit(1),
        (_, "rom") => Ok(Identified {
            claim: true,
            kind: Some("rom".into()),
            title: Some(format!("{stem} the Game")),
            ..Default::default()
        }),
        (_, "bin") => Ok(Identified {
            claim: true,
            kind: Some("disc".into()),
            title: Some("Quiet Quay".into()),
            group: Some("quiet-quay".into()),
            files: vec![format!("{stem}.CUE")],
            ..Default::default()
        }),
        // A sheet looks like a thing of its own until its disc says otherwise.
        (_, "cue") => Ok(Identified { claim: true, kind: Some("sheet".into()), ..Default::default() }),
        _ => Ok(Identified::default()),
    }
}

/// A server whose modules run this program, with the play module installed and off.
async fn server() -> Server {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let server = Server::start_modules([&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec()).await;
    let folder = tempfile::tempdir().unwrap();
    let more = json!({"extends": {"scan": {"libraryKinds": ["games"], "process": "main", "identify": true}},
        "views": {"player": {"root": "web", "title": "Player", "fallback": false}}});
    let page = [("web/index.html", json!("a page"))];
    let play = package::package(folder.path(), &package::manifest("play", &[], more), &page);
    server.modules.install_trusted(&play, &wms_modules::Actor::default()).await.unwrap();
    server
}

fn write(folder: &Path, names: &[&str]) {
    for name in names {
        let path = folder.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, name).unwrap();
    }
}

async fn library(owner: &Client<Wire>, folder: &Path) -> String {
    let folders = vec![folder.to_string_lossy().into_owned()];
    owner.create_library(&LibraryInput { name: "Games".into(), kind: LibraryKind::Games, folders }).await.unwrap().id
}

/// Scans a library, and waits for the end.
async fn scan(owner: &Client<Wire>, library: &str) -> ScanStatus {
    let started = owner.start_scan(library, &ScanRequest { mode: None }).await.unwrap();
    assert!(matches!(started.outcome, ScanOutcome::Started | ScanOutcome::AlreadyRunning), "{started:?}");
    for _ in 0..1200 {
        let status = owner.get_scan(library).await.unwrap();
        if !status.scanning && status.result.is_some() {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the scan did not end");
}

/// Why a request was refused.
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// The items that are there, each its title, the module's word for it and its files' names in order.
async fn items(server: &Server) -> Vec<(String, String, Vec<String>)> {
    server
        .db
        .read(|c| {
            let mut q = c.prepare(
                "SELECT i.title, json_extract(i.extra, '$.moduleKind'), m.path FROM items i
                 JOIN media_files m ON m.item_id = i.id
                 WHERE i.missing = 0 AND m.missing = 0 AND i.identified_by = 'play' ORDER BY i.title, m.part",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            let mut out: Vec<(String, String, Vec<String>)> = Vec::new();
            for row in rows {
                let (title, kind, path): (String, String, String) = row?;
                let name = Path::new(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                match out.last_mut().filter(|(t, ..)| *t == title) {
                    Some((_, _, files)) => files.push(name),
                    None => out.push((title, kind, vec![name])),
                }
            }
            Ok::<_, wms_db::Error>(out)
        })
        .await
        .unwrap()
}

fn item(title: &str, kind: &str, files: &[&str]) -> (String, String, Vec<String>) {
    (title.into(), kind.into(), files.iter().map(|f| (*f).to_owned()).collect())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_games_library_is_scanned_by_its_module_and_a_group_of_files_is_one_item() {
    let server = server().await;
    let owner = server.sign_in("owner").await;
    server.modules.set("play", true, vec![], &wms_modules::Actor::default()).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    let discs = ["discs/one/Quay 1.bin", "discs/one/Quay 1.cue", "discs/two/Quay 2.bin", "discs/two/Quay 2.cue"];
    write(folder.path(), &["Harbour Run.rom", "notes.txt"]);
    write(folder.path(), &discs);
    let id = library(&owner, folder.path()).await;
    let status = scan(&owner, &id).await;
    assert!(status.problems.is_empty(), "{status:?}");
    let expected = [
        item("Harbour Run the Game", "rom", &["Harbour Run.rom"]),
        item("Quiet Quay", "disc", &["Quay 1.bin", "Quay 1.cue", "Quay 2.bin", "Quay 2.cue"]),
    ];
    assert_eq!(items(&server).await, expected);
    // What has gone is gone at the next scan, and the rest stays one item each.
    std::fs::remove_file(folder.path().join("Harbour Run.rom")).unwrap();
    scan(&owner, &id).await;
    assert_eq!(items(&server).await, expected[1..]);
    server.modules.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_scan_whose_module_is_off_says_which_one_and_keeps_the_items() {
    let server = server().await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    write(folder.path(), &["Harbour Run.rom"]);
    let id = library(&owner, folder.path()).await;
    let path = format!("/api/v2/libraries/{id}/scan");
    let token = server.token("owner").await;
    for (body, status) in [(r#"{}"#, 202), (r#"{"mode":"half"}"#, 400)] {
        let said = server.raw("POST", &path, Some(token.expose()), Some(("application/json", body))).await;
        assert_eq!(said.0, status, "{}", said.2);
    }
    let ask = ScanRequest { mode: None };
    let off = owner.start_scan(&id, &ask).await.unwrap();
    assert_eq!(off.outcome, ScanOutcome::ModuleOff, "installed, and off");
    let module = off.module.unwrap();
    assert_eq!((module.id.as_str(), module.name.as_str()), ("play", "Echo"));
    assert!(!owner.get_scan(&id).await.unwrap().scanning);

    server.modules.set("play", true, vec![], &wms_modules::Actor::default()).await.unwrap();
    scan(&owner, &id).await;
    let kept = [item("Harbour Run the Game", "rom", &["Harbour Run.rom"])];
    assert_eq!(items(&server).await, kept);
    server.modules.set("play", false, vec![], &wms_modules::Actor::default()).await.unwrap();
    assert_eq!(owner.start_scan(&id, &ask).await.unwrap().outcome, ScanOutcome::ModuleOff);
    assert_eq!(items(&server).await, kept);

    // With no module that scans games, there is nothing to turn on: the scan says what is missing, and keeps the items.
    server.modules.remove("play", false, &wms_modules::Actor::default()).await.unwrap();
    let none = owner.start_scan(&id, &ask).await.unwrap();
    assert_eq!((none.outcome, none.module.is_none()), (ScanOutcome::Started, true));
    let said = missing_module(&owner, &id).await;
    assert!(said.starts_with("No installed module scans games libraries"), "{said}");
    assert_eq!(items(&server).await, kept);
    // Nor is another such library made, by itself or by its folders. Kinds the server knows need no module.
    let folders = vec![folder.path().to_string_lossy().into_owned()];
    let games = LibraryInput { name: "More".into(), kind: LibraryKind::Games, folders: folders.clone() };
    assert_eq!(code(owner.create_library(&games).await), "no_module");
    let adding = LibraryFoldersInput { kind: LibraryKind::Games, folders, name: None, grouping: None };
    assert_eq!(code(owner.add_library_folders(&adding).await), "no_module");
    owner.create_library(&LibraryInput { kind: LibraryKind::Books, ..games }).await.unwrap();
    server.modules.stop().await;
}

/// Waits for a scan with no module to end, and gives what it said.
async fn missing_module(owner: &Client<Wire>, library: &str) -> String {
    for _ in 0..1200 {
        let status = owner.get_scan(library).await.unwrap();
        if !status.scanning && !status.problems.is_empty() {
            assert_eq!(status.problems.len(), 1, "{status:?}");
            return status.problems[0].message.clone();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the scan did not end");
}

/// Every way to a game, as this person finds it: listed, searched for, among what was added last, in its library's
/// rows, by its id, its picture, its file, its sound, and playing it. Each is the status or the count of games.
async fn ways(server: &Server, name: &str, library: &str, game: &str) -> Vec<(&'static str, u16)> {
    let client = server.sign_in(name).await;
    let token = server.token(name).await;
    let token = token.expose();
    let count = |page: ItemPage| page.items.iter().filter(|i| i.id == game).count() as u16;
    let newest = ListItemsQuery { sort: Some(ItemSort::Added), descending: Some(true), ..Default::default() };
    let by_word = ListItemsQuery { module_kind: Some("rom".into()), ..Default::default() };
    let search = SearchItemsQuery {
        q: "harbour".into(),
        library: None,
        kind: None,
        module: None,
        module_kind: None,
        limit: None,
        cursor: None,
    };
    let get = |path: String| async move { server.raw("GET", &path, Some(token), None).await.0.as_u16() };
    let (_, _, profiles) = server.raw("GET", "/api/v2/playback/profiles", Some(token), None).await;
    let profiles: serde_json::Value = serde_json::from_str(&profiles).unwrap();
    let device = profiles["profiles"][0]["device"].clone();
    let play = json!({ "device": device }).to_string();
    let play = server
        .raw("POST", &format!("/api/v2/items/{game}/playback"), Some(token), Some(("application/json", &play)))
        .await;
    let (_, _, rows) = server.raw("GET", &format!("/api/v2/libraries/{library}/for-you"), Some(token), None).await;
    vec![
        ("listed", count(client.list_items(&ListItemsQuery::default()).await.unwrap())),
        ("listed by the module's word", count(client.list_items(&by_word).await.unwrap())),
        ("added last", count(client.list_items(&newest).await.unwrap())),
        ("searched for", count(client.search_items(&search).await.unwrap())),
        ("in its library's rows", u16::from(rows.contains("Harbour Run"))),
        ("by its id", get(format!("/api/v2/items/{game}")).await),
        ("its picture", get(format!("/api/v2/pictures/{game}-poster")).await),
        ("its file", get(format!("/api/v2/items/{game}/file")).await),
        ("its sound", get(format!("/api/v2/items/{game}/stream")).await),
        ("playing it", u16::from(play.0.as_u16() != 404)),
    ]
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_with_games_off_reaches_no_game_while_the_module_is_on_off_or_removed() {
    let server = server().await;
    let owner = server.sign_in("owner").await;
    server.modules.set("play", true, vec![], &wms_modules::Actor::default()).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    write(folder.path(), &["Harbour Run.rom"]);
    let library = library(&owner, folder.path()).await;
    scan(&owner, &library).await;
    let page = owner.list_items(&ListItemsQuery { module: Some("play".into()), ..Default::default() }).await.unwrap();
    assert_eq!(page.items.len(), 1, "{page:?}");
    let game = page.items[0].clone();
    // The server's own word for what it is, and the module's beside it.
    assert_eq!(game.kind, ItemKind::Video);
    assert_eq!((game.module.as_deref(), game.module_kind.as_deref()), (Some("play"), Some("rom")));
    let other = ListItemsQuery { module: Some("other".into()), ..Default::default() };
    assert!(owner.list_items(&other).await.unwrap().items.is_empty());
    let id: i64 = game.id.parse().unwrap();
    give_poster(&server, id).await;

    for (name, limits) in [
        ("nogames", Limits { off: Some(vec![LimitFeature::Games]), ..Limits::default() }),
        // A game with no rating, for someone who may only have rated ones.
        (
            "rated",
            Limits {
                kinds: Some(KindAges { game: Some(AgeLimit { age: 18, unrated: false }), ..KindAges::default() }),
                ..Limits::default()
            },
        ),
    ] {
        let new = NewAccount {
            name: name.into(),
            password: Some(support::PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        };
        let made = owner.create_account(&new).await.unwrap();
        owner.set_limits(&made.id, &limits).await.unwrap();
    }
    let open = vec![
        ("listed", 1),
        ("listed by the module's word", 1),
        ("added last", 1),
        ("searched for", 1),
        ("in its library's rows", 1),
        ("by its id", 200),
        ("its picture", 200),
        ("its file", 200),
        // A game is no song, whoever asks.
        ("its sound", 404),
        ("playing it", 1),
    ];
    let shut: Vec<_> = open.iter().map(|(way, n)| (*way, if *n == 1 { 0 } else { 404 })).collect();
    for state in ["the module is on", "the module is off", "the module is removed"] {
        match state {
            "the module is off" => {
                server.modules.set("play", false, vec![], &wms_modules::Actor::default()).await.unwrap();
                let off = owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
                assert_eq!(off.outcome, ScanOutcome::ModuleOff);
            }
            "the module is removed" => {
                server.modules.remove("play", false, &wms_modules::Actor::default()).await.unwrap();
                owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
                missing_module(&owner, &library).await;
            }
            _ => {}
        }
        assert_eq!(ways(&server, "owner", &library, &game.id).await, open, "{state}");
        assert_eq!(ways(&server, "nogames", &library, &game.id).await, shut, "{state}: games are off");
        assert_eq!(ways(&server, "rated", &library, &game.id).await, shut, "{state}: no rating");
    }
    server.modules.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_the_module_fails_on_is_left_and_the_scan_finishes() {
    let server = server().await;
    let owner = server.sign_in("owner").await;
    server.modules.set("play", true, vec![], &wms_modules::Actor::default()).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    // The one the module fails on was fine once, under a name it could read.
    write(folder.path(), &["Harbour Run.rom", "Kite Club.rom", "Paper Boat.rom"]);
    let id = library(&owner, folder.path()).await;
    scan(&owner, &id).await;
    write(folder.path(), &["Torn Map.rom", "Trapdoor.rom"]);
    // Far more files than may go without an answer in a row: one crash is one file's trouble, not theirs.
    let crates: Vec<String> = (10..50).map(|n| format!("Crate {n}.rom")).collect();
    write(folder.path(), &crates.iter().map(String::as_str).collect::<Vec<_>>());
    let torn = folder.path().join("Torn Map.rom").to_string_lossy().into_owned();
    let was = folder.path().join("Paper Boat.rom").to_string_lossy().into_owned();
    std::fs::remove_file(&was).unwrap();
    let moved = torn.clone();
    server
        .db
        .write(move |tx| {
            tx.execute("UPDATE media_files SET path = ?1 WHERE path = ?2", [&moved, &was])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();

    let status = scan(&owner, &id).await;
    let mut left: Vec<_> = status.problems.iter().filter_map(|p| p.path.clone()).collect();
    left.sort_unstable();
    let trapdoor = folder.path().join("Trapdoor.rom").to_string_lossy().into_owned();
    assert_eq!(left, [torn, trapdoor], "{status:?}");
    assert!(status.problems.iter().all(|p| p.message.contains("Echo couldn't say what this file is")), "{status:?}");
    let mut expected: Vec<_> =
        (10..50).map(|n| item(&format!("Crate {n} the Game"), "rom", &[&format!("Crate {n}.rom")])).collect();
    expected.extend([
        item("Harbour Run the Game", "rom", &["Harbour Run.rom"]),
        item("Kite Club the Game", "rom", &["Kite Club.rom"]),
        item("Paper Boat the Game", "rom", &["Torn Map.rom"]),
    ]);
    assert_eq!(items(&server).await, expected, "the others are taken in, and what was known of the file is kept");
    server.modules.stop().await;
}

/// Takes DVD images in film libraries: it reads each one's start through the host to know it. An `.img` it calls a
/// CD. Anything else it is asked about it would take too, which would show. One image it has a problem with.
async fn image(cx: Cx, f: Identify) -> Result<Identified, Problem> {
    let stem = f.path.rsplit('/').next().unwrap_or_default().trim_end_matches(".iso").to_owned();
    if stem.starts_with("Torn Map") {
        return Err(Problem::new(422, "DISC422", "That image can't be read", ""));
    }
    if f.path.ends_with(".img") {
        return Ok(Identified { claim: true, kind: Some("cd".into()), ..Default::default() });
    }
    if f.path.ends_with(".iso") {
        let q = ReadScanFileParams { library: f.library, path: f.path, range: "bytes=0-".into() };
        let part = cx.host().read_scan_file(&q, HeaderMap::new()).await?;
        let bytes = axum::body::to_bytes(part.into_body(), 1 << 20).await.unwrap();
        if !bytes.windows(8).any(|w| w == b"VIDEO_TS") {
            return Ok(Identified::default());
        }
    }
    Ok(Identified { claim: true, kind: Some("dvd-iso".into()), ..Default::default() })
}

/// The start of a disc's image, with this folder in it.
fn disc(path: &Path, holds: &str) {
    let mut image = vec![0u8; 0x8000];
    image.extend_from_slice(b"\x01CD001\x01");
    image.extend_from_slice(&[0; 3000]);
    image.extend_from_slice(holds.as_bytes());
    std::fs::write(path, image).unwrap();
}

/// Every item there is: its title, the module that has it and that module's word for it.
async fn titles(server: &Server) -> Vec<(String, Option<String>, Option<String>)> {
    server
        .db
        .read(|c| {
            let mut q = c.prepare(
                "SELECT title, identified_by, json_extract(extra, '$.moduleKind') FROM items WHERE missing = 0
                 ORDER BY title",
            )?;
            let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok::<_, wms_db::Error>(rows.collect::<Result<_, _>>()?)
        })
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disc_module_takes_the_images_it_knows_in_a_film_library_and_the_rest_stays_the_servers() {
    let server = server().await;
    let owner = server.sign_in("owner").await;
    let made = tempfile::tempdir().unwrap();
    let asks = [("media.read", false)];
    let hook = |endings: serde_json::Value| {
        let scan = json!({"libraryKinds": ["movies"], "process": "main", "identify": true, "extensions": endings});
        json!({"extends": {"scan": scan}})
    };
    // One that lists no endings is offered nothing, though it would take everything.
    for (id, endings) in [("discs", json!([".iso", ".img"])), ("anything", json!([]))] {
        let file = package::package(made.path(), &package::manifest(id, &asks, hook(endings)), &[]);
        server.modules.install_trusted(&file, &wms_modules::Actor::default()).await.unwrap();
    }
    server.modules.set("anything", true, vec!["media.read".into()], &wms_modules::Actor::default()).await.unwrap();

    let folder = tempfile::tempdir().unwrap();
    let film = std::fs::File::create(folder.path().join("Kite Flyers (2014).mkv")).unwrap();
    film.set_len(6 << 20).unwrap();
    disc(&folder.path().join("Paper Lantern (2011).iso"), "VIDEO_TS");
    disc(&folder.path().join("Glass Harbour (2012).iso"), "BDMV");
    disc(&folder.path().join("Torn Map (2013).iso"), "VIDEO_TS");
    // Whole sectors of sound and no file system: an audio CD.
    let sound: Vec<u8> = (0..2352 * 4).map(|n| (n % 251) as u8 + 1).collect();
    std::fs::write(folder.path().join("Night Songs (1999).img"), sound).unwrap();
    let folders = vec![folder.path().to_string_lossy().into_owned()];
    let input = LibraryInput { name: "Films".into(), kind: LibraryKind::Movies, folders };
    let id = owner.create_library(&input).await.unwrap().id;

    // With the module off, the images are discs of the server's own.
    let status = scan(&owner, &id).await;
    assert!(status.problems.is_empty(), "{status:?}");
    let own = |title: &str| (title.to_owned(), None, None);
    let alone = [own("Glass Harbour"), own("Kite Flyers"), own("Night Songs"), own("Paper Lantern"), own("Torn Map")];
    assert_eq!(titles(&server).await, alone);

    server.modules.set("discs", true, vec!["media.read".into()], &wms_modules::Actor::default()).await.unwrap();
    let status = scan(&owner, &id).await;
    let mut expected = alone.clone();
    expected[2] = ("Night Songs".into(), Some("discs".into()), Some("cd".into()));
    expected[3] = ("Paper Lantern".into(), Some("discs".into()), Some("dvd-iso".into()));
    assert_eq!(titles(&server).await, expected);
    // A title says whose it is and what its module calls it, and its disc is the one that word names.
    let theirs = ListItemsQuery { module: Some("discs".into()), ..Default::default() };
    let theirs = owner.list_items(&theirs).await.unwrap().items;
    let told: Vec<_> = theirs.iter().map(|i| (i.title.as_str(), &i.kind, i.module_kind.as_deref())).collect();
    let (film, music) = (ItemKind::Movie, ItemKind::Track);
    assert_eq!(told, [("Night Songs", &music, Some("cd")), ("Paper Lantern", &film, Some("dvd-iso"))]);
    let dvds = ListItemsQuery { module_kind: Some("dvd-iso".into()), ..Default::default() };
    assert_eq!(owner.list_items(&dvds).await.unwrap().total, 1);
    for (title, disc) in [(&theirs[0], DiscKind::Cd), (&theirs[1], DiscKind::Dvd)] {
        let one = owner.get_item(&title.id).await.unwrap();
        assert_eq!((one.module.as_deref(), one.module_kind), (Some("discs"), title.module_kind.clone()));
        assert_eq!((one.source, one.disc.map(|d| d.kind)), (Some(ItemSourceKind::DiscImage), Some(disc)), "{title:?}");
    }
    // One the server scanned itself says nothing of a module.
    let own_film = ListItemsQuery { search: Some("kite".into()), ..Default::default() };
    let own_film = owner.list_items(&own_film).await.unwrap().items.remove(0);
    assert_eq!((own_film.module, own_film.module_kind), (None, None));
    // The one it failed on is told, and stays with the server.
    let said: Vec<_> = status.problems.iter().map(|p| (p.path.clone().unwrap_or_default(), &p.message)).collect();
    assert_eq!(said.len(), 1, "{status:?}");
    assert!(
        said[0].0.ends_with("Torn Map (2013).iso") && said[0].1.contains("the server scanned it itself"),
        "{said:?}"
    );

    // Off again, the image is the server's again.
    server.modules.set("discs", false, vec![], &wms_modules::Actor::default()).await.unwrap();
    scan(&owner, &id).await;
    assert_eq!(titles(&server).await, alone);
    server.modules.stop().await;
}

/// Gives a title a poster, as describing leaves one.
async fn give_poster(server: &Server, id: i64) {
    let poster = wms_pictures::render_title_poster(
        &wms_pictures::TitlePoster { title: "Harbour Run".into(), line: String::new(), hue: None, frame: false },
        None,
    )
    .unwrap();
    let location = server.images().put(&poster).unwrap().reference();
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'poster', 'made', ?2)",
                wms_db::rusqlite::params![id, location],
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
}

/// A frame has no sign-in, so a view is given an address for a picture: of what this person may see, for as long as
/// they may.
#[tokio::test(flavor = "multi_thread")]
async fn a_view_shows_the_picture_of_a_title_its_person_may_see() {
    let server = server().await;
    let owner = server.sign_in("owner").await;
    server.modules.set("play", true, vec![], &wms_modules::Actor::default()).await.unwrap();
    let folder = tempfile::tempdir().unwrap();
    write(folder.path(), &["Harbour Run.rom"]);
    let library = library(&owner, folder.path()).await;
    scan(&owner, &library).await;
    let game = owner.list_items(&ListItemsQuery::default()).await.unwrap().items[0].id.clone();
    give_poster(&server, game.parse().unwrap()).await;
    let new = NewAccount {
        name: "ada".into(),
        password: Some(support::PASSWORD.into_secret()),
        role: Role::Adult,
        picture: None,
    };
    let account = owner.create_account(&new).await.unwrap().id;
    let ada = server.sign_in("ada").await;
    let ask = |item: &str, picture| ViewSignRequest {
        kind: ViewSignKind::Image,
        path: None,
        item: Some(item.into()),
        picture,
        width: Some(200),
    };
    let sign = async |ask: ViewSignRequest| {
        ada.sign_view_address("play", "player", &ask).await.map(|a| a.url.expose().to_owned())
    };
    let framed = async |url: &str| {
        let (status, headers, _) = server.raw("GET", url, None, None).await;
        let kind = headers.get("content-type").map(|v| v.to_str().unwrap().to_owned()).unwrap_or_default();
        (status.as_u16(), kind, headers.contains_key("access-control-allow-origin"))
    };

    let url = sign(ask(&game, None)).await.unwrap();
    let (status, kind, open) = framed(&url).await;
    assert!(status == 200 && kind.starts_with("image/") && open, "{status} {kind}");
    assert_ne!(framed(&url.replace("/play/", "/other/")).await.0, 200, "only of this module");
    assert_ne!(framed(&format!("{url}x")).await.0, 200, "only as it was signed");
    assert_eq!(code(sign(ask(&game, Some(ViewPicture::Motion))).await), "WM4008");
    assert_eq!(code(sign(ask("999", None)).await), "not_found");

    // A limit set later holds for an address made before, and no new one is made.
    let games = KindAges { game: Some(AgeLimit { age: 18, unrated: false }), ..KindAges::default() };
    owner.set_limits(&account, &Limits { kinds: Some(games), ..Limits::default() }).await.unwrap();
    assert_eq!(framed(&url).await.0, 404);
    assert_eq!(code(sign(ask(&game, None)).await), "not_found");
    server.modules.stop().await;
}
