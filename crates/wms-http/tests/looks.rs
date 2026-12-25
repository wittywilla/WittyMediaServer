// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Looks, themes, colours, placements, the server's logo and the setup preview, through the API.

#![allow(clippy::unwrap_used)]

mod support;

use bytes::Bytes;
use http::StatusCode;
use serde_json::{Value, json};
use support::Server;

const WEB: &str =
    r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;
const TV: &str =
    r#"{"platform":"tvos","formFactor":"tv","width":1920,"height":1080,"scalePercent":200,"locale":"en-GB"}"#;

async fn owner_token(server: &Server) -> String {
    server.owner().await;
    format!("Bearer {}", server.token("owner").await.expose())
}

/// One request with a JSON body (or none): the status, the headers and the body as text.
async fn call(
    server: &Server,
    method: &str,
    path: &str,
    auth: &[(&str, &str)],
    body: &str,
) -> (u16, http::HeaderMap, String) {
    let mut headers = auth.to_vec();
    if !body.is_empty() {
        headers.push(("content-type", "application/json"));
    }
    let (status, headers, bytes) = server.bytes(method, path, None, &headers, body.to_owned().into()).await;
    (status.as_u16(), headers, String::from_utf8(bytes.to_vec()).unwrap())
}

fn read(body: &str) -> Value {
    serde_json::from_str(body).unwrap_or_else(|e| panic!("{e}: {body}"))
}

/// A look that isn't the one a server starts with.
fn another_look() -> String {
    let looks = &witty_screens::catalogue::catalogue().experiences;
    looks.iter().find(|e| e.id != witty_screens::DEFAULT_EXPERIENCE).unwrap().id.clone()
}

#[tokio::test]
async fn a_look_is_chosen_for_a_kind_of_device_and_put_back() {
    let server = Server::start().await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    let (status, _, body) = call(&server, "GET", "/api/v2/looks", &auth, "").await;
    assert_eq!(status, 200, "{body}");
    let list = read(&body);
    assert!(list["looks"].as_array().unwrap().len() > 1);
    assert_eq!(list["chosen"], json!([]));

    let look = another_look();
    let choice = json!({"look": look, "for": "me", "formFactor": "tv"}).to_string();
    let (status, _, said) = call(&server, "PUT", "/api/v2/looks/current", &auth, &choice).await;
    assert_eq!(status, 204, "{said}");
    let (_, _, menu) = server.json("/api/v2/menu", &auth, TV).await;
    assert_eq!(read(&menu)["shell"]["experience"], look.as_str(), "{menu}");
    let (_, _, menu) = server.json("/api/v2/menu", &auth, WEB).await;
    assert_eq!(read(&menu)["shell"]["experience"], witty_screens::DEFAULT_EXPERIENCE, "only on a television");
    let (_, _, body) = call(&server, "GET", "/api/v2/looks", &auth, "").await;
    assert_eq!(read(&body)["chosen"], json!([{"for": "me", "formFactor": "tv", "look": look}]));

    let wrong = json!({"look": "no-such-look", "for": "me"}).to_string();
    assert_eq!(call(&server, "PUT", "/api/v2/looks/current", &auth, &wrong).await.0, 422);
    assert_eq!(call(&server, "DELETE", "/api/v2/looks/current?for=me&formFactor=tv", &auth, "").await.0, 204);
    let (_, _, menu) = server.json("/api/v2/menu", &auth, TV).await;
    assert_ne!(read(&menu)["shell"]["experience"], look.as_str());

    // The server's choice is everyone's, below a person's own.
    let everyone = json!({"look": look, "for": "everyone"}).to_string();
    assert_eq!(call(&server, "PUT", "/api/v2/looks/current", &auth, &everyone).await.0, 204);
    let (_, _, menu) = server.json("/api/v2/menu", &auth, WEB).await;
    assert_eq!(read(&menu)["shell"]["experience"], look.as_str());
    let (status, _, body) = call(&server, "GET", &format!("/api/v2/looks/{look}"), &auth, "").await;
    assert_eq!(status, 200);
    assert_eq!(read(&body)["id"], look.as_str());
}

