// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Moving the data folder, through the typed client. The move itself, at the next start, has its tests in
//! `wms-instance`; here it is asked for, checked, taken back and cleaned up after.

#![allow(clippy::unwrap_used)]

mod support;

use std::{path::Path, time::Duration};

use support::{IntoSecret, PASSWORD, Server};
use witty_client_api::{Error, types::*};
use wms_config::{DataFrom, Environment};
use wms_instance::{StopReason, datahome::InstallKind, movedata};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

/// A computer made of folders in `root`: the data in `data`, Documents, and the program in `program`.
fn place(root: &Path, from: DataFrom) -> wms_http::DataPlace {
    for folder in ["data", "Documents", "program"] {
        std::fs::create_dir_all(root.join(folder)).unwrap();
    }
    std::fs::write(root.join("data/server.db"), vec![1u8; 5000]).unwrap();
    let text = |name: &str| root.join(name).to_str().unwrap().to_owned();
    let environment = Environment::empty(root.join("program"))
        .with("WITTY_DOCUMENTS_DIR", &text("Documents"))
        .with("WITTY_POINTER_FILE", &text("pointer.toml"));
    wms_http::DataPlace {
        data: root.join("data"),
        from,
        apart: vec![root.join("video")],
        desktop: true,
        install_dir: root.join("program"),
        kind: InstallKind::Archive,
        environment,
        settings_file: root.join("config.toml"),
    }
}

fn custom(path: &Path) -> DataChoice {
    DataChoice { choice: DataPlaceChoice::Custom, path: Some(path.to_str().unwrap().into()) }
}

#[tokio::test]
async fn a_move_is_checked_asked_for_and_taken_back() {
    let root = tempfile::tempdir().unwrap();
    let at = place(root.path(), DataFrom::Default);
    let data = at.data.clone();
    let server = Server::start_built(|app| app.data_place(at)).await;
    let owner = server.owner().await;

    let now = owner.get_data_location().await.unwrap();
    assert!(now.movable && now.ask, "a new server on a desktop asks: {now:?}");
    assert_eq!((now.files, now.bytes), (1, 5000));
    assert_eq!(now.apart.len(), 1);
    let documents = now.options.iter().find(|o| o.choice == DataPlaceChoice::Documents).unwrap();
    assert!(documents.available && !documents.current && documents.free_bytes.is_some());
    assert_eq!(now.options.len(), 2);

    // What a choice would mean, before it's made.
    let to = root.path().join("new");
    let good = owner.check_data_location(&custom(&to)).await.unwrap();
    assert_eq!((good.problem, good.current), (None, false));
    let inside = owner.check_data_location(&custom(&data.join("deeper"))).await.unwrap();
    assert!(inside.problem.unwrap().contains("inside"));
    let relative = DataChoice { choice: DataPlaceChoice::Custom, path: Some("folder".into()) };
    assert!(owner.check_data_location(&relative).await.unwrap().problem.is_some());
    assert_eq!(code(owner.move_data(&relative).await), "folder_refused");
    assert!(movedata::pending(&data).is_none());
    let dropbox = owner.check_data_location(&custom(&root.path().join("Dropbox (Personal)/x"))).await.unwrap();
    assert_eq!(dropbox.synced_by.as_deref(), Some("Dropbox"));

    // Asked for: the server restarts to do it, and while setup asks, the old folder won't be kept.
    let asked = owner.move_data(&custom(&to)).await.unwrap();
    assert!(asked.restarting);
    let restart = tokio::time::timeout(Duration::from_secs(5), server.network.restart_asked()).await.unwrap();
    assert_eq!(restart.0, StopReason::RestartSetting);
    assert_eq!(movedata::pending(&data).unwrap(), movedata::Request { to: to.clone(), keep_old: false });
    assert_eq!(owner.get_data_location().await.unwrap().waiting.as_deref(), to.to_str());

    // Taken back.
    assert!(owner.cancel_data_move().await.unwrap().cancelled);
    assert!(!owner.cancel_data_move().await.unwrap().cancelled);

    // Choosing the folder it's in is only remembered, and setup doesn't ask again.
    let stays = owner.move_data(&custom(&data)).await.unwrap();
    assert!(!stays.restarting);
    let environment =
        Environment::empty("/").with("WITTY_POINTER_FILE", root.path().join("pointer.toml").to_str().unwrap());
    assert_eq!(wms_config::read_pointer(&environment).unwrap().unwrap().data_dir, data);
    assert!(!owner.get_data_location().await.unwrap().ask);
    let progress = owner.get_data_move_progress().await.unwrap();
    assert!(!progress.moving && progress.path.as_deref() == data.to_str());
}

