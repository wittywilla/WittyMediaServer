// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A module's pages through the API: its page, menu entry, data source, commands, settings and setup step. The module
//! is this test program, started again.

#![allow(clippy::unwrap_used)]

mod support;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, io::Write, path::Path};
use support::{IntoSecret, PASSWORD, Server};
use witty::{
    Answer, Cx, Module, Problem,
    web::{Json, Router, post},
};
use witty_api::module::{CommandRequest, SourceAnswer, SourceRequest};
use witty_client_api::types::{
    AgeLimit, ChannelLimit, LibraryInput, LibraryKind, LimitFeature, Limits, ModuleSwitchChoice, ModuleSwitches,
    ModuleSwitchesChange, NewAccount, Role,
};

const WEB: &str =
    r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;

/// Not a test: the module. Without the variable it does nothing.
#[tokio::test]
async fn child() {
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    /// Seven rows, at most three at a time, with cursors only the module understands.
    async fn rows(cx: Cx, q: SourceRequest) -> Result<SourceAnswer, Problem> {
        let who = cx.person().map(|p| p.name.clone()).unwrap_or_default();
        let from: i64 = match q.cursor.as_deref() {
            None => 0,
            Some(c) => {
                c.strip_prefix("row-").and_then(|n| n.parse().ok()).ok_or_else(|| Problem::mismatch("cursor"))?
            }
        };
        let to = (from + q.limit.unwrap_or(3).min(3)).min(7);
        let word = q.params.get("word").and_then(Value::as_str).unwrap_or("none").to_owned();
        let row = |n| {
            json!({"id": format!("r{n}"), "kind": "view", "title": format!("Row {n} for {who}: {word}"),
            "route": "/page/echo"})
        };
        let items = (from..to).map(|n| row(n).as_object().unwrap().clone().into_iter().collect()).collect();
        Ok(SourceAnswer {
            items,
            next: (to < 7).then(|| format!("row-{to}")),
            total: Some(7),
            options: [("look".to_owned(), json!("calm"))].into(),
            ..Default::default()
        })
    }
    /// What the module reads as its settings, for whoever asks.
    async fn kept(cx: Cx, _: SourceRequest) -> Result<SourceAnswer, Problem> {
        let s = cx.host().get_settings().await?;
        let off = cx.person().map(|p| p.limits.join(" ")).unwrap_or_default();
        let title = format!("port {} theme {} off [{off}]", s.values["port"], s.person["theme"]);
        let item = json!({"id": "kept", "kind": "view", "title": title});
        Ok(SourceAnswer { items: vec![item.as_object().unwrap().clone().into_iter().collect()], ..Default::default() })
    }
    async fn add(cx: Cx, q: CommandRequest) -> Result<Answer, Problem> {
        let who = cx.person().map(|p| p.name.clone()).unwrap_or_default();
        let (item, n) = (q.item.unwrap_or_default(), q.params.get("n").cloned().unwrap_or_default());
        if n == "station" {
            // A name that leads nowhere, so nothing is reached.
            let play = json!({"go": {"type": "play", "url": "https://media.invalid/live"}});
            return serde_json::from_value(play).map_err(|e| Problem::mismatch(e.to_string()));
        }
        Ok(Answer::message(format!("{who} on {} pressed {item} {n}", q.screen), "success"))
    }
    /// What it hears of a command that takes the password.
    async fn wipe(cx: Cx, q: CommandRequest) -> Result<Answer, Problem> {
        Ok(Answer::message(format!("{} {:?}", cx.confirmed(), q.params), "success"))
    }
    /// Titles of every sort, one of them not an item at all. The module doesn't ask what the person may see.
    async fn mixed(_: Cx, _: SourceRequest) -> Result<SourceAnswer, Problem> {
        let items = [
            json!({"id": "a", "kind": "game", "title": "Marble Run"}),
            json!({"id": "b", "kind": "movie", "title": "Quiet Harbour", "contentRating": "PG"}),
            json!({"id": "c", "kind": "movie", "title": "Loud Harbour", "contentRating": "R"}),
            json!({"id": "d", "kind": "person", "title": "Mira Vale"}),
            json!({"id": 5, "title": ["not a title"]}),
            // Lists that lead to a title of the library's, or say what they are rated.
            json!({"id": "e", "kind": "collection", "title": "Storm Nights", "route": "/item/7"}),
            json!({"id": "f", "kind": "view", "title": "Fog Nights", "playId": "7"}),
            json!({"id": "g", "kind": "collection", "title": "Hard Nights", "contentRating": "R"}),
            json!({"id": "h", "kind": "status", "title": "Calm Nights", "images": {"poster": "/api/v2/pictures/7-poster"}}),
        ];
        let items = items.iter().map(|i| i.as_object().unwrap().clone().into_iter().collect()).collect();
        Ok(SourceAnswer { items, total: Some(5), ..Default::default() })
    }
    async fn slow(_: Cx, _: SourceRequest) -> Result<SourceAnswer, Problem> {
        tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        Ok(SourceAnswer::default())
    }
    async fn broken(_: Cx, _: SourceRequest) -> Result<SourceAnswer, Problem> {
        Err(Problem::new(500, "ECHO1", "Broken", "at line 7 of a file"))
    }
    async fn asks(_: Cx, _: SourceRequest) -> Result<SourceAnswer, Problem> {
        Err(Problem::new(409, "ECHO2", "Not signed in", "Sign in to Echo first."))
    }
    /// What the module's menu entry and library action call: its own routes.
    async fn shelf(_: Cx, Json(body): Json<Value>) -> Result<Json<Value>, Problem> {
        Ok(Json(json!({"message": format!("Shelved {}", body["library"]), "tone": "success", "count": 1})))
    }
    async fn purge(_: Cx) -> Result<Json<Value>, Problem> {
        Ok(Json(json!({"count": 0})))
    }
    let routes = Router::new().route("/shelf", post(shelf)).route("/purge", post(purge));
    let module = Module::new().source("rows", rows).source("kept", kept).source("mixed", mixed).command("add", add);
    let module = module.command("wipe", wipe).routes(routes);
    let _ = module.source("slow", slow).source("broken", broken).source("asks", asks).run().await;
}

/// The module's package at a version, signed with the same key each time.
fn package(dir: &Path, version: &str, step: u32) -> std::path::PathBuf {
    package_about(dir, version, step, &["system"])
}

fn package_about(dir: &Path, version: &str, step: u32, about: &[&str]) -> std::path::PathBuf {
    package_as(dir, "echo", version, step, about)
}

