// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Playing collections, photo details and files, changing a theme in place, and what is placed for everyone: who may, and
//! what a limited profile never learns.

#![allow(clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;

use bytes::Bytes;
use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::{AgeLimit, LimitFeature, Limits, NewAccount, Role};
use witty_screens::themes::{Made, Scheme, ThemePackage, make};

/// Somebody, by their Authorization header; nobody without one.
struct Person<'s> {
    server: &'s Server,
    auth: Option<String>,
}

impl Person<'_> {
    async fn send(&self, method: &str, path: &str, kind: &str, body: Vec<u8>) -> (u16, http::HeaderMap, Bytes) {
        let mut headers = Vec::new();
        if let Some(auth) = &self.auth {
            headers.push(("authorization", auth.as_str()));
        }
        if !body.is_empty() {
            headers.push(("content-type", kind));
        }
        let (status, headers, body) =
            self.server.bytes(method, &format!("/api/v2{path}"), None, &headers, body.into()).await;
        (status.as_u16(), headers, body)
    }

    async fn json(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let body = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
        let (status, _, said) = self.send(method, path, "application/json", body).await;
        (status, serde_json::from_slice(&said).unwrap_or_default())
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        self.json("GET", path, Value::Null).await
    }
}

struct People<'s> {
    nobody: Person<'s>,
    owner: Person<'s>,
    robin: Person<'s>,
    /// A child with an age limit of 7.
    kid: Person<'s>,
}

async fn people(server: &Server) -> People<'_> {
    let owner = server.owner().await;
    for (name, role) in [("Robin", Role::Adult), ("Little", Role::Kids)] {
        let new = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        let made = owner.create_account(&new).await.unwrap();
        if role == Role::Kids {
            let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
            owner.set_limits(&made.id, &limits).await.unwrap();
        }
    }
    let mut auth = Vec::new();
    for name in ["owner", "Robin", "Little"] {
        auth.push(Some(format!("Bearer {}", server.token(name).await.expose())));
    }
    let mut next = || Person { server, auth: auth.remove(0) };
    let (owner, robin, kid) = (next(), next(), next());
    People { nobody: Person { server, auth: None }, owner, robin, kid }
}

async fn title(server: &Server, kind: &'static str, title: &'static str, age: i64, file: Option<String>) -> i64 {
    server
        .db
        .write(move |tx| {
            tx.execute(
                "INSERT OR IGNORE INTO libraries (id, name, kind, created_at) VALUES (1, 'P', 'photos', 0)",
                [],
            )?;
            tx.execute(
                "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, runtime_ms, added_at, updated_at)
                 VALUES (1, ?1, ?2, ?2, lower(?2), ?3, 1000, 0, 0)",
                wms_db::rusqlite::params![kind, title, age],
            )?;
            let id = tx.last_insert_rowid();
            if let Some(path) = file {
                let size = std::fs::metadata(&path).map_or(0, |m| m.len() as i64);
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, ?3, 0)",
                    wms_db::rusqlite::params![id, path, size],
                )?;
            }
            Ok::<_, wms_db::Error>(id)
        })
        .await
        .unwrap()
}

/// A picture that says it was taken 10.5 degrees north and 20 degrees west.
fn photo() -> Vec<u8> {
    let mut plain = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(40, 24).write_to(&mut plain, image::ImageFormat::Jpeg).unwrap();
    let plain = plain.into_inner();
    // One entry, which points at the place's own list at 26: four entries, and their numbers from 80 on.
    let mut notes = b"II*\0\x08\0\0\0\x01\0".to_vec();
    notes.extend_from_slice(&[0x25, 0x88, 4, 0, 1, 0, 0, 0, 26, 0, 0, 0, 0, 0, 0, 0, 4, 0]);
    notes.extend_from_slice(&[1, 0, 2, 0, 2, 0, 0, 0, b'N', 0, 0, 0]);
    notes.extend_from_slice(&[2, 0, 5, 0, 3, 0, 0, 0, 80, 0, 0, 0]);
    notes.extend_from_slice(&[3, 0, 2, 0, 2, 0, 0, 0, b'W', 0, 0, 0]);
    notes.extend_from_slice(&[4, 0, 5, 0, 3, 0, 0, 0, 104, 0, 0, 0, 0, 0, 0, 0]);
    for n in [10u32, 1, 30, 1, 0, 1, 20, 1, 0, 1, 0, 1] {
        notes.extend_from_slice(&n.to_le_bytes());
    }
    let length = u16::try_from(notes.len() + 8).unwrap().to_be_bytes();
    [&plain[..2], &[0xFF, 0xE1], &length, b"Exif\0\0", &notes, &plain[2..]].concat()
}

