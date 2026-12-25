// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The web app's files, and which address shows what.

use std::{
    io::Read,
    path::{Component, Path, PathBuf},
    sync::Arc,
};

use axum::{
    extract::{Path as Named, Request},
    response::{IntoResponse, Response},
};
use flate2::read::GzDecoder;
use http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use wms_api::Problem;
use wms_web::File;

/// What a page of ours may do: use this server, and nothing else. Nobody may put it in a frame. Scripts may compile
/// WebAssembly (the menu frame lays itself out with witty-screens' wasm), but never run text as code.
const POLICY: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; img-src 'self' data: blob:; \
                      media-src 'self' blob:; worker-src 'self' blob:; \
                      style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; form-action 'self'; \
                      frame-ancestors 'none'";

/// What the page the Flash player runs in may do. It is framed by the app with no origin of its own (`sandbox`), may
/// run our own scripts and compile WebAssembly, and may fetch nothing but the player's own files: the movie is handed
/// to it by the app, and nothing it does reaches this server or any other.
const FLASH_POLICY: &str = "sandbox allow-scripts; default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; \
                            connect-src 'self' data: blob:; style-src 'unsafe-inline'; img-src data: blob:; \
                            media-src data: blob:; font-src data:; frame-src 'none'; object-src 'none'; \
                            form-action 'none'; base-uri 'none'; frame-ancestors 'self'";

/// The page of [`FLASH_POLICY`], and the folder of the files it loads.
const FLASH_PAGE: &str = "ruffle/frame.html";
const FLASH_FILES: &str = "ruffle/";

/// The rules a file of the web app is sent with, and whether a page with no origin may fetch it.
fn rules_for(name: &str, headers: &mut HeaderMap) {
    let policy = if name == FLASH_PAGE { FLASH_POLICY } else { POLICY };
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(policy));
    // The Flash player's frame fetches its WebAssembly from an origin of its own. These are a public library's files.
    if name.starts_with(FLASH_FILES) {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    }
}

/// Answers an address that isn't the API's.
pub(crate) async fn answer(request: Request) -> Response {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return Problem::not_found().into_response();
    }
    let path = request.uri().path().trim_start_matches('/');
    if let Some(file) = wms_web::file(path) {
        return send(file, request.headers());
    }
    // The app draws its own pages, so any address that isn't a file's is the app. One that looks like a file's isn't:
    // a missing script answered with a page only makes a puzzle.
    let last = path.rsplit('/').next().unwrap_or_default();
    if path == "api" || path.starts_with("api/") || last.contains('.') {
        return Problem::not_found().into_response();
    }
    match wms_web::file("index.html") {
        Some(page) => send(page, request.headers()),
        None => {
            let words = "This server was built without its web app. Use one of the WittyMediaServer apps instead.\n";
            (StatusCode::NOT_FOUND, words).into_response()
        }
    }
}

/// The secret of a share link's page, `/s/{secret}`.
pub(crate) fn share_secret(path: &str) -> Option<&str> {
    let rest = path.strip_prefix("/s/")?;
    let secret = rest.strip_suffix('/').unwrap_or(rest);
    (!secret.is_empty() && !secret.contains(['/', '.'])).then_some(secret)
}

/// What a messenger shows of a link sent in it. It reads the page's words only, and runs none of the app.
pub(crate) struct Preview {
    /// What the link is of.
    pub title: String,
    /// A line about it.
    pub description: String,
    /// The whole address of its picture, when it has one.
    pub image: Option<String>,
}

/// Text as it may stand in a page, between tags or inside a quoted value.
fn escaped(text: &str) -> String {
    text.chars().fold(String::with_capacity(text.len()), |mut out, c| {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
        out
    })
}

