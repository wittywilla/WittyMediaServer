// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Themes through the API: the built-in ones, packages people add, the theme maker, and colours laid over a theme.

#![allow(clippy::unwrap_used)]

mod support;

use std::collections::BTreeMap;

use bytes::Bytes;
use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::{NewAccount, Role};
use witty_screens::themes::{Made, Scheme, ThemePackage, make};

/// A signed-in person, by their Authorization header.
struct Person<'s> {
    server: &'s Server,
    auth: String,
}

impl Person<'_> {
    async fn ask(&self, method: &str, path: &str, kind: &str, body: Vec<u8>) -> (u16, http::HeaderMap, Bytes) {
        let mut headers = vec![("authorization", self.auth.as_str())];
        if !body.is_empty() {
            headers.push(("content-type", kind));
        }
        let (status, headers, body) =
            self.server.bytes(method, &format!("/api/v2{path}"), None, &headers, body.into()).await;
        (status.as_u16(), headers, body)
    }

    async fn json(&self, method: &str, path: &str, body: Value) -> (u16, Value) {
        let body = if body.is_null() { Vec::new() } else { body.to_string().into_bytes() };
        let (status, _, said) = self.ask(method, path, "application/json", body).await;
        (status, serde_json::from_slice(&said).unwrap_or_default())
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        self.json("GET", path, Value::Null).await
    }

    async fn add(&self, whose: &str, zip: Vec<u8>) -> (u16, Value) {
        let (status, _, said) =
            self.ask("POST", &format!("/themes?for={whose}&name=dusk.zip"), "application/zip", zip).await;
        (status, serde_json::from_slice(&said).unwrap_or_default())
    }

    /// The IDs of the themes they can choose.
    async fn themes(&self) -> Vec<String> {
        let (status, list) = self.get("/themes").await;
        assert_eq!(status, 200, "{list}");
        list["themes"].as_array().unwrap().iter().map(|t| t["id"].as_str().unwrap().to_owned()).collect()
    }

    async fn wear(&self, whose: &str, theme: &str) -> u16 {
        let look = witty_screens::DEFAULT_EXPERIENCE;
        self.json("PUT", "/looks/current", json!({"look": look, "theme": theme, "for": whose})).await.0
    }
}

