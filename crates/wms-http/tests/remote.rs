// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Remote access, through the same typed client the apps use. Everything is on 127.0.0.1: no router is asked, no name
//! server and no certificate authority.

#![allow(clippy::unwrap_used)]

mod support;

use std::net::TcpListener;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn problem<T: std::fmt::Debug>(result: Result<T, Error>) -> Problem {
    match result {
        Err(Error::Problem(problem)) => *problem,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    problem(result).code
}

async fn add_adult(owner: &Client<Wire>) {
    let password = Some(PASSWORD.into_secret());
    owner
        .create_account(&NewAccount { name: "adult".into(), password, role: Role::Adult, picture: None })
        .await
        .unwrap();
}

/// Turns remote access on with an address from outside.
fn with_address() -> RemoteChange {
    RemoteChange {
        enabled: Some(true),
        method: Some("router".into()),
        public_url: Some("https://media.example.com".into()),
        ..RemoteChange::default()
    }
}

#[tokio::test]
async fn only_administrators_ask_or_change() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add_adult(&owner).await;
    let adult = server.sign_in("adult").await;
    let away = server.away();
    let test = RemoteTestStart { address: "https://media.example.com".into() };
    assert_eq!(code(adult.get_remote().await), "forbidden");
    assert_eq!(code(adult.change_remote(&RemoteChange::default()).await), "forbidden");
    assert_eq!(code(adult.check_remote().await), "forbidden");
    assert_eq!(code(adult.look_for_router().await), "forbidden");
    assert_eq!(code(adult.obtain_certificate().await), "forbidden");
    assert_eq!(code(adult.clear_remote_lockouts().await), "forbidden");
    assert_eq!(code(adult.end_plain_sessions().await), "forbidden");
    assert_eq!(code(adult.start_remote_test(&test).await), "forbidden");
    assert_eq!(code(away.get_remote().await), "signed_out");
    assert_eq!(code(away.change_remote(&RemoteChange::default()).await), "signed_out");
    assert_eq!(code(away.check_remote().await), "signed_out");
    assert_eq!(code(away.look_for_router().await), "signed_out");
    assert_eq!(code(away.obtain_certificate().await), "signed_out");
    assert_eq!(code(away.clear_remote_lockouts().await), "signed_out");
    assert_eq!(code(away.end_plain_sessions().await), "signed_out");
    assert_eq!(code(away.start_remote_test(&test).await), "signed_out");
}

#[tokio::test]
async fn it_starts_off_and_says_so() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    let view = owner.get_remote().await.unwrap();
    let s = &view.settings;
    assert!(!s.enabled && s.method.is_empty() && s.public_url.is_empty() && !s.allow_plain_away);
    assert_eq!((s.https_mode, s.https_port, s.external_port, s.max_height), (HttpsMode::Off, 9443, 443, 0));
    assert!(!view.forced);
    assert_eq!(view.standing.level, StandingLevel::Good);
    assert_eq!(view.standing.subject, "Home network only");
    assert!(view.standing.warning.is_none());
    assert_eq!(owner.get_server().await.unwrap().open_unencrypted, None);
    assert_eq!(view.routes.len(), 1);
    assert_eq!(view.routes[0].kind, RemoteRouteKind::Home);
    assert_eq!((view.you.place, view.you.via.as_str()), (ClientPlace::Machine, "http"));
    assert_eq!(view.home_port, server.address.port().to_string());
    assert!(!view.https.running && !view.mapping.on && !view.mapping.working);
    assert!(view.addresses.is_empty() && view.test.is_none() && view.last_proof.is_none() && view.router.is_none());
    assert_eq!(view.plain_sessions, 0);
    // From the home network the same request is from the home network.
    let home = server.home().get_remote().await;
    assert_eq!(code(home), "signed_out", "a token is needed all the same");
}

