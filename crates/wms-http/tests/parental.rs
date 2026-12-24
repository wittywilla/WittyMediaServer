// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a module's parental switches guard, through the server: every way in to a page, a view, an entry, a source, a
//! command or a route that a parent turned off for a person, before the module hears of it.

#![allow(clippy::unwrap_used)]

#[path = "../../wms-modules/tests/support/package.rs"]
mod package;
mod support;

use std::{sync::Arc, time::Duration};

use axum::{body::Body, http::Request as Ask, routing::get};
use bytes::Bytes;
use http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_api::host;
use witty_client_api::{Client, Error, types::*};
use wms_modules::Answer;

const WEB: &str =
    r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;

/// Not a test: the module's process. It never looks at whom it answers: only the server keeps anyone out.
#[tokio::test]
async fn child() {
    use witty::{Answer, Cx, Module, Problem};
    use witty_api::module::{CommandRequest, SourceAnswer, SourceRequest};
    if std::env::var(witty_api::wire::env::PROCESS).is_err() {
        return;
    }
    async fn shows(_: Cx, _: SourceRequest) -> Result<SourceAnswer, Problem> {
        let item = json!({"id": "s", "kind": "view", "title": "A kept show"});
        Ok(SourceAnswer { items: vec![item.as_object().unwrap().clone().into_iter().collect()], ..Default::default() })
    }
    async fn record(_: Cx, _: CommandRequest) -> Result<Answer, Problem> {
        Ok(Answer::message("recorded", "success"))
    }
    // It sends a piece at once, and then nothing for as long as it is let.
    let feed = async || {
        let wait = async {
            tokio::time::sleep(Duration::from_secs(600)).await;
            Ok::<_, std::io::Error>("late")
        };
        use futures_util::StreamExt;
        Body::from_stream(futures_util::stream::iter([Ok("first")]).chain(futures_util::stream::once(wait)))
    };
    let routes = axum::Router::new()
        .route("/shows", get(async || "every show"))
        .route("/open", get(async || "open to all"))
        .route("/odd", get(async || "odd"))
        .route("/feed", get(feed))
        .route("/hls/{file}", get(async || "a piece"));
    let talk = |_, mut s: witty::Socket| async move {
        while let Some(witty::Message::Text(t)) = s.recv().await {
            s.send(witty::Message::Text(t)).await?;
        }
        Ok(())
    };
    let m = Module::new().routes(routes).source("shows", shows).source("calm", shows).command("record", record);
    let _ = m.socket("talk", talk).run().await;
}