/// The owner, and an adult called Robin.
async fn people(server: &Server) -> (Person<'_>, Person<'_>) {
    let robin =
        NewAccount { name: "Robin".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    server.owner().await.create_account(&robin).await.unwrap();
    let owner = format!("Bearer {}", server.token("owner").await.expose());
    let robin = format!("Bearer {}", server.token("Robin").await.expose());
    (Person { server, auth: owner }, Person { server, auth: robin })
}

fn made() -> Value {
    let house = &witty_screens::themes::built_in("default").unwrap().file;
    let seeds = serde_json::to_value(&house.seeds).unwrap();
    json!({"name": "Dusk", "scheme": "dark", "seeds": seeds, "radius": 14})
}

/// A made-up theme as a package, with one more file in it.
fn package(id: &str) -> Vec<u8> {
    let seeds = witty_screens::themes::built_in("default").unwrap().file.seeds.clone();
    let m = Made { name: "Dusk".into(), scheme: Scheme::Dark, seeds, overrides: BTreeMap::new(), radius: 4.0 };
    let mut theme = make(&m).unwrap();
    theme.id = id.into();
    let files = [("notes.txt".to_owned(), b"Made for a test.".to_vec())].into();
    ThemePackage::new(theme, files).unwrap().write().unwrap()
}

#[tokio::test]
async fn every_built_in_theme_is_there_whole() {
    let server = Server::start().await;
    let (owner, _) = people(&server).await;
    let (_, list) = owner.get("/themes").await;
    let themes = list["themes"].as_array().unwrap();
    assert_eq!(themes.len(), 15);
    assert_eq!(themes[0]["id"], "default", "the house theme is first");
    for t in themes {
        assert_eq!((&t["builtin"], &t["own"], &t["size"]), (&json!(true), &json!(false), &json!(0)), "{t}");
        for part in ["colors", "radius", "shape", "type", "tv", "finish", "scene", "preview"] {
            assert!(!t["design"][part].is_null(), "{} has its {part}", t["id"]);
        }
        let id = t["id"].as_str().unwrap();
        let (status, tokens) = owner.get(&format!("/themes/{id}")).await;
        assert_eq!((status, &tokens["colors"]), (200, &t["design"]["colors"]));
    }
    // Every look wears a theme there is.
    let ids = owner.themes().await;
    let (_, looks) = owner.get("/looks").await;
    for look in looks["looks"].as_array().unwrap() {
        if let Some(theme) = look["theme"].as_str() {
            assert!(ids.iter().any(|t| t == theme) || theme == "auto", "{} wears {theme}", look["id"]);
        }
    }
    assert_eq!(owner.json("DELETE", "/themes/default", Value::Null).await.0, 409);
}

#[tokio::test]
async fn a_package_is_added_worn_downloaded_and_deleted() {
    let server = Server::start().await;
    let (owner, robin) = people(&server).await;
    let (status, added) = owner.add("everyone", package("dusk")).await;
    assert_eq!(status, 201, "{added}");
    assert_eq!((&added["id"], &added["own"], &added["builtin"]), (&json!("dusk"), &json!(false), &json!(false)));
    assert!(added["size"].as_i64().unwrap() > 0 && added["changedAt"].as_i64().unwrap() > 0);
    assert!(robin.themes().await.contains(&"dusk".to_owned()), "it's everyone's");

    assert_eq!(robin.wear("me", "dusk").await, 204);
    let (_, theme) = robin.get("/theme").await;
    assert_eq!(
        (&theme["id"], &theme["shape"]["radius"]["md"]),
        (&json!("dusk"), &added["design"]["shape"]["radius"]["md"])
    );

    // What is downloaded can be added again, and a built-in one is a starting point.
    let (status, headers, zip) = robin.ask("GET", "/themes/dusk/package", "", Vec::new()).await;
    assert_eq!((status, headers["content-type"].to_str().unwrap()), (200, "application/zip"));
    assert_eq!(owner.add("everyone", zip.to_vec()).await.0, 201);
    let (status, _, zip) = robin.ask("GET", "/themes/midnight/package", "", Vec::new()).await;
    assert!(status == 200 && zip.starts_with(b"PK"));
    let (status, said) = owner.add("everyone", zip.to_vec()).await;
    assert_eq!(status, 422, "a built-in theme's ID is taken: {said}");

    let (status, headers, body) = robin.ask("GET", "/themes/dusk/file?name=notes.txt", "", Vec::new()).await;
    assert_eq!((status, &body[..]), (200, &b"Made for a test."[..]));
    assert!(headers["content-security-policy"].to_str().unwrap().contains("sandbox"));
    for outside in ["../../secret.txt", "%2e%2e/theme", "missing.txt", "theme.exe"] {
        let path = format!("/themes/dusk/file?name={outside}");
        assert_eq!(robin.ask("GET", &path, "", Vec::new()).await.0, 404, "{outside}");
    }

    assert_eq!(owner.add("everyone", b"not a zip".to_vec()).await.0, 422);
    assert_eq!(robin.add("everyone", package("robins")).await.0, 403);
    assert_eq!(robin.json("DELETE", "/themes/dusk", Value::Null).await.0, 403);
    assert_eq!(owner.json("DELETE", "/themes/dusk", Value::Null).await.0, 204);
    assert_eq!(robin.get("/themes/dusk").await.0, 404);
    let (status, theme) = robin.get("/theme").await;
    assert_eq!(status, 200);
    assert_ne!(theme["id"], "dusk", "a theme that's gone gives way to the look's own");
}

#[tokio::test]
async fn a_theme_is_made_from_a_few_colours() {
    let server = Server::start().await;
    let (owner, robin) = people(&server).await;
    let (status, added) = owner.json("POST", "/themes/made", json!({"for": "everyone", "theme": made()})).await;
    assert_eq!(status, 201, "{added}");
    assert_eq!(
        (&added["id"], &added["name"], &added["design"]["radius"]),
        (&json!("custom-dusk"), &json!("Dusk"), &json!(14.0))
    );
    let house = &witty_screens::themes::built_in("default").unwrap().colours;
    assert_eq!(added["design"]["colors"].as_object().unwrap().len(), house.len(), "every colour is worked out");
    let mut wrong = made();
    wrong["seeds"]["accent"] = json!("url(evil)");
    assert_eq!(owner.json("POST", "/themes/made", json!({"for": "everyone", "theme": wrong})).await.0, 422);
    assert_eq!(robin.json("POST", "/themes/made", json!({"for": "everyone", "theme": made()})).await.0, 403);
}

#[tokio::test]
async fn a_profile_brings_its_own_themes_where_it_may() {
    let server = Server::start().await;
    let (owner, robin) = people(&server).await;
    assert_eq!(robin.add("me", package("dusk")).await.0, 403, "not unless the administrator lets profiles");
    let (_, mut policy) = owner.get("/admin/look-policy").await;
    policy["profileThemes"] = json!(true);
    let (status, said) = owner.json("PUT", "/admin/look-policy", policy).await;
    assert!(status < 300, "{said}");

    let (status, added) = robin.add("me", package("dusk")).await;
    assert_eq!(status, 201, "{added}");
    assert_eq!(added["own"], true);
    let id = added["id"].as_str().unwrap();
    assert!(robin.themes().await.contains(&id.to_owned()));
    // Nobody else is told of it, not even an administrator.
    assert!(!owner.themes().await.contains(&id.to_owned()));
    for path in [format!("/themes/{id}"), format!("/themes/{id}/package"), format!("/themes/{id}/file?name=notes.txt")]
    {
        assert_eq!(owner.get(&path).await.0, 404, "{path}");
    }
    assert_eq!(owner.wear("me", id).await, 422);
    assert_eq!(owner.wear("everyone", id).await, 422);
    assert_eq!(robin.wear("me", id).await, 204);
    assert_eq!(robin.get("/theme").await.1["id"], id);

    // The same theme again takes its place; more than five don't fit.
    assert_eq!(robin.add("me", package("dusk")).await.1["id"], id);
    for n in 1..5 {
        assert_eq!(robin.add("me", package(&format!("dusk{n}"))).await.0, 201);
    }
    assert_eq!(robin.add("me", package("dusk5")).await.0, 409);
    assert_eq!(robin.json("DELETE", &format!("/themes/{id}"), Value::Null).await.0, 204);
    assert_eq!(robin.add("me", package("dusk5")).await.0, 201);
}

#[tokio::test]
async fn the_theme_in_force_is_whole_and_its_layers_are_in_order() {
    let server = Server::start().await;
    let (owner, robin) = people(&server).await;
    let (status, headers, body) = robin.ask("GET", "/theme", "", Vec::new()).await;
    assert_eq!(status, 200);
    let theme: Value = serde_json::from_slice(&body).unwrap();
    for part in
        ["shape", "type", "tv", "elevation", "density", "finish", "scene", "variants", "warnings", "nameWarnings"]
    {
        assert!(!theme[part].is_null(), "it has its {part}");
    }
    let etag = headers["etag"].to_str().unwrap();
    let again = [("authorization", robin.auth.as_str()), ("if-none-match", etag)];
    assert_eq!(server.bytes("GET", "/api/v2/theme", None, &again, Bytes::new()).await.0.as_u16(), 304);

    let set = |accent: &str| json!({"colours": {"accent": accent}});
    assert_eq!(owner.json("PUT", "/theme/colours?for=everyone", set("#00AA00")).await.0, 200);
    let (_, theme) = robin.get("/theme").await;
    assert_eq!(theme["tokens"]["accent"], "#00AA00", "everyone's");
    assert!(theme["tokens"]["accentSoft"].as_str().unwrap().starts_with("#00AA00"), "tints follow it: {theme}");
    assert_eq!(owner.json("PUT", "/theme/colours?for=everyone&module=made.up", set("#123456")).await.0, 200);
    let (_, theme) = robin.get("/theme").await;
    assert_eq!(
        (&theme["tokens"]["accent"], &theme["modules"]["made.up"]["accent"]),
        (&json!("#00AA00"), &json!("#123456"))
    );
    assert_eq!(robin.json("PUT", "/theme/colours?for=me", set("#FF8800")).await.0, 200);
    let (_, theme) = robin.get("/theme").await;
    assert_eq!(
        (&theme["tokens"]["accent"], &theme["modules"]["made.up"]["accent"]),
        (&json!("#FF8800"), &json!("#FF8800"))
    );

    // Colours for everyone were chosen for the server's theme, not for one someone picked.
    assert_eq!(robin.json("DELETE", "/theme/colours?for=me", Value::Null).await.0, 204);
    assert_eq!(robin.wear("me", "paper").await, 204);
    assert_ne!(robin.get("/theme").await.1["tokens"]["accent"], "#00AA00");
    // The automatic theme is both its looks.
    assert_eq!(robin.wear("me", "auto").await, 204);
    let (_, theme) = robin.get("/theme").await;
    assert!(theme["variants"]["dark"].is_object() && theme["variants"]["light"].is_object());

    let wrong = json!({"colours": {"nope": "#000000", "accent": "blue"}});
    let (status, said) = robin.json("PUT", "/theme/colours?for=me", wrong).await;
    let said = said.to_string();
    assert!(status == 422 && said.contains("/colours/nope") && said.contains("/colours/accent"), "{said}");
    assert_eq!(robin.json("PUT", "/theme/colours?for=everyone", set("#000000")).await.0, 403);
}

#[tokio::test]
async fn colours_that_are_hard_to_read_are_kept_and_told() {
    let server = Server::start().await;
    let (owner, robin) = people(&server).await;
    let dim = json!({"colours": {"fg": "#202028"}});
    let (status, said) = robin.json("PUT", "/theme/colours?for=me", dim.clone()).await;
    assert_eq!(status, 200, "{said}");
    let warnings = said["warnings"].as_array().unwrap();
    assert!(!warnings.is_empty() && warnings.iter().all(|w| w["scope"] == "personal"), "{said}");
    assert_eq!(robin.get("/theme").await.1["tokens"]["fg"], "#202028", "kept all the same");
    let (_, said) = owner.json("PUT", "/theme/colours?for=everyone", dim).await;
    assert!(said["warnings"].as_array().unwrap().iter().any(|w| w["scope"] == "global"), "{said}");
    assert_eq!(owner.json("DELETE", "/theme/colours?for=everyone", Value::Null).await.0, 204);

    // The server's name: a fixed colour that melts into the page.
    let spans = json!([{"from": 0, "to": 5, "color": {"kind": "static", "hex": "#15151c"}}]);
    let (status, said) =
        owner.json("PATCH", "/settings", json!({"serverName": "House cinema", "nameSpans": spans})).await;
    assert_eq!(status, 200, "{said}");
    let (_, theme) = owner.get("/theme").await;
    let told = theme["nameWarnings"].as_array().unwrap();
    assert!(told.iter().any(|w| w["text"] == "House" && w["ratio"].as_f64().unwrap() < 4.5), "{told:?}");
}

#[tokio::test]
async fn the_servers_theme_is_everyones_until_they_choose() {
    let server = Server::start().await;
    let (owner, robin) = people(&server).await;
    assert_eq!(owner.wear("everyone", "paper").await, 204);
    let (_, theme) = robin.get("/theme").await;
    assert_eq!((&theme["id"], &theme["scheme"]), (&json!("paper"), &json!("light")));
    assert!(theme["tokens"]["brandAccent"].is_string(), "the server's name has its accent: {theme}");
    assert_eq!(robin.wear("me", "midnight").await, 204);
    assert_eq!(robin.get("/theme").await.1["id"], "midnight");
    assert_eq!(owner.get("/theme").await.1["id"], "paper");
    assert_eq!(robin.wear("everyone", "midnight").await, 403);
    assert_eq!(robin.wear("me", "no-such-theme").await, 422);
}

/// LAY-036: a theme someone added is unpacked once, and what is in force is worked out once for a request.
#[tokio::test]
async fn working_out_a_theme_costs_next_to_nothing() {
    let server = Server::start().await;
    let (owner, robin) = people(&server).await;
    assert_eq!(owner.add("everyone", package("dusk")).await.0, 201);
    assert_eq!(robin.wear("me", "dusk").await, 204);
    robin.get("/theme").await;
    let mut took = Vec::new();
    for _ in 0..20 {
        let began = std::time::Instant::now();
        assert_eq!(robin.get("/theme").await.0, 200);
        took.push(began.elapsed());
    }
    took.sort();
    // A test build on a busy machine: far above what it takes, far below what unpacking for every request would.
    assert!(took[10].as_millis() < 150, "half of them took {:?} or more", took[10]);
}

#[tokio::test]
async fn the_theme_setting_is_for_whoever_chose_no_theme() {
    let server = Server::start().await;
    let (owner, robin) = people(&server).await;
    let set = async |theme: &str| {
        let body = json!({"values": {"theme": theme}});
        let (status, said) = owner.json("PATCH", "/settings", body).await;
        assert_eq!(status, 200, "{said}");
    };
    set("paper").await;
    assert_eq!(robin.get("/theme").await.1["id"], "paper");
    assert_eq!(robin.wear("me", "midnight").await, 204);
    assert_eq!(robin.get("/theme").await.1["id"], "midnight", "their own choice comes first");
    assert_eq!(owner.wear("everyone", "cinema").await, 204);
    assert_eq!(owner.get("/theme").await.1["id"], "cinema", "so does one chosen with a look for everyone");
    set("").await;
    assert_eq!(owner.get("/theme").await.1["id"], "cinema");
}
