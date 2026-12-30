// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What people do, through the same typed client the apps use.

#![allow(clippy::unwrap_used)]

mod support;

use std::time::Duration;

use http::StatusCode;
use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, Transport, types::*};

/// The code of the problem a call ended in.
fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// Confirms a session with the owner's password, as the web app does when it's asked to.
async fn confirm(client: &Client<Wire>) {
    client.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
}

async fn add(owner: &Client<Wire>, name: &str, role: Role) -> Account {
    if role == Role::Admin {
        confirm(owner).await;
    }
    owner
        .create_account(&NewAccount { name: name.into(), password: Some(PASSWORD.into_secret()), role, picture: None })
        .await
        .unwrap()
}

fn first(code: Option<&str>) -> FirstAccount {
    let setup_code = code.map(Into::into);
    FirstAccount {
        name: "Ada".into(),
        password: PASSWORD.into_secret(),
        device: "test".into(),
        setup_code,
        acknowledged_legal: None,
    }
}

#[tokio::test]
async fn the_first_account_needs_the_code_from_elsewhere() {
    let server = Server::start().await;
    let info = server.client().get_server().await.unwrap();
    assert!(info.setup_required);
    // The page that makes the account knows whether to ask for the code, and whether the way here is encrypted.
    assert_eq!((info.setup_code_required, info.unencrypted, info.open_unencrypted), (None, None, None));
    assert_eq!(server.away().get_server().await.unwrap().setup_code_required, Some(true));
    // One identity: the ID and the key's short form (for the server details) come from it.
    assert_eq!(info.id, server.core.server_id());
    assert_eq!(info.fingerprint, Some(server.core.fingerprint()), "the key's short form, for the server details");
    assert_eq!(code(server.away().create_first_account(&first(None)).await), "setup_code");
    assert_eq!(code(server.away().create_first_account(&first(Some("AAAAA-AAAAA"))).await), "setup_code");
    let typed = server.core.setup_code().to_lowercase().replace('-', " ");
    let made = server.away().create_first_account(&first(Some(&typed))).await.unwrap();
    assert_eq!(made.account.role, Role::Admin);
    let after = server.away().get_server().await.unwrap();
    assert_eq!((after.setup_required, after.setup_code_required), (false, None));
    assert_eq!(server.elsewhere().get_server().await.unwrap().unencrypted, Some(true));
    assert_eq!(code(server.client().create_first_account(&first(None)).await), "conflict");
}

#[tokio::test]
async fn the_home_network_can_skip_the_code_when_the_config_says_so() {
    let server = Server::start().await;
    assert_eq!(code(server.home().create_first_account(&first(None)).await), "setup_code");
    let server = Server::start_with(true).await;
    assert_eq!(code(server.away().create_first_account(&first(None)).await), "setup_code", "never from outside");
    assert_eq!(server.home().create_first_account(&first(None)).await.unwrap().account.role, Role::Admin);
}

#[tokio::test]
async fn modules_are_for_administrators() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert!(owner.list_modules().await.unwrap().modules.is_empty());
    let change = ModuleChange { enabled: true, version: "1.0.0".into(), grants: vec![] };
    assert_eq!(code(owner.set_module("echo", &change).await), "not_found");

    // The routes the contract can't describe: a package as the body, and a module's own routes.
    let raw = async |method: &str, path: &str, body: &'static [u8]| {
        let r =
            http::Request::builder().method(method).uri(format!("/api/v2{path}")).body(bytes::Bytes::from_static(body));
        let a = server.wire().send(r.unwrap()).await.unwrap();
        (a.status().as_u16(), serde_json::from_slice::<serde_json::Value>(a.body()).unwrap_or_default())
    };
    assert_eq!(raw("POST", "/modules/install", b"not a package").await.0, 401, "only for administrators");
    let (status, answer) = raw("GET", "/modules/echo/hello", b"").await;
    assert_eq!((status, answer["code"].as_str()), (404, Some("WM5004")), "no such module is on");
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
    // The most recently used first, which is the one asking.
    assert_eq!(sessions.iter().filter(|s| s.current).count(), 1);
    assert_eq!(sessions.len(), 2);
    second.delete_session("current").await.unwrap();
    assert_eq!(code(second.get_me().await), "signed_out");

    let wrong = |name: &str| Credentials {
        name: name.into(),
        password: Some("not it".into_secret()),
        code: None,
        device: "d".into(),
    };
    let known = server.client().create_session(&wrong("owner")).await.unwrap_err().to_string();
    let unknown = server.client().create_session(&wrong("nobody")).await.unwrap_err().to_string();
    assert_eq!(known, unknown, "a wrong name and a wrong password look the same");
}

#[tokio::test]
async fn guessing_is_slowed_down() {
    let server = Server::start().await;
    server.owner().await;
    let wrong =
        Credentials { name: "owner".into(), password: Some("not it".into_secret()), code: None, device: "d".into() };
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
async fn one_press_signs_out_every_other_device() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let ada = add(&owner, "Ada", Role::Adult).await;
    let (here, there) = (server.sign_in("Ada").await, server.sign_in("Ada").await);
    here.delete_other_sessions().await.unwrap();
    assert_eq!(code(there.get_me().await), "signed_out");
    assert_eq!(here.get_me().await.unwrap().id, ada.id);
    assert_eq!(here.list_sessions().await.unwrap().sessions.len(), 1);
    owner.get_me().await.unwrap();
}

#[tokio::test]
async fn accounts_come_and_go() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let ada = add(&owner, "Ada", Role::Adult).await;
    let taken =
        NewAccount { name: " ADA ".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    assert_eq!(code(owner.create_account(&taken).await), "conflict");
    let hidden = NewAccount { name: "A\u{202e}da".into(), ..taken };
    assert_eq!(code(owner.create_account(&hidden).await), "invalid");

    let signed_in = server.sign_in("ada").await;
    // Another account's session looks like one that isn't there.
    let all = owner.list_sessions().await.unwrap().sessions;
    let owners = all.into_iter().find(|s| s.account_name == "owner").unwrap().id;
    assert_eq!(code(signed_in.delete_session(&owners).await), "not_found");

    owner.delete_account(&ada.id).await.unwrap();
    assert_eq!(code(signed_in.get_me().await), "signed_out");
    let me = owner.get_me().await.unwrap();
    assert_eq!(code(owner.delete_account(&me.id).await), "conflict");
}

#[tokio::test]
async fn an_account_number_is_never_given_twice() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let ada = add(&owner, "Ada", Role::Adult).await;
    owner.delete_account(&ada.id).await.unwrap();
    let bob = add(&owner, "Bob", Role::Adult).await;
    assert_ne!(ada.id, bob.id, "the number of a deleted account is not reused");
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
    assert_eq!(kid.list_libraries().await.unwrap().libraries.len(), 1);
    let kid_id = kid.get_me().await.unwrap().id;
    let none = Limits { library_ids: Some(vec![]), ..Limits::default() };
    owner.set_limits(&kid_id, &none).await.unwrap();
    assert!(kid.list_libraries().await.unwrap().libraries.is_empty(), "it applies at once");
    assert_eq!(code(kid.get_library(&made.id).await), "not_found");
    let missing = Limits { library_ids: Some(vec![made.id.clone(), "999".into()]), ..Limits::default() };
    assert_eq!(code(owner.set_limits(&kid_id, &missing).await), "invalid");
    let only = Limits { library_ids: Some(vec![made.id.clone()]), ..Limits::default() };
    owner.set_limits(&kid_id, &only).await.unwrap();
    assert_eq!(kid.list_libraries().await.unwrap().libraries.len(), 1);

    let renamed = LibraryInput { name: "Movies".into(), ..input.clone() };
    assert_eq!(owner.update_library(&made.id, &renamed).await.unwrap().name, "Movies");
    let other_kind = LibraryInput { kind: LibraryKind::Music, ..input.clone() };
    assert_eq!(code(owner.update_library(&made.id, &other_kind).await), "invalid");
    owner.delete_library(&made.id).await.unwrap();
    assert_eq!(code(owner.delete_library(&made.id).await), "not_found");
    assert!(folder.path().is_dir(), "the files stay");
    // Podcasts can come from feeds alone. Films can't, now or later.
    let none = LibraryInput { folders: vec![], ..input.clone() };
    assert_eq!(code(owner.create_library(&none).await), "invalid");
    let feeds = owner.create_library(&LibraryInput { kind: LibraryKind::Podcasts, ..none.clone() }).await.unwrap();
    assert_eq!((feeds.folders, feeds.titles), (None, 0));
    owner.delete_library(&feeds.id).await.unwrap();
    // Every kind the server scans itself can be made and reads back the same. Games need their module.
    let games = LibraryInput { kind: LibraryKind::Games, ..input.clone() };
    assert_eq!(code(owner.create_library(&games).await), "no_module");
    for kind in [
        LibraryKind::Movies,
        LibraryKind::Discs,
        LibraryKind::Shows,
        LibraryKind::Anime,
        LibraryKind::Videos,
        LibraryKind::Commercials,
        LibraryKind::Music,
        LibraryKind::Audiobooks,
        LibraryKind::Podcasts,
        LibraryKind::Books,
        LibraryKind::Photos,
        LibraryKind::Shorts,
        LibraryKind::Channels,
        LibraryKind::Musicvideos,
        LibraryKind::Radio,
    ] {
        let made =
            owner.create_library(&LibraryInput { name: "Of a kind".into(), kind, ..input.clone() }).await.unwrap();
        assert_eq!(made.kind, kind);
        owner.delete_library(&made.id).await.unwrap();
    }
    assert_eq!(owner.get_limits(&kid_id).await.unwrap().library_ids, Some(vec![]), "a deleted library is in no list");
}

