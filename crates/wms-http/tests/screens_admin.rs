// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What an administrator sets about pages, the menu and looks, and what that does for everyone else. Each test names
//! its row of docs/plans/parity/layouts.md.

#![allow(clippy::unwrap_used)]

mod support;

use serde_json::{Value, json};
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::types::{LibraryInput, LibraryKind, LimitFeature, Limits, NewAccount, Role, SettingsChange};

/// A server with its owner, an adult and a child, and what each sends to be known.
struct House {
    server: Server,
    owner: String,
    adult: String,
    kid: String,
}

async fn house() -> House {
    let server = Server::start().await;
    let owner = server.owner().await;
    for (name, role) in [("adult", Role::Adult), ("kid", Role::Kids)] {
        let account = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        owner.create_account(&account).await.unwrap();
    }
    let bearer = async |name: &str| format!("Bearer {}", server.token(name).await.expose());
    let (owner, adult, kid) = (bearer("owner").await, bearer("adult").await, bearer("kid").await);
    House { server, owner, adult, kid }
}

impl House {
    /// One request: its status and its JSON (null when it has none).
    async fn ask(&self, who: &str, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
        ask(&self.server, who, method, path, body).await
    }

    /// The answer of a request that has to succeed.
    async fn get(&self, who: &str, path: &str) -> Value {
        let (status, said) = self.ask(who, "GET", path, None).await;
        assert_eq!(status, 200, "GET {path}: {said}");
        said
    }

    async fn put(&self, who: &str, path: &str, body: Value) {
        let (status, said) = self.ask(who, "PUT", path, Some(&body)).await;
        assert!(matches!(status, 200 | 204), "PUT {path}: {status} {said}");
    }

    async fn delete(&self, who: &str, path: &str) {
        let (status, said) = self.ask(who, "DELETE", path, None).await;
        assert_eq!(status, 204, "DELETE {path}: {said}");
    }

    /// A page as this person is shown it on this kind of device.
    async fn page(&self, who: &str, id: &str, device: &str) -> Value {
        let (status, said) = self.ask(who, "POST", &format!("/api/v2/screens/{id}"), Some(&asking(device))).await;
        assert_eq!(status, 200, "{id}: {said}");
        said
    }

    async fn menu(&self, who: &str, device: &str) -> Value {
        let (status, said) = self.ask(who, "POST", "/api/v2/menu", Some(&asking(device))).await;
        assert_eq!(status, 200, "{said}");
        said
    }

    async fn stored(&self, page: &str) -> Value {
        self.get(&self.owner, &format!("/api/v2/admin/screens/{page}")).await
    }

    /// Saves a page or the menu as an editor does: from what's there now. Gives the version's number.
    async fn save(&self, page: &str, document: &Value, publish: bool) -> i64 {
        let path = format!("/api/v2/admin/screens/{page}");
        let (status, now) = self.ask(&self.owner, "GET", &path, None).await;
        let mut body = json!({"document": document, "publish": publish});
        if status == 200 {
            body["revision"] = now["revision"].clone();
        }
        let (status, said) = self.ask(&self.owner, "PUT", &path, Some(&body)).await;
        assert_eq!(status, 200, "{page}: {said}");
        said["version"].as_i64().unwrap()
    }

    async fn films(&self) -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        let films = LibraryInput {
            name: "Films".into(),
            kind: LibraryKind::Movies,
            folders: vec![folder.path().to_str().unwrap().to_owned()],
        };
        self.server.sign_in("owner").await.create_library(&films).await.unwrap();
        folder
    }
}

