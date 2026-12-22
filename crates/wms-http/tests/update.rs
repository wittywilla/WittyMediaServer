// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The update operations, against a pretend GitHub on this computer. Nothing here reaches the internet.

#![allow(clippy::unwrap_used)]

mod support;

use std::{collections::HashMap, sync::Arc, time::Duration};

use ed25519_dalek::SigningKey;
use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use witty_client_api::{Error, types::*};
use wms_update::{
    Fetcher, Updater,
    release::{Platform, installer_name, sums_name},
    verify::{sha256_hex, sign},
};

const LINUX: Platform = Platform { os: "linux", arch: "amd64" };
const INSTALLER: &[u8] = b"a pretend installer";

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result.unwrap_err() {
        Error::Problem(problem) => problem.code,
        other => panic!("not a problem: {other:?}"),
    }
}

/// A pretend GitHub with one signed release, whose installer is for a copy installed from a .deb package.
async fn github() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let key = SigningKey::from_bytes(&[7u8; 32]);
    let version = "0.10.0";
    let installer = installer_name(version, LINUX, wms_update::layout::Kind::Deb).unwrap();
    let sums = format!("{}  {installer}\n", sha256_hex(INSTALLER)).into_bytes();
    let asset = |name: &str, size: usize| serde_json::json!({"name": name, "size": size, "browser_download_url": format!("{base}/dl/{name}")});
    let archive = wms_update::release::archive_name(version, LINUX);
    let feed = serde_json::json!([{
        "tag_name": format!("v{version}"), "name": "Version 0.10.0", "body": "## What's new\n\n- **Sooner.**\n\n## Which file to download\n", "html_url": format!("{base}/r"),
        "draft": false, "prerelease": false, "published_at": "2026-12-01T10:00:00Z",
        "assets": [asset(&archive, 10), asset(&installer, INSTALLER.len()), asset(&sums_name(version), sums.len()),
                   asset(&format!("{}.sig", sums_name(version)), 90)]
    }])
    .to_string()
    .into_bytes();
    let files: HashMap<String, Vec<u8>> = HashMap::from([
        (format!("/dl/{installer}"), INSTALLER.to_vec()),
        (format!("/dl/{}", sums_name(version)), sums.clone()),
        (format!("/dl/{}.sig", sums_name(version)), sign(&key, &sums)),
    ]);
    let files = Arc::new(files);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (feed, files) = (feed.clone(), files.clone());
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 8192];
                let n = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..n]).into_owned();
                let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let (status, body) = if path.contains("/releases") {
                    (200, feed)
                } else {
                    files.get(&path).map_or((404, Vec::new()), |b| (200, b.clone()))
                };
                let head =
                    format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    base
}