#[tokio::test]
async fn folders_of_a_kind_join_its_library_or_become_one_of_their_own() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let places = tempfile::tempdir().unwrap();
    let folder = |name: &str| {
        let path = places.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path.to_str().unwrap().to_owned()
    };
    let (one, two, three, four) = (folder("one"), folder("two"), folder("three"), folder("four"));
    let add = |folder: &str, name: Option<&str>, grouping| LibraryFoldersInput {
        kind: LibraryKind::Movies,
        folders: vec![folder.to_owned()],
        name: name.map(Into::into),
        grouping,
    };
    assert_eq!(owner.get_settings().await.unwrap().values["libraryGrouping"], "separate", "unless it is changed");
    let grouping = |value: &str| SettingsChange {
        values: Some([("libraryGrouping".to_owned(), value.into())].into_iter().collect()),
        ..Default::default()
    };
    assert_eq!(owner.change_settings(&grouping("combine")).await.unwrap().values["libraryGrouping"], "combine");

    // The first of its kind has nothing to join, so it needs a name.
    assert_eq!(code(owner.add_library_folders(&add(&one, None, None)).await), "invalid");
    let films = owner.add_library_folders(&add(&one, Some("Films"), None)).await.unwrap();
    assert_eq!((films.name.as_str(), films.folders.clone()), ("Films", Some(vec![one.clone()])));
    // The next joins it, whatever it was going to be called. Another kind does not.
    let joined = owner.add_library_folders(&add(&two, Some("More"), None)).await.unwrap();
    assert_eq!((joined.id.clone(), joined.name.as_str()), (films.id.clone(), "Films"));
    assert_eq!(joined.folders, Some(vec![one.clone(), two.clone()]));
    let songs = LibraryFoldersInput { kind: LibraryKind::Music, ..add(&two, Some("Songs"), None) };
    assert_ne!(owner.add_library_folders(&songs).await.unwrap().id, films.id);
    assert_eq!(code(owner.add_library_folders(&add(&two, None, None)).await), "invalid", "it is in there already");
    assert_eq!(code(owner.add_library_folders(&add("films", None, None)).await), "invalid", "not a full path");

    // The setting changes what happens next, and one request may still choose for itself.
    assert_eq!(owner.change_settings(&grouping("separate")).await.unwrap().values["libraryGrouping"], "separate");
    let kids = owner.add_library_folders(&add(&three, Some("Family films"), None)).await.unwrap();
    assert_ne!(kids.id, films.id);
    assert_eq!((kids.name.as_str(), kids.folders), ("Family films", Some(vec![three])));
    let chosen = owner.add_library_folders(&add(&four, None, Some(LibraryGrouping::Combine))).await.unwrap();
    assert_eq!((chosen.id, chosen.folders), (films.id, Some(vec![one, two, four])), "the oldest of its kind");
    assert_eq!(owner.list_libraries().await.unwrap().libraries.len(), 3);

    // Only podcasts, anime and radio may have no folder at all.
    let none = |kind| LibraryInput { name: "No folder".into(), kind, folders: vec![] };
    for kind in [LibraryKind::Podcasts, LibraryKind::Anime, LibraryKind::Radio] {
        assert_eq!(owner.create_library(&none(kind)).await.unwrap().folders, None);
    }
    assert_eq!(code(owner.create_library(&none(LibraryKind::Movies)).await), "invalid");

    let adult = adult(&server, &owner).await;
    assert_eq!(code(adult.add_library_folders(&songs).await), "forbidden");
}

#[tokio::test]
async fn who_looks_after_whom() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let me = owner.get_me().await.unwrap();
    let adult = add(&owner, "adult", Role::Adult).await;
    let guest = add(&owner, "guest", Role::Guest).await;
    let parent = server.sign_in("adult").await;
    let kid = add(&parent, "kid", Role::Kids).await;

    let seen = parent.list_accounts().await.unwrap().accounts;
    assert_eq!(seen.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["adult", "kid"]);
    for role in [Role::Admin, Role::Adult, Role::Guest] {
        let new = NewAccount { name: "new".into(), password: Some(PASSWORD.into_secret()), role, picture: None };
        assert_eq!(code(parent.create_account(&new).await), "not_allowed");
    }
    let reset = |_: Option<&str>| PasswordReset { password: "a whole new one".into_secret() };
    let names = |name: &str, shown: Option<&str>| AccountInput {
        name: name.into(),
        display_name: shown.map(Into::into),
        picture: None,
        show_username: None,
    };
    for other in [&me.id, &guest.id] {
        assert_eq!(code(parent.get_limits(other).await), "not_found");
        assert_eq!(code(parent.set_limits(other, &Limits::default()).await), "not_found");
        assert_eq!(code(parent.update_account(other, &names("mine", None)).await), "not_found");
        assert_eq!(code(parent.reset_password(other, &reset(None)).await), "not_found");
        assert_eq!(code(parent.delete_account(other).await), "not_found");
    }

    // A child starts with limits, and can't change anything about itself.
    let start = parent.get_limits(&kid.id).await.unwrap();
    assert_eq!(start.ages, Some(AgeLimit { age: 7, unrated: false }));
    let child = server.sign_in("kid").await;
    assert_eq!(code(child.set_limits(&kid.id, &Limits::default()).await), "forbidden");
    let change = PasswordChange { current: PASSWORD.into_secret(), new: "mine alone now".into_secret() };
    assert_eq!(code(child.change_my_password(&change).await), "forbidden");
    assert_eq!(code(parent.update_account(&kid.id, &names("ADULT", None)).await), "conflict");
    parent.update_account(&kid.id, &names("kid", Some("Kiddo"))).await.unwrap();
    assert_eq!(child.get_me().await.unwrap().display_name.as_deref(), Some("Kiddo"));
    parent.reset_password(&kid.id, &reset(None)).await.unwrap();
    assert_eq!(code(child.get_me().await), "signed_out");

    // An adult with limits could get around them in a child's account, so they look after nobody.
    let limited = Limits { blocked_genres: Some(vec!["Horror".into()]), ..Limits::default() };
    owner.set_limits(&adult.id, &limited).await.unwrap();
    assert_eq!(code(parent.get_limits(&kid.id).await), "not_found");
    assert_eq!(parent.get_limits(&adult.id).await.unwrap(), limited, "their own can be seen");
    assert_eq!(code(parent.set_limits(&adult.id, &Limits::default()).await), "not_found");
    owner.set_limits(&adult.id, &Limits::default()).await.unwrap();
    parent.get_limits(&kid.id).await.unwrap();
    owner.change_settings(&SettingsChange { adults_manage_kids: Some(false), ..Default::default() }).await.unwrap();
    assert_eq!(code(parent.get_limits(&kid.id).await), "not_found");

    // Administrators: no limits, and changing another's password takes a confirmed session.
    assert_eq!(code(owner.set_limits(&me.id, &Limits::default()).await), "conflict");
    assert_eq!(code(owner.reset_password(&me.id, &reset(None)).await), "conflict");
    let second = add(&owner, "second", Role::Admin).await;
    let fresh = server.sign_in("owner").await;
    assert_eq!(code(fresh.reset_password(&second.id, &reset(None)).await), "confirm_needed");
    let wrong = Confirmation { password: "not it".into_secret(), code: None };
    assert_eq!(code(fresh.confirm_me(&wrong).await), "wrong_password");
    confirm(&fresh).await;
    fresh.reset_password(&second.id, &reset(None)).await.unwrap();
}

#[tokio::test]
async fn settings_change_together_or_not_at_all() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let both = |name: &str| SettingsChange {
        server_name: Some(name.into()),
        adults_manage_kids: Some(false),
        ..Default::default()
    };
    assert_eq!(code(owner.change_settings(&both("a\u{200b}b")).await), "invalid");
    assert!(owner.get_settings().await.unwrap().adults_manage_kids);
    let now = owner.change_settings(&both(" The den ")).await.unwrap();
    assert_eq!((now.server_name.as_str(), now.adults_manage_kids), ("The den", false));
    assert_eq!(server.client().get_server().await.unwrap().name, "The den");
}

/// A plain adult may read nothing of the settings and change none of them.
async fn adult(server: &Server, owner: &Client<Wire>) -> Client<Wire> {
    add(owner, "adult", Role::Adult).await;
    server.sign_in("adult").await
}

#[tokio::test]
async fn update_check_is_on_until_an_administrator_turns_it_off() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert!(owner.get_settings().await.unwrap().update_check);
    assert!(server.core.update_check_enabled());
    let off = SettingsChange { update_check: Some(false), ..Default::default() };
    assert!(!owner.change_settings(&off).await.unwrap().update_check);
    assert!(!server.core.update_check_enabled(), "the scheduler's flag follows at once");
    assert!(!owner.get_settings().await.unwrap().update_check);
    let other = adult(&server, &owner).await;
    let on = SettingsChange { update_check: Some(true), ..Default::default() };
    assert_eq!(code(other.change_settings(&on).await), "forbidden");
    assert!(!server.core.update_check_enabled());
}

#[tokio::test]
async fn hardware_encoders_are_auto_or_a_list() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(owner.get_settings().await.unwrap().hw_encoders, "auto");
    let list = |l: &str| SettingsChange { hw_encoders: Some(l.into()), ..Default::default() };
    assert_eq!(owner.change_settings(&list("h264_nvenc, h264_qsv")).await.unwrap().hw_encoders, "h264_nvenc,h264_qsv");
    assert_eq!(owner.change_settings(&list("")).await.unwrap().hw_encoders, "", "none at all");
    assert_eq!(code(owner.change_settings(&list("nvenc; rm")).await), "invalid");
    assert_eq!(owner.get_settings().await.unwrap().hw_encoders, "");
    let other = adult(&server, &owner).await;
    assert_eq!(code(other.change_settings(&list("auto")).await), "forbidden");
}

#[tokio::test]
async fn remote_control_is_on_until_turned_off() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert!(owner.get_settings().await.unwrap().remote_control);
    let off = SettingsChange { remote_control: Some(false), ..Default::default() };
    assert!(!owner.change_settings(&off).await.unwrap().remote_control);
    let other = adult(&server, &owner).await;
    assert_eq!(
        code(other.change_settings(&SettingsChange { remote_control: Some(true), ..Default::default() }).await),
        "forbidden"
    );
    assert!(!owner.get_settings().await.unwrap().remote_control);
}

