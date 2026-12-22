// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Repair's checks of the library, over a real database and real files.

#![allow(clippy::unwrap_used, missing_docs)]

use std::{
    fs,
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime},
};

use wms_core::{Core, Viewer};
use wms_db::{Db, rusqlite::Connection};
use wms_diag::doctor::{DoctorEnv, DoctorReport, apply_fixes, run_doctor, selected};
use wms_library::{Library, Query, Repair};

const ORIGIN: wms_core::Origin = wms_core::Origin {
    address: std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

struct World {
    _dir: tempfile::TempDir,
    films: PathBuf,
    env: DoctorEnv,
    library: Library,
    admin: Viewer,
}

/// A server with a library of films (1) and one of shows (2).
async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let db = Db::open(&data).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, ORIGIN).await.unwrap();
    let admin = core.viewer(&signed.token).await.unwrap().unwrap();
    let library = Library::start(db.clone(), core).await.unwrap();
    let (films, shows) = (dir.path().join("films"), dir.path().join("shows"));
    let mut env = DoctorEnv::new(&data, "0.10.0-test");
    env.metadata = Arc::new(Repair);
    for folder in [&films, &shows, &env.images] {
        fs::create_dir_all(folder).unwrap();
    }
    fs::write(films.join("here.mkv"), "film").unwrap();
    fs::write(shows.join("here.mkv"), "episode").unwrap();
    let w = World { _dir: dir, films, env, library, admin };
    w.sql(&format!(
        "INSERT INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0), (2, 'Shows', 'shows', 0);
         INSERT INTO library_folders (library_id, position, path) VALUES (1, 0, '{}'), (2, 0, '{}')",
        w.films.display(),
        shows.display()
    ));
    w
}

impl World {
    fn open(&self) -> Connection {
        let c = Connection::open(self.env.db_path()).unwrap();
        c.pragma_update(None, "foreign_keys", true).unwrap();
        c
    }

    fn sql(&self, statements: &str) {
        self.open().execute_batch(statements).unwrap();
    }

    fn one<T: wms_db::rusqlite::types::FromSql>(&self, question: &str) -> T {
        self.open().query_row(question, [], |r| r.get(0)).unwrap()
    }

    /// A title straight into the database, as a scan puts it.
    fn title(&self, id: i64, library: i64, parent: Option<i64>, kind: &str, title: &str) {
        self.open()
            .execute(
                "INSERT INTO items (id, library_id, parent_id, kind, key, title, sort_title, number, added_at, updated_at) \
                 VALUES (?1, ?2, ?3, ?4, 'key' || ?1, ?5, ?5, 1, 0, 0)",
                wms_db::rusqlite::params![id, library, parent, kind, title],
            )
            .unwrap();
    }