/// The app's page with the tags of a link put into its head. Without a preview it says only that search engines leave
/// it alone, which is the same for every such address.
fn with_preview(page: &str, preview: Option<&Preview>) -> String {
    let mut tags = String::from(r#"<meta name="robots" content="noindex">"#);
    if let Some(preview) = preview {
        let mut property = |name: &str, value: &str| {
            tags.push_str(&format!(r#"<meta property="{name}" content="{}">"#, escaped(value)));
        };
        property("og:title", &preview.title);
        property("og:description", &preview.description);
        if let Some(image) = &preview.image {
            property("og:image", image);
        }
        let card = if preview.image.is_some() { "summary_large_image" } else { "summary" };
        tags.push_str(&format!(r#"<meta name="twitter:card" content="{card}">"#));
    }
    let at = page.find("</head>").unwrap_or(0);
    format!("{}{tags}{}", &page[..at], &page[at..])
}

/// The app's own page as text, from the folder it is being worked on in or as built into the server.
pub(crate) async fn page_text(folder: Option<&Path>) -> Option<String> {
    let (bytes, gzip) = match folder {
        Some(folder) => built(folder, "index.html").await?,
        None => wms_web::file("index.html").map(|f| (f.bytes.to_vec(), f.gzip))?,
    };
    if !gzip {
        return String::from_utf8(bytes).ok();
    }
    let mut plain = String::new();
    GzDecoder::new(bytes.as_slice()).read_to_string(&mut plain).ok()?;
    Some(plain)
}

/// A share link's page. Never kept, since what a link shows ends when the link does.
pub(crate) fn share_page(page: &str, preview: Option<&Preview>) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "text/html; charset=utf-8"),
        (header::CACHE_CONTROL, "no-store"),
        (header::CONTENT_SECURITY_POLICY, POLICY),
        (header::HeaderName::from_static("x-robots-tag"), "noindex"),
    ];
    (headers, with_preview(page, preview)).into_response()
}

/// `/api/kit/{file}`: a script every view may load, such as hls.js. They come with the web app, or from the folder
/// it is being worked on in.
pub(crate) async fn kit(folder: Option<Arc<PathBuf>>, Named(name): Named<String>, request: Request) -> Response {
    let name = format!("kit/{name}");
    let mut answer = match folder {
        Some(folder) => match built(&folder, &name).await {
            Some((bytes, gzip)) => fresh(&name, bytes, gzip, request.headers()),
            None => return Problem::not_found().into_response(),
        },
        None => match wms_web::file(&name) {
            Some(file) => send(file, request.headers()),
            None => return Problem::not_found().into_response(),
        },
    };
    // A view's frame has an origin of its own.
    answer.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    answer
}

/// Answers from the web app built in a folder, for working on it: read again at each request, and never kept.
pub(crate) async fn answer_from(folder: Arc<PathBuf>, request: Request) -> Response {
    let path = request.uri().path().trim_start_matches('/');
    let read = matches!(*request.method(), Method::GET | Method::HEAD);
    if !read || path == "api" || path.starts_with("api/") {
        return Problem::not_found().into_response();
    }
    if let Some((bytes, gzip)) = built(&folder, path).await {
        return fresh(path, bytes, gzip, request.headers());
    }
    if path.rsplit('/').next().unwrap_or_default().contains('.') {
        return Problem::not_found().into_response();
    }
    match built(&folder, "index.html").await {
        Some((page, gzip)) => fresh("index.html", page, gzip, request.headers()),
        None => {
            let words = format!("There's no web app in {}. Build it first: npm run build, in web.\n", folder.display());
            (StatusCode::NOT_FOUND, words).into_response()
        }
    }
}

/// A file of the folder, or the compressed copy the build keeps in its place; the flag says which was found.
async fn built(folder: &Path, name: &str) -> Option<(Vec<u8>, bool)> {
    if let Some(bytes) = on_disk(folder, name).await {
        return Some((bytes, false));
    }
    if name.is_empty() || name.ends_with('/') {
        return None;
    }
    on_disk(folder, &format!("{name}.gz")).await.map(|bytes| (bytes, true))
}

/// A file of the folder by its plain name; nothing that leads out of it, through a link either.
async fn on_disk(folder: &Path, name: &str) -> Option<Vec<u8>> {
    let name = Path::new(name);
    if name.as_os_str().is_empty() || !name.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let folder = tokio::fs::canonicalize(folder).await.ok()?;
    let file = tokio::fs::canonicalize(folder.join(name)).await.ok()?;
    if !file.starts_with(&folder) || !tokio::fs::metadata(&file).await.ok()?.is_file() {
        return None;
    }
    tokio::fs::read(file).await.ok()
}

fn fresh(name: &str, bytes: Vec<u8>, gzip: bool, asked: &HeaderMap) -> Response {
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    rules_for(name, &mut headers);
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind(name)));
    if gzip {
        headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
        return unpacked_unless_taken(headers, &bytes, asked);
    }
    (headers, bytes).into_response()
}

