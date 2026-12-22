// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! New recovery codes without turning two-factor sign-in off, and leaving a profile kept on its device.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

const PIN: &str = "2468";

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn add(owner: &Client<Wire>, name: &str, role: Role) -> Account {
    let password = Some(PASSWORD.into_secret());
    owner.create_account(&NewAccount { name: name.into(), password, role, picture: None }).await.unwrap()
}

fn by_password(password: &str) -> RecoveryCodesRequest {
    RecoveryCodesRequest { password: Some(password.into_secret()), code: None }
}

fn by_code(code: &str) -> RecoveryCodesRequest {
    RecoveryCodesRequest { password: None, code: Some(code.into()) }
}

/// Turns the owner's two-factor sign-in on: the recovery codes.
async fn turned_on(owner: &Client<Wire>) -> Vec<String> {
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    let setup = owner.start_two_factor().await.unwrap();
    let now = TwoFactorCode { code: wms_core::current_code(&setup.secret) };
    owner.turn_on_two_factor(&now).await.unwrap().codes
}

async fn sign_in(server: &Server, code: &str) -> Result<SignedIn, Error> {
    let with = Credentials {
        name: "owner".into(),
        password: Some(PASSWORD.into_secret()),
        code: Some(code.into()),
        device: "d".into(),
    };
    server.client().create_session(&with).await
}

#[tokio::test]
async fn new_recovery_codes_take_the_place_of_the_old_ones() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(code(owner.renew_recovery_codes(&by_password(PASSWORD)).await), "conflict", "it is off");
    let old = turned_on(&owner).await;

    // Neither or both, a wrong password and a wrong code change nothing.
    let none = RecoveryCodesRequest { password: None, code: None };
    assert_eq!(code(owner.renew_recovery_codes(&none).await), "invalid");
    let both = RecoveryCodesRequest { code: Some(old[0].clone()), ..by_password(PASSWORD) };
    assert_eq!(code(owner.renew_recovery_codes(&both).await), "invalid");
    assert_eq!(code(owner.renew_recovery_codes(&by_password("not the password")).await), "wrong_password");
    assert_eq!(code(owner.renew_recovery_codes(&by_code("aaaaa-aaaaa")).await), "code_wrong");
    assert_eq!(owner.get_two_factor().await.unwrap().recovery_left, 8);
    sign_in(&server, &old[0]).await.expect("the old codes still work");

    // With the password.
    let new = owner.renew_recovery_codes(&by_password(PASSWORD)).await.unwrap().codes;
    assert_eq!(new.len(), 8);
    let state = owner.get_two_factor().await.unwrap();
    assert_eq!((state.on, state.recovery_left), (true, 8), "it stays on");
    assert_eq!(code(sign_in(&server, &old[1]).await), "code_wrong", "the old ones are gone");
    sign_in(&server, &new[0]).await.unwrap();

    // With a code, which is then gone like the rest.
    let newer = owner.renew_recovery_codes(&by_code(&new[1])).await.unwrap().codes;
    assert_eq!(owner.get_two_factor().await.unwrap().recovery_left, 8);
    assert!(!newer.contains(&new[1]));
    owner.get_me().await.expect("this device stays signed in");
}

#[tokio::test]
async fn recovery_codes_cant_be_had_by_guessing_or_by_a_child() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "kid", Role::Kids).await;
    turned_on(&owner).await;
    let child = server.sign_in("kid").await;
    assert_eq!(code(child.renew_recovery_codes(&by_password(PASSWORD)).await), "forbidden");
    assert_eq!(code(server.client().renew_recovery_codes(&by_password(PASSWORD)).await), "signed_out");
    let mut answers = vec![];
    for _ in 0..7 {
        answers.push(code(owner.renew_recovery_codes(&by_code("bbbbb-bbbbb")).await));
    }
    assert_eq!(answers[0], "code_wrong");
    assert_eq!(answers[6], "too_many_tries", "{answers:?}");
    assert_eq!(code(owner.renew_recovery_codes(&by_password(PASSWORD)).await), "too_many_tries", "nor the other way");
    assert_eq!(owner.get_two_factor().await.unwrap().recovery_left, 8);
}

fn pin(pin: &str) -> LeaveProfile {
    LeaveProfile { parents_pin: pin.into_secret() }
}

/// A server with a parents' PIN, an owner and a child kept on its device.
async fn family() -> (Server, Client<Wire>, Account) {
    let server = Server::start().await;
    let owner = server.owner().await;
    let change = SettingsChange { parents_pin: Some(PIN.into_secret()), ..Default::default() };
    owner.change_settings(&change).await.unwrap();
    let kid = add(&owner, "kid", Role::Kids).await;
    (server, owner, kid)
}

#[tokio::test]
async fn a_kept_profile_is_left_with_the_parents_pin() {
    let (server, owner, kid) = family().await;
    let (child, elsewhere) = (server.sign_in("kid").await, server.sign_in("kid").await);
    assert_eq!(code(child.delete_session("current").await), "parents_pin");
    assert_eq!(code(child.leave_kept_profile(&pin("1357")).await), "wrong_pin");
    assert_eq!(code(child.leave_kept_profile(&pin("1")).await), "invalid");
    child.get_me().await.expect("still signed in after a wrong PIN");
    child.leave_kept_profile(&pin(PIN)).await.unwrap();
    assert_eq!(code(child.get_me().await), "signed_out");
    elsewhere.get_me().await.expect("only this device");

    // One that isn't kept signs out as usual, and so do adults.
    let limits = owner.get_limits(&kid.id).await.unwrap();
    owner.set_limits(&kid.id, &Limits { kept_on_device: None, ..limits }).await.unwrap();
    assert_eq!(code(elsewhere.leave_kept_profile(&pin(PIN)).await), "conflict");
    elsewhere.get_me().await.expect("still signed in");
    elsewhere.delete_session("current").await.unwrap();
    assert_eq!(code(owner.leave_kept_profile(&pin(PIN)).await), "conflict");
    assert_eq!(code(server.client().leave_kept_profile(&pin(PIN)).await), "signed_out");
}

#[tokio::test]
async fn the_pin_cant_be_guessed_by_leaving() {
    let (server, _owner, _) = family().await;
    let child = server.sign_in("kid").await;
    let mut answers = vec![];
    for n in 0..7 {
        answers.push(code(child.leave_kept_profile(&pin(&format!("100{n}"))).await));
    }
    assert_eq!(answers[0], "wrong_pin");
    assert_eq!(answers[6], "too_many_tries", "{answers:?}");
    // Not even the right one, until the wait is over.
    assert_eq!(code(child.leave_kept_profile(&pin(PIN)).await), "too_many_tries");
    child.get_me().await.expect("still the child's");
}