#[tokio::test]
async fn remote_streaming_is_standard_or_robust() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(owner.get_settings().await.unwrap().remote_streaming, RemoteStreaming::Standard);
    let robust = SettingsChange { remote_streaming: Some(RemoteStreaming::Robust), ..Default::default() };
    assert_eq!(owner.change_settings(&robust).await.unwrap().remote_streaming, RemoteStreaming::Robust);
    let other = adult(&server, &owner).await;
    let standard = SettingsChange { remote_streaming: Some(RemoteStreaming::Standard), ..Default::default() };
    assert_eq!(code(other.change_settings(&standard).await), "forbidden");
    assert_eq!(owner.get_settings().await.unwrap().remote_streaming, RemoteStreaming::Robust);
}

/// The playback settings: what they are at first, that a change keeps the rest, what is refused and that nothing of a
/// refused change is kept, and that only an administrator changes them (LIB2-072, SET-083, SET-095, SET-110 to SET-119).
#[tokio::test]
async fn playback_settings_are_checked_and_for_administrators() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let first = PlaybackSettings {
        direct_play: true,
        max_height: 0,
        max_kbps: 0,
        remote_max_height: 0,
        remote_max_kbps: 0,
        quality_mode: QualityMode::Easy,
        quality_profile: QualityProfile::Balanced,
        preset: EncoderPreset::Veryfast,
        crf: 21,
        video_max_kbps: 0,
        audio_kbps: 0,
        video_args: String::new(),
        output_args: String::new(),
        gpu_paths_off: Vec::new(),
        low_power: false,
        max_speed_percent: 400,
        audio_language: String::new(),
        subtitle_language: String::new(),
    };
    assert_eq!(owner.get_settings().await.unwrap().playback, first);
    let token = server.token("owner").await;
    let send = async |change: &str| {
        let body = format!("{{\"playback\":{change}}}");
        let sent = Some(("application/json", body.as_str()));
        let (status, _, text) = server.raw("PATCH", "/api/v2/settings", Some(token.expose()), sent).await;
        (status.as_u16(), text)
    };

    // Every word, and the ends of every range.
    for words in ["ultrafast", "superfast", "veryfast", "faster", "fast", "medium", "slow", "slower", "veryslow"] {
        assert_eq!(send(&format!("{{\"preset\":\"{words}\"}}")).await.0, 200, "{words}");
    }
    for good in [
        r#"{"qualityMode":"advanced"}"#,
        r#"{"lowPower":true,"maxSpeedPercent":1600,"audioLanguage":"pt-BR","subtitleLanguage":""}"#,
        r#"{"maxSpeedPercent":100}"#,
        r#"{"qualityMode":"expert"}"#,
        r#"{"qualityProfile":"speed"}"#,
        r#"{"qualityProfile":"quality"}"#,
        r#"{"crf":1}"#,
        r#"{"crf":51}"#,
        r#"{"maxHeight":4320,"remoteMaxHeight":4320}"#,
        r#"{"maxKbps":250,"remoteMaxKbps":400000,"videoMaxKbps":400000,"audioKbps":640}"#,
        r#"{"gpuPathsOff":["pipeline:cuda","pipeline:qsv","pipeline:vaapi","pipeline:videotoolbox","tonemap:libplacebo"]}"#,
        r#"{"videoArgs":" -preset slow -x264-params 'keyint=48:bframes=2' ","outputArgs":"-b:a 128k"}"#,
    ] {
        let (status, text) = send(good).await;
        assert_eq!(status, 200, "{good}: {text}");
    }
    let kept = owner.get_settings().await.unwrap().playback;
    assert!(kept.direct_play, "what a change doesn't name stays");
    assert_eq!((kept.crf, kept.preset, kept.max_kbps), (51, EncoderPreset::Veryslow, 250));
    assert_eq!(kept.video_args, "-preset slow -x264-params 'keyint=48:bframes=2'");

    for (bad, field) in [
        (r#"{"directPlay":false,"videoArgs":"-i /etc/passwd"}"#, "/playback/videoArgs"),
        (r#"{"videoArgs":"-vf movie=x"}"#, "/playback/videoArgs"),
        (r#"{"audioLanguage":"e"}"#, "/playback/audioLanguage"),
        (r#"{"subtitleLanguage":"en us"}"#, "/playback/subtitleLanguage"),
        (r#"{"videoArgs":"-preset"}"#, "/playback/videoArgs"),
        (r#"{"videoArgs":"-x264-params stats=out"}"#, "/playback/videoArgs"),
        (r#"{"directPlay":false,"outputArgs":"-b:a ../file"}"#, "/playback/outputArgs"),
        (r#"{"outputArgs":"out.mp4 -y"}"#, "/playback/outputArgs"),
        (r#"{"directPlay":false,"gpuPathsOff":["pipeline:other"]}"#, "/playback/gpuPathsOff"),
        (r#"{"directPlay":false,"maxKbps":249}"#, "/playback/maxKbps"),
        (r#"{"remoteMaxKbps":1}"#, "/playback/remoteMaxKbps"),
        (r#"{"videoMaxKbps":400001}"#, "/playback/videoMaxKbps"),
        (r#"{"audioKbps":31}"#, "/playback/audioKbps"),
        (r#"{"maxHeight":4321}"#, "/playback/maxHeight"),
        (r#"{"remoteMaxHeight":-1}"#, "/playback/remoteMaxHeight"),
        (r#"{"crf":0}"#, "/playback/crf"),
        (r#"{"crf":52}"#, "/playback/crf"),
        (r#"{"qualityMode":"hard"}"#, "/playback/qualityMode"),
        (r#"{"qualityProfile":"best"}"#, "/playback/qualityProfile"),
        (r#"{"preset":"placebo"}"#, "/playback/preset"),
    ] {
        let (status, text) = send(bad).await;
        assert_eq!(status, 400, "{bad}: {text}");
        assert!(text.contains(field), "{bad}: {text}");
    }
    assert_eq!(owner.get_settings().await.unwrap().playback, kept, "nothing of a refused change is kept");

    let other = adult(&server, &owner).await;
    let off = PlaybackSettingsChange { direct_play: Some(false), ..Default::default() };
    let off = SettingsChange { playback: Some(off), ..Default::default() };
    assert_eq!(code(other.change_settings(&off).await), "forbidden");
    assert_eq!(code(other.get_settings().await), "forbidden");
    assert!(owner.get_settings().await.unwrap().playback.direct_play);
}

#[tokio::test]
async fn who_may_start_a_watch_party_is_chosen() {
    let server = Server::start().await;
    let owner = server.owner().await;
    assert_eq!(owner.get_settings().await.unwrap().syncplay_create, SyncplayCreate::Everyone);
    let admins = SettingsChange { syncplay_create: Some(SyncplayCreate::Admins), ..Default::default() };
    assert_eq!(owner.change_settings(&admins).await.unwrap().syncplay_create, SyncplayCreate::Admins);
    let other = adult(&server, &owner).await;
    let adults = SettingsChange { syncplay_create: Some(SyncplayCreate::Adults), ..Default::default() };
    assert_eq!(code(other.change_settings(&adults).await), "forbidden");
    assert_eq!(owner.get_settings().await.unwrap().syncplay_create, SyncplayCreate::Admins);
}

#[tokio::test]
async fn the_name_is_coloured_and_has_a_badge() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let info = server.client().get_server().await.unwrap();
    let texts: Vec<_> = info.name_parts.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(texts, ["Witty", "Media", "Server"]);
    assert_eq!(info.name_parts[1].color.kind, NameColourKind::Accent);
    assert_eq!((info.mark.kind, info.mark.shown.as_str()), (NameMarkKind::Image, "W"));

    let fixed = |hex: &str| NameColour {
        kind: NameColourKind::Static,
        hex: Some(hex.into()),
        token: None,
        stops: None,
        angle: None,
    };
    let spans = vec![NameSpan { from: 0, to: 3, color: fixed("#00aa88"), bold: Some(true) }];
    let change = SettingsChange {
        server_name: Some("The den".into()),
        name_spans: Some(spans.clone()),
        name_mark: Some(NameMark { kind: NameMarkKind::Initials, text: None }),
        ..Default::default()
    };
    let now = owner.change_settings(&change).await.unwrap();
    assert_eq!(now.name_spans, spans);
    let info = server.client().get_server().await.unwrap();
    assert_eq!(info.name_parts.len(), 2);
    assert_eq!((info.name_parts[0].text.as_str(), info.name_parts[0].bold), ("The", Some(true)));
    assert_eq!(info.mark.shown, "TD");

    // Colours picked by hand were for the old letters, so a new name needs them again.
    let renamed = SettingsChange { server_name: Some("Kim's room".into()), ..Default::default() };
    assert_eq!(code(owner.change_settings(&renamed).await), "invalid");
    let renamed = SettingsChange { name_spans: Some(vec![]), name_colouring: Some("pick:0-3".into()), ..renamed };
    let now = owner.change_settings(&renamed).await.unwrap();
    assert_eq!((now.name_colouring.as_str(), now.name_spans.len()), ("pick:0-3", 0));

    for wrong in [
        SettingsChange { name_colouring: Some("pick:5-2".into()), ..Default::default() },
        SettingsChange {
            name_spans: Some(vec![NameSpan { from: 0, to: 40, color: fixed("#00aa88"), bold: None }]),
            ..Default::default()
        },
        SettingsChange {
            name_spans: Some(vec![NameSpan { from: 0, to: 2, color: fixed("teal"), bold: None }]),
            ..Default::default()
        },
        SettingsChange {
            name_mark: Some(NameMark { kind: NameMarkKind::Text, text: Some("ABC".into()) }),
            ..Default::default()
        },
    ] {
        assert_eq!(code(owner.change_settings(&wrong).await), "invalid", "{wrong:?}");
    }
}

#[tokio::test]
async fn the_port_is_chosen_for_the_next_start() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let now = owner.get_network().await.unwrap();
    assert_eq!(
        (now.port, now.set_by, now.next_port),
        (i32::from(server.address.port()), PortSetBy::File, i32::from(server.address.port()))
    );

    // In use: this server's own port is fine, another listener's isn't.
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let busy = PortChange { port: taken.local_addr().unwrap().port().into() };
    assert_eq!(code(owner.change_port(&busy).await), "port_refused");
    assert_eq!(code(owner.change_port(&PortChange { port: 6000 }).await), "port_refused");
    drop(taken);
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let now = owner.change_port(&PortChange { port: free.into() }).await.unwrap();
    assert_eq!(now.next_port, i32::from(free));

    // Only administrators, and the restart is only asked for: the server here keeps going.
    let kid = add(&owner, "kid", Role::Kids).await;
    let kid = server.sign_in(&kid.name).await;
    assert_eq!(code(kid.get_network().await), "forbidden");
    let asked = tokio::spawn({
        let network = server.network.clone();
        async move { network.restart_asked().await }
    });
    owner.restart_server().await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(5), asked).await.unwrap().unwrap();
}

fn pairing() -> NewPairing {
    NewPairing { device: "Living room".into(), platform: "tvos".into() }
}

#[tokio::test]
async fn a_code_signs_a_device_in_once() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let second = add(&owner, "second", Role::Admin).await;
    let device = server.client();
    let p = device.start_pairing(&pairing()).await.unwrap();
    let claim = PairingClaim { secret: p.secret.clone() };
    assert!(!device.claim_pairing(&p.id, &claim).await.unwrap().approved);
    let wrong = PairingClaim { secret: "made up".into_secret() };
    assert_eq!(code(device.claim_pairing(&p.id, &wrong).await), "not_found");

    // Only an adult can look, or answer.
    let typed = PairingCode { code: p.code.to_lowercase().replace('-', " ") };
    let child = server.sign_in("kid").await;
    assert_eq!(code(child.find_pairing(&typed).await), "forbidden");
    let found = owner.find_pairing(&typed).await.unwrap();
    assert_eq!(
        (found.id.as_str(), found.device.as_str(), found.address.as_str()),
        (&*p.id, "Living room", "127.0.0.1")
    );
    let answer = |code: &str, account: Option<&str>| PairingAnswer {
        code: code.into(),
        pin: p.pin.clone(),
        approve: true,
        account_id: account.map(Into::into),
    };
    assert_eq!(code(owner.answer_pairing(&p.id, &answer("AAAAAA", None)).await), "not_found");
    assert_eq!(code(owner.answer_pairing(&p.id, &answer(&p.code, Some(&second.id))).await), "not_allowed");
    owner.answer_pairing(&p.id, &answer(&p.code, Some(&kid.id))).await.unwrap();
    assert_eq!(code(owner.find_pairing(&typed).await), "not_found", "it's been answered");

    let signed_in = device.claim_pairing(&p.id, &claim).await.unwrap().signed_in.unwrap();
    assert_eq!(signed_in.account.name, "kid");
    device.with_token(signed_in.token).get_me().await.unwrap();
    assert_eq!(code(server.client().claim_pairing(&p.id, &claim).await), "not_found", "once only");
}

#[tokio::test]
async fn a_code_can_be_refused_or_taken_back() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let device = server.client();
    let claim = |p: &Pairing| PairingClaim { secret: p.secret.clone() };
    let answer =
        |p: &Pairing, approve| PairingAnswer { code: p.code.clone(), pin: p.pin.clone(), approve, account_id: None };

    let p = device.start_pairing(&pairing()).await.unwrap();
    owner.answer_pairing(&p.id, &answer(&p, false)).await.unwrap();
    assert_eq!(code(device.claim_pairing(&p.id, &claim(&p)).await), "not_found");

    let p = device.start_pairing(&pairing()).await.unwrap();
    // Signing a device in as an administrator takes the password again.
    assert_eq!(code(owner.answer_pairing(&p.id, &answer(&p, true)).await), "confirm_needed");
    confirm(&owner).await;
    owner.answer_pairing(&p.id, &answer(&p, true)).await.unwrap();
    let change = PasswordChange { current: PASSWORD.into_secret(), new: "another good one".into_secret() };
    owner.change_my_password(&change).await.unwrap();
    assert_eq!(code(device.claim_pairing(&p.id, &claim(&p)).await), "not_found", "a new password takes it back");

    for _ in 0..10 {
        device.start_pairing(&pairing()).await.unwrap();
    }
    assert_eq!(code(device.start_pairing(&pairing()).await), "too_many_tries");
}

#[tokio::test]
async fn a_device_shows_a_changing_pin_that_approving_it_takes() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let device = server.client();
    let p = device.start_pairing(&pairing()).await.unwrap();
    let pin = p.pin.clone().expect("a new server asks for one");
    assert!(pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit()), "{pin}");
    let claim = PairingClaim { secret: p.secret.clone() };
    assert!(p.pin_expires_at.is_some(), "and says when it changes");
    let state = device.claim_pairing(&p.id, &claim).await.unwrap();
    assert!(state.pin.is_some() && state.pin_expires_at.is_some(), "and asking gives the one for now");
    assert!(owner.find_pairing(&PairingCode { code: p.code.clone() }).await.unwrap().pin_needed);

    let answer = |pin: Option<&str>, approve| PairingAnswer {
        code: p.code.clone(),
        pin: pin.map(Into::into),
        approve,
        account_id: Some(kid.id.clone()),
    };
    assert_eq!(code(owner.answer_pairing(&p.id, &answer(None, true)).await), "invalid");
    let wrong = match owner.answer_pairing(&p.id, &answer(Some("nope"), true)).await {
        Err(witty_client_api::Error::Problem(problem)) => problem,
        other => panic!("expected a problem, not {other:?}"),
    };
    assert_eq!((wrong.code.as_str(), wrong.field.as_deref(), wrong.tries_left), ("pairing_pin", Some("/pin"), Some(4)));
    assert!(!device.claim_pairing(&p.id, &claim).await.unwrap().approved);
    // As people type it.
    let spaced = format!("{} {}", &pin[..3], &pin[3..]);
    owner.answer_pairing(&p.id, &answer(Some(&spaced), true)).await.unwrap();
    assert!(device.claim_pairing(&p.id, &claim).await.unwrap().signed_in.is_some());

    // Refusing one never takes it, and the settings can do without.
    let p = device.start_pairing(&pairing()).await.unwrap();
    let refuse = PairingAnswer { code: p.code.clone(), pin: None, approve: false, account_id: None };
    owner.answer_pairing(&p.id, &refuse).await.unwrap();
    let off = SettingsChange { pairing_pin: Some(false), ..Default::default() };
    assert!(!owner.change_settings(&off).await.unwrap().pairing_pin);
    let p = device.start_pairing(&pairing()).await.unwrap();
    assert!(p.pin.is_none() && p.pin_expires_at.is_none());
    let approve = PairingAnswer { code: p.code.clone(), pin: None, approve: true, account_id: Some(kid.id.clone()) };
    owner.answer_pairing(&p.id, &approve).await.unwrap();
}

#[tokio::test]
async fn too_many_wrong_pins_make_approving_a_device_wait() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let device = server.client();
    let p = device.start_pairing(&pairing()).await.unwrap();
    let answer = |pin: &str, approve| PairingAnswer {
        code: p.code.clone(),
        pin: Some(pin.into()),
        approve,
        account_id: Some(kid.id.clone()),
    };
    for _ in 0..4 {
        assert_eq!(code(owner.answer_pairing(&p.id, &answer("nope", true)).await), "pairing_pin");
    }
    assert_eq!(code(owner.answer_pairing(&p.id, &answer("nope", true)).await), "too_many_tries");
    // The address's own wait is a second; the device's is longer, and the right PIN doesn't get past it.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let now = device.claim_pairing(&p.id, &PairingClaim { secret: p.secret.clone() }).await.unwrap();
    let held = match owner.answer_pairing(&p.id, &answer(&now.pin.unwrap(), true)).await {
        Err(witty_client_api::Error::Problem(problem)) => problem,
        other => panic!("expected a problem, not {other:?}"),
    };
    let until: jiff::Timestamp = held.retry_at.as_deref().unwrap().parse().unwrap();
    assert!(held.code == "too_many_tries" && until.as_second() > jiff::Timestamp::now().as_second() + 60, "{held:?}");
    // It can still be refused, once the address's own wait is over.
    tokio::time::sleep(std::time::Duration::from_millis(2100)).await;
    owner.answer_pairing(&p.id, &answer("", false)).await.unwrap();
}

#[tokio::test]
async fn a_code_made_for_a_device_signs_it_in_once() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let second = add(&owner, "second", Role::Admin).await;
    let to = |account: Option<&str>| NewDeviceInvite { account_id: account.map(Into::into) };
    let typed = |c: &str| InviteCode { code: c.into(), device: "Living room".into(), platform: "tvos".into() };

    // Only an adult makes one, and never for another adult.
    let child = server.sign_in("kid").await;
    assert_eq!(code(child.invite_device(&to(None)).await), "forbidden");
    assert_eq!(code(owner.invite_device(&to(Some(&second.id))).await), "not_allowed");

    let made = owner.invite_device(&to(Some(&kid.id))).await.unwrap();
    let device = server.client();
    assert_eq!(code(device.redeem_invite(&typed("AAAAA-AAAAA")).await), "not_found");
    let as_typed = made.code.to_lowercase().replace('-', " ");
    let signed_in = device.redeem_invite(&typed(&as_typed)).await.unwrap();
    assert_eq!(signed_in.account.name, "kid");
    server.client().with_token(signed_in.token).get_me().await.unwrap();
    assert_eq!(code(device.redeem_invite(&typed(&made.code)).await), "not_found", "once only");

    // A new one replaces the one before.
    let old = owner.invite_device(&to(Some(&kid.id))).await.unwrap();
    owner.invite_device(&to(Some(&kid.id))).await.unwrap();
    assert_eq!(code(device.redeem_invite(&typed(&old.code)).await), "not_found");
}

#[tokio::test]
async fn a_code_for_an_administrator_takes_the_password_and_ends_with_its_session() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let to_me = NewDeviceInvite { account_id: None };
    let typed = |c: &str| InviteCode { code: c.into(), device: "Desk".into(), platform: "web".into() };
    let elsewhere = server.sign_in("owner").await;
    assert_eq!(code(elsewhere.invite_device(&to_me).await), "confirm_needed");
    confirm(&elsewhere).await;
    let made = elsewhere.invite_device(&to_me).await.unwrap();
    let session = elsewhere.list_sessions().await.unwrap().sessions.into_iter().find(|s| s.current).unwrap();
    owner.delete_session(&session.id).await.unwrap();
    assert_eq!(code(server.client().redeem_invite(&typed(&made.code)).await), "not_found", "its session ended");

    confirm(&owner).await;
    let made = owner.invite_device(&to_me).await.unwrap();
    assert_eq!(server.client().redeem_invite(&typed(&made.code)).await.unwrap().account.name, "owner");
}

#[tokio::test]
async fn whoever_made_a_code_sees_it_used_and_can_take_it_back() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let to_kid = NewDeviceInvite { account_id: Some(kid.id.clone()) };
    let typed = |c: &str| InviteCode { code: c.into(), device: "Tablet".into(), platform: "web".into() };

    let made = owner.invite_device(&to_kid).await.unwrap();
    assert_eq!(owner.get_device_invite(&made.id).await.unwrap().used_by, None);
    // It's nobody else's to see or to take back, not even the same person's on another device.
    let elsewhere = server.sign_in("owner").await;
    assert_eq!(code(elsewhere.get_device_invite(&made.id).await), "not_found");
    assert_eq!(code(elsewhere.cancel_device_invite(&made.id).await), "not_found");
    let device = server.client().redeem_invite(&typed(&made.code)).await.unwrap();
    assert_eq!(owner.get_device_invite(&made.id).await.unwrap().used_by.as_deref(), Some("Tablet"));
    owner.cancel_device_invite(&made.id).await.unwrap();
    server.client().with_token(device.token).get_me().await.expect("a device that used it stays signed in");

    let made = owner.invite_device(&to_kid).await.unwrap();
    owner.cancel_device_invite(&made.id).await.unwrap();
    assert_eq!(code(server.client().redeem_invite(&typed(&made.code)).await), "not_found");
    assert_eq!(code(owner.get_device_invite(&made.id).await), "not_found");
}

#[tokio::test]
async fn an_app_proves_it_knows_a_code_and_never_sends_it() {
    let hex = |b: &[u8; 32]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let bytes = |s: &str| -> [u8; 32] {
        let b: Vec<u8> = (0..32).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect();
        b.try_into().unwrap()
    };
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let made = owner.invite_device(&NewDeviceInvite { account_id: Some(kid.id.clone()) }).await.unwrap();
    let app = server.client();
    let keys = wms_core::code_keys(&made.code.to_lowercase()).unwrap();
    let nonce = [7; 32];
    let ask = InviteQuestion { find: hex(&keys.find), nonce: hex(&nonce) };

    // The server goes first, and its proof is of this conversation with this server.
    let said = app.challenge_invite(&ask).await.unwrap();
    assert_eq!(said.server_id, app.get_server().await.unwrap().id);
    let theirs = bytes(&said.nonce);
    let proof = |who, server_nonce: &[u8; 32]| wms_core::prove(&keys.proof, who, &nonce, server_nonce, &said.server_id);
    assert_eq!(said.proof, hex(&proof(wms_core::Proof::Server, &theirs)));
    let answer = |server_nonce: &[u8; 32], proof: &[u8; 32]| InviteProof {
        find: hex(&keys.find),
        nonce: hex(&nonce),
        server_nonce: hex(server_nonce),
        proof: hex(proof),
        device: "Phone".into(),
        platform: "ios".into(),
    };

    // The server's own proof sent back is no proof, and a challenge is answered once.
    let echoed = answer(&theirs, &bytes(&said.proof));
    assert_eq!(code(app.answer_invite(&echoed).await), "not_found");
    let late = answer(&theirs, &proof(wms_core::Proof::Device, &theirs));
    assert_eq!(code(app.answer_invite(&late).await), "not_found");
    let theirs = bytes(&app.challenge_invite(&ask).await.unwrap().nonce);
    let right = answer(&theirs, &proof(wms_core::Proof::Device, &theirs));
    let signed_in = app.answer_invite(&right).await.unwrap();
    assert_eq!(signed_in.account.name, "kid");
    assert_eq!(owner.get_device_invite(&made.id).await.unwrap().used_by.as_deref(), Some("Phone"));
    assert_eq!(code(app.challenge_invite(&ask).await), "not_found", "used once");

    // A code of another server's is simply not here, and three wrong proofs end one that is.
    let made = owner.invite_device(&NewDeviceInvite { account_id: Some(kid.id) }).await.unwrap();
    let elsewhere = InviteQuestion { find: hex(&[1; 32]), nonce: hex(&nonce) };
    assert_eq!(code(app.challenge_invite(&elsewhere).await), "not_found");
    let find = hex(&wms_core::code_keys(&made.code).unwrap().find);
    for _ in 0..3 {
        let said = app.challenge_invite(&InviteQuestion { find: find.clone(), nonce: hex(&nonce) }).await.unwrap();
        let wrong = InviteProof { find: find.clone(), ..answer(&bytes(&said.nonce), &[0; 32]) };
        assert_eq!(code(app.answer_invite(&wrong).await), "not_found");
    }
    assert_eq!(code(owner.get_device_invite(&made.id).await), "not_found");
}

#[tokio::test]
async fn live_events_reach_only_those_they_are_for() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let (mut admin, mut child) = (
        server.listen(&server.token("owner").await, None).await,
        server.listen(&server.token("kid").await, None).await,
    );
    assert_eq!(admin.kind().await, Some(EventKind::Resync));
    let (seen, first) = child.next().await.unwrap();
    assert_eq!(first.kind, EventKind::Resync);

    // A task is the administrator's news. The child hears nothing of it, and then of the new name.
    let task = owner.start_task(&TaskStart { job: Job::Housekeeping }).await.unwrap();
    let mut states = Vec::new();
    while states.last() != Some(&TaskState::Done) {
        let (_, event) = admin.next().await.unwrap();
        assert_eq!((event.kind, event.id.as_ref()), (EventKind::Tasks, Some(&task.id)));
        states.push(event.task.unwrap().state);
    }
    let name = SettingsChange { server_name: Some("The den".into()), ..Default::default() };
    owner.change_settings(&name).await.unwrap();
    assert_eq!(child.kind().await, Some(EventKind::Server));

    // Coming back with the last id brings what was missed, and an unknown id starts over.
    let token = server.token("kid").await;
    assert_eq!(server.listen(&token, Some(&seen)).await.kind().await, Some(EventKind::Server));
    assert_eq!(server.listen(&token, Some("gone-1")).await.kind().await, Some(EventKind::Resync));

    // New limits apply to a stream that's open.
    let none = Limits { library_ids: Some(vec![]), ..Limits::default() };
    owner.set_limits(&kid.id, &none).await.unwrap();
    assert_eq!(child.kind().await, Some(EventKind::Me));
    let folder = tempfile::tempdir().unwrap();
    let folders = vec![folder.path().to_str().unwrap().to_owned()];
    owner.create_library(&LibraryInput { name: "Films".into(), kind: LibraryKind::Movies, folders }).await.unwrap();
    owner.change_settings(&name).await.unwrap();
    assert_eq!(child.kind().await, Some(EventKind::Server), "nothing about a library it can't see");

    owner.delete_account(&kid.id).await.unwrap();
    while let Some((_, event)) = child.next().await {
        assert_eq!(event.kind, EventKind::Me);
    }
}

#[tokio::test]
async fn a_stream_ends_with_its_session_or_the_server() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let (here, there) = (server.token("owner").await, server.token("owner").await);
    let (mut one, mut two) = (server.listen(&here, None).await, server.listen(&there, None).await);
    assert_eq!((one.kind().await, two.kind().await), (Some(EventKind::Resync), Some(EventKind::Resync)));
    server.client().with_token(here).delete_session("current").await.unwrap();
    assert_eq!(one.kind().await, None);

    let mut open = Vec::new();
    for _ in 0..7 {
        open.push(server.listen(&there, None).await);
    }
    let (status, _, text) = server.raw("GET", "/api/v2/events", Some(there.expose()), None).await;
    assert_eq!((status.as_u16(), text.contains("too many")), (409, true));
    drop(open);

    owner.get_me().await.unwrap();
    server.core.stop();
    assert_eq!(two.kind().await, None);
}

/// Signs the owner in as the server's own page does, and gives back the cookie.
async fn browser(server: &Server, page: &str) -> (StatusCode, Option<String>) {
    let token = server.token("owner").await;
    let sign = format!("Bearer {}", token.expose());
    let headers = [("authorization", sign.as_str()), ("origin", page)];
    let (status, headers, body) = server.send("POST", "/api/v2/sessions/cookie", &headers).await;
    assert!(!body.contains(token.expose()));
    (status, headers.get("set-cookie").map(|v| v.to_str().unwrap().to_owned()))
}

#[tokio::test]
async fn a_browser_keeps_its_sign_in_in_a_cookie() {
    let server = Server::start().await;
    server.owner().await;
    let page = format!("http://{}", server.address);

    let (status, cookie) = browser(&server, &page).await;
    let cookie = cookie.unwrap();
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(cookie.contains("; HttpOnly") && cookie.contains("; SameSite=Strict"), "{cookie}");
    assert!(!cookie.contains("Secure"), "a page that came over HTTP couldn't send it back");
    assert!(browser(&server, &page.replace("http:", "https:")).await.1.unwrap().contains("; Secure"));
    for other in ["http://evil.example", "null", "http://127.0.0.1:1"] {
        assert_eq!(browser(&server, other).await, (StatusCode::FORBIDDEN, None), "{other}");
    }

    let cookie = cookie.split(';').next().unwrap();
    let status = async |method, path, headers: &[(&str, &str)]| server.send(method, path, headers).await.0.as_u16();
    assert_eq!(status("GET", "/api/v2/me", &[("cookie", cookie)]).await, 200);
    // A browser adds the cookie to what any page asks for, so a change has to come from ours.
    let path = "/api/v2/sessions/999";
    assert_eq!(status("DELETE", path, &[("cookie", cookie)]).await, 401);
    assert_eq!(status("DELETE", path, &[("cookie", cookie), ("origin", "http://127.0.0.1:1")]).await, 401);
    assert_eq!(status("DELETE", path, &[("cookie", cookie), ("origin", &page)]).await, 404);
    // A cookie can't be used to get another: that takes the token.
    assert_eq!(status("POST", "/api/v2/sessions/cookie", &[("cookie", cookie), ("origin", &page)]).await, 403);

    assert_eq!(status("DELETE", "/api/v2/sessions/current", &[("cookie", cookie), ("origin", &page)]).await, 204);
    assert_eq!(status("GET", "/api/v2/me", &[("cookie", cookie)]).await, 401);
}

fn tap(name: &str) -> Credentials {
    Credentials { name: name.into(), password: None, code: None, device: "tv".into() }
}

/// A kids' account with no password.
async fn add_child(owner: &Client<Wire>, name: &str) -> Account {
    let new = NewAccount { name: name.into(), password: None, role: Role::Kids, picture: None };
    owner.create_account(&new).await.unwrap()
}

/// A device signed in with a tap.
async fn tapped(server: &Server, name: &str) -> Client<Wire> {
    server.client().with_token(server.client().create_session(&tap(name)).await.unwrap().token)
}

fn star() -> Picture {
    Picture { shape: PictureShape::Star, colour: PictureColour::Blue }
}

#[tokio::test]
async fn whos_watching() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Role::Adult).await;
    let kid = NewAccount { name: "kid".into(), password: None, role: Role::Kids, picture: Some(star()) };
    let kid = owner.create_account(&kid).await.unwrap();
    assert!(!kid.has_password);
    let no_password = NewAccount { name: "grown".into(), password: None, role: Role::Adult, picture: None };
    assert_eq!(code(owner.create_account(&no_password).await), "invalid");

    // At home: everyone, with a picture, and who needs no password.
    let shown = server.client().list_profiles().await.unwrap();
    assert!(shown.shown);
    let names: Vec<_> = shown.profiles.iter().map(|p| (p.name.as_str(), p.needs_password)).collect();
    assert_eq!(names, [("adult", true), ("kid", false), ("owner", true)]);
    assert_eq!(shown.profiles[1].picture, Some(star()));
    let child = server.client().create_session(&tap("kid")).await.unwrap();
    assert_eq!(child.account.name, "kid");
    assert_eq!(code(server.client().create_session(&tap("adult")).await), "wrong_password");
    let typed = Credentials { password: Some("anything".into_secret()), ..tap("kid") };
    assert_eq!(code(server.client().create_session(&typed).await), "wrong_password", "a password matches none");

    // Away from home: nothing, unless the settings say so, and then everyone needs a password.
    let away = server.away().list_profiles().await.unwrap();
    assert!(!away.shown && away.profiles.is_empty());
    let on = SettingsChange { profiles_away: Some(true), ..Default::default() };
    owner.change_settings(&on).await.unwrap();
    let away = server.away().list_profiles().await.unwrap();
    assert!(away.shown && away.profiles.iter().all(|p| p.needs_password));
    assert_eq!(code(server.away().create_session(&tap("kid")).await), "wrong_password");

    // Names instead of pictures: no tapping, even at home.
    let names = SettingsChange { sign_in_screen: Some(SignInScreen::Names), ..Default::default() };
    assert_eq!(owner.change_settings(&names).await.unwrap().sign_in_screen, SignInScreen::Names);
    assert!(!server.client().list_profiles().await.unwrap().shown);
    assert_eq!(code(server.client().create_session(&tap("kid")).await), "wrong_password");

    // A password can be taken away from a child, never from an adult.
    let adult = owner.list_accounts().await.unwrap().accounts.into_iter().find(|a| a.name == "adult").unwrap();
    assert_eq!(code(owner.remove_password(&adult.id).await), "conflict");
    let guest = add(&owner, "guest", Role::Guest).await;
    assert!(guest.has_password);
    owner.remove_password(&guest.id).await.unwrap();
    let back = SettingsChange { sign_in_screen: Some(SignInScreen::Profiles), ..Default::default() };
    owner.change_settings(&back).await.unwrap();
    server.client().create_session(&tap("guest")).await.unwrap();
}

#[tokio::test]
async fn pictures_are_chosen_from_a_list() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add_child(&owner, "kid").await;
    assert_eq!(kid.picture, None, "the first letter");
    let token = server.client().create_session(&tap("kid")).await.unwrap().token;
    let child = server.client().with_token(token.clone());
    let chosen = child.set_my_picture(&PictureChoice { picture: Some(star()) }).await.unwrap();
    assert_eq!(chosen.picture, Some(star()));
    let input = AccountInput { name: "kid".into(), display_name: None, picture: None, show_username: None };
    assert_eq!(owner.update_account(&kid.id, &input).await.unwrap().picture, None);
    let (status, _, _) = server
        .raw(
            "PUT",
            "/api/v2/me/picture",
            Some(token.expose()),
            Some(("application/json", r#"{"picture":{"shape":"skull","colour":"blue"}}"#)),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "only the shapes on the list");
}

#[tokio::test]
async fn the_ratings_an_age_limit_lets_through_are_told() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    // Anyone signed in may read them.
    let guide = server.sign_in(&kid.name).await.get_ratings().await.unwrap();
    assert_eq!(guide.country, "US");
    let film =
        guide.systems.iter().find(|s| s.country.as_deref() == Some("US") && s.kinds == [RatedKind::Film]).unwrap();
    let to_13: Vec<_> = film.ratings.iter().filter(|r| r.age <= 13).map(|r| r.label.as_str()).collect();
    assert_eq!(to_13, ["G", "PG", "PG-13"]);
    for s in &guide.systems {
        assert!(!s.kinds.is_empty() && !s.kinds.contains(&RatedKind::Unknown), "{}", s.id);
        assert!(s.ratings.is_sorted_by_key(|r| r.age), "{}", s.id);
    }
    // Every country offered can be chosen, and no other.
    for c in &guide.countries {
        let to = SettingsChange { rating_country: Some(c.code.clone()), ..Default::default() };
        assert_eq!(owner.change_settings(&to).await.unwrap().rating_country, c.code);
    }
    let made_up = SettingsChange { rating_country: Some("XX".into()), ..Default::default() };
    assert_eq!(code(owner.change_settings(&made_up).await), "invalid");
    assert_eq!(code(server.client().get_ratings().await), "signed_out");
}

#[tokio::test]
async fn switching_profile() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Role::Adult).await;
    let kid = add_child(&owner, "kid").await;
    let sis = add_child(&owner, "sis").await;

    // To an account with a password, and the device is signed out of the one it had.
    let to = |name: &str, password: Option<&str>, pin: Option<&str>| ProfileSwitch {
        name: name.into(),
        password: password.map(IntoSecret::into_secret),
        code: None,
        device: "tv".into(),
        parents_pin: pin.map(IntoSecret::into_secret),
    };
    let device = server.sign_in("owner").await;
    assert_eq!(code(device.switch_profile(&to("OWNER", Some(PASSWORD), None)).await), "conflict");
    assert_eq!(code(device.switch_profile(&to("adult", Some("wrong"), None)).await), "wrong_password");
    device.get_me().await.expect("still signed in after a wrong try");
    let switched = device.switch_profile(&to("adult", Some(PASSWORD), None)).await.unwrap();
    assert_eq!(code(device.get_me().await), "signed_out");
    let device = server.client().with_token(switched.token);
    assert_eq!(device.get_me().await.unwrap().name, "adult");

    // A child kept on a device needs a parent to leave it.
    let kept = Limits { kept_on_device: Some(true), ..Limits::default() };
    owner.set_limits(&kid.id, &kept).await.unwrap();
    // Without a PIN set, nothing is asked for.
    tapped(&server, "kid").await.switch_profile(&to("sis", None, None)).await.unwrap();
    let bad = SettingsChange { parents_pin: Some("12ab".into_secret()), ..Default::default() };
    assert_eq!(code(owner.change_settings(&bad).await), "invalid");
    let pin = SettingsChange { parents_pin: Some("2468".into_secret()), ..Default::default() };
    assert!(owner.change_settings(&pin).await.unwrap().parents_pin_set);
    let device = tapped(&server, "kid").await;
    assert_eq!(code(device.switch_profile(&to("sis", None, None)).await), "parents_pin");
    assert_eq!(code(device.delete_session("current").await), "parents_pin", "nor by signing out");
    assert_eq!(code(device.delete_other_sessions().await), "parents_pin");
    assert_eq!(code(device.switch_profile(&to("sis", None, Some("1357"))).await), "wrong_pin");
    device.get_me().await.expect("still the child's");
    device.switch_profile(&to("sis", None, Some("2468"))).await.unwrap();
    // Or the password of the account it goes to.
    tapped(&server, "kid").await.switch_profile(&to("adult", Some(PASSWORD), None)).await.unwrap();
    // A child that isn't kept on the device goes where a tap goes. Children start kept.
    let free = Limits { kept_on_device: None, ..owner.get_limits(&sis.id).await.unwrap() };
    owner.set_limits(&sis.id, &free).await.unwrap();
    let sis = tapped(&server, "sis").await;
    sis.switch_profile(&to("kid", None, None)).await.unwrap();
}

#[tokio::test]
async fn an_account_past_its_last_day_is_out_everywhere_until_the_day_is_moved() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let guest = add(&owner, "visitor", Role::Guest).await;
    let device = server.sign_in("visitor").await;
    let typed = |name: &str, password: &str| Credentials {
        name: name.into(),
        password: Some(password.into_secret()),
        code: None,
        device: "d".into(),
    };
    let lasts = |day: Option<&str>| Limits { last_day: day.map(str::to_owned), ..Limits::default() };
    assert_eq!(code(owner.set_limits(&guest.id, &lasts(Some("whenever!!"))).await), "invalid");
    owner.set_limits(&guest.id, &lasts(Some("2999-12-31"))).await.unwrap();
    device.get_me().await.expect("still its time");

    owner.set_limits(&guest.id, &lasts(Some("2020-01-31"))).await.unwrap();
    assert_eq!(code(device.get_me().await), "signed_out");
    assert_eq!(code(server.client().create_session(&typed("visitor", PASSWORD)).await), "account_ended");
    assert_eq!(
        code(server.client().create_session(&typed("visitor", "wrong")).await),
        "wrong_password",
        "nothing told"
    );
    let listed = owner.list_accounts().await.unwrap().accounts;
    let shown = listed.iter().find(|a| a.id == guest.id).unwrap();
    assert_eq!(shown.last_day.as_deref(), Some("2020-01-31"));

    owner.set_limits(&guest.id, &lasts(None)).await.unwrap();
    device.get_me().await.expect("the day was taken away");
}

#[tokio::test]
async fn things_that_cant_be_undone_ask_for_the_password_again() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let new_admin =
        NewAccount { name: "second".into(), password: Some(PASSWORD.into_secret()), role: Role::Admin, picture: None };
    assert_eq!(code(owner.create_account(&new_admin).await), "confirm_needed");
    confirm(&owner).await;
    let second = owner.create_account(&new_admin).await.unwrap();

    // Only this device is confirmed.
    let elsewhere = server.sign_in("owner").await;
    assert_eq!(code(elsewhere.delete_account(&second.id).await), "confirm_needed");
    owner.delete_account(&second.id).await.unwrap();

    // Kids' accounts don't need it.
    let kid = add(&owner, "kid", Role::Kids).await;
    elsewhere.delete_account(&kid.id).await.unwrap();
}

#[tokio::test]
async fn two_factor_sign_in() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let state = owner.get_two_factor().await.unwrap();
    assert_eq!((state.on, state.recovery_left, state.available), (false, 0, true));

    // Setting it up takes a confirmed session, and nothing changes until a code works.
    assert_eq!(code(owner.start_two_factor().await), "confirm_needed");
    confirm(&owner).await;
    let setup = owner.start_two_factor().await.unwrap();
    assert!(setup.uri.starts_with("otpauth://totp/"), "{}", setup.uri);
    assert!(setup.uri.contains(&format!("secret={}", setup.secret)));
    server.sign_in("owner").await;
    let wrong = TwoFactorCode { code: "000000".into() };
    let wrong =
        if wms_core::current_code(&setup.secret) == "000000" { TwoFactorCode { code: "111111".into() } } else { wrong };
    assert_eq!(code(owner.turn_on_two_factor(&wrong).await), "code_wrong");
    let other = server.sign_in("owner").await;
    let now = TwoFactorCode { code: wms_core::current_code(&setup.secret) };
    let codes = owner.turn_on_two_factor(&now).await.unwrap().codes;
    assert_eq!(codes.len(), 8);
    assert_eq!(code(other.get_me().await), "signed_out", "other devices are signed out");
    assert!(owner.get_me().await.unwrap().two_factor);

    // Signing in now takes a code: each works once, and a recovery code is used up.
    let mut with =
        Credentials { name: "owner".into(), password: Some(PASSWORD.into_secret()), code: None, device: "d".into() };
    let client = server.client();
    assert_eq!(code(client.create_session(&with).await), "code_needed");
    with.code = Some(wms_core::current_code(&setup.secret));
    assert_eq!(code(client.create_session(&with).await), "code_wrong", "that step's code was used to turn it on");
    with.code = Some(codes[0].to_uppercase());
    client.create_session(&with).await.unwrap();
    assert_eq!(code(client.create_session(&with).await), "code_wrong", "a recovery code works once");
    assert_eq!(owner.get_two_factor().await.unwrap().recovery_left, 7);

    // Five refusals from this address so far: the next try waits a second, like any guessing. Being asked for a
    // code isn't a try.
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    // Confirming takes the code too.
    with.code = Some(codes[1].clone());
    let fresh = server.client().with_token(server.client().create_session(&with).await.unwrap().token);
    assert_eq!(
        code(fresh.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await),
        "code_needed"
    );
    fresh.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: Some(codes[2].clone()) }).await.unwrap();
    fresh.turn_off_two_factor().await.unwrap();
    assert!(!fresh.get_me().await.unwrap().two_factor);

    // Kids can't have it; administrators reset it for others, but not for another administrator.
    let kid = add(&owner, "kid", Role::Kids).await;
    let child = server.sign_in("kid").await;
    assert!(!child.get_two_factor().await.unwrap().available);
    assert_eq!(code(owner.reset_two_factor(&owner.get_me().await.unwrap().id).await), "conflict");
    owner.reset_two_factor(&kid.id).await.unwrap();
    let second = add(&owner, "second", Role::Admin).await;
    assert_eq!(code(owner.reset_two_factor(&second.id).await), "not_allowed");
}