#[tokio::test]
async fn a_change_keeps_what_it_does_not_name() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    let view = owner.change_remote(&with_address()).await.unwrap();
    assert!(view.settings.enabled && view.settings.method == "router");
    assert_eq!(view.public_url, "https://media.example.com");
    assert_eq!(view.addresses, ["https://media.example.com"]);
    assert!(view.error.is_none());
    let https = view.routes.iter().find(|r| r.kind == RemoteRouteKind::Https).unwrap();
    assert_eq!((https.state, https.urls.clone()), (RouteState::Waiting, vec!["https://media.example.com".to_owned()]));
    assert_eq!(view.standing.level, StandingLevel::Waiting);
    assert_eq!(view.standing.subject, "Reachable away from home: not yet");

    let limits = RemoteChange { max_height: Some(720), max_bitrate: Some(" 4M ".into()), ..RemoteChange::default() };
    let view = owner.change_remote(&limits).await.unwrap();
    assert!(view.settings.enabled, "what isn't named stays");
    assert_eq!((view.settings.max_height, view.settings.max_bitrate.as_str()), (720, "4M"));
    assert_eq!(owner.get_remote().await.unwrap().settings, view.settings, "kept");

    let off = RemoteChange { enabled: Some(false), ..RemoteChange::default() };
    let view = owner.change_remote(&off).await.unwrap();
    assert_eq!(view.standing.subject, "Home network only");
    assert!(view.addresses.is_empty(), "nothing is offered while it's off");
}

#[tokio::test]
async fn settings_that_cannot_be_used_are_refused_and_not_kept() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    let temp = std::env::temp_dir();
    let wrong = [
        RemoteChange { method: Some("carrier-pigeon".into()), ..Default::default() },
        RemoteChange { public_url: Some("http://media.example.com".into()), ..Default::default() },
        RemoteChange { public_url: Some("https://media.example.com/path".into()), ..Default::default() },
        RemoteChange { trusted_proxies: Some("not a network".into()), ..Default::default() },
        RemoteChange { max_height: Some(100), ..Default::default() },
        RemoteChange { max_bitrate: Some("100k".into()), ..Default::default() },
        RemoteChange { https_port: Some(i32::from(server.address.port())), ..Default::default() },
        RemoteChange { email: Some("nobody".into()), ..Default::default() },
        RemoteChange { https_mode: Some(HttpsMode::Acme), ..Default::default() },
        RemoteChange {
            https_mode: Some(HttpsMode::Acme),
            domain: Some("media.example.com".into()),
            ..Default::default()
        },
        RemoteChange {
            https_mode: Some(HttpsMode::Cert),
            cert_file: Some("relative.pem".into()),
            ..Default::default()
        },
        RemoteChange { port_mapping: Some(true), ..Default::default() },
        RemoteChange {
            cert_file: Some(temp.join("a.pem").display().to_string()),
            https_mode: Some(HttpsMode::Cert),
            key_file: Some("key.pem".into()),
            ..Default::default()
        },
    ];
    for change in wrong {
        let refused = problem(owner.change_remote(&change).await);
        assert_eq!((refused.code.as_str(), i64::from(refused.status)), ("invalid", 400), "{change:?}");
        assert!(refused.detail.is_some(), "{change:?}");
    }
    assert_eq!(owner.get_remote().await.unwrap().settings.method, "", "nothing was kept");
    // Let's Encrypt asks for its agreement to be accepted.
    let acme = RemoteChange {
        https_mode: Some(HttpsMode::Acme),
        domain: Some("Media.Example.com".into()),
        accept_terms: Some(true),
        enabled: Some(false),
        ..Default::default()
    };
    let view = owner.change_remote(&acme).await.unwrap();
    assert_eq!((view.settings.https_mode, view.settings.domain.as_str()), (HttpsMode::Acme, "media.example.com"));
    // With a domain and no address of its own, the domain is the address.
    assert_eq!(view.public_url, "https://media.example.com");
}

