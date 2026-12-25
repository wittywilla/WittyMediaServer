// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A cast edited by hand: it outlives every refresh, can be undone and given back, and only an administrator may touch
//! it. And what a viewer said of titles. Invented titles; no network.

#![allow(clippy::unwrap_used, missing_docs)]

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

use serde_json::json;
use wms_core::{AgeLimit, Core, Limits, Role, Viewer};
use wms_db::Db;
use wms_library::{CastLine, CastRole, DescribeSettings, Error, ForgetWhat, Library, Sources, TitleEdit};
use wms_metadata::FixtureFetch;
use wms_metadata::config::{Config, Pacing, Secret};
use wms_pictures::ImageCache;

const PASSWORD: &str = "a long password here";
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
    core: Core,
    library: Library,
    owner: Viewer,
    /// A film the service knows, and one for adults.
    film: i64,
    grown: i64,
}

async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let made = core.create_first_account("Owner", PASSWORD.into(), "test".into(), None, HERE).await.unwrap();
    let owner = core.viewer(&made.token).await.unwrap().unwrap();
    core.finish_first_run("0.10.0").await.unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    let ids = db
        .write(move |tx| {
            tx.execute("INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)", [])?;
            tx.execute(
                "INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)",
                [media.to_string_lossy()],
            )?;
            let mut ids = Vec::new();
            for (title, age) in [("The Paper Lantern", None), ("Grown Lantern", Some(18))] {
                let path = media.join(format!("{title} (2011).mkv"));
                std::fs::write(&path, b"x").unwrap();
                let path = path.to_string_lossy().into_owned();
                tx.execute(
                    "INSERT INTO items (library_id, kind, key, title, sort_title, year, min_age, added_at, updated_at)
                     VALUES (1, 'movie', ?1, ?2, lower(?2), 2011, ?3, 0, 0)",
                    wms_db::rusqlite::params![path, title, age],
                )?;
                let id = tx.last_insert_rowid();
                tx.execute(
                    "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
                    wms_db::rusqlite::params![id, path],
                )?;
                ids.push(id);
            }
            Ok::<_, Error>(ids)
        })
        .await
        .unwrap();
    World { dir, db, core, library, owner, film: ids[0], grown: ids[1] }
}

impl World {
    fn sources(&self) -> Sources {
        let film = json!({"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01", "overview": "A lamp.",
            "vote_average": 7.25, "runtime": 98, "genres": [],
            "credits": {"cast": [{"id": 5, "name": "Ada Example", "character": "Mara", "order": 0},
                                 {"id": 7, "name": "Cy Instance", "character": "Tom", "order": 1}],
                        "crew": [{"id": 6, "name": "Ben Sample", "job": "Director", "department": "Directing"}]}});
        let found = json!({"results": [{"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01"}]});
        let fetch = Arc::new(
            FixtureFetch::new()
                .json("/search/movie", found)
                .json("/search/tv", json!({"results": []}))
                .json("/movie/11", film),
        );
        let config = Config {
            tmdb_key: Some(Secret::new("tmdbsecretkey")),
            tvmaze_on: false,
            wikidata_on: false,
            pacing: Pacing::off(),
            ..Default::default()
        };
        let meta = Arc::new(wms_metadata::Sources::new(config, fetch.clone()));
        Sources::new(meta, fetch, ImageCache::new(self.dir.path().join("images"))).with_settings(DescribeSettings {
            save_metadata: false,
            save_wittyinfo: false,
            ..DescribeSettings::default()
        })
    }

    async fn describe(&self, full: bool) {
        self.library.describe_items(1, &[self.film], full, &self.sources()).await.unwrap();
    }

    /// The credits in order, as "name/what".
    async fn cast(&self) -> Vec<String> {
        let credits = self.library.credits(&self.owner, self.film).await.unwrap();
        credits.into_iter().map(|c| format!("{}/{}{}", c.name, c.character, c.job)).collect()
    }

    async fn edited(&self) -> bool {
        self.library.cast_edited(&self.owner, self.film).await.unwrap()
    }