#[tokio::test]
async fn the_frames_regions_are_placed_per_device() {
    let server = Server::start().await;
    let token = owner_token(&server).await;
    let auth = [("authorization", token.as_str())];
    let (status, _, body) = call(&server, "GET", "/api/v2/placements?formFactor=web", &auth, "").await;
    assert_eq!(status, 200, "{body}");
    let now = read(&body);
    assert_eq!(now["editable"], true);
    let regions = now["regions"].as_array().unwrap();
    let region = regions.iter().find(|r| r["positions"].as_array().is_some_and(|p| p.len() > 1)).unwrap();
    let (id, position) = (region["id"].as_str().unwrap(), region["positions"][1].as_str().unwrap());
    let change = json!({"placements": {id: {"position": position}}}).to_string();
    let (status, _, said) = call(&server, "PUT", "/api/v2/placements?for=me&formFactor=web", &auth, &change).await;
    assert_eq!(status, 204, "{said}");
    let (_, _, body) = call(&server, "GET", "/api/v2/placements?formFactor=web", &auth, "").await;
    let now = read(&body);
    assert_eq!(now["placements"][id]["position"], position, "{body}");
    assert_eq!(now["own"][id]["position"], position);
    let (_, _, menu) = server.json("/api/v2/menu", &auth, WEB).await;
    assert_eq!(read(&menu)["shell"]["placements"][id]["position"], position, "the menu's frame has it");

    let wrong = json!({"placements": {"no-such-region": {}}}).to_string();
    assert_eq!(call(&server, "PUT", "/api/v2/placements?for=me", &auth, &wrong).await.0, 422);
    assert_eq!(call(&server, "PUT", "/api/v2/placements?for=everyone", &auth, &change).await.0, 400, "which look?");
    assert_eq!(call(&server, "DELETE", "/api/v2/placements?for=me&formFactor=web", &auth, "").await.0, 204);
    let (_, _, body) = call(&server, "GET", "/api/v2/placements?formFactor=web", &auth, "").await;
    assert_eq!(read(&body)["own"], json!({}));
}

#[tokio::test]
async fn the_server_logo_is_set_cleaned_shown_to_anyone_and_taken_away() {
    // The picture is kept in the data folder, which the server has to be told.
    let folder = tempfile::tempdir().unwrap();
    let place = wms_http::DataPlace {
        data: folder.path().join("data"),
        from: wms_config::DataFrom::Default,
        apart: Vec::new(),
        desktop: false,
        install_dir: folder.path().join("program"),
        kind: wms_instance::datahome::InstallKind::Archive,
        environment: wms_config::Environment::empty(folder.path().join("program")),
        settings_file: folder.path().join("config.toml"),
    };
    let server = Server::start_built(|app| app.data_place(place)).await;
    let token = owner_token(&server).await;
    let auth: &[(&str, &str)] = &[("authorization", token.as_str())];
    let bearer = token.as_str();
    let send = |kind: &'static str, body: Vec<u8>| {
        let server = &server;
        async move {
            let headers = [("authorization", bearer), ("content-type", kind)];
            server.bytes("PUT", "/api/v2/server/logo", None, &headers, Bytes::from(body)).await.0
        }
    };
    let picture = |format| {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(32, 32, image::Rgba([200, 30, 30, 90])).write_to(&mut out, format).unwrap();
        out.into_inner()
    };
    assert_eq!(server.send("GET", "/api/v2/server/logo", &[]).await.0, StatusCode::NOT_FOUND);
    // A WebP is kept as a PNG here, as it can be seen through.
    for (kind, format) in [("image/png", image::ImageFormat::Png), ("image/webp", image::ImageFormat::WebP)] {
        assert_eq!(send(kind, picture(format)).await, StatusCode::NO_CONTENT, "{kind}");
        let (status, headers, body) = server.bytes("GET", "/api/v2/server/logo", None, &[], Bytes::new()).await;
        assert_eq!(status, StatusCode::OK, "anyone may see it");
        assert_eq!(headers["content-type"], "image/png");
        assert!(body.starts_with(b"\x89PNG"));
    }

    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 4 4" onload="alert(1)"><script>alert(1)</script><foreignObject><p>x</p></foreignObject><use href="https://evil.test/a.svg"/><rect width="4" height="4"/></svg>"#;
    assert_eq!(send("image/svg+xml", svg.to_vec()).await, StatusCode::NO_CONTENT);
    let (_, headers, body) = server.send("GET", "/api/v2/server/logo", &[]).await;
    assert_eq!(headers["content-type"], "image/svg+xml");
    assert_eq!(headers["content-security-policy"], wms_pictures::SVG_CSP);
    assert_eq!(headers["x-content-type-options"], "nosniff");
    assert!(body.contains("<rect"), "{body}");
    for word in ["script", "onload", "foreignObject", "evil"] {
        assert!(!body.contains(word), "{word}: {body}");
    }

    assert_eq!(send("image/svg+xml", b"<html/>".to_vec()).await, StatusCode::BAD_REQUEST);
    assert_eq!(send("text/plain", b"hello".to_vec()).await, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    assert_eq!(call(&server, "DELETE", "/api/v2/server/logo", auth, "").await.0, 204);
    assert_eq!(server.send("GET", "/api/v2/server/logo", &[]).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_setup_screen_previews_a_look_before_anyone_signs_in() {
    let server = Server::start().await;
    let look = another_look();
    let (status, _, body) =
        server.send("GET", &format!("/api/v2/setup/look-preview?look={look}&formFactor=tv"), &[]).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let preview = read(&body);
    assert_eq!(preview["look"], look.as_str());
    assert_eq!(preview["menu"]["shell"]["experience"], look.as_str());
    assert_eq!(preview["document"]["page"]["id"], "home");
    assert!(preview["theme"]["tokens"]["accent"].is_string(), "{body}");
    assert_eq!(server.send("GET", "/api/v2/setup/look-preview?look=no-such-look", &[]).await.0, StatusCode::NOT_FOUND);
}