    fn file(&self, item: i64, part: i64, path: &str) {
        self.open()
            .execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, ?2, ?3, 1, 1)",
                wms_db::rusqlite::params![item, part, path],
            )
            .unwrap();
    }

    fn check(&self, id: &str) -> DoctorReport {
        run_doctor(&self.env, &selected(&[id.to_owned()]).unwrap(), None, None)
    }

    /// Checks, fixes what can be fixed, and checks again: nothing that was fixed is left.
    fn repair(&self, id: &str, key: &str) -> usize {
        let report = self.check(id);
        let issue = report.find(key).unwrap_or_else(|| panic!("no {key}: {}", report.text()));
        for fixed in apply_fixes(&self.env, &[issue], "") {
            assert!(fixed.ok, "{}: {}", fixed.key, fixed.error);
        }
        let after = self.check(id);
        assert!(after.find(key).is_none(), "{}", after.text());
        issue.count
    }

    async fn listed(&self, query: Query) -> Vec<String> {
        self.library.items(&self.admin, query).await.unwrap().items.into_iter().map(|i| i.title).collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn titles_whose_files_have_gone_are_hidden_with_their_season_and_show() {
    let w = world().await;
    w.title(1, 1, None, "movie", "Here");
    w.file(1, 0, &w.films.join("here.mkv").to_string_lossy());
    w.title(2, 1, None, "movie", "Gone");
    w.file(2, 0, &w.films.join("gone.mkv").to_string_lossy());
    // Half of it is there.
    w.title(3, 1, None, "movie", "Two Parts");
    w.file(3, 0, &w.films.join("here.mkv").to_string_lossy().replace("here", "./here"));
    w.file(3, 1, &w.films.join("part two.mkv").to_string_lossy());
    let shows: String = w.one("SELECT path FROM library_folders WHERE library_id = 2");
    w.title(4, 2, None, "show", "A Show");
    w.title(5, 2, Some(4), "season", "Season 1");
    w.title(6, 2, Some(5), "episode", "Pilot");
    w.file(6, 0, &format!("{shows}/pilot.mkv"));
    // A folder that is away says nothing about what is in it.
    w.title(7, 1, None, "movie", "Elsewhere");
    w.file(7, 0, "/somewhere/else/film.mkv");

    assert_eq!(w.repair("missing-files", "missing-files"), 3);
    assert_eq!(w.listed(Query::default()).await, ["Elsewhere", "Here", "Two Parts"]);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM items WHERE missing = 1"), 4, "the film, episode, season and show");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM items"), 7, "nothing is deleted");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_picture_that_has_gone_is_fetched_again_and_one_nothing_uses_is_put_away() {
    let w = world().await;
    let old = SystemTime::now() - Duration::from_secs(3 * 24 * 3600);
    let keep = |name: &str| {
        let path = w.env.images.join(name);
        fs::write(&path, "picture").unwrap();
        fs::File::options().write(true).open(&path).unwrap().set_modified(old).unwrap();
        path
    };
    let used = keep("pic-0a.jpg");
    let photo = keep("pic-0b.jpg");
    let in_a_setting = keep("pic-0c.webp");
    let unused = keep("pic-0d.png");
    w.title(1, 1, None, "movie", "One");
    w.sql(
        r#"INSERT INTO item_pictures (item_id, role, source, location) VALUES
             (1, 'poster', 'tmdb', 'cache:pic-0a.jpg'), (1, 'backdrop', 'tmdb', 'cache:pic-ff.jpg'),
             (1, 'logo', 'beside', '/films/logo.png');
           INSERT INTO people (id, name, key, sort_name, photo) VALUES
             (1, 'Ada', 'ada', 'Ada', 'cache:pic-0b.jpg'), (2, 'Bo', 'bo', 'Bo', 'cache:pic-ee.jpg');
           INSERT INTO settings (key, value) VALUES ('look', '{"background":"cache:pic-0c.webp"}')"#,
    );
    assert_eq!(w.repair("artwork-refs", "artwork-refs"), 2);
    assert_eq!(w.one::<String>("SELECT group_concat(role, ' ') FROM item_pictures"), "logo poster");
    assert_eq!(w.one::<i64>("SELECT describe FROM items WHERE id = 1"), 1, "the next look finds a new one");
    assert_eq!(w.one::<String>("SELECT group_concat(name) FROM people WHERE photo IS NOT NULL"), "Ada");

    assert_eq!(w.repair("artwork-orphans", "artwork-orphans"), 1);
    assert!(used.exists() && photo.exists() && in_a_setting.exists() && !unused.exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_match_that_cannot_be_is_forgotten_and_the_others_stay() {
    let w = world().await;
    w.title(1, 1, None, "movie", "One");
    w.title(2, 1, None, "movie", "Two");
    w.sql(
        r#"UPDATE items SET match_state = 'matched', ids = '{"tmdb":"not a number","imdb":"tt0000001"}' WHERE id = 1;
           UPDATE items SET match_state = 'matched', ids = '{"wikidata":"42"}' WHERE id = 2"#,
    );
    // The match itself is kept beside the ids.
    w.title(3, 1, None, "movie", "Three");
    w.sql(
        "INSERT INTO item_meta (item_id, provider, provider_id, mode) VALUES (3, 'tmdb', 'zero', 'auto'); \
         INSERT INTO item_meta (item_id, provider, provider_id, mode) VALUES (2, 'tmdb', '7', 'auto')",
    );
    let report = w.check("matches");
    let issue = report.find("matches").unwrap();
    assert!(issue.details.iter().any(|d| d.starts_with("One: tmdb")), "{:?}", issue.details);
    assert_eq!(w.repair("matches", "matches"), 3);
    assert_eq!(
        w.one::<String>("SELECT group_concat(provider || provider_id, '|') FROM item_meta ORDER BY item_id"),
        "tmdb7|"
    );
    assert_eq!(w.one::<String>("SELECT ids || match_state FROM items WHERE id = 1"), r#"{"imdb":"tt0000001"}matched"#);
    assert_eq!(w.one::<String>("SELECT ids || match_state FROM items WHERE id = 2"), "{}unmatched");
    assert_eq!(w.one::<i64>("SELECT count(*) FROM items WHERE describe = 1"), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_entry_listed_twice_becomes_one_and_nothing_watched_is_lost() {
    let w = world().await;
    let here = w.films.join("here.mkv").to_string_lossy().into_owned();
    w.title(1, 1, None, "movie", "Here");
    w.file(1, 0, &here);
    w.title(2, 1, None, "movie", "Here again");
    w.file(2, 0, &here.replace("here", "./here"));
    w.file(2, 1, &w.films.join("part two.mkv").to_string_lossy());
    // One show folder under two spellings, each with a first season.
    for (show, season, episode, key) in [(10, 11, 12, "/shows/A Show"), (20, 21, 22, "/shows//A Show")] {
        w.title(show, 2, None, "show", "A Show");
        w.title(season, 2, Some(show), "season", "Season 1");
        w.title(episode, 2, Some(season), "episode", &format!("Episode {episode}"));
        w.sql(&format!("UPDATE items SET key = '{key}' WHERE id = {show}"));
    }
    // Two folders with one name are for a person to look at.
    w.title(30, 2, None, "show", "Namesake");
    w.title(31, 2, None, "show", "namesake");
    let account = w.one::<i64>("SELECT id FROM accounts");
    w.sql(&format!(
        "INSERT INTO progress (account_id, item_id, position_ms, watched, play_count, updated_at) VALUES
           ({account}, 1, 5000, 1, 2, 100), ({account}, 2, 9000, 0, 1, 200), ({account}, 22, 700, 0, 0, 50)"
    ));

    let report = w.check("duplicates");
    assert_eq!(report.find("duplicates:shows").unwrap().details, ["Namesake"]);
    assert_eq!(w.repair("duplicates", "duplicates:same"), 2);
    assert_eq!(
        w.one::<String>("SELECT position_ms || ' ' || watched || ' ' || play_count FROM progress WHERE item_id = 1"),
        "9000 1 2"
    );
    assert_eq!(w.one::<i64>("SELECT count(*) FROM media_files WHERE item_id = 1"), 2, "the second part is kept");
    assert_eq!(w.one::<String>("SELECT group_concat(id, ' ') FROM items WHERE parent_id = 11"), "12 22");
    assert_eq!(w.one::<i64>("SELECT position_ms FROM progress WHERE item_id = 22"), 700);
    assert_eq!(w.one::<i64>("SELECT count(*) FROM items WHERE id IN (2, 20, 21)"), 0);
    let found = w.listed(Query { search: Some("here".into()), ..Query::default() }).await;
    assert_eq!(found, ["Here"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn overlapping_libraries_and_faulty_metadata_files_are_pointed_out() {
    let w = world().await;
    let inside = w.films.join("shorts");
    w.sql(&format!(
        "INSERT INTO libraries (id, name, kind, created_at) VALUES (3, 'Shorts', 'movies', 0);
         INSERT INTO library_folders (library_id, position, path) VALUES (3, 0, '{}')",
        inside.display()
    ));
    let report = w.check("duplicates");
    assert_eq!(report.find("duplicates:libraries").unwrap().count, 1, "{}", report.text());

    let folder = w.env.data.join("metadata");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("One [item-1].json"), "{\n  \"title\": \"One\"\n  \"year\": 2001\n}").unwrap();
    let report = w.check("metadata-files");
    let issue = report.find("metadata-files:problems").unwrap();
    assert!(issue.details[0].starts_with("One [item-1].json:3:"), "{:?}", issue.details);
}