#[tokio::test]
async fn time_that_runs_out_while_playing_is_counted_when_it_stops() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    let time = TimeRules { school_day_minutes: Some(1), weekend_minutes: Some(1), ..TimeRules::default() };
    let limits = Limits { time: Some(time), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let token = server.token("kid").await;
    let child = server.client().with_token(token.clone());
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    // Midday, so the minute below never crosses into the next day.
    let now = jiff::ZonedDateTime::now();
    let to_noon = (12 * 3600 - i64::from(now.hour()) * 3600 - i64::from(now.minute()) * 60).rem_euclid(24 * 3600);
    server.core.turn_screen_clock(Duration::from_secs(to_noon.unsigned_abs()));
    let playing = server.core.start_playing(&viewer).await.unwrap();
    // The player says nothing for the whole minute: only the stream's own stop knows of it.
    server.core.turn_screen_clock(Duration::from_secs(61));
    tokio::time::timeout(Duration::from_secs(5), playing.ended()).await.expect("playing stops");
    assert!(playing.is_over());
    let over = child.get_screen_time(&kid.id).await.unwrap();
    assert_eq!((over.allowed, over.reason), (false, Some(ScreenTimeReason::Allowance)));
    assert!((61..=65).contains(&over.used_seconds), "{}", over.used_seconds);
}