/// The same module by another name. By any but its own, its rows are of channels.
fn package_as(dir: &Path, id: &str, version: &str, step: u32, about: &[&str]) -> std::path::PathBuf {
    let rows = if id == "echo" { "view" } else { "channel" };
    let manifest = json!({"id": "echo", "name": "Echo", "version": version, "publisher": "someone", "license": "MIT",
        "status": "stable", "summary": "Says hello.", "api": "7", "server": ">=0.10.0-alpha", "routes": "api.json", "categories": about,
        "processes": {"main": {"limits": {"memory": "100MB", "cpu": 1}}}, "permissions": [],
        "settings": "settings.json", "ui": {"documents": ["screens.json"]},
        "declares": {"parental": [{"id": "loud", "label": "Loud echoes"}, {"id": "far", "label": "Far echoes"}]},
        "extends": {"setup": [{"id": "first", "label": "Echoes", "run": {"page": "echo-setup"}, "version": step,
            "later": "It stays in Settings, under Echo."}],
            "menus": [{"id": "echo-purge", "label": "Purge echoes", "menu": "admin", "admin": true,
                "run": {"call": "purgeIt"}}],
            "actions": [{"id": "echo-shelf", "label": "Shelve", "on": "library", "libraryKinds": ["movies"],
                "run": {"call": "shelfIt"}}]}});
    let settings = json!({"$schema": "https://json-schema.org/draft/2020-12/schema", "type": "object",
        "additionalProperties": false, "properties": {
            "port": {"type": "integer", "title": "Port", "default": 80, "minimum": 1, "maximum": 9000},
            "theme": {"type": "string", "title": "Theme", "default": "light", "x-witty-scope": "person"}}});
    let button = |id: &str, op: &str, params: Value| json!({"id": id, "component": "Button", "props": {"label": id, "op": op, "params": params}});
    let save = |id: &str, module: &str, scope: &str, values: Value| {
        button(id, "settings.save", json!({"module": module, "page": "main", "scope": scope, "values": values}))
    };
    let list =
        |id: &str, source: Value| json!({"id": id, "component": "List", "props": {"title": id}, "source": source});
    let look = |id: &str, background: Value| {
        json!({"id": id, "label": id, "scheme": "dark", "background": background,
            "seeds": {"bg": "#0b1024", "bg2": "#141b38", "bg3": "#1d274d", "bg4": "#2a3767", "fg": "#f2f5ff",
                "fg2": "#c6cff0", "fg3": "#a9b4de", "accent": "#5ce0b8", "danger": "#ff9aa4", "ok": "#5ce0b8", "warn": "#ffc861"}})
    };
    let world = json!({"id": "hall", "title": "The hall", "icon": "tv", "home": "/page/echo-hall", "themeSetting": "theme",
        "menu": [{"id": "hall", "label": "Hall", "icon": "home", "route": "/page/echo-hall"},
            {"id": "loud", "label": "Loud hall", "icon": "tv", "route": "/page/echo-loud", "parental": "loud"},
            {"id": "unknown", "label": "Nobody's", "icon": "tv", "route": "/page/echo-loud", "parental": "undeclared"}],
        "themes": [look("light", json!({"kind": "plain"})),
            look("dark", json!({"kind": "picture", "picture": "art/night sky.webp"}))]});
    let screens = json!({"sdui": witty_screens::VERSION, "module": "echo", "worlds": [world],
        "sources": [{"type": "echo.rows", "label": "Rows", "topShelf": true, "yields": [rows], "cardStyle": "tile", "paged": true},
            {"type": "echo.kept", "label": "Kept", "yields": ["view"], "cardStyle": "tile"},
            {"type": "echo.broken", "label": "Broken", "yields": ["view"], "cardStyle": "tile"},
            {"type": "echo.slow", "label": "Slow", "yields": ["view"], "cardStyle": "tile"},
            {"type": "echo.asks", "label": "Asks", "yields": ["view"], "cardStyle": "tile"},
            {"type": "echo.mixed", "label": "Mixed", "yields": ["game", "movie", "person"], "cardStyle": "tile"}],
        "commands": [{"op": "echo:add", "label": "Add"}, {"op": "echo:wipe", "label": "Wipe", "reauth": true},
            {"op": "echo:shelf", "label": "Shelve", "call": "shelfIt"},
            {"op": "echo:purge", "label": "Purge", "call": "purgeIt", "reauth": true}],
        "presets": [{"id": "echo-new", "label": "New echoes", "section": list("fresh", json!({"type": "echo.rows"}))}],
        "navigation": [{"id": "echo", "label": "Echoes", "icon": "tv", "type": "page", "page": "echo",
            "placement": {"web": "primary"}},
            {"id": "echo-games", "label": "Echo games", "icon": "game", "type": "page", "page": "echo-games",
            "when": {"can": "games"}, "placement": {"web": "primary"}}],
        "pages": [
            {"id": "echo", "kind": "custom", "title": "Echoes", "sections": [
                list("rows", json!({"type": "echo.rows", "word": "hi"})), list("kept", json!({"type": "echo.kept"})),
                list("places", json!({"type": "server.settingsPlace", "place": "you.games"})),
                list("profiles", json!({"type": "server.settingsPlace", "place": "people.profile", "item": "7"})),
                button("add", "echo:add", json!({"n": 4})), button("wipe", "echo:wipe", json!({})),
                save("server", "echo", "server", json!({"port": 81})),
                save("mine", "echo", "profile", json!({"theme": "dark"}))]},
            {"id": "echo-own", "kind": "custom", "title": "Your echoes", "slot": "you.games", "sections": []},
            {"id": "echo-limits", "kind": "custom", "title": "Echo limits", "slot": "people.profile", "sections": []},
            {"id": "echo-mixed", "kind": "custom", "title": "Mixed", "sections": [
                list("broken", json!({"type": "echo.broken"})), list("mixed", json!({"type": "echo.mixed"}))]},
            {"id": "echo-games", "kind": "custom", "title": "Games", "sections": [
                list("games", json!({"type": "echo.mixed"}))]},
            {"id": "echo-hall", "kind": "custom", "title": "Hall", "world": "hall", "sections": []},
            {"id": "echo-loud", "kind": "custom", "title": "Loud hall", "world": "hall", "sections": []},
            {"id": "echo-admin", "kind": "custom", "title": "Echo admin", "when": {"admin": true}, "sections": []},
            {"id": "echo-setup", "kind": "custom", "title": "Set up", "sections": [
                button("finish", "setup.done", json!({"module": "echo", "step": "first"}))]}],
        "routes": [{"pattern": "/echo", "page": "echo"},
            {"pattern": "/echo/games/{key}", "page": "echo-games", "params": {"key": "{key}"}},
            {"pattern": "/echo/admin", "page": "echo-admin"}]});
    let route = |id: &str, auth: &str| {
        let ok = json!({"description": "Done.", "content": {"application/json": {"schema": {"$ref": "#/components/schemas/Done"}}}});
        json!({"post": {"operationId": id, "summary": id, "x-witty-auth": auth, "responses": {"200": ok}}})
    };
    let api = json!({"openapi": "3.1.0", "info": {"title": "T", "version": "1"},
        "paths": {"/shelf": route("shelfIt", "user"), "/purge": route("purgeIt", "admin")},
        "components": {"schemas": {"Done": {"type": "object"}}}});
    let program = format!("bin/{}/main{}", wms_modules::platform(), if cfg!(windows) { ".exe" } else { "" });
    let files = BTreeMap::from([
        ("api.json".to_owned(), api.to_string().into_bytes()),
        ("art/night sky.webp".to_owned(), b"a night sky".to_vec()),
        ("art/unnamed.webp".to_owned(), b"a picture no world names".to_vec()),
        (program, b"started from the test's own program".to_vec()),
        ("screens.json".to_owned(), screens.to_string().replace("echo", id).into_bytes()),
        ("settings.json".to_owned(), settings.to_string().into_bytes()),
        ("witty.json".to_owned(), manifest.to_string().replace("echo", id).into_bytes()),
    ]);
    let digest = |b: &[u8]| Sha256::digest(b).iter().map(|b| format!("{b:02x}")).collect::<String>();
    let digests: String = files.iter().map(|(n, b)| format!("{}  {n}\n", digest(b))).collect();
    let file = dir.join(format!("{id}-{version}.wmod"));
    let mut z = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    let o = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
    for (name, bytes) in files.iter().chain([(&"META-INF/DIGESTS".to_owned(), &digests.into_bytes())]) {
        z.start_file(name.as_str(), o).unwrap();
        z.write_all(bytes).unwrap();
    }
    z.finish().unwrap();
    let key = dir.join("key");
    if !key.exists() {
        std::fs::write(&key, witty_engine::pack::keygen().0).unwrap();
    }
    witty_engine::pack::sign(&file, &key).unwrap();
    file
}