#[tokio::test]
async fn a_photos_place_and_file_are_for_who_may_see_it() {
    let server = Server::start().await;
    let p = people(&server).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("harbour.jpg");
    std::fs::write(&path, photo()).unwrap();
    let path = path.to_string_lossy().into_owned();
    let grown = title(&server, "photo", "Grown", 18, Some(path)).await;
    let film = title(&server, "movie", "Film", 0, None).await;

    let (details, file) = (format!("/items/{grown}/photo"), format!("/items/{grown}/file"));
    let (status, said) = p.owner.get(&details).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!(said["place"], json!({ "latitude": 10.5, "longitude": -20.0 }));
    assert_eq!((&said["width"], &said["height"]), (&json!(40), &json!(24)));
    let (status, headers, body) = p.owner.send("GET", &file, "", Vec::new()).await;
    assert_eq!((status, headers["content-type"].to_str().unwrap()), (200, "image/jpeg"));
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert_eq!(body.as_ref(), photo().as_slice(), "their own photo, as it is");

    for path in [&details, &file] {
        assert_eq!(p.nobody.get(path).await.0, 401, "{path}");
        let (status, said) = p.kid.get(path).await;
        assert_eq!(status, 404, "{path}");
        assert!(!said.to_string().contains("Grown"));
    }
    // A film is no photo, and the list of titles never says where one was taken.
    assert_eq!(p.owner.get(&format!("/items/{film}/photo")).await.0, 404);
    let (_, item) = p.owner.get(&format!("/items/{grown}")).await;
    assert!(!item.to_string().contains("latitude"));
    assert!(item.to_string().contains("\"libraryKind\":\"photos\""), "{item}");
}

/// Whether a picture still says anything of what the camera noted.
fn noted(bytes: &[u8]) -> bool {
    bytes.windows(2).any(|w| w == [0x25, 0x88])
}

#[tokio::test]
async fn a_photos_place_is_only_for_who_may_see_places() {
    let server = Server::start().await;
    let p = people(&server).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("harbour.jpg");
    std::fs::write(&path, photo()).unwrap();
    let path = path.to_string_lossy().into_owned();
    let id = title(&server, "photo", "Harbour", 0, Some(path.clone())).await;
    // The photo is its own picture, in the library's folder.
    let inside = folder.path().to_string_lossy().into_owned();
    server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [inside])?;
            tx.execute(
                "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'poster', 'beside', ?2)",
                wms_db::rusqlite::params![id, path],
            )?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let owner = server.sign_in("owner").await;
    let made = |name: &str, role| NewAccount {
        name: name.into(),
        password: Some(PASSWORD.into_secret()),
        role,
        picture: None,
    };
    // A child nobody has set anything for.
    owner.create_account(&made("Tiny", Role::Kids)).await.unwrap();
    let tiny = Person { server: &server, auth: Some(format!("Bearer {}", server.token("Tiny").await.expose())) };
    let (details, file) = (format!("/items/{id}/photo"), format!("/items/{id}/file"));
    assert!(noted(&photo()), "the file had something to lose");
    let sees = async |who: &Person<'_>, sees: bool| {
        let (status, said) = who.get(&details).await;
        assert_eq!(status, 200, "{said}");
        assert_eq!(said.get("place").is_some(), sees, "{said}");
        for path in [file.clone(), format!("/pictures/{id}-poster"), format!("/items/{id}/image")] {
            let (status, _, body) = who.send("GET", &path, "", Vec::new()).await;
            assert_eq!(status, 200, "{path}");
            assert_eq!(noted(&body), sees, "{path}");
        }
    };
    sees(&p.robin, true).await;
    sees(&tiny, false).await;

    let robin = owner.list_accounts().await.unwrap().accounts.into_iter().find(|a| a.name == "Robin").unwrap();
    let limits = Limits { off: Some(vec![LimitFeature::SeePlaces]), ..Limits::default() };
    owner.set_limits(&robin.id, &limits).await.unwrap();
    sees(&p.robin, false).await;

    // A link hands a stranger the picture without it, whoever made it.
    let (status, shared) = p
        .owner
        .json(
            "POST",
            "/shares",
            json!({ "kind": "item", "itemIds": [id.to_string()], "days": 7, "allowDownload": true }),
        )
        .await;
    assert!(status < 300, "{shared}");
    let secret = shared["secret"].as_str().unwrap();
    for part in ["picture", "original"] {
        let (status, _, body) =
            p.nobody.send("GET", &format!("/shared/{secret}/items/{id}/{part}"), "", Vec::new()).await;
        assert_eq!(status, 200, "{part}");
        assert!(!noted(&body), "{part}");
    }
}

