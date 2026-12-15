// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What people do, through the same typed client the apps use.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

/// The code of the problem a call ended in.
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn add(owner: &Client<Wire>, name: &str, role: Role) -> Account {
    owner.create_account(&NewAccount { name: name.into(), password: PASSWORD.into_secret(), role }).await.unwrap()
}

fn first(code: Option<&str>) -> FirstAccount {
    let setup_code = code.map(Into::into);
    FirstAccount { name: "Ada".into(), password: PASSWORD.into_secret(), device: "test".into(), setup_code }
}

#[tokio::test]
async fn the_first_account_needs_the_code_from_elsewhere() {
    let server = Server::start().await;
    assert!(server.client().get_server().await.unwrap().setup_required);
    assert_eq!(code(server.away().create_first_account(&first(None)).await), "setup_code");
    assert_eq!(code(server.away().create_first_account(&first(Some("AAAAA-AAAAA"))).await), "setup_code");
    let typed = server.core.setup_code().to_lowercase().replace('-', " ");
    let made = server.away().create_first_account(&first(Some(&typed))).await.unwrap();
    assert_eq!(made.account.role, Role::Admin);
    assert!(!server.client().get_server().await.unwrap().setup_required);
    assert_eq!(code(server.client().create_first_account(&first(None)).await), "conflict");
}

#[tokio::test]
async fn two_first_accounts_at_once_make_one() {
    let server = Server::start().await;
    let (a, b) = (server.client(), server.client());
    let (one, two) = (first(None), FirstAccount { name: "Bob".into(), ..first(None) });
    let (a, b) = tokio::join!(a.create_first_account(&one), b.create_first_account(&two));
    assert!(a.is_ok() != b.is_ok(), "{a:?} {b:?}");
}

#[tokio::test]
async fn signing_in_and_out() {
    let server = Server::start().await;
    let owner = server.owner().await;
    // Capitals don't matter in a name.
    let second = server.sign_in("OWNER").await;
    let sessions = owner.list_sessions().await.unwrap().sessions;
    assert_eq!(sessions.iter().map(|s| s.current).collect::<Vec<_>>(), [false, true]);
    second.delete_session("current").await.unwrap();
    assert_eq!(code(second.get_me().await), "signed_out");

    let wrong = |name: &str| Credentials { name: name.into(), password: "not it".into_secret(), device: "d".into() };
    let known = server.client().create_session(&wrong("owner")).await.unwrap_err().to_string();
    let unknown = server.client().create_session(&wrong("nobody")).await.unwrap_err().to_string();
    assert_eq!(known, unknown, "a wrong name and a wrong password look the same");
}

#[tokio::test]
async fn guessing_is_slowed_down() {
    let server = Server::start().await;
    server.owner().await;
    let wrong = Credentials { name: "owner".into(), password: "not it".into_secret(), device: "d".into() };
    for _ in 0..5 {
        assert_eq!(code(server.client().create_session(&wrong).await), "wrong_password");
    }
    let body = serde_json::to_string(&wrong).unwrap();
    let (status, headers, _) = server.raw("POST", "/api/v2/sessions", None, Some(("application/json", &body))).await;
    assert_eq!(status, 429);
    assert!(headers["retry-after"].to_str().unwrap().parse::<u64>().unwrap() >= 1);
}

#[tokio::test]
async fn a_new_password_signs_out_the_other_devices() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let other = server.sign_in("owner").await;
    let change =
        |current: &str| PasswordChange { current: current.into_secret(), new: "another good one".into_secret() };
    assert_eq!(code(owner.change_my_password(&change("not it")).await), "wrong_password");
    owner.change_my_password(&change(PASSWORD)).await.unwrap();
    owner.get_me().await.unwrap();
    assert_eq!(code(other.get_me().await), "signed_out");
}

#[tokio::test]
async fn accounts_come_and_go() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let ada = add(&owner, "Ada", Role::Adult).await;
    let taken = NewAccount { name: " ADA ".into(), password: PASSWORD.into_secret(), role: Role::Adult };
    assert_eq!(code(owner.create_account(&taken).await), "conflict");
    let hidden = NewAccount { name: "A\u{202e}da".into(), ..taken };
    assert_eq!(code(owner.create_account(&hidden).await), "invalid");

    let signed_in = server.sign_in("ada").await;
    // Another account's session looks like one that isn't there.
    let owners = owner.list_sessions().await.unwrap().sessions.remove(0).id;
    assert_eq!(code(signed_in.delete_session(&owners).await), "not_found");

    owner.delete_account(&ada.id).await.unwrap();
    assert_eq!(code(signed_in.get_me().await), "signed_out");
    let me = owner.get_me().await.unwrap();
    assert_eq!(code(owner.delete_account(&me.id).await), "conflict");
}

#[tokio::test]
async fn libraries() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Role::Adult).await;
    add(&owner, "kid", Role::Kids).await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_str().unwrap().to_owned();
    let input = LibraryInput { name: "Films".into(), kind: LibraryKind::Movies, folders: vec![path.clone()] };
    let made = owner.create_library(&input).await.unwrap();
    assert_eq!(made.folders, Some(vec![path.clone()]));

    for folders in [vec!["films".into()], vec![format!("{path}/missing")], vec![path.clone(), path.clone()]] {
        assert_eq!(code(owner.create_library(&LibraryInput { folders, ..input.clone() }).await), "invalid");
    }

    let seen = server.sign_in("adult").await.list_libraries().await.unwrap().libraries;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].folders, None, "only administrators are told where files are");
    let kid = server.sign_in("kid").await;
    assert!(kid.list_libraries().await.unwrap().libraries.is_empty());
    assert_eq!(code(kid.get_library(&made.id).await), "not_found");

    let renamed = LibraryInput { name: "Movies".into(), ..input.clone() };
    assert_eq!(owner.update_library(&made.id, &renamed).await.unwrap().name, "Movies");
    let other_kind = LibraryInput { kind: LibraryKind::Music, ..input };
    assert_eq!(code(owner.update_library(&made.id, &other_kind).await), "invalid");
    owner.delete_library(&made.id).await.unwrap();
    assert_eq!(code(owner.delete_library(&made.id).await), "not_found");
    assert!(folder.path().is_dir(), "the files stay");
}