async fn ask(server: &Server, who: &str, method: &str, path: &str, body: Option<&Value>) -> (u16, Value) {
    let mut headers = Vec::new();
    if !who.is_empty() {
        headers.push(("authorization", who));
    }
    if body.is_some() {
        headers.push(("content-type", "application/json"));
    }
    let text = body.map(Value::to_string).unwrap_or_default();
    let (status, _, bytes) = server.bytes(method, path, None, &headers, text.into()).await;
    (status.as_u16(), serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn asking(device: &str) -> Value {
    let (platform, width, height) = match device {
        "tv" => ("tvos", 1920, 1080),
        "phone" => ("ios", 390, 844),
        "tablet" => ("ios", 1024, 768),
        "desktop" => ("desktop", 1440, 900),
        _ => ("web", 1280, 800),
    };
    json!({"platform": platform, "formFactor": device, "width": width, "height": height, "scalePercent": 100,
           "locale": "en-GB"})
}

/// The `id`s of a list of objects.
fn ids(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap()).collect()
}

/// Each menu entry and where it sits.
fn placed(menu: &Value) -> Vec<(String, String)> {
    let text = |v: &Value| v.as_str().unwrap().to_owned();
    menu["items"].as_array().unwrap().iter().map(|e| (text(&e["id"]), text(&e["placement"]))).collect()
}

/// A page of one's own, made of one line of text.
fn custom(id: &str, title: &str) -> Value {
    json!({"id": id, "kind": "custom", "title": title,
           "sections": [{"id": "hello", "component": "Text", "props": {"text": title}}]})
}

fn without(menu: &Value, id: &str) -> Value {
    let mut menu = menu.clone();
    menu["items"].as_array_mut().unwrap().retain(|e| e["id"] != id);
    menu
}

/// LAY-044: every app is told the server's name part by part, and the theme's accent for its own name.
#[tokio::test]
async fn lay_044_the_server_name_and_brand_accent_reach_every_app() {
    let house = house().await;
    let info = house.get("", "/api/v2/server").await;
    let parts: Vec<&str> = info["nameParts"].as_array().unwrap().iter().map(|p| p["text"].as_str().unwrap()).collect();
    assert_eq!(parts.concat(), info["name"].as_str().unwrap_or("WittyMediaServer"), "{info}");
    assert!(info["nameParts"][0]["color"]["kind"].is_string(), "{info}");
    for who in [&house.owner, &house.kid] {
        let theme = house.get(who, "/api/v2/theme").await;
        assert!(theme["tokens"]["brandAccent"].as_str().unwrap().starts_with('#'), "{theme}");
    }
    assert_eq!(house.ask("", "GET", "/api/v2/theme", None).await.0, 401);
}

/// LAY-073: where an administrator puts a look's regions is where everyone with that look has them.
#[tokio::test]
async fn lay_073_placements_for_everyone_reach_other_accounts() {
    let house = house().await;
    let now = house.get(&house.adult, "/api/v2/placements?formFactor=web").await;
    let look = now["look"].as_str().unwrap().to_owned();
    let regions = now["regions"].as_array().unwrap();
    let free = |r: &&Value| {
        r["positions"]
            .as_array()
            .is_some_and(|p| p.iter().any(|p| *p != now["placements"][r["id"].as_str().unwrap()]["position"]))
            && r["locked"] != true
    };
    let region = regions.iter().find(free).unwrap();
    let id = region["id"].as_str().unwrap();
    let before = now["placements"][id]["position"].clone();
    let position = region["positions"].as_array().unwrap().iter().find(|p| **p != before).unwrap().clone();
    let path = format!("/api/v2/placements?for=everyone&look={look}");
    let change = json!({"placements": {id: {"position": position}}});
    assert_eq!(house.ask(&house.adult, "PUT", &path, Some(&change)).await.0, 403);
    house.put(&house.owner, &path, change).await;

    let seen = house.get(&house.adult, "/api/v2/placements?formFactor=web").await;
    assert_eq!(seen["placements"][id]["position"], position, "{seen}");
    assert_eq!(seen["own"], json!({}), "it isn't the adult's own");
    // The look's other regions stay where the look put them.
    let others = |v: &Value| {
        let mut m = v["placements"].as_object().unwrap().clone();
        m.remove(id);
        m
    };
    assert_eq!(others(&seen), others(&now));
    assert_eq!(house.menu(&house.adult, "web").await["shell"]["placements"][id]["position"], position);
    assert_eq!(house.ask(&house.adult, "DELETE", &path, None).await.0, 403);
    house.delete(&house.owner, &path).await;
    let back = house.get(&house.adult, "/api/v2/placements?formFactor=web").await;
    assert_eq!(back["placements"], now["placements"]);
}

/// LAY-087: an administrator says which look each kind of device starts with, and which may be chosen.
#[tokio::test]
async fn lay_087_the_looks_devices_start_with_and_may_choose() {
    let house = house().await;
    let looks = house.get(&house.adult, "/api/v2/looks").await;
    let all: Vec<&str> = ids(&looks["looks"]);
    let (first, second, third) = (all[1], all[2], all[3]);
    let policy = json!({"default": {"tv": first, "web": second}, "allowed": [first, second], "profileThemes": true});
    let path = "/api/v2/admin/look-policy";
    assert_eq!(house.ask(&house.adult, "GET", path, None).await.0, 403);
    assert_eq!(house.ask(&house.adult, "PUT", path, Some(&policy)).await.0, 403);
    house.put(&house.owner, path, policy.clone()).await;
    let kept = house.get(&house.owner, path).await;
    assert_eq!(
        (&kept["default"], &kept["allowed"], &kept["profileThemes"]),
        (&policy["default"], &policy["allowed"], &json!(true)),
        "{kept}"
    );

    assert_eq!(house.menu(&house.adult, "tv").await["shell"]["experience"], first);
    assert_eq!(house.menu(&house.adult, "web").await["shell"]["experience"], second);
    let looks = house.get(&house.adult, "/api/v2/looks").await;
    for l in looks["looks"].as_array().unwrap() {
        assert_eq!(l["allowed"], l["id"] == first || l["id"] == second, "{l}");
    }
    let choose = |look: &str, whose: &str| json!({"look": look, "for": whose});
    let current = "/api/v2/looks/current";
    for (who, whose) in [(&house.adult, "me"), (&house.owner, "everyone")] {
        let (status, said) = house.ask(who, "PUT", current, Some(&choose(third, whose))).await;
        assert_eq!(status, 422, "{said}");
    }
    house.put(&house.adult, current, choose(first, "me")).await;
    assert_eq!(house.menu(&house.adult, "web").await["shell"]["experience"], first);

    // A choice made before the look was taken off the list is passed over.
    house.put(&house.owner, path, json!({"default": {"web": second}, "allowed": [second]})).await;
    assert_eq!(house.menu(&house.adult, "web").await["shell"]["experience"], second);

    let wrong = json!({"default": {"web": third}, "allowed": [second]});
    let (status, said) = house.ask(&house.owner, "PUT", path, Some(&wrong)).await;
    assert_eq!(status, 422, "a look started with has to be allowed: {said}");
    let unknown = json!({"allowed": ["no-such-look"]});
    assert_eq!(house.ask(&house.owner, "PUT", path, Some(&unknown)).await.0, 422);
}

/// LAY-088: a look, a theme or both required of everyone, of children or of one profile; the most specific wins.
#[tokio::test]
async fn lay_088_a_required_look_is_the_only_one_and_says_who_required_it() {
    let house = house().await;
    let looks = house.get(&house.adult, "/api/v2/looks").await;
    let all: Vec<&str> = ids(&looks["looks"]);
    let (every, child, own, other) = (all[1], all[2], all[3], all[4]);
    let adult_id = house.get(&house.adult, "/api/v2/me").await["id"].as_str().unwrap().to_owned();
    let current = "/api/v2/looks/current";
    house.put(&house.adult, current, json!({"look": other, "for": "me"})).await;

    let path = "/api/v2/admin/look-policy";
    let policy =
        json!({"required": {"everyone": {"experience": every}, "kids": {"experience": child, "theme": "paper"}}});
    house.put(&house.owner, path, policy).await;
    let shown = async |who: &str| house.menu(who, "web").await["shell"]["experience"].as_str().unwrap().to_owned();
    assert_eq!(shown(&house.adult).await, every);
    assert_eq!(shown(&house.kid).await, child);
    assert_eq!(house.get(&house.kid, "/api/v2/theme").await["id"], "paper");
    assert_ne!(house.get(&house.adult, "/api/v2/theme").await["id"], "paper");

    let told = house.get(&house.kid, "/api/v2/looks").await;
    assert_eq!(
        (&told["requiredLook"]["value"], &told["requiredLook"]["scope"], &told["requiredLook"]["by"]),
        (&json!(child), &json!("kids"), &json!("owner")),
        "{told}"
    );
    assert_eq!(told["requiredTheme"]["value"], "paper");
    assert!(told["requiredLook"]["at"].as_str().unwrap().ends_with('Z'));
    for l in told["looks"].as_array().unwrap() {
        assert_eq!(l["allowed"], l["id"] == child, "{l}");
    }
    let (status, said) = house.ask(&house.kid, "PUT", current, Some(&json!({"look": own, "for": "me"}))).await;
    assert_eq!(status, 409, "{said}");

    // One profile's own requirement wins over everyone's.
    let policy = json!({"required": {"everyone": {"experience": every}, "profiles": {adult_id: {"experience": own}}}});
    house.put(&house.owner, path, policy).await;
    assert_eq!(shown(&house.adult).await, own);
    assert_eq!(shown(&house.kid).await, every);
    assert_eq!(house.get(&house.adult, "/api/v2/looks").await["requiredLook"]["scope"], "profile");

    // Lifted, a person's own choice is back.
    house.put(&house.owner, path, json!({})).await;
    assert_eq!(shown(&house.adult).await, other);

    for wrong in [
        json!({"required": {"everyone": {"experience": "no-such-look"}}}),
        json!({"required": {"everyone": {"theme": "no-such-theme"}}}),
        json!({"required": {"profiles": {"someone": {"experience": every}}}}),
    ] {
        let (status, said) = house.ask(&house.owner, "PUT", path, Some(&wrong)).await;
        assert_eq!(status, 422, "{wrong}: {said}");
    }
    let mine = json!({"required": {"everyone": {"experience": every}}});
    assert_eq!(house.ask(&house.adult, "PUT", path, Some(&mine)).await.0, 403);
}

/// LAY-088: each person is an adult, a kid or a guest. Their own requirement wins over their kind's, and that over
/// everyone's.
#[tokio::test]
async fn lay_088_each_kind_of_person_gets_what_is_required_of_it() {
    let house = house().await;
    let account =
        NewAccount { name: "guest".into(), password: Some(PASSWORD.into_secret()), role: Role::Guest, picture: None };
    house.server.sign_in("owner").await.create_account(&account).await.unwrap();
    let guest = format!("Bearer {}", house.server.token("guest").await.expose());

    let looks = house.get(&house.adult, "/api/v2/looks").await;
    let all: Vec<&str> = ids(&looks["looks"]);
    let (every, grown, child, visitor, own) = (all[0], all[1], all[2], all[3], all[4]);
    let adult_id = house.get(&house.adult, "/api/v2/me").await["id"].as_str().unwrap().to_owned();
    let path = "/api/v2/admin/look-policy";
    let wants = async |who: &str, look: &str, scope: &str| {
        assert_eq!(house.menu(who, "web").await["shell"]["experience"], look, "{scope}");
        let told = house.get(who, "/api/v2/looks").await;
        assert_eq!(
            (&told["requiredLook"]["value"], &told["requiredLook"]["scope"]),
            (&json!(look), &json!(scope)),
            "{told}"
        );
    };
    let rule = |look: &str| json!({"experience": look});

    let mut required = json!({
        "everyone": rule(every), "adults": rule(grown), "kids": rule(child), "guests": rule(visitor)
    });
    house.put(&house.owner, path, json!({"required": required})).await;
    wants(&house.adult, grown, "adults").await;
    wants(&house.owner, grown, "adults").await;
    wants(&house.kid, child, "kids").await;
    wants(&guest, visitor, "guests").await;
    let kept = house.get(&house.owner, path).await;
    assert_eq!(
        (&kept["required"]["adults"]["by"], &kept["required"]["guests"]["by"]),
        (&json!("owner"), &json!("owner"))
    );

    // One profile's own wins over its kind's. A kind with no rule gets everyone's, never another kind's.
    required["profiles"] = json!({ adult_id: rule(own) });
    let left = required.as_object_mut().unwrap();
    left.remove("kids");
    left.remove("guests");
    house.put(&house.owner, path, json!({"required": required})).await;
    wants(&house.adult, own, "profile").await;
    wants(&house.owner, grown, "adults").await;
    wants(&house.kid, every, "everyone").await;
    wants(&guest, every, "everyone").await;

    for wrong in [
        json!({"required": {"grownups": rule(every)}}),
        json!({"required": {"adults": {"look": every}}}),
        json!({"required": {"profiles": {"1": {"look": every}}}}),
        json!({"required": {"guests": rule("no-such-look")}}),
    ] {
        let (status, said) = house.ask(&house.owner, "PUT", path, Some(&wrong)).await;
        assert!(matches!(status, 400 | 422), "{wrong}: {status} {said}");
    }
    let mine = json!({"required": {"adults": rule(every), "guests": rule(every)}});
    for who in [&house.adult, &house.kid, &guest] {
        assert_eq!(house.ask(who, "PUT", path, Some(&mine)).await.0, 403);
    }
}

/// LAY-102: with personalisation off everyone sees pages as authored, and what a profile arranged comes back with it.
#[tokio::test]
async fn lay_102_personalisation_can_be_switched_off_for_the_server() {
    let house = house().await;
    let page = "/api/v2/screens/home/personal?for=me";
    let menu = "/api/v2/menu/personal?for=me";
    house.put(&house.adult, page, json!({"personal": {"density": "compact"}})).await;
    house.put(&house.adult, menu, json!({"personal": {"hidden": ["search"]}})).await;
    let arranged = async || {
        let home = house.page(&house.adult, "home", "web").await;
        let nav = house.menu(&house.adult, "web").await;
        (home["root"]["props"]["density"] == "compact", ids(&nav["items"]).contains(&"search"), home, nav)
    };
    let (compact, search, ..) = arranged().await;
    assert!(compact && !search);

    let owner = house.server.sign_in("owner").await;
    let off = SettingsChange { page_personalisation: Some(false), ..Default::default() };
    assert!(house.server.sign_in("adult").await.change_settings(&off).await.is_err(), "only an administrator");
    assert!(!owner.change_settings(&off).await.unwrap().page_personalisation);
    let (compact, search, home, nav) = arranged().await;
    assert!(!compact && search, "as authored");
    assert_ne!(home["personal"]["editable"], true, "{home}");
    assert!(nav["personal"].is_null(), "{nav}");
    let save = json!({"personal": {"density": "spacious"}});
    assert_eq!(house.ask(&house.adult, "PUT", page, Some(&save)).await.0, 409);
    assert_eq!(house.ask(&house.adult, "PUT", menu, Some(&json!({"personal": {}}))).await.0, 409);
    let everyones = "/api/v2/screens/home/personal?for=everyone";
    house.put(&house.owner, everyones, json!({"personal": {"density": "spacious"}})).await;
    let home = house.page(&house.adult, "home", "web").await;
    assert_eq!(home["root"]["props"]["density"], "spacious", "what an administrator arranged for everyone stays");

    let on = SettingsChange { page_personalisation: Some(true), ..Default::default() };
    owner.change_settings(&on).await.unwrap();
    let (compact, search, ..) = arranged().await;
    assert!(compact && !search, "kept for when it's back on");
}

/// LAY-113: the menu as it ships, and where each entry sits on each kind of device.
#[tokio::test]
async fn lay_113_the_built_in_menu_is_placed_for_each_kind_of_device() {
    let house = house().await;
    let _films = house.films().await;
    let library = house.get(&house.owner, "/api/v2/libraries").await;
    let films = format!("lib-{}", library["libraries"][0]["id"].as_str().unwrap());
    let expect = |list: &[(&str, &str)]| -> Vec<(String, String)> {
        list.iter().map(|(a, b)| ((*a).replace("films", &films), (*b).to_owned())).collect()
    };
    let desktop = [
        ("home", "primary"),
        ("search", "end"),
        ("films", "primary"),
        ("collections", "primary"),
        ("you", "end"),
        ("settings", "end"),
    ];
    for device in ["desktop", "web"] {
        assert_eq!(placed(&house.menu(&house.adult, device).await), expect(&desktop), "{device}");
    }
    let tablet = [
        ("home", "primary"),
        ("search", "primary"),
        ("films", "primary"),
        ("collections", "primary"),
        ("you", "end"),
        ("settings", "end"),
    ];
    assert_eq!(placed(&house.menu(&house.adult, "tablet").await), expect(&tablet));
    let phone = [
        ("home", "primary"),
        ("search", "primary"),
        ("films", "more"),
        ("collections", "more"),
        ("you", "primary"),
        ("settings", "more"),
        ("sign-out", "more"),
    ];
    assert_eq!(placed(&house.menu(&house.adult, "phone").await), expect(&phone));
    let tv = [
        ("home", "primary"),
        ("search", "primary"),
        ("films", "primary"),
        ("collections", "more"),
        ("you", "end"),
        ("settings", "end"),
    ];
    assert_eq!(placed(&house.menu(&house.adult, "tv").await), expect(&tv));
}

/// LAY-114: an administrator's page with a built-in page's ID takes its place, and removing it brings that back.
#[tokio::test]
async fn lay_114_a_built_in_page_is_replaced_by_one_of_its_kind() {
    let house = house().await;
    let shipped = house.page(&house.adult, "home", "web").await;
    let mut mine = house.stored("home").await["builtIn"].clone();
    mine["sections"] = json!([{"id": "hello", "component": "Text", "props": {"text": "Our own front door"}}]);
    let body = json!({"document": mine, "publish": true});
    assert_eq!(house.ask(&house.adult, "PUT", "/api/v2/admin/screens/home", Some(&body)).await.0, 403);
    house.save("home", &mine, true).await;
    let now = house.page(&house.adult, "home", "web").await;
    assert!(now.to_string().contains("Our own front door"), "{now}");
    assert_eq!(now["meta"]["source"], "config", "{now}");

    let other = custom("home", "Not a home page");
    let revision = house.stored("home").await["revision"].clone();
    let body = json!({"document": other, "publish": true, "revision": revision});
    let (status, said) = house.ask(&house.owner, "PUT", "/api/v2/admin/screens/home", Some(&body)).await;
    assert_eq!(status, 422, "{said}");
    assert!(said.to_string().contains("/document/kind"), "{said}");

    assert_eq!(house.ask(&house.adult, "DELETE", "/api/v2/admin/screens/home", None).await.0, 403);
    house.delete(&house.owner, "/api/v2/admin/screens/home").await;
    let back = house.page(&house.adult, "home", "web").await;
    assert_eq!(back["meta"]["source"], "builtin");
    assert!(!back.to_string().contains("Our own front door") && back["page"] == shipped["page"]);
}

/// LAY-117: the ready-made pages and sections are listed, and one is put on a page.
#[tokio::test]
async fn lay_117_presets_are_listed_and_applied() {
    let house = house().await;
    let list = house.get(&house.owner, "/api/v2/admin/screen-presets").await;
    assert!(ids(&list["presets"]).contains(&"greeting") && ids(&list["presets"]).contains(&"home-minimal"));
    let body = json!({"page": "home", "publish": true});
    let apply = "/api/v2/admin/screen-presets/greeting/apply";
    assert_eq!(house.ask(&house.adult, "GET", "/api/v2/admin/screen-presets", None).await.0, 403);
    assert_eq!(house.ask(&house.adult, "POST", apply, Some(&body)).await.0, 403);
    let built = house.stored("home").await["builtIn"].clone();
    for _ in 0..2 {
        let (status, said) = house.ask(&house.owner, "POST", apply, Some(&body)).await;
        assert_eq!(status, 200, "{said}");
    }
    let now = house.stored("home").await["inUse"].clone();
    let sections = ids(&now["sections"]);
    assert_eq!(sections.len(), ids(&built["sections"]).len() + 2);
    assert_eq!(&sections[sections.len() - 2..], ["hello", "hello-2"]);
    assert!(house.page(&house.adult, "home", "web").await.to_string().contains(", adult"), "the greeting");

    let whole = "/api/v2/admin/screen-presets/home-minimal/apply";
    assert_eq!(house.ask(&house.owner, "POST", whole, Some(&body)).await.0, 200);
    let replaced = house.stored("home").await["inUse"].clone();
    assert!(!ids(&replaced["sections"]).contains(&"hello-2"), "a page preset takes the page's place: {replaced}");
    assert_ne!(replaced["sections"], now["sections"]);
}

/// LAY-147: a profile hides and orders entries of its own menu, and puts it back.
#[tokio::test]
async fn lay_147_a_profile_arranges_its_own_menu() {
    let house = house().await;
    let path = "/api/v2/menu/personal?for=me";
    let shipped = placed(&house.menu(&house.adult, "web").await);
    let change = json!({"personal": {"hidden": ["search"], "order": ["collections", "home"]}});
    house.put(&house.adult, path, change.clone()).await;
    let mine = house.menu(&house.adult, "web").await;
    assert_eq!(ids(&mine["items"])[..2], ["collections", "home"]);
    assert!(!ids(&mine["items"]).contains(&"search"));
    let listed = mine["personal"]["sections"].as_array().unwrap();
    assert!(listed.iter().any(|s| s["id"] == "search" && s["hidden"] == true), "it can be shown again: {mine}");
    assert_eq!(house.get(&house.adult, path).await, change["personal"]);
    assert_eq!(placed(&house.menu(&house.owner, "web").await), shipped, "nobody else's menu moved");
    assert_eq!(house.ask("", "PUT", path, Some(&change)).await.0, 401);
    house.delete(&house.adult, path).await;
    assert_eq!(placed(&house.menu(&house.adult, "web").await), shipped);
}

/// LAY-148: an administrator edits the menu for everyone, and can put the built-in one back.
#[tokio::test]
async fn lay_148_the_menu_for_everyone_is_saved_and_put_back() {
    let house = house().await;
    let shipped = placed(&house.menu(&house.adult, "web").await);
    let mut nav = without(&house.stored("menu").await["builtIn"], "collections");
    nav["items"].as_array_mut().unwrap()[1]["label"] = json!("Find");
    let body = json!({"document": nav, "publish": true});
    assert_eq!(house.ask(&house.adult, "PUT", "/api/v2/admin/screens/menu", Some(&body)).await.0, 403);
    house.save("menu", &nav, true).await;
    let now = house.menu(&house.adult, "web").await;
    assert!(!ids(&now["items"]).contains(&"collections"), "{now}");
    assert_eq!(now["items"][1]["label"], "Find");
    assert_eq!(house.ask(&house.adult, "DELETE", "/api/v2/admin/screens/menu", None).await.0, 403);
    house.delete(&house.owner, "/api/v2/admin/screens/menu").await;
    assert_eq!(placed(&house.menu(&house.adult, "web").await), shipped);
}

/// LAY-149: an arrangement and style made the default is what every profile without its own gets.
#[tokio::test]
async fn lay_149_the_menu_default_applies_until_a_profile_arranges_its_own() {
    let house = house().await;
    let everyone = "/api/v2/menu/personal?for=everyone";
    let style = json!({"personal": {"hidden": ["collections"], "grouped": true, "overflow": "scroll"}});
    assert_eq!(house.ask(&house.adult, "PUT", everyone, Some(&style)).await.0, 403);
    house.put(&house.owner, everyone, style).await;
    for who in [&house.adult, &house.kid] {
        let menu = house.menu(who, "web").await;
        assert!(!ids(&menu["items"]).contains(&"collections"), "{menu}");
        assert_eq!(menu["overflow"], "scroll");
        assert!(menu["items"][0]["group"].is_string(), "{menu}");
    }
    house.put(&house.adult, "/api/v2/menu/personal?for=me", json!({"personal": {"hidden": ["search"]}})).await;
    let own = house.menu(&house.adult, "web").await;
    assert!(ids(&own["items"]).contains(&"collections") && !ids(&own["items"]).contains(&"search"), "{own}");
    assert_eq!(own["overflow"], "more");
    assert!(!ids(&house.menu(&house.kid, "web").await["items"]).contains(&"collections"));
}

/// LAY-211: an administrator reads all of what the server's apps are set to show.
#[tokio::test]
async fn lay_211_an_administrator_reads_the_whole_configuration() {
    let house = house().await;
    house.save("welcome", &custom("welcome", "Welcome in"), true).await;
    house.save("welcome", &custom("welcome", "Not yet"), false).await;
    let nav = without(&house.stored("menu").await["builtIn"], "collections");
    house.save("menu", &nav, true).await;
    let look = house.get(&house.owner, "/api/v2/looks").await["looks"][1]["id"].clone();
    house.put(&house.owner, "/api/v2/admin/look-policy", json!({"allowed": [look]})).await;
    let colours = json!({"colours": {"accent": "#00AA00"}});
    house.put(&house.owner, "/api/v2/theme/colours?for=everyone", colours.clone()).await;

    let all = house.get(&house.owner, "/api/v2/admin/screen-bundle").await;
    assert_eq!(all["pages"].as_array().unwrap().len(), 1, "{all}");
    assert_eq!(all["pages"][0]["title"], "Welcome in", "what's in use, not the draft");
    assert!(!ids(&all["menu"]["items"]).contains(&"collections"));
    assert_eq!(house.get(&house.owner, "/api/v2/admin/look-policy").await["allowed"], json!([look]));
    assert_eq!(house.get(&house.owner, "/api/v2/theme/colours?for=everyone").await, colours);
    assert_eq!(house.get(&house.owner, "/api/v2/settings").await["pagePersonalisation"], true);
    assert!(house.get(&house.owner, "/api/v2/admin/screens").await["revision"].is_string());
    for path in ["/api/v2/admin/screen-bundle", "/api/v2/admin/screens", "/api/v2/admin/look-policy"] {
        assert_eq!(house.ask(&house.adult, "GET", path, None).await.0, 403, "{path}");
    }
}

/// LAY-212: a save made from something that changed since is refused, for one page and for everything at once; an
/// import can replace the whole configuration.
#[tokio::test]
async fn lay_212_a_stale_save_is_refused_and_an_import_can_replace_everything() {
    let house = house().await;
    let path = "/api/v2/admin/screens/welcome";
    house.save("welcome", &custom("welcome", "First"), true).await;
    let opened = house.stored("welcome").await["revision"].clone();
    house.save("welcome", &custom("welcome", "Second"), true).await;
    for revision in [opened.clone(), Value::Null] {
        let mut body = json!({"document": custom("welcome", "Too late"), "publish": true});
        if !revision.is_null() {
            body["revision"] = revision;
        }
        let (status, said) = house.ask(&house.owner, "PUT", path, Some(&body)).await;
        assert_eq!(status, 409, "{said}");
    }
    assert_eq!(house.stored("welcome").await["inUse"]["title"], "Second");

    house.save("mine", &custom("mine", "Mine"), true).await;
    let before = house.get(&house.owner, "/api/v2/admin/screens").await["revision"].clone();
    house.save("welcome", &custom("welcome", "Third"), true).await;
    let bundle = |revision: &Value| json!({"pages": [custom("only", "Only this")], "publish": true, "replace": true, "revision": revision});
    let import = "/api/v2/admin/screen-bundle";
    let (status, said) = house.ask(&house.owner, "POST", import, Some(&bundle(&before))).await;
    assert_eq!(status, 409, "{said}");
    let nothing = json!({"pages": [], "publish": true, "replace": true});
    assert_eq!(house.ask(&house.owner, "POST", import, Some(&nothing)).await.0, 422, "which state?");
    let now = house.get(&house.owner, "/api/v2/admin/screens").await["revision"].clone();
    assert_eq!(house.ask(&house.adult, "POST", import, Some(&bundle(&now))).await.0, 403);
    let (status, said) = house.ask(&house.owner, "POST", import, Some(&bundle(&now))).await;
    assert_eq!(status, 200, "{said}");
    let exported = house.get(&house.owner, import).await;
    assert_eq!(ids(&exported["pages"]), ["only"], "{exported}");
}

/// LAY-213: the versions of a page, newest first, with who saved each and which is in use.
#[tokio::test]
async fn lay_213_versions_are_listed_newest_first() {
    let house = house().await;
    let one = house.save("welcome", &custom("welcome", "One"), true).await;
    let two = house.save("welcome", &custom("welcome", "Two"), true).await;
    let three = house.save("welcome", &custom("welcome", "Three"), false).await;
    let path = "/api/v2/admin/screens/welcome/versions";
    let list = house.get(&house.owner, path).await["versions"].clone();
    let got: Vec<(i64, bool, bool, &str)> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (v["version"].as_i64().unwrap(), v["published"] == true, v["draft"] == true, v["savedBy"].as_str().unwrap())
        })
        .collect();
    assert_eq!(got, [(three, false, true, "owner"), (two, true, false, "owner"), (one, false, false, "owner")]);
    assert!(list[0]["savedAt"].as_i64().unwrap() > 0);
    assert_eq!(house.get(&house.owner, &format!("{path}/{one}")).await["title"], "One");
    assert_eq!(house.ask(&house.adult, "GET", path, None).await.0, 403);
}

