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
use support::{Server, Wire};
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
    let scan = json!({"extends": {"scan": {"libraryKinds": ["games"], "process": "main", "identify": true}}});
    let play = package::package(folder.path(), &package::manifest("play", &[], scan), &[]);
    server.modules.install(&play, &wms_modules::Actor::default()).await.unwrap();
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

    // With no module that scans games, there is nothing to turn on.
    server.modules.remove("play", false, &wms_modules::Actor::default()).await.unwrap();
    let none = owner.start_scan(&id, &ask).await.unwrap();
    assert_eq!((none.outcome, none.module.is_none()), (ScanOutcome::NothingToScan, true));
    // Nor is another such library made, by itself or by its folders. Kinds the server knows need no module.
    let folders = vec![folder.path().to_string_lossy().into_owned()];
    let games = LibraryInput { name: "More".into(), kind: LibraryKind::Games, folders: folders.clone() };
    assert_eq!(code(owner.create_library(&games).await), "no_module");
    let adding = LibraryFoldersInput { kind: LibraryKind::Games, folders, name: None, grouping: None };
    assert_eq!(code(owner.add_library_folders(&adding).await), "no_module");
    owner.create_library(&LibraryInput { kind: LibraryKind::Books, ..games }).await.unwrap();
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

/// Takes DVD images in film libraries: it reads each one's start through the host to know it. Anything else it is
/// asked about it would take too, which would show. One image it has a problem with.
async fn image(cx: Cx, f: Identify) -> Result<Identified, Problem> {
    let stem = f.path.rsplit('/').next().unwrap_or_default().trim_end_matches(".iso").to_owned();
    if stem.starts_with("Torn Map") {
        return Err(Problem::new(422, "DISC422", "That image can't be read", ""));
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
    for (id, endings) in [("discs", json!([".iso"])), ("anything", json!([]))] {
        let file = package::package(made.path(), &package::manifest(id, &asks, hook(endings)), &[]);
        server.modules.install(&file, &wms_modules::Actor::default()).await.unwrap();
    }
    server.modules.set("anything", true, vec!["media.read".into()], &wms_modules::Actor::default()).await.unwrap();

    let folder = tempfile::tempdir().unwrap();
    let film = std::fs::File::create(folder.path().join("Kite Flyers (2014).mkv")).unwrap();
    film.set_len(6 << 20).unwrap();
    disc(&folder.path().join("Paper Lantern (2011).iso"), "VIDEO_TS");
    disc(&folder.path().join("Glass Harbour (2012).iso"), "BDMV");
    disc(&folder.path().join("Torn Map (2013).iso"), "VIDEO_TS");
    let folders = vec![folder.path().to_string_lossy().into_owned()];
    let input = LibraryInput { name: "Films".into(), kind: LibraryKind::Movies, folders };
    let id = owner.create_library(&input).await.unwrap().id;

    // With the module off, the images are discs of the server's own.
    let status = scan(&owner, &id).await;
    assert!(status.problems.is_empty(), "{status:?}");
    let own = |title: &str| (title.to_owned(), None, None);
    let alone = [own("Glass Harbour"), own("Kite Flyers"), own("Paper Lantern"), own("Torn Map")];
    assert_eq!(titles(&server).await, alone);

    server.modules.set("discs", true, vec!["media.read".into()], &wms_modules::Actor::default()).await.unwrap();
    let status = scan(&owner, &id).await;
    let mut expected = alone.clone();
    expected[2] = ("Paper Lantern".into(), Some("discs".into()), Some("dvd-iso".into()));
    assert_eq!(titles(&server).await, expected);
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
