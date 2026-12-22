// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The administrator's metadata editor, through the typed client, over a real database and real folders. The metadata
//! services answer from fixtures with invented titles; nothing leaves the test, and nothing is played.

#![allow(clippy::unwrap_used, missing_docs)]

mod support;

use std::time::Duration;

use support::{IntoSecret, PASSWORD, Server, Wire};
use witty_client_api::{Client, Error, types::*};

fn code<T: std::fmt::Debug>(result: Result<T, Error>) -> String {
    match result {
        Err(Error::Problem(problem)) => problem.code,
        other => panic!("expected a problem, not {other:?}"),
    }
}

fn services() -> wms_metadata::FixtureFetch {
    let search = serde_json::json!({"results": [
        {"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01", "vote_average": 7.5, "overview": "A lamp.", "poster_path": "/p.jpg"}
    ]});
    let film = serde_json::json!({"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01",
        "overview": "A lamp that was lit.", "tagline": "Lit.", "vote_average": 7.25, "runtime": 98,
        "genres": [{"name": "Drama"}], "production_companies": [{"name": "Small Pictures"}]});
    wms_metadata::FixtureFetch::new()
        .json("/search/movie", search)
        .json("/search/tv", serde_json::json!({"results": []}))
        .json("/movie/11", film)
}