#[tokio::test]
async fn screen_time_is_counted_and_runs_out() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let kid = add(&owner, "kid", Role::Kids).await;
    // A minute a day, and no hours, so the day of the week doesn't matter.
    let time = TimeRules { school_day_minutes: Some(1), weekend_minutes: Some(1), ..TimeRules::default() };
    let limits = Limits { time: Some(time), ..owner.get_limits(&kid.id).await.unwrap() };
    owner.set_limits(&kid.id, &limits).await.unwrap();
    let wrong = TimeRules { from: Some("21:00".into()), weekend_until: Some("20:00".into()), ..TimeRules::default() };
    let wrong = Limits { time: Some(wrong), ..Limits::default() };
    assert_eq!(code(owner.set_limits(&kid.id, &wrong).await), "invalid");

    let token = server.token("kid").await;
    let child = server.client().with_token(token.clone());
    let viewer = server.core.viewer(token.expose()).await.unwrap().unwrap();
    // Midday, so the 70 seconds below never cross into the next day.
    let now = jiff::ZonedDateTime::now();
    let to_noon = (12 * 3600 - i64::from(now.hour()) * 3600 - i64::from(now.minute()) * 60).rem_euclid(24 * 3600);
    server.core.turn_screen_clock(Duration::from_secs(to_noon.unsigned_abs()));
    let playing = server.core.start_playing(&viewer).await.unwrap();
    server.core.turn_screen_clock(Duration::from_secs(30));
    assert!(server.core.still_watching(&viewer).await.is_some_and(|v| v.allowed));
    server.core.turn_screen_clock(Duration::from_secs(40));
    server.core.still_watching(&viewer).await;
    let over = child.get_screen_time(&kid.id).await.unwrap();
    assert_eq!((over.allowed, over.reason, over.used_seconds), (false, Some(ScreenTimeReason::Allowance), 70));
    assert!(over.message.is_some_and(|m| m.contains("screen time")));
    assert!(matches!(server.core.start_playing(&viewer).await, Err(wms_core::Error::ScreenTime(_))));
    tokio::time::timeout(Duration::from_secs(5), playing.ended()).await.expect("playing stops");
    assert!(playing.is_over() && !playing.sent());

    // Only whoever looks after it can give more.
    assert_eq!(code(child.give_extra_time(&kid.id, &ExtraTime { minutes: 5 }).await), "forbidden");
    let more = owner.give_extra_time(&kid.id, &ExtraTime { minutes: 5 }).await.unwrap();
    assert_eq!((more.allowed, more.allowance_seconds, more.remaining_seconds), (true, Some(360), Some(290)));
    server.core.start_playing(&viewer).await.unwrap();
    assert_eq!(code(owner.give_extra_time(&kid.id, &ExtraTime { minutes: 0 }).await), "invalid");

    // Whose certificates titles use.
    assert_eq!(owner.get_settings().await.unwrap().rating_country, "US");
    let gb = SettingsChange { rating_country: Some("GB".into()), ..Default::default() };
    assert_eq!(owner.change_settings(&gb).await.unwrap().rating_country, "GB");
    let nowhere = SettingsChange { rating_country: Some("XX".into()), ..Default::default() };
    assert_eq!(code(owner.change_settings(&nowhere).await), "invalid");

    // Nothing limits an adult, but what they play is still counted.
    let me = owner.get_me().await.unwrap();
    assert!(owner.get_screen_time(&me.id).await.unwrap().allowed);
}

