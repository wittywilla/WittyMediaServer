// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Special features added by hand: who may, from where, what is written, what a child sees and what undo does.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

use wms_core::{Core, Viewer};
use wms_db::{Db, rusqlite::params};
use wms_library::{Addition, How, Library, ProgressInput};

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

struct World {
    dir: tempfile::TempDir,
    db: Db,
    library: Library,
    admin: Viewer,
    /// The library's folder, another one outside every library, and the server's data folder.
    media: PathBuf,
    elsewhere: PathBuf,
    data: PathBuf,
    movie: i64,
    show: i64,
    season: i64,
    episode: i64,
}

fn free(_: &Path) -> Option<u64> {
    None
}

fn put(path: &Path) -> PathBuf {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"not really a video").unwrap();
    path.to_owned()
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(dir.path()).unwrap();
    let (media, elsewhere, data) = (base.join("media"), base.join("elsewhere"), base.join("data"));
    let movie_file = put(&media.join("Lantern/Lantern.mkv"));
    let episode_file = put(&media.join("Harbor/Season 1/Harbor S01E01.mkv"));
    std::fs::create_dir_all(&elsewhere).unwrap();
    let db = Db::open(&data).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let admin = core.viewer(&signed.token).await.unwrap().unwrap();
    let library = Library::start(db.clone(), core).await.unwrap();
    library.keep_specials_in(&data);
    let folder = media.to_string_lossy().into_owned();
    let [movie, show, season, episode] = db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Demo', 'movies', 0)", [])?;
            tx.execute("INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [folder])?;
            let add = |parent: Option<i64>, kind: &str, title: &str, number: i64, file: Option<&Path>| {
                tx.execute(
                    "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, added_at, updated_at)
                     VALUES (1, ?1, ?2, ?3, ?3, lower(?3), ?4, 0, 0)",
                    params![parent, kind, title, number],
                )
                .unwrap();
                let id = tx.last_insert_rowid();
                if let Some(file) = file {
                    tx.execute(
                        "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 18, 0)",
                        params![id, file.to_string_lossy()],
                    )
                    .unwrap();
                }
                id
            };
            let movie = add(None, "movie", "Lantern", 0, Some(&movie_file));
            let show = add(None, "show", "Harbor", 0, None);
            let season = add(Some(show), "season", "Season 1", 1, None);
            let episode = add(Some(season), "episode", "Arrival", 1, Some(&episode_file));
            Ok::<_, wms_library::Error>([movie, show, season, episode])
        })
        .await
        .unwrap();
    World { dir, db, library, admin, media, elsewhere, data, movie, show, season, episode }
}

impl World {
    async fn add(&self, on: i64, path: &Path, kind: &str, how: How) -> Result<i64, wms_library::Error> {
        let add = Addition { path: Some(path.to_owned()), kind: kind.into(), how, ..Addition::default() };
        self.library.add_special(&self.admin, on, add, std::slice::from_ref(&self.elsewhere), None, free).await
    }

    async fn path_of(&self, id: i64) -> PathBuf {
        PathBuf::from(self.library.media_files(&self.admin, id).await.unwrap()[0].path.clone())
    }

    async fn listed(&self, viewer: &Viewer, on: i64) -> Vec<(i64, String)> {
        let found = self.library.specials(viewer, &[on]).await.unwrap();
        found.into_iter().map(|s| (s.item.id, s.kind)).collect()
    }
}

#[tokio::test]
async fn only_an_administrator_adds_and_only_from_allowed_folders() {
    let w = world().await;
    let good = put(&w.elsewhere.join("clip.mkv"));
    let mut other = w.admin.clone();
    other.account.role = wms_core::Role::Adult;
    let add = Addition { path: Some(good.clone()), ..Addition::default() };
    let tried = w.library.add_special(&other, w.movie, add, std::slice::from_ref(&w.elsewhere), None, free).await;
    assert!(tried.is_err());
    assert!(w.library.guess_specials(&other, w.movie, std::slice::from_ref(&good), &[]).await.is_err());

    let secret = put(&w.dir.path().join("secret.mkv"));
    let escape = w.elsewhere.join("../secret.mkv");
    assert!(w.add(w.movie, &secret, "trailer", How::Leave).await.is_err(), "outside");
    assert!(w.add(w.movie, &escape, "trailer", How::Leave).await.is_err(), "dot dot");
    #[cfg(unix)]
    {
        let link = w.elsewhere.join("link.mkv");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        assert!(w.add(w.movie, &link, "trailer", How::Leave).await.is_err(), "a link leading out");
        assert!(w.add(w.movie, &link, "trailer", How::Copy).await.is_err(), "nor a copy of it");
    }
    let program = put(&w.elsewhere.join("run.exe"));
    assert!(w.add(w.movie, &program, "other", How::Leave).await.is_err(), "not media");
    let fake = put(&w.elsewhere.join("still.jpg"));
    assert!(w.add(w.movie, &fake, "gallery", How::Leave).await.is_err(), "not really a picture");
    assert!(w.listed(&w.admin, w.movie).await.is_empty());
    assert!(w.add(w.movie, &good, "trailer", How::Leave).await.is_ok());
}

