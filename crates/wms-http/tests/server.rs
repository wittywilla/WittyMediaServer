// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server says about itself, and the folder chooser on its own screen.

#![allow(clippy::unwrap_used)]

mod support;

use std::{
    path::PathBuf,
    sync::{Mutex, mpsc},
};

use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::{Error, types::*};
use wms_http::picker::{Picker, Unavailable};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn answers(answer: Result<Option<PathBuf>, Unavailable>) -> Picker {
    Picker::new(move || answer.clone())
}

#[tokio::test]
async fn anyone_signed_in_is_told_the_version_and_modules() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid =
        NewAccount { name: "kid".into(), password: Some(PASSWORD.into_secret()), role: Role::Kids, picture: None };
    owner.create_account(&kid).await.unwrap();

    let about = server.sign_in("kid").await.get_about().await.unwrap();
    assert_eq!(about.version, env!("CARGO_PKG_VERSION"));
    assert!(about.modules.is_empty(), "none is installed");
    assert_eq!(code(server.client().get_about().await), "signed_out");
}

#[tokio::test]
async fn a_folder_is_chosen_on_the_servers_own_screen() {
    let folder = tempfile::tempdir().unwrap();
    let chosen = folder.path().to_str().unwrap().to_owned();
    let server = Server::start_picking(answers(Ok(Some(folder.path().to_path_buf())))).await;
    let owner = server.owner().await;
    let picked = owner.pick_folder().await.unwrap();
    assert_eq!((picked.path, picked.cancelled), (Some(chosen), false));

    // From elsewhere no chooser is opened, and only an administrator may ask.
    let token = server.token("owner").await;
    assert_eq!(code(server.away().with_token(token.clone()).pick_folder().await), "not_here");
    assert_eq!(code(server.home().with_token(token).pick_folder().await), "not_here");
    assert_eq!(code(server.client().pick_folder().await), "signed_out");
    let adult =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();
    assert_eq!(code(server.sign_in("adult").await.pick_folder().await), "forbidden");
}

#[tokio::test]
async fn a_closed_chooser_and_a_server_without_a_screen_say_so() {
    let server = Server::start_picking(answers(Ok(None))).await;
    let picked = server.owner().await.pick_folder().await.unwrap();
    assert_eq!((picked.path, picked.cancelled), (None, true));

    let broken = Server::start_picking(answers(Err(Unavailable))).await;
    assert_eq!(code(broken.owner().await.pick_folder().await), "unavailable");

    let headless = Server::start().await;
    let owner = headless.owner().await;
    assert_eq!(code(owner.pick_folder().await), "unavailable");
    let token = headless.token("owner").await;
    let (status, ..) = headless.raw("POST", "/api/v2/fs/pick", Some(token.expose()), None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_chooser_is_open_at_a_time() {
    let (opened, is_open) = mpsc::channel();
    let (close, closed) = mpsc::channel::<()>();
    let closed = Mutex::new(closed);
    let picker = Picker::new(move || {
        opened.send(()).unwrap();
        closed.lock().unwrap().recv().unwrap();
        Ok(None)
    });
    let server = Server::start_picking(picker).await;
    let first = server.owner().await;
    let second = server.sign_in("owner").await;
    let waiting = tokio::spawn(async move { first.pick_folder().await });
    tokio::task::spawn_blocking(move || is_open.recv().unwrap()).await.unwrap();
    assert_eq!(code(second.pick_folder().await), "busy");
    close.send(()).unwrap();
    assert!(waiting.await.unwrap().unwrap().cancelled);
}