#[tokio::test]
async fn what_is_written_beside_the_media_is_on_until_it_is_turned_off() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let now = owner.get_settings().await.unwrap();
    assert!(now.save_metadata && now.save_wittyinfo);
    let off = SettingsChange { save_metadata: Some(false), ..Default::default() };
    let now = owner.change_settings(&off).await.unwrap();
    assert!(!now.save_metadata && now.save_wittyinfo, "one at a time");
    assert!(!server.core.settings().await.unwrap().writes_wittyinfo(), "the info file needs the metadata too");
    let both = SettingsChange { save_metadata: Some(true), save_wittyinfo: Some(false), ..Default::default() };
    let now = owner.change_settings(&both).await.unwrap();
    assert!(now.save_metadata && !now.save_wittyinfo);
    assert!(!owner.get_settings().await.unwrap().save_wittyinfo, "kept");
    assert!(!server.core.settings().await.unwrap().writes_wittyinfo());
    // So is listening to new episodes after a scan.
    assert!(now.find_credits);
    let quiet = SettingsChange { find_credits: Some(false), ..Default::default() };
    assert!(!owner.change_settings(&quiet).await.unwrap().find_credits);
    assert!(!owner.get_settings().await.unwrap().find_credits, "kept");
}

fn at(path: &std::path::Path) -> ListFolderQuery {
    ListFolderQuery { path: Some(path.to_str().unwrap().to_owned()), discs: None, hidden: None, as_admin: None }
}

