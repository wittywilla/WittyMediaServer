// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Bringing things over from another server: who may, what is never read, what is refused, what stays, and undoing it.

#![allow(clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;

use bytes::Bytes;
use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};
use wms_db::rusqlite::Connection;

const SECRET: &str = "s3cret-hash-or-token";
const FILES: &str = "/api/v2/bring/files";

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn confirm(client: &Client<Wire>) {
    client.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
}

/// Two films and an episode, an hour and a half each: their ids.
async fn stock(server: &Server) -> [i64; 3] {
    let write = server.db.write(|tx| {
        tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Movies', 'movies', 0)", [])?;
        let add = |kind: &str, title: &str, number: Option<i64>, parent: Option<i64>, ids: &str| {
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, ids, runtime_ms, genres,
                   added_at, updated_at) VALUES (1, ?1, ?2, ?3, ?3, ?3, ?4, ?5, 5400000, '[]', 0, 0)",
                wms_db::rusqlite::params![parent, kind, title, number, ids],
            )?;
            Ok::<_, wms_db::Error>(tx.last_insert_rowid())
        };
        let boats = add("movie", "Paper Boats", None, None, r#"{"tmdb":"77"}"#)?;
        let harbour = add("movie", "Night Harbour", None, None, "{}")?;
        let show = add("show", "Moon Garden", None, None, "{}")?;
        let season = add("season", "Season 1", Some(1), Some(show), "{}")?;
        Ok::<_, wms_db::Error>([boats, harbour, add("episode", "First Light", Some(2), Some(season), "{}")?])
    });
    write.await.unwrap()
}

/// A database as another server might leave it, with secrets in it.
fn database() -> Bytes {
    let file = tempfile::NamedTempFile::new().unwrap();
    let sql = "
      CREATE TABLE accounts (id INTEGER PRIMARY KEY, name TEXT, hashed_password TEXT, auth_token TEXT);
      INSERT INTO accounts VALUES (1, 'Ann', 'SECRET', 'SECRET'), (2, 'Bob', 'SECRET', 'SECRET');
      CREATE TABLE metadata_items (id INTEGER PRIMARY KEY, parent_id INTEGER, metadata_type INTEGER, guid TEXT, title TEXT,
        year INTEGER, \"index\" INTEGER);
      INSERT INTO metadata_items VALUES (1, NULL, 1, 'a.tmdb://77', 'Another name', 2020, NULL),
        (2, NULL, 1, 'b', 'Night Harbour', NULL, NULL), (3, NULL, 2, 'c', 'Moon Garden', NULL, NULL),
        (4, 3, 3, 'd', 'Season 1', NULL, 1), (5, 4, 4, 'e', 'First Light', NULL, 2), (6, NULL, 1, 'f', 'Not Here', 1999, NULL),
        (7, NULL, 15, 'g', 'Rainy days', NULL, NULL);
      CREATE TABLE metadata_item_settings (account_id INTEGER, guid TEXT, rating REAL, view_offset INTEGER,
        view_count INTEGER, last_viewed_at INTEGER);
      INSERT INTO metadata_item_settings VALUES (1, 'a.tmdb://77', 9, NULL, 2, 1700000000), (1, 'b', 2, 600000, 0, 1700000000),
        (1, 'f', NULL, NULL, 1, 1700000000), (2, 'e', NULL, NULL, 1, 1700000000);
      CREATE TABLE tags (id INTEGER PRIMARY KEY, tag TEXT, tag_type INTEGER); INSERT INTO tags VALUES (1, 'Boats', 2);
      CREATE TABLE taggings (metadata_item_id INTEGER, tag_id INTEGER); INSERT INTO taggings VALUES (1, 1), (2, 1);
      CREATE TABLE metadata_item_accounts (account_id INTEGER, metadata_item_id INTEGER);
      INSERT INTO metadata_item_accounts VALUES (1, 7);
      CREATE TABLE play_queue_generators (playlist_id INTEGER, metadata_item_id INTEGER);
      INSERT INTO play_queue_generators VALUES (7, 2);";
    Connection::open(file.path()).unwrap().execute_batch(&sql.replace("SECRET", SECRET)).unwrap();
    std::fs::read(file.path()).unwrap().into()
}

async fn send(server: &Server, token: &str, file: Bytes) -> (StatusCode, String) {
    let kind = [("content-type", "application/octet-stream")];
    let (status, _, body) = server.bytes("POST", FILES, Some(token), &kind, file).await;
    let said: serde_json::Value = serde_json::from_slice(&body).unwrap();
    (status, said["file"].as_str().or(said["code"].as_str()).unwrap_or_default().to_owned())
}

async fn look(server: &Server, client: &Client<Wire>, token: &str, file: Bytes) -> Result<BringPreview, Error> {
    let (status, ticket) = send(server, token, file).await;
    assert_eq!(status, StatusCode::CREATED);
    client.look_at_bring(&BringLook { files: vec![ticket] }).await
}

fn take(preview: &BringPreview, people: Vec<BringTo>) -> BringTake {
    BringTake { reading: preview.reading.clone(), people, watched: true, positions: true, ratings: true, lists: true }
}

fn to(person: i32, account: &str) -> BringTo {
    BringTo { person, account: Some(account.into()), make: None }
}

fn make(person: i32, name: &str, role: Role) -> BringTo {
    let password = Some(PASSWORD.into_secret());
    BringTo { person, account: None, make: Some(NewAccount { name: name.into(), password, role, picture: None }) }
}

/// Everything the import could touch, as text: two of these are equal only when nothing differs.
async fn everything(server: &Server) -> BTreeMap<&'static str, Vec<String>> {
    let read = server.db.read(|c| {
        let mut all = BTreeMap::new();
        for (name, sql) in [
            ("progress", "SELECT account_id || ' ' || item_id || ' ' || position_ms || ' ' || watched || ' ' || play_count || ' ' || updated_at FROM progress ORDER BY 1"),
            ("reactions", "SELECT account_id || ' ' || item_id || ' ' || value FROM item_reactions ORDER BY 1"),
            ("days", "SELECT account_id || ' ' || item_id || ' ' || day || ' ' || seconds FROM play_log ORDER BY 1"),
            ("lists", "SELECT owner_id || ' ' || name || ' ' || shared FROM collections WHERE system = '' ORDER BY 1"),
            ("listed", "SELECT l.name || ' ' || x.item_id FROM collection_items x JOIN collections l ON l.id = x.collection_id ORDER BY 1"),
            ("accounts", "SELECT name FROM accounts ORDER BY 1"),
        ] {
            let rows = c.prepare(sql)?.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
            all.insert(name, rows);
        }
        Ok::<_, wms_db::Error>(all)
    });
    read.await.unwrap()
}