/// A compressed file as it is for whoever takes it, and unpacked for whoever doesn't.
fn unpacked_unless_taken(mut headers: HeaderMap, bytes: &[u8], asked: &HeaderMap) -> Response {
    if takes_gzip(asked) {
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        return (headers, bytes.to_vec()).into_response();
    }
    let mut plain = Vec::new();
    match GzDecoder::new(bytes).read_to_end(&mut plain) {
        Ok(_) => (headers, plain).into_response(),
        Err(e) => Problem::internal(&e).into_response(),
    }
}

fn send(file: &'static File, asked: &HeaderMap) -> Response {
    // Everything in assets has a name that changes with it. The rest is asked about each time, which is quick.
    let keep = if file.name.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(keep));
    headers.insert(header::ETAG, HeaderValue::from_static(file.tag));
    // On a 304 as well: a browser puts its headers over the ones it kept, and the API's policy would stop the page.
    rules_for(file.name, &mut headers);
    if file.gzip {
        headers.insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    }
    let seen = asked.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).unwrap_or_default();
    if seen.split(',').any(|tag| tag.trim().trim_start_matches("W/") == file.tag) {
        return (StatusCode::NOT_MODIFIED, headers).into_response();
    }
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind(file.name)));
    if !file.gzip {
        return (headers, file.bytes).into_response();
    }
    unpacked_unless_taken(headers, file.bytes, asked)
}

fn takes_gzip(asked: &HeaderMap) -> bool {
    let words = asked.get(header::ACCEPT_ENCODING).and_then(|v| v.to_str().ok()).unwrap_or_default();
    words.split(',').any(|word| {
        let mut parts = word.split(';').map(str::trim);
        let name = parts.next().unwrap_or_default();
        let never = parts.any(|p| p.strip_prefix("q=").is_some_and(|q| q.parse() == Ok(0.0)));
        (name.eq_ignore_ascii_case("gzip") || name == "*") && !never
    })
}