    async fn account(&self, name: &str, role: Role, limits: Limits) -> Viewer {
        let made = self.core.create_account(&self.owner, name, role, Some(PASSWORD.into()), None).await.unwrap();
        self.core.set_limits(&self.owner, made.id, limits).await.unwrap();
        let signed = self.core.sign_in(name, Some(PASSWORD.into()), None, "test".into(), HERE).await.unwrap();
        self.core.viewer(&signed.token).await.unwrap().unwrap()
    }
}

fn young() -> Limits {
    Limits { ages: Some(AgeLimit { age: 7, unrated: true }), ..Limits::default() }
}

fn line(name: &str, role: CastRole, what: &str) -> CastLine {
    let crew = role == CastRole::Crew;
    CastLine {
        person: None,
        name: name.into(),
        role,
        department: String::new(),
        job: if crew { what.into() } else { String::new() },
        character: if crew { String::new() } else { what.into() },
    }
}

const FROM_SERVICE: [&str; 3] = ["Ada Example/Mara", "Cy Instance/Tom", "Ben Sample/Director"];

#[tokio::test]
async fn a_cast_edited_by_hand_outlives_every_refresh_and_can_be_given_back() {
    let w = world().await;
    w.describe(false).await;
    assert_eq!(w.cast().await, FROM_SERVICE);
    assert!(!w.edited().await);

    // Moved, renamed, added and taken away in one go.
    let known = w.library.credits(&w.owner, w.film).await.unwrap();
    let ada = known.iter().find(|c| c.name == "Ada Example").unwrap().person;
    let lines = vec![
        line("Dee Specimen", CastRole::Guest, "A stranger"),
        CastLine { person: Some(ada), ..line("Ada Example", CastRole::Cast, "Mara the Elder") },
        line("Eve Pattern", CastRole::Crew, "Screenplay"),
    ];
    w.library.edit_cast(&w.owner, w.film, lines).await.unwrap();
    let mine = ["Dee Specimen/A stranger", "Ada Example/Mara the Elder", "Eve Pattern/Screenplay"];
    assert_eq!(w.cast().await, mine);
    assert!(w.edited().await);
    let now = w.library.credits(&w.owner, w.film).await.unwrap();
    assert_eq!(now[1].person, ada, "the same person");
    assert_eq!(now[2].department, "Writing", "from the job");

    // A look at the services, a full one, and forgetting what was looked up all leave it.
    w.describe(false).await;
    w.describe(true).await;
    assert_eq!(w.cast().await, mine);
    let what = ForgetWhat { files: false, details: true };
    w.library.forget(Some(1), what, &w.sources()).await.unwrap();
    assert_eq!(w.cast().await, mine);
    assert!(w.edited().await);
}

#[tokio::test]
async fn giving_a_cast_back_and_undoing_both_ways() {
    let w = world().await;
    w.describe(false).await;
    // Nothing to give back yet.
    assert!(matches!(w.library.reset_cast(&w.owner, w.film).await, Err(Error::Conflict(_))));

    // A cast of nobody is an answer too, and isn't filled again.
    let batch = w.library.edit_cast(&w.owner, w.film, vec![]).await.unwrap();
    w.describe(true).await;
    assert!(w.cast().await.is_empty());
    assert!(w.edited().await);
    w.library.undo_batch(&batch).await.unwrap();
    assert_eq!(w.cast().await, FROM_SERVICE);
    assert!(!w.edited().await);

    // Given back, then that undone.
    w.library.edit_cast(&w.owner, w.film, vec![line("Dee Specimen", CastRole::Cast, "Her")]).await.unwrap();
    let batch = w.library.reset_cast(&w.owner, w.film).await.unwrap();
    assert_eq!(w.cast().await, FROM_SERVICE);
    assert!(!w.edited().await);
    w.library.undo_batch(&batch).await.unwrap();
    assert_eq!(w.cast().await, ["Dee Specimen/Her"]);
    assert!(w.edited().await);

    // Unlocking everything in the editor lets the next refresh have it.
    let unlock = TitleEdit { unlock_all: true, ..TitleEdit::default() };
    w.library.edit_title(w.film, unlock, None, &w.sources()).await.unwrap();
    assert_eq!(w.cast().await, ["Dee Specimen/Her"]);
    w.describe(true).await;
    assert_eq!(w.cast().await, FROM_SERVICE);
}