async fn run(server: &Server, sql: String) {
    server.db.write(move |tx| tx.execute_batch(&sql).map_err(wms_db::Error::from)).await.unwrap();
}

#[tokio::test]
async fn only_an_administrator_gets_near_it() {
    let server = Server::start().await;
    let owner = server.owner().await;
    confirm(&owner).await;
    for (name, role) in [("mum", Role::Adult), ("kid", Role::Kids), ("guest", Role::Guest)] {
        let password = Some(PASSWORD.into_secret());
        owner.create_account(&NewAccount { name: name.into(), password, role, picture: None }).await.unwrap();
    }
    let ours = server.token("owner").await;
    let admin = server.client().with_token(ours.clone());
    let preview = look(&server, &admin, ours.expose(), database()).await.unwrap();
    let (_, waiting) = send(&server, ours.expose(), database()).await;

    for name in ["mum", "kid", "guest"] {
        let token = server.token(name).await;
        let them = server.client().with_token(token.clone());
        assert_eq!(send(&server, token.expose(), database()).await.0, StatusCode::FORBIDDEN, "{name}");
        assert_eq!(code(them.get_bring().await), "forbidden");
        assert_eq!(code(them.look_at_bring(&BringLook { files: vec![waiting.clone()] }).await), "forbidden");
        assert_eq!(code(them.take_bring(&take(&preview, vec![])).await), "forbidden");
        assert_eq!(code(them.undo_bring("1").await), "forbidden");
        assert_eq!(code(them.forget_bring().await), "forbidden");
        assert_eq!(
            code(them.check_library_folders(&FolderCheckInput { folders: vec!["/".into()] }).await),
            "forbidden"
        );
        assert_eq!(code(them.keep_off_folders(&FolderCheckInput { folders: vec!["/".into()] }).await), "forbidden");
    }
    let nobody = server.client();
    assert_eq!(code(nobody.get_bring().await), "signed_out");
    let (status, _, _) = server.bytes("POST", FILES, None, &[], database()).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Another administrator doesn't see what this one sent, and can't use its ticket.
    let password = Some(PASSWORD.into_secret());
    let second = NewAccount { name: "second".into(), password, role: Role::Admin, picture: None };
    owner.create_account(&second).await.unwrap();
    let second = server.sign_in("second").await;
    confirm(&second).await;
    assert_eq!(second.get_bring().await.unwrap().preview, None);
    assert_eq!(code(second.look_at_bring(&BringLook { files: vec![waiting.clone()] }).await), "invalid");
    assert_eq!(code(second.take_bring(&take(&preview, vec![])).await), "forgotten");
    second.forget_bring().await.unwrap();
    assert!(admin.get_bring().await.unwrap().preview.is_some());

    // Taking in and undoing ask for the password again; a session that hasn't given it changes nothing.
    assert_eq!(code(admin.take_bring(&take(&preview, vec![])).await), "confirm_needed");
    assert_eq!(code(admin.undo_bring("1").await), "confirm_needed");
}