fn kind(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "webmanifest" => "application/manifest+json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        "txt" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static PAGE: File = File { name: "index.html", gzip: false, tag: "\"1\"", bytes: b"<p>" };
    // "hello", compressed.
    static SCRIPT: File = File {
        name: "assets/a.js",
        gzip: true,
        tag: "\"2\"",
        bytes: &[31, 139, 8, 0, 0, 0, 0, 0, 0, 255, 203, 72, 205, 201, 201, 7, 0, 134, 166, 16, 54, 5, 0, 0, 0],
    };

    fn asked(name: header::HeaderName, value: &'static str) -> HeaderMap {
        HeaderMap::from_iter([(name, HeaderValue::from_static(value))])
    }

    async fn body(response: Response) -> Vec<u8> {
        axum::body::to_bytes(response.into_body(), 1000).await.expect("a body").to_vec()
    }

    #[test]
    fn only_the_flash_players_page_has_other_rules() {
        let sent = |name: &str| {
            let mut headers = HeaderMap::new();
            rules_for(name, &mut headers);
            headers
        };
        let page = sent("ruffle/frame.html");
        let rules = page[header::CONTENT_SECURITY_POLICY].to_str().expect("text");
        assert!(rules.starts_with("sandbox allow-scripts;") && !rules.contains("allow-same-origin"));
        assert!(rules.ends_with("frame-ancestors 'self'"));
        for name in ["index.html", "assets/a.js", "ruffle/frame.js", "x/ruffle/frame.html"] {
            assert_eq!(sent(name)[header::CONTENT_SECURITY_POLICY], POLICY, "{name}");
        }
        assert!(!sent("assets/a.js").contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
        assert_eq!(sent("ruffle/a.wasm")[header::ACCESS_CONTROL_ALLOW_ORIGIN], "*");
    }

    #[tokio::test]
    async fn a_folder_is_read_at_each_request_and_never_left() {
        let outer = tempfile::tempdir().expect("a folder");
        std::fs::write(outer.path().join("secret.txt"), "no").expect("writes");
        let web = outer.path().join("web");
        std::fs::create_dir_all(web.join("assets")).expect("makes");
        let get = |path: &str| {
            let request = Request::builder().uri(path).body(axum::body::Body::empty()).expect("a request");
            answer_from(Arc::new(web.clone()), request)
        };
        let nothing = get("/").await;
        assert_eq!(nothing.status(), StatusCode::NOT_FOUND);
        std::fs::write(web.join("index.html"), "<p>one").expect("writes");
        std::fs::write(web.join("assets/a.js"), "1").expect("writes");
        for page in ["/", "/settings/network"] {
            let page = get(page).await;
            assert_eq!(page.headers()[header::CACHE_CONTROL], "no-store");
            assert!(page.headers().contains_key(header::CONTENT_SECURITY_POLICY));
            assert_eq!(body(page).await, b"<p>one");
        }
        let script = get("/assets/a.js").await;
        assert_eq!(script.headers()[header::CONTENT_TYPE], "text/javascript; charset=utf-8");
        std::fs::write(web.join("index.html"), "<p>two").expect("writes");
        assert_eq!(body(get("/").await).await, b"<p>two");
        #[cfg(unix)]
        std::os::unix::fs::symlink(outer.path().join("secret.txt"), web.join("link.txt")).expect("links");
        for path in
            ["/../secret.txt", "/assets/../../secret.txt", "/link.txt", "/missing.js", "/api/v1/me", "/assets/a.js/x.y"]
        {
            assert_eq!(get(path).await.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[tokio::test]
    async fn a_folder_that_keeps_only_compressed_copies_is_served() {
        let web = tempfile::tempdir().expect("a folder");
        for name in ["assets", "kit"] {
            std::fs::create_dir(web.path().join(name)).expect("makes");
            std::fs::write(web.path().join(name).join("a.js.gz"), SCRIPT.bytes).expect("writes");
        }
        let folder = Arc::new(web.path().to_path_buf());
        for (accept, gzip) in [("gzip", true), ("identity", false)] {
            let request = || {
                let request = Request::builder().uri("/assets/a.js").header(header::ACCEPT_ENCODING, accept);
                request.body(axum::body::Body::empty()).expect("a request")
            };
            let answers = [
                answer_from(folder.clone(), request()).await,
                kit(Some(folder.clone()), Named("a.js".to_owned()), request()).await,
            ];
            for answer in answers {
                assert_eq!(answer.status(), StatusCode::OK);
                assert_eq!(answer.headers()[header::CONTENT_TYPE], "text/javascript; charset=utf-8");
                assert_eq!(answer.headers()[header::VARY], "accept-encoding");
                assert_eq!(answer.headers().contains_key(header::CONTENT_ENCODING), gzip, "{accept}");
                assert_eq!(body(answer).await == b"hello", !gzip, "{accept}");
            }
        }
        let request = Request::builder().uri("/").body(axum::body::Body::empty()).expect("a request");
        let outside = kit(Some(folder), Named("../../a.js".to_owned()), request).await;
        assert_eq!(outside.status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn files_are_cached_by_what_they_are() {
        let page = send(&PAGE, &HeaderMap::new());
        assert_eq!(page.headers()[header::CACHE_CONTROL], "no-cache");
        assert_eq!(page.headers()[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert!(
            page.headers()[header::CONTENT_SECURITY_POLICY].to_str().expect("text").contains("frame-ancestors 'none'")
        );
        let same = send(&PAGE, &asked(header::IF_NONE_MATCH, "W/\"1\""));
        assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
        for name in [header::CONTENT_SECURITY_POLICY, header::CACHE_CONTROL, header::ETAG] {
            assert_eq!(same.headers()[&name], page.headers()[&name], "{name}");
        }
        assert_eq!(send(&PAGE, &asked(header::IF_NONE_MATCH, "\"0\"")).status(), StatusCode::OK);
        let script = send(&SCRIPT, &HeaderMap::new());
        assert!(script.headers()[header::CACHE_CONTROL].to_str().expect("text").contains("immutable"));
    }

    #[tokio::test]
    async fn a_compressed_file_is_for_whoever_takes_it() {
        for (accept, gzip) in [("gzip, br", true), ("br;q=1, gzip;q=0", false), ("identity", false), ("*", true)] {
            let answer = send(&SCRIPT, &asked(header::ACCEPT_ENCODING, accept));
            assert_eq!(answer.headers().contains_key(header::CONTENT_ENCODING), gzip, "{accept}");
            let body = body(answer).await;
            assert_eq!(body == b"hello", !gzip, "{accept}");
        }
    }
}