#[tokio::test]
async fn unencrypted_connections_take_a_warning_accepted_and_the_password() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    let on = RemoteChange { enabled: Some(true), allow_plain_away: Some(true), ..Default::default() };
    assert_eq!(code(owner.change_remote(&on).await), "accept_needed");
    let accepted = RemoteChange { accept_plain_away: Some(true), ..on.clone() };
    assert_eq!(code(owner.change_remote(&accepted).await), "confirm_needed", "the password has to be given again");
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let view = owner.change_remote(&accepted).await.unwrap();
    assert!(view.settings.allow_plain_away && view.ended.is_none());
    assert!(view.standing.warning.is_some_and(|w| w.contains("Unencrypted connections")));
    assert!(view.routes.iter().any(|r| r.kind == RemoteRouteKind::Plain));
    // Administrators see it wherever they are; nobody else is told.
    assert_eq!(owner.get_server().await.unwrap().open_unencrypted, Some(true));
    assert_eq!(server.client().get_server().await.unwrap().open_unencrypted, None);
    // Someone signs in from away in the clear. Refusing that again ends it, as its token was readable on the way.
    let clear = server.saying(&[("x-forwarded-for", "192.0.2.1"), ("x-forwarded-proto", "http")]);
    owner
        .change_remote(&RemoteChange { trusted_proxies: Some("127.0.0.1".into()), ..Default::default() })
        .await
        .unwrap();
    let sign_in = Credentials {
        name: "owner".into(),
        password: Some(PASSWORD.into_secret()),
        code: None,
        device: "phone".into(),
    };
    let phone = clear.create_session(&sign_in).await.unwrap();
    assert_eq!(owner.get_remote().await.unwrap().plain_sessions, 1);
    let off = RemoteChange { allow_plain_away: Some(false), ..Default::default() };
    let view = owner.change_remote(&off).await.unwrap();
    assert_eq!((view.ended, view.plain_sessions), (Some(1), 0));
    assert_eq!(code(clear.create_session(&sign_in).await), "encrypted_only");
    assert_eq!(code(server.home().with_token(phone.token).get_me().await), "signed_out");
    assert!(view.standing.warning.is_none());
    assert_eq!(owner.end_plain_sessions().await.unwrap().ended, 0);
}

#[tokio::test]
async fn the_outside_test_is_a_secret_address_that_something_outside_must_visit() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    let test = RemoteTestStart { address: "https://media.example.com".into() };
    let refused = problem(owner.start_remote_test(&test).await);
    assert_eq!((refused.code.as_str(), i64::from(refused.status)), ("no_address", 400));
    owner.change_remote(&with_address()).await.unwrap();
    let elsewhere = RemoteTestStart { address: "https://other.example.com".into() };
    assert_eq!(code(owner.start_remote_test(&elsewhere).await), "no_address", "only the status's own addresses");

    let started = owner.start_remote_test(&test).await.unwrap();
    let path = started.url.strip_prefix("https://media.example.com").unwrap().to_owned();
    assert!(path.starts_with("/api/v2/reach/") && path.len() > 30, "{path}");
    assert!(owner.get_remote().await.unwrap().test.is_some_and(|t| t.url == started.url && t.hit.is_none()));

    // Something else's address looks like any missing page.
    let (status, _, _) = server.raw("GET", "/api/v2/reach/made-up", None, None).await;
    assert_eq!(status.as_u16(), 404);
    // From this computer it answers, and proves nothing.
    let (status, headers, page) = server.raw("GET", &path, None, None).await;
    assert_eq!(status.as_u16(), 200);
    assert!(page.contains("This device is at home") && !page.contains("Settings, Remote"), "{page}");
    assert_eq!(headers["cache-control"], "no-store");
    let view = owner.get_remote().await.unwrap();
    let hit = view.test.unwrap().hit.unwrap();
    assert_eq!((hit.place, hit.proof), (ClientPlace::Machine, false));
    assert!(view.last_proof.is_none());

    // From outside it proves the way in.
    let (status, _, page) = server.send("GET", &path, &support::AWAY).await;
    assert_eq!(status.as_u16(), 200);
    assert!(page.contains("It works!"), "{page}");
    let view = owner.get_remote().await.unwrap();
    assert!(view.last_proof.as_ref().is_some_and(|p| p.proof && p.place == ClientPlace::Internet));
    assert_eq!(view.standing.subject, "Reachable away from home: yes");
    // A later visit from home doesn't take it back.
    server.raw("GET", &path, None, None).await;
    assert!(owner.get_remote().await.unwrap().test.unwrap().hit.unwrap().proof);

    // The test proved the old way in, not another.
    let proxy = RemoteChange { method: Some("proxy".into()), ..Default::default() };
    assert!(owner.change_remote(&proxy).await.unwrap().last_proof.is_none());
}

#[tokio::test]
async fn the_checklist_stops_without_an_address_and_goes_on_with_one() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    let steps = owner.check_remote().await.unwrap().steps;
    assert_eq!(steps.len(), 1);
    assert_eq!((steps[0].name.as_str(), steps[0].state), ("Outside address", RemoteStepState::Fail));
    // An address in the house, that nothing answers at.
    let here =
        RemoteChange { enabled: Some(true), public_url: Some("https://127.0.0.1:1".into()), ..Default::default() };
    owner.change_remote(&here).await.unwrap();
    let steps = owner.check_remote().await.unwrap().steps;
    let names: Vec<_> = steps.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Domain name", "Answer"]);
    assert_eq!(steps[0].state, RemoteStepState::Fail, "an address inside a home network: {steps:?}");
    assert_eq!(steps[1].state, RemoteStepState::Warn, "not reaching oneself proves nothing: {steps:?}");
}