#[tokio::test]
async fn a_read_only_library_is_never_written_into_and_undo_leaves_originals() {
    let w = world().await;
    let file = put(&w.elsewhere.join("Making of.mkv"));
    // Writable: the copy goes beside the title, and undo deletes only the copy.
    let id = w.add(w.movie, &file, "featurette", How::Copy).await.unwrap();
    let copy = w.path_of(id).await;
    assert!(copy.starts_with(w.media.join("Lantern/Featurettes")), "{copy:?}");
    w.library.remove_special(&w.admin, id).await.unwrap();
    assert!(!copy.exists() && file.exists() && w.listed(&w.admin, w.movie).await.is_empty());

    let id = w.add(w.movie, &file, "featurette", How::Move).await.unwrap();
    assert!(!file.exists());
    w.library.remove_special(&w.admin, id).await.unwrap();
    assert!(file.exists(), "a moved file goes back");

    w.library.set_switch(1, "readOnly", true).await.unwrap();
    let id = w.add(w.movie, &file, "featurette", How::Copy).await.unwrap();
    assert!(w.path_of(id).await.starts_with(w.data.join("special-features")));
    let inside = put(&w.media.join("loose.mkv"));
    assert!(w.add(w.movie, &inside, "other", How::Move).await.is_err(), "not moved out of a read-only library");
    let left = w.add(w.movie, &inside, "other", How::Leave).await.unwrap();
    w.library.remove_special(&w.admin, left).await.unwrap();
    assert!(inside.exists());
    let written: Vec<_> = std::fs::read_dir(w.media.join("Lantern"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir() && std::fs::read_dir(e.path()).unwrap().next().is_some())
        .collect();
    assert!(written.is_empty(), "{written:?}");
}

#[tokio::test]
async fn an_episodes_specials_show_on_its_season_and_a_trailer_is_not_the_movie() {
    let w = world().await;
    let talk = put(&w.elsewhere.join("talk.mkv"));
    let teaser = put(&w.elsewhere.join("teaser.mkv"));
    let talk = w.add(w.episode, &talk, "interview", How::Leave).await.unwrap();
    assert_eq!(w.listed(&w.admin, w.episode).await, [(talk, "interview".to_owned())]);
    assert_eq!(w.listed(&w.admin, w.season).await, [(talk, "interview".to_owned())]);
    assert!(w.listed(&w.admin, w.movie).await.is_empty());
    // Corrected: it belongs to the series after all.
    w.library.change_special(&w.admin, talk, w.show, "deleted-scene", "Cut talk").await.unwrap();
    assert!(w.listed(&w.admin, w.season).await.is_empty());
    assert_eq!(w.listed(&w.admin, w.show).await, [(talk, "deleted-scene".to_owned())]);

    let trailer = w.add(w.movie, &teaser, "trailer", How::Leave).await.unwrap();
    let seen = ProgressInput { position_ms: 0, watched: Some(true), made_at: None };
    w.library.save_progress(&w.admin, trailer, seen).await.unwrap();
    assert!(w.library.progress(&w.admin, trailer).await.unwrap().unwrap().watched);
    assert!(w.library.progress(&w.admin, w.movie).await.unwrap().is_none());
}

#[tokio::test]
async fn a_special_is_seen_no_further_than_its_title_and_goes_with_it() {
    let w = world().await;
    let file = put(&w.elsewhere.join("teaser.mkv"));
    let id = w.add(w.movie, &file, "trailer", How::Leave).await.unwrap();
    let mut child = w.admin.clone();
    child.limits =
        wms_core::Limits { ages: Some(wms_core::AgeLimit { age: 12, unrated: false }), ..Default::default() };
    assert_eq!(w.listed(&child, w.movie).await.len(), 1);
    let movie = w.movie;
    w.db.write(move |tx| Ok::<_, wms_library::Error>(tx.execute("UPDATE items SET min_age = 16 WHERE id = ?1", [movie])?))
        .await
        .unwrap();
    assert!(w.listed(&child, w.movie).await.is_empty());
    assert!(w.library.item(&child, id).await.is_err(), "not even by its own number");

    w.db.write(move |tx| Ok::<_, wms_library::Error>(tx.execute("DELETE FROM items WHERE id = ?1", [movie])?))
        .await
        .unwrap();
    assert!(w.library.item(&w.admin, id).await.is_err(), "it never becomes a title of its own");
    assert!(file.exists());
}