fn png() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(6, 9, image::Rgba([20, 120, 200, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

/// A library of two films in a folder of the test's own, scanned, and the ids of the films.
async fn films(server: &Server, owner: &Client<Wire>, root: &std::path::Path, name: &str) -> (String, String, String) {
    let folder = root.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    for file in ["Paper Lantern (2011).mkv", "Kite Flyers (2014).mkv"] {
        std::fs::File::create(folder.join(file)).unwrap().set_len(6 * 1024 * 1024).unwrap();
    }
    let input = LibraryInput {
        name: name.into(),
        kind: LibraryKind::Movies,
        folders: vec![folder.to_string_lossy().into_owned()],
    };
    let library = owner.create_library(&input).await.unwrap().id;
    let _ = server;
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    for _ in 0..200 {
        let status = owner.get_scan(&library).await.unwrap();
        if !status.scanning && status.result.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let page =
        owner.list_items(&ListItemsQuery { library: Some(library.clone()), ..Default::default() }).await.unwrap();
    let titles: Vec<_> = page.items.iter().map(|i| (i.title.clone(), i.year, i.id.clone())).collect();
    let lantern = page.items.iter().find(|i| i.year == Some(2011)).unwrap_or_else(|| panic!("{titles:?}")).id.clone();
    let kite = page.items.iter().find(|i| i.id != lantern).unwrap_or_else(|| panic!("{titles:?}")).id.clone();
    (library, lantern, kite)
}

/// A server whose metadata services answer from fixtures, with an administrator signed in.
async fn started() -> (Server, Client<Wire>) {
    let server = Server::start_describing(services()).await;
    let owner = server.sign_in("owner").await;
    (server, owner)
}

/// From now on the services are asked: titles scanned before this are not matched.
async fn keyed(owner: &Client<Wire>) {
    let set = SettingsChange { tmdb_key: Some("a-test-key".into_secret()), ..Default::default() };
    owner.change_settings(&set).await.unwrap();
}

fn field<'a>(editor: &'a TitleEditor, name: &str) -> &'a TitleField {
    editor.fields.iter().find(|f| f.name == name).unwrap_or_else(|| panic!("no field {name}"))
}

fn set(name: &str, value: &str) -> TitleEdit {
    TitleEdit { fields: Some(vec![FieldValue { name: name.into(), value: value.into() }]), ..Default::default() }
}

#[tokio::test]
async fn a_match_is_chosen_undone_and_taken_away() {
    let (server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (_, lantern, _) = films(&server, &owner, root.path(), "Films").await;
    keyed(&owner).await;
    // Only an administrator, and only the right kind of target.
    let kid = {
        let made = owner
            .create_account(&NewAccount {
                name: "Little".into(),
                password: Some(PASSWORD.into_secret()),
                role: Role::Kids,
                picture: None,
            })
            .await
            .unwrap();
        let _ = made;
        server.sign_in("Little").await
    };
    assert_eq!(code(kid.get_title_editor("item", &lantern).await), "forbidden");
    assert_eq!(code(owner.get_title_editor("show", &lantern).await), "not_found");
    assert_eq!(code(owner.get_title_editor("nothing", &lantern).await), "not_found");
    let editor = owner.get_title_editor("item", &lantern).await.unwrap();
    assert_eq!((editor.kind, editor.target.as_str()), (TitleKind::Movie, "item"));
    assert_eq!(field(&editor, "title").value, "Paper Lantern");
    assert!(editor.matching.source.is_none());

    // Choosing an entry fills the fields from it and says where they came from.
    let choice = MatchChoice { source: "tmdb".into(), id: "11".into(), fields: None };
    let done = owner.match_title("item", &lantern, &choice).await.unwrap();
    assert!(!done.batch.is_empty());
    let (matched, told) = (&done.editor.matching, field(&done.editor, "overview"));
    assert_eq!((matched.source.as_deref(), matched.id.as_deref()), (Some("tmdb"), Some("11")));
    assert_eq!((told.value.as_str(), told.source.as_deref()), ("A lamp that was lit.", Some("tmdb")));
    assert!(matched.can_undo);

    // The group is in the history, and undoing it puts everything back, once.
    let history = owner.list_meta_history(&ListMetaHistoryQuery::default()).await.unwrap().history;
    let entry = history.iter().find(|h| h.batch == done.batch).unwrap();
    assert_eq!(
        (entry.action.as_str(), entry.user.as_deref(), entry.count, entry.undone),
        ("match", Some("owner"), 1, false)
    );
    let undo = UndoInput { batch: done.batch.clone() };
    assert_eq!(owner.undo_meta_batch(&undo).await.unwrap().undone, 1);
    assert_eq!(code(owner.undo_meta_batch(&undo).await), "already_undone");
    assert_eq!(code(owner.undo_meta_batch(&UndoInput { batch: "nope".into() }).await), "nothing_to_undo");
    let after = owner.get_title_editor("item", &lantern).await.unwrap();
    assert!(after.matching.source.is_none());
    assert_eq!(field(&after, "overview").value, "");

    // Only the fields asked for are filled.
    let some = MatchChoice { source: "tmdb".into(), id: "11".into(), fields: Some(vec!["tagline".into()]) };
    let partly = owner.match_title("item", &lantern, &some).await.unwrap().editor;
    assert_eq!(field(&partly, "tagline").value, "Lit.");
    assert_eq!(field(&partly, "overview").value, "");

    // Wrong film: the match goes, what was typed stays.
    owner.edit_title("item", &lantern, &set("overview", "Typed by a person.")).await.unwrap();
    let gone = owner.unmatch_title("item", &lantern).await.unwrap();
    assert_eq!(gone.editor.matching.mode, MatchMode::None);
    assert!(gone.editor.matching.source.is_none());
    assert_eq!(field(&gone.editor, "overview").value, "Typed by a person.");
    assert_eq!(field(&gone.editor, "tagline").value, "");
}

#[tokio::test]
async fn fields_are_edited_locked_reverted_and_left_alone() {
    let (server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (_, lantern, kite) = films(&server, &owner, root.path(), "Films").await;
    keyed(&owner).await;
    owner
        .match_title("item", &lantern, &MatchChoice { source: "tmdb".into(), id: "11".into(), fields: None })
        .await
        .unwrap();

    // A typed field is the administrator's and locked; Revert puts back what the service said.
    let typed = owner.edit_title("item", &lantern, &set("tagline", "Typed.")).await.unwrap().editor;
    let tagline = field(&typed, "tagline");
    assert_eq!((tagline.value.as_str(), tagline.locked, tagline.source.as_deref()), ("Typed.", true, Some("you")));
    assert!(tagline.can_revert);
    assert_eq!(tagline.revert_to.as_deref(), Some("Lit."));
    let back = owner.revert_title_field("item", &lantern, &FieldRevert { field: "tagline".into() }).await.unwrap();
    let tagline = field(&back.editor, "tagline");
    assert_eq!((tagline.value.as_str(), tagline.locked), ("Lit.", false));

    // A change that doesn't lock, and locks said on their own.
    let loose = TitleEdit { keep_unlocked: Some(true), ..set("tagline", "Loose.") };
    assert!(!field(&owner.edit_title("item", &lantern, &loose).await.unwrap().editor, "tagline").locked);
    let lock = TitleEdit { lock: Some(vec!["overview".into(), "year".into()]), ..Default::default() };
    let locked = owner.edit_title("item", &lantern, &lock).await.unwrap().editor;
    assert!(field(&locked, "overview").locked && field(&locked, "year").locked);
    let all = TitleEdit { unlock_all: Some(true), ..Default::default() };
    let open = owner.edit_title("item", &lantern, &all).await.unwrap().editor;
    assert!(open.fields.iter().all(|f| !f.locked));
    let all = TitleEdit { lock_all: Some(true), ..Default::default() };
    assert!(owner.edit_title("item", &lantern, &all).await.unwrap().editor.fields.iter().all(|f| f.locked));

    // What isn't a field, and a picture that isn't one of ours, are refused.
    assert_eq!(code(owner.edit_title("item", &lantern, &set("nonsense", "x")).await), "invalid");
    assert_eq!(code(owner.edit_title("item", &lantern, &set("poster", "/etc/passwd")).await), "invalid");
    assert_eq!(
        code(owner.revert_title_field("item", &lantern, &FieldRevert { field: "nonsense".into() }).await),
        "invalid"
    );

    // Leaving a title alone: keep what it has, or say it has no match.
    let kept = owner.leave_title("item", &kite, &LeaveInput { keep: true }).await.unwrap();
    assert_eq!(owner.get_title_editor("item", &kite).await.unwrap().matching.mode, MatchMode::Manual);
    owner.leave_title("item", &kite, &LeaveInput { keep: false }).await.unwrap();
    assert_eq!(owner.get_title_editor("item", &kite).await.unwrap().matching.mode, MatchMode::None);
    assert_eq!(owner.undo_meta_batch(&UndoInput { batch: kept.batch }).await.unwrap().undone, 1);
}

#[tokio::test]
async fn many_titles_change_together_and_come_back_together() {
    let (server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (_, lantern, kite) = films(&server, &owner, root.path(), "Films").await;
    keyed(&owner).await;
    let titles = vec![
        BulkTitle { target: "item".into(), id: lantern.clone() },
        BulkTitle { target: "item".into(), id: kite.clone() },
        BulkTitle { target: "item".into(), id: "999999".into() },
    ];
    let input = BulkEditInput {
        titles,
        set: Some(vec![FieldValue { name: "edition".into(), value: "Restored".into() }]),
        add_genres: Some(vec!["Drama".into(), "Quiet".into()]),
        remove_genres: None,
        add_tags: Some(vec!["night".into()]),
        remove_tags: None,
        lock: Some(vec!["tags".into()]),
        unlock: None,
    };
    let done = owner.bulk_edit_titles(&input).await.unwrap();
    assert_eq!((done.done, done.failed.len()), (2, 0));
    for id in [&lantern, &kite] {
        let editor = owner.get_title_editor("item", id).await.unwrap();
        assert_eq!(field(&editor, "edition").value, "Restored");
        assert_eq!(field(&editor, "genres").value, "Drama|Quiet");
        assert!(field(&editor, "tags").locked);
    }
    // A second change takes a genre away, case aside.
    let drop = BulkEditInput {
        titles: vec![BulkTitle { target: "item".into(), id: lantern.clone() }],
        set: None,
        add_genres: None,
        remove_genres: Some(vec!["quiet".into()]),
        add_tags: None,
        remove_tags: None,
        lock: None,
        unlock: None,
    };
    owner.bulk_edit_titles(&drop).await.unwrap();
    assert_eq!(field(&owner.get_title_editor("item", &lantern).await.unwrap(), "genres").value, "Drama");
    // One undo takes the first group back from both.
    assert_eq!(owner.undo_meta_batch(&UndoInput { batch: done.batch }).await.unwrap().undone, 2);
    assert_eq!(field(&owner.get_title_editor("item", &kite).await.unwrap(), "edition").value, "");
    // A picture that isn't a web address, a cached picture or a library file is refused before anything changes.
    let bad = BulkEditInput {
        titles: vec![BulkTitle { target: "item".into(), id: kite.clone() }],
        set: Some(vec![FieldValue { name: "poster".into(), value: "/etc/passwd".into() }]),
        ..drop.clone()
    };
    assert_eq!(code(owner.bulk_edit_titles(&bad).await), "invalid");
    // Between 1 and 500 titles.
    let none = BulkEditInput { titles: vec![], ..drop };
    assert_eq!(code(owner.bulk_edit_titles(&none).await), "invalid");
}

#[tokio::test]
async fn a_removed_title_is_hidden_until_it_is_restored() {
    let (server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (library, lantern, _) = films(&server, &owner, root.path(), "Films").await;
    keyed(&owner).await;
    let gone = owner.remove_title("item", &lantern).await.unwrap();
    assert_eq!(gone.library_id, library);
    assert!(gone.path.ends_with("Paper Lantern (2011).mkv"));
    let list = || ListItemsQuery { library: Some(library.clone()), ..Default::default() };
    assert_eq!(owner.list_items(&list()).await.unwrap().total, 1);
    // Its file changes, and a scan still leaves it out.
    let file = root.path().join("Films").join("Paper Lantern (2011).mkv");
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(7 * 1024 * 1024).unwrap();
    owner.start_scan(&library, &ScanRequest { mode: Some(ScanMode::Full) }).await.unwrap();
    for _ in 0..200 {
        let status = owner.get_scan(&library).await.unwrap();
        if !status.scanning {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(owner.list_items(&list()).await.unwrap().total, 1);
    let removed = owner.list_removed_titles(&ListRemovedTitlesQuery { library: Some(library.clone()) }).await.unwrap();
    assert_eq!((removed.removed.len(), removed.removed[0].title.as_str()), (1, "Paper Lantern"));
    assert!(
        owner
            .list_removed_titles(&ListRemovedTitlesQuery { library: Some("424242".into()) })
            .await
            .unwrap()
            .removed
            .is_empty()
    );
    owner.restore_removed_title(&RestoreInput { path: gone.path.clone() }).await.unwrap();
    assert_eq!(owner.list_items(&list()).await.unwrap().total, 2);
    assert_eq!(code(owner.restore_removed_title(&RestoreInput { path: gone.path }).await), "not_found");
}

#[tokio::test]
async fn a_title_moves_to_another_library_of_its_kind() {
    let (server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (first, lantern, _) = films(&server, &owner, root.path(), "Films").await;
    keyed(&owner).await;
    let editor = owner.get_title_editor("item", &lantern).await.unwrap();
    assert!(!editor.move_info.can && editor.move_info.why.is_some(), "nowhere to go yet");
    assert_eq!(code(owner.move_title("item", &lantern, &MoveInput { library: first.clone() }).await), "invalid");
    let (second, _, _) = films(&server, &owner, root.path(), "More films").await;
    let editor = owner.get_title_editor("item", &lantern).await.unwrap();
    assert!(editor.move_info.can);
    assert_eq!(editor.move_info.options.iter().map(|o| o.id.clone()).collect::<Vec<_>>(), vec![second.clone()]);
    let moved = owner.move_title("item", &lantern, &MoveInput { library: second.clone() }).await.unwrap();
    assert_eq!(moved.library_id, second);
    assert_eq!(moved.move_info.moved_from_id.as_deref(), Some(first.as_str()));
    // Its file changes after the move: the library it left must not make a second title of it.
    let file = root.path().join("Films").join("Paper Lantern (2011).mkv");
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(7 * 1024 * 1024).unwrap();
    // The first library's scan doesn't mark it missing, and the second's leaves it alone though its file is elsewhere.
    for library in [&first, &second] {
        owner.start_scan(library, &ScanRequest { mode: Some(ScanMode::Full) }).await.unwrap();
        for _ in 0..200 {
            if !owner.get_scan(library).await.unwrap().scanning {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
    assert_eq!(owner.get_item(&lantern).await.unwrap().library_id, second);
    let count = |library: &str| ListItemsQuery { library: Some(library.to_owned()), ..Default::default() };
    assert_eq!(owner.list_items(&count(&first)).await.unwrap().total, 1);
    assert_eq!(owner.list_items(&count(&second)).await.unwrap().total, 3);
    // Back where it came from, and the note is gone.
    let back = owner.move_title("item", &lantern, &MoveInput { library: first.clone() }).await.unwrap();
    assert_eq!((back.library_id, back.move_info.moved_from_id), (first, None));
}

#[tokio::test]
async fn pictures_are_uploaded_staged_chosen_and_made() {
    let (server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (_, lantern, _) = films(&server, &owner, root.path(), "Films").await;
    keyed(&owner).await;
    // Uploading keeps the picture, written again, as the title's own.
    let bytes = bytes::Bytes::from(png());
    let up = owner.upload_title_art("item", &lantern, "banner", "image/png", bytes.clone()).await.unwrap();
    let banner = field(&up.editor, "banner");
    assert!(banner.value.starts_with("cache:"), "{banner:?}");
    assert!(banner.locked);
    let token = server.token("owner").await;
    let path = format!("/api/v2/meta/item/{lantern}/art/banner");
    let (status, headers, body) = server.fetch_bytes("GET", &path, token.expose()).await;
    assert_eq!(status, 200);
    assert!(headers["content-type"].to_str().unwrap().starts_with("image/"));
    assert!(!body.is_empty());
    // A kind with no picture, and a kind that isn't served here.
    let (status, _, _) =
        server.fetch_bytes("GET", &format!("/api/v2/meta/item/{lantern}/art/logo"), token.expose()).await;
    assert_eq!(status, 404);
    let (status, _, _) =
        server.fetch_bytes("GET", &format!("/api/v2/meta/item/{lantern}/art/poster"), token.expose()).await;
    assert_eq!(status, 404);
    // Not a picture, and not a kind of picture.
    let junk = bytes::Bytes::from_static(b"this is not a picture at all");
    assert_eq!(code(owner.upload_title_art("item", &lantern, "poster", "image/png", junk).await), "invalid");
    assert_eq!(
        code(owner.upload_title_art("item", &lantern, "wallpaper", "image/png", bytes.clone()).await),
        "invalid"
    );
    // Staging changes nothing; the address is then chosen like any picture.
    let staged = owner.stage_title_art("item", &lantern, "poster", "image/png", bytes).await.unwrap();
    let before = owner.get_title_editor("item", &lantern).await.unwrap();
    assert_eq!(field(&before, "poster").value, "");
    let chosen = owner.edit_title("item", &lantern, &set("poster", &staged.url)).await.unwrap().editor;
    assert_eq!(field(&chosen, "poster").value, staged.url);
    let choices =
        owner.list_title_artwork("item", &lantern, &ListTitleArtworkQuery { kind: ArtKind::Poster }).await.unwrap();
    assert!(choices.candidates.iter().any(|c| c.url == staged.url && c.selected), "{choices:?}");
    // A poster made from words, then chosen. Over a frame needs FFmpeg, which isn't here.
    let made = owner
        .make_title_poster(
            "item",
            &lantern,
            &TitlePosterInput { title: "Paper Lantern".into(), line: Some("2011".into()), hue: Some(200), frame: None },
        )
        .await
        .unwrap();
    assert!(made.url.starts_with("cache:made-"), "{made:?}");
    owner.edit_title("item", &lantern, &set("poster", &made.url)).await.unwrap();
    let framed = TitlePosterInput { title: "Paper Lantern".into(), line: None, hue: None, frame: Some(true) };
    assert_eq!(code(owner.make_title_poster("item", &lantern, &framed).await), "no_frame");
    assert_eq!(code(owner.grab_title_frame("item", &lantern).await), "no_frame");
    assert_eq!(
        code(
            owner
                .make_title_poster(
                    "item",
                    &lantern,
                    &TitlePosterInput { title: "".into(), line: None, hue: None, frame: None }
                )
                .await
        ),
        "invalid"
    );
}

#[tokio::test]
async fn the_sources_are_searched_previewed_and_suggested() {
    let (server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (_, lantern, _) = films(&server, &owner, root.path(), "Films").await;
    keyed(&owner).await;
    let found = owner
        .search_title_matches("item", &lantern, &MatchSearch { query: "lantern".into(), year: None })
        .await
        .unwrap();
    assert!(found.results.iter().any(|c| c.source == "tmdb" && c.id == "11"), "{found:?}");
    // Nothing is changed by looking.
    let shown = owner
        .preview_title_match(
            "item",
            &lantern,
            &MatchPreviewInput { source: Some("tmdb".into()), id: Some("11".into()) },
        )
        .await
        .unwrap();
    assert!(shown.changes.iter().any(|c| c.field == "overview" && c.incoming == "A lamp that was lit." && c.change));
    assert_eq!(field(&owner.get_title_editor("item", &lantern).await.unwrap(), "overview").value, "");
    let tips = owner.suggest_title_matches("item", &lantern).await.unwrap();
    assert!(!tips.suggestions.is_empty());
    let kept = owner.get_title_editor("item", &lantern).await.unwrap().matching.suggestions;
    assert_eq!(kept.len(), tips.suggestions.len());
    // Matched, a refresh fills what the match says, and only the fields asked for when some are.
    owner
        .match_title(
            "item",
            &lantern,
            &MatchChoice { source: "tmdb".into(), id: "11".into(), fields: Some(vec!["title".into()]) },
        )
        .await
        .unwrap();
    let only = RefreshInput { fields: Some(vec!["tagline".into()]) };
    let refreshed = owner.refresh_title("item", &lantern, &only).await.unwrap().editor;
    assert_eq!(field(&refreshed, "tagline").value, "Lit.");
    assert_eq!(field(&refreshed, "overview").value, "");
    assert!(owner.preview_title_match("item", &lantern, &MatchPreviewInput { source: None, id: None }).await.is_ok());
    // Where it is listed: nothing, as listings are off, and the credit that has to be shown.
    let listed = owner.get_title_listings("item", &lantern).await.unwrap();
    assert!(!listed.enabled && listed.platforms.is_empty() && !listed.attribution.is_empty());
}

#[tokio::test]
async fn a_shows_episodes_are_listed_and_renumbered() {
    let (_server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let show_dir = root.path().join("shows").join("Moon Garden");
    std::fs::create_dir_all(show_dir.join("Season 1")).unwrap();
    for n in ["S01E01", "S01E02"] {
        std::fs::File::create(show_dir.join("Season 1").join(format!("Moon Garden {n}.mkv")))
            .unwrap()
            .set_len(6 * 1024 * 1024)
            .unwrap();
    }
    let input = LibraryInput {
        name: "Shows".into(),
        kind: LibraryKind::Shows,
        folders: vec![root.path().join("shows").to_string_lossy().into_owned()],
    };
    let library = owner.create_library(&input).await.unwrap().id;
    owner.start_scan(&library, &ScanRequest { mode: None }).await.unwrap();
    for _ in 0..200 {
        let status = owner.get_scan(&library).await.unwrap();
        if !status.scanning && status.result.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let shows = owner
        .list_items(&ListItemsQuery {
            library: Some(library.clone()),
            kind: Some(ItemKind::Show),
            ..Default::default()
        })
        .await
        .unwrap();
    let show = shows.items[0].id.clone();
    let editor = owner.get_title_editor("show", &show).await.unwrap();
    assert_eq!((editor.kind, editor.target.as_str()), (TitleKind::Show, "show"));
    assert_eq!(code(owner.get_title_editor("item", &show).await), "not_found");
    assert_eq!(code(owner.get_episode_map("item", &show).await), "not_found");
    let map = owner.get_episode_map("show", &show).await.unwrap();
    assert_eq!(map.rows.len(), 2);
    assert!(map.note.is_some(), "a show with no match has no names to compare with");
    let second = map.rows.iter().find(|r| r.episode == Some(2)).unwrap();
    // Renumber the second file; the number is locked so a scan keeps it.
    let remap = EpisodeRemap {
        episodes: vec![EpisodeNumber { id: second.id.clone(), season: Some(1), episode: Some(5), episode_end: None }],
    };
    assert_eq!(owner.remap_episodes("show", &show, &remap).await.unwrap().changed, 1);
    let after = owner.get_episode_map("show", &show).await.unwrap();
    let moved = after.rows.iter().find(|r| r.id == second.id).unwrap();
    assert_eq!((moved.episode, moved.locked), (Some(5), true));
    // A file of another show isn't this show's to renumber.
    let stranger = EpisodeRemap {
        episodes: vec![EpisodeNumber { id: show.clone(), season: Some(1), episode: Some(1), episode_end: None }],
    };
    assert_eq!(code(owner.remap_episodes("show", &show, &stranger).await), "invalid");
}

/// A show library with one show of two episodes, scanned, and the show's id.
async fn show_library(owner: &Client<Wire>, root: &std::path::Path) -> (String, String) {
    let show_dir = root.join("shows").join("Moon Garden");
    std::fs::create_dir_all(show_dir.join("Season 1")).unwrap();
    add_episode(&show_dir, 1);
    add_episode(&show_dir, 2);
    let input = LibraryInput {
        name: "Shows".into(),
        kind: LibraryKind::Shows,
        folders: vec![root.join("shows").to_string_lossy().into_owned()],
    };
    let library = owner.create_library(&input).await.unwrap().id;
    scan(owner, &library).await;
    let shows = owner
        .list_items(&ListItemsQuery {
            library: Some(library.clone()),
            kind: Some(ItemKind::Show),
            ..Default::default()
        })
        .await
        .unwrap();
    let show = shows.items[0].id.clone();
    (library, show)
}

fn add_episode(show_dir: &std::path::Path, n: u32) {
    std::fs::File::create(show_dir.join("Season 1").join(format!("Moon Garden S01E{n:02}.mkv")))
        .unwrap()
        .set_len(6 * 1024 * 1024)
        .unwrap();
}

async fn scan(owner: &Client<Wire>, library: &str) {
    owner.start_scan(library, &ScanRequest { mode: Some(ScanMode::Full) }).await.unwrap();
    for _ in 0..200 {
        let status = owner.get_scan(library).await.unwrap();
        if !status.scanning && status.result.is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the scan did not end");
}

#[tokio::test]
async fn what_is_new_inside_a_removed_show_stays_hidden_until_it_is_restored() {
    let (_server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (library, show) = show_library(&owner, root.path()).await;
    let seasons = owner.list_items(&ListItemsQuery { parent: Some(show.clone()), ..Default::default() }).await.unwrap();
    let season = seasons.items[0].id.clone();
    let episodes = || ListItemsQuery { parent: Some(season.clone()), ..Default::default() };
    assert_eq!(owner.list_items(&episodes()).await.unwrap().total, 2);
    let gone = owner.remove_title("show", &show).await.unwrap();
    assert_eq!(owner.list_items(&episodes()).await.unwrap().total, 0);
    // A third episode turns up, and a scan finds it.
    add_episode(&root.path().join("shows").join("Moon Garden"), 3);
    scan(&owner, &library).await;
    assert_eq!(owner.list_items(&episodes()).await.unwrap().total, 0);
    owner.restore_removed_title(&RestoreInput { path: gone.path }).await.unwrap();
    assert_eq!(owner.list_items(&episodes()).await.unwrap().total, 3);
}

/// An archive that stores its members as they are, which is all a test needs.
fn archive(members: &[(&str, &[u8])]) -> Vec<u8> {
    let (mut out, mut directory) = (Vec::new(), Vec::new());
    for (name, bytes) in members {
        let at = out.len() as u32;
        let (n, size) = (name.len() as u16, bytes.len() as u32);
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&n.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(bytes);
        directory.extend_from_slice(b"PK\x01\x02");
        directory.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        directory.extend_from_slice(&size.to_le_bytes());
        directory.extend_from_slice(&size.to_le_bytes());
        directory.extend_from_slice(&n.to_le_bytes());
        directory.extend_from_slice(&[0; 12]);
        directory.extend_from_slice(&at.to_le_bytes());
        directory.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    out.extend_from_slice(&directory);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(members.len() as u16).to_le_bytes());
    out.extend_from_slice(&(members.len() as u16).to_le_bytes());
    out.extend_from_slice(&(directory.len() as u32).to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn coloured(rgb: [u8; 3]) -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(6, 9, image::Rgba([rgb[0], rgb[1], rgb[2], 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

#[tokio::test]
async fn the_artwork_choices_hold_what_the_wittyinfo_file_has() {
    let (server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (_, lantern, _) = films(&server, &owner, root.path(), "Films").await;
    keyed(&owner).await;
    let manifest =
        br#"{"format":"wittyinfo","version":1,"scope":"item","artwork":{"poster":["images/a.png","images/b.png"]}}"#;
    let (a, b) = (coloured([200, 10, 10]), coloured([10, 10, 200]));
    let file = archive(&[("manifest.json", manifest), ("images/a.png", &a), ("images/b.png", &b)]);
    std::fs::write(root.path().join("Films").join("Paper Lantern (2011).wittyinfo"), file).unwrap();
    owner
        .match_title(
            "item",
            &lantern,
            &MatchChoice { source: "tmdb".into(), id: "11".into(), fields: Some(vec!["title".into()]) },
        )
        .await
        .unwrap();
    let choices =
        owner.list_title_artwork("item", &lantern, &ListTitleArtworkQuery { kind: ArtKind::Poster }).await.unwrap();
    let held: Vec<_> = choices.candidates.iter().filter(|c| c.source == "wittyinfo").collect();
    assert_eq!(held.len(), 2, "{choices:?}");
    assert!(held.iter().all(|c| c.url.starts_with("cache:")));
    // Each is chosen like any picture.
    let chosen = owner.edit_title("item", &lantern, &set("poster", &held[1].url)).await.unwrap().editor;
    assert_eq!(field(&chosen, "poster").value, held[1].url);
    // A kind it holds none of lists none.
    let none =
        owner.list_title_artwork("item", &lantern, &ListTitleArtworkQuery { kind: ArtKind::Banner }).await.unwrap();
    assert!(none.candidates.iter().all(|c| c.source != "wittyinfo"));
}

#[tokio::test]
async fn a_picture_is_taken_from_a_real_video() {
    let Ok(tools) = wms_media::Tools::locate(wms_media::Locate::from_env()).await else {
        eprintln!("skipped: no ffmpeg on this machine");
        return;
    };
    let root = tempfile::tempdir().unwrap();
    let folder = root.path().join("Films");
    std::fs::create_dir_all(&folder).unwrap();
    let video = folder.join("Paper Lantern (2011).mp4");
    let made = std::process::Command::new(&tools.ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i", "testsrc=duration=3:size=64x48:rate=5", "-y"])
        .arg(&video)
        .status()
        .unwrap();
    assert!(made.success());
    // Big enough that a scan does not take it for a sample.
    let size = std::fs::metadata(&video).unwrap().len();
    std::fs::OpenOptions::new().write(true).open(&video).unwrap().set_len(size.max(6 * 1024 * 1024)).unwrap();
    let server = Server::start_describing_with(services(), Some(tools)).await;
    let owner = server.sign_in("owner").await;
    let input = LibraryInput {
        name: "Films".into(),
        kind: LibraryKind::Movies,
        folders: vec![folder.to_string_lossy().into_owned()],
    };
    let library = owner.create_library(&input).await.unwrap().id;
    scan(&owner, &library).await;
    let page = owner.list_items(&ListItemsQuery { library: Some(library), ..Default::default() }).await.unwrap();
    let film = page.items[0].id.clone();
    let grabbed = owner.grab_title_frame("item", &film).await.unwrap();
    assert!(grabbed.url.starts_with("cache:"), "{grabbed:?}");
    let chosen = owner.edit_title("item", &film, &set("poster", &grabbed.url)).await.unwrap().editor;
    assert_eq!(field(&chosen, "poster").value, grabbed.url);
    let poster = TitlePosterInput { title: "Paper Lantern".into(), line: None, hue: None, frame: Some(true) };
    assert!(owner.make_title_poster("item", &film, &poster).await.unwrap().url.starts_with("cache:"));
}

#[tokio::test]
async fn a_new_episode_of_a_moved_show_goes_with_the_show() {
    let (_server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (first, show) = show_library(&owner, root.path()).await;
    std::fs::create_dir_all(root.path().join("more shows")).unwrap();
    let input = LibraryInput {
        name: "More shows".into(),
        kind: LibraryKind::Shows,
        folders: vec![root.path().join("more shows").to_string_lossy().into_owned()],
    };
    let second = owner.create_library(&input).await.unwrap().id;
    owner.move_title("show", &show, &MoveInput { library: second.clone() }).await.unwrap();
    add_episode(&root.path().join("shows").join("Moon Garden"), 3);
    scan(&owner, &first).await;
    scan(&owner, &second).await;
    let seasons = owner.list_items(&ListItemsQuery { parent: Some(show.clone()), ..Default::default() }).await.unwrap();
    assert_eq!(seasons.items.len(), 1);
    let episodes = owner
        .list_items(&ListItemsQuery { parent: Some(seasons.items[0].id.clone()), ..Default::default() })
        .await
        .unwrap();
    assert_eq!(episodes.total, 3);
    for library in [&first, &second] {
        let shows = owner
            .list_items(&ListItemsQuery {
                library: Some(library.clone()),
                kind: Some(ItemKind::Show),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(shows.total, i64::from(library == &second), "{library}");
    }
}

#[tokio::test]
async fn the_artwork_choices_ask_every_source_that_has_the_title() {
    let search = serde_json::json!({"results": [
        {"id": 21, "name": "Moon Garden", "first_air_date": "2019-01-01", "vote_average": 7.0, "overview": "", "poster_path": "/m.jpg"}
    ]});
    let show = serde_json::json!({"id": 21, "name": "Moon Garden", "first_air_date": "2019-01-01", "poster_path": "/m.jpg",
        "images": {"posters": [{"file_path": "/m1.jpg"}, {"file_path": "/m2.jpg"}]}});
    let maze_search =
        serde_json::json!([{"score": 1.0, "show": {"id": 5, "name": "Moon Garden", "premiered": "2019-02-02"}}]);
    let maze_show = serde_json::json!({"id": 5, "name": "Moon Garden", "premiered": "2019-02-02",
        "image": {"original": "https://images.invalid/maze-poster.jpg"}});
    let fetch = wms_metadata::FixtureFetch::new()
        .json("/search/tv", search)
        .json("/search/movie", serde_json::json!({"results": []}))
        .json("/tv/21", show)
        .json("/search/shows", maze_search)
        .json("/shows/5", maze_show)
        .bytes("/m2.jpg", png());
    let server = Server::start_describing_with_maze(fetch).await;
    let owner = server.sign_in("owner").await;
    let root = tempfile::tempdir().unwrap();
    let (library, show) = show_library(&owner, root.path()).await;
    keyed(&owner).await;
    owner
        .match_title(
            "show",
            &show,
            &MatchChoice { source: "tmdb-tv".into(), id: "21".into(), fields: Some(vec!["title".into()]) },
        )
        .await
        .unwrap();
    let choices =
        owner.list_title_artwork("show", &show, &ListTitleArtworkQuery { kind: ArtKind::Poster }).await.unwrap();
    let from = |source: &str| choices.candidates.iter().filter(|c| c.source == source).count();
    assert!(from("tmdb-tv") >= 2, "{choices:?}");
    assert_eq!(from("tvmaze"), 1, "{choices:?}");
    assert!(choices.candidates.iter().any(|c| c.url == "https://images.invalid/maze-poster.jpg"));

    // The one that is chosen is kept here, and neither a refresh nor a full scan puts another in its place.
    let offered = choices.candidates.iter().find(|c| c.url.ends_with("/m2.jpg")).unwrap().url.clone();
    let chosen = owner.edit_title("show", &show, &set("poster", &offered)).await.unwrap().editor;
    let poster = field(&chosen, "poster").value.clone();
    assert!(poster.starts_with("cache:") && field(&chosen, "poster").locked, "{poster}");
    let refreshed = owner.refresh_title("show", &show, &RefreshInput { fields: None }).await.unwrap().editor;
    assert_eq!(field(&refreshed, "poster").value, poster);
    scan(&owner, &library).await;
    let after = owner.get_title_editor("show", &show).await.unwrap();
    assert_eq!(field(&after, "poster").value, poster);
    let choices =
        owner.list_title_artwork("show", &show, &ListTitleArtworkQuery { kind: ArtKind::Poster }).await.unwrap();
    assert!(choices.candidates.iter().any(|c| c.url == poster && c.selected), "{choices:?}");
}

fn count(queue: &MatchQueue, state: &str) -> i32 {
    queue.counts.iter().find(|c| c.state == state).map_or(-1, |c| c.count)
}

#[tokio::test]
async fn the_match_queue_lists_what_needs_a_look_and_a_search_fills_in_suggestions() {
    let (server, owner) = started().await;
    let root = tempfile::tempdir().unwrap();
    let (library, lantern, _) = films(&server, &owner, root.path(), "Films").await;
    keyed(&owner).await;
    let ask = |search: Option<&str>, state: Option<&str>| GetMatchQueueQuery {
        library: Some(library.clone()),
        search: search.map(Into::into),
        state: state.map(Into::into),
        ..Default::default()
    };
    // Nothing is matched, so both films need a look, the least sure first, and the tabs say how many.
    let queue = owner.get_match_queue(&ask(None, None)).await.unwrap();
    assert_eq!((queue.total, queue.rows.len()), (2, 2));
    assert!(queue.rows.iter().all(|r| r.state == "unmatched" && r.confidence == 0 && r.suggestions.is_empty()));
    assert_eq!(
        (count(&queue, "review"), count(&queue, "unmatched"), count(&queue, "all"), count(&queue, "ok")),
        (2, 2, 2, 0)
    );
    assert_eq!(queue.rows[0].target, "item");
    // The text is looked for in the name and the file's name; the tabs are counted before it.
    let found = owner.get_match_queue(&ask(Some("KITE"), None)).await.unwrap();
    assert_eq!((found.total, count(&found, "all")), (1, 2));
    assert_eq!(owner.get_match_queue(&ask(None, Some("manual"))).await.unwrap().total, 0);
    let paged = GetMatchQueueQuery { limit: Some(1), offset: Some(1), ..ask(None, Some("all")) };
    let page = owner.get_match_queue(&paged).await.unwrap();
    assert_eq!((page.rows.len(), page.total), (1, 2));
    // Only a library that exists, and nobody else may ask.
    let nobody = GetMatchQueueQuery { library: Some("424242".into()), ..Default::default() };
    assert_eq!(owner.get_match_queue(&nobody).await.unwrap().total, 0);
    assert_eq!(code(server.client().get_match_queue(&ask(None, None)).await), "signed_out");

    // Nothing runs until it is asked; then every title with no suggestion gets some, and nothing is chosen.
    assert!(!owner.get_suggesting().await.unwrap().running);
    assert!(owner.start_suggesting(&SuggestRequest { library: None }).await.unwrap().running);
    let mut filled = None;
    for _ in 0..200 {
        let queue = owner.get_match_queue(&ask(None, None)).await.unwrap();
        if queue.rows.iter().all(|r| !r.suggestions.is_empty()) && !owner.get_suggesting().await.unwrap().running {
            filled = Some(queue);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let filled = filled.expect("the suggestions did not arrive");
    assert!(filled.rows.iter().all(|r| r.state == "unmatched" && r.source.is_none()));
    assert!(filled.rows[0].suggestions.iter().any(|c| c.source == "tmdb" && c.id == "11"));
    let progress = owner.get_suggesting().await.unwrap();
    assert_eq!((progress.running, progress.done, progress.total), (false, 2, 2));
    // Chosen, a title leaves the queue; the suggestions are no longer needed.
    owner
        .match_title("item", &lantern, &MatchChoice { source: "tmdb".into(), id: "11".into(), fields: None })
        .await
        .unwrap();
    let after = owner.get_match_queue(&ask(None, Some("all"))).await.unwrap();
    assert_eq!(count(&after, "manual"), 1);
    // Asking again looks at nothing new, and a run can be stopped.
    assert!(owner.start_suggesting(&SuggestRequest { library: Some(library.clone()) }).await.unwrap().running);
    owner.stop_suggesting().await.unwrap();
    for _ in 0..200 {
        if !owner.get_suggesting().await.unwrap().running {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!owner.get_suggesting().await.unwrap().running);
}

fn metadata(change: MetadataSettingsChange) -> SettingsChange {
    SettingsChange { metadata: Some(change), ..Default::default() }
}

fn agent(id: &str, kinds: &[AgentKind]) -> MetadataAgentInput {
    MetadataAgentInput {
        id: id.into(),
        name: format!("The {id}"),
        url: format!("http://{id}.invalid/find?t={{title}}&y={{year}}&k={{type}}"),
        header: None,
        kinds: kinds.to_vec(),
        enabled: true,
    }
}

/// LIB-032, LIB-033, LIB-034, SET-125, SET-126, SET-129: a source that is switched off isn't asked, not by a scan and
/// not by a search, and is asked again once it is on.
#[tokio::test]
async fn a_source_that_is_switched_off_is_not_asked() {
    let star = serde_json::json!({"id": 5, "title": {"romaji": "Tsuki no Niwa", "english": "Moon Garden", "native": "\u{6708}"},
        "startDate": {"year": 2020}});
    let fetch = std::sync::Arc::new(
        wms_metadata::FixtureFetch::new()
            .json("graphql", serde_json::json!({"data": {"Media": star, "Page": {"media": [star]}}})),
    );
    let server = Server::start_asking(fetch.clone()).await;
    let owner = server.sign_in("owner").await;
    let first = owner.get_settings().await.unwrap().metadata;
    assert!(first.tvmaze && first.wikidata && first.agents.is_empty(), "both are on until someone turns them off");
    assert_eq!(first.anime_titles, AnimeTitles::English);

    let off = MetadataSettingsChange { tvmaze: Some(false), wikidata: Some(false), ..Default::default() };
    let now = owner.change_settings(&metadata(off)).await.unwrap().metadata;
    assert!(!now.tvmaze && !now.wikidata);
    let root = tempfile::tempdir().unwrap();
    let (library, lantern, _) = films(&server, &owner, root.path(), "Films").await;
    let (shows, show) = show_library(&owner, root.path()).await;
    let query = MatchSearch { query: "lantern".into(), year: None };
    let asked = |part: &str| fetch.count(part);
    let _ = owner.search_title_matches("item", &lantern, &query).await;
    let _ = owner.search_title_matches("show", &show, &query).await;
    assert_eq!((asked("wikidata.org"), asked("tvmaze.com")), (0, 0), "{:?}", fetch.requests());

    // One at a time: the other stays as it is.
    let on = MetadataSettingsChange { wikidata: Some(true), ..Default::default() };
    assert!(!owner.change_settings(&metadata(on)).await.unwrap().metadata.tvmaze);
    scan(&owner, &library).await;
    scan(&owner, &shows).await;
    assert!(asked("wikidata.org") > 0);
    assert_eq!(asked("tvmaze.com"), 0);
    let on = MetadataSettingsChange { tvmaze: Some(true), ..Default::default() };
    assert!(owner.change_settings(&metadata(on)).await.unwrap().metadata.wikidata);
    scan(&owner, &shows).await;
    assert!(asked("tvmaze.com") > 0);

    // An anime is named as the owner chose.
    let folder = root.path().join("anime");
    std::fs::create_dir_all(folder.join("Moon Garden")).unwrap();
    add_file(&folder.join("Moon Garden").join("Moon Garden S01E01.mkv"));
    let input = LibraryInput {
        name: "Anime".into(),
        kind: LibraryKind::Anime,
        folders: vec![folder.to_string_lossy().into_owned()],
    };
    let anime = owner.create_library(&input).await.unwrap().id;
    scan(&owner, &anime).await;
    let shows = ListItemsQuery { library: Some(anime), kind: Some(ItemKind::Show), ..Default::default() };
    let id = owner.list_items(&shows).await.unwrap().items[0].id.clone();
    for (titles, name) in [
        (AnimeTitles::Romaji, "Tsuki no Niwa"),
        (AnimeTitles::Native, "\u{6708}"),
        (AnimeTitles::English, "Moon Garden"),
    ] {
        let choose = MetadataSettingsChange { anime_titles: Some(titles), ..Default::default() };
        assert_eq!(owner.change_settings(&metadata(choose)).await.unwrap().metadata.anime_titles, titles);
        let query = MatchSearch { query: "Moon Garden".into(), year: None };
        let found = owner.search_title_matches("show", &id, &query).await.unwrap().results;
        assert!(found.iter().any(|c| c.source == "anilist" && c.title == name), "{name}: {found:?}");
    }
}

fn add_file(path: &std::path::Path) {
    std::fs::File::create(path).unwrap().set_len(6 * 1024 * 1024).unwrap();
}

/// LIB-032, SET-186: the owner's own agents are asked before the built-in sources, in order, for the kinds of library
/// they are set for, and only fill what is missing.
#[tokio::test]
async fn custom_agents_are_asked_first_and_fill_only_what_is_missing() {
    let club = serde_json::json!([{"id": "c7", "title": "Paper Lantern", "year": 2011, "overview": "From the club.",
        "runtimeMinutes": 93, "poster": "http://club.invalid/p.png"}]);
    let second = serde_json::json!({"results": [{"id": "s1", "title": "Paper Lantern", "overview": "From the second.",
        "genres": ["Drama"], "studio": "Lantern Works"}]});
    let fetch = std::sync::Arc::new(
        wms_metadata::FixtureFetch::new()
            .json("club.invalid/find?t=Paper", club)
            .bytes("club.invalid/p.png", png())
            .json("second.invalid/find?t=Paper", second)
            .json("clips.invalid/find", serde_json::json!({"title": "Beach", "overview": "A day out."})),
    );
    let server = Server::start_asking(fetch.clone()).await;
    let owner = server.sign_in("owner").await;
    let off = MetadataAgentInput { enabled: false, ..agent("asleep", &[AgentKind::Movies]) };
    let key = Some("X-Key: abc".into_secret());
    let list = vec![
        MetadataAgentInput { header: key, ..agent("club", &[AgentKind::Movies, AgentKind::Discs]) },
        off,
        agent("second", &[AgentKind::Movies]),
        agent("clips", &[AgentKind::Videos]),
    ];
    let agents = MetadataSettingsChange { agents: Some(list), ..Default::default() };
    owner.change_settings(&metadata(agents)).await.unwrap();

    let root = tempfile::tempdir().unwrap();
    let (library, lantern, kite) = films(&server, &owner, root.path(), "Films").await;
    let editor = owner.get_title_editor("item", &lantern).await.unwrap();
    let said =
        |name: &str| (field(&editor, name).value.clone(), field(&editor, name).source.clone().unwrap_or_default());
    assert_eq!(said("overview"), ("From the club.".into(), "agent:club".into()), "the first one's words stand");
    assert_eq!(said("genres").0, "Drama", "the next one fills what is left");
    assert_eq!(said("studios"), ("Lantern Works".into(), "agent:second".into()));
    assert!(said("poster").0.starts_with("cache:"), "{:?}", said("poster"));

    let asked: Vec<_> = fetch.requests().into_iter().filter(|r| r.url.contains("Paper+Lantern")).collect();
    let addresses: Vec<_> = asked.iter().map(|r| r.url.as_str()).collect();
    assert_eq!(
        addresses,
        [
            "http://club.invalid/find?t=Paper+Lantern&y=2011&k=movie",
            "http://second.invalid/find?t=Paper+Lantern&y=2011&k=movie"
        ],
        "nobody else is asked about a title that has its plot and poster"
    );
    let keyed = |part: &str| {
        let all = fetch.requests();
        let one = all.iter().find(|r| r.url.contains(part)).unwrap();
        (one.trusted_host, one.headers.iter().any(|(k, v)| k == "X-Key" && v == "abc"))
    };
    assert_eq!((keyed("club.invalid/find"), keyed("club.invalid/p.png")), ((true, true), (true, true)));
    assert_eq!(keyed("second.invalid/find"), (true, false));
    assert_eq!((fetch.count("asleep.invalid"), fetch.count("clips.invalid")), (0, 0));
    // What the agents don't know is asked of the built-in source.
    let page = owner.get_title_editor("item", &kite).await.unwrap();
    assert_eq!(field(&page, "overview").value, "");
    assert!(fetch.count("wikidata.org") > 0);

    // A full scan finds nothing missing, and changes nothing.
    let before = fetch.requests().iter().filter(|r| r.url.contains("Paper")).count();
    scan(&owner, &library).await;
    assert_eq!(fetch.requests().iter().filter(|r| r.url.contains("Paper")).count(), before);
    assert_eq!(field(&owner.get_title_editor("item", &lantern).await.unwrap(), "overview").value, "From the club.");

    // A search shows what an agent found, and it can be chosen in the next request.
    let query = MatchSearch { query: "Paper Lantern".into(), year: None };
    let found = owner.search_title_matches("item", &kite, &query).await.unwrap().results;
    let hit = found.iter().find(|c| c.source == "agent:second").unwrap_or_else(|| panic!("{found:?}"));
    let choice = MatchChoice { source: hit.source.clone(), id: hit.id.clone(), fields: None };
    let done = owner.match_title("item", &kite, &choice).await.unwrap().editor;
    assert_eq!(field(&done, "overview").value, "From the second.");

    // Home videos have only the agents.
    let folder = root.path().join("clips");
    std::fs::create_dir_all(&folder).unwrap();
    add_file(&folder.join("Beach.mkv"));
    let input = LibraryInput {
        name: "Clips".into(),
        kind: LibraryKind::Videos,
        folders: vec![folder.to_string_lossy().into_owned()],
    };
    let clips = owner.create_library(&input).await.unwrap().id;
    scan(&owner, &clips).await;
    let list = ListItemsQuery { library: Some(clips), ..Default::default() };
    let beach = owner.list_items(&list).await.unwrap().items[0].id.clone();
    let page = owner.get_title_editor("item", &beach).await.unwrap();
    assert_eq!(field(&page, "overview").value, "A day out.");
    assert!(fetch.requests().iter().any(|r| r.url.contains("clips.invalid") && r.url.ends_with("&k=video")));
}

/// SET-186: agents are checked before they are kept, their keys are never shown, and one can be tried first.
#[tokio::test]
async fn custom_agents_are_checked_kept_and_tried() {
    let answer =
        serde_json::json!({"id": "x1", "title": "Paper Lantern", "year": 2011, "genres": ["Drama"], "rating": 7.4});
    let fetch =
        std::sync::Arc::new(wms_metadata::FixtureFetch::new().json("club.invalid/find?t=Paper", answer).status(
            "club.invalid/find?t=Broken",
            500,
            "no",
        ));
    let server = Server::start_asking(fetch.clone()).await;
    let owner = server.sign_in("owner").await;
    let club = agent("club", &[AgentKind::Movies]);
    let keep = async |list: Vec<MetadataAgentInput>| {
        owner.change_settings(&metadata(MetadataSettingsChange { agents: Some(list), ..Default::default() })).await
    };

    // Trying one keeps nothing.
    let secret = || Some("X-Key: abc".into_secret());
    let with_key = MetadataAgentInput { header: secret(), ..club.clone() };
    let attempt = |agent: &MetadataAgentInput, title: &str| MetadataAgentTry {
        agent: agent.clone(),
        title: title.into(),
        year: Some(2011),
    };
    let told = owner.try_metadata_agent(&attempt(&with_key, "Paper Lantern")).await.unwrap();
    assert_eq!((told.title.as_str(), told.year, told.rating), ("Paper Lantern", Some(2011), Some(7.4)));
    assert_eq!((told.genres, told.poster.as_str(), told.runtime_minutes), (vec!["Drama".to_owned()], "", None));
    assert_eq!(code(owner.try_metadata_agent(&attempt(&with_key, "Nobody")).await), "source");
    assert_eq!(code(owner.try_metadata_agent(&attempt(&with_key, "Broken")).await), "source");
    assert_eq!(code(owner.try_metadata_agent(&attempt(&with_key, "  ")).await), "invalid");
    assert!(owner.get_settings().await.unwrap().metadata.agents.is_empty());

    // The key is kept and never shown, and stays when a change leaves it out.
    let kept = keep(vec![with_key]).await.unwrap().metadata.agents;
    assert_eq!((kept[0].id.as_str(), kept[0].header_name.as_deref()), ("club", Some("X-Key")));
    let token = server.token("owner").await;
    let (_, _, text) = server.raw("GET", "/api/v2/settings", Some(token.expose()), None).await;
    assert!(text.contains("club.invalid") && !text.contains("abc"), "{text}");
    let renamed = MetadataAgentInput { name: "Film club".into(), enabled: false, ..club.clone() };
    let kept = keep(vec![renamed]).await.unwrap().metadata.agents;
    assert_eq!((kept[0].name.as_str(), kept[0].enabled), ("Film club", false));
    assert_eq!(kept[0].header_name.as_deref(), Some("X-Key"));
    // An agent that is off can be tried, with the key that is kept.
    owner.try_metadata_agent(&attempt(&club, "Paper Lantern")).await.unwrap();
    assert!(fetch.requests().last().unwrap().headers.iter().any(|(k, v)| k == "X-Key" && v == "abc"));

    // What can't be used is refused, and nothing of it is kept.
    let with = |change: &dyn Fn(&mut MetadataAgentInput)| {
        let mut one = club.clone();
        change(&mut one);
        vec![one]
    };
    for (what, list) in [
        ("a bad id", with(&|a| a.id = "Film Club".into())),
        ("no title in the address", with(&|a| a.url = "http://club.invalid/find".into())),
        ("not a web address", with(&|a| a.url = "ftp://club.invalid/{title}".into())),
        ("not a header", with(&|a| a.header = Some("abc".into_secret()))),
        ("no kind", with(&|a| a.kinds.clear())),
        ("the kept key on another server", with(&|a| a.url = "http://other.invalid/{title}".into())),
        ("one id twice", vec![club.clone(), club.clone()]),
        ("too many", (0..21).map(|n| agent(&format!("a{n}"), &[AgentKind::Movies])).collect()),
    ] {
        assert_eq!(code(keep(list).await), "invalid", "{what}");
    }
    assert_eq!(owner.get_settings().await.unwrap().metadata.agents, kept);
    // No key any more, and then no agents.
    let bare = MetadataAgentInput { header: Some("".into_secret()), ..club.clone() };
    assert_eq!(keep(vec![bare]).await.unwrap().metadata.agents[0].header_name, None);
    assert!(keep(Vec::new()).await.unwrap().metadata.agents.is_empty());

    // Only an administrator.
    let adult =
        NewAccount { name: "Grown".into(), password: Some(PASSWORD.into_secret()), role: Role::Adult, picture: None };
    owner.create_account(&adult).await.unwrap();
    let other = server.sign_in("Grown").await;
    assert_eq!(code(other.try_metadata_agent(&attempt(&club, "Paper Lantern")).await), "forbidden");
    let off = metadata(MetadataSettingsChange { tvmaze: Some(false), ..Default::default() });
    assert_eq!(code(other.change_settings(&off).await), "forbidden");
}