#[tokio::test]
async fn the_router_is_looked_for_and_remembered_and_nothing_else_is_asked() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    let found = owner.look_for_router().await.unwrap();
    assert!(!found.found && found.error.is_some());
    assert_eq!(owner.get_remote().await.unwrap().router.unwrap().error, found.error);
    // A certificate can't be asked for while HTTPS isn't on with Let's Encrypt.
    let refused = problem(owner.obtain_certificate().await);
    assert_eq!((refused.code.as_str(), i64::from(refused.status)), ("not_acme", 400));
}

#[tokio::test]
async fn lockouts_after_wrong_passwords_can_be_cleared() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    add_adult(&owner).await;
    let wrong = Credentials {
        name: "adult".into(),
        password: Some("not-it-at-all".into_secret()),
        code: None,
        device: "test".into(),
    };
    let mut last = String::new();
    for _ in 0..8 {
        last = code(server.client().create_session(&wrong).await);
    }
    assert_eq!(last, "too_many_tries");
    let right = Credentials { password: Some(PASSWORD.into_secret()), ..wrong.clone() };
    assert_eq!(code(server.client().create_session(&right).await), "too_many_tries");
    owner.clear_remote_lockouts().await.unwrap();
    server.client().create_session(&right).await.unwrap();
}

#[tokio::test]
async fn the_standing_is_for_anyone_signed_in_and_for_this_computer() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    add_adult(&owner).await;
    let adult = server.sign_in("adult").await;
    // The tray asks from this computer without an account.
    let tray = server.client().get_remote_status().await.unwrap();
    assert_eq!(tray.standing.subject, "Home network only");
    assert_eq!(tray.public_url, "");
    assert_eq!(code(server.away().get_remote_status().await), "home_only");
    assert_eq!(code(server.home().get_remote_status().await), "signed_out");
    assert_eq!(adult.get_remote_status().await.unwrap().standing, tray.standing);

    // A way in that is broken: the words for administrators say what, the others' don't name files.
    let missing = std::env::temp_dir().join("wms-no-such-certificate.pem");
    let broken = RemoteChange {
        enabled: Some(true),
        https_mode: Some(HttpsMode::Cert),
        cert_file: Some(missing.display().to_string()),
        key_file: Some(missing.display().to_string()),
        ..Default::default()
    };
    let view = owner.change_remote(&broken).await.unwrap();
    assert!(view.error.is_some(), "saved all the same, and said");
    assert!(!view.https.running && view.https.error.is_some());
    assert_eq!(view.standing.level, StandingLevel::Fault);
    let admin = owner.get_remote_status().await.unwrap().standing;
    let user = adult.get_remote_status().await.unwrap().standing;
    assert_eq!((admin.level, user.level), (StandingLevel::Fault, StandingLevel::Fault));
    assert!(admin.summary.contains("HTTPS port"), "{}", admin.summary);
    assert!(user.summary.contains("An administrator can see what") && !user.summary.contains("certificate"));
    assert_eq!(server.client().get_remote_status().await.unwrap().standing.level, StandingLevel::Fault);
}