/// LAY-214: what differs between two saved versions, as patches.
#[tokio::test]
async fn lay_214_two_versions_are_compared() {
    let house = house().await;
    let one = house.save("welcome", &custom("welcome", "Before the change"), true).await;
    let two = house.save("welcome", &custom("welcome", "After the change"), true).await;
    let path = "/api/v2/admin/screens/welcome/diff";
    let body = json!({"from": one, "to": two, "device": asking("web")});
    assert_eq!(house.ask(&house.adult, "POST", path, Some(&body)).await.0, 403);
    let (status, diff) = house.ask(&house.owner, "POST", path, Some(&body)).await;
    assert_eq!(status, 200, "{diff}");
    assert!(!diff["patches"].as_array().unwrap().is_empty(), "{diff}");
    assert!(diff["patches"].to_string().contains("After the change"), "{diff}");
    assert_ne!(diff["from"], diff["to"]);
    let same = json!({"from": two, "to": two, "device": asking("web")});
    assert_eq!(house.ask(&house.owner, "POST", path, Some(&same)).await.1["patches"], json!([]));
}

/// LAY-215: an earlier version is made current again, as a new version, and nothing is lost.
#[tokio::test]
async fn lay_215_rolling_back_keeps_the_history() {
    let house = house().await;
    let one = house.save("welcome", &custom("welcome", "One"), true).await;
    let two = house.save("welcome", &custom("welcome", "Two"), true).await;
    let path = format!("/api/v2/admin/screens/welcome/versions/{one}/rollback");
    assert_eq!(house.ask(&house.adult, "POST", &path, None).await.0, 403);
    let (status, said) = house.ask(&house.owner, "POST", &path, None).await;
    assert_eq!(status, 200, "{said}");
    let back = said["version"].as_i64().unwrap();
    assert_eq!(house.page(&house.adult, "welcome", "web").await["page"]["title"], "One");
    let list = house.get(&house.owner, "/api/v2/admin/screens/welcome/versions").await["versions"].clone();
    let numbers: Vec<i64> = list.as_array().unwrap().iter().map(|v| v["version"].as_i64().unwrap()).collect();
    assert_eq!(numbers, [back, two, one]);
    assert_eq!(list[0]["published"], true);
}