/// Who installs it.
fn by() -> wms_modules::Actor {
    wms_modules::Actor::default()
}

/// One person's app.
struct App<'a> {
    server: &'a Server,
    auth: String,
}

impl<'a> App<'a> {
    async fn of(server: &'a Server, name: &str) -> App<'a> {
        App { server, auth: format!("Bearer {}", server.token(name).await.expose()) }
    }

    async fn ask(&self, path: &str, body: &str) -> (u16, Value) {
        let (status, _, text) = self.server.json(path, &[("authorization", self.auth.as_str())], body).await;
        (status.as_u16(), serde_json::from_str(&text).unwrap_or(Value::String(text)))
    }

    async fn page(&self, id: &str) -> (u16, Value) {
        self.ask(&format!("/api/v2/screens/{id}"), WEB).await
    }

    async fn press(&self, screen: &str, op: &str, params: Value) -> (u16, Value) {
        let body = json!({"screen": screen, "item": "r1", "params": params}).to_string();
        self.ask(&format!("/api/v2/commands/{op}"), &body).await
    }
}

/// A server with the module on, and its owner.
async fn started() -> (Server, tempfile::TempDir) {
    let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
    let command = [&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec();
    let server = Server::start_running(command).await;
    let owner = server.owner().await;
    let sam =
        NewAccount { name: "sam".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&sam).await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    server.modules.install_trusted(&package(dir.path(), "1.0.0", 1), &by()).await.unwrap();
    server.modules.set("echo", true, vec![], &by()).await.unwrap();
    (server, dir)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_draws_its_page_and_answers_its_command_while_it_is_on() {
    let (server, _dir) = started().await;
    let sam = App::of(&server, "sam").await;
    let (status, page) = sam.page("echo").await;
    assert_eq!(status, 200, "{page}");
    let text = page.to_string();
    // Every row, though the module gives three at a time, asked as the person, with what the page's source says.
    for n in 0..7 {
        assert!(text.contains(&format!("Row {n} for sam: hi")), "row {n}: {text}");
    }
    let (_, menu) = sam.ask("/api/v2/menu", WEB).await;
    let ids: Vec<&str> = menu["items"].as_array().unwrap().iter().filter_map(|i| i["id"].as_str()).collect();
    let at = |id: &str| ids.iter().position(|i| *i == id);
    assert!(at("echo").is_some() && at("echo") < at("settings"), "{ids:?}");

    // How the person chose to see them comes along.
    let who = wms_modules::Asker {
        person: witty_api::module::Person { id: "1".into(), name: "sam".into(), ..Default::default() },
        came: Some(1).into(),
        locale: String::new(),
    };
    let found = server.modules.source("echo", "rows", &who, BTreeMap::new(), (2, 3)).await.unwrap();
    assert_eq!((found.items.len(), found.more, found.total), (3, true, Some(7)));
    assert_eq!(found.options["look"], "calm");

    // The module's own command, from the page that offered it, and from no other.
    let (status, answer) = sam.press("echo", "echo:add", json!({"n": 4})).await;
    assert_eq!((status, &answer["message"]), (200, &json!("sam on echo pressed r1 4")), "{answer}");
    let (status, refused) = sam.press("home", "echo:add", json!({})).await;
    assert_eq!((status, &refused["code"]), (403, &json!("not_offered")));

    // Its page can be arranged like any other.
    let mine = json!({"personal": {"hidden": ["kept"]}}).to_string();
    let path = "/api/v2/screens/echo/personal?for=me";
    let token = sam.auth.strip_prefix("Bearer ");
    let (status, _, said) = server.raw("PUT", path, token, Some(("application/json", &mine))).await;
    assert!(status.is_success(), "{status} {said}");
    let (_, page) = sam.page("echo").await;
    let shown = page["root"].to_string();
    assert!(shown.contains("Row 0 for sam") && !shown.contains("port 80"), "{page}");

    // Turned off, everything it brought is gone at once.
    server.modules.set("echo", false, vec![], &by()).await.unwrap();
    assert_eq!(sam.page("echo").await.0, 404);
    let (_, menu) = sam.ask("/api/v2/menu", WEB).await;
    assert!(!menu.to_string().contains("Echoes"), "{menu}");
    assert_eq!(sam.press("echo", "echo:add", json!({})).await.0, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modules_world_has_the_look_a_person_chose_and_a_way_back() {
    let (server, _dir) = started().await;
    let sam = App::of(&server, "sam").await;
    let (status, page) = sam.page("echo-hall").await;
    assert_eq!((status, &page["page"]["frame"]), (200, &json!("world")), "{page}");
    let world = &page["layout"]["shell"]["world"];
    assert!(world["back"]["label"].is_string(), "{world}");
    let entries = |page: &Value| -> Vec<String> {
        let menu = page["layout"]["shell"]["world"]["menu"].as_array().cloned().unwrap_or_default();
        menu.iter().filter_map(|e| e["id"].as_str().map(str::to_owned)).collect()
    };
    assert_eq!(entries(&page), ["hall", "loud"]);
    assert_eq!(page["theme"]["world"]["id"], "light");

    // Their own choice, and the picture behind it.
    sam.page("echo").await;
    assert_eq!(
        sam.press(
            "echo",
            "settings.save",
            json!({"module": "echo", "page": "main", "scope": "profile",
        "values": {"theme": "dark"}})
        )
        .await
        .0,
        200
    );
    let (_, page) = sam.page("echo-hall").await;
    let look = &page["theme"]["world"];
    assert_eq!(look["id"], "dark", "{look}");
    let url = look["background"]["url"].as_str().unwrap().to_owned();
    let get = async |path: &str| server.raw("GET", path, sam.auth.strip_prefix("Bearer "), None).await;
    let (status, headers, body) = get(&url).await;
    assert_eq!((status.as_u16(), body.as_str()), (200, "a night sky"), "{url}");
    assert_eq!(headers["content-type"], "image/webp");
    // No other file of the package.
    for file in ["art%2Funnamed.webp", "screens.json", "..%2F1.0.0%2Fart%2Fnight%20sky.webp"] {
        let path = format!("/api/v2/store/installed/echo/world-picture?file={file}");
        assert_eq!(get(&path).await.0.as_u16(), 404, "{file}");
    }

    // A place in it that is off for someone isn't in their menu, and without the module there is nothing.
    let owner = server.sign_in("owner").await;
    let accounts = owner.list_accounts().await.unwrap().accounts;
    let id = accounts.iter().find(|a| a.name == "sam").unwrap().id.clone();
    let off = vec![ModuleSwitchChoice { id: "echo.loud".into(), off: true }];
    owner.set_module_switches(&id, &ModuleSwitchesChange { switches: off }).await.unwrap();
    assert_eq!(entries(&sam.page("echo-hall").await.1), ["hall"]);
    server.modules.set("echo", false, vec![], &by()).await.unwrap();
    assert_eq!(get(&url).await.0.as_u16(), 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_that_takes_the_password_runs_only_with_it() {
    let (server, _dir) = started().await;
    let sam = App::of(&server, "sam").await;
    let (_, page) = sam.page("echo").await;
    assert!(page.to_string().contains(r#""reauth":"password""#), "the app asks for it: {page}");
    let with = |password: &str| json!({"n": 1, "confirm": {"password": password}});
    for (params, status, code) in [
        (json!({"n": 1}), 403, "WM4062"),
        (json!({"n": 1, "confirm": "yes"}), 403, "WM4062"),
        (with("not the password"), 403, "WM2011"),
    ] {
        let (got, answer) = sam.press("echo", "echo:wipe", params).await;
        assert_eq!((got, &answer["code"]), (status, &json!(code)), "{answer}");
    }
    let (status, answer) = sam.press("echo", "echo:wipe", with(PASSWORD)).await;
    assert_eq!(status, 200, "{answer}");
    let heard = answer["message"].as_str().unwrap();
    assert!(heard.starts_with("true ") && !heard.contains("confirm\"") && !heard.contains(PASSWORD), "{heard}");
    // One that doesn't take it: it isn't looked at, and the module doesn't get it either.
    let (status, answer) = sam.press("echo", "echo:add", with("not the password")).await;
    assert_eq!((status, &answer["message"]), (200, &json!("sam on echo pressed r1 1")), "{answer}");
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_are_saved_from_a_modules_page_by_who_may() {
    let (server, _dir) = started().await;
    let (owner, sam) = (App::of(&server, "owner").await, App::of(&server, "sam").await);
    let save = |module: &str, scope: &str, values: Value| json!({"module": module, "page": "main", "scope": scope, "values": values});
    for app in [&owner, &sam] {
        let (_, page) = app.page("echo").await;
        assert!(page.to_string().contains(r#"port 80 theme \"light\""#), "the defaults: {page}");
    }
    let (status, answer) = owner.press("echo", "settings.save", save("echo", "server", json!({"port": 81}))).await;
    assert_eq!((status, &answer["refresh"]), (200, &json!(true)), "{answer}");
    let (status, answer) = sam.press("echo", "settings.save", save("echo", "profile", json!({"theme": "dark"}))).await;
    assert_eq!(status, 200, "{answer}");
    let (_, page) = sam.page("echo").await;
    assert!(page.to_string().contains(r#"port 81 theme \"dark\""#), "{page}");
    let (_, page) = owner.page("echo").await;
    assert!(page.to_string().contains(r#"port 81 theme \"light\""#), "each person's own: {page}");

    // A value the schema refuses is told at its field.
    let (status, answer) = owner.press("echo", "settings.save", save("echo", "server", json!({"port": 9999}))).await;
    assert_eq!(status, 200, "{answer}");
    assert!(answer["errors"]["port"].as_str().is_some_and(|e| !e.is_empty()), "{answer}");
    // The server's are an administrator's, a page speaks for its own module, and the setting has to be one.
    assert_eq!(sam.press("echo", "settings.save", save("echo", "server", json!({"port": 82}))).await.0, 403);
    assert_eq!(owner.press("echo", "settings.save", save("other", "server", json!({"port": 82}))).await.0, 403);
    assert_eq!(owner.press("echo", "settings.save", save("echo", "server", json!({"nothing": 1}))).await.0, 400);
    assert_eq!(owner.press("echo", "settings.save", save("echo", "everyone", json!({"port": 82}))).await.0, 400);
    let (_, page) = owner.page("echo").await;
    assert!(page.to_string().contains("port 81 "), "nothing refused was kept: {page}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modules_setup_step_waits_for_an_administrator_until_it_is_done_or_put_off() {
    let (server, dir) = started().await;
    let (owner, sam) = (App::of(&server, "owner").await, App::of(&server, "sam").await);
    let step = json!({"module": "echo", "step": "first"});
    let notice = "Finish setting up Echo";
    const TO_DO: &str = "admin%2Fto-do";
    let (_, page) = owner.page(TO_DO).await;
    let words = page.to_string();
    assert!(words.contains(notice) && words.contains("/page/echo-setup"), "{page}");
    // Home has one line for it all.
    let (_, home) = owner.page("home").await;
    let line = home.to_string();
    assert!(line.contains("2 things to finish") && line.contains("Legal notice, Echo"), "{home}");
    assert!(!line.contains(notice), "{home}");
    assert_eq!(sam.page(TO_DO).await.0, 404, "only for administrators");
    assert!(!sam.page("home").await.1.to_string().contains("to finish"));
    assert_eq!(sam.press("home", "setup.skip", step.clone()).await.0, 403);
    // The legal notice shows its words, and opening the page is not reading them.
    assert!(words.contains("I understand:") && owner.page(TO_DO).await.1.to_string().contains("I understand:"));
    let (status, _) = owner.press("admin/to-do", "admin.legal.read", json!({"version": 0})).await;
    assert_eq!(status, 200);
    assert!(owner.page(TO_DO).await.1.to_string().contains("I understand:"), "not in another wording");
    let version = wms_diag::legal::short().ack_version;
    assert_eq!(sam.press("admin/to-do", "admin.legal.read", json!({"version": version})).await.0, 403);
    assert_eq!(owner.press("admin/to-do", "admin.legal.read", json!({"version": version})).await.0, 200);
    assert!(!owner.page(TO_DO).await.1.to_string().contains("I understand:"));
    assert!(owner.page("home").await.1.to_string().contains("1 thing to finish"));
    let (status, _) = owner.press("admin/to-do", "setup.skip", json!({"module": "echo", "step": "none"})).await;
    assert_eq!(status, 404, "a step the module doesn't declare");

    // Put off: the module says where to find it again.
    let (status, answer) = owner.press("admin/to-do", "setup.skip", step.clone()).await;
    assert_eq!((status, &answer["message"]), (200, &json!("It stays in Settings, under Echo.")), "{answer}");
    let left = owner.page(TO_DO).await.1.to_string();
    assert!(!left.contains(notice) && left.contains("Nothing left to do"), "{left}");
    assert!(!owner.page("home").await.1.to_string().contains("to finish"));

    // A version that raises the step has it shown again, until its own page says it is done.
    server.modules.install_trusted(&package(dir.path(), "1.1.0", 2), &by()).await.unwrap();
    server.modules.set("echo", true, vec![], &by()).await.unwrap();
    assert!(owner.page(TO_DO).await.1.to_string().contains(notice));
    // Someone else gets the page, but the step isn't theirs to finish.
    assert_eq!(sam.page("echo-setup").await.0, 200);
    assert_eq!(sam.press("echo-setup", "setup.done", step.clone()).await.0, 403);
    assert_eq!(owner.page("echo-setup").await.0, 200);
    let (status, answer) = owner.press("echo-setup", "setup.done", step).await;
    assert_eq!((status, &answer["go"]["to"]), (200, &json!("/")), "{answer}");
    let left = owner.page(TO_DO).await.1.to_string();
    assert!(!left.contains(notice) && left.contains("Nothing left to do"), "{left}");
    assert!(!owner.page("home").await.1.to_string().contains("to finish"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modules_settings_have_a_page_the_server_draws() {
    let (server, _dir) = started().await;
    let (owner, sam) = (App::of(&server, "owner").await, App::of(&server, "sam").await);
    let (status, page) = owner.page("module-settings%2Fecho").await;
    assert_eq!(status, 200, "{page}");
    let text = page.to_string();
    assert!(text.contains(r#""name":"port""#) && text.contains(r#""name":"theme""#), "{text}");
    // Someone else changes their own, and never sees the server's.
    let (status, page) = sam.page("module-settings%2Fecho").await;
    let text = page.to_string();
    assert_eq!(status, 200, "{text}");
    assert!(text.contains(r#""name":"theme""#) && !text.contains(r#""name":"port""#), "{text}");
    assert!(sam.page("module-settings").await.1.to_string().contains("module-settings%2Fecho"));
    assert_eq!(sam.page("module-settings%2Fother").await.0, 404);
    assert_eq!(sam.page("module-settings%2Fecho%2Fnone").await.0, 404);

    // A number typed in a field is sent as a text.
    let screen = "module-settings/echo";
    let save = |module: &str, scope: &str, values: Value| json!({"module": module, "page": "", "scope": scope, "values": values});
    let (status, answer) = owner.press(screen, "settings.save", save("echo", "server", json!({"port": "82"}))).await;
    assert_eq!((status, &answer["refresh"]), (200, &json!(true)), "{answer}");
    assert!(owner.page("echo").await.1.to_string().contains("port 82 "));
    // Emptied, it has its default again.
    owner.press(screen, "settings.save", save("echo", "server", json!({"port": ""}))).await;
    assert!(owner.page("echo").await.1.to_string().contains("port 80 "));
    let (_, answer) = owner.press(screen, "settings.save", save("echo", "server", json!({"port": "many"}))).await;
    assert!(answer["errors"]["port"].is_string(), "{answer}");
    assert_eq!(sam.press(screen, "settings.save", save("echo", "server", json!({"port": "82"}))).await.0, 403);
    assert_eq!(owner.press(screen, "settings.save", save("other", "server", json!({"port": "82"}))).await.0, 403);

    server.modules.set("echo", false, vec![], &by()).await.unwrap();
    assert_eq!(owner.page("module-settings%2Fecho").await.0, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_kept_from_games_is_kept_from_the_modules_for_them() {
    let (server, dir) = started().await;
    // It says that it's for games in its manifest and nowhere else.
    server.modules.install_trusted(&package_about(dir.path(), "1.1.0", 1, &["games"]), &by()).await.unwrap();
    let sam = App::of(&server, "sam").await;
    let menu = async || sam.ask("/api/v2/menu", WEB).await.1.to_string();
    let token = sam.auth.trim_start_matches("Bearer ").to_owned();
    let get = async |path: &str| server.raw("GET", path, Some(&token), None).await.0.as_u16();
    let storage = "/api/v2/modules/echo/storage";
    assert!(menu().await.contains("Echoes"));
    assert_eq!((sam.page("echo").await.0, get(storage).await), (200, 200));

    let id = server.sign_in("sam").await.get_me().await.unwrap().id;
    let limits = Limits { off: Some(vec![LimitFeature::Games]), ..Limits::default() };
    server.sign_in("owner").await.set_limits(&id, &limits).await.unwrap();
    assert!(!menu().await.contains("Echoes"));
    for page in ["echo", "module-settings%2Fecho"] {
        assert_eq!(sam.page(page).await.0, 404, "{page}");
    }
    assert!(!sam.page("module-settings").await.1.to_string().contains("echo"));
    for path in [storage, "/api/v2/modules/echo/settings?scope=person", "/api/v2/modules/echo/anything"] {
        assert_eq!(get(path).await, 404, "{path}");
    }
    // The others still have it, and so does this one once games are on again.
    assert_eq!(App::of(&server, "owner").await.page("echo").await.0, 200);
    server.sign_in("owner").await.set_limits(&id, &Limits::default()).await.unwrap();
    assert_eq!(sam.page("echo").await.0, 200);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modules_pages_go_in_the_places_of_the_settings() {
    let (server, _dir) = started().await;
    let (_, page) = App::of(&server, "owner").await.page("echo").await;
    let text = page.to_string();
    assert!(text.contains("/page/echo-own") && text.contains("/page/echo-limits?item=7"), "{text}");
    // Only administrators have what is about other profiles.
    let text = App::of(&server, "sam").await.page("echo").await.1.to_string();
    assert!(text.contains("/page/echo-own") && !text.contains("echo-limits"), "{text}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_editor_offers_what_modules_bring() {
    let (server, _dir) = started().await;
    let owner = server.token("owner").await;
    let get = async |path: &str| {
        let (status, _, text) = server.raw("GET", path, Some(owner.expose()), None).await;
        assert_eq!(status, 200, "{path}: {text}");
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let has = |list: &Value, key: &str, wanted: &str| list.as_array().unwrap().iter().any(|v| v[key] == wanted);
    let all = get("/api/v2/admin/screen-catalogue").await;
    assert!(has(&all["sources"], "type", "echo.rows") && has(&all["commands"], "op", "echo:add"));
    let echo = all["modules"].as_array().unwrap().iter().find(|m| m["module"] == "echo").unwrap();
    assert!(has(&echo["pages"], "id", "echo") && has(&echo["navigation"], "id", "echo"), "{echo}");
    assert!(has(&get("/api/v2/admin/screen-presets").await["presets"], "id", "echo-new"));

    // The module's preset goes on a page as the catalogue's do.
    let body = json!({"page": "home", "publish": true}).to_string();
    let path = "/api/v2/admin/screen-presets/echo-new/apply";
    let (status, _, text) = server.raw("POST", path, Some(owner.expose()), Some(("application/json", &body))).await;
    assert_eq!(status, 200, "{text}");
    let home = App::of(&server, "owner").await.page("home").await.1.to_string();
    assert!(home.contains("fresh"), "{home}");

    server.modules.set("echo", false, vec![], &by()).await.unwrap();
    let all = get("/api/v2/admin/screen-catalogue").await;
    assert_eq!((&all["modules"], has(&all["sources"], "type", "echo.rows")), (&json!([]), false));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profiles_limits_hold_for_what_a_module_shows() {
    let (server, _dir) = started().await;
    let sam = App::of(&server, "sam").await;
    // With no limits: everything but what isn't an item, though another section of the page failed.
    let (status, page) = sam.page("echo-mixed").await;
    let text = page.to_string();
    assert_eq!(status, 200, "{text}");
    let lists = ["Storm Nights", "Fog Nights", "Hard Nights"];
    for title in ["Marble Run", "Quiet Harbour", "Loud Harbour", "Mira Vale", "Calm Nights"].iter().chain(&lists) {
        assert!(text.contains(title), "{title}: {text}");
    }
    assert!(text.contains(r#""state":"error""#) && !text.contains("line 7"), "{text}");
    assert_eq!(sam.page("echo-games").await.0, 200);

    // Signed in again as the owner, who turns games off for Sam and lets them see what a twelve-year-old may.
    let owner = server.sign_in("owner").await;
    let id = owner.list_accounts().await.unwrap().accounts.into_iter().find(|a| a.name == "sam").unwrap().id;
    let limits = Limits {
        off: Some(vec![LimitFeature::Games]),
        ages: Some(AgeLimit { age: 12, unrated: false }),
        ..Limits::default()
    };
    owner.set_limits(&id, &limits).await.unwrap();
    let (_, page) = sam.page("echo-mixed").await;
    let text = page.to_string();
    assert!(text.contains("Quiet Harbour") && text.contains("Mira Vale"), "{text}");
    assert!(!text.contains("Marble Run") && !text.contains("Loud Harbour"), "{text}");
    // Nor do lists tell of what is kept from them, by a name or by a picture.
    assert!(!lists.iter().any(|t| text.contains(t)), "{text}");
    assert!(text.contains("Calm Nights") && !text.contains("7-poster"), "{text}");

    // The page its entry keeps for people who may play games isn't in the menu, and its address says why.
    let (_, menu) = sam.ask("/api/v2/menu", WEB).await;
    assert!(menu.to_string().contains("Echoes") && !menu.to_string().contains("Echo games"), "{menu}");
    let (status, refused) = sam.page("echo-games").await;
    assert_eq!((status, &refused["code"]), (403, &json!("feature_off")), "{refused}");
    assert_eq!(refused["detail"], "Games are turned off for this profile.");
}

/// Someone kept from a module's channels has no row for them on Home, not an empty one either: on the web, in the apps,
/// where they arrange the page, and on a Home an administrator made.
#[tokio::test(flavor = "multi_thread")]
async fn home_has_no_row_of_channels_for_someone_kept_from_them() {
    let (server, dir) = started().await;
    server.modules.install_trusted(&package_as(dir.path(), "wittytv", "1.0.0", 1, &["system"]), &by()).await.unwrap();
    server.modules.set("wittytv", true, vec![], &by()).await.unwrap();
    let sam = App::of(&server, "sam").await;
    let owner = server.sign_in("owner").await;
    let id = owner.list_accounts().await.unwrap().accounts.into_iter().find(|a| a.name == "sam").unwrap().id;
    let tv = WEB.replacen("web", "tvos", 1).replacen("web", "tv", 1).replace("1280", "1920").replace("800", "1080");
    let phone = WEB.replacen("web", "android", 1).replacen("web", "phone", 1).replace("1280", "400");
    let devices = [WEB, &tv, &phone];
    let home = async |device: &str| {
        let (status, page) = sam.ask("/api/v2/screens/home", device).await;
        assert_eq!(status, 200, "{page}");
        page.to_string()
    };
    let channels = |library| Limits { channels: Some(ChannelLimit { library, tuner: true }), ..Limits::default() };
    // The built-in Home, where the server lays the row out itself, then one with a row an administrator put there.
    for row in ["tv-now-wittytv-rows", "wittytv.rows"] {
        if row == "wittytv.rows" {
            let body = json!({"page": "home", "publish": true}).to_string();
            let path = "/api/v2/admin/screen-presets/wittytv-new/apply";
            let auth = server.token("owner").await;
            let (status, _, text) =
                server.raw("POST", path, Some(auth.expose()), Some(("application/json", &body))).await;
            assert_eq!(status, 200, "{text}");
        }
        let there = if row == "wittytv.rows" { "\"fresh" } else { row };
        owner.set_limits(&id, &channels(true)).await.unwrap();
        for device in devices {
            assert!(home(device).await.contains(there), "{row} on {device}");
        }
        owner.set_limits(&id, &channels(false)).await.unwrap();
        for device in devices {
            // The page has what may be arranged in it too, hidden and empty rows included.
            let page = home(device).await;
            assert!(!page.contains(there) && !page.contains("wittytv"), "{row} on {device}: {page}");
        }
    }
    let (_, menu) = sam.ask("/api/v2/menu", WEB).await;
    assert!(!menu.to_string().contains("wittytv"), "{menu}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_module_that_is_off_slow_or_broken_is_said_in_plain_words() {
    let (server, _dir) = started().await;
    let who = wms_modules::Asker {
        person: witty_api::module::Person { id: "1".into(), name: "sam".into(), ..Default::default() },
        came: Some(1).into(),
        locale: String::new(),
    };
    let ask = async |name: &str| {
        server.modules.source("echo", name, &who, BTreeMap::new(), (0, 5)).await.unwrap_err().to_string()
    };
    assert_eq!(ask("broken").await, "Echo couldn't show this. An administrator can look at its log.");
    assert_eq!(ask("asks").await, "Sign in to Echo first.");
    let start = std::time::Instant::now();
    assert_eq!(ask("slow").await, "Echo is taking too long to answer. Try again in a moment.");
    assert!(start.elapsed().as_secs() < 15, "{:?}", start.elapsed());
    server.modules.set("echo", false, vec![], &by()).await.unwrap();
    assert_eq!(ask("rows").await, "This module is turned off.");
}

/// LAY-177: a source a module offers for the Top Shelf is a row of it while the module is on.
#[tokio::test(flavor = "multi_thread")]
async fn the_top_shelf_has_a_modules_row() {
    let (server, _dir) = started().await;
    let sam = App::of(&server, "sam").await;
    let auth = [("authorization", sam.auth.as_str())];
    let (status, _, shelf) = server.send("GET", "/api/v2/topshelf", &auth).await;
    assert_eq!(status.as_u16(), 200, "{shelf}");
    assert!(shelf.contains(r#""Rows""#) && shelf.contains("Row 0 for sam"), "{shelf}");
}

/// The routes an app is told of: those of modules that are on, to pages this person may open.
#[tokio::test(flavor = "multi_thread")]
async fn an_app_is_told_the_routes_of_the_pages_a_person_may_open() {
    let (server, _dir) = started().await;
    let path = "/api/v2/module-routes";
    assert_eq!(server.raw("GET", path, None, None).await.0.as_u16(), 401);
    let token = |of: &App| of.auth.trim_start_matches("Bearer ").to_owned();
    let (owner, sam) = (token(&App::of(&server, "owner").await), token(&App::of(&server, "sam").await));
    let told = async |token: &str| {
        let (status, _, text) = server.raw("GET", path, Some(token), None).await;
        assert_eq!(status, 200, "{text}");
        serde_json::from_str::<Value>(&text).unwrap()
    };
    let patterns = |list: &Value| -> Vec<String> {
        let routes = list["modules"].as_array().unwrap().iter().flat_map(|m| m["routes"].as_array().unwrap());
        routes.map(|r| r["pattern"].as_str().unwrap().to_owned()).collect()
    };
    let all = told(&owner).await;
    assert_eq!(all["modules"][0]["id"], "echo");
    assert_eq!(
        all["modules"][0]["routes"][1],
        json!({"pattern": "/echo/games/{key}", "page": "echo-games",
        "params": {"key": "{key}"}})
    );
    assert_eq!(patterns(&all), ["/echo", "/echo/games/{key}", "/echo/admin"]);
    // A page only administrators may open isn't given to others.
    assert_eq!(patterns(&told(&sam).await), ["/echo", "/echo/games/{key}"]);

    // Nothing new is sent to whoever holds the answer already.
    let auth = format!("Bearer {sam}");
    let (status, headers, _) = server.send("GET", path, &[("authorization", &auth)]).await;
    assert_eq!(status.as_u16(), 200);
    let tag = headers["etag"].to_str().unwrap().to_owned();
    let (status, _, _) = server.send("GET", path, &[("authorization", &auth), ("if-none-match", &tag)]).await;
    assert_eq!(status.as_u16(), 304);

    // A page kept from a profile isn't given to it.
    let id = server.sign_in("sam").await.get_me().await.unwrap().id;
    let limits = Limits { off: Some(vec![LimitFeature::Games]), ..Limits::default() };
    server.sign_in("owner").await.set_limits(&id, &limits).await.unwrap();
    assert_eq!(patterns(&told(&sam).await), ["/echo"]);

    server.modules.set("echo", false, vec![], &by()).await.unwrap();
    assert_eq!(told(&owner).await, json!({"modules": []}));
}

#[tokio::test(flavor = "multi_thread")]
async fn limits_that_cannot_be_read_refuse_everything_until_they_are_started_anew() {
    let (server, _dir) = started().await;
    let owner = server.sign_in("owner").await;
    let id = server.sign_in("sam").await.get_me().await.unwrap().id;
    let sam = App::of(&server, "sam").await;
    let code = |e: witty_client_api::Error| format!("{e:?}");
    let refused = code(owner.start_limits_anew(&id).await.unwrap_err());
    assert!(refused.contains("conflict"), "limits that can be read stay: {refused}");
    let spoil = |tx: &wms_db::rusqlite::Transaction<'_>| {
        tx.execute("UPDATE accounts SET limits = '{' WHERE name = 'sam'", []).map(|_| ()).map_err(wms_db::Error::from)
    };
    server.db.write(spoil).await.unwrap();
    assert_ne!(sam.page("echo").await.0, 200, "nothing until then");
    let unread = code(owner.get_limits(&id).await.unwrap_err());
    assert!(unread.contains("limits_unreadable"), "{unread}");
    assert!(owner.set_limits(&id, &Limits::default()).await.is_err(), "not by saving, which could be by accident");

    let now = owner.start_limits_anew(&id).await.unwrap();
    assert!(now.ages.is_some() && now.channels.is_some_and(|c| !c.library && !c.tuner), "an adult's are a guest's");
    let switches = owner.get_module_switches(&id).await.unwrap();
    assert!(switches.modules.iter().flat_map(|m| &m.switches).all(|s| s.off && !s.new), "{switches:?}");
    assert!(sam.page("echo").await.1.to_string().contains("off [echo.far echo.loud]"));
}

#[tokio::test(flavor = "multi_thread")]
async fn an_outside_stream_is_only_for_the_limits_its_page_was_made_under() {
    let (server, _dir) = started().await;
    let owner = server.sign_in("owner").await;
    let id = server.sign_in("sam").await.get_me().await.unwrap().id;
    let sam = App::of(&server, "sam").await;
    let station = async || {
        sam.page("echo").await;
        let (_, answer) = sam.press("echo", "echo:add", json!({"n": "station"})).await;
        answer["go"]["url"].as_str().unwrap_or_else(|| panic!("{answer}")).to_owned()
    };
    let play = async |url: &str| server.raw("GET", url, None, None).await.0.as_u16();
    let first = station().await;
    assert!(first.starts_with("/api/v2/streams/outside/"), "{first}");
    assert_eq!(station().await, first, "the same one while nothing changed");
    assert_eq!(play(&first).await, 502, "it is tried, and nobody is there");

    // Any change of the limits, a module's switch with them, ends it. Asked for again, it is another.
    let off = vec![ModuleSwitchChoice { id: "echo.loud".into(), off: true }];
    owner.set_module_switches(&id, &ModuleSwitchesChange { switches: off }).await.unwrap();
    assert_eq!(play(&first).await, 404);
    let second = station().await;
    assert_ne!(second, first);
    assert_eq!(play(&second).await, 502);
    let limits = Limits { off: Some(vec![LimitFeature::Games]), ..Limits::default() };
    owner.set_limits(&id, &limits).await.unwrap();
    assert_eq!(play(&second).await, 404);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_childs_module_switches_start_off() {
    let (server, _dir) = started().await;
    let owner = server.sign_in("owner").await;
    let off = |s: &ModuleSwitches| {
        let all = s.modules.iter().flat_map(|m| &m.switches);
        all.map(|s| (s.off, s.new)).collect::<Vec<_>>()
    };
    // What a parent chooses from before the profile is there. Nobody else is told.
    assert_eq!(off(&owner.list_new_module_switches().await.unwrap()), [(true, true), (true, true)]);
    let new = |name: &str, role| NewAccount {
        name: name.into(),
        password: Some(PASSWORD.into_secret()),
        role,
        picture: None,
    };
    let kim = owner.create_account(&new("kim", Role::Kids)).await.unwrap().id;
    assert!(server.sign_in("kim").await.list_new_module_switches().await.is_err());
    assert_eq!(off(&owner.get_module_switches(&kim).await.unwrap()), [(true, true), (true, true)]);
    let app = App::of(&server, "kim").await;
    assert!(app.page("echo").await.1.to_string().contains("off [echo.far echo.loud]"), "the module is told so");

    // Saving the other limits decides nothing. Turning one on does, for that one.
    let limits = owner.get_limits(&kim).await.unwrap();
    owner.set_limits(&kim, &limits).await.unwrap();
    assert_eq!(off(&owner.get_module_switches(&kim).await.unwrap()), [(true, true), (true, true)]);
    let on = vec![ModuleSwitchChoice { id: "echo.loud".into(), off: false }];
    let now = owner.set_module_switches(&kim, &ModuleSwitchesChange { switches: on }).await.unwrap();
    assert_eq!(off(&now), [(false, false), (true, true)]);
    assert!(app.page("echo").await.1.to_string().contains("off [echo.far]"));

    // A grown-up without limits has them on.
    let max = owner.create_account(&new("max", Role::Adult)).await.unwrap().id;
    assert_eq!(off(&owner.get_module_switches(&max).await.unwrap()), [(false, true), (false, true)]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_modules_own_switches_are_a_parents_to_turn_off() {
    let (server, _dir) = started().await;
    let owner = server.sign_in("owner").await;
    let accounts = owner.list_accounts().await.unwrap().accounts;
    let id = |name: &str| accounts.iter().find(|a| a.name == name).unwrap().id.clone();
    let (me, sam_id) = (id("owner"), id("sam"));
    let choose = |id: &str, off| ModuleSwitchesChange { switches: vec![ModuleSwitchChoice { id: id.into(), off }] };
    let states = |s: &ModuleSwitches| {
        let all = s.modules.iter().flat_map(|m| &m.switches);
        all.map(|s| (s.id.clone(), s.off, s.new)).collect::<Vec<_>>()
    };

    // Never touched, each is on and new. They have the module's own words.
    let seen = owner.get_module_switches(&sam_id).await.unwrap();
    assert_eq!(states(&seen), [("echo.loud".into(), false, true), ("echo.far".into(), false, true)]);
    assert_eq!((seen.modules[0].name.as_str(), seen.modules[0].switches[0].label.as_str()), ("Echo", "Loud echoes"));
    let sam = App::of(&server, "sam").await;
    assert!(sam.page("echo").await.1.to_string().contains("off []"));

    let now = owner.set_module_switches(&sam_id, &choose("echo.loud", true)).await.unwrap();
    assert_eq!(states(&now), [("echo.loud".into(), true, false), ("echo.far".into(), false, true)]);
    assert!(sam.page("echo").await.1.to_string().contains("off [echo.loud]"), "the module is told at once");
    // Another module's is kept, and is not this one's to hear of.
    let now = owner.set_module_switches(&sam_id, &choose("other.thing", true)).await.unwrap();
    assert_eq!(now.gone, ["other.thing"]);
    // The other limits, saved without a word of the switches, turn none on.
    owner.set_limits(&sam_id, &Limits::default()).await.unwrap();
    assert!(sam.page("echo").await.1.to_string().contains("off [echo.loud]"));

    // Not for the person themself, nor for an administrator, nor for a name that can't be one.
    let own = server.sign_in("sam").await;
    assert!(own.get_module_switches(&sam_id).await.is_err());
    assert!(own.set_module_switches(&sam_id, &choose("echo.loud", false)).await.is_err());
    assert!(owner.set_module_switches(&me, &choose("echo.loud", true)).await.is_err());
    assert!(owner.set_module_switches(&sam_id, &choose("Echo loud", true)).await.is_err());

    // The module goes: what is off stays off, and still is when it comes back.
    server.modules.remove("echo", false, &by()).await.unwrap();
    let now = owner.get_module_switches(&sam_id).await.unwrap();
    assert!(now.modules.is_empty());
    assert_eq!(now.gone, ["echo.loud", "other.thing"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_listed_command_runs_for_the_session_it_was_listed_to_and_no_other() {
    let (server, _dir) = started().await;
    let owner = server.sign_in("owner").await;
    let child =
        NewAccount { name: "kit".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    owner.create_account(&child).await.unwrap();
    let (films, songs) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let library = |name: &str, kind, dir: &tempfile::TempDir| LibraryInput {
        name: name.into(),
        kind,
        folders: vec![dir.path().to_str().unwrap().to_owned()],
    };
    let films = owner.create_library(&library("Films", LibraryKind::Movies, &films)).await.unwrap().id.to_string();
    let songs = owner.create_library(&library("Songs", LibraryKind::Music, &songs)).await.unwrap().id.to_string();
    let shelve = |id: &str| json!({"library": id});
    let (boss, sam, kit) =
        (App::of(&server, "owner").await, App::of(&server, "sam").await, App::of(&server, "kit").await);
    let list = async |app: &App<'_>, what: &str| {
        let headers = [("authorization", app.auth.as_str())];
        let (status, _, body) = app.server.send("GET", &format!("/api/v2/modules/{what}"), &headers).await;
        assert!(status.is_success(), "{status} {body}");
        body
    };

    // Nothing is offered before it is listed.
    let (status, refused) = sam.press("home", "echo:shelf", shelve(&films)).await;
    assert_eq!((status, &refused["code"]), (403, &json!("not_offered")), "{refused}");
    assert!(list(&sam, "actions").await.contains("echo:shelf"));
    let (status, answer) = sam.press("home", "echo:shelf", shelve(&films)).await;
    assert_eq!((status, &answer["message"]), (200, &json!(format!("Shelved {films}"))), "{answer}");
    // Listed to one person, it is offered to no other.
    assert_eq!(kit.press("home", "echo:shelf", shelve(&films)).await.0, 403);

    // The library has to be there, and of a kind the action is for.
    assert_eq!(sam.press("home", "echo:shelf", shelve(&songs)).await.0, 400);
    assert_eq!(sam.press("home", "echo:shelf", shelve("999999")).await.0, 404);
    assert_eq!(sam.press("home", "echo:shelf", shelve("films")).await.0, 400);

    // An administrator's entry is neither listed to nor offered to anyone else.
    for app in [&sam, &kit] {
        assert!(!list(app, "menus").await.contains("echo:purge"));
        let (status, refused) = app.press("home", "echo:purge", json!({})).await;
        assert_eq!((status, &refused["code"]), (403, &json!("not_offered")), "{refused}");
    }
    assert!(list(&boss, "menus").await.contains("echo:purge"));
    // A routed command that asks for the password is held to it as any other.
    let (status, refused) = boss.press("home", "echo:purge", json!({})).await;
    assert_ne!(status, 200, "{refused}");
    let wrong = json!({"confirm": {"password": "not the password"}});
    assert_eq!(boss.press("home", "echo:purge", wrong).await.0, 403);
    let (status, answer) = boss.press("home", "echo:purge", json!({"confirm": {"password": PASSWORD}})).await;
    assert_eq!((status, &answer["refresh"]), (200, &json!(true)), "{answer}");

    // A child kept from the library can't act on it, listed or not.
    let kit_id = server.sign_in("kit").await.get_me().await.unwrap().id;
    owner.set_limits(&kit_id, &Limits { library_ids: Some(vec![]), ..Limits::default() }).await.unwrap();
    let kit = App::of(&server, "kit").await;
    list(&kit, "actions").await;
    assert_eq!(kit.press("home", "echo:shelf", shelve(&films)).await.0, 404);

    // Signed out, the offer goes with the session.
    let headers = [("authorization", sam.auth.as_str())];
    let (status, _, body) = server.send("DELETE", "/api/v2/sessions/current", &headers).await;
    assert!(status.is_success(), "{status} {body}");
    assert_eq!(sam.press("home", "echo:shelf", shelve(&films)).await.0, 401);
    let again = App::of(&server, "sam").await;
    assert_eq!(again.press("home", "echo:shelf", shelve(&films)).await.0, 403);
}
