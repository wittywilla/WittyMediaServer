// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who may take a title's original file.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::{Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

#[tokio::test]
async fn the_original_takes_a_sign_in_the_downloads_feature_and_a_title_one_may_see() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(code(server.client().get_item_original("1").await), "signed_out");
    assert_eq!(code(owner.get_item_original("999").await), "not_found");
    assert_eq!(code(owner.get_item_credits("999").await), "not_found");
    let made = owner
        .create_account(&NewAccount {
            name: "Little".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Kids,
            picture: None,
        })
        .await
        .unwrap();
    let limits = Limits { off: Some(vec![LimitFeature::Downloads]), ..Limits::default() };
    owner.set_limits(&made.id, &limits).await.unwrap();
    let child = server.sign_in("Little").await;
    assert_eq!(code(child.get_item_original("999").await), "feature_off");
}
