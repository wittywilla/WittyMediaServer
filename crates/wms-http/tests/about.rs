// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the server says about itself: legal notices, licences and the formats it knows.

#![allow(clippy::unwrap_used)]

mod support;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

async fn adult(server: &Server, owner: &Client<Wire>) -> Client<Wire> {
    let new =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&new).await.unwrap();
    server.sign_in("adult").await
}

#[tokio::test]
async fn the_legal_notices_are_open_and_hold_the_owners_words() {
    let server = Server::start().await;
    let notices = server.away().get_legal_notices().await.unwrap();
    assert!(notices.version >= 1 && notices.ack_version >= 1 && notices.page == "/legal");
    assert!(!notices.ack.is_empty() && !notices.link_text.is_empty());
    assert!(notices.notices.iter().any(|n| n.kind == "general" && !n.text.is_empty() && !n.section.is_empty()));
    assert_eq!((notices.owner.notice.as_str(), notices.owner.contact.as_str()), ("", ""));

    let owner = server.owner().await;
    let words = OwnerNotice { notice: "  Ask before sharing.  ".into(), contact: " home@example.test ".into() };
    let saved = owner.set_owner_notice(&words).await.unwrap();
    assert_eq!((saved.notice.as_str(), saved.contact.as_str()), ("Ask before sharing.", "home@example.test"));
    assert_eq!(server.client().get_legal_notices().await.unwrap().owner, saved);

    let page = server.away().get_legal().await.unwrap();
    assert_eq!(page.owner, saved);
    assert!(page.sections.iter().any(|s| s.id == "privacy" && !s.body.is_empty()) && !page.services.is_empty());
    // The settings show the same words: they are kept once.
    let settings = owner.get_settings().await.unwrap();
    assert_eq!((settings.owner_notice, settings.owner_contact), (saved.notice.clone(), saved.contact.clone()));

    for wrong in [
        OwnerNotice { notice: "x".repeat(4001), ..saved.clone() },
        OwnerNotice { contact: "x".repeat(301), ..saved.clone() },
        OwnerNotice { contact: "one\ntwo".into(), ..saved.clone() },
    ] {
        assert_eq!(code(owner.set_owner_notice(&wrong).await), "invalid");
    }
    assert_eq!(code(adult(&server, &owner).await.set_owner_notice(&words).await), "forbidden");
    assert_eq!(code(server.client().set_owner_notice(&words).await), "signed_out");
    assert_eq!(server.client().get_legal_notices().await.unwrap().owner, saved);
}

#[tokio::test]
async fn an_administrator_acknowledges_the_legal_notice() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let before = owner.get_legal_acknowledgement().await.unwrap();
    assert_eq!((before.needed, before.version, before.at), (true, 0, None));
    let adult = adult(&server, &owner).await;
    assert_eq!(code(adult.acknowledge_legal_notice().await), "forbidden");
    assert!(owner.get_legal_acknowledgement().await.unwrap().needed);

    let version = owner.get_legal_notices().await.unwrap().ack_version;
    let done = owner.acknowledge_legal_notice().await.unwrap();
    assert_eq!((done.needed, done.version), (false, version));
    assert!(done.at.is_some());
    assert_eq!(owner.get_legal_acknowledgement().await.unwrap(), done);

    // An older version that was read asks again.
    server.set_setting("legal-ack", r#"{"version":0,"at":1,"by":1}"#).await;
    assert!(owner.get_legal_acknowledgement().await.unwrap().needed);
}

#[tokio::test]
async fn licences_are_listed_with_their_texts() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let adult = adult(&server, &owner).await;
    let list = adult.list_licenses().await.unwrap();
    assert_eq!(list.groups.first().map(|g| g.id.as_str()), Some("server"));
    let tokio = list.components.iter().find(|c| c.name == "tokio").unwrap();
    assert!(tokio.has_text && tokio.version.is_some() && !tokio.license.is_empty());
    let text = adult.get_license_text(&tokio.id).await.unwrap().text;
    assert!(text.contains("Permission is hereby granted"), "{text}");

    // The programs that come with the server have theirs, and so has every library.
    let text_of = async |name: &str| {
        let one = list.components.iter().find(|c| c.name == name).unwrap();
        adult.get_license_text(&one.id).await.unwrap().text
    };
    assert!(text_of("FFmpeg").await.contains("GNU GENERAL PUBLIC LICENSE"));
    let without: Vec<_> = list.components.iter().filter(|c| c.group == "server" && !c.has_text).collect();
    assert!(without.is_empty(), "{without:?}");

    let service = list.components.iter().find(|c| c.group == "services").unwrap();
    assert!(!service.has_text);
    for unknown in [service.id.as_str(), "999999", "-1", "tokio"] {
        assert_eq!(code(adult.get_license_text(unknown).await), "not_found", "{unknown}");
    }
    assert_eq!(code(server.client().list_licenses().await), "signed_out");
    assert_eq!(code(server.client().get_license_text(&tokio.id).await), "signed_out");
}

struct NoDownloads;

impl wms_karaoke::download::Downloader for NoDownloads {
    fn download<'a>(
        &'a self,
        _url: &'a str,
        _to: &'a std::path::Path,
        _max: u64,
        _progress: &'a wms_karaoke::download::OnBytes<'a>,
    ) -> std::pin::Pin<Box<dyn Future<Output = wms_karaoke::Result<()>> + Send + 'a>> {
        Box::pin(async { Err(wms_karaoke::Error::Install("no downloads in this test".into())) })
    }
}

