// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The rooms of modules are an administrator's to see and to end.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::{Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result.unwrap_err() {
        Error::Problem(p) => p.code,
        other => panic!("{other}"),
    }
}

#[tokio::test]
async fn only_an_administrator_sees_rooms_and_ends_one() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let now = owner.list_module_rooms().await.unwrap();
    assert!(now.rooms.is_empty() && now.available == now.missing.is_empty(), "it says what is missing");
    assert_eq!(code(owner.end_module_room("none").await), "not_found");

    let other =
        NewAccount { name: "Sam".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&other).await.unwrap();
    let sam = server.sign_in("Sam").await;
    assert_eq!(code(sam.list_module_rooms().await), "admin_only");
    assert_eq!(code(sam.end_module_room("none").await), "admin_only");
}
