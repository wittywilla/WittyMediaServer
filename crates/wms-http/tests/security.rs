// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who has to use two-factor sign-in, what administrators are told to look at, and letting one of those who wait try
//! again.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{BASE_PATH, Client, Error, types::*};
use wms_api::{Auth, OPERATIONS};

/// The code of the problem a call ended in.
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn add(owner: &Client<Wire>, name: &str, password: Option<&str>, role: Role) -> Account {
    let new = NewAccount { name: name.into(), password: password.map(IntoSecret::into_secret), role, picture: None };
    owner.create_account(&new).await.unwrap()
}

async fn confirm(client: &Client<Wire>) {
    client.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
}

fn typed(name: &str, password: &str) -> Credentials {
    Credentials { name: name.into(), password: Some(password.into_secret()), code: None, device: "test".into() }
}

/// Sets two-factor sign-in up, as someone does with an authenticator app. The session stays confirmed.
async fn set_up(client: &Client<Wire>) -> Vec<String> {
    confirm(client).await;
    let setup = client.start_two_factor().await.unwrap();
    let now = TwoFactorCode { code: wms_core::current_code(&setup.secret) };
    client.turn_on_two_factor(&now).await.unwrap().codes
}

const ADMINS: TwoFactorRulesChange = TwoFactorRulesChange { admins: Some(true), away: None };
const AWAY: TwoFactorRulesChange = TwoFactorRulesChange { admins: None, away: Some(true) };

#[tokio::test]
async fn only_a_confirmed_administrator_who_has_it_makes_the_rule() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Some(PASSWORD), Role::Adult).await;
    let adult = server.sign_in("adult").await;
    assert_eq!(code(adult.get_two_factor_rules().await), "forbidden");
    assert_eq!(code(adult.change_two_factor_rules(&ADMINS).await), "forbidden");
    assert_eq!(code(server.client().change_two_factor_rules(&ADMINS).await), "signed_out");

    assert_eq!(code(owner.change_two_factor_rules(&ADMINS).await), "confirm_needed");
    confirm(&owner).await;
    assert_eq!(code(owner.change_two_factor_rules(&ADMINS).await), "conflict", "they'd shut themselves out");
    assert_eq!(code(owner.change_two_factor_rules(&AWAY).await), "conflict");
    let rules = owner.get_two_factor_rules().await.unwrap();
    assert!(!rules.admins && !rules.away);

    set_up(&owner).await;
    let rules = owner.change_two_factor_rules(&ADMINS).await.unwrap();
    assert!(rules.admins && !rules.away);
    let rules = owner.change_two_factor_rules(&AWAY).await.unwrap();
    assert!(rules.admins && rules.away, "what is left out stays");
}

#[tokio::test]
async fn an_administrator_without_it_reaches_nothing_but_the_setup() {
    let server = Server::start().await;
    let owner = server.owner().await;
    confirm(&owner).await;
    add(&owner, "second", Some(PASSWORD), Role::Admin).await;
    let before = server.token("second").await;
    let mut listening = server.listen(&before, None).await;
    set_up(&owner).await;
    owner.change_two_factor_rules(&ADMINS).await.unwrap();

    // What was open under the rule ends, and a sign-in from before it is held to it too.
    while listening.next().await.is_some() {}
    let early = server.client().with_token(before);
    assert_eq!(code(early.list_accounts().await), "two_factor_setup");

    let token = server.token("second").await;
    let allowed =
        ["getMe", "getMySecurity", "confirmMe", "getTwoFactor", "startTwoFactor", "turnOnTwoFactor", "keepInBrowser"];
    for operation in OPERATIONS.iter().filter(|o| o.auth != Auth::Public && !allowed.contains(&o.id)) {
        let path = operation.path.split('/').map(|p| if p.starts_with('{') { "999999" } else { p });
        let path = format!("{BASE_PATH}{}", path.collect::<Vec<_>>().join("/"));
        let (status, _, body) = server.raw(operation.method, &path, Some(token.expose()), None).await;
        assert_eq!(status.as_u16(), 403, "{} let them in: {body}", operation.id);
        if operation.method != "HEAD" {
            assert!(body.contains("two_factor_setup"), "{}: {body}", operation.id);
        }
    }

    let second = server.client().with_token(token);
    let mine = second.get_my_security().await.unwrap();
    assert!(mine.setup_needed && mine.two_factor_asked);
    assert!(!second.get_me().await.unwrap().two_factor);
    set_up(&second).await;
    let mine = second.get_my_security().await.unwrap();
    assert!(!mine.setup_needed && mine.two_factor_asked);
    second.list_accounts().await.unwrap();

    // Without it again, they are back to setting it up; and the sign-in itself can still be ended.
    second.turn_off_two_factor().await.unwrap();
    assert_eq!(code(second.list_accounts().await), "two_factor_setup");
    let others = owner.list_sessions().await.unwrap().sessions;
    let owners = others.iter().find(|s| s.account_name == "owner").unwrap();
    assert_eq!(code(second.delete_session(&owners.id).await), "two_factor_setup", "not someone else's");
    second.delete_session("current").await.unwrap();
    assert_eq!(code(second.get_me().await), "signed_out");
}