#[tokio::test]
async fn people_go_with_their_last_credit_and_a_wrong_list_changes_nothing() {
    let w = world().await;
    w.describe(false).await;
    let people = || async {
        w.db.read(|c| {
            let mut q = c.prepare("SELECT name FROM people ORDER BY name")?;
            Ok::<_, Error>(q.query_map([], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?)
        })
        .await
        .unwrap()
    };
    let bad = |result: Result<String, Error>| match result {
        Err(Error::Invalid { field, .. }) => field,
        other => panic!("expected a wrong field, not {other:?}"),
    };
    let twice = vec![line("Dee Specimen", CastRole::Cast, "Her"), line("dee specimen", CastRole::Cast, "Her")];
    assert_eq!(bad(w.library.edit_cast(&w.owner, w.film, twice).await), "credits/1");
    let nameless = vec![line(" . ", CastRole::Cast, "")];
    assert_eq!(bad(w.library.edit_cast(&w.owner, w.film, nameless).await), "credits/0/name");
    let gone = vec![CastLine { person: Some(999_999), ..line("Dee Specimen", CastRole::Cast, "") }];
    assert_eq!(bad(w.library.edit_cast(&w.owner, w.film, gone).await), "credits/0/personId");
    let many = vec![line("Dee Specimen", CastRole::Cast, ""); 1001];
    assert_eq!(bad(w.library.edit_cast(&w.owner, w.film, many).await), "credits");
    assert_eq!(w.cast().await, FROM_SERVICE);
    assert_eq!(people().await, ["Ada Example", "Ben Sample", "Cy Instance"]);
    assert!(!w.edited().await);

    w.library.edit_cast(&w.owner, w.film, vec![line("Ada Example", CastRole::Cast, "Mara")]).await.unwrap();
    assert_eq!(people().await, ["Ada Example"]);
}

#[tokio::test]
async fn only_an_administrator_edits_and_limits_hide_the_rest() {
    let w = world().await;
    w.describe(false).await;
    let adult = w.account("Ada", Role::Adult, Limits::default()).await;
    let kid = w.account("Kit", Role::Kids, young()).await;
    for viewer in [&adult, &kid] {
        let refused = w.library.edit_cast(viewer, w.film, vec![]).await;
        assert!(matches!(refused, Err(Error::Core(wms_core::Error::NotAllowed(_)))), "{refused:?}");
        let refused = w.library.reset_cast(viewer, w.film).await;
        assert!(matches!(refused, Err(Error::Core(wms_core::Error::NotAllowed(_)))), "{refused:?}");
    }
    assert_eq!(w.cast().await, FROM_SERVICE);
    assert!(matches!(w.library.edit_cast(&w.owner, 999_999, vec![]).await, Err(Error::NotFound)));

    assert!(matches!(w.library.credits(&kid, w.grown).await, Err(Error::NotFound)));
    assert!(matches!(w.library.cast_edited(&kid, w.grown).await, Err(Error::NotFound)));
    assert_eq!(w.library.credits(&adult, w.film).await.unwrap().len(), 3);
}

#[tokio::test]
async fn reactions_are_the_viewers_own_and_only_of_what_they_may_see() {
    let w = world().await;
    let kid = w.account("Kit", Role::Kids, Limits::default()).await;
    w.library.set_reaction(&w.owner, w.film, -1).await.unwrap();
    w.library.set_reaction(&kid, w.film, 1).await.unwrap();
    w.library.set_reaction(&kid, w.grown, 1).await.unwrap();
    let all = vec![w.grown, w.film, 999_999, w.film];
    assert_eq!(w.library.reactions(&w.owner, all.clone()).await.unwrap(), [(w.film, -1)]);
    assert_eq!(w.library.reactions(&kid, all.clone()).await.unwrap(), [(w.grown, 1), (w.film, 1)]);

    // A limit set later hides what was liked before it.
    w.core.set_limits(&w.owner, kid.account.id, young()).await.unwrap();
    let signed = w.core.sign_in("Kit", Some(PASSWORD.into()), None, "test".into(), HERE).await.unwrap();
    let kid = w.core.viewer(&signed.token).await.unwrap().unwrap();
    assert_eq!(w.library.reactions(&kid, all).await.unwrap(), [(w.film, 1)]);
    assert!(matches!(w.library.reactions(&kid, vec![1; 1001]).await, Err(Error::Invalid { .. })));
}