#[tokio::test]
async fn a_playlist_is_queued_without_what_a_child_may_not_see() {
    let server = Server::start().await;
    let p = people(&server).await;
    let fine = title(&server, "movie", "Fine", 0, None).await;
    let grown = title(&server, "movie", "Grown", 18, None).await;
    let (status, made) =
        p.owner.json("POST", "/collections", json!({ "name": "Mix", "kind": "manual", "shared": true })).await;
    assert!(status < 300, "{made}");
    let id = made["id"].as_str().unwrap().to_owned();
    let list: i64 = id.parse().unwrap();
    server
        .db
        .write(move |tx| {
            for item in [grown, fine] {
                tx.execute(
                    "INSERT INTO collection_items (collection_id, item_id, added_at) VALUES (?1, ?2, 0)",
                    [list, item],
                )?;
            }
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    let play = json!({ "collectionId": id, "how": "replace" });
    assert_eq!(p.nobody.json("POST", "/queue/collection?version=0", play.clone()).await.0, 401);
    assert_eq!(p.owner.json("POST", "/queue/collection", play.clone()).await.0, 428);
    let (status, q) = p.owner.json("POST", "/queue/collection?version=0", play.clone()).await;
    assert_eq!((status, q["items"].as_array().unwrap().len()), (200, 2), "{q}");
    assert_eq!(p.owner.json("POST", "/queue/collection?version=0", play.clone()).await.0, 412);
    let (status, q) = p.kid.json("POST", "/queue/collection?version=0", play).await;
    assert_eq!((status, q["items"].as_array().unwrap().len()), (200, 1), "{q}");
    assert_eq!(q["items"][0]["title"], "Fine");
    // Nor through the ordinary way in.
    let version = q["version"].as_i64().unwrap();
    let all = json!({ "items": [grown.to_string(), fine.to_string()], "shuffle": true });
    let (_, q) = p.kid.json("PUT", &format!("/queue?version={version}"), all).await;
    assert!(!q.to_string().contains("Grown"), "{q}");
}

/// A made-up theme as a package, with one more file in it.
fn package() -> Vec<u8> {
    let seeds = witty_screens::themes::built_in("default").unwrap().file.seeds.clone();
    let m = Made { name: "Dusk".into(), scheme: Scheme::Dark, seeds, overrides: BTreeMap::new(), radius: 4.0 };
    let mut theme = make(&m).unwrap();
    theme.id = "dusk".into();
    let files = [("notes.txt".to_owned(), b"Made for a test.".to_vec())].into();
    ThemePackage::new(theme, files).unwrap().write().unwrap()
}

#[tokio::test]
async fn a_theme_is_changed_in_place_by_its_owner_or_an_administrator() {
    let server = Server::start().await;
    let p = people(&server).await;
    let add = async |who: &Person<'_>, whose: &str| {
        let (status, _, said) =
            who.send("POST", &format!("/themes?for={whose}&name=dusk.zip"), "application/zip", package()).await;
        assert_eq!(status, 201);
        serde_json::from_slice::<Value>(&said).unwrap()["id"].as_str().unwrap().to_owned()
    };
    let everyones = format!("/themes/{}/made", add(&p.owner, "everyone").await);
    let change = json!({ "theme": { "name": "Dawn", "radius": 12, "type": { "display": ["Paper Serif", "serif"] } } });
    assert_eq!(p.nobody.json("PATCH", &everyones, change.clone()).await.0, 401);
    assert_eq!(p.robin.json("PATCH", &everyones, change.clone()).await.0, 403);
    let (status, said) = p.owner.json("PATCH", &everyones, change.clone()).await;
    assert_eq!(status, 200, "{said}");
    assert_eq!((&said["id"], &said["name"]), (&json!("dusk"), &json!("Dawn")));
    assert_eq!(said["design"]["radius"].as_f64(), Some(12.0));
    let (status, _, file) = p.robin.send("GET", "/themes/dusk/file?name=notes.txt", "", Vec::new()).await;
    assert_eq!((status, file.as_ref()), (200, &b"Made for a test."[..]), "what came with it stays");

    // The size of its writing changes with it, and stays when it isn't said.
    let (status, said) = p.owner.json("PATCH", &everyones, json!({ "theme": {}, "scale": 1.25 })).await;
    assert_eq!((status, said["scale"].as_f64()), (200, Some(1.25)), "{said}");
    let (_, said) = p.owner.json("PATCH", &everyones, change.clone()).await;
    assert_eq!(said["scale"].as_f64(), Some(1.25));
    assert!(p.owner.json("PATCH", &everyones, json!({ "theme": {}, "scale": 3 })).await.0 >= 400);

    // What isn't a theme changes nothing.
    for wrong in [json!({ "id": "other" }), json!({ "seeds": { "bg": "red" } }), json!({ "radius": 900 })] {
        assert_eq!(p.owner.json("PATCH", &everyones, json!({ "theme": wrong })).await.0, 422, "{wrong}");
    }
    let (_, list) = p.owner.get("/themes").await;
    let kept = list["themes"].as_array().unwrap().iter().find(|t| t["id"] == "dusk").unwrap().clone();
    assert_eq!(kept["name"], "Dawn");
    assert_eq!(p.owner.json("PATCH", "/themes/default/made", change.clone()).await.0, 409);
    assert_eq!(p.owner.json("PATCH", "/themes/nothing/made", change.clone()).await.0, 404);

    // A profile's own is that profile's: nobody else, an administrator either, has it.
    let (_, mut policy) = p.owner.get("/admin/look-policy").await;
    policy["profileThemes"] = json!(true);
    assert!(p.owner.json("PUT", "/admin/look-policy", policy.clone()).await.0 < 300);
    let own = format!("/themes/{}/made", add(&p.robin, "me").await);
    assert_eq!(p.owner.json("PATCH", &own, change.clone()).await.0, 404);
    let (status, said) = p.robin.json("PATCH", &own, change.clone()).await;
    assert_eq!((status, &said["own"], &said["name"]), (200, &json!(true), &json!("Dawn")), "{said}");
    policy["profileThemes"] = json!(false);
    assert!(p.owner.json("PUT", "/admin/look-policy", policy).await.0 < 300);
    assert_eq!(p.robin.json("PATCH", &own, change).await.0, 403, "not while the server doesn't let profiles");
}

#[tokio::test]
async fn what_is_placed_for_everyone_is_read_by_an_administrator() {
    let server = Server::start().await;
    let p = people(&server).await;
    let look = witty_screens::DEFAULT_EXPERIENCE;
    let path = format!("/placements/everyone?look={look}");
    assert_eq!(p.nobody.get(&path).await.0, 401);
    assert_eq!(p.robin.get(&path).await.0, 403);
    assert_eq!(p.kid.get(&path).await.0, 403);
    let (status, said) = p.owner.get(&path).await;
    assert_eq!((status, &said), (200, &json!({ "look": look, "placements": {} })));
    assert_eq!(p.owner.get("/placements/everyone?look=nothing").await.0, 422);

    // What was saved comes back, and the administrator's own isn't mixed in.
    let (_, now) = p.owner.get("/placements?formFactor=web").await;
    let regions = now["regions"].as_array().unwrap();
    let moves = regions.iter().find(|r| r["positions"].as_array().is_some_and(|p| p.len() > 1)).unwrap();
    let (region, first, second) = (moves["id"].as_str().unwrap(), &moves["positions"][0], &moves["positions"][1]);
    let placed = |at: &Value| json!({ "placements": { region: { "position": at } } });
    assert_eq!(p.owner.json("PUT", "/placements?for=me&formFactor=web", placed(first)).await.0, 204);
    let (status, said) = p.owner.json("PUT", &format!("/placements?for=everyone&look={look}"), placed(second)).await;
    assert_eq!(status, 204, "{said}");
    let (_, said) = p.owner.get(&path).await;
    assert_eq!(&said["placements"][region]["position"], second, "{said}");
}

#[tokio::test]
async fn a_videos_own_file_says_nothing_of_the_place_to_who_may_not_see_it() {
    let server = Server::start().await;
    let p = people(&server).await;
    let boxed =
        |kind: &[u8], body: &[u8]| [&u32::try_from(body.len() + 8).unwrap().to_be_bytes()[..], kind, body].concat();
    let movie = |held: &[u8]| {
        let moov = boxed(b"moov", held);
        [boxed(b"ftyp", b"qt  "), boxed(b"mdat", b"picture and sound"), moov].concat()
    };
    let placed = movie(&boxed(b"udta", &boxed(b"\xa9xyz", b"+52.1000+005.1000/")));
    // A track that keeps places as it plays.
    let hdlr = boxed(b"hdlr", &[&[0; 8][..], b"meta", &[0; 13]].concat());
    let stsd = boxed(b"stsd", &[&[0; 4][..], &1u32.to_be_bytes(), &boxed(b"gpmd", &[0; 8])].concat());
    let minf = boxed(b"minf", &boxed(b"stbl", &stsd));
    let tracked = movie(&boxed(b"trak", &boxed(b"mdia", &[hdlr, minf].concat())));
    let folder = tempfile::tempdir().unwrap();
    let mut ids = Vec::new();
    for (name, bytes) in [("Walk", &placed), ("Ride", &tracked)] {
        let path = folder.path().join(format!("{name}.mov"));
        std::fs::write(&path, bytes).unwrap();
        ids.push(title(&server, "video", name, 0, Some(path.to_string_lossy().into_owned())).await);
    }
    let inside = folder.path().to_string_lossy().into_owned();
    let sql = "INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)";
    server.db.write(move |tx| Ok::<_, wms_db::Error>(tx.execute(sql, [inside])?)).await.unwrap();
    let owner = server.sign_in("owner").await;
    let robin = owner.list_accounts().await.unwrap().accounts.into_iter().find(|a| a.name == "Robin").unwrap();
    let limits = Limits { off: Some(vec![LimitFeature::SeePlaces]), ..Limits::default() };
    owner.set_limits(&robin.id, &limits).await.unwrap();

    let says = |body: &[u8]| body.windows(8).any(|w| w == b"+52.1000");
    for part in ["file", "original"] {
        let path = format!("/items/{}/{part}", ids[0]);
        let (status, _, seen) = p.owner.send("GET", &path, "", Vec::new()).await;
        assert_eq!((status, &seen[..]), (200, &placed[..]), "{part}");
        let (status, headers, sent) = p.robin.send("GET", &path, "", Vec::new()).await;
        assert_eq!((status, sent.len()), (200, placed.len()), "{part}");
        assert!(!says(&sent) && headers["etag"].to_str().unwrap().contains("noplace"), "{part}");
        // A range is the same bytes of what is sent whole.
        let at = placed.len() - 12;
        let range = format!("bytes={at}-");
        let auth = p.robin.auth.as_deref().unwrap();
        let asked = [("authorization", auth), ("range", range.as_str())];
        let (status, _, piece) =
            server.bytes("GET", &format!("/api/v2{path}"), None, &asked, Bytes::new().into()).await;
        assert_eq!((status.as_u16(), &piece[..]), (206, &sent[at..]), "{part}");

        let path = format!("/items/{}/{part}", ids[1]);
        assert_eq!(p.owner.send("GET", &path, "", Vec::new()).await.0, 200, "{part}");
        let (status, said) = p.robin.get(&path).await;
        assert_eq!((status, &said["code"]), (403, &json!("has_a_place")), "{part}: {said}");
    }
}