/// LAY-216: the editor's list has every page, built-in ones included, with where each comes from, and a page comes with
/// what the checker says of it.
#[tokio::test]
async fn lay_216_every_page_is_listed_with_its_source_and_findings() {
    let house = house().await;
    let mut home = house.stored("home").await["builtIn"].clone();
    home["sections"].as_array_mut().unwrap().push(json!({"id": "gone", "component": "made.up:Thing"}));
    house.save("home", &home, true).await;
    house.save("welcome", &custom("welcome", "Welcome in"), true).await;
    let list = house.get(&house.owner, "/api/v2/admin/screens").await["screens"].clone();
    let source = |page: &str| {
        let row = list.as_array().unwrap().iter().find(|s| s["page"] == page).unwrap();
        row["source"].as_str().unwrap().to_owned()
    };
    assert_eq!(
        (source("home"), source("welcome"), source("search"), source("menu")),
        ("replaced".into(), "custom".into(), "builtin".into(), "builtin".into())
    );
    let one = house.stored("home").await;
    assert!(one["builtIn"].is_object() && one["inUse"] != one["builtIn"]);
    let issues = one["issues"].as_array().unwrap();
    assert!(
        issues.iter().any(|i| i["severity"] == "warning" && i["path"].as_str().unwrap().starts_with("/sections/")),
        "{one}"
    );
    // A built-in page is right, but for commands this server doesn't answer yet, which it says.
    let search = house.stored("search").await["issues"].clone();
    let waits = |i: &Value| i["severity"] == "warning" && i["message"].as_str().unwrap().contains("doesn't serve");
    assert!(search.as_array().unwrap().iter().all(waits), "{search}");
    assert_eq!(house.ask(&house.adult, "GET", "/api/v2/admin/screens", None).await.0, 403);
}

