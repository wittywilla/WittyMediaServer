// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Books and comics opened through the server: who may, which module is asked, and what it may answer. The module is
//! this test program, installed from a signed package and started again.

#![allow(clippy::unwrap_used)]

mod support;

use std::{collections::BTreeMap, io::Write, path::Path};

use axum::response::IntoResponse;
use bytes::Bytes;
use http::{StatusCode, header};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::{IntoSecret, PASSWORD, Server};
use witty::{
    Cx, Module,
    web::{Path as Part, Query, Router, get},
};
use witty_client_api::types::*;

const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\nnot really a picture";

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    fn said(kind: &'static str, body: impl Into<Bytes>) -> axum::response::Response {
        ([(header::CONTENT_TYPE, kind)], body.into()).into_response()
    }
    fn answer(v: &Value) -> axum::response::Response {
        said("application/json", v.to_string())
    }
    fn no(status: StatusCode, code: &str, detail: &str) -> axum::response::Response {
        let body = json!({"status": status.as_u16(), "code": code, "title": "No", "detail": detail}).to_string();
        (status, [(header::CONTENT_TYPE, "application/problem+json")], body).into_response()
    }
    async fn info(cx: Cx, Part(item): Part<String>) -> axum::response::Response {
        let who = cx.person().map(|p| p.name.clone()).unwrap_or_default();
        answer(&json!({"spine": ["ch 1.xhtml", "ch2.xhtml"], "toc": [{"title": "One", "href": "ch 1.xhtml"}],
            "words": [120, 80], "author": who, "language": format!("item {item}"), "extra": "not passed on"}))
    }
    async fn page(Part((_, n)): Part<(String, String)>) -> axum::response::Response {
        match n.as_str() {
            "0" => said("image/png", PICTURE),
            "1" => said("image/png", vec![0u8; (16 << 20) + 1]),
            "2" => said("text/html", "<script>x()</script>"),
            "3" => no(StatusCode::UNPROCESSABLE_ENTITY, "COMIC422", "this comic is locked with a password"),
            "4" => no(StatusCode::INTERNAL_SERVER_ERROR, "COMIC500", "a path on the disk"),
            "5" => no(StatusCode::LOCKED, "COMIC423", "this comic is locked with a password"),
            "6" => no(StatusCode::UNAUTHORIZED, "COMIC401", "who are you?"),
            _ => no(StatusCode::NOT_FOUND, "COMIC404", "there is no such page"),
        }
    }
    async fn chapter(Query(q): Query<BTreeMap<String, String>>) -> axum::response::Response {
        match q.get("path").map(String::as_str) {
            Some("ch 1.xhtml") => said("text/html; charset=utf-8", "<p>The lamp was lit.</p>"),
            Some("run.js") => said("application/javascript", "x()"),
            _ => no(StatusCode::NOT_FOUND, "EBOOK404", "there is no such chapter"),
        }
    }
    async fn search(Query(q): Query<BTreeMap<String, String>>) -> axum::response::Response {
        let words = q.get("q").cloned().unwrap_or_default();
        let hit = json!({"chapter": 1, "snippet": format!("the {words} was lit"), "quote": words, "prefix": "the "});
        match words.as_str() {
            "pictures" => no(StatusCode::CONFLICT, "WM4016", "a search is not for a comic"),
            "many" => answer(&json!({"hits": vec![hit; 300]})),
            "huge" => said("application/json", vec![b' '; (8 << 20) + 1]),
            "odd" => answer(&json!({"found": []})),
            _ => answer(&json!({"hits": [hit]})),
        }
    }
    let routes = Router::new()
        .route("/reader/{item}/info", get(info))
        .route("/reader/{item}/pages/{n}", get(page))
        .route("/reader/{item}/chapter", get(chapter))
        .route("/reader/{item}/search", get(search));
    let _ = Module::new().routes(routes).run().await;
}