#[tokio::test]
async fn the_kept_copy_is_deleted_by_a_confirmed_administrator() {
    let root = tempfile::tempdir().unwrap();
    let mut at = place(root.path(), DataFrom::Pointer);
    let (old, new) = (at.data.clone(), root.path().join("new"));
    movedata::ask(&old, &movedata::Request { to: new.clone(), keep_old: true }).unwrap();
    assert!(movedata::apply(&old, &movedata::Progress::default(), &|_| Ok(()), &|_| None).moved);
    at.data = new;
    let server = Server::start_built(|app| app.data_place(at)).await;
    let owner = server.owner().await;

    let now = owner.get_data_location().await.unwrap();
    assert!(!now.ask && now.last.unwrap().ok);
    assert_eq!(now.old.as_deref(), old.to_str());
    owner.confirm_me(&Confirmation { password: PASSWORD.into_secret(), code: None }).await.unwrap();
    assert_eq!(owner.delete_old_data().await.unwrap().path, old.to_str().unwrap());
    assert!(!old.exists());
    assert_eq!(code(owner.delete_old_data().await), "conflict");
    assert!(owner.get_data_location().await.unwrap().old.is_none());
}

#[tokio::test]
async fn a_folder_set_where_the_server_starts_stays_there() {
    let root = tempfile::tempdir().unwrap();
    let at = place(root.path(), DataFrom::Flag);
    let server = Server::start_built(|app| app.data_place(at)).await;
    let owner = server.owner().await;
    let now = owner.get_data_location().await.unwrap();
    assert!(!now.movable && now.why.unwrap().contains("--data") && now.options.is_empty());
    assert_eq!(code(owner.move_data(&custom(&root.path().join("new"))).await), "conflict");

    // About says which version this is, to anyone signed in.
    let about = owner.get_about().await.unwrap();
    assert!(about.version.starts_with("0.") && about.modules.is_empty());
    assert_eq!(code(server.client().get_about().await), "signed_out");

    // Only an administrator, and a server that wasn't told where its data is says so.
    let bare = Server::start().await;
    let owner = bare.owner().await;
    assert_eq!(code(owner.get_data_location().await), "unavailable");
    assert_eq!(code(bare.client().get_data_location().await), "signed_out");
}

#[tokio::test]
async fn folders_on_other_machines_are_named_only_at_the_server() {
    let root = tempfile::tempdir().unwrap();
    let at = place(root.path(), DataFrom::Default);
    let server = Server::start_built(|app| app.data_place(at)).await;
    server.owner().await;
    let away = server.home().with_token(server.token("owner").await);
    let share = DataChoice { choice: DataPlaceChoice::Custom, path: Some(r"\\nas\share".into()) };
    assert_eq!(code(away.check_data_location(&share).await), "other_machine");
    assert_eq!(code(away.move_data(&share).await), "other_machine");
    let library = LibraryInput { name: "Films".into(), kind: LibraryKind::Movies, folders: vec!["//nas/films".into()] };
    assert_eq!(code(away.create_library(&library).await), "other_machine");
    let folder = ListFolderQuery { path: Some("//nas/films".into()), ..Default::default() };
    assert_eq!(code(away.list_folder(&folder).await), "other_machine");
    let look = LookFolderQuery { path: "//nas/films".into(), kind: None };
    assert_eq!(code(away.look_folder(&look).await), "other_machine");
    let make = NewFolder { path: "//nas/films".into(), name: "New".into() };
    assert_eq!(code(away.make_folder(&make).await), "other_machine");
}

