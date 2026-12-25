// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages about people, through the API: `you/…` for whoever is signed in and `profiles/…` for those who look after
//! others. Every page renders for each kind of account and passes the page checker; each command checks who may act;
//! secrets never reach a page; and the main flows work end to end, through the same handlers as the JSON routes.

#![allow(clippy::unwrap_used)]

#[path = "../../wms-modules/tests/support/package.rs"]
mod package;
mod support;

use std::sync::Arc;

use http::StatusCode;
use serde_json::{Value, json};
use support::{PASSWORD, Server};
use witty_client_api::types::{CollectionInput, NewAccount, OwnerNotice, Role};
use witty_screens::{Issue, ModuleSet, Page, has_errors, validate_page};
use wms_admin_screens::PeoplePages;
use wms_http::App;
use wms_screens::{Ask, Pages};

const WEB: &str =
    r#"{"platform":"web","formFactor":"web","width":1280,"height":800,"scalePercent":100,"locale":"en-GB"}"#;

/// The "you" pages, which everyone has.
const YOU: [&str; 5] = ["you/account", "you/devices", "you/playing", "you/notifications", "you/legal"];

fn route(id: &str) -> String {
    format!("/api/v2/screens/{}", id.replace('/', "%2F"))
}

async fn page(server: &Server, token: &str, id: &str) -> (StatusCode, String) {
    let (status, _, body) = server.json(&route(id), &[("authorization", token)], WEB).await;
    (status, body)
}

async fn page_on_tab(server: &Server, token: &str, id: &str, tab: &str) -> (StatusCode, String) {
    let mut ask: Value = serde_json::from_str(WEB).unwrap();
    ask["params"] = json!({"tab": tab});
    let (status, _, body) = server.json(&route(id), &[("authorization", token)], &ask.to_string()).await;
    (status, body)
}