#[tokio::test]
async fn a_database_is_previewed_taken_in_and_undone() {
    let server = Server::start().await;
    let owner = server.owner().await;
    confirm(&owner).await;
    let [boats, harbour, light] = stock(&server).await;
    let me = owner.get_me().await.unwrap().id;
    // Here already: a newer place in one film, and a dislike of the other.
    run(
        &server,
        format!(
            "INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at) VALUES ({me}, {harbour}, 900000, 5400000, 0, 0, 1800000000);
         INSERT INTO item_reactions VALUES ({me}, {boats}, -1, 5);"
        ),
    )
    .await;
    let before = everything(&server).await;

    let token = server.token("owner").await;
    let (_, ticket) = send(&server, token.expose(), database()).await;
    let preview = owner.look_at_bring(&BringLook { files: vec![ticket.clone()] }).await.unwrap();
    assert_eq!(code(owner.look_at_bring(&BringLook { files: vec![ticket] }).await), "invalid", "a file is read once");
    let names: Vec<_> = preview.people.iter().map(|p| p.name.as_deref()).collect();
    assert_eq!(names, [Some("Ann"), Some("Bob")]);
    let ann = &preview.people[0];
    assert_eq!((ann.watched, ann.started, ann.rated, ann.lists), (2, 1, 2, 1));
    assert_eq!((preview.found_count, preview.missing.as_slice()), (3, ["Not Here (1999)".to_owned()].as_slice()));
    assert_eq!(preview.shared_lists, 1);
    assert_eq!(everything(&server).await, before, "a preview changes nothing");
    assert_eq!(owner.get_bring().await.unwrap().preview, Some(preview.clone()));

    let came = owner.take_bring(&take(&preview, vec![to(0, &me), make(1, "bob", Role::Adult)])).await.unwrap();
    assert_eq!((came.watched, came.positions, came.ratings, came.lists, came.accounts), (2, 0, 1, 2, 1));
    let after = everything(&server).await;
    let bob = owner.list_accounts().await.unwrap().accounts.into_iter().find(|a| a.name == "bob").unwrap().id;
    assert_eq!(
        after["progress"],
        [
            format!("{me} {boats} 0 1 2 1700000000"),
            format!("{me} {harbour} 900000 0 0 1800000000"),
            format!("{bob} {light} 0 1 1 1700000000"),
        ],
        "the newer place here stays"
    );
    assert_eq!(
        after["reactions"],
        [format!("{me} {boats} -1"), format!("{me} {harbour} -1")],
        "a dislike given here stays"
    );
    assert_eq!(after["lists"], [format!("{me} Boats 1"), format!("{me} Rainy days 0")]);
    assert_eq!(after["days"].len(), 2);
    let bring = owner.get_bring().await.unwrap();
    assert_eq!((bring.preview, bring.runs.len()), (None, 1), "what was read is forgotten once it is in");

    // The same file again adds nothing, and leaves nothing to undo.
    let again = look(&server, &owner, token.expose(), database()).await.unwrap();
    let came = owner.take_bring(&take(&again, vec![to(0, &me), to(1, &bob)])).await.unwrap();
    assert_eq!((came.watched, came.positions, came.ratings, came.lists, came.listed), (0, 0, 0, 0, 0));
    assert_eq!(everything(&server).await, after);
    assert_eq!(owner.get_bring().await.unwrap().runs.len(), 1);

    let run = bring.runs[0].id.clone();
    let undone = owner.undo_bring(&run).await.unwrap();
    assert_eq!((undone.kept, undone.accounts_removed), (0, 1));
    assert_eq!(everything(&server).await, before, "exactly as it was");
    assert_eq!(code(owner.undo_bring(&run).await), "conflict");
    assert!(owner.get_bring().await.unwrap().runs[0].undone_at.is_some());
    assert_eq!(code(owner.undo_bring("9999").await), "not_found");
}