/// LAY-217: one page is saved after it's checked; deleting it brings the built-in page back.
#[tokio::test]
async fn lay_217_a_page_is_checked_saved_and_reset() {
    let house = house().await;
    let bad = json!({"document": {"id": "welcome", "kind": "custom", "title": "Bad",
        "sections": [{"id": "x", "component": "NoSuchThing"}]}, "publish": true});
    let (status, said) = house.ask(&house.owner, "PUT", "/api/v2/admin/screens/welcome", Some(&bad)).await;
    assert_eq!(status, 422, "{said}");
    assert!(said.to_string().contains("/document/sections/0"), "{said}");
    assert_eq!(house.ask(&house.owner, "GET", "/api/v2/admin/screens/welcome", None).await.0, 404);
    assert_eq!(house.ask(&house.owner, "DELETE", "/api/v2/admin/screens/No%20Page", None).await.0, 404);
    let ask_it = Some(asking("web"));
    house.save("welcome", &custom("welcome", "Welcome in"), true).await;
    assert_eq!(house.ask(&house.adult, "POST", "/api/v2/screens/welcome", ask_it.as_ref()).await.0, 200);
    house.delete(&house.owner, "/api/v2/admin/screens/welcome").await;
    assert_eq!(house.ask(&house.adult, "POST", "/api/v2/screens/welcome", ask_it.as_ref()).await.0, 404);
}