#[tokio::test]
async fn the_encrypted_port_opens_serves_and_closes() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    let made = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_string()]).unwrap();
    let folder = tempfile::tempdir().unwrap();
    let (cert, key) = (folder.path().join("cert.pem"), folder.path().join("key.pem"));
    std::fs::write(&cert, made.cert.pem()).unwrap();
    std::fs::write(&key, made.signing_key.serialize_pem()).unwrap();
    let port = {
        let probe = TcpListener::bind("127.0.0.1:0").unwrap();
        i32::from(probe.local_addr().unwrap().port())
    };
    let on = RemoteChange {
        enabled: Some(true),
        public_url: Some(format!("https://127.0.0.1:{port}")),
        https_mode: Some(HttpsMode::Cert),
        https_port: Some(port),
        cert_file: Some(cert.display().to_string()),
        key_file: Some(key.display().to_string()),
        ..Default::default()
    };
    let view = owner.change_remote(&on).await.unwrap();
    assert!(view.error.is_none(), "{:?}", view.error);
    assert!(view.https.running);
    assert_eq!(view.https.port, port);
    let certificate = view.https.certificate.unwrap();
    assert!(certificate.self_signed && certificate.days_left > 300);
    assert!(view.notices.iter().any(|n| n.text.contains("self-signed")));

    // The same answers come over the encrypted port, and the outside test knows it came that way.
    let started =
        owner.start_remote_test(&RemoteTestStart { address: format!("https://127.0.0.1:{port}") }).await.unwrap();
    let mut options = wms_net::Options::new("remote-test");
    options.extra_roots = vec![made.cert.der().to_vec()];
    let client = wms_net::Client::new(options).unwrap();
    let answer = client.send(wms_net::Request::get(started.url.parse().unwrap())).await.unwrap();
    assert_eq!(answer.status().as_u16(), 200);
    let hit = owner.get_remote().await.unwrap().test.unwrap().hit.unwrap();
    assert_eq!(hit.via, "https");
    let missing = client
        .send(wms_net::Request::get(format!("https://127.0.0.1:{port}/api/v2/reach/nope").parse().unwrap()))
        .await
        .unwrap();
    assert_eq!(missing.status().as_u16(), 404);

    let off = RemoteChange { https_mode: Some(HttpsMode::Off), ..Default::default() };
    let view = owner.change_remote(&off).await.unwrap();
    assert!(!view.https.running);
    let mut open = true;
    for _ in 0..40 {
        open = tokio::net::TcpStream::connect(("127.0.0.1", u16::try_from(port).unwrap())).await.is_ok();
        if !open {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(!open, "the port is closed");
}

#[tokio::test]
async fn without_the_service_every_operation_that_needs_it_says_so() {
    let server = Server::start_bare().await;
    let owner = server.owner().await;
    let gone = |p: Problem| (p.code, i64::from(p.status));
    let want = ("unavailable".to_owned(), 503);
    assert_eq!(gone(problem(owner.get_remote().await)), want);
    assert_eq!(gone(problem(owner.change_remote(&RemoteChange::default()).await)), want);
    assert_eq!(gone(problem(owner.get_remote_status().await)), want);
    assert_eq!(gone(problem(owner.check_remote().await)), want);
    assert_eq!(gone(problem(owner.look_for_router().await)), want);
    assert_eq!(gone(problem(owner.obtain_certificate().await)), want);
    let test = RemoteTestStart { address: "https://media.example.com".into() };
    assert_eq!(gone(problem(owner.start_remote_test(&test).await)), want);
    // These two are the sign-in rules' and the sessions', not the service's.
    owner.clear_remote_lockouts().await.unwrap();
    assert_eq!(owner.end_plain_sessions().await.unwrap().ended, 0);
}

#[tokio::test]
async fn nobody_away_gets_in_until_the_owner_opens_the_server() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    // Not to sign in, not to ask anything, and not for a page. The home network notices nothing.
    let sign_in =
        Credentials { name: "owner".into(), password: Some(PASSWORD.into_secret()), code: None, device: "test".into() };
    assert_eq!(code(server.away().create_session(&sign_in).await), "home_only");
    assert_eq!(code(server.away().get_health().await), "home_only");
    let (status, _, page) = server.send("GET", "/", &support::AWAY).await;
    assert_eq!((status.as_u16(), page.as_str()), (403, "This server is only available on its home network.\n"));
    server.home().create_session(&sign_in).await.unwrap();

    owner.change_remote(&with_address()).await.unwrap();
    server.away().create_session(&sign_in).await.unwrap();
    // In the clear only once the owner accepted that, and not where it can be sent to the encrypted address.
    let clear = [("x-forwarded-for", "192.0.2.1")];
    let (status, headers, _) = server.send("GET", "/movies?sort=new", &clear).await;
    assert_eq!(
        (status.as_u16(), &headers["location"]),
        (308, &"https://media.example.com/movies?sort=new".parse().unwrap())
    );
    let (status, _, text) = server.send("POST", "/api/v2/sessions", &clear).await;
    assert!(status.as_u16() == 403 && text.contains("encrypted_only"), "{text}");

    owner.change_remote(&RemoteChange { enabled: Some(false), ..RemoteChange::default() }).await.unwrap();
    assert_eq!(code(server.away().create_session(&sign_in).await), "home_only");
}
