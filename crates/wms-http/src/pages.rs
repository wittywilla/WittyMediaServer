// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The web app's files, and which address shows what.

use std::io::Read;

use axum::{
    extract::{Path, Request},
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

/// `/api/kit/{file}`: a script every view may load, such as hls.js. They come with the web app.
pub(crate) async fn kit(Path(name): Path<String>, request: Request) -> Response {
    let Some(file) = wms_web::file(&format!("kit/{name}")) else { return Problem::not_found().into_response() };
    let mut answer = send(file, request.headers());
    // A view's frame has an origin of its own.
    answer.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    answer
}

fn send(file: &'static File, asked: &HeaderMap) -> Response {
    // Everything in assets has a name that changes with it. The rest is asked about each time, which is quick.
    let keep = if file.name.starts_with("assets/") { "public, max-age=31536000, immutable" } else { "no-cache" };
    let mut headers = HeaderMap::new();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(keep));
    headers.insert(header::ETAG, HeaderValue::from_static(file.tag));
    // On a 304 as well: a browser puts its headers over the ones it kept, and the API's policy would stop the page.
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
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
    if takes_gzip(asked) {
        headers.insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
        return (headers, file.bytes).into_response();
    }
    let mut plain = Vec::new();
    match GzDecoder::new(file.bytes).read_to_end(&mut plain) {
        Ok(_) => (headers, plain).into_response(),
        Err(e) => Problem::internal(&e).into_response(),
    }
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