#[tokio::test]
async fn undoing_leaves_what_was_done_since() {
    let server = Server::start().await;
    let owner = server.owner().await;
    confirm(&owner).await;
    let [boats, harbour, light] = stock(&server).await;
    let me = owner.get_me().await.unwrap().id;
    let token = server.token("owner").await;
    let preview = look(&server, &owner, token.expose(), database()).await.unwrap();
    owner.take_bring(&take(&preview, vec![to(0, &me), make(1, "bob", Role::Adult)])).await.unwrap();
    let bob = owner.list_accounts().await.unwrap().accounts.into_iter().find(|a| a.name == "bob").unwrap().id;
    // Since then: went on in one film, watched the other again on the same day, put a title in a list, and Bob
    // watched something.
    run(&server, format!(
        "UPDATE progress SET position_ms = 1200000, updated_at = 1900000000 WHERE account_id = {me} AND item_id = {harbour};
         UPDATE play_log SET seconds = seconds + 60 WHERE account_id = {me} AND item_id = {boats};
         INSERT INTO collection_items (collection_id, item_id, added_at) SELECT id, {light}, 7 FROM collections WHERE name = 'Rainy days';
         INSERT INTO progress (account_id, item_id, position_ms, runtime_ms, watched, play_count, updated_at) VALUES ({bob}, {boats}, 5, NULL, 0, 0, 1900000000);"
    )).await;
    let run = owner.get_bring().await.unwrap().runs[0].id.clone();
    let undone = owner.undo_bring(&run).await.unwrap();
    assert_eq!((undone.kept, undone.accounts_removed), (3, 0));
    let left = everything(&server).await;
    assert_eq!(
        left["progress"],
        [format!("{me} {harbour} 1200000 0 0 1900000000"), format!("{bob} {boats} 5 0 0 1900000000")]
    );
    assert_eq!(left["days"], [format!("{me} {boats} {} 60.0", left["days"][0].split(' ').nth(2).unwrap())]);
    assert_eq!(
        (left["lists"].as_slice(), left["listed"].as_slice()),
        ([format!("{me} Rainy days 0")].as_slice(), [format!("Rainy days {light}")].as_slice())
    );
    assert_eq!(left["accounts"], ["bob", "owner"]);
}

/// Two imports that changed the same row, undone in the order they came: the row ends as it was before both.
#[tokio::test]
async fn imports_are_undone_in_any_order() {
    let server = Server::start().await;
    let owner = server.owner().await;
    confirm(&owner).await;
    stock(&server).await;
    let me = owner.get_me().await.unwrap().id;
    let token = server.token("owner").await;
    let before = everything(&server).await;
    for (at, place) in [("2023-01-01", 60), ("2024-01-01", 120)] {
        let csv = format!("Title,Watched,Watched at,Position\nNight Harbour,no,{at},{place}\n");
        let preview = look(&server, &owner, token.expose(), csv.into()).await.unwrap();
        let came = owner.take_bring(&take(&preview, vec![to(0, &me)])).await.unwrap();
        assert_eq!(came.positions, 1);
    }
    let runs = owner.get_bring().await.unwrap().runs;
    assert_eq!(owner.undo_bring(&runs[1].id).await.unwrap().kept, 1);
    assert_eq!(owner.undo_bring(&runs[0].id).await.unwrap().removed, 1);
    assert_eq!(everything(&server).await, before);
}