/// A module with one switch, `dvr`, on everything about recordings, beside things that are for everyone.
fn module(dir: &std::path::Path) -> std::path::PathBuf {
    let op = |id: &str, auth: &str, more: Value| {
        let mut op = json!({"operationId": id, "x-witty-auth": auth, "responses": {"200": {"description": "It."}}});
        op.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        json!({ "get": op })
    };
    let file = json!([{"name": "file", "in": "path", "required": true, "schema": {"type": "string"}}]);
    let api = json!({"openapi": "3.1.0", "info": {"title": "T", "version": "1"}, "paths": {
        "/open": op("open", "user", json!({})),
        "/shows": op("shows", "user", json!({"x-witty-parental": "dvr"})),
        // A switch the module doesn't have: nobody can say it is on.
        "/odd": op("odd", "user", json!({"x-witty-parental": "nothing"})),
        "/feed": op("feed", "user", json!({"x-witty-parental": "dvr"})),
        "/hls/{file}": op("hls", "ticket", json!({"x-witty-parental": "dvr", "parameters": file})),
        "/talk": op("talk", "user", json!({"x-witty-socket": true, "x-witty-parental": "dvr"}))}});
    let list = |id: &str, source: &str| json!({"id": id, "component": "List", "props": {"title": id}, "source": {"type": source}});
    let send =
        json!({"label": "Send", "op": "tv:record", "upload": {"name": "file", "accept": ["text/plain"], "maxMb": 1}});
    let source = |t: &str| json!({"type": t, "label": t, "yields": ["view"], "cardStyle": "tile"});
    let mut kept = source("tv.shows");
    kept["parental"] = "dvr".into();
    let entry = |id: &str| json!({"id": id, "label": id, "icon": "tv", "type": "page", "page": id, "placement": {"web": "primary"}});
    let screens = json!({"sdui": witty_screens::VERSION, "module": "tv",
        "sources": [kept, source("tv.calm")],
        "commands": [{"op": "tv:record", "label": "Record", "parental": "dvr"}],
        "navigation": [entry("tv-guide"), entry("tv-recordings")],
        "routes": [{"pattern": "/tv/recordings", "page": "tv-recordings"}],
        "pages": [
            {"id": "tv-recordings", "kind": "custom", "title": "Recordings", "parental": "dvr", "sections": [list("mine", "tv.calm")]},
            {"id": "tv-guide", "kind": "custom", "title": "Guide", "sections": [list("calm", "tv.calm"), list("kept", "tv.shows"),
                {"id": "record", "component": "Button", "props": {"label": "Record", "op": "tv:record"}},
                {"id": "send", "component": "Button", "props": send}]}]});
    let manifest = package::manifest(
        "tv",
        &[],
        json!({"declares": {"parental": [{"id": "dvr", "label": "Recordings"}]},
            "ui": {"documents": ["screens.json"]}, "settings": "settings.json",
            "settingsPages": [{"id": "main", "title": "TV"}, {"id": "rec", "title": "Recordings", "parental": "dvr"}],
            "views": {"watch": {"root": "web", "title": "Watch", "fallback": false},
                "recorder": {"root": "web", "title": "Recorder", "fallback": false, "parental": "dvr"}},
            "extends": {"players": [{"mediaKinds": ["movie"], "view": "recorder"}, {"mediaKinds": ["episode"], "view": "watch"}],
                "readers": [{"formats": ["epub"], "view": "recorder"}]}}),
    );
    let settings = json!({"type": "object", "additionalProperties": false, "properties": {
        "size": {"type": "integer", "default": 1, "x-witty-scope": "person"},
        "keep": {"type": "integer", "default": 2, "x-witty-scope": "person", "x-witty-page": "rec"}}});
    let files = [
        ("api.json", api),
        ("screens.json", screens),
        ("settings.json", settings),
        ("web/index.html", json!("a page")),
    ];
    package::package(dir, &manifest, &files)
}

/// The server as modules ask it. Here they only ask who someone is, with their limits as they are now.
struct People(wms_core::Core);

fn not_here() -> witty_api::Problem {
    witty_api::Problem::not_answered("anything but a person")
}

impl wms_modules::Server for People {
    fn person(&self, id: i64) -> Answer<'_, witty_api::module::Person> {
        Box::pin(async move {
            let (account, limits) = self.0.account_for_server(id).await.map_err(|_| not_here())?;
            Ok(wms_http::module_person(&account, &limits))
        })
    }

    fn libraries(&self, _: Option<i64>) -> Answer<'_, Vec<host::Library>> {
        Box::pin(async { Err(not_here()) })
    }

    fn users(&self) -> Answer<'_, Vec<host::User>> {
        Box::pin(async { Err(not_here()) })
    }

    fn info(&self) -> Answer<'_, host::ServerInfo> {
        Box::pin(async { Err(not_here()) })
    }

    fn items_allowed(&self, _: i64, _: Vec<String>) -> Answer<'_, Vec<bool>> {
        Box::pin(async { Err(not_here()) })
    }

    fn ratings_allowed(&self, _: i64, _: Vec<host::RatingValue>) -> Answer<'_, Vec<bool>> {
        Box::pin(async { Err(not_here()) })
    }

    fn unrated_allowed(&self, _: i64, _: host::PlayStartKind) -> Answer<'_, bool> {
        Box::pin(async { Err(not_here()) })
    }

    fn channel_allowed(&self, _: i64, _: wms_modules::ChannelKind) -> Answer<'_, bool> {
        Box::pin(async { Err(not_here()) })
    }

    fn time_left(&self, _: i64) -> Answer<'_, ()> {
        Box::pin(async { Err(not_here()) })
    }

    fn library_folders(&self) -> Answer<'_, Vec<wms_modules::LibraryFolders>> {
        Box::pin(async { Err(not_here()) })
    }

    fn play(&self, _: i64, _: host::PlayStartKind) -> Answer<'_, Arc<dyn wms_modules::Play>> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_access(&self, _: i64) -> Answer<'_, host::StatsAccess> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_catalog(&self, _: bool) -> Answer<'_, host::StatsCatalog> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_now(&self, _: bool, _: Vec<String>) -> Answer<'_, host::StatsNow> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_history(&self, _: String, _: Vec<String>) -> Answer<'_, host::StatsHistory> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_drives(&self) -> Answer<'_, host::StatsDrives> {
        Box::pin(async { Err(not_here()) })
    }

    fn stats_report(&self, _: i64, _: bool) -> Answer<'_, host::StatsReport> {
        Box::pin(async { Err(not_here()) })
    }

    fn playing(&self) -> usize {
        0
    }

    fn activity(&self, _: &str, _: &str, _: Option<host::ActivityPut>) {}

    fn activity_failed(&self, _: &str, _: &str, _: &str) {}
}