/// A signed package of a reader module for these formats. With `routes`, it takes books apart itself.
fn package(dir: &Path, id: &str, formats: &[&str], routes: bool) -> std::path::PathBuf {
    let op = |name: &str, parts: &[&str]| {
        let parts: Vec<Value> = parts
            .iter()
            .map(|p| json!({"name": p, "in": "path", "required": true, "schema": {"type": "string"}}))
            .collect();
        json!({"get": {"operationId": name, "x-witty-auth": "host", "parameters": parts, "responses": {"200": {"description": "It."}}}})
            .to_string()
    };
    let paths = if routes {
        format!(
            r#""/reader/{{item}}/info":{},"/reader/{{item}}/pages/{{n}}":{},"/reader/{{item}}/chapter":{},"/reader/{{item}}/search":{}"#,
            op("readerInfo", &["item"]),
            op("readerPage", &["item", "n"]),
            op("readerChapter", &["item"]),
            op("readerSearch", &["item"])
        )
    } else {
        String::new()
    };
    let api = format!(r#"{{"openapi":"3.1.0","info":{{"title":"T","version":"1"}},"paths":{{{paths}}}}}"#);
    let manifest = json!({"id":id,"name":id,"version":"1.0.0","publisher":"someone","license":"MIT","status":"stable",
        "summary":"Reads books.","api":"7","server":">=0.10.0-alpha","routes":"api.json",
        "processes":{"main":{"limits":{"memory":"200MB","cpu":1}}},
        "permissions":[],
        "views":{"read":{"root":"web","title":"Read"}},
        "extends":{"readers":[{"formats":formats,"view":"read"}]}});
    let program = format!("bin/{}/main{}", wms_modules::platform(), if cfg!(windows) { ".exe" } else { "" });
    let files = BTreeMap::from([
        ("api.json".to_owned(), api.into_bytes()),
        (program, b"started from the test's own program".to_vec()),
        ("web/index.html".to_owned(), b"<!doctype html><title>Read</title>".to_vec()),
        ("witty.json".to_owned(), manifest.to_string().into_bytes()),
    ]);
    let digests: String = files
        .iter()
        .map(|(n, b)| format!("{}  {n}\n", Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>()))
        .collect();
    let file = dir.join(format!("{id}.wmod"));
    let mut z = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    let o = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    for (name, bytes) in files.iter().chain([(&"META-INF/DIGESTS".to_owned(), &digests.into_bytes())]) {
        z.start_file(name.as_str(), o).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
    let (private, _) = witty_engine::pack::keygen();
    let key = dir.join(format!("{id}.key"));
    std::fs::write(&key, private).unwrap();
    witty_engine::pack::sign(&file, &key).unwrap();
    file
}

struct Seeded {
    server: Server,
    /// An EPUB anyone may read, a comic, an EPUB for adults, a PDF, a video, and a book nothing reads.
    ids: Vec<i64>,
    child: String,
    owner: String,
    _folder: tempfile::TempDir,
}

/// `texts` reads EPUBs and `pictures` comics, both taking books apart; `plain` reads PDFs from the file itself.
async fn seed() -> Seeded {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [exe.as_str(), "--exact", "child", "--nocapture"].map(String::from).to_vec();
    let server = Server::start_modules(command).await;
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path().to_path_buf();
    let books = [
        ("lamp.epub", "book", 0),
        ("kite.cbz", "comic", 0),
        ("night.epub", "book", 18),
        ("map.pdf", "book", 0),
        ("clip.mp4", "video", 0),
        ("old.djvu", "comic", 0),
        ("Name.cb7.001", "comic", 0),
    ];
    for (file, _, _) in books {
        std::fs::write(dir.join(file), file).unwrap();
    }
    let root = dir.to_string_lossy().into_owned();
    let ids = server
        .db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Shelf', 'books', 0)", [])?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [root])?;
            let mut ids = Vec::new();
            for (file, kind, age) in books {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, added_at, updated_at)
                     VALUES (1, ?1, ?2, ?2, ?2, ?3, 0, 0)",
                    wms_db::rusqlite::params![kind, file, age],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
                    wms_db::rusqlite::params![id, dir.join(file).to_string_lossy()],
                )?;
                ids.push(id);
            }
            Ok::<_, wms_db::Error>(ids)
        })
        .await
        .unwrap();
    let owner_token = server.token("owner").await.expose().to_owned();
    let owner_client = server.sign_in("owner").await;
    let kid =
        NewAccount { name: "Kit".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    let kid = owner_client.create_account(&kid).await.unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    owner_client.set_limits(&kid.id, &limits).await.unwrap();
    let child = server.token("Kit").await.expose().to_owned();
    let modules = server.modules.clone();
    for (id, formats, routes) in
        [("texts", &["epub"][..], true), ("pictures", &["cbz", "cb7"], true), ("plain", &["pdf"], false)]
    {
        modules
            .install_trusted(&package(folder.path(), id, formats, routes), &wms_modules::Actor::default())
            .await
            .unwrap();
        modules.set(id, true, Vec::new(), &wms_modules::Actor::default()).await.unwrap();
    }
    Seeded { server, ids, child, owner: owner_token, _folder: folder }
}