/// LAY-218: the menu as authored and as built in, saved as a draft or for everyone.
#[tokio::test]
async fn lay_218_the_menu_is_read_drafted_and_reset() {
    let house = house().await;
    let first = house.stored("menu").await;
    assert_eq!(first["inUse"], first["builtIn"]);
    let nav = without(&first["builtIn"], "collections");
    house.save("menu", &nav, false).await;
    let drafted = house.stored("menu").await;
    assert_eq!(drafted["draftDocument"], nav);
    assert_eq!(drafted["inUse"], first["builtIn"]);
    assert!(ids(&house.menu(&house.adult, "web").await["items"]).contains(&"collections"));
    house.save("menu", &nav, true).await;
    assert_eq!(house.stored("menu").await["inUse"], nav);
    house.delete(&house.owner, "/api/v2/admin/screens/menu").await;
    assert_eq!(house.stored("menu").await["inUse"], first["builtIn"]);
    assert_eq!(house.ask(&house.adult, "GET", "/api/v2/admin/screens/menu", None).await.0, 403);
}

/// LAY-219: a page, a menu or a whole set is checked without being saved.
#[tokio::test]
async fn lay_219_checking_saves_nothing() {
    let house = house().await;
    let path = "/api/v2/admin/screen-check";
    let mut nav = house.stored("menu").await["builtIn"].clone();
    nav["items"].as_array_mut().unwrap().push(json!({"id": "welcome", "type": "page", "page": "welcome"}));
    let good = json!({"pages": [custom("welcome", "Welcome in")], "menu": nav});
    assert_eq!(house.ask(&house.adult, "POST", path, Some(&good)).await.0, 403);
    let (status, said) = house.ask(&house.owner, "POST", path, Some(&good)).await;
    assert_eq!((status, &said["issues"]), (200, &json!([])), "{said}");
    let (_, alone) = house.ask(&house.owner, "POST", path, Some(&json!({"menu": nav}))).await;
    assert_eq!(alone["issues"][0]["severity"], "error", "{alone}");
    assert!(alone["issues"][0]["path"].as_str().unwrap().starts_with("/menu/items/"), "{alone}");
    let bad = json!({"pages": [{"id": "home", "kind": "custom", "title": "Home", "sections": []}]});
    let (_, said) = house.ask(&house.owner, "POST", path, Some(&bad)).await;
    let paths: Vec<&str> = said["issues"].as_array().unwrap().iter().map(|i| i["path"].as_str().unwrap()).collect();
    assert!(paths.contains(&"/pages/0/kind"), "{said}");
    assert_eq!(house.ask(&house.owner, "GET", "/api/v2/admin/screens/welcome", None).await.0, 404);
}