/// A password, a token or a key of the file is in no answer, not in the server's database, and in no file left behind.
#[tokio::test]
async fn no_secret_of_the_file_comes_out_or_stays() {
    let server = Server::start().await;
    let owner = server.owner().await;
    confirm(&owner).await;
    stock(&server).await;
    let me = owner.get_me().await.unwrap().id;
    let token = server.token("owner").await;
    let preview = look(&server, &owner, token.expose(), database()).await.unwrap();
    assert!(!format!("{preview:?}").contains(SECRET));
    owner.take_bring(&take(&preview, vec![to(0, &me), make(1, "bob", Role::Kids)])).await.unwrap();
    let (_, _, said) = server.raw("GET", "/api/v2/bring", Some(token.expose()), None).await;
    assert!(!said.contains(SECRET));
    let mut folders = vec![server.data.clone()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap().flatten() {
            if entry.file_type().unwrap().is_dir() {
                folders.push(entry.path());
            } else if let Ok(bytes) = std::fs::read(entry.path()) {
                let found = bytes.windows(SECRET.len()).any(|w| w == SECRET.as_bytes());
                assert!(!found, "{}", entry.path().display());
            }
        }
    }
    // The password given for it here signs the account in; the other server's doesn't.
    server.sign_in("bob").await.get_me().await.unwrap();
    let theirs =
        Credentials { name: "bob".into(), password: Some(SECRET.into_secret()), code: None, device: "x".into() };
    assert_eq!(code(server.client().create_session(&theirs).await), "wrong_password");
}