#[tokio::test]
async fn an_administrator_looks_into_folders_and_makes_them() {
    let root = tempfile::tempdir().unwrap();
    for name in ["1.mp3", "2.mp3", "3.mp3"] {
        std::fs::write(root.path().join(name), "").unwrap();
    }
    let path = root.path().to_str().unwrap().to_owned();
    let server = Server::start().await;
    let owner = server.owner().await;
    let adult =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();

    let look = LookFolderQuery { path: path.clone(), kind: Some("movies".into()) };
    let make = NewFolder { path: path.clone(), name: "New".into() };
    let adult = server.sign_in("adult").await;
    assert_eq!(code(adult.look_folder(&look).await), "forbidden");
    assert_eq!(code(adult.make_folder(&make).await), "forbidden");
    assert_eq!(code(server.client().look_folder(&look).await), "signed_out");
    assert_eq!(code(server.client().make_folder(&make).await), "signed_out");

    let found = owner.look_folder(&look).await.unwrap();
    assert_eq!((found.music, found.videos, found.suggests.as_deref()), (3, 0, Some("music")));
    // Folders are read-only until an administrator says otherwise, and the list says so.
    let asked = ListFolderQuery { path: Some(path.clone()), ..Default::default() };
    assert_eq!(code(owner.make_folder(&make).await), "read_only");
    assert!(!root.path().join("New").exists());
    assert_eq!(owner.list_folder(&asked).await.unwrap().read_only, Some(true));
    let values = [("foldersReadOnly".to_owned(), serde_json::Value::Bool(false))].into_iter().collect();
    owner.change_settings(&SettingsChange { values: Some(values), ..Default::default() }).await.unwrap();
    assert_eq!(owner.list_folder(&asked).await.unwrap().read_only, None);
    let made = owner.make_folder(&make).await.unwrap();
    assert!(Path::new(&made.path).is_dir());
    assert_eq!(code(owner.make_folder(&make).await), "conflict");
    let bad = NewFolder { path: path.clone(), name: "../out".into() };
    assert_eq!(code(owner.make_folder(&bad).await), "invalid");

    let listed = owner.list_folder(&ListFolderQuery { path: Some(path), ..Default::default() }).await.unwrap();
    assert!(listed.entries.iter().all(|e| e.readable && e.modified.is_some()));
    assert_eq!((listed.entries[0].name.as_str(), listed.entries[0].items), ("New", Some(0)));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desktops_folder_window_opens_only_for_someone_at_the_server() {
    use wms_http::Picked;
    let (answer, answers) = std::sync::mpsc::channel::<Picked>();
    let answers = std::sync::Mutex::new(answers);
    let server = Server::start_built(|app| app.folder_picker(move || answers.lock().unwrap().recv().unwrap())).await;
    let owner = server.owner().await;
    let away = server.home().with_token(server.token("owner").await);
    assert_eq!(code(away.pick_folder().await), "no_desktop");
    let adult =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();
    assert_eq!(code(server.sign_in("adult").await.pick_folder().await), "forbidden");

    // One window at a time.
    let (first, second) = tokio::join!(owner.pick_folder(), async {
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let second = code(owner.pick_folder().await);
        answer.send(Picked::Folder("/media/films".into())).unwrap();
        second
    });
    assert_eq!((first.unwrap().path.as_deref(), second.as_str()), (Some("/media/films"), "already_open"));
    answer.send(Picked::Nothing).unwrap();
    assert_eq!(owner.pick_folder().await.unwrap().path, None);
    answer.send(Picked::NoDesktop).unwrap();
    assert_eq!(code(owner.pick_folder().await), "no_desktop");

    let bare = Server::start().await;
    assert_eq!(code(bare.owner().await.pick_folder().await), "no_desktop");
}

/// An administrator's rights are asked for only from the server's own computer. No system is asked for anything here.
#[tokio::test(flavor = "multi_thread")]
async fn administrator_rights_for_folders_are_offered_only_at_the_server() {
    use wms_http::Raising;
    let server = Server::start_built(|app| {
        app.folder_rights(|_| {
            // The prompt, closed without an answer.
            let (shell, flag) = if cfg!(windows) { ("cmd", "/c") } else { ("sh", "-c") };
            Raising::Asked(std::process::Command::new(shell).args([flag, "exit 1"]).spawn().unwrap())
        })
    })
    .await;
    let root = tempfile::tempdir().unwrap();
    let owner = server.owner().await;
    let away = server.home().with_token(server.token("owner").await);
    let adult =
        NewAccount { name: "adult".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();
    let start = ListFolderQuery::default();
    assert_eq!(owner.list_folder(&start).await.unwrap().admin_rights, Some(FolderAdminRights::Offered));
    assert_eq!(away.list_folder(&start).await.unwrap().admin_rights, None);
    assert_eq!(code(away.ask_folder_admin().await), "no_desktop");
    assert_eq!(code(server.sign_in("adult").await.ask_folder_admin().await), "forbidden");
    assert_eq!(code(server.client().ask_folder_admin().await), "signed_out");
    assert_eq!(code(owner.ask_folder_admin().await), "not_given");

    // Without them, nothing is listed as if they were there.
    let raised = ListFolderQuery {
        path: Some(root.path().to_str().unwrap().to_owned()),
        as_admin: Some(true),
        ..Default::default()
    };
    assert_eq!(code(owner.list_folder(&raised).await), "rights_ended");
    owner.end_folder_admin().await.unwrap();

    let bare = Server::start().await;
    let owner = bare.owner().await;
    assert_eq!(owner.list_folder(&start).await.unwrap().admin_rights, None);
    assert_eq!(code(owner.ask_folder_admin().await), "no_desktop");
}

/// The owner's own picture beside the server's name: anyone sees it, only an administrator changes it, and it is
/// cleaned of everything but the picture.
#[tokio::test]
async fn the_servers_own_picture_is_shown_changed_and_taken_away() {
    let png = |side: u32| {
        let mut out = std::io::Cursor::new(Vec::new());
        let picture = image::RgbaImage::from_pixel(side, side, image::Rgba([200, 30, 30, 90]));
        picture.write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    };
    let root = tempfile::tempdir().unwrap();
    let at = place(root.path(), DataFrom::Default);
    let server = Server::start_built(|app| app.data_place(at)).await;
    let owner = server.owner().await;
    let anyone = server.client();
    assert_eq!(anyone.get_server().await.unwrap().mark.picture, None);
    assert_eq!(server.raw("GET", "/api/v2/server/logo", None, None).await.0, 404);

    let mut sent = png(64);
    sent.extend_from_slice(b"where it was made");
    assert!(anyone.upload_server_logo("image/png", sent.clone().into()).await.is_err());
    owner.upload_server_logo("image/png", sent.into()).await.unwrap();
    let first = anyone.get_server().await.unwrap().mark.picture.unwrap();
    let (status, headers, bytes) = server.bytes("GET", &first, None, &[], Vec::new().into()).await;
    assert_eq!(status, 200);
    assert_eq!(headers["content-type"], "image/png");
    assert!(!String::from_utf8_lossy(&bytes).contains("where it was made"));

    // A second one takes its place, under an address of its own.
    owner.upload_server_logo("image/png", png(32).into()).await.unwrap();
    let second = anyone.get_server().await.unwrap().mark.picture.unwrap();
    assert_ne!(first, second);
    assert_eq!(std::fs::read_dir(root.path().join("data/branding")).unwrap().count(), 1);

    // What can't be used changes nothing.
    assert_eq!(code(owner.upload_server_logo("image/png", png(8).into()).await), "invalid");
    assert_eq!(code(owner.upload_server_logo("image/png", b"<svg/>".to_vec().into()).await), "invalid");
    assert_eq!(anyone.get_server().await.unwrap().mark.picture.as_ref(), Some(&second));

    // Another badge hides it, and it is still there on coming back.
    let badge = |kind| SettingsChange { name_mark: Some(NameMark { kind, text: None }), ..Default::default() };
    owner.change_settings(&badge(NameMarkKind::Letter)).await.unwrap();
    assert_eq!(anyone.get_server().await.unwrap().mark.picture, None);
    owner.change_settings(&badge(NameMarkKind::Image)).await.unwrap();
    assert_eq!(anyone.get_server().await.unwrap().mark.picture, Some(second));

    owner.remove_server_logo().await.unwrap();
    assert_eq!(anyone.get_server().await.unwrap().mark.picture, None);
    assert_eq!(std::fs::read_dir(root.path().join("data/branding")).unwrap().count(), 0);
}