async fn updater(base: &str, folder: &std::path::Path) -> Updater {
    let program = folder.join("program");
    std::fs::create_dir_all(program.join("bin")).unwrap();
    std::fs::write(program.join(wms_update::layout::MARKER), r#"{"product":"WittyMediaServer","kind":"deb"}"#).unwrap();
    Updater::new("0.9.0", &program, &[], Fetcher::for_development("test", base).unwrap())
        .with_platform(LINUX)
        .with_container(false)
        .with_extra_key(SigningKey::from_bytes(&[7u8; 32]).verifying_key())
        .with_download_dir(&folder.join("downloads"))
        .with_restart(|| {})
}

#[tokio::test]
async fn without_an_updater_the_update_answers_503() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(code(owner.get_update().await), "unavailable");
    assert_eq!(code(owner.check_for_update().await), "unavailable");
    assert_eq!(code(owner.apply_update().await), "unavailable");
    assert_eq!(code(owner.fetch_update_installer().await), "unavailable");
    let token = server.token("owner").await;
    let (status, _, body) = server.raw("GET", "/api/v2/update/installer", Some(token.expose()), None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
}

/// Only an administrator chooses where the server's new versions come from, and it's kept.
#[tokio::test]
async fn only_administrators_choose_the_servers_channel() {
    let folder = tempfile::tempdir().unwrap();
    let updater = updater(&github().await, folder.path()).await;
    let server = Server::start_updating(updater.clone()).await;
    let owner = server.owner().await;
    for (name, role) in [("adult", Role::Adult), ("kid", Role::Kids)] {
        let new = NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        owner.create_account(&new).await.unwrap();
        let someone = server.sign_in(name).await;
        let choice = UpdateChannelChoice { channel: Some(ModuleChannel::Nightly) };
        assert_eq!(code(someone.set_update_channel(&choice).await), "forbidden", "{name}");
    }
    let body = ("application/json", r#"{"channel":"nightly"}"#);
    let (status, _, _) = server.raw("PUT", "/api/v2/update/channel", None, Some(body)).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(server.core.update_channel().await.unwrap(), None);
    let now = owner.get_update().await.unwrap();
    assert_eq!((now.channel, now.channel_chosen), (ModuleChannel::Stable, false), "the running version's own");

    assert!(owner.check_for_update().await.unwrap().latest.is_some());
    let choice = UpdateChannelChoice { channel: Some(ModuleChannel::Testing) };
    let now = owner.set_update_channel(&choice).await.unwrap();
    assert_eq!((now.channel, now.channel_chosen), (ModuleChannel::Testing, true));
    assert!(now.latest.is_none(), "that was found on the other channel");
    assert_eq!(code(owner.apply_update().await), "conflict");
    assert!(owner.check_for_update().await.unwrap().latest.is_none(), "a numbered release isn't a testing build");
    assert_eq!(server.core.update_channel().await.unwrap(), Some(updater.channel()));

    let now = owner.set_update_channel(&UpdateChannelChoice { channel: None }).await.unwrap();
    assert_eq!((now.channel, now.channel_chosen), (ModuleChannel::Stable, false));
    assert_eq!(server.core.update_channel().await.unwrap(), None);
}

#[tokio::test]
async fn only_administrators_use_the_update() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start_updating(updater(&github().await, folder.path()).await).await;
    let owner = server.owner().await;
    owner
        .create_account(&NewAccount {
            name: "adult".into(),
            password: Some(PASSWORD.into_secret()),
            role: Role::Adult,
            picture: None,
        })
        .await
        .unwrap();
    let adult = server.sign_in("adult").await;
    assert_eq!(code(adult.get_update().await), "forbidden");
    assert_eq!(code(adult.check_for_update().await), "forbidden");
    assert_eq!(code(adult.apply_update().await), "forbidden");
    assert_eq!(code(adult.fetch_update_installer().await), "forbidden");
    let token = server.token("adult").await;
    let (status, ..) = server.raw("GET", "/api/v2/update/installer", Some(token.expose()), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, ..) = server.raw("GET", "/api/v2/update", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_release_is_found_and_its_installer_is_downloaded_checked_and_sent() {
    let folder = tempfile::tempdir().unwrap();
    let server = Server::start_updating(updater(&github().await, folder.path()).await).await;
    let owner = server.owner().await;
    let token = server.token("owner").await;

    // What the tray app asks, with its own code: this test is why the two can't come to use different addresses.
    let ask = |base: String| tokio::task::spawn_blocking(move || wittymediaserver_tray::probe::health(&base));
    let base = format!("http://{}", server.address);
    assert_eq!(ask(base.clone()).await.unwrap().expect("the server answers").1, None);

    let before = owner.get_update().await.unwrap();
    assert_eq!((before.current.as_str(), before.latest.is_none(), before.phase), ("0.9.0", true, UpdatePhase::Idle));
    assert_eq!(before.checked_at, None);

    let found = owner.check_for_update().await.unwrap();
    let latest = found.latest.clone().unwrap();
    assert_eq!(ask(base).await.unwrap().unwrap().1.as_deref(), Some("0.10.0"));
    assert_eq!((latest.version.as_str(), latest.signed, latest.published_at.is_some()), ("0.10.0", true, true));
    let changes = [UpdateChange { version: "0.10.0".into(), notes: "- **Sooner.**".into() }];
    assert_eq!(latest.changes, changes);
    assert!(found.checked_at.is_some() && found.check_error.is_none(), "{found:?}");
    assert_eq!(found.method, Some(UpdateMethod::Installer));
    let here = server.client().get_health().await.unwrap();
    assert_eq!(here.update.as_deref(), Some("0.10.0"));
    assert_eq!(server.away().get_health().await.unwrap().update, None, "nobody else is told");

    // A copy that can't replace its own files says why, and nothing starts.
    assert_eq!(code(owner.apply_update().await), "conflict");
    assert_eq!(owner.get_update().await.unwrap().phase, UpdatePhase::Idle);

    // Nothing to save until the installer has been downloaded and checked.
    let (status, ..) = server.raw("GET", "/api/v2/update/installer", Some(token.expose()), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    owner.fetch_update_installer().await.unwrap();
    let mut ready = false;
    for _ in 0..200 {
        let installer = owner.get_update().await.unwrap().installer;
        if installer.as_ref().is_some_and(|i| i.phase == InstallerPhase::Ready) {
            ready = true;
            break;
        }
        assert!(installer.is_none_or(|i| i.phase != InstallerPhase::Failed));
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(ready, "the installer never became ready");
    let (status, headers, body) = server.raw("GET", "/api/v2/update/installer", Some(token.expose()), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body.as_bytes(), INSTALLER);
    assert!(
        headers["content-disposition"].to_str().unwrap().starts_with("attachment; filename=\"wittymediaserver-0.10.0-")
    );
    assert_eq!(headers["content-type"], "application/octet-stream");
    assert_eq!(headers["content-length"], INSTALLER.len().to_string().as_str());
}