/// LAY-220: the unpublished draft is read back by an administrator, and nobody else is shown it.
#[tokio::test]
async fn lay_220_a_draft_is_read_back_and_shown_to_nobody() {
    let house = house().await;
    house.save("welcome", &custom("welcome", "In use"), true).await;
    assert!(house.stored("welcome").await["draftDocument"].is_null());
    house.save("welcome", &custom("welcome", "Being written"), false).await;
    let now = house.stored("welcome").await;
    assert_eq!(now["draftDocument"]["title"], "Being written");
    assert_eq!(now["inUse"]["title"], "In use");
    assert_eq!(house.page(&house.adult, "welcome", "web").await["page"]["title"], "In use");
    assert_eq!(house.ask(&house.adult, "GET", "/api/v2/admin/screens/welcome", None).await.0, 403);
}

/// LAY-221: a whole configuration is kept as drafts, seen by nobody until it's published.
#[tokio::test]
async fn lay_221_a_whole_configuration_is_kept_as_drafts() {
    let house = house().await;
    let nav = without(&house.stored("menu").await["builtIn"], "collections");
    let bundle = json!({"pages": [custom("welcome", "Welcome in"), custom("rules", "House rules")],
        "menu": nav, "publish": false});
    let path = "/api/v2/admin/screen-bundle";
    assert_eq!(house.ask(&house.adult, "POST", path, Some(&bundle)).await.0, 403);
    let (status, said) = house.ask(&house.owner, "POST", path, Some(&bundle)).await;
    assert_eq!((status, &said["kept"]), (200, &json!(3)), "{said}");
    for page in ["welcome", "rules", "menu"] {
        let kept = house.stored(page).await;
        assert!(kept["draftDocument"].is_object() && kept["published"].is_null(), "{page}: {kept}");
    }
    let ask_it = Some(asking("web"));
    assert_eq!(house.ask(&house.adult, "POST", "/api/v2/screens/welcome", ask_it.as_ref()).await.0, 404);
    assert!(ids(&house.menu(&house.adult, "web").await["items"]).contains(&"collections"));
    let (status, _) = house.ask(&house.owner, "POST", "/api/v2/admin/screens/welcome/publish", None).await;
    assert_eq!(status, 200);
    assert_eq!(house.page(&house.adult, "welcome", "web").await["page"]["title"], "Welcome in");
}

/// LAY-222: a draft is thrown away, and its preview then shows what's published.
#[tokio::test]
async fn lay_222_a_dropped_draft_is_gone_from_the_preview() {
    let house = house().await;
    house.save("welcome", &custom("welcome", "In use"), true).await;
    house.save("welcome", &custom("welcome", "Being written"), false).await;
    let preview = "/api/v2/admin/screens/welcome/preview";
    let (_, shown) = house.ask(&house.owner, "POST", preview, Some(&asking("web"))).await;
    assert_eq!(shown["page"]["title"], "Being written", "{shown}");
    let draft = "/api/v2/admin/screens/welcome/draft";
    assert_eq!(house.ask(&house.adult, "DELETE", draft, None).await.0, 403);
    house.delete(&house.owner, draft).await;
    let (_, shown) = house.ask(&house.owner, "POST", preview, Some(&asking("web"))).await;
    assert_eq!(shown["page"]["title"], "In use", "{shown}");
    assert!(house.stored("welcome").await["draftDocument"].is_null());
    assert_eq!(house.ask(&house.owner, "DELETE", draft, None).await.0, 404);
}

/// LAY-223: publishing a draft doesn't write over what was published since it was begun, unless told to.
#[tokio::test]
async fn lay_223_publishing_a_draft_refuses_to_write_over_newer_changes() {
    let house = house().await;
    house.save("welcome", &custom("welcome", "Start"), true).await;
    house.save("welcome", &custom("welcome", "Draft"), false).await;
    let start = house.stored("welcome").await;
    // Someone else's change reaches everyone while the draft waits: an earlier version made current again.
    let path = format!("/api/v2/admin/screens/welcome/versions/{}/rollback", start["published"]);
    assert_eq!(house.ask(&house.owner, "POST", &path, None).await.0, 200);
    let publish = "/api/v2/admin/screens/welcome/publish";
    let (status, said) = house.ask(&house.owner, "POST", publish, None).await;
    assert_eq!(status, 409, "{said}");
    assert_eq!(house.page(&house.adult, "welcome", "web").await["page"]["title"], "Start");
    let over = format!("{publish}?overwrite=true");
    assert_eq!(house.ask(&house.adult, "POST", &over, None).await.0, 403);
    assert_eq!(house.ask(&house.owner, "POST", &over, None).await.0, 200);
    assert_eq!(house.page(&house.adult, "welcome", "web").await["page"]["title"], "Draft");

    // With nothing published since, it just publishes.
    house.save("welcome", &custom("welcome", "Next"), false).await;
    assert_eq!(house.ask(&house.owner, "POST", publish, None).await.0, 200);
}

/// LAY-224: an administrator sees the draft on whatever device they're signed in on; nobody else can.
#[tokio::test]
async fn lay_224_a_draft_is_previewed_by_an_administrator_alone() {
    let house = house().await;
    house.save("welcome", &custom("welcome", "Being written"), false).await;
    let path = "/api/v2/admin/screens/welcome/preview";
    for device in ["web", "tv", "phone"] {
        let (status, shown) = house.ask(&house.owner, "POST", path, Some(&asking(device))).await;
        assert_eq!((status, &shown["page"]["title"]), (200, &json!("Being written")), "{device}: {shown}");
    }
    for who in [&house.adult, &house.kid] {
        assert_eq!(house.ask(who, "POST", path, Some(&asking("web"))).await.0, 403);
    }
    assert_eq!(house.ask("", "POST", path, Some(&asking("web"))).await.0, 401);
}