struct Home {
    server: Server,
    owner: Client<Wire>,
    sam: Client<Wire>,
    sam_id: String,
    /// Sam's sign-in, for what the client has no call for.
    token: String,
    _dir: tempfile::TempDir,
}

impl Home {
    async fn new() -> Home {
        let exe = std::env::current_exe().unwrap().to_string_lossy().into_owned();
        let server = Server::start_running([&exe, "--exact", "child", "--nocapture"].map(Into::into).to_vec()).await;
        let owner = server.owner().await;
        let new =
            NewAccount { name: "sam".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
        let sam_id = owner.create_account(&new).await.unwrap().id;
        let dir = tempfile::tempdir().unwrap();
        let by = wms_modules::Actor::default();
        server.modules.install_trusted(&module(dir.path()), &by).await.unwrap();
        server.modules.set("tv", true, vec![], &by).await.unwrap();
        let (sam, token) = (server.sign_in("sam").await, server.token("sam").await.expose().to_owned());
        Home { server, owner, sam, sam_id, token, _dir: dir }
    }

    async fn turn(&self, off: bool) {
        let switches = vec![ModuleSwitchChoice { id: "tv.dvr".into(), off }];
        self.owner.set_module_switches(&self.sam_id, &ModuleSwitchesChange { switches }).await.unwrap();
    }

    async fn get(&self, path: &str) -> (u16, String) {
        let (status, _, body) = self.server.raw("GET", path, Some(&self.token), None).await;
        (status.as_u16(), body)
    }

    async fn post(&self, path: &str, body: &str) -> (u16, String) {
        let (status, _, body) =
            self.server.raw("POST", path, Some(&self.token), Some(("application/json", body))).await;
        (status.as_u16(), body)
    }

    async fn page(&self, id: &str) -> (u16, String) {
        self.post(&format!("/api/v2/screens/{id}"), WEB).await
    }

    async fn record(&self) -> (u16, String) {
        self.post("/api/v2/commands/tv:record", r#"{"screen":"tv-guide","params":{}}"#).await
    }

    async fn send_file(&self) -> u16 {
        let path = "/api/v2/uploads?action=tv-guide%2Ffile";
        self.server.raw("POST", path, Some(&self.token), Some(("text/plain", "a file"))).await.0.as_u16()
    }

    async fn sign(&self, view: &str, kind: ViewSignKind, path: Option<&str>) -> Result<String, Error> {
        let ask = ViewSignRequest { kind, path: path.map(Into::into), item: None, picture: None, width: None };
        Ok(self.sam.sign_view_address("tv", view, &ask).await?.url.expose().to_owned())
    }

    /// What a frame, which has no session, gets at an address.
    async fn framed(&self, url: &str) -> StatusCode {
        let host = self.server.address.to_string();
        let ask = Request::get(url).header(header::ORIGIN, "null").header(header::HOST, host);
        self.server.wire().open(ask.body(Bytes::new()).unwrap()).await.unwrap().status()
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result.unwrap_err() {
        Error::Problem(problem) => problem.code,
        other => panic!("not a problem: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_route_that_is_off_says_so_before_the_module_is_asked() {
    let home = Home::new().await;
    assert_eq!(home.get("/api/v2/modules/tv/shows").await, (200, "every show".into()));
    let (status, body) = home.get("/api/v2/modules/tv/odd").await;
    assert!(status == 403 && body.contains("WM2012"), "a switch nobody declares is off: {status} {body}");
    home.turn(true).await;
    let (status, body) = home.get("/api/v2/modules/tv/shows").await;
    assert!(status == 403 && body.contains("WM2012"), "{status} {body}");
    assert_eq!(home.get("/api/v2/modules/tv/open").await.0, 200, "what has no switch stays");

    // A ticket made for Sam, used by a device without a sign-in, and one made for nobody.
    home.server.modules.set_server(Arc::new(People(home.server.core.clone()))).unwrap();
    let host = home.server.modules.host_client("tv", None).unwrap();
    let made = async |person: Option<String>| {
        let ask = witty_api::host::TicketRequest { path: "/hls/".into(), ttl: 60, person };
        host.create_ticket(&ask).await.unwrap().query
    };
    let (sams, nobodys) = (made(Some(home.sam_id.clone())).await, made(None).await);
    let used = async |query: &str| {
        let ask = Ask::get(format!("/hls/x?{query}")).body(Body::empty()).unwrap();
        home.server.modules.request("tv", None, None, ask).await.map(|a| a.status().as_u16()).map_err(|p| p.code)
    };
    assert_eq!(used(&sams).await, Err("WM2012".into()));
    assert_eq!(used(&nobodys).await, Ok(200), "a call with nobody behind it isn't guarded");
    home.turn(false).await;
    assert_eq!(used(&sams).await, Ok(200));
    // It goes by what is off now, not by what was when it was made.
    home.turn(true).await;
    assert_eq!(used(&sams).await, Err("WM2012".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_an_entry_and_a_section_that_are_off_are_nowhere() {
    let home = Home::new().await;
    let menu = async || home.post("/api/v2/menu", WEB).await.1;
    assert_eq!(home.page("tv-recordings").await.0, 200);
    assert!(menu().await.contains("tv-recordings"));
    assert!(home.page("tv-guide").await.1.contains(r#""id":"kept""#));
    home.turn(true).await;
    let (off, never) = (home.page("tv-recordings").await, home.page("tv-nothing").await);
    assert_eq!(off.0, 404, "{}", off.1);
    assert_eq!(off.1.replace("tv-recordings", "tv-nothing"), never.1, "as one that was never there");
    let menu = menu().await;
    assert!(!menu.contains("tv-recordings") && menu.contains("tv-guide"), "{menu}");
    let (status, guide) = home.page("tv-guide").await;
    assert_eq!(status, 200, "{guide}");
    assert!(guide.contains(r#""id":"calm""#), "{guide}");
    assert!(!guide.contains(r#""id":"kept""#) && !guide.contains("tv:record"), "{guide}");
    // The source itself, however a section came to ask for it: nothing, and the module isn't asked.
    let sam = home.server.core.viewer(&home.token).await.unwrap().unwrap();
    let who = wms_modules::Asker {
        person: wms_http::module_person(&sam.account, &sam.limits),
        came: Some(1).into(),
        locale: String::new(),
    };
    for (source, rows) in [("shows", 0), ("nothing", 0), ("calm", 1)] {
        let found = home.server.modules.source("tv", source, &who, Default::default(), (0, 5)).await.unwrap();
        assert_eq!(found.items.len(), rows, "{source}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_command_and_the_file_for_it_are_refused_on_a_page_from_before() {
    let home = Home::new().await;
    assert_eq!(home.page("tv-guide").await.0, 200);
    assert_eq!((home.record().await.0, home.send_file().await), (200, 201));
    // The page was offered while it was on, and is still open.
    home.turn(true).await;
    let (status, body) = home.record().await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(home.send_file().await, 404, "refused before the file is taken");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_view_that_is_off_is_in_no_list_and_its_addresses_stop() {
    let home = Home::new().await;
    let names = async || {
        let m = home.sam.list_views().await.unwrap().modules.remove(0);
        (m.views.into_iter().map(|v| v.name).collect::<Vec<_>>(), m.players.len(), m.readers.len())
    };
    assert_eq!(names().await, (vec!["recorder".into(), "watch".into()], 2, 1));
    let files = home.sign("recorder", ViewSignKind::Files, None).await.unwrap();
    let media = home.sign("watch", ViewSignKind::Media, Some("/shows")).await.unwrap();
    let late = home.sign("watch", ViewSignKind::Socket, Some("/talk")).await.unwrap();
    assert_eq!((home.framed(&files).await, home.framed(&media).await), (StatusCode::OK, StatusCode::OK));

    home.turn(true).await;
    assert_eq!(names().await, (vec!["watch".into()], 1, 0), "its player and its reader go with it");
    let never = code(home.sign("nothing", ViewSignKind::Files, None).await);
    assert_eq!(code(home.sign("recorder", ViewSignKind::Files, None).await), never);
    for (kind, path) in [(ViewSignKind::Media, "/shows"), (ViewSignKind::Socket, "/talk")] {
        assert_eq!(code(home.sign("watch", kind, Some(path)).await), "WM2012", "{path}");
    }
    // Signed while it was on, used now.
    assert_eq!(home.framed(&files).await, StatusCode::NOT_FOUND);
    assert_eq!(home.framed(&media).await, StatusCode::FORBIDDEN);
    let ws = |url: &str| tokio_tungstenite::connect_async(format!("ws://{}{url}", home.server.address));
    assert!(ws(&late).await.is_err());
    assert_eq!(home.framed(&home.sign("watch", ViewSignKind::Files, None).await.unwrap()).await, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn what_is_open_already_ends_when_its_switch_goes_off() {
    use futures_util::StreamExt;
    let home = Home::new().await;
    let url = home.sign("watch", ViewSignKind::Socket, Some("/talk")).await.unwrap();
    let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{}{url}", home.server.address)).await.unwrap();
    let ask = Request::get("/api/v2/modules/tv/feed").header(header::AUTHORIZATION, format!("Bearer {}", home.token));
    let mut feed = home.server.wire().open(ask.body(Bytes::new()).unwrap()).await.unwrap().into_body();
    assert_eq!(feed.frame().await.unwrap().unwrap().into_data().unwrap(), "first");
    home.turn(true).await;
    let within = Duration::from_secs(10);
    let closed = async { while let Some(Ok(_)) = socket.next().await {} };
    tokio::time::timeout(within, closed).await.expect("the socket stayed open");
    let rest = tokio::time::timeout(within, feed.frame()).await.expect("the stream went on");
    assert!(!matches!(rest, Some(Ok(_))), "cut, not finished with more");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_settings_page_that_is_off_shows_and_takes_nothing() {
    let home = Home::new().await;
    let sheet = async || {
        let ask = GetModuleSettingsQuery { scope: ModuleSettingsScope::Person };
        home.sam.get_module_settings("tv", &ask).await.unwrap()
    };
    assert!(sheet().await.values.contains_key("keep"));
    home.turn(true).await;
    let now = sheet().await;
    assert!(now.values.contains_key("size") && !now.values.contains_key("keep"), "{now:?}");
    assert!(!json!(now.page).to_string().contains("Recordings"), "{now:?}");
    let by = wms_modules::Actor::default();
    let sam = home.server.core.viewer(&home.token).await.unwrap().unwrap();
    let person = wms_http::module_person(&sam.account, &sam.limits);
    let change = async |name: &str| {
        let values = [(name.to_owned(), json!(5))].into();
        home.server.modules.change_sheet("tv", Some(sam.account.id), values, by.clone(), &person).await
    };
    assert_eq!(change("keep").await.unwrap_err().code, change("nothing").await.unwrap_err().code);
    assert!(change("size").await.is_ok());
}