#[tokio::test]
async fn what_cannot_be_read_or_is_too_much_changes_nothing() {
    let server = Server::start().await;
    let owner = server.owner().await;
    confirm(&owner).await;
    stock(&server).await;
    let me = owner.get_me().await.unwrap().id;
    let token = server.token("owner").await;
    let before = everything(&server).await;
    let whole = database();
    for (what, file) in [
        ("nothing", Bytes::new()),
        ("words", Bytes::from_static(b"hello there")),
        ("half a database", whole.slice(..whole.len() / 2)),
        ("a picture", Bytes::from_static(b"\x89PNG\r\n\x1a\n and more")),
        ("a list that is too long", Bytes::from(vec![b'a'; (wms_library::MOST_LIST_BYTES + 1) as usize])),
    ] {
        assert_eq!(code(look(&server, &owner, token.expose(), file).await), "unread", "{what}");
    }
    // More than the contract takes is refused by what the request says, before a byte of it is kept.
    let long = [("content-type", "application/octet-stream"), ("content-length", "3000000000")];
    let wire = server.wire();
    let refused = wire.open(
        long.iter()
            .fold(
                http::Request::post(FILES).header("authorization", format!("Bearer {}", token.expose())),
                |r, (k, v)| r.header(*k, *v),
            )
            .body(Bytes::new())
            .unwrap(),
    );
    if let Ok(answer) = refused.await {
        assert_eq!(answer.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }
    // At most four files wait at once.
    for _ in 0..4 {
        assert_eq!(send(&server, token.expose(), Bytes::from_static(b"x")).await.0, StatusCode::CREATED);
    }
    assert_eq!(
        send(&server, token.expose(), Bytes::from_static(b"x")).await,
        (StatusCode::TOO_MANY_REQUESTS, "too_many".into())
    );
    assert_eq!(everything(&server).await, before);
    assert_eq!(owner.get_bring().await.unwrap().runs, []);
    let gone = BringTake {
        reading: "nothing".into(),
        people: vec![to(0, &me)],
        watched: true,
        positions: true,
        ratings: true,
        lists: true,
    };
    assert_eq!(code(owner.take_bring(&gone).await), "forgotten");
}

/// When one part of it can't be done none of it is, and no account that was made for it stays.
#[tokio::test]
async fn it_is_all_or_nothing() {
    let server = Server::start().await;
    let owner = server.owner().await;
    confirm(&owner).await;
    stock(&server).await;
    let me = owner.get_me().await.unwrap().id;
    let token = server.token("owner").await;
    let preview = look(&server, &owner, token.expose(), database()).await.unwrap();
    let before = everything(&server).await;
    let mut weak = make(1, "bob", Role::Adult);
    weak.make.as_mut().unwrap().password = Some("short".into_secret());
    for (what, people) in [
        ("a name that is taken", vec![make(0, "ann", Role::Adult), make(1, "owner", Role::Adult)]),
        ("a short password", vec![make(0, "ann", Role::Adult), weak]),
        ("an administrator", vec![make(0, "ann", Role::Adult), make(1, "bob", Role::Admin)]),
        ("an account that isn't there", vec![make(0, "ann", Role::Adult), to(1, "9999")]),
        ("somebody who isn't in the file", vec![make(0, "ann", Role::Adult), to(7, &me)]),
        ("somebody twice", vec![make(0, "ann", Role::Adult), to(0, &me)]),
        ("neither", vec![make(0, "ann", Role::Adult), BringTo { person: 1, account: None, make: None }]),
    ] {
        assert!(owner.take_bring(&take(&preview, people)).await.is_err(), "{what}");
        assert_eq!(everything(&server).await, before, "{what}");
    }
    // Somebody who is left behind leaves nothing here, and only what was asked for comes.
    let only = BringTake { watched: false, ratings: false, lists: false, ..take(&preview, vec![to(0, &me)]) };
    let came = owner.take_bring(&only).await.unwrap();
    assert_eq!((came.watched, came.positions, came.ratings, came.lists), (0, 1, 0, 0));
    assert_eq!(everything(&server).await["progress"].len(), 1);
}

// ---- Files beside the media, before the first scan -----------------------------------------------------------------

async fn saving(server: &Server) -> (bool, bool) {
    let stored = server.core.stored(vec!["saveMetadata".into()]).await.unwrap();
    (!stored.is_empty(), server.core.settings().await.unwrap().save_metadata)
}

#[tokio::test]
async fn nothing_is_written_where_another_program_keeps_its_files() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let media = tempfile::tempdir().unwrap();
    let (ours, theirs) = (media.path().join("Clean"), media.path().join("Theirs"));
    for folder in [&ours, &theirs] {
        std::fs::create_dir_all(folder.join("Paper Boats (2020)")).unwrap();
        std::fs::write(folder.join("Paper Boats (2020)/Paper Boats.mkv"), b"").unwrap();
    }
    std::fs::write(theirs.join("Paper Boats (2020)/movie.nfo"), "<movie><title>Paper Boats</title></movie>").unwrap();
    std::fs::write(theirs.join("Paper Boats (2020)/poster.jpg"), b"x").unwrap();
    let path = |p: &std::path::Path| p.to_string_lossy().into_owned();
    let check = async |p: &std::path::Path| {
        owner.check_library_folders(&FolderCheckInput { folders: vec![path(p)] }).await.unwrap()
    };

    let clean = check(&ours).await;
    assert_eq!((clean.others, clean.decided, clean.saving), (false, false, true));
    let found = check(&theirs).await;
    assert_eq!((found.others, found.nfo_files, found.pictures), (true, 1, 1));
    assert!(found.example.unwrap().ends_with("movie.nfo"));
    assert_eq!(saving(&server).await, (false, true), "looking changes nothing");

    let library = |name: &str, folder: &std::path::Path| LibraryInput {
        name: name.into(),
        kind: LibraryKind::Movies,
        folders: vec![path(folder)],
    };
    owner.create_library(&library("Clean", &ours)).await.unwrap();
    assert_eq!(saving(&server).await, (false, true));
    // An app that doesn't ask: nothing is written until somebody says so.
    let made = owner.create_library(&library("Theirs", &theirs)).await.unwrap();
    assert_eq!(saving(&server).await, (true, false));
    assert!(!owner.get_library_switches(&made.id).await.unwrap().read_only);

    // What somebody chose is never changed by itself, and folders can be kept off one by one.
    owner.delete_library(&made.id).await.unwrap();
    owner.change_settings(&SettingsChange { save_metadata: Some(true), ..Default::default() }).await.unwrap();
    owner.keep_off_folders(&FolderCheckInput { folders: vec![path(&theirs)] }).await.unwrap();
    let made = owner.create_library(&library("Theirs", &theirs)).await.unwrap();
    assert_eq!(saving(&server).await, (true, true));
    assert!(owner.get_library_switches(&made.id).await.unwrap().read_only);
    owner.delete_library(&made.id).await.unwrap();
    let made = owner.create_library(&library("Theirs", &theirs)).await.unwrap();
    assert!(!owner.get_library_switches(&made.id).await.unwrap().read_only, "it is remembered for one time");
}