async fn command(
    server: &Server,
    token: &str,
    op: &str,
    screen: &str,
    item: Option<&str>,
    params: Value,
) -> (StatusCode, Value) {
    let body = json!({"screen": screen, "item": item, "params": params}).to_string();
    let (status, _, text) = server.json(&format!("/api/v2/commands/{op}"), &[("authorization", token)], &body).await;
    (status, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

/// A server with an owner (an administrator), an adult, a kids' and a guest profile, all with the test password.
async fn household() -> (Server, App, [String; 4]) {
    household_and(Vec::new()).await
}

/// As [`household`], with `more` pages beside the server's own.
async fn household_and(more: Vec<Arc<dyn Pages>>) -> (Server, App, [String; 4]) {
    let (server, app) = Server::start_admin_and(true, true, more).await;
    let owner = server.owner().await;
    for (name, role) in [("adult", Role::Adult), ("kid", Role::Kids), ("guest", Role::Guest)] {
        let new = NewAccount {
            name: name.into(),
            password: Some(support::IntoSecret::into_secret(PASSWORD)),
            role,
            picture: None,
        };
        owner.create_account(&new).await.unwrap();
    }
    let mut tokens = Vec::new();
    for name in ["owner", "adult", "kid", "guest"] {
        tokens.push(format!("Bearer {}", server.token(name).await.expose()));
    }
    let tokens: [String; 4] = tokens.try_into().unwrap();
    (server, app, tokens)
}

/// An account's id, by its name.
async fn id_of(server: &Server, name: &str) -> String {
    let owner = server.sign_in("owner").await;
    let list = owner.list_accounts().await.unwrap();
    list.accounts.into_iter().find(|a| a.name == name).unwrap().id
}

/// The page as authored, before it is filled in, for the page checker.
async fn authored(server: &Server, app: &App, token: &str, id: &str) -> Option<Page> {
    let viewer = server.core.viewer(token.trim_start_matches("Bearer ")).await.unwrap().unwrap();
    let ask = Ask {
        viewer,
        platform: "web".into(),
        form_factor: "web".into(),
        width: 1280,
        height: 800,
        scale_percent: 100,
        locale: "en-GB".into(),
        capabilities: Vec::new(),
        native_views: Vec::new(),
        params: Default::default(),
        away: None,
        reached: None,
        server: wms_screens::ServerCan::default(),
        clock: wms_screens::PersonClock::default(),
        kept: wms_screens::Kept::default(),
    };
    let backend = Arc::new(app.clone());
    let pages = if id.starts_with("you/") { PeoplePages::you(backend) } else { PeoplePages::profiles(backend) };
    pages.page(&ask, id).await.unwrap()
}

/// What the page checker finds wrong, less the server's own bare commands, which it doesn't know.
fn checked(page: &Page) -> Vec<Issue> {
    let modules = ModuleSet::new(vec![wms_admin_screens::declaration()]);
    let declared = |i: &Issue| {
        wms_admin_screens::COMMANDS.iter().any(|c| {
            let named = format!("{:?} is not", c.op);
            i.message.starts_with(&named) && (i.message.contains("a command") || i.message.contains("a choice for op"))
        })
    };
    validate_page(page, &modules).into_iter().filter(|i| !declared(i)).collect()
}

/// Every tab id of a rendered page's Tabs.
fn tabs_of(body: &str) -> Vec<String> {
    let doc: Value = serde_json::from_str(body).unwrap();
    let mut out = Vec::new();
    walk(&doc, &mut |m| {
        if m.get("type").and_then(Value::as_str) == Some("Tab")
            && let Some(id) = m.get("id").and_then(Value::as_str)
        {
            out.push(id.to_owned());
        }
    });
    out
}

fn walk(v: &Value, found: &mut impl FnMut(&serde_json::Map<String, Value>)) {
    match v {
        Value::Object(m) => {
            found(m);
            m.values().for_each(|v| walk(v, found));
        }
        Value::Array(a) => a.iter().for_each(|v| walk(v, found)),
        _ => {}
    }
}

/// The control named `name` anywhere in a rendered page.
fn control(body: &str, name: &str) -> Option<Value> {
    let doc: Value = serde_json::from_str(body).unwrap();
    let mut found = None;
    walk(&doc, &mut |m| {
        if let Some(c) = m.get("control").filter(|c| c["name"] == name) {
            found = Some(c.clone());
        }
    });
    found
}

#[tokio::test]
async fn every_you_page_renders_for_each_kind_of_account_and_passes_the_checker() {
    let (server, app, tokens) = household().await;
    for token in &tokens {
        for id in YOU {
            let (status, body) = page(&server, token, id).await;
            assert_eq!(status, StatusCode::OK, "{id}: {body}");
            // Every tab renders too.
            for tab in tabs_of(&body) {
                let (status, body) = page_on_tab(&server, token, id, &tab).await;
                assert_eq!(status, StatusCode::OK, "{id} {tab}: {body}");
            }
            let authored = authored(&server, &app, token, id).await.unwrap();
            let issues = checked(&authored);
            assert!(!has_errors(&issues), "{id}: {issues:?}");
        }
    }
}

#[tokio::test]
async fn the_profiles_pages_are_for_those_who_look_after_others() {
    let (server, app, [owner, adult, kid, guest]) = household().await;
    let (kid_id, guest_id, adult_id) =
        (id_of(&server, "kid").await, id_of(&server, "guest").await, id_of(&server, "adult").await);
    // The administrator has every profile, the adult the Kids profile.
    let allowed = [(&owner, vec![&kid_id, &guest_id, &adult_id]), (&adult, vec![&kid_id])];
    for (token, ids) in allowed {
        let (status, body) = page(&server, token, "profiles/all").await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let issues = checked(&authored(&server, &app, token, "profiles/all").await.unwrap());
        assert!(!has_errors(&issues), "{issues:?}");
        for id in ids {
            let screen = format!("profiles/{id}");
            let (status, body) = page(&server, token, &screen).await;
            assert_eq!(status, StatusCode::OK, "{screen}: {body}");
            for tab in tabs_of(&body) {
                let (status, body) = page_on_tab(&server, token, &screen, &tab).await;
                assert_eq!(status, StatusCode::OK, "{screen} {tab}: {body}");
            }
            let issues = checked(&authored(&server, &app, token, &screen).await.unwrap());
            assert!(!has_errors(&issues), "{screen}: {issues:?}");
        }
    }
    // An adult doesn't look after a guest or another adult, nor anyone their own profile.
    for id in [&guest_id, &adult_id, &id_of(&server, "owner").await] {
        let (status, body) = page(&server, &adult, &format!("profiles/{id}")).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    }
    // Kids and guests look after nobody.
    for token in [&kid, &guest] {
        for id in ["profiles/all".to_owned(), format!("profiles/{kid_id}")] {
            let (status, body) = page(&server, token, &id).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{id}: {body}");
        }
    }
}

#[tokio::test]
async fn a_profile_command_checks_who_may_act() {
    let (server, _, [owner, adult, kid, _guest]) = household().await;
    let (kid_id, guest_id) = (id_of(&server, "kid").await, id_of(&server, "guest").await);
    // The adult's page offered the kid's commands; another profile's id is still refused.
    let screen = format!("profiles/{kid_id}");
    assert_eq!(page_on_tab(&server, &adult, &screen, "today").await.0, StatusCode::OK);
    let (status, body) =
        command(&server, &adult, "profiles.extra", &screen, None, json!({"account": guest_id, "minutes": 15})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let me = id_of(&server, "adult").await;
    let (status, body) =
        command(&server, &adult, "profiles.extra", &screen, None, json!({"account": me, "minutes": 15})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "nobody manages their own profile here: {body}");
    // The kid's own account page offers none of them, and a kid can't run them anyway.
    assert_eq!(page(&server, &kid, "you/account").await.0, StatusCode::OK);
    let (status, body) =
        command(&server, &kid, "profiles.extra", "you/account", None, json!({"account": kid_id, "minutes": 15})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    // Only the administrator changes the household's settings.
    assert_eq!(page(&server, &adult, "profiles/all").await.0, StatusCode::OK);
    let (status, body) =
        command(&server, &adult, "profiles.house", "profiles/all", None, json!({"parentsPin": "1234"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(!server.core.settings().await.unwrap().parents_pin_set);
    // A command a page didn't offer is refused before anything is asked.
    let (status, body) =
        command(&server, &owner, "profiles.remove", "profiles/all", None, json!({"account": kid_id})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(body.to_string().contains("not_offered"), "{body}");
}

#[tokio::test]
async fn a_you_command_is_about_the_person_asking() {
    let (server, _, [_owner, adult, kid, _guest]) = household().await;
    // Kids and guests have no password tab, and the command refuses them anyway.
    let (_, body) = page(&server, &kid, "you/account").await;
    assert!(!tabs_of(&body).contains(&"password".to_owned()), "{body}");
    let (status, body) = command(
        &server,
        &kid,
        "you.password",
        "you/account",
        None,
        json!({"current": PASSWORD, "new": "another-pass", "again": "another-pass"}),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    // A kid chooses their own picture, and keeps the names they were given.
    let (status, body) = command(
        &server,
        &kid,
        "you.names",
        "you/account",
        None,
        json!({"name": "renamed", "shape": "rocket", "colour": "green"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let me = server.sign_in("kid").await.get_me().await.unwrap();
    assert_eq!(me.name, "kid");
    assert!(me.picture.is_some());
    // An adult's names and the corner of the screen.
    page(&server, &adult, "you/account").await;
    let (status, body) =
        command(&server, &adult, "you.names", "you/account", None, json!({"name": "adult", "displayName": "Sam"}))
            .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) =
        command(&server, &adult, "you.corner", "you/account", None, json!({"name": "showUsername", "value": true}))
            .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let me = server.sign_in("adult").await.get_me().await.unwrap();
    assert_eq!(me.display_name.as_deref(), Some("Sam"));
    assert!(me.show_username);
}

#[tokio::test]
async fn secrets_never_reach_a_page() {
    let (server, _, [owner, adult, ..]) = household().await;
    // The parents' PIN is a secret: it says one is kept, never what it is.
    page(&server, &owner, "profiles/all").await;
    let (status, body) =
        command(&server, &owner, "profiles.house", "profiles/all", None, json!({"parentsPin": "4826"})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = page(&server, &owner, "profiles/all").await;
    let pin = control(&body, "parentsPin").unwrap();
    assert_eq!(pin["type"], "secret", "{pin}");
    assert_eq!(pin["hasValue"], true, "{pin}");
    assert!(pin.get("value").is_none(), "{pin}");
    assert!(!body.contains("4826"));
    // Passwords are secrets, with nothing in them.
    let (_, body) = page_on_tab(&server, &adult, "you/account", "password").await;
    for name in ["current", "new", "again"] {
        let c = control(&body, name).unwrap_or_else(|| panic!("no {name}: {body}"));
        assert_eq!(c["type"], "secret", "{c}");
        assert!(c.get("value").is_none(), "{c}");
    }
    assert!(!body.contains(PASSWORD));
    // The authenticator's secret comes only in the answer to Set up, never in the page.
    let (_, body) = page_on_tab(&server, &adult, "you/account", "two-step").await;
    assert!(body.contains("you.confirm"), "asks for the password first: {body}");
    let (status, body) =
        command(&server, &adult, "you.confirm", "you/account", None, json!({"password": PASSWORD})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, page_body) = page_on_tab(&server, &adult, "you/account", "two-step").await;
    let (status, answer) = command(&server, &adult, "you.twoFactor.start", "you/account", None, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let qr = answer["replace"][0]["children"][0]["props"]["value"].as_str().unwrap().to_owned();
    assert!(qr.starts_with("otpauth://"), "{answer}");
    let (_, again) = page_on_tab(&server, &adult, "you/account", "two-step").await;
    assert!(!page_body.contains("otpauth") && !again.contains("otpauth"), "the secret is never in a page");
}

#[tokio::test]
async fn looking_after_a_kids_profile_end_to_end() {
    let (server, _, [owner, adult, ..]) = household().await;
    // The administrator adds a Kids profile with a name and an age.
    page(&server, &owner, "profiles/all").await;
    let (status, answer) = command(
        &server,
        &owner,
        "profiles.add",
        "profiles/all",
        None,
        json!({"role": "kids", "name": "little", "displayName": "Little one", "password": "", "age": "10"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let id = id_of(&server, "little").await;
    let limits = server.sign_in("owner").await.get_limits(&id).await.unwrap();
    assert_eq!(limits.ages.unwrap().age, 10);
    // A name that is taken is the name control's error, and nothing else happens.
    let (status, answer) =
        command(&server, &owner, "profiles.add", "profiles/all", None, json!({"role": "kids", "name": "little"})).await;
    assert!(status == StatusCode::CONFLICT || answer["errors"]["name"].is_string(), "{status} {answer}");
    // An adult looks after it: what it sees, what it can do and its screen time.
    let screen = format!("profiles/{id}");
    let (_, see) = page_on_tab(&server, &adult, &screen, "see").await;
    assert!(see.contains("Undo these changes"), "changes can be undone before they are saved: {see}");
    let (status, answer) = command(
        &server,
        &adult,
        "profiles.see",
        &screen,
        Some(&id),
        json!({"age": "7", "unrated": true, "kind-music": "none", "unrated-music": false, "blockedGenres": "Horror, War", "blockedTags": "scary"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    page_on_tab(&server, &adult, &screen, "do").await;
    let (status, answer) = command(
        &server,
        &adult,
        "profiles.do",
        &screen,
        Some(&id),
        json!({"feature-games": false, "feature-downloads": true, "libraryChannels": true, "tunerChannels": false, "keptOnDevice": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    page_on_tab(&server, &adult, &screen, "time").await;
    let (status, answer) = command(
        &server,
        &adult,
        "profiles.time",
        &screen,
        Some(&id),
        json!({"schoolDayMinutes": "90", "weekendMinutes": "0", "from": "07:00", "schoolNightUntil": "19:30", "weekendUntil": ""}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let l = server.sign_in("adult").await.get_limits(&id).await.unwrap();
    let ages = l.ages.unwrap();
    assert_eq!((ages.age, ages.unrated), (7, true));
    assert_eq!(l.kinds.unwrap().music.unwrap().age, 21);
    assert_eq!(l.blocked_genres.unwrap(), vec!["Horror".to_owned(), "War".to_owned()]);
    assert!(l.off.unwrap().iter().any(|f| f.as_str() == "games"));
    assert!(!l.channels.unwrap().tuner);
    assert_eq!(l.kept_on_device, Some(true));
    let t = l.time.unwrap();
    assert_eq!((t.school_day_minutes, t.weekend_minutes, t.from.as_deref()), (Some(90), None, Some("07:00")));
    // A wrong time of day is its control's error.
    let (status, answer) = command(&server, &adult, "profiles.time", &screen, Some(&id), json!({"from": "7"})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(answer["errors"]["from"].is_string(), "{answer}");
    // More time today.
    page_on_tab(&server, &adult, &screen, "today").await;
    let (status, answer) =
        command(&server, &adult, "profiles.extra", &screen, None, json!({"account": id, "minutes": 30})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    // A new password, typed twice.
    page_on_tab(&server, &adult, &screen, "password").await;
    let (status, answer) =
        command(&server, &adult, "profiles.password", &screen, Some(&id), json!({"new": "2468", "again": "2469"}))
            .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(answer["errors"]["again"].is_string(), "{answer}");
    let (status, answer) =
        command(&server, &adult, "profiles.password", &screen, Some(&id), json!({"new": "2468", "again": "2468"}))
            .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let page_after = page_on_tab(&server, &adult, &screen, "password").await.1;
    assert!(!page_after.contains("2468"));
    // Its name and picture.
    page(&server, &adult, &screen).await;
    let (status, answer) = command(
        &server,
        &adult,
        "profiles.names",
        &screen,
        Some(&id),
        json!({"name": "little", "displayName": "Pip", "shape": "star", "colour": "pink"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    // And it is removed.
    page(&server, &adult, &screen).await;
    let (status, answer) = command(&server, &adult, "profiles.remove", &screen, None, json!({"account": id})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(answer["go"]["to"].as_str().unwrap().contains("profiles"), "{answer}");
    assert_eq!(page(&server, &adult, &screen).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn your_devices_and_your_notifications() {
    let (server, _, [owner, ..]) = household().await;
    // Another sign-in to sign out.
    let other = format!("Bearer {}", server.token("owner").await.expose());
    let (status, body) = page(&server, &owner, "you/devices").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("sessions.endOthers"), "{body}");
    let (status, answer) = command(&server, &owner, "sessions.endOthers", "you/devices", None, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(page(&server, &other, "you/devices").await.0, StatusCode::UNAUTHORIZED);
    // A TV's code that no TV shows.
    page_on_tab(&server, &owner, "you/devices", "tv").await;
    let (status, answer) =
        command(&server, &owner, "you.pair.check", "you/devices", None, json!({"code": "ABCD-EFGH"})).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{answer}");
    // A device asks to sign in, and an adult approves it from their phone.
    let pairing = server
        .client()
        .start_pairing(&witty_client_api::types::NewPairing { device: "Living room TV".into(), platform: "tv".into() })
        .await
        .unwrap();
    let (status, answer) =
        command(&server, &owner, "you.pair.check", "you/devices", None, json!({"code": pairing.code})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(answer["message"].as_str().unwrap().contains("Living room TV"), "{answer}");
    // An administrator signing a device in as themself confirms it's them first.
    let (status, answer) =
        command(&server, &owner, "you.confirm", "you/devices", None, json!({"password": PASSWORD})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    page_on_tab(&server, &owner, "you/devices", "tv").await;
    let (status, answer) = command(
        &server,
        &owner,
        "you.pair.answer",
        "you/devices",
        None,
        json!({"code": pairing.code, "account": "", "answer": "approve"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    // Notifications: the kinds, then reading and clearing.
    let (status, body) = page_on_tab(&server, &owner, "you/notifications", "choices").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, answer) = command(
        &server,
        &owner,
        "you.notifications.choices",
        "you/notifications",
        None,
        json!({"episodes": false, "server": true}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let choices = server.sign_in("owner").await.get_notification_choices().await.unwrap();
    assert!(choices.choices.iter().any(|c| c.kind.as_str() == "episodes" && !c.on));
    page(&server, &owner, "you/notifications").await;
    let (status, answer) =
        command(&server, &owner, "you.notifications.read", "you/notifications", None, json!({})).await;
    // With nothing to read there is no button, so it isn't offered.
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
}

#[tokio::test]
async fn the_legal_page_and_the_notices_are_on_health() {
    let (server, _, [owner, _, kid, _]) = household().await;
    let (status, body) = page_on_tab(&server, &owner, "admin/health", "legal").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("Terms of use") && body.contains("not legal advice"), "{body}");
    let (status, body) = page_on_tab(&server, &owner, "admin/health", "notices").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("What you agreed to"), "{body}");
    // The owner writes a notice of their own, which tops the Legal page.
    let (status, answer) = command(
        &server,
        &owner,
        "admin.legal.save",
        "admin/health",
        None,
        json!({"ownerNotice": "Please ask before sharing links.", "ownerContact": "the front desk"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (_, body) = page_on_tab(&server, &owner, "admin/health", "legal").await;
    assert!(body.contains("From this server's owner") && body.contains("Please ask before sharing links."), "{body}");
    // Everyone can read it, from their own page.
    let (status, body) = page(&server, &kid, "you/legal").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("Terms of use") && body.contains("Please ask before sharing links."), "{body}");
    // One of the greatest length still fits on the page.
    let longest = OwnerNotice { notice: "x".repeat(4000), contact: String::new() };
    server.sign_in("owner").await.set_owner_notice(&longest).await.unwrap();
    let (status, body) = page(&server, &kid, "you/legal").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("From this server's owner") && body.contains(&"x".repeat(3900)), "{body}");
    // Too long is the notice control's error.
    page_on_tab(&server, &owner, "admin/health", "notices").await;
    let (status, answer) = command(
        &server,
        &owner,
        "admin.legal.save",
        "admin/health",
        None,
        json!({"ownerNotice": "x".repeat(4001), "ownerContact": ""}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(answer["errors"]["ownerNotice"].is_string(), "{answer}");
}

#[tokio::test]
async fn devices_away_from_home_are_invited_listed_and_removed() {
    use witty_client_api::types::{P2pDeviceNew, P2pSettingsChange};
    let (server, _, [owner, adult, kid, _]) = household().await;
    let client = server.sign_in("owner").await;
    let on = P2pSettingsChange {
        enabled: Some(true),
        accept: Some(true),
        port: None,
        layers: None,
        devices_only: None,
        relay_kbps: None,
        invite_files: None,
        invite_asks: None,
        relay_on: None,
        static_relays: None,
        public_relay: None,
        share_kbps: None,
        share_max_height: None,
    };
    assert!(client.update_p2p_settings(&on).await.unwrap().running);
    let key = wms_p2p::Seed::generate().unwrap().id();
    let new = P2pDeviceNew { id: key.clone(), name: Some("Laptop".into()), platform: Some("desktop".into()) };
    client.add_p2p_device(&new).await.unwrap();
    // The owner's own devices are listed, with a button to remove each.
    let (status, body) = page_on_tab(&server, &owner, "you/devices", "away").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("Laptop") && body.contains("you.away.remove"), "{body}");
    // Nobody else's are on their page.
    let (_, other) = page_on_tab(&server, &adult, "you/devices", "away").await;
    assert!(!other.contains("Laptop"), "{other}");
    // An adult invites a device of their own: the link is in the answer, never in the page.
    let (status, answer) = command(&server, &adult, "you.away.invite", "you/devices", None, json!({"user": ""})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let link = answer["go"]["params"]["text"].as_str().unwrap().to_owned();
    assert_eq!(answer["replace"][0]["props"]["value"], link.as_str(), "{answer}");
    assert!(!page_on_tab(&server, &adult, "you/devices", "away").await.1.contains(&link));
    // A kid can't invite one.
    page_on_tab(&server, &kid, "you/devices", "away").await;
    let (status, answer) = command(&server, &kid, "you.away.invite", "you/devices", None, json!({})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    // Removed.
    page_on_tab(&server, &owner, "you/devices", "away").await;
    let (status, answer) = command(&server, &owner, "you.away.remove", "you/devices", None, json!({"id": key})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(!page_on_tab(&server, &owner, "you/devices", "away").await.1.contains("Laptop"));
}

/// A page offering the built-in commands that no page of the server's own offers yet: a module's setup notice's
/// Dismiss and the end of a first-run setup step.
struct SetupNotice;

impl Pages for SetupNotice {
    fn prefix(&self) -> &str {
        "test/"
    }

    fn page<'a>(
        &'a self,
        _: &'a Ask,
        id: &'a str,
    ) -> wms_screens::BoxFuture<'a, Result<Option<Page>, wms_screens::Error>> {
        Box::pin(async move {
            let button = |op: &str| witty_screens::Section {
                id: op.replace('.', "-"),
                component: "Button".into(),
                props: json!({"label": "Go", "op": op, "params": {"module": "games", "step": "first"}})
                    .as_object()
                    .cloned()
                    .unwrap(),
                ..Default::default()
            };
            Ok((id == "test/setup").then(|| Page {
                id: "test-setup".into(),
                kind: "custom".into(),
                title: "Setup".into(),
                sections: vec![button("setup.skip"), button("setup.done"), button("settings.save")],
                ..Page::default()
            }))
        })
    }
}

#[tokio::test]
async fn the_built_in_commands_check_who_may_run_them() {
    let (server, _, [owner, adult, kid, _]) = household_and(vec![Arc::new(SetupNotice)]).await;
    // Setup steps are for administrators. No module runs in this server yet, so none has a step to put off.
    for op in ["setup.skip", "setup.done"] {
        page(&server, &adult, "test/setup").await;
        let (status, answer) =
            command(&server, &adult, op, "test/setup", None, json!({"module": "games", "step": "first"})).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{op}: {answer}");
        page(&server, &owner, "test/setup").await;
        let (status, answer) =
            command(&server, &owner, op, "test/setup", None, json!({"module": "games", "step": "first"})).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{op}: {answer}");
        let (status, answer) = command(&server, &owner, op, "test/setup", None, json!({"module": "games"})).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{op}: {answer}");
    }
    // Settings are for administrators, with a field's problem on its control.
    page(&server, &kid, "test/setup").await;
    let (status, answer) =
        command(&server, &kid, "settings.save", "test/setup", Some("general"), json!({"serverName": "Ours"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{answer}");
    page(&server, &owner, "admin/settings/general").await;
    let (status, answer) = command(
        &server,
        &owner,
        "settings.save",
        "admin/settings/general",
        Some("general"),
        json!({"serverName": "x".repeat(81)}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(answer["errors"]["serverName"].is_string(), "{answer}");
    let (status, answer) = command(
        &server,
        &owner,
        "settings.save",
        "admin/settings/general",
        Some("general"),
        json!({"serverName": "Ours"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(server.sign_in("owner").await.get_settings().await.unwrap().server_name, "Ours");
    // Signing out everywhere else is for anyone signed in, and only someone signed in.
    let other = server.sign_in("kid").await;
    page(&server, &kid, "you/devices").await;
    let (status, answer) = command(&server, &kid, "sessions.endOthers", "you/devices", None, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert!(other.get_me().await.is_err(), "the kid's other sign-in ended");
    let (status, answer) =
        command(&server, "Bearer nobody", "sessions.endOthers", "you/devices", None, json!({})).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "{answer}");
}

#[tokio::test]
async fn each_person_chooses_what_the_player_does_for_them() {
    let (server, _, [owner, ..]) = household().await;
    let (status, body) = page_on_tab(&server, &owner, "you/playing", "skips").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("Skip intros") && !body.contains("Strong language"), "{body}");
    let form = json!({"intros": true, "asFileSays": false});
    let (status, answer) = command(&server, &owner, "you.playing", "you/playing", None, form).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    // The next tab changes its own things, and leaves the first one's as they were.
    let (_, body) = page_on_tab(&server, &owner, "you/playing", "content").await;
    assert!(
        body.contains("Strong language") && body.contains("Content filters") && body.contains("how strong"),
        "{body}"
    );
    let form = json!({"language": "mute", "from-language": "2"});
    let (status, answer) = command(&server, &owner, "you.playing", "you/playing", None, form).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let now = server.sign_in("owner").await.get_my_preferences().await.unwrap();
    assert!(now.auto_skip.intros && !now.auto_skip.as_file_says);
    assert_eq!((now.content_filters.language.action.as_str(), now.content_filters.language.from), ("mute", 2));
    let (_, body) = page_on_tab(&server, &owner, "you/playing", "shown").await;
    assert!(body.contains("Names of games"), "{body}");
}

/// Genres, titles and collections chosen one by one, and the last two weeks, for a kids' profile.
#[tokio::test]
async fn a_profiles_titles_genres_and_last_two_weeks() {
    let (server, _, [owner, adult, kid, _]) = household().await;
    let id = id_of(&server, "kid").await;
    let film = server
        .db
        .write(|tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            for (title, age, genres) in [("Paper Boats", 0, r#"["Family"]"#), ("Night Harbour", 18, r#"["Drama"]"#)] {
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, min_age, genres, added_at, updated_at)
                     VALUES (1, 'movie', ?1, ?1, ?1, ?2, ?3, 0, 0)",
                    wms_db::rusqlite::params![title, age, genres],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO items_search (rowid, title, original_title, people) VALUES (?1, ?2, '', '')",
                    wms_db::rusqlite::params![id, title],
                )?;
            }
            Ok::<_, wms_db::Error>(tx.last_insert_rowid().to_string())
        })
        .await
        .unwrap();
    let screen = format!("profiles/{id}");
    let limits = async || server.sign_in("owner").await.get_limits(&id).await.unwrap();

    // The genres of the libraries are there to pick from.
    let (_, body) = page_on_tab(&server, &adult, &screen, "genres").await;
    assert!(body.contains("Family") && body.contains("Drama"), "{body}");
    let choose = |rule: &str| json!({"account": id, "genre": "Drama", "rule": rule});
    let (status, answer) = command(&server, &adult, "profiles.genre", &screen, None, choose("hide")).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(limits().await.blocked_genres, Some(vec!["Drama".to_owned()]));
    let (_, body) = page_on_tab(&server, &adult, &screen, "genres").await;
    assert!(body.contains("Hidden"), "{body}");
    let (status, answer) = command(&server, &adult, "profiles.genre", &screen, None, choose("clear")).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(limits().await.blocked_genres, None);

    // The kid asks for a film over their age, and it's in the report, where it can be let through.
    let film_url = format!("/api/v2/items/{film}");
    let kid = kid.trim_start_matches("Bearer ").to_owned();
    assert_eq!(server.raw("GET", &film_url, Some(&kid), None).await.0, StatusCode::NOT_FOUND);
    let mut body = String::new();
    for _ in 0..100 {
        body = page_on_tab(&server, &adult, &screen, "report").await.1;
        if body.contains("Night Harbour") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(body.contains("Night Harbour") && body.contains("Always allow"), "{body}");
    let allow = json!({"account": id, "kind": "refused", "id": film, "rule": "always"});
    let (status, answer) = command(&server, &adult, "profiles.title", &screen, None, allow).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(server.raw("GET", &film_url, Some(&kid), None).await.0, StatusCode::OK);
    page_on_tab(&server, &adult, &screen, "report").await;
    let (status, answer) = command(&server, &adult, "profiles.forget", &screen, None, json!({"account": id})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let (_, body) = page_on_tab(&server, &adult, &screen, "report").await;
    assert!(!body.contains("Night Harbour"), "{body}");

    // It is found by its name too, and shown never instead.
    let (_, body) = page_on_tab(&server, &adult, &screen, "titles").await;
    assert!(body.contains("Night Harbour") && body.contains("Always"), "{body}");
    let (status, answer) =
        command(&server, &adult, "profiles.find", &screen, Some(&id), json!({"words": "harbour"})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let found = answer["go"]["to"].as_str().unwrap().trim_start_matches("/page/").replace("%2F", "/");
    let (status, body) = page(&server, &adult, &found).await;
    assert!(status == StatusCode::OK && body.contains("Night Harbour") && !body.contains("Paper Boats"), "{body}");
    let never = json!({"account": id, "kind": "item", "id": film, "rule": "never"});
    let (status, answer) = command(&server, &adult, "profiles.title", &found, None, never).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let l = limits().await;
    assert!(l.allowed.is_none() && l.blocked.unwrap().item_ids == Some(vec![film.clone()]));
    assert_eq!(server.raw("GET", &film_url, Some(&kid), None).await.0, StatusCode::NOT_FOUND);

    // A collection goes the same way.
    let shelf =
        CollectionInput { name: "Rainy days".into(), description: None, kind: None, shared: Some(true), rule: None };
    let shelf = server.sign_in("owner").await.create_collection(&shelf).await.unwrap().id;
    let (_, body) = page_on_tab(&server, &owner, &screen, "titles").await;
    assert!(body.contains("Rainy days") && body.contains("By their rating"), "{body}");
    let always = json!({"account": id, "kind": "collection", "id": shelf, "rule": "always"});
    let (status, answer) = command(&server, &owner, "profiles.title", &screen, None, always).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(limits().await.allowed.unwrap().collection_ids, Some(vec![shelf]));

    // None of it is for the kid.
    let kid = format!("Bearer {kid}");
    assert_eq!(page(&server, &kid, &screen).await.0, StatusCode::NOT_FOUND);
    assert_eq!(page(&server, &kid, &found).await.0, StatusCode::NOT_FOUND);
}

/// "Ask a parent" on a child's own page: more time and other limits, with the parents' PIN.
#[tokio::test]
async fn a_parent_helps_on_the_childs_own_page() {
    let (server, _, [_, adult, kid, _]) = household().await;
    let owner = server.sign_in("owner").await;
    let id = id_of(&server, "kid").await;
    let mut limits = owner.get_limits(&id).await.unwrap();
    limits.time = Some(serde_json::from_value(json!({"schoolDayMinutes": 60, "weekendMinutes": 60})).unwrap());
    owner.set_limits(&id, &limits).await.unwrap();
    let pin = witty_client_api::types::SettingsChange {
        parents_pin: Some(support::IntoSecret::into_secret("2468")),
        ..Default::default()
    };
    owner.change_settings(&pin).await.unwrap();

    let screen = "you/account";
    let (_, body) = page_on_tab(&server, &kid, screen, "parent").await;
    assert!(body.contains("you.parent.time") && body.contains("you.parent.limits"), "{body}");
    let more = json!({"minutes": "30", "parentsPin": "1357", "name": "", "password": ""});
    let (status, answer) = command(&server, &kid, "you.parent.time", screen, None, more).await;
    assert!(answer["errors"]["parentsPin"].is_string(), "a wrong PIN is said at its field: {status} {answer}");
    let more = json!({"minutes": "30", "parentsPin": "", "name": "owner", "password": PASSWORD});
    let (status, answer) = command(&server, &kid, "you.parent.time", screen, None, more).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(owner.get_screen_time(&id).await.unwrap().extra_seconds, 1800);

    page_on_tab(&server, &kid, screen, "parent").await;
    let change = json!({"age": "7", "kind-film": "same", "kind-tv": "none", "schoolDayMinutes": "90", "weekendMinutes": "0", "parentsPin": "2468"});
    let (status, answer) = command(&server, &kid, "you.parent.limits", screen, None, change).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    let now = owner.get_limits(&id).await.unwrap();
    assert_eq!(now.ages.unwrap().age, 7);
    let kinds = now.kinds.unwrap();
    assert!(kinds.film.is_none() && kinds.tv.is_some_and(|tv| tv.age == 21), "one kind has its own, the other follows");
    assert_eq!(now.time.unwrap().school_day_minutes, Some(90));

    // An adult without limits has nobody to ask. Everyone's own page ends with the server's version.
    let (_, body) = page(&server, &adult, screen).await;
    assert!(body.contains(env!("CARGO_PKG_VERSION")), "{body}");
    assert!(!body.contains("Ask a parent"), "{body}");
}

#[tokio::test]
async fn what_the_server_does_is_shown_to_those_the_settings_let_see_it() {
    let (server, _) = Server::start_admin(true, true).await;
    let owner = server.owner().await;
    let password = Some(support::IntoSecret::into_secret(PASSWORD));
    let kid = NewAccount { name: "kid".into(), password, role: Role::Kids, picture: None };
    owner.create_account(&kid).await.unwrap();
    let kid = format!("Bearer {}", server.token("kid").await.expose());
    let open = wms_core::TaskSpec { admin_only: false, ..wms_core::TaskSpec::new("open", "Tidying pictures") };
    let hold = |progress: wms_core::Progress| async move {
        progress.stopped().await;
        Err::<String, _>(wms_core::Unfinished::Cancelled)
    };
    server.core.start_task(open, hold).await.unwrap();

    let (_, body) = page(&server, &kid, "you/account").await;
    assert!(!body.contains("you%2Factivity"), "{body}");
    let (_, body) = page(&server, &kid, "you/activity").await;
    assert!(!body.contains("Tidying pictures"), "{body}");

    let everyone = serde_json::from_value(json!({"values": {"activityViewers": "everyone"}})).unwrap();
    owner.change_settings(&everyone).await.unwrap();
    let (_, body) = page(&server, &kid, "you/account").await;
    assert!(body.contains("you%2Factivity"), "{body}");
    let (_, body) = page(&server, &kid, "you/activity").await;
    assert!(body.contains("Tidying pictures") && !body.contains("admin.tasks."), "{body}");
}

#[tokio::test]
async fn a_profiles_page_has_the_modules_switches_and_starts_unreadable_limits_anew() {
    let (server, _, [owner, adult, kid, _]) = household().await;
    let dir = tempfile::tempdir().unwrap();
    let declared = json!({"declares": {"parental": [{"id": "loud", "label": "Loud echoes"}, {"id": "far", "label": "Far echoes"}]}});
    let file = package::package(dir.path(), &package::manifest("echo", &[], declared), &[]);
    server.modules.install_trusted(&file, &wms_modules::Actor::default()).await.unwrap();
    let id = id_of(&server, "kid").await;
    let screen = format!("profiles/{id}");
    let states = async || {
        let all = server.sign_in("adult").await.get_module_switches(&id).await.unwrap();
        all.modules.iter().flat_map(|m| &m.switches).map(|s| (s.off, s.new)).collect::<Vec<_>>()
    };

    // Never touched, they are off for a child and marked as new, also while the module is off.
    let (_, body) = page_on_tab(&server, &adult, &screen, "do").await;
    assert_eq!(control(&body, "switch-echo.loud").unwrap()["value"], false, "{body}");
    assert!(body.contains("Loud echoes") && body.contains("New. It is off until you turn it on."), "{body}");
    assert_eq!(states().await, [(true, true), (true, true)]);
    let save = async |who: &str, params: Value| command(&server, who, "profiles.do", &screen, Some(&id), params).await;
    let (status, answer) = save(&adult, json!({"switch-echo.loud": false, "switch-echo.far": true})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(states().await, [(true, false), (false, false)]);
    let (_, body) = page_on_tab(&server, &adult, &screen, "do").await;
    assert_eq!(control(&body, "switch-echo.loud").unwrap()["value"], false, "{body}");
    // A form without them turns none on, and a value that isn't plainly on is off.
    assert_eq!(save(&adult, json!({"feature-games": false})).await.0, StatusCode::OK);
    assert_eq!(states().await[0], (true, false));
    assert_eq!(save(&adult, json!({"switch-echo.far": null})).await.0, StatusCode::OK);
    assert_eq!(states().await, [(true, false), (true, false)]);
    assert_ne!(save(&kid, json!({"switch-echo.loud": true})).await.0, StatusCode::OK, "not their own to turn on");
    assert_eq!(states().await, [(true, false), (true, false)]);

    // Limits that can't be read: the page says so, saving a part doesn't write over them, and starting anew does.
    let (_, body) = page(&server, &owner, &screen).await;
    assert!(!body.contains("profiles.anew"), "{body}");
    let spoil = |tx: &wms_db::rusqlite::Transaction<'_>| {
        tx.execute("UPDATE accounts SET limits = '{' WHERE name = 'kid'", []).map(|_| ()).map_err(wms_db::Error::from)
    };
    server.db.write(spoil).await.unwrap();
    let (status, body) = page(&server, &adult, &screen).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.contains("profiles.anew") && body.contains("Start the limits anew?"), "asked first: {body}");
    assert_ne!(save(&adult, json!({"switch-echo.loud": true})).await.0, StatusCode::OK);
    let (status, answer) = command(&server, &adult, "profiles.anew", &screen, None, json!({"account": id})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(states().await, [(true, false), (true, false)]);
    let limits = server.sign_in("adult").await.get_limits(&id).await.unwrap();
    assert!(limits.ages.is_some() && limits.time.is_some(), "a Kids profile's own start: {limits:?}");

    // The page that adds a child lists them all, off, and a parent turns on what they want.
    let (status, body) = page(&server, &owner, "profiles/all").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    for name in ["switch-echo.loud", "switch-echo.far"] {
        let shown = control(&body, name).unwrap();
        assert_eq!((&shown["value"], &shown["showIf"]["equals"]), (&json!(false), &json!("kids")), "{body}");
    }
    let add = async |params: Value| command(&server, &owner, "profiles.add", "profiles/all", None, params).await;
    let of = async |name: &str| {
        let id = id_of(&server, name).await;
        let all = server.sign_in("owner").await.get_module_switches(&id).await.unwrap();
        all.modules.iter().flat_map(|m| &m.switches).map(|s| (s.off, s.new)).collect::<Vec<_>>()
    };
    let (status, answer) =
        add(json!({"role": "kids", "name": "lea", "switch-echo.loud": true, "switch-echo.far": false})).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(of("lea").await, [(false, false), (true, false)]);
    // A page from before the module came says nothing of them: they are off, and still to be decided on.
    assert_eq!(add(json!({"role": "kids", "name": "tim"})).await.0, StatusCode::OK);
    assert_eq!(of("tim").await, [(true, true), (true, true)]);
    // A grown-up has them on, whatever a field that wasn't shown says.
    let grown = json!({"role": "adult", "name": "max", "password": "a long password", "switch-echo.loud": false});
    assert_eq!(add(grown).await.0, StatusCode::OK);
    assert_eq!(of("max").await, [(false, true), (false, true)]);

    // A switch that comes with an update is off and new for a child, and what was decided on stays.
    let more = json!({"version": "1.1.0", "declares": {"parental": [{"id": "loud", "label": "Loud echoes"},
        {"id": "far", "label": "Far echoes"}, {"id": "shop", "label": "Shop"}]}});
    let file = package::package(dir.path(), &package::manifest("echo", &[], more), &[]);
    server.modules.install_trusted(&file, &wms_modules::Actor::default()).await.unwrap();
    assert_eq!(of("lea").await, [(false, false), (true, false), (true, true)]);
    assert_eq!(of("max").await, [(false, true), (false, true), (false, true)]);
}