#[tokio::test]
async fn the_last_administrator_gets_back_in_from_the_servers_own_computer() {
    let server = Server::start().await;
    let owner = server.owner().await;
    set_up(&owner).await;
    owner.change_two_factor_rules(&ADMINS).await.unwrap();

    // The phone and the codes are gone: `reset-2fa`, then the password alone leads to setting it up.
    server.db.write(|tx| wms_core::reset_two_factor_by_name(tx, "owner")).await.unwrap();
    assert_eq!(code(owner.get_me().await), "signed_out");
    let again = server.sign_in("owner").await;
    assert_eq!(code(again.get_two_factor_rules().await), "two_factor_setup");
    // `reset-2fa-rule` lifts it, beside the running server.
    server.db.write(|tx| wms_core::lift_two_factor_rules(tx)).await.unwrap();
    let rules = again.get_two_factor_rules().await.unwrap();
    assert!(!rules.admins && !rules.away);
}

#[tokio::test]
async fn away_from_home_everyone_needs_it_and_kids_stay_at_home() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Some(PASSWORD), Role::Adult).await;
    add(&owner, "kid", Some(PASSWORD), Role::Kids).await;
    set_up(&owner).await;
    owner.change_two_factor_rules(&AWAY).await.unwrap();

    let adult = server.token("adult").await;
    server.client().with_token(adult.clone()).list_libraries().await.unwrap();
    let out = server.away().with_token(adult);
    assert_eq!(code(out.list_libraries().await), "two_factor_setup", "the same sign-in, away");
    assert!(out.get_my_security().await.unwrap().setup_needed);

    let kid = server.token("kid").await;
    server.client().with_token(kid.clone()).list_libraries().await.unwrap();
    let out = server.away().with_token(kid);
    assert_eq!(code(out.list_libraries().await), "two_factor_away");
    assert!(!out.get_my_security().await.unwrap().setup_needed, "there is nothing they could set up");
    assert_eq!(code(server.away().create_session(&typed("kid", PASSWORD)).await), "two_factor_away");
    // Whether the password was right is told only to who knew it.
    assert_eq!(code(server.away().create_session(&typed("kid", "not the password")).await), "wrong_password");
}

#[tokio::test]
async fn administrators_are_told_what_to_look_at() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let guest = add(&owner, "guest", None, Role::Guest).await;
    add(&owner, "adult", Some(PASSWORD), Role::Adult).await;
    assert_eq!(code(server.sign_in("adult").await.list_security_findings().await), "forbidden");
    assert_eq!(code(server.client().list_security_findings().await), "signed_out");

    let kinds = |list: SecurityFindingList| list.findings.into_iter().map(|f| f.kind).collect::<Vec<_>>();
    // A test server can be reached from away.
    let found = owner.list_security_findings().await.unwrap();
    let bare = found.findings.iter().find(|f| f.kind == SecurityFindingKind::NoPassword).unwrap();
    assert_eq!((bare.account_id.as_deref(), bare.account_name.as_deref()), (Some(&*guest.id), Some("guest")));
    assert_eq!(
        kinds(found),
        [SecurityFindingKind::OpenAway, SecurityFindingKind::AdminWithoutTwoFactor, SecurityFindingKind::NoPassword]
    );

    // A child who signs in with a tap is as it should be, but without a parents' PIN.
    add(&owner, "kid", None, Role::Kids).await;
    owner.delete_account(&guest.id).await.unwrap();
    set_up(&owner).await;
    assert_eq!(kinds(owner.list_security_findings().await.unwrap()), [SecurityFindingKind::NoParentsPin]);
    let pin = SettingsChange { parents_pin: Some("4321".into_secret()), ..Default::default() };
    owner.change_settings(&pin).await.unwrap();
    assert_eq!(kinds(owner.list_security_findings().await.unwrap()), []);
}

#[tokio::test]
async fn a_server_that_is_closed_isnt_said_to_be_open() {
    let server = Server::start_closed().await;
    let owner = server.owner().await;
    let found = owner.list_security_findings().await.unwrap().findings;
    assert_eq!(found.iter().map(|f| f.kind).collect::<Vec<_>>(), [SecurityFindingKind::AdminWithoutTwoFactor]);
}

#[tokio::test]
async fn one_who_waits_is_let_go_and_what_was_typed_is_never_shown() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Some(PASSWORD), Role::Adult).await;
    let adult = server.sign_in("adult").await;
    let away = server.away();
    // Somebody typed their password where the name goes, over and over.
    for _ in 0..5 {
        assert_eq!(code(away.create_session(&typed("my secret word", "x")).await), "wrong_password");
    }
    // Twice more, each after its wait, so that the last one is long enough to look at.
    for wait in [1100, 2100] {
        tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
        assert_eq!(code(away.create_session(&typed("my secret word", "x")).await), "wrong_password");
    }
    let report = owner.get_security().await.unwrap();
    assert!(!format!("{report:?}").contains("my secret word"), "{report:?}");
    let locked = report.lockouts.iter().find(|l| l.address.is_some()).unwrap();
    assert!(locked.since <= locked.until, "{locked:?}");

    let that = LockoutChoice { address: locked.address.clone(), name: None };
    assert_eq!(code(adult.clear_lockout(&that).await), "forbidden");
    assert_eq!(code(server.client().clear_lockout(&that).await), "signed_out");
    let both = LockoutChoice { name: Some("adult".into()), ..that.clone() };
    assert_eq!(code(owner.clear_lockout(&both).await), "invalid");
    assert_eq!(code(owner.clear_lockout(&LockoutChoice { address: None, name: None }).await), "invalid");
    let nobody = LockoutChoice { address: None, name: Some("my secret word".into()) };
    assert_eq!(code(owner.clear_lockout(&nobody).await), "not_found", "no such account");

    owner.clear_lockout(&that).await.unwrap();
    assert!(owner.get_security().await.unwrap().lockouts.is_empty());
    assert_eq!(code(owner.clear_lockout(&that).await), "not_found", "nobody waits now");
}