#[tokio::test]
async fn what_was_installed_for_karaoke_is_listed_with_its_texts() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let adult = adult(&server, &owner).await;
    server.app.enable_karaoke(wms_http::KaraokeSetup {
        data_dir: server.data.clone(),
        extras_dir: server.data.join("media-extras"),
        work_dir: server.data.join("karaoke-work"),
        command: None,
        tools: None,
        machine: wms_config::MachineClass::Roomy,
        memory_mb: 16_000,
        busy: std::sync::Arc::new(|| false),
        search: wms_karaoke::Search::in_dirs(Vec::new()),
        downloader: std::sync::Arc::new(NoDownloads),
    });
    let before = adult.list_licenses().await.unwrap();
    assert!(before.groups.iter().all(|g| g.id != "karaoke"), "nothing is installed yet");
    assert_eq!(code(adult.get_license_text("karaoke-0").await), "not_found");

    let dir = server.data.join("separator");
    let put = |path: &str, text: &str| {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let site = if cfg!(windows) { "venv/Lib/site-packages" } else { "venv/lib/python3.11/site-packages" };
    put(&format!("{site}/one-1.2.dist-info/METADATA"), "Name: one\nVersion: 1.2\nLicense: MIT\n\n");
    put(&format!("{site}/one-1.2.dist-info/LICENSE"), "The words of one");
    put(&format!("{site}/two-3.dist-info/METADATA"), "Name: two\nVersion: 3\nLicense: BSD-3-Clause\n\n");
    let info = r#"{"version":"4.0.1","model":"htdemucs","uv":"0.5","python":"3.11","accel":"cpu","installed":1}"#;
    put("installed.json", info);

    let list = adult.list_licenses().await.unwrap();
    assert_eq!(list.groups.last().unwrap().id, "karaoke");
    assert_eq!(list.components.len(), before.components.len() + 4, "uv, both packages and the model");
    let of = |name: &str| list.components.iter().find(|c| c.group == "karaoke" && c.name == name).unwrap();
    let (one, two) = (of("one"), of("two"));
    assert_eq!((one.version.as_deref(), one.license.as_str(), one.has_text), (Some("1.2"), "MIT", true));
    assert_eq!(adult.get_license_text(&one.id).await.unwrap().text, "The words of one");
    assert!(!two.has_text);
    for unknown in [two.id.as_str(), "karaoke-99", "karaoke--1", "karaoke-"] {
        assert_eq!(code(adult.get_license_text(unknown).await), "not_found", "{unknown}");
    }
    assert_eq!(code(server.client().get_license_text(&one.id).await), "signed_out");
}

#[tokio::test]
async fn media_types_say_what_needs_ffmpeg() {
    let folder = tempfile::tempdir().unwrap();
    // Nothing is found: there is no FFmpeg at this path.
    let missing = wms_media::Locate { ffmpeg: Some(folder.path().join("ffmpeg")), ..Default::default() };
    let server = Server::start_ffmpeg(missing).await;
    let owner = server.owner().await;
    let types = owner.get_media_types().await.unwrap();
    assert_eq!((types.version, types.ffmpeg), (1, None));
    let of = |id: &str| types.formats.iter().find(|f| f.id == id).unwrap();
    assert!(!of("mkv").available && of("epub").available && of("midi").available);
    assert_eq!(of("mkv").plays_text, "Rewrapped, or converted if it has to be");
    assert!(of("bdmv").folder == Some(true) && of("mkv").extensions.contains(&".mkv".to_owned()));
    assert!(types.codecs.iter().any(|c| c.id == "h264" && c.browser));
}

/// A program that answers like FFmpeg, so that no real one is needed.
#[cfg(unix)]
#[tokio::test]
async fn only_administrators_are_told_which_ffmpeg() {
    use std::os::unix::fs::PermissionsExt;

    let folder = tempfile::tempdir().unwrap();
    let ffmpeg = folder.path().join("ffmpeg");
    let script = "#!/bin/sh\ncase \"$*\" in\n*-demuxers*) printf ' D  matroska,webm  Matroska\\n D  libgme  Game music\\n';;\n\
                  *) echo 'ffmpeg version 7.9-test' >&2; printf ' V..... libx264 H.264\\n';;\nesac\n";
    std::fs::write(&ffmpeg, script).unwrap();
    std::fs::set_permissions(&ffmpeg, std::fs::Permissions::from_mode(0o755)).unwrap();
    let locate = wms_media::Locate { ffmpeg: Some(ffmpeg), ..Default::default() };
    let server = Server::start_ffmpeg(locate).await;
    let owner = server.owner().await;
    let adult = adult(&server, &owner).await;
    let types = adult.get_media_types().await.unwrap();
    assert_eq!(types.ffmpeg, None);
    let of = |id: &str| types.formats.iter().find(|f| f.id == id).unwrap();
    assert!(of("heic").available, "this one is new enough");
    assert!(of("mkv").available && of("spc").available && !of("xm").available && of("midi").available);
    let told = owner.get_media_types().await.unwrap();
    assert_eq!(told.ffmpeg.as_deref(), Some("ffmpeg version 7.9-test"));
}

#[tokio::test]
async fn the_legal_words_come_in_the_callers_language() {
    let server = Server::start().await;
    let ask = async |path: &str| {
        let german = [("accept-language", "de")];
        let (status, _, body) = server.bytes("GET", path, None, &german, Default::default()).await;
        assert!(status.is_success(), "{status}");
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()
    };
    let short = ask("/api/v2/legal/notices").await;
    assert_eq!(short["linkText"], "Rechtliches");
    let english = server.away().get_legal_notices().await.unwrap();
    assert_ne!(short["ack"], english.ack.as_str());
    assert!(short["notices"].to_string().contains("Medien auf diesem Server"), "{short}");
    let page = ask("/api/v2/legal").await;
    assert_ne!(page["sections"][0]["title"], server.away().get_legal().await.unwrap().sections[0].title.as_str());
}
