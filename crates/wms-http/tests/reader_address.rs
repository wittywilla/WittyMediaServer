// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The addresses a reader view is given: one page, one chapter or the file of one book, for one person. The module is
//! this test program, installed from a signed package and started again.

#![allow(clippy::unwrap_used)]

mod support;

use std::{collections::BTreeMap, io::Write, path::Path, time::Duration};

use axum::response::IntoResponse;
use bytes::Bytes;
use http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty::{
    Cx, Module,
    web::{Path as Part, Query, Router, get},
};
use witty_client_api::{Client, Error, types::*};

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
    owner: Client<Wire>,
    kid: Client<Wire>,
    /// An EPUB and a comic anyone may read, an EPUB for adults, and a PDF.
    ids: [i64; 4],
    _folder: tempfile::TempDir,
}

/// `texts` reads EPUBs and `pictures` comics, both taking books apart; `plain` reads PDFs from the file itself.
async fn seed() -> Seeded {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [exe.as_str(), "--exact", "child", "--nocapture"].map(String::from).to_vec();
    let server = Server::start_modules(command).await;
    let owner = server.sign_in("owner").await;
    let folder = tempfile::tempdir().unwrap();
    let dir = folder.path().to_path_buf();
    let books =
        [("lamp.epub", "book", 0), ("kite.cbz", "comic", 0), ("night.epub", "book", 18), ("map.pdf", "book", 0)];
    for (file, _, _) in books {
        std::fs::write(dir.join(file), format!("the bytes of {file}")).unwrap();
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
    let kid =
        NewAccount { name: "Kit".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    let kid = owner.create_account(&kid).await.unwrap();
    let limits = Limits { ages: Some(AgeLimit { age: 7, unrated: false }), ..Limits::default() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let kid = server.sign_in("Kit").await;
    let by = wms_modules::Actor::default();
    for (id, formats, routes) in [("texts", "epub", true), ("pictures", "cbz", true), ("plain", "pdf", false)] {
        server.modules.install_trusted(&package(folder.path(), id, &[formats], routes), &by).await.unwrap();
        owner.set_module(id, &ModuleChange { enabled: true, version: "1.0.0".into(), grants: vec![] }).await.unwrap();
    }
    Seeded { server, owner, kid, ids: ids.try_into().unwrap(), _folder: folder }
}

async fn sign(
    c: &Client<Wire>,
    module: &str,
    kind: ViewSignKind,
    item: i64,
    path: Option<&str>,
) -> Result<String, Error> {
    let item = Some(item.to_string());
    let asked = ViewSignRequest { kind, path: path.map(Into::into), item, picture: None, width: None };
    Ok(c.sign_view_address(module, "read", &asked).await?.url.expose().to_owned())
}

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result.unwrap_err() {
        Error::Problem(problem) => problem.code,
        other => panic!("not a problem: {other:?}"),
    }
}

/// What a view's frame, which has no session, gets at an address.
async fn ask(server: &Server, method: Method, url: &str, range: Option<&str>) -> (StatusCode, http::HeaderMap, Bytes) {
    let host = server.address.to_string();
    let mut request =
        Request::builder().method(method).uri(url).header(header::ORIGIN, "null").header(header::HOST, host);
    if let Some(range) = range {
        request = request.header(header::RANGE, range);
    }
    let answer = server.wire().open(request.body(Bytes::new()).unwrap()).await.unwrap();
    let (parts, body) = answer.into_parts();
    (parts.status, parts.headers, body.collect().await.unwrap().to_bytes())
}

async fn fetch(server: &Server, url: &str) -> (StatusCode, http::HeaderMap, Bytes) {
    ask(server, Method::GET, url, None).await
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_opens_one_part_of_one_book_without_a_session() {
    let s = seed().await;
    let [epub, cbz, _, pdf] = s.ids;

    let page = sign(&s.kid, "pictures", ViewSignKind::Page, cbz, Some("0")).await.unwrap();
    assert!(page.contains("/modules/pictures/views/~book/"), "{page}");
    let (status, headers, body) = fetch(&s.server, &page).await;
    assert_eq!((status, &body[..]), (StatusCode::OK, PICTURE));
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");

    let chapter = sign(&s.kid, "texts", ViewSignKind::Chapter, epub, Some("ch 1.xhtml")).await.unwrap();
    let (status, headers, body) = fetch(&s.server, &chapter).await;
    assert_eq!((status, &body[..]), (StatusCode::OK, &b"<p>The lamp was lit.</p>"[..]));
    assert!(headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap().starts_with("sandbox; default-src 'none'"));

    let file = sign(&s.kid, "plain", ViewSignKind::File, pdf, None).await.unwrap();
    let (status, headers, body) = fetch(&s.server, &file).await;
    assert_eq!((status, &body[..]), (StatusCode::OK, &b"the bytes of map.pdf"[..]));
    assert_eq!(headers[header::CONTENT_TYPE], "application/pdf");
    assert_eq!(headers[header::ACCEPT_RANGES], "bytes");
    let (status, headers, body) = ask(&s.server, Method::GET, &file, Some("bytes=4-8")).await;
    assert_eq!((status, &body[..]), (StatusCode::PARTIAL_CONTENT, &b"bytes"[..]));
    assert_eq!(headers[header::CONTENT_RANGE], "bytes 4-8/20");
    assert!(headers[header::ACCESS_CONTROL_EXPOSE_HEADERS].to_str().unwrap().contains("content-range"));
    let (status, headers, _) = ask(&s.server, Method::OPTIONS, &file, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(headers[header::ACCESS_CONTROL_ALLOW_HEADERS].to_str().unwrap().contains("range"));
    assert_eq!(ask(&s.server, Method::POST, &file, None).await.0, StatusCode::NOT_FOUND);

    // Only a reader view may fetch from the folder of books.
    let asked = ViewSignRequest { kind: ViewSignKind::Files, path: None, item: None, picture: None, width: None };
    let files = s.kid.sign_view_address("texts", "read", &asked).await.unwrap().url.expose().to_owned();
    let (_, headers, _) = fetch(&s.server, &files).await;
    let rules = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
    let connect = rules.split(';').find(|r| r.trim().starts_with("connect-src")).unwrap();
    assert!(connect.split_whitespace().any(|a| a.ends_with("/api/v2/modules/texts/views/~book/")), "{connect}");
    s.server.modules.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_is_for_one_person_and_what_they_may_still_see() {
    let s = seed().await;
    let [epub, _, adult, _] = s.ids;

    let refused = sign(&s.kid, "texts", ViewSignKind::Chapter, adult, Some("ch 1.xhtml")).await;
    assert_eq!(code(refused), "not_found");
    sign(&s.owner, "texts", ViewSignKind::Chapter, adult, Some("ch 1.xhtml")).await.unwrap();

    // What the person may see is looked at again when the address is used.
    let address = sign(&s.kid, "texts", ViewSignKind::Chapter, epub, Some("ch 1.xhtml")).await.unwrap();
    assert_eq!(fetch(&s.server, &address).await.0, StatusCode::OK);
    s.server
        .db
        .write(move |tx| {
            tx.execute("UPDATE items SET min_age = 18 WHERE id = ?1", [epub])?;
            Ok::<_, wms_db::Error>(())
        })
        .await
        .unwrap();
    assert_eq!(fetch(&s.server, &address).await.0, StatusCode::NOT_FOUND);

    // And it ends with the sign-in it was made in.
    let kept = sign(&s.owner, "texts", ViewSignKind::File, epub, None).await.unwrap();
    let mine = s.owner.list_sessions().await.unwrap().sessions.into_iter().find(|x| x.current).unwrap();
    s.owner.delete_session(&mine.id).await.unwrap();
    assert_eq!(fetch(&s.server, &kept).await.0, StatusCode::UNAUTHORIZED);
    s.server.modules.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_reaches_no_other_book_and_nothing_outside_its_own() {
    let s = seed().await;
    let [epub, cbz, ..] = s.ids;

    // A book another module reads isn't this view's to ask for.
    assert_eq!(code(sign(&s.owner, "texts", ViewSignKind::Page, cbz, Some("0")).await), "WM4019");
    let page = sign(&s.owner, "pictures", ViewSignKind::Page, cbz, Some("0")).await.unwrap();
    let moved = page.replace("/modules/pictures/", "/modules/texts/");
    assert_eq!(fetch(&s.server, &moved).await.0, StatusCode::FORBIDDEN);
    assert_eq!(fetch(&s.server, &format!("{page}x")).await.0, StatusCode::FORBIDDEN);

    for out in ["../secret", "a/../../secret", "/etc/passwd", "a\\b", "c:/x"] {
        let asked = sign(&s.owner, "texts", ViewSignKind::Chapter, epub, Some(out)).await;
        assert_eq!(code(asked), "invalid", "{out}");
    }
    s.server.modules.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_address_stops_working() {
    let s = seed().await;
    let [_, cbz, ..] = s.ids;
    s.server.modules.book_addresses_last(Duration::from_secs(1));
    let page = sign(&s.owner, "pictures", ViewSignKind::Page, cbz, Some("0")).await.unwrap();
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(fetch(&s.server, &page).await.0, StatusCode::FORBIDDEN);
    s.server.modules.stop().await;
}