impl Seeded {
    async fn get(&self, token: &str, item: i64, rest: &str) -> (StatusCode, http::HeaderMap, Bytes) {
        let path = format!("/api/v2/items/{item}/reader{rest}");
        self.server.fetch_bytes("GET", &path, token).await
    }

    async fn json(&self, token: &str, item: i64, rest: &str) -> (u16, Value) {
        let (status, _, body) = self.get(token, item, rest).await;
        (status.as_u16(), serde_json::from_slice(&body).unwrap_or(Value::Null))
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_book_and_a_comic_are_opened_by_the_module_that_reads_them() {
    let s = seed().await;
    let [epub, cbz, _, pdf, _, _, split] = s.ids[..] else { panic!() };

    let (status, book) = s.json(&s.child, epub, "").await;
    assert_eq!(status, 200, "{book}");
    assert_eq!(
        (&book["format"], &book["module"], &book["title"]),
        (&json!("epub"), &json!("texts"), &json!("lamp.epub"))
    );
    assert_eq!(book["spine"], json!(["ch 1.xhtml", "ch2.xhtml"]));
    assert_eq!(book["toc"], json!([{"title": "One", "href": "ch 1.xhtml"}]));
    assert_eq!(book["words"], json!([120, 80]));
    assert_eq!(book["author"], "Kit", "the module is told who asks");
    assert_eq!(book["language"], format!("item {epub}"));
    assert!(book.get("extra").is_none());
    assert_eq!(s.json(&s.child, cbz, "").await.1["module"], "pictures", "only the module of the format");
    let (status, parted) = s.json(&s.child, split, "").await;
    assert_eq!((status, &parted["format"], &parted["module"]), (200, &json!("cb7"), &json!("pictures")), "{parted}");
    let (status, drawn) = s.json(&s.child, pdf, "").await;
    assert_eq!((status, &drawn["module"], drawn.get("pages")), (200, &json!("plain"), None), "{drawn}");

    let (status, headers, page) = s.get(&s.child, cbz, "/pages/0").await;
    assert_eq!((status, &page[..]), (StatusCode::OK, PICTURE));
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(headers[header::CONTENT_SECURITY_POLICY], "default-src 'none'; sandbox");
    assert_eq!(headers[header::CACHE_CONTROL], "private, no-cache");
    let tag = headers[header::ETAG].to_str().unwrap().to_owned();
    let auth = format!("Bearer {}", s.child);
    let path = format!("/api/v2/items/{cbz}/reader/pages/0");
    let again = s.server.send_bytes("GET", &path, &[("authorization", &auth), ("if-none-match", &tag)]).await;
    assert_eq!((again.0, again.2.len()), (StatusCode::NOT_MODIFIED, 0));

    let (status, headers, chapter) = s.get(&s.child, epub, "/chapter?path=ch%201.xhtml").await;
    assert_eq!((status, &chapter[..]), (StatusCode::OK, &b"<p>The lamp was lit.</p>"[..]));
    assert_eq!(headers[header::CONTENT_TYPE], "text/html; charset=utf-8");
    let policy = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    assert!(policy.starts_with("sandbox; default-src 'none'"), "{policy}");
    assert!(!policy.contains("allow-scripts") && !policy.contains("script-src"), "{policy}");

    let (status, found) = s.json(&s.child, epub, "/search?q=lamp").await;
    assert_eq!(status, 200, "{found}");
    assert_eq!(
        found,
        json!({"hits": [{"chapter": 1, "snippet": "the lamp was lit", "quote": "lamp", "prefix": "the "}]})
    );
    assert_eq!(s.json(&s.child, pdf, "/search?q=lamp").await, (200, json!({"hits": []})));
    // As a module of comics answers: no words, so no hits.
    assert_eq!(s.json(&s.child, epub, "/search?q=pictures").await, (200, json!({"hits": []})));

    // Where someone got to is kept for a book as for a film, for that person alone.
    let place = format!("/api/v2/items/{epub}/progress");
    let body = json!({"positionMs": 1500}).to_string();
    let (status, _, said) = s.server.raw("PUT", &place, Some(&s.child), Some(("application/json", &body))).await;
    assert_eq!(status, 204, "{said}");
    let (status, _, kept) = s.server.raw("GET", &place, Some(&s.child), None).await;
    let kept: Value = serde_json::from_str(&kept).unwrap();
    assert_eq!((status.as_u16(), kept), (200, json!({"positionMs": 1500, "watched": false})));
    let (_, _, other) = s.server.raw("GET", &place, Some(&s.owner), None).await;
    let other: Value = serde_json::from_str(&other).unwrap();
    assert_eq!(other["positionMs"], 0);
    assert_eq!(s.json(&s.child, pdf, "/pages/0").await.1["code"], "WM4016");
    s.server.modules.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_book_someone_may_not_see_asks_no_module() {
    let s = seed().await;
    let [_, _, adult, _, video, djvu, _] = s.ids[..] else { panic!() };
    for rest in ["", "/pages/0", "/chapter?path=ch%201.xhtml", "/search?q=lamp"] {
        assert_eq!(s.json(&s.child, adult, rest).await.0, 404, "{rest}");
        assert_eq!(s.server.send_bytes("GET", &format!("/api/v2/items/{adult}/reader{rest}"), &[]).await.0, 401);
    }
    assert_eq!(s.json(&s.owner, adult, "").await.0, 200);
    assert_eq!(s.json(&s.owner, video, "").await.1["code"], "not_a_book");
    assert_eq!(s.json(&s.owner, 9999, "").await.0, 404);
    let (status, said) = s.json(&s.owner, djvu, "").await;
    assert_eq!((status, &said["code"]), (404, &json!("WM4019")), "no module reads it: {said}");

    // With the module off, someone who may see the book is told so; someone who may not learns nothing.
    s.server.modules.set("texts", false, Vec::new(), &wms_modules::Actor::default()).await.unwrap();
    let (status, said) = s.json(&s.owner, adult, "").await;
    assert_eq!((status, &said["code"]), (404, &json!("WM5004")), "{said}");
    assert!(said["detail"].as_str().unwrap().contains("texts reads .epub books"), "{said}");
    let (status, said) = s.json(&s.child, adult, "").await;
    assert_eq!((status, &said["code"]), (404, &json!("not_found")), "{said}");
    s.server.modules.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_a_module_answers_is_bounded_and_checked() {
    let s = seed().await;
    let [epub, cbz, ..] = s.ids[..] else { panic!() };
    for (item, rest, status, code) in [
        (cbz, "/pages/1", 502, "WM3006"),
        (cbz, "/pages/2", 502, "WM3006"),
        (cbz, "/pages/3", 422, "COMIC422"),
        (cbz, "/pages/4", 502, "WM3000"),
        (cbz, "/pages/5", 423, "COMIC423"),
        (cbz, "/pages/6", 502, "WM3000"),
        (cbz, "/pages/99", 404, "COMIC404"),
        (cbz, "/pages/x", 404, "not_found"),
        (epub, "/chapter?path=run.js", 502, "WM3006"),
        (epub, "/chapter?path=..%2F..%2Fetc", 404, "not_found"),
        (epub, "/search?q=huge", 502, "WM3006"),
        (epub, "/search?q=odd", 502, "WM3006"),
    ] {
        let (got, said) = s.json(&s.owner, item, rest).await;
        assert_eq!((got, &said["code"]), (status, &json!(code)), "{rest}: {said}");
        assert!(!said.to_string().contains("a path on the disk"), "a failure's words aren't passed on: {said}");
    }
    let (status, found) = s.json(&s.owner, epub, "/search?q=many").await;
    assert_eq!((status, found["hits"].as_array().unwrap().len()), (200, 200));
    s.server.modules.stop().await;
}