/// LAY-225: pages and the menu go out as a file and into another server.
#[tokio::test]
async fn lay_225_an_export_is_imported_into_a_fresh_server() {
    let from = house().await;
    from.save("welcome", &custom("welcome", "Welcome in"), true).await;
    let mut nav = from.stored("menu").await["builtIn"].clone();
    nav["items"].as_array_mut().unwrap().push(json!({"id": "welcome", "type": "page", "page": "welcome"}));
    from.save("menu", &nav, true).await;
    let mut file = from.get(&from.owner, "/api/v2/admin/screen-bundle").await;

    let to = house().await;
    file["publish"] = json!(true);
    let (status, said) = to.ask(&to.owner, "POST", "/api/v2/admin/screen-bundle", Some(&file)).await;
    assert_eq!((status, &said["kept"]), (200, &json!(2)), "{said}");
    let again = to.get(&to.owner, "/api/v2/admin/screen-bundle").await;
    file.as_object_mut().unwrap().remove("publish");
    assert_eq!(again, file);
    assert!(ids(&to.menu(&to.adult, "web").await["items"]).contains(&"welcome"));
    assert_eq!(to.page(&to.adult, "welcome", "web").await["page"]["title"], "Welcome in");
    let mut other = file.clone();
    other["publish"] = json!(true);
    other["sdui"] = json!(1);
    assert_eq!(to.ask(&to.owner, "POST", "/api/v2/admin/screen-bundle", Some(&other)).await.0, 422);
}

/// LAY-227: editors are told the components, sources, properties and allowed values there are.
#[tokio::test]
async fn lay_227_the_catalogue_is_served_to_editors() {
    let house = house().await;
    let catalogue = house.get(&house.owner, "/api/v2/admin/screen-catalogue").await;
    for part in ["components", "sources", "pageKinds", "conditions"] {
        assert!(!catalogue[part].as_array().unwrap().is_empty(), "{part}");
    }
    let components = catalogue["components"].as_array().unwrap();
    assert!(components.iter().any(|c| c["type"] == "Grid" || c["kind"] == "Grid" || c["id"] == "Grid"));
    assert_eq!(house.ask(&house.adult, "GET", "/api/v2/admin/screen-catalogue", None).await.0, 403);
}

/// LAY-228: the page's and the menu's personal options are saved and served, each only where it's allowed.
#[tokio::test]
async fn lay_228_personal_options_are_served_and_only_where_allowed() {
    let house = house().await;
    let _films = house.films().await;
    let library = house.get(&house.owner, "/api/v2/libraries").await["libraries"][0]["id"].as_str().unwrap().to_owned();
    let home = "/api/v2/screens/home/personal?for=me";
    house.put(&house.adult, home, json!({"personal": {"density": "compact"}})).await;
    let shown = house.page(&house.adult, "home", "web").await;
    assert_eq!(shown["root"]["props"]["density"], "compact", "{shown}");
    assert_eq!(shown["personal"]["density"], "compact");
    let view = json!({"personal": {"view": {"all": "list"}}});
    let shelves = "/api/v2/screens/library/personal?for=me";
    house.put(&house.adult, shelves, view.clone()).await;
    assert_eq!(house.get(&house.adult, shelves).await, view["personal"]);

    let menu = "/api/v2/menu/personal?for=me&formFactor=tv";
    let style = json!({"personal": {"top": [library], "grouped": true, "overflow": "scroll"}});
    house.put(&house.adult, menu, style).await;
    let tv = house.menu(&house.adult, "tv").await;
    assert_eq!(tv["overflow"], "scroll");
    assert!(ids(&tv["items"]).contains(&format!("lib-{library}").as_str()), "{tv}");
    assert!(tv["items"][0]["group"].is_string(), "{tv}");

    // What the menu, or a page, doesn't offer is refused.
    for (path, wrong) in [
        ("/api/v2/menu/personal?for=me&formFactor=phone", json!({"top": [library]})),
        ("/api/v2/menu/personal?for=me", json!({"density": "compact"})),
        (home, json!({"grouped": true})),
        (home, json!({"overflow": "scroll"})),
    ] {
        let (status, said) = house.ask(&house.adult, "PUT", path, Some(&json!({"personal": wrong}))).await;
        assert_eq!(status, 422, "{path} {wrong}: {said}");
    }
    let mut own = custom("welcome", "Welcome in");
    own["personal"] = json!({"allow": ["hide"]});
    house.save("welcome", &own, true).await;
    let path = "/api/v2/screens/welcome/personal?for=me";
    house.put(&house.adult, path, json!({"personal": {"hidden": ["hello"]}})).await;
    let (status, said) = house.ask(&house.adult, "PUT", path, Some(&json!({"personal": {"density": "compact"}}))).await;
    assert_eq!(status, 422, "{said}");
    assert!(said.to_string().contains("/personal/density"), "{said}");
    let nowhere = "/api/v2/screens/no-such-page/personal?for=me";
    assert_eq!(house.ask(&house.adult, "PUT", nowhere, Some(&json!({"personal": {}}))).await.0, 404);
}

/// A profile whose limits turn rearranging off keeps what it arranged, sees it unused and can't change it; arranging
/// for everyone stays an administrator's.
#[tokio::test]
async fn rearranging_turned_off_for_a_profile_is_refused_and_not_used() {
    let house = house().await;
    let page = "/api/v2/screens/home/personal?for=me";
    let dense = json!({"personal": {"density": "compact"}});
    house.put(&house.adult, page, dense.clone()).await;
    assert_eq!(house.ask(&house.adult, "PUT", "/api/v2/screens/home/personal?for=everyone", Some(&dense)).await.0, 403);
    assert_eq!(house.ask(&house.kid, "PUT", "/api/v2/menu/personal?for=everyone", Some(&dense)).await.0, 403);

    let owner = house.server.sign_in("owner").await;
    let accounts = owner.list_accounts().await.unwrap().accounts;
    let id = accounts.into_iter().find(|a| a.name == "adult").unwrap().id;
    let limits = Limits { off: Some(vec![LimitFeature::EditLayout]), ..Limits::default() };
    owner.set_limits(&id, &limits).await.unwrap();
    let adult = format!("Bearer {}", house.server.token("adult").await.expose());

    for (method, path, body) in [
        ("PUT", page, Some(&dense)),
        ("DELETE", page, None),
        ("PUT", "/api/v2/menu/personal?for=me", Some(&dense)),
        ("PUT", "/api/v2/placements?for=me&formFactor=web", Some(&json!({"placements": {}}))),
        ("DELETE", "/api/v2/placements?for=me&formFactor=web", None),
    ] {
        let (status, said) = house.ask(&adult, method, path, body).await;
        assert_eq!((status, &said["code"]), (403, &json!("feature_off")), "{method} {path}: {said}");
    }
    assert_eq!(house.get(&adult, "/api/v2/placements?formFactor=web").await["editable"], false);
    let shown = house.page(&adult, "home", "web").await;
    assert_ne!(shown["root"]["props"]["density"], "compact", "{shown}");
}