#[tokio::test]
async fn an_administrator_looks_into_folders() {
    let server = Server::start().await;
    let owner = server.owner().await;
    add(&owner, "adult", Role::Adult).await;
    let root = tempfile::tempdir().unwrap();
    // Without Windows' \\?\ prefix, which canonicalize adds: the server answers paths without it.
    let canonical = std::fs::canonicalize(root.path()).unwrap();
    let canonical = std::path::PathBuf::from(canonical.to_str().unwrap().trim_start_matches(r"\\?\"));
    for dir in ["b-folder", "A-folder", ".hidden"] {
        std::fs::create_dir(canonical.join(dir)).unwrap();
    }
    for file in ["z.txt", "C.txt", ".dot"] {
        std::fs::write(canonical.join(file), "x").unwrap();
    }
    let library = LibraryInput {
        name: "Films".into(),
        kind: LibraryKind::Movies,
        folders: vec![canonical.to_str().unwrap().to_owned()],
    };
    owner.create_library(&library).await.unwrap();

    let found = owner.list_folder(&at(&canonical)).await.unwrap();
    assert_eq!(found.path, canonical.to_str().unwrap());
    assert_eq!(found.parent.as_deref(), canonical.parent().unwrap().to_str());
    assert_eq!(found.sep, std::path::MAIN_SEPARATOR.to_string());
    assert_eq!(found.more, None);
    let entries: Vec<_> = found.entries.iter().map(|e| (e.name.as_str(), e.dir)).collect();
    assert_eq!(entries, [("A-folder", true), ("b-folder", true), ("C.txt", false), ("z.txt", false)]);
    assert_eq!(found.entries[0].path, canonical.join("A-folder").to_str().unwrap());
    assert!(found.places.iter().any(|p| p.name == "Films" && p.path == canonical.to_str().unwrap()));
    let all = owner.list_folder(&ListFolderQuery { hidden: Some(true), ..at(&canonical) }).await.unwrap();
    assert!(all.entries.iter().any(|e| e.name == ".hidden" && e.dir));

    // Everyone else is refused, and so is nobody.
    let adult = server.sign_in("adult").await;
    assert_eq!(code(adult.list_folder(&at(&canonical)).await), "forbidden");
    assert_eq!(code(server.client().list_folder(&at(&canonical)).await), "signed_out");
    let (status, ..) = server.raw("GET", "/api/v2/fs", None, None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let token = server.token("adult").await;
    let (status, ..) = server.raw("GET", "/api/v2/fs", Some(token.expose()), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn without_a_path_there_are_places_to_start_from() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_str().unwrap().to_owned();
    let library = LibraryInput { name: "Shows".into(), kind: LibraryKind::Shows, folders: vec![path.clone()] };
    owner.create_library(&library).await.unwrap();

    for query in [
        ListFolderQuery::default(),
        ListFolderQuery { path: Some(String::new()), discs: None, hidden: None, as_admin: None },
    ] {
        let found = owner.list_folder(&query).await.unwrap();
        assert_eq!(found.path, "");
        assert_eq!(found.parent, None);
        assert!(found.entries.is_empty());
        assert_eq!(found.places[0].name, "Shows");
        assert_eq!(found.places[0].path, path);
    }
}

#[tokio::test]
async fn paths_that_cant_be_looked_into_are_refused_in_words() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("file.txt");
    std::fs::write(&file, "x").unwrap();

    let relative = ListFolderQuery { path: Some("some/where".into()), discs: None, hidden: None, as_admin: None };
    assert_eq!(code(owner.list_folder(&relative).await), "invalid");
    assert_eq!(code(owner.list_folder(&at(&folder.path().join("missing"))).await), "not_found");
    assert_eq!(code(owner.list_folder(&at(&file)).await), "invalid");
    let (status, _, body) =
        server.raw("GET", "/api/v2/fs?path=some/where", Some(owner_token(&server).await.expose()), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(body.contains("whole one"), "{body}");
}

async fn owner_token(server: &Server) -> witty_client_api::Secret {
    server.token("owner").await
}

/// A player reads the server's clock to keep in step with other devices; only someone signed in can.
#[tokio::test]
async fn the_server_tells_its_clock_to_those_signed_in() {
    let server = Server::start().await;
    let before = jiff::Timestamp::now().as_millisecond();
    let time = server.owner().await.get_time().await.unwrap();
    let after = jiff::Timestamp::now().as_millisecond();
    assert!((before..=after).contains(&time.ms), "{before} <= {} <= {after}", time.ms);
    let (status, _, _) = server.raw("GET", "/api/v2/time", None, None).await;
    assert_eq!(status.as_u16(), 401);
}

/// An app that starts with HTTP/2 is answered in it, several requests on one connection.
#[tokio::test]
async fn http2_is_answered_on_one_connection() {
    use http_body_util::{BodyExt, Empty};
    let server = Server::start().await;
    let http = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .http2_only(true)
        .build_http::<Empty<bytes::Bytes>>();
    let uri: http::Uri = format!("http://{}/api/v2/health", server.address).parse().unwrap();
    let asks = (0..8).map(|_| http.get(uri.clone()));
    for answer in futures_util::future::join_all(asks).await {
        let answer = answer.unwrap();
        assert_eq!(answer.version(), http::Version::HTTP_2);
        assert_eq!(answer.status(), 200);
        answer.into_body().collect().await.unwrap();
    }
}

#[tokio::test]
async fn the_server_proves_it_holds_the_key_an_app_pinned() {
    let server = Server::start().await;
    let client = server.client();
    let info = client.get_server().await.unwrap();
    let nonce = "AAECAwQFBgcICQoLDA0ODw==".to_owned();
    let proof = client.prove_identity(&IdentityChallenge { nonce: nonce.clone() }).await.unwrap();
    assert_eq!(proof.server_id, info.id);
    assert_eq!(Some(proof.fingerprint.clone()), info.fingerprint);
    assert!(wms_instance::identity::verify(&proof.public_key, &proof.server_id, &nonce, &proof.signature));
    // Signed for this nonce only, so an old answer can't be played back for a new one.
    assert!(!wms_instance::identity::verify(
        &proof.public_key,
        &proof.server_id,
        "BAECAwQFBgcICQoLDA0ODw==",
        &proof.signature
    ));
    // The same key every time.
    let again = client.prove_identity(&IdentityChallenge { nonce: "BAECAwQFBgcICQoLDA0ODw==".into() }).await.unwrap();
    assert_eq!(again.public_key, proof.public_key);
    // A nonce that isn't base64 of 16 to 64 bytes is refused.
    assert_eq!(
        code(client.prove_identity(&IdentityChallenge { nonce: "not base64 at all!!!!!!".into() }).await),
        "invalid"
    );
    // An address may ask 30 times a minute.
    let mut refused = false;
    for _ in 0..30 {
        if let Err(e) = client.prove_identity(&IdentityChallenge { nonce: nonce.clone() }).await {
            assert_eq!(code::<IdentityProof>(Err(e)), "too_many");
            refused = true;
            break;
        }
    }
    assert!(refused, "the asks past thirty in a minute are refused");
}

/// A folder on another machine can't be chosen from another device: opening it would sign the server in there with
/// its own account, which a stolen session mustn't be able to make it do.
#[tokio::test]
async fn folders_on_another_machine_are_chosen_only_at_the_server() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let away = server.home().with_token(server.token("owner").await);
    let share = r"\\nas\films".to_owned();
    let input = |folders: Vec<String>| LibraryInput { name: "Films".into(), kind: LibraryKind::Movies, folders };

    // Every spelling Windows takes to another machine or a device.
    for path in
        [r"\\nas\films", "//nas/films", r"\\?\UNC\nas\films", r"\\.\pipe\x", r"\??\UNC\nas\films", r" \\nas\films"]
    {
        let refused = away.create_library(&input(vec![path.to_owned()])).await;
        assert_eq!(code(refused), "other_machine", "{path}");
        let query = ListFolderQuery { path: Some(path.to_owned()), ..Default::default() };
        assert_eq!(code(away.list_folder(&query).await), "other_machine", "{path}");
    }
    let body = BackupFolder { folder: share.clone() };
    assert_eq!(code(away.set_backup_folder(&body).await), "confirm_needed", "the password comes first");
    away.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    assert_eq!(code(away.set_backup_folder(&body).await), "other_machine");

    // At the server's own computer it's looked at like any other folder. A device's path asks no other machine.
    let pipe = r"\\.\pipe\nothing-here".to_owned();
    assert_eq!(code(owner.create_library(&input(vec![pipe.clone()])).await), "invalid");
    let looked = code(owner.list_folder(&ListFolderQuery { path: Some(pipe.clone()), ..Default::default() }).await);
    assert_ne!(looked, "other_machine");

    // A folder a library already has stays when it's changed from elsewhere; a new one is refused.
    let folder = tempfile::tempdir().unwrap();
    let here = folder.path().to_str().unwrap().to_owned();
    let made = owner.create_library(&input(vec![here.clone()])).await.unwrap();
    away.update_library(&made.id, &LibraryInput { name: "Renamed".into(), ..input(vec![here.clone()]) }).await.unwrap();
    assert_eq!(code(away.update_library(&made.id, &input(vec![here, share.clone()])).await), "other_machine");

    // An owner who said so in the config file may, from anywhere.
    let open = Server::start_network_paths().await;
    open.owner().await;
    let away = open.home().with_token(open.token("owner").await);
    assert_eq!(code(away.create_library(&input(vec![pipe])).await), "invalid");
}

/// An account's number is never given to another, so nothing kept under it passes to someone new.
#[tokio::test]
async fn account_numbers_are_never_used_again() {
    let server = Server::start().await;
    let owner = server.owner().await;
    let first = add(&owner, "gone", Role::Adult).await;
    owner.delete_account(&first.id).await.unwrap();
    let next = add(&owner, "new", Role::Adult).await;
    assert!(next.id.parse::<i64>().unwrap() > first.id.parse::<i64>().unwrap(), "{} {}", first.id, next.id);
}
