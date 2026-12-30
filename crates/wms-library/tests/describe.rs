// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Describing and matching over a real database and fixture answers (invented titles; no network, no sound).

#![allow(clippy::unwrap_used, missing_docs)]

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::json;
use wms_core::Core;
use wms_db::Db;
use wms_library::{DescribeSettings, Library, Sources};
use wms_library::{ForgetWhat, HealthQuery, NoOffers, StopFlag, TmdbTitle};
use wms_metadata::config::{Config, Pacing, Secret};
use wms_metadata::listings::OfferKind;
use wms_metadata::merge::EpisodeNumber;
use wms_metadata::{FixtureFetch, Source};
use wms_pictures::ImageCache;

const HERE: wms_core::Origin = wms_core::Origin {
    address: IpAddr::V4(Ipv4Addr::LOCALHOST),
    here: true,
    home: true,
    secure: false,
    proxied: false,
};

pub struct World {
    pub dir: tempfile::TempDir,
    pub db: Db,
    pub core: Core,
    pub library: Library,
    pub media: PathBuf,
    pub owner: wms_core::Viewer,
}

pub async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    let signed =
        core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let owner = core.viewer(&signed.token).await.unwrap().unwrap();
    let library = Library::start(db.clone(), core.clone()).await.unwrap();
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    World { dir, db, core, library, media, owner }
}

pub fn png() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(8, 12, image::Rgba([200, 30, 30, 255]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

pub fn config() -> Config {
    Config {
        tmdb_key: Some(Secret::new("tmdbsecretkey")),
        tvmaze_on: false,
        wikidata_on: false,
        pacing: Pacing::off(),
        ..Default::default()
    }
}

pub fn sources(w: &World, f: FixtureFetch, cfg: Config) -> (Sources, Arc<FixtureFetch>) {
    let f = Arc::new(f);
    let meta = Arc::new(wms_metadata::Sources::new(cfg, f.clone()).with_watch_store(w.library.watch_store()));
    let images = ImageCache::new(w.dir.path().join("images"));
    let s = Sources::new(meta, f.clone(), images).with_settings(DescribeSettings {
        save_metadata: false,
        save_wittyinfo: false,
        ..DescribeSettings::default()
    });
    (s, f)
}

pub fn lantern_search() -> serde_json::Value {
    json!({"results":[
        {"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01", "vote_average": 7.5, "overview": "A lamp.", "poster_path": "/a.jpg"},
        {"id": 12, "title": "Paper Lantern Returns", "release_date": "2015-01-01", "vote_average": 0, "overview": "", "poster_path": null}
    ]})
}

pub fn lantern() -> serde_json::Value {
    json!({"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01", "overview": "A lamp.", "tagline": "Lit.",
        "vote_average": 7.25, "runtime": 98, "poster_path": "/p.jpg", "backdrop_path": "/b.jpg",
        "genres": [{"name": "Drama"}], "production_companies": [{"name": "Small Pictures"}],
        "release_dates": {"results": [{"iso_3166_1": "US", "release_dates": [{"certification": "PG-13"}]}]},
        "credits": {"cast": [{"id": 5, "name": "Ada Example", "character": "Mara", "order": 0}],
                    "crew": [{"id": 6, "name": "Ben Sample", "job": "Director", "department": "Directing"}]}})
}

pub fn lantern_fetch() -> FixtureFetch {
    FixtureFetch::new()
        .json("/search/movie", lantern_search())
        .json("/search/tv", json!({"results": []}))
        .json("/movie/11", lantern())
        .bytes("/w500/p.jpg", png())
        .bytes("/w1280/b.jpg", png())
}

/// A film library with its folder, and a film in it with a file.
pub async fn add_film(w: &World, file: &str) -> i64 {
    let path = w.media.join(file);
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).unwrap();
    }
    if !path.exists() {
        std::fs::write(&path, b"x").unwrap();
    }
    let media = w.media.to_string_lossy().into_owned();
    let (path, name) = (path.to_string_lossy().into_owned(), file.to_string());
    w.db.write(move |tx| {
        tx.execute(
            "INSERT OR IGNORE INTO libraries (id, name, kind, created_at) VALUES (1, 'Films', 'movies', 0)",
            [],
        )?;
        tx.execute("INSERT OR IGNORE INTO library_folders (library_id, position, path) VALUES (1, 0, ?1)", [media])?;
        let stem = name.rsplit_once('.').map_or(name.as_str(), |x| x.0).rsplit('/').next().unwrap().to_string();
        let (title, year) = match stem.rsplit_once(" (") {
            Some((t, y)) => (t.to_string(), y.trim_end_matches(')').parse::<i64>().ok()),
            None => (stem.clone(), None),
        };
        tx.execute(
            "INSERT INTO items (library_id, kind, key, title, sort_title, year, added_at, updated_at, describe)
                 VALUES (1, 'movie', ?1, ?2, lower(?2), ?3, 0, 0, 1)",
            wms_db::rusqlite::params![path, title, year],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
            wms_db::rusqlite::params![id, path],
        )?;
        Ok::<_, wms_library::Error>(id)
    })
    .await
    .unwrap()
}

pub async fn fields(w: &World, id: i64) -> BTreeMap<String, String> {
    let page = w.library.match_page(id).await.unwrap();
    page.fields.into_iter().map(|f| (f.field, f.value)).collect()
}

pub fn exists(p: &Path) -> bool {
    p.exists()
}

#[tokio::test]
async fn a_film_is_matched_and_described() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    let rep = w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!((rep.described, rep.matched), (1, 1));
    let f = fields(&w, id).await;
    assert_eq!(f["overview"], "A lamp.");
    assert_eq!(f["contentRating"], "PG-13");
    assert!(f["poster"].starts_with("cache:"));
}

fn with_second(f: FixtureFetch) -> FixtureFetch {
    f.json(
        "/movie/12",
        json!({"id": 12, "title": "Paper Lantern Returns", "release_date": "2015-01-01", "overview": "Again."}),
    )
}

async fn provider(w: &World, id: i64) -> (Option<String>, String) {
    let p = w.library.match_page(id).await.unwrap();
    (p.provider_id, p.mode)
}

// Go: TestCorrectedMatchSurvivesRefreshAndRescan
#[tokio::test]
async fn a_corrected_match_survives_refresh_and_rescan() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, with_second(lantern_fetch()), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    w.library.match_apply(id, Source::Tmdb, "12", None, Some(1), &s).await.unwrap();
    assert_eq!(provider(&w, id).await, (Some("12".into()), "manual".into()));
    let who: Option<i64> =
        w.db.read(move |c| {
            Ok::<_, wms_library::Error>(c.query_row(
                "SELECT account_id FROM item_history WHERE item_id = ?1 AND action = 'match'",
                [id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(who, Some(1));
    w.library.refresh_item(id, None, None, &s).await.unwrap();
    assert_eq!(provider(&w, id).await.0.as_deref(), Some("12"));
    // A rescan rewrites the item row from the file name.
    w.db.write(move |tx| {
        Ok::<_, wms_library::Error>(
            tx.execute("UPDATE items SET title = 'The Paper Lantern', overview = NULL WHERE id = ?1", [id])?,
        )
    })
    .await
    .unwrap();
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!(provider(&w, id).await, (Some("12".into()), "manual".into()));
}

// Go: TestLockedFieldsSurviveEverything
#[tokio::test]
async fn locked_fields_survive_everything() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let mut ch = BTreeMap::new();
    ch.insert("overview".to_string(), "Mine.".to_string());
    w.library.edit_item(id, ch, true, None).await.unwrap();
    w.library.refresh_item(id, None, None, &s).await.unwrap();
    assert_eq!(fields(&w, id).await["overview"], "Mine.");
    w.db.write(move |tx| {
        Ok::<_, wms_library::Error>(tx.execute("UPDATE items SET overview = 'Other' WHERE id = ?1", [id])?)
    })
    .await
    .unwrap();
    w.library.describe_items(1, &[id], true, &s).await.unwrap();
    assert_eq!(fields(&w, id).await["overview"], "Mine.");
    w.library.forget(Some(1), ForgetWhat { files: false, details: true }, &s).await.unwrap();
    let f = fields(&w, id).await;
    assert_eq!(f["overview"], "Mine.");
    assert_eq!(f["tagline"], "");
}

// Go: TestUndo
#[tokio::test]
async fn undo_puts_a_change_back() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let mut ch = BTreeMap::new();
    ch.insert("tagline".to_string(), "Changed".to_string());
    w.library.edit_item(id, ch, true, None).await.unwrap();
    assert_eq!(fields(&w, id).await["tagline"], "Changed");
    w.library.match_undo(id).await.unwrap();
    assert_eq!(fields(&w, id).await["tagline"], "Lit.");
}

// Go: TestRemoveMatch
#[tokio::test]
async fn removing_a_match_leaves_the_title_alone() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, f) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let typed = BTreeMap::from([("tagline".to_string(), "Mine.".to_string())]);
    w.library.edit_item(id, typed, true, None).await.unwrap();
    w.library.match_remove(id, None).await.unwrap();
    assert_eq!(provider(&w, id).await, (None, "none".into()));
    let left = fields(&w, id).await;
    assert_eq!((left["overview"].as_str(), left["tagline"].as_str()), ("", "Mine."));
    assert_eq!((left["title"].as_str(), left["year"].as_str()), ("The Paper Lantern", "2011"));
    let asked = f.requests().len();
    let rep = w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!((rep.matched, f.requests().len()), (0, asked));
}

// Go: TestPreviewChangesNothing
#[tokio::test]
async fn a_preview_changes_nothing() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, with_second(lantern_fetch()), config());
    let before = fields(&w, id).await;
    w.library.match_preview(id, Source::Tmdb, "12", &s).await.unwrap();
    assert_eq!(fields(&w, id).await, before);
    assert!(!w.library.match_page(id).await.unwrap().can_undo);
}

// Go: TestConfidenceSaysWhy
#[tokio::test]
async fn confidence_says_why() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let p = w.library.match_page(id).await.unwrap();
    assert!(p.confidence > 0 && !p.reasons.is_empty());
}

#[tokio::test]
async fn a_failed_source_leaves_the_title_unmatched_not_broken() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let f = FixtureFetch::new().status("/search/movie", 500, "boom").json("/search/tv", json!({"results": []}));
    let (s, _) = sources(&w, f, config());
    let rep = w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!(rep.matched, 0);
    assert_eq!(fields(&w, id).await["title"], "The Paper Lantern");
}

#[tokio::test]
async fn a_failed_lookup_is_tried_again_later() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let tries = || async {
        w.db.read(move |c| {
            let sql = "SELECT json_extract(extra, '$.posterTries') FROM items WHERE id = ?1";
            Ok::<_, wms_library::Error>(c.query_row(sql, [id], |r| r.get::<_, Option<i64>>(0))?)
        })
        .await
        .unwrap()
    };
    let (s, _) = sources(&w, FixtureFetch::new().status("/search/movie", 500, "boom"), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!(tries().await, Some(1));
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!(tries().await, None);
}

/// The owner's own agents go first and services fill what they left, never what they said (LIB-032).
#[tokio::test]
async fn the_owners_agents_are_asked_before_the_services() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let agent = |id: &str, kinds: &str| {
        let raw = json!([{ "id": id, "name": id, "url": format!("http://{id}.example.test/?t={{title}}"),
            "header": "X-Key: agent-key", "kinds": [kinds], "enabled": true }]);
        wms_metadata::agents::parse_agents(&raw.to_string()).remove(0)
    };
    let f = lantern_fetch()
        .json("club.example.test", json!({"id": "7", "title": "Another name", "overview": "From the club."}))
        .json("books.example.test", json!({"id": "8", "title": "A book", "tagline": "Not for films."}));
    let agents = vec![agent("books", "books"), agent("club", "movies")];
    let (s, asked) = sources(&w, f, Config { agents, ..config() });
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let told = fields(&w, id).await;
    assert_eq!(told["overview"], "From the club.");
    assert_eq!(told["tagline"], "Lit.", "the service fills what the agent left");
    assert_ne!(told["title"], "Another name", "an agent doesn't rename a title");
    assert!(told["poster"].starts_with("cache:"));
    assert_eq!((asked.count("club.example.test"), asked.count("books.example.test")), (1, 0));
    let to_others = asked.requests().into_iter().filter(|r| !r.url.contains("club.example.test"));
    assert!(to_others.flat_map(|r| r.headers).all(|(_, v)| v != "agent-key"), "only the agent sees its key");

    // A full rescan refreshes the match, and what the agent said stays.
    w.library.describe_items(1, &[id], true, &s).await.unwrap();
    assert_eq!(fields(&w, id).await["overview"], "From the club.");
}

#[tokio::test]
async fn the_metadata_folder_exports_and_previews_no_change() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let out = w.dir.path().join("metafolder");
    std::fs::create_dir_all(&out).unwrap();
    let r = w.library.metafolder_export(Some(1), &out, &StopFlag::default()).await.unwrap();
    assert_eq!(r.total, 1);
    assert!(r.written >= 1);
    let p = w.library.metafolder_preview(&out).await.unwrap();
    assert!(p.changes.is_empty());
}

#[tokio::test]
async fn health_reads_the_library() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let rep = w.library.health(HealthQuery { limit: 25, ..HealthQuery::default() }).await.unwrap();
    let _ = rep;
    w.library.health_set_aside("some-row", true).await.unwrap();
    w.library.health_set_aside("some-row", false).await.unwrap();
    let _ = id;
}

#[tokio::test]
async fn listings_are_off_until_accepted() {
    let w = world().await;
    let (s, _) = sources(&w, FixtureFetch::new(), config());
    assert!(!w.library.listing_settings().await.unwrap().on);
    assert!(w.library.set_listings(true, "US", &[], &s).await.is_err());
    let all: Vec<String> = wms_metadata::listings::ACKNOWLEDGEMENTS.iter().map(|x| (*x).to_string()).collect();
    let on = w.library.set_listings(true, "us", &all, &s).await.unwrap();
    assert!(on.on);
    assert_eq!(on.region, "US");
}

#[test]
fn an_adult_anime_rating_has_an_age_limit() {
    assert!(wms_core::ratings::age_for("18", None).is_some());
}

#[tokio::test]
async fn stale_art_points_at_the_next_best_picture() {
    let w = world().await;
    let id = add_film(&w, "Lamp (2011)/Lamp (2011).mkv").await;
    let old = w.media.join("Lamp (2011)/gone.jpg").to_string_lossy().into_owned();
    std::fs::write(w.media.join("Lamp (2011)/poster.jpg"), png()).unwrap();
    w.db.write(move |tx| {
        Ok::<_, wms_library::Error>(tx.execute(
            "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'poster', 'beside', ?2)",
            wms_db::rusqlite::params![id, old],
        )?)
    })
    .await
    .unwrap();
    assert_eq!(w.library.fix_stale_art(1).await.unwrap(), 1);
    let loc: String =
        w.db.read(move |c| {
            Ok::<_, wms_library::Error>(c.query_row(
                "SELECT location FROM item_pictures WHERE item_id = ?1 AND role = 'poster'",
                [id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert!(loc.ends_with("poster.jpg"));
}

#[tokio::test]
async fn a_title_with_no_poster_gets_one_made_from_its_title() {
    let w = world().await;
    let id = add_film(&w, "Plain Film (2001).mkv").await;
    let (mut s, _) = sources(&w, FixtureFetch::new(), config());
    s.settings.no_poster = wms_pictures::NoPoster::Title;
    let r = w.library.make_posters(1, &s, None).await.unwrap();
    assert_eq!(r.titles, 1);
    let loc: String =
        w.db.read(move |c| {
            Ok::<_, wms_library::Error>(c.query_row(
                "SELECT location FROM item_pictures WHERE item_id = ?1 AND role = 'poster'",
                [id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert!(loc.starts_with("cache:"));
    assert_eq!(w.library.make_posters(1, &s, None).await.unwrap().titles, 0);
}

/// A show with one season holding `episodes` (number, file name), in library 2.
pub async fn add_show(w: &World, name: &str, episodes: &[(i64, &str)]) -> (i64, i64, Vec<i64>) {
    let dir = w.media.join(name);
    std::fs::create_dir_all(&dir).unwrap();
    let folder = w.media.to_string_lossy().into_owned();
    let (name, eps): (String, Vec<(i64, String)>) =
        (name.into(), episodes.iter().map(|(n, f)| (*n, (*f).into())).collect());
    let dirs = dir.to_string_lossy().into_owned();
    for (_, f) in &eps {
        std::fs::write(dir.join(f), b"x").unwrap();
    }
    w.db.write(move |tx| {
        tx.execute("INSERT OR IGNORE INTO libraries (id, name, kind, created_at) VALUES (2, 'Shows', 'shows', 0)", [])?;
        tx.execute("INSERT OR IGNORE INTO library_folders (library_id, position, path) VALUES (2, 0, ?1)", [folder])?;
        tx.execute(
            "INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at, describe)
                 VALUES (2, 'show', ?1, ?2, lower(?2), 0, 0, 1)",
            wms_db::rusqlite::params![dirs, name],
        )?;
        let show = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, added_at, updated_at)
                 VALUES (2, ?1, 'season', (SELECT key FROM items WHERE id = ?1) || char(10) || 'season:1', 'Season 1', 'season 1', 1, 0, 0)",
            [show],
        )?;
        let season = tx.last_insert_rowid();
        let mut ids = vec![];
        for (n, f) in &eps {
            let path = format!("{dirs}/{f}");
            tx.execute(
                "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, added_at, updated_at)
                     VALUES (2, ?1, 'episode', ?2, ?3, lower(?3), ?4, 0, 0)",
                wms_db::rusqlite::params![season, path, format!("Episode {n}"), n],
            )?;
            let id = tx.last_insert_rowid();
            tx.execute(
                "INSERT INTO media_files (item_id, part, path, size, modified) VALUES (?1, 0, ?2, 1, 0)",
                wms_db::rusqlite::params![id, path],
            )?;
            ids.push(id);
        }
        Ok::<_, wms_library::Error>((show, season, ids))
    })
    .await
    .unwrap()
}

fn harbour_fetch() -> FixtureFetch {
    let show = json!({"id": 21, "name": "Harbour Nights", "first_air_date": "2019-03-01", "status": "Returning Series",
        "networks": [{"name": "Coast TV"}], "seasons": [{"season_number": 1}]});
    FixtureFetch::new()
        .json("/search/movie", json!({"results": []}))
        .json("/search/tv", json!({"results": [{"id": 21, "name": "Harbour Nights", "first_air_date": "2019-03-01", "vote_average": 7.0}]}))
        .json("/tv/21/season/1", json!({"episodes": [
            {"id": 1, "episode_number": 1, "name": "Landfall", "air_date": "2019-03-01", "runtime": 44},
            {"id": 2, "episode_number": 2, "name": "Low Tide", "air_date": "2019-03-08", "runtime": 44}]}))
        .json("/tv/21", show)
}

async fn episode_numbers(w: &World, id: i64) -> (Option<i64>, Option<i64>) {
    w.db.read(move |c| {
        Ok::<_, wms_library::Error>(c.query_row(
            "SELECT p.number, e.number FROM items e JOIN items p ON p.id = e.parent_id WHERE e.id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?)
    })
    .await
    .unwrap()
}

// Go: TestRenumberedEpisodesStay
#[tokio::test]
async fn renumbered_episodes_stay() {
    let w = world().await;
    let (show, season, eps) = add_show(&w, "A Show", &[(1, "A Show - S01E01.mkv")]).await;
    let (s, _) = sources(&w, FixtureFetch::new(), Config { tmdb_key: None, ..config() });
    let ep = eps[0];
    let n = w
        .library
        .remap_episodes(
            show,
            vec![EpisodeNumber { id: ep, season: Some(3), episode: Some(7), episode_end: None }],
            None,
            &s,
        )
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(episode_numbers(&w, ep).await, (Some(3), Some(7)));
    // A rescan finds the file again and puts it back where its name says.
    w.db.write(move |tx| {
        Ok::<_, wms_library::Error>(
            tx.execute("UPDATE items SET parent_id = ?2, number = 1 WHERE id = ?1", [ep, season])?,
        )
    })
    .await
    .unwrap();
    let map = w.library.episode_map(show, &s).await.unwrap();
    assert_eq!((map.rows[0].season, map.rows[0].episode, map.rows[0].locked), (Some(3), Some(7), true));
    w.library.describe_items(2, &[ep], true, &s).await.unwrap();
    assert_eq!(episode_numbers(&w, ep).await, (Some(3), Some(7)));
    // Only this show's episodes can be renumbered.
    let (other, _, _) = add_show(&w, "Another Show", &[(1, "x.mkv")]).await;
    let bad = w
        .library
        .remap_episodes(other, vec![EpisodeNumber { id: ep, season: None, episode: None, episode_end: None }], None, &s)
        .await;
    assert!(bad.is_err());
}

#[tokio::test]
async fn a_remapped_episode_is_filled_from_the_service() {
    let w = world().await;
    let (show, _, eps) = add_show(&w, "Harbour Nights", &[(1, "Harbour Nights - S01E05.mkv")]).await;
    let (s, _) = sources(&w, harbour_fetch(), config());
    w.library.match_apply(show, Source::TmdbTv, "21", None, None, &s).await.unwrap();
    let map = w.library.episode_map(show, &s).await.unwrap();
    assert_eq!(map.listed.len(), 2);
    let n = w
        .library
        .remap_episodes(
            show,
            vec![EpisodeNumber { id: eps[0], season: Some(1), episode: Some(2), episode_end: None }],
            None,
            &s,
        )
        .await
        .unwrap();
    assert_eq!(n, 1);
    assert_eq!(fields(&w, eps[0]).await["title"], "Low Tide");
    // The step can be undone.
    w.library.match_undo(eps[0]).await.unwrap();
    assert_eq!(episode_numbers(&w, eps[0]).await.1, Some(1));
}

#[tokio::test]
async fn the_match_queue_filters_scores_and_suggests() {
    use std::sync::atomic::AtomicBool;
    let w = world().await;
    let known = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let odd = add_film(&w, "Quite Another Thing (1987).mkv").await;
    let chosen = add_film(&w, "Third One (2001).mkv").await;
    let (s, _) = sources(&w, with_second(lantern_fetch()), config());
    w.library.describe_items(1, &[known], false, &s).await.unwrap();
    w.library.match_apply(chosen, Source::Tmdb, "12", None, None, &s).await.unwrap();

    let q = |state: Option<&str>| wms_library::QueueQuery {
        library: Some(1),
        state: state.map(Into::into),
        ..Default::default()
    };
    let all = w.library.match_queue(q(Some("all"))).await.unwrap();
    assert_eq!(all.total, 3);
    let by = |id: i64| all.rows.iter().find(|r| r.id == id).unwrap();
    assert_eq!(by(chosen).state, "manual");
    assert_eq!(by(chosen).confidence, 100);
    assert!(by(known).confidence >= 85, "{:?}", by(known));
    assert!(!by(known).reasons.is_empty());
    assert_eq!(by(odd).confidence, 0);
    assert_eq!(by(odd).state, "unmatched");
    // The default list is what needs a look.
    let look = w.library.match_queue(q(None)).await.unwrap();
    assert!(look.rows.iter().all(|r| r.state == "unmatched" || r.state == "low"));
    assert!(look.rows.iter().any(|r| r.id == odd));
    assert!(look.rows.iter().all(|r| r.id != chosen));
    assert_eq!(w.library.match_queue(q(Some("manual"))).await.unwrap().total, 1);
    let paged = w
        .library
        .match_queue(wms_library::QueueQuery {
            limit: Some(1),
            offset: 1,
            state: Some("all".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!((paged.rows.len(), paged.total), (1, 3));

    // Background suggestions fill what needs a look and choose nothing.
    let stop = AtomicBool::new(false);
    let rep = w.library.suggest_matches(Some(1), &s, &stop, &|_| {}).await.unwrap();
    assert!(rep.looked >= 1 && !rep.stopped);
    assert!(!w.library.suggest_status().running);
    assert!(w.library.suggestion_count(1).await.unwrap() >= 1);
    let after = w.library.match_queue(q(Some("all"))).await.unwrap();
    assert!(after.rows.iter().all(|r| r.provider.is_some() == (r.id != odd)));
    // A stopped run does nothing.
    let rep = w.library.suggest_matches(Some(1), &s, &AtomicBool::new(true), &|_| {}).await.unwrap();
    assert!(rep.stopped);
}

fn files_under(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            files_under(&p, ext, out);
        } else if p.extension().is_some_and(|x| x == ext) {
            out.push(p);
        }
    }
}

#[tokio::test]
async fn an_edited_metadata_file_applies_and_undoes_by_batch() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let out = w.dir.path().join("metafolder");
    std::fs::create_dir_all(&out).unwrap();
    let stop = StopFlag::default();
    w.library.metafolder_export(Some(1), &out, &stop).await.unwrap();
    let mut found = vec![];
    files_under(&out, "json", &mut found);
    let file = found.iter().find(|p| std::fs::read_to_string(p).unwrap().contains("wittyMetadata")).unwrap().clone();
    let mut doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(doc["tagline"], "Lit.");
    doc["tagline"] = json!("Edited in bulk");
    doc["genres"] = json!(["Drama", "Mystery"]);
    std::fs::write(&file, serde_json::to_string_pretty(&doc).unwrap()).unwrap();
    // A second export keeps the edit.
    let again = w.library.metafolder_export(Some(1), &out, &stop).await.unwrap();
    assert_eq!(again.kept, 1);
    let p = w.library.metafolder_preview(&out).await.unwrap();
    assert_eq!(p.total, 1);
    assert!(p.changes[0].fields.iter().any(|f| f.field == "tagline" && f.new == "Edited in bulk"));
    assert_eq!(fields(&w, id).await["tagline"], "Lit.", "preview writes nothing");
    let a = w.library.metafolder_apply(&out, &s.images, None, &stop).await.unwrap();
    assert_eq!((a.result.applied, a.result.skipped), (1, 0));
    assert!(!a.batch.is_empty());
    let f = fields(&w, id).await;
    assert_eq!(f["tagline"], "Edited in bulk");
    assert_eq!(f["genres"], "Drama|Mystery");
    let page = w.library.match_page(id).await.unwrap();
    assert!(page.fields.iter().any(|r| r.field == "tagline" && r.locked));
    // Nothing left to apply.
    assert!(w.library.metafolder_preview(&out).await.unwrap().changes.is_empty());
    // One step takes it all back.
    assert_eq!(w.library.metafolder_undo(&a.batch).await.unwrap(), 1);
    assert_eq!(fields(&w, id).await["tagline"], "Lit.");
    assert!(w.library.metafolder_undo(&a.batch).await.is_err());
}

#[tokio::test]
async fn a_bad_metadata_file_is_listed_and_left_out() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let out = w.dir.path().join("metafolder");
    std::fs::create_dir_all(&out).unwrap();
    let stop = StopFlag::default();
    w.library.metafolder_export(Some(1), &out, &stop).await.unwrap();
    let mut found = vec![];
    files_under(&out, "json", &mut found);
    let file = found.iter().find(|p| std::fs::read_to_string(p).unwrap().contains("wittyMetadata")).unwrap().clone();
    let mut doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    doc["year"] = json!("not a year");
    std::fs::write(&file, doc.to_string()).unwrap();
    let a = w.library.metafolder_apply(&out, &s.images, None, &stop).await.unwrap();
    assert_eq!((a.result.applied, a.result.skipped), (0, 1));
    assert!(!a.result.problems.is_empty());
    assert!(a.batch.is_empty());
}

fn section<'a>(r: &'a wms_scan::sidecars::health::Report, id: &str) -> &'a wms_scan::sidecars::health::Section {
    r.sections.iter().find(|s| s.id == id).unwrap_or_else(|| panic!("no section {id}"))
}

#[tokio::test]
async fn health_lists_each_kind_of_problem_with_fixes() {
    let w = world().await;
    let a = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let b = add_film(&w, "Quite Another Thing (1987).mkv").await;
    let gone = add_film(&w, "Vanished Reel (1999).mkv").await;
    let dup = add_film(&w, "copies/The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[a, dup], false, &s).await.unwrap();
    w.db.write(move |tx| {
        tx.execute("UPDATE media_files SET missing = 1 WHERE item_id = ?1", [gone])?;
        tx.execute("UPDATE items SET missing = 1 WHERE id = ?1", [gone])?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    let q = || HealthQuery { limit: 25, ..HealthQuery::default() };
    let r = w.library.health(q()).await.unwrap();
    let unmatched = section(&r, "unmatched");
    assert!(unmatched.rows.iter().any(|x| x.id == b), "{unmatched:?}");
    assert!(unmatched.rows.iter().all(|x| x.id != a));
    assert!(unmatched.rows.iter().all(|x| !x.fixes.is_empty()));
    let missing = section(&r, "missing");
    assert_eq!(missing.count, 1);
    assert_eq!(missing.rows[0].id, gone);
    assert!(section(&r, "duplicates").count >= 1);
    assert!(wms_library::problem_kinds().contains(&"names"));

    // A row someone says is fine goes away, and comes back.
    let key = unmatched.rows.iter().find(|x| x.id == b).unwrap().key.clone();
    w.library.health_set_aside(&key, true).await.unwrap();
    let r2 = w.library.health(q()).await.unwrap();
    assert!(section(&r2, "unmatched").rows.iter().all(|x| x.id != b));
    assert_eq!(r2.set_aside, 1);
    w.library.health_set_aside(&key, false).await.unwrap();
    assert_eq!(w.library.health(q()).await.unwrap().set_aside, 0);
    // One section on its own.
    let only = w.library.health(HealthQuery { only: Some("missing".into()), ..q() }).await.unwrap();
    assert_eq!(only.sections.len(), 1);
}

#[tokio::test]
async fn the_sidecar_check_finds_files_that_cant_be_used() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    std::fs::write(w.media.join("The Paper Lantern (2011).nfo"), "<movie><title>Unclosed").unwrap();
    let n = w.library.health_check_sidecars(Some(1), 100, std::time::Duration::from_secs(10)).await.unwrap();
    assert_eq!(n, 1);
    let r = w.library.health(HealthQuery { library: Some(1), limit: 25, ..HealthQuery::default() }).await.unwrap();
    let nfo = section(&r, "nfo");
    assert_eq!(nfo.count, 1, "{nfo:?}");
    assert_eq!(nfo.rows[0].id, id);
    assert!(nfo.checked.is_some());
    std::fs::write(w.media.join("The Paper Lantern (2011).nfo"), "<movie><title>Fine</title></movie>").unwrap();
    assert_eq!(w.library.health_check_sidecars(Some(1), 100, std::time::Duration::from_secs(10)).await.unwrap(), 0);
}

fn with_saving(mut s: Sources) -> Sources {
    s.settings.save_metadata = true;
    s
}

#[tokio::test]
async fn nfo_and_artwork_are_saved_beside_the_media_and_read_back() {
    let w = world().await;
    let id = add_film(&w, "Lamp (2011)/Lamp (2011).mkv").await;
    let dir = w.media.join("Lamp (2011)");
    // Someone else's NFO is kept as a backup, and their picture is left alone.
    std::fs::write(dir.join("Lamp (2011).nfo"), "<movie><title>Theirs</title></movie>").unwrap();
    std::fs::write(dir.join("fanart.jpg"), png()).unwrap();
    let before = std::fs::read(dir.join("fanart.jpg")).unwrap();
    let (s, _) = sources(&w, lantern_fetch(), config());
    let s = with_saving(s);
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let rep = w.library.save_item_metadata(id, &s).await.unwrap();
    assert!(rep.skipped.is_none(), "{rep:?}");
    assert_eq!(rep.backed_up, 1);
    assert!(dir.join("Lamp (2011).nfo.bak").exists());
    assert!(dir.join("poster.jpg").exists());
    assert_eq!(std::fs::read(dir.join("fanart.jpg")).unwrap(), before);
    let xml = std::fs::read_to_string(dir.join("Lamp (2011).nfo")).unwrap();
    assert!(xml.contains("<title>The Paper Lantern</title>") && xml.contains("A lamp."), "{xml}");
    assert!(xml.contains("Ada Example"));
    // A second server reads it back with no network.
    let w2 = world().await;
    let id2 = add_film(&w2, "Lamp (2011)/Lamp (2011).mkv").await;
    std::fs::copy(dir.join("Lamp (2011).nfo"), w2.media.join("Lamp (2011)/Lamp (2011).nfo")).unwrap();
    let (s2, f2) = sources(&w2, FixtureFetch::new(), Config { tmdb_key: None, ..config() });
    w2.library.describe_items(1, &[id2], false, &s2).await.unwrap();
    let f = fields(&w2, id2).await;
    assert_eq!((f["title"].as_str(), f["overview"].as_str()), ("The Paper Lantern", "A lamp."));
    assert!(f2.requests().is_empty());

    // Forgetting files removes only what the server wrote.
    let r = w.library.forget(Some(1), ForgetWhat { files: true, details: false }, &s).await.unwrap();
    assert!(r.removed >= 2, "{r:?}");
    assert!(!dir.join("poster.jpg").exists());
    assert!(dir.join("fanart.jpg").exists(), "someone else's picture stays");
    // Their own NFO comes back from the backup.
    assert_eq!(r.restored, 1, "{r:?}");
    assert_eq!(std::fs::read_to_string(dir.join("Lamp (2011).nfo")).unwrap(), "<movie><title>Theirs</title></movie>");
}

#[tokio::test]
async fn saving_is_off_for_read_only_libraries_and_the_setting() {
    let w = world().await;
    let id = add_film(&w, "Lamp (2011)/Lamp (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert!(w.library.save_item_metadata(id, &s).await.unwrap().skipped.is_some());
    let s = with_saving(s);
    w.db.write(|tx| {
        Ok::<_, wms_library::Error>(
            tx.execute("INSERT INTO library_options (library_id, options) VALUES (1, '{\"readOnly\": true}')", [])?,
        )
    })
    .await
    .unwrap();
    assert!(w.library.save_item_metadata(id, &s).await.unwrap().skipped.is_some());
    assert!(!w.media.join("Lamp (2011)/poster.jpg").exists());
}

#[tokio::test]
async fn network_facts_are_filled_once_for_shows_without_them() {
    let w = world().await;
    let (show, _, _) = add_show(&w, "Harbour Nights", &[(1, "Harbour Nights - S01E01.mkv")]).await;
    let maze = FixtureFetch::new()
        .json(
            "/search/shows",
            json!([{"score": 1.0, "show": {"id": 5, "name": "Harbour Nights", "premiered": "2019-03-01"}}]),
        )
        .json(
            "/shows/5",
            json!({"id": 5, "name": "Harbour Nights", "premiered": "2019-03-01", "status": "Running",
            "network": {"name": "Coast TV"}, "schedule": {"days": ["Friday"], "time": "20:00"}}),
        );
    let (s, f) = sources(&w, maze, Config { tvmaze_on: true, ..config() });
    let (asked, found) = w.library.fill_network_facts(2, &s).await.unwrap();
    assert_eq!((asked, found), (1, 1), "{:?}", f.requests().iter().map(|r| r.url.clone()).collect::<Vec<_>>());
    assert_eq!(fields(&w, show).await["network"], "Coast TV");
    assert!(!w.library.network_facts_progress().running);
    // Nothing is asked again.
    assert_eq!(w.library.fill_network_facts(2, &s).await.unwrap(), (0, 0));
}

#[tokio::test]
async fn listings_are_checked_kept_and_browsed_by_service() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let providers = json!({"results": {"US": {"flatrate": [{"provider_id": 1, "provider_name": "Lantern Plus"}],
        "rent": [{"provider_id": 2, "provider_name": "Rent Corner"}]}}});
    let f = FixtureFetch::new()
        .json("/movie/11/watch/providers", providers)
        .json("/search/movie", lantern_search())
        .json("/search/tv", json!({"results": []}))
        .json("/movie/11", lantern());
    let (s, f) = sources(&w, f, config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    // Off until accepted.
    assert!(w.library.check_listings(1, 10, &s).await.is_err());
    let all: Vec<String> = wms_metadata::listings::ACKNOWLEDGEMENTS.iter().map(|x| (*x).to_string()).collect();
    w.library.set_listings(true, "US", &all, &s).await.unwrap();
    assert_eq!(w.library.check_listings(1, 10, &s).await.unwrap(), 1);
    let services = w.library.listed_services(Some(1)).await.unwrap();
    assert_eq!(services.len(), 1, "only what is on a service counts");
    assert_eq!((services[0].name.as_str(), services[0].titles), ("Lantern Plus", 1));
    assert_eq!(w.library.titles_on_service(&services[0].key, None).await.unwrap(), vec![id]);
    // Asked about once, not again until the answer is old.
    assert_eq!(w.library.check_listings(1, 10, &s).await.unwrap(), 0);
    assert_eq!(f.count("watch/providers"), 1);
    // A new region forgets what was kept; turning them off keeps the switch off.
    w.library.set_listings(true, "GB", &[], &s).await.unwrap();
    assert!(w.library.listed_services(None).await.unwrap().is_empty());
    assert!(!w.library.set_listings(false, "", &[], &s).await.unwrap().on);
}

#[tokio::test]
async fn credits_are_backfilled_for_titles_matched_without_them() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let count = |w: &World| {
        let db = w.db.clone();
        async move {
            db.read(move |c| {
                Ok::<_, wms_library::Error>(c.query_row(
                    "SELECT count(*) FROM credits WHERE item_id = ?1",
                    [id],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(count(&w).await, 2);
    w.db.write(move |tx| Ok::<_, wms_library::Error>(tx.execute("DELETE FROM credits WHERE item_id = ?1", [id])?))
        .await
        .unwrap();
    assert_eq!(count(&w).await, 0);
    let rep = w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!(count(&w).await, 2, "{rep:?}");
}

#[tokio::test]
async fn credits_are_filled_in_a_bounded_batch_and_people_are_kept_only_while_named() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let counts = |w: &World| {
        let db = w.db.clone();
        async move {
            db.read(move |c| {
                Ok::<_, wms_library::Error>((
                    c.query_row("SELECT count(*) FROM credits", [], |r| r.get::<_, i64>(0))?,
                    c.query_row("SELECT count(*) FROM people", [], |r| r.get::<_, i64>(0))?,
                ))
            })
            .await
            .unwrap()
        }
    };
    assert_eq!(counts(&w).await, (2, 2));
    // As if matched before credits were kept, with someone nobody names left over.
    w.db.write(move |tx| {
        tx.execute("DELETE FROM credits", [])?;
        tx.execute("INSERT INTO people (name, key, sort_name) VALUES ('Nobody', 'nobody', 'nobody')", [])?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    assert_eq!(w.library.backfill_credits(1, &s).await.unwrap(), 1);
    assert_eq!(counts(&w).await, (2, 2), "the credits are back, and a person no title names is gone");
    // Asked about once: a title is left alone for a month, whatever came back.
    w.db.write(move |tx| Ok::<_, wms_library::Error>(tx.execute("DELETE FROM credits", [])?)).await.unwrap();
    assert_eq!(w.library.backfill_credits(1, &s).await.unwrap(), 0);
}

#[tokio::test]
async fn an_id_in_the_name_wins_over_a_search() {
    let w = world().await;
    // A search would find a different film; the id in the name decides.
    let id = add_film(&w, "Something Else (1999) [tmdbid-11].mkv").await;
    let (s, f) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!(provider(&w, id).await.0.as_deref(), Some("11"));
    assert_eq!(f.count("/search/"), 0, "nothing was searched for");
}

#[tokio::test]
async fn a_free_commons_poster_is_fetched_and_credited() {
    let w = world().await;
    let id = add_film(&w, "Lantern (1920).mkv").await;
    let film = json!({"entities": {"Q9": {"labels": {"en": {"value": "Lantern"}}, "descriptions": {"en": {"value": "1920 film"}},
        "claims": {"P3383": [{"mainsnak": {"datavalue": {"value": "Lantern poster.jpg"}}}],
                   "P577": [{"mainsnak": {"datavalue": {"value": {"time": "+1920-01-01T00:00:00Z"}}}}]}}}});
    let info = json!({"query": {"pages": {"1": {"title": "File:Lantern poster.jpg", "imageinfo": [{
        "thumburl": "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Lantern_poster.jpg/500px-Lantern_poster.jpg?x=1",
        "descriptionurl": "https://commons.wikimedia.org/wiki/File:Lantern_poster.jpg",
        "extmetadata": {"LicenseShortName": {"value": "CC0"}, "Artist": {"value": "Ada  Example"}}}]}}}});
    let f = FixtureFetch::new()
        .bytes("500px-Lantern_poster.jpg", png())
        .json("wbsearchentities", json!({"search": [{"id": "Q9", "description": "1920 film"}]}))
        .json("wbgetentities", film)
        .json("commons", info);
    let cfg = Config { tmdb_key: None, wikidata_on: true, ..config() };
    let (s, _) = sources(&w, f, cfg);
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let (poster, extra): (Option<String>, String) =
        w.db.read(move |c| {
            Ok::<_, wms_library::Error>((
                c.query_row("SELECT location FROM item_pictures WHERE item_id = ?1 AND role = 'poster'", [id], |r| {
                    r.get(0)
                })
                .ok(),
                c.query_row("SELECT extra FROM items WHERE id = ?1", [id], |r| r.get(0))?,
            ))
        })
        .await
        .unwrap();
    assert!(poster.is_some_and(|p| p.starts_with("cache:")), "{extra}");
    assert!(extra.contains("Ada Example"), "{extra}");
}

/// A stand-in for FFmpeg that writes a picture where it was told.
fn fake_ffmpeg() -> wms_library::Ffmpeg {
    // A frame worth showing: blocks of many colours.
    let img = image::RgbImage::from_fn(320, 180, |x, y| {
        let v = (x / 13 * 79 + y / 11 * 37) % 200;
        image::Rgb([(40 + v) as u8, (40 + (v * 3) % 200) as u8, (60 + (v * 7) % 150) as u8])
    });
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    let bytes = out.into_inner();
    Arc::new(move |args: &[String]| {
        let out = args.last().ok_or("no output")?;
        std::fs::write(out, &bytes).map_err(|e| e.to_string())
    })
}

#[tokio::test]
async fn frames_make_posters_and_stills_are_kept() {
    let w = world().await;
    let id = add_film(&w, "Plain Film (2001).mkv").await;
    let (s, _) = sources(&w, FixtureFetch::new(), config());
    assert_eq!(s.settings.no_poster, wms_pictures::NoPoster::Frame);
    // Without FFmpeg a frame can't be taken, and the title is left for next time.
    assert_eq!(w.library.make_posters(1, &s, None).await.unwrap().left, 1);
    let r = w.library.make_posters(1, &s, Some(fake_ffmpeg())).await.unwrap();
    assert_eq!((r.frames, r.titles), (1, 0));
    let loc: String =
        w.db.read(move |c| {
            Ok::<_, wms_library::Error>(c.query_row(
                "SELECT location FROM item_pictures WHERE item_id = ?1 AND role = 'poster'",
                [id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert!(loc.starts_with("cache:"));
    assert!(s.images.path_of(loc.trim_start_matches("cache:")).unwrap().exists());
    // The setting "nothing" leaves it.
    let id2 = add_film(&w, "Second Plain (2002).mkv").await;
    let mut s2 = s.clone();
    s2.settings.no_poster = wms_pictures::NoPoster::None;
    assert_eq!(w.library.make_posters(1, &s2, Some(fake_ffmpeg())).await.unwrap().left, 1);
    let _ = id2;
}

#[tokio::test]
async fn an_episode_with_no_still_gets_a_frame_as_its_thumbnail() {
    let w = world().await;
    let id = add_film(&w, "Show Night One (2003).mkv").await;
    w.db.write(move |tx| {
        Ok::<_, wms_library::Error>(tx.execute("UPDATE items SET kind = 'episode' WHERE id = ?1", [id])?)
    })
    .await
    .unwrap();
    let (s, _) = sources(&w, FixtureFetch::new(), config());
    let rows = |role: &'static str| {
        let db = w.db.clone();
        async move {
            db.read(move |c| {
                Ok::<_, wms_library::Error>(c.query_row(
                    "SELECT count(*) FROM item_pictures WHERE item_id = ?1 AND role = ?2",
                    wms_db::rusqlite::params![id, role],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .await
            .unwrap()
        }
    };
    // No FFmpeg: left for next time. With it: a thumbnail, no poster, and not again.
    assert_eq!(w.library.make_posters(1, &s, None).await.unwrap().left, 1);
    let r = w.library.make_posters(1, &s, Some(fake_ffmpeg())).await.unwrap();
    assert_eq!(r.frames, 1);
    assert_eq!((rows("thumbnail").await, rows("poster").await), (1, 0));
    assert_eq!(w.library.make_posters(1, &s, Some(fake_ffmpeg())).await.unwrap().frames, 0);
    // A title card isn't a still: with that setting the episode is left alone.
    let id2 = add_film(&w, "Show Night Two (2003).mkv").await;
    w.db.write(move |tx| {
        Ok::<_, wms_library::Error>(tx.execute("UPDATE items SET kind = 'episode' WHERE id = ?1", [id2])?)
    })
    .await
    .unwrap();
    let mut s2 = s.clone();
    s2.settings.no_poster = wms_pictures::NoPoster::Title;
    let r = w.library.make_posters(1, &s2, Some(fake_ffmpeg())).await.unwrap();
    assert_eq!((r.titles, r.left), (0, 1));
}

#[tokio::test]
async fn thumbnails_small_copies_and_trimming() {
    let w = world().await;
    let (s, _) = sources(&w, FixtureFetch::new(), config());
    let cache = w.dir.path().join("cache");
    let store = wms_library::PictureStore::new(&cache, s.images.clone(), 2);
    // A big picture gets a small copy, made once and kept.
    let big = image::RgbaImage::from_pixel(800, 1200, image::Rgba([10, 120, 200, 255]));
    let mut buf = std::io::Cursor::new(Vec::new());
    big.write_to(&mut buf, image::ImageFormat::Png).unwrap();
    let stored = wms_pictures::store_fetched(&s.images, &buf.into_inner(), false).unwrap().reference;
    match store.small(&stored, 400).unwrap() {
        wms_pictures::SmallCopy::Made(p) => {
            let (w1, _) = image::image_dimensions(&p).unwrap();
            // Asked for 400: the next width up the list.
            assert_eq!(w1, 480);
            assert!(matches!(store.small(&stored, 400).unwrap(), wms_pictures::SmallCopy::Made(q) if q == p));
        }
        wms_pictures::SmallCopy::Original => panic!("a small copy was expected"),
    }
    // Wider than the picture: sent as it is.
    assert!(matches!(store.small(&stored, 4000).unwrap(), wms_pictures::SmallCopy::Original));
    // A video still is made once and kept.
    let video = w.media.join("clip.mkv");
    std::fs::write(&video, b"x").unwrap();
    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let run: wms_library::Ffmpeg = {
        let (inner, calls) = (fake_ffmpeg(), calls.clone());
        Arc::new(move |a: &[String]| {
            calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            inner(a)
        })
    };
    let input = vec!["-i".to_string(), video.to_string_lossy().into_owned()];
    let of = wms_library::StillOf {
        input: &input,
        path: &video.to_string_lossy(),
        mtime: wms_library::mtime_secs(&video),
        size: 1,
        runtime_sec: 600.0,
    };
    let still = store.video_still(&of, 320, &run).unwrap();
    assert!(still.exists());
    let n = calls.load(std::sync::atomic::Ordering::Relaxed);
    assert_eq!(store.video_still(&of, 320, &run).unwrap(), still);
    assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), n, "kept, not made again");
    // Trimming removes what can be made again, never the artwork.
    assert_eq!(store.trim().removed, 0);
    let tiny = wms_library::PictureStore::new(&cache, s.images.clone(), 2).with_limits(wms_pictures::CacheLimits {
        thumbs: 0,
        stills: 0,
        lists: 0,
        small_copies: 0,
    });
    assert!(tiny.trim().removed >= 2);
    assert!(!still.exists());
    assert!(s.images.path_of(stored.trim_start_matches("cache:")).unwrap().exists());
}

fn listing_fetch() -> FixtureFetch {
    let providers = json!({"results": {"US": {"flatrate": [{"provider_id": 1, "provider_name": "Lantern Plus"}]}}});
    FixtureFetch::new()
        .json("/movie/11/watch/providers", providers)
        .json("/search/movie", lantern_search())
        .json("/search/tv", json!({"results": []}))
        .json("/movie/11", lantern())
}

#[tokio::test]
async fn kept_watch_answers_outlive_a_restart() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, f) = sources(&w, listing_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let all: Vec<String> = wms_metadata::listings::ACKNOWLEDGEMENTS.iter().map(|x| (*x).to_string()).collect();
    w.library.set_listings(true, "US", &all, &s).await.unwrap();
    assert_eq!(w.library.check_listings(1, 10, &s).await.unwrap(), 1);
    assert_eq!(f.count("watch/providers"), 1);
    // Let the write-through finish, then "restart": a new library over the same database and a new transport.
    for _ in 0..50 {
        let n: i64 = w
            .db
            .read(|c| Ok::<_, wms_library::Error>(c.query_row("SELECT count(*) FROM watch_answers", [], |r| r.get(0))?))
            .await
            .unwrap();
        if n == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let again = Library::start(w.db.clone(), w.core.clone()).await.unwrap();
    let f2 = Arc::new(listing_fetch());
    let meta = Arc::new(wms_metadata::Sources::new(config(), f2.clone()).with_watch_store(again.watch_store()));
    let s2 = Sources::new(meta, f2.clone(), ImageCache::new(w.dir.path().join("images")));
    // Forget the check, so the title is asked about again; the answer comes from the database, not the service.
    w.db.write(|tx| Ok::<_, wms_library::Error>(tx.execute("DELETE FROM listing_checks", [])?)).await.unwrap();
    assert_eq!(again.check_listings(1, 10, &s2).await.unwrap(), 1);
    assert_eq!(f2.count("watch/providers"), 0, "kept answers are read from the database");
}

#[tokio::test]
async fn two_library_instances_share_no_state() {
    use std::sync::atomic::AtomicBool;
    let w = world().await;
    let other = Library::start(w.db.clone(), w.core.clone()).await.unwrap();
    add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    let rep = w.library.suggest_matches(Some(1), &s, &AtomicBool::new(false), &|_| {}).await.unwrap();
    assert!(rep.looked >= 1);
    assert_eq!(w.library.suggest_status().done, rep.looked);
    assert_eq!(other.suggest_status(), Default::default(), "the other instance saw nothing");
    let (s2, _) = sources(&w, FixtureFetch::new(), config());
    w.library.health_check_sidecars(Some(1), 10, std::time::Duration::from_secs(5)).await.unwrap();
    assert!(!other.network_facts_progress().running);
    let _ = s2;
}

#[tokio::test]
async fn a_stop_flag_ends_a_metadata_folder_apply() {
    let w = world().await;
    let a = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[a], false, &s).await.unwrap();
    let out = w.dir.path().join("metafolder");
    std::fs::create_dir_all(&out).unwrap();
    let go = StopFlag::default();
    w.library.metafolder_export(Some(1), &out, &go).await.unwrap();
    let mut found = vec![];
    files_under(&out, "json", &mut found);
    let file = found.iter().find(|p| std::fs::read_to_string(p).unwrap().contains("wittyMetadata")).unwrap().clone();
    let mut doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    doc["tagline"] = json!("Edited");
    std::fs::write(&file, doc.to_string()).unwrap();
    // Stopped before it starts: nothing is applied, and the edit is still waiting.
    let stop = StopFlag::default();
    stop.stop();
    let r = w.library.metafolder_apply(&out, &s.images, None, &stop).await.unwrap();
    assert_eq!((r.result.applied, r.batch.as_str()), (0, ""));
    assert_eq!(fields(&w, a).await["tagline"], "Lit.");
    assert_eq!(w.library.metafolder_preview(&out).await.unwrap().total, 1);
    // A stopped export writes nothing either.
    let stopped_out = w.dir.path().join("other");
    std::fs::create_dir_all(&stopped_out).unwrap();
    let e = w.library.metafolder_export(Some(1), &stopped_out, &stop).await.unwrap();
    assert_eq!(e.written, 0);
    // Not stopped: it goes through.
    assert_eq!(w.library.metafolder_apply(&out, &s.images, None, &go).await.unwrap().result.applied, 1);
}

fn real_ffmpeg() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path).flat_map(|d| [d.join("ffmpeg"), d.join("ffmpeg.exe")]).find(|p| p.is_file())
}

#[tokio::test]
async fn a_real_ffmpeg_makes_a_video_still_and_a_frame_poster() {
    let Some(ffmpeg) = real_ffmpeg() else {
        eprintln!("skipped: ffmpeg is not on PATH");
        return;
    };
    let w = world().await;
    let media = w.media.join("Test Clip (2002).mkv");
    let mut command = std::process::Command::new(&ffmpeg);
    command
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=duration=3:size=320x240:rate=10",
        ])
        .arg(&media);
    let made = timed(command, 60);
    if !made {
        eprintln!("skipped: ffmpeg could not make the test clip");
        return;
    }
    let run: wms_library::Ffmpeg = {
        let ffmpeg = ffmpeg.clone();
        Arc::new(move |args: &[String]| {
            let mut command = std::process::Command::new(&ffmpeg);
            command.args(args);
            if timed(command, 60) { Ok(()) } else { Err("FFmpeg failed or took longer than 60 s".to_owned()) }
        })
    };
    let (s, _) = sources(&w, FixtureFetch::new(), config());
    let store = wms_library::PictureStore::new(w.dir.path().join("cache"), s.images.clone(), 2);
    let input = vec!["-i".to_string(), media.to_string_lossy().into_owned()];
    let of = wms_library::StillOf {
        input: &input,
        path: &media.to_string_lossy(),
        mtime: wms_library::mtime_secs(&media),
        size: std::fs::metadata(&media).unwrap().len(),
        runtime_sec: 3.0,
    };
    let still = store.video_still(&of, 160, &run).unwrap();
    let (iw, _) = image::image_dimensions(&still).unwrap();
    assert_eq!(iw, 160);
    // A frame poster for a film file.
    let id = add_film(&w, "Test Clip (2002).mkv").await;
    let r = w.library.make_posters(1, &s, Some(run)).await.unwrap();
    assert_eq!(r.frames, 1);
    let loc: String =
        w.db.read(move |c| {
            Ok::<_, wms_library::Error>(c.query_row(
                "SELECT location FROM item_pictures WHERE item_id = ?1 AND role = 'poster'",
                [id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    let path = s.images.path_of(loc.trim_start_matches("cache:")).unwrap();
    assert!(image::image_dimensions(&path).is_ok());
}

/// Describing runs inside the scan job's hooks, which the server spawns onto other threads: its future must be
/// `Send`. This doesn't need to run; it fails to compile when something that can't cross threads is held across an
/// await anywhere below (a URL serializer once was).
#[allow(dead_code)]
fn describing_can_move_between_threads(library: &Library, sources: &Sources) {
    fn send<T: Send>(_: T) {}
    send(library.describe_items(1, &[1], false, sources));
}

/// The describe calls are polled in place on a worker with a small stack: their futures stay small, so a big local
/// held across an await shows here and not as an overflow in a debug build.
#[tokio::test]
async fn the_describe_futures_stay_small() {
    const LIMIT: usize = 16 << 10;
    let w = world().await;
    let (s, _) = sources(&w, FixtureFetch::new(), config());
    let sizes = [
        ("describe_items", std::mem::size_of_val(&w.library.describe_items(1, &[1], false, &s))),
        ("match_apply", std::mem::size_of_val(&w.library.match_apply(1, Source::Tmdb, "1", None, None, &s))),
        ("refresh_item", std::mem::size_of_val(&w.library.refresh_item(1, None, None, &s))),
    ];
    for (name, size) in sizes {
        assert!(size <= LIMIT, "{name} is {size} bytes as a future");
    }
}

/// Runs a program and says whether it finished well; it is killed when it takes longer than `secs`, so a test that
/// waits for it fails and doesn't hang.
fn timed(mut command: std::process::Command, secs: u64) -> bool {
    use std::process::Stdio;
    let Ok(mut child) = command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
        return false;
    };
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if started.elapsed().as_secs() < secs => std::thread::sleep(std::time::Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[tokio::test]
async fn spreading_writes_a_wittyinfos_skips_and_pictures_beside_the_media_and_leaves_what_is_there() {
    // RT4-162 to RT4-164: the other way round from gathering. The file the server keeps for a film gives a skip file
    // and its picture; a skip file that is there already is never replaced.
    use witty_format::{Package, WITTYINFO};
    use wms_library::{ConvertOptions, InfoTarget, StopFlag};
    let w = world().await;
    let id = add_film(&w, "Lamp (2011)/Lamp (2011).mkv").await;
    let dir = w.media.join("Lamp (2011)");
    let mut file = Package::new(&WITTYINFO);
    file.change(|m| {
        m.insert("segments".into(), json!([{"id": "a", "type": "intro", "start": 10, "end": 40}]));
    })
    .unwrap();
    file.put_picture("poster", png(), false).unwrap();
    w.library.info_save(InfoTarget::Item(id), file, "1", "2026-12-18T10:00:00Z", false).await.unwrap();

    let (s, _) = sources(&w, lantern_fetch(), config());
    let s = with_saving(s);
    let options = ConvertOptions { beside: false, ..ConvertOptions::default() };
    let told = |_: usize, _: usize, _: &str| {};
    let rep = w.library.spread_info(&[1], &options, &s, &StopFlag::default(), &told).await.unwrap();
    assert_eq!((rep.titles, rep.titles_converted, rep.failed), (1, 1, 0), "{rep:?}");
    let skips = std::fs::read_to_string(dir.join("Lamp (2011).skip.json")).unwrap();
    assert!(skips.contains("\"intro\"") && skips.contains("10"), "{skips}");
    assert!(dir.join("Lamp (2011)-poster.png").is_file(), "the poster went beside the film");

    // What is there is left as it is.
    std::fs::write(dir.join("Lamp (2011).skip.json"), r#"{"intro":{"start":1,"end":2}}"#).unwrap();
    w.library.spread_info(&[1], &options, &s, &StopFlag::default(), &told).await.unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("Lamp (2011).skip.json")).unwrap(), r#"{"intro":{"start":1,"end":2}}"#);
}

// LIB-030: the title, year and lookup a naming rule gives are what the services are asked about.
#[tokio::test]
async fn a_naming_rule_says_what_to_look_up_and_where() {
    for (lookup, asked) in [("auto", true), ("tmdb", true), ("none", false), ("wikidata", false), ("tvmaze", false)] {
        let w = world().await;
        let id = add_film(&w, "raw/The Paper Lantern - 2011 - x7.mkv").await;
        let rule = wms_scan::names::MatchRule {
            pattern: "raw/{title} - {year} - *".into(),
            lookup: lookup.into(),
            enabled: true,
            ..Default::default()
        };
        w.library.set_match_rules(1, vec![rule]).await.unwrap();
        let (s, f) = sources(&w, lantern_fetch(), config());
        w.library.describe_items(1, &[id], false, &s).await.unwrap();
        assert_eq!(f.count("/search/movie") > 0, asked, "{lookup}");
        assert_eq!(provider(&w, id).await.0.is_some(), asked, "{lookup}");
    }
}

// LIB-035: an automatic lookup fills in only a film that lacks a plot or a poster.
#[tokio::test]
async fn a_film_that_has_its_plot_and_poster_is_not_looked_up_again() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, f) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let got = fields(&w, id).await;
    assert_eq!((got["genres"].as_str(), got["studios"].as_str()), ("Drama", "Small Pictures"));
    assert!(!got["rating"].is_empty() && !got["backdrop"].is_empty());
    let asked = f.count("/movie/11") + f.count("/search/");
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!(f.count("/movie/11") + f.count("/search/"), asked);
}

// LIB-058: a JSON file beside a film is read when the film is described.
#[tokio::test]
async fn a_json_file_beside_a_film_gives_its_details() {
    let w = world().await;
    let id = add_film(&w, "raw clip.mkv").await;
    std::fs::write(w.media.join("raw clip.mkv.metadata.json"), r#"{"title":"Harbour Lights","year":2004}"#).unwrap();
    let (s, _) = sources(&w, FixtureFetch::new(), Config { tmdb_key: None, ..config() });
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    let got = fields(&w, id).await;
    assert_eq!((got["title"].as_str(), got["year"].as_str()), ("Harbour Lights", "2004"));
}

/// Another source of offers: what it says about any title, or that it can't be asked.
struct Second(Option<Vec<(&'static str, OfferKind, i64)>>);

impl wms_library::OfferProvider for Second {
    fn name(&self) -> &str {
        "second"
    }
    fn offers<'a>(
        &'a self,
        _: &'a TmdbTitle,
        _: &'a str,
    ) -> wms_metadata::fetch::BoxFuture<'a, wms_metadata::Result<wms_metadata::listings::WatchOffers>> {
        let offers = self.0.iter().flatten().map(|(name, kind, priority)| wms_metadata::listings::WatchOffer {
            provider_id: 0,
            key: wms_metadata::logos::brand_key(name),
            name: (*name).into(),
            kind: *kind,
            logo: String::new(),
            priority: *priority,
        });
        let found =
            wms_metadata::listings::WatchOffers { link: "https://second.example/".into(), offers: offers.collect() };
        let answer = if self.0.is_some() { Ok(found) } else { Err(wms_metadata::Error::NotFound) };
        Box::pin(async move { answer })
    }
}

#[tokio::test]
async fn another_source_of_offers_adds_to_the_first() {
    let w = world().await;
    let providers = json!({"results": {"US": {"link": "https://www.themoviedb.org/movie/11/watch?locale=US",
        "flatrate": [{"provider_id": 1, "provider_name": "Lantern Plus", "display_priority": 4}]}}});
    let (first, _) = sources(&w, FixtureFetch::new().json("/movie/11/watch/providers", providers), config());
    let all: Vec<String> = wms_metadata::listings::ACKNOWLEDGEMENTS.iter().map(|x| (*x).to_string()).collect();
    w.library.set_listings(true, "US", &all, &first).await.unwrap();
    let film = || TmdbTitle { show: false, id: "11".into() };
    let ask = async |s: &Sources| {
        let got = w.library.watching_elsewhere(&w.owner, film(), "", s).await.unwrap();
        (got.offers.into_iter().map(|o| (o.name, o.kind)).collect::<Vec<_>>(), got.link, got.reason)
    };

    // What both name is said once. The page linked to is the first one's.
    let more =
        [("Lantern Plus", OfferKind::Stream, 1), ("Shop", OfferKind::Buy, 1), ("Third Light", OfferKind::Stream, 9)];
    let (offers, link, reason) = ask(&first.clone().with_offers(Arc::new(Second(Some(more.into()))))).await;
    let want = [("Lantern Plus", OfferKind::Stream), ("Third Light", OfferKind::Stream), ("Shop", OfferKind::Buy)];
    assert_eq!(offers, want.map(|(n, k)| (n.to_owned(), k)));
    assert!(link.starts_with("https://www.themoviedb.org/") && reason.is_none());

    // One that can't say changes nothing.
    let (offers, _, reason) = ask(&first.clone().with_offers(Arc::new(Second(None)))).await;
    assert_eq!((offers.len(), reason), (1, None));

    // Without a key for the first, the other still answers, in a region nobody asked about before.
    let (bare, _) = sources(&w, FixtureFetch::new(), Config { tmdb_key: None, ..config() });
    let bare = bare.with_offers(Arc::new(Second(Some(vec![("Shop", OfferKind::Rent, 1)]))));
    let got = w.library.watching_elsewhere(&w.owner, film(), "FR", &bare).await.unwrap();
    assert_eq!((got.offers.len(), got.link.as_str(), got.reason), (1, "https://second.example/", None));
}

#[tokio::test]
async fn a_title_says_which_copies_are_here_and_who_else_has_it() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let copy = add_film(&w, "The Paper Lantern (2011) 4K.mkv").await;
    let provider =
        |id: i64, name: &str, rank: i64| json!({"provider_id": id, "provider_name": name, "display_priority": rank});
    let providers = json!({"results": {
        "US": {"link": "https://www.themoviedb.org/movie/11/watch?locale=US",
            "buy": [provider(2, "Shop", 1)], "rent": [provider(2, "Shop", 1)],
            "flatrate": [provider(3, "Lantern Two", 9), provider(1, "Lantern Plus", 4)]},
        "GB": {"link": "https://elsewhere.example/watch", "free": [provider(4, "Open Channel", 1)]}}});
    let f = FixtureFetch::new()
        .json("/movie/11/watch/providers", providers)
        .json("/search/movie", lantern_search())
        .json("/search/tv", json!({"results": []}))
        .json("/movie/11", lantern());
    let (s, f) = sources(&w, f, config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    w.db.write(move |tx| {
        for (id, width, height) in [(id, 1920, 1080), (copy, 3840, 2160)] {
            tx.execute(
                "UPDATE items SET extra = json_set(coalesce(extra, '{}'), '$.width', ?2, '$.height', ?3) WHERE id = ?1",
                wms_db::rusqlite::params![id, width, height],
            )?;
        }
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    w.library.make_versions(&[id, copy]).await.unwrap();
    let who = w.owner.clone();

    // Off until the owner turned listings on: what is here is still said, and nothing is asked.
    let got = w.library.watching(&who, id, "", &s).await.unwrap();
    assert_eq!((got.reason, got.region.as_str()), (Some(NoOffers::Off), "US"));
    let here = got.here.unwrap();
    assert_eq!((here.id, here.quality, here.copies.len()), (id, "4K", 2));
    assert_eq!((here.copies[0].quality, here.copies[1].quality), ("1080p", "4K"));
    assert_eq!(f.count("watch/providers"), 0);

    let all: Vec<String> = wms_metadata::listings::ACKNOWLEDGEMENTS.iter().map(|x| (*x).to_string()).collect();
    w.library.set_listings(true, "US", &all, &s).await.unwrap();
    // The other copy answers for the same film. What someone pays for already comes first, as the service ranks it.
    let got = w.library.watching(&who, copy, "", &s).await.unwrap();
    let names: Vec<_> = got.offers.iter().map(|o| (o.name.as_str(), o.kind)).collect();
    assert_eq!(
        names,
        [
            ("Lantern Plus", OfferKind::Stream),
            ("Lantern Two", OfferKind::Stream),
            ("Shop", OfferKind::Rent),
            ("Shop", OfferKind::Buy)
        ]
    );
    assert!(got.link.starts_with("https://www.themoviedb.org/") && got.reason.is_none());
    assert_eq!(got.here.unwrap().id, id);
    // Another region is asked for by name, and a link that leads elsewhere is left out.
    let got = w.library.watching(&who, id, "gb", &s).await.unwrap();
    assert_eq!((got.region.as_str(), got.offers.len(), got.link.as_str()), ("GB", 1, ""));
    assert!(w.library.watching(&who, id, "Britain", &s).await.is_err());
    // A second look asks nobody.
    let asked = f.count("watch/providers");
    w.library.watching(&who, id, "GB", &s).await.unwrap();
    assert_eq!(f.count("watch/providers"), asked);

    // By its number: the same film here, and one that isn't.
    let film = |n: &str| TmdbTitle { show: false, id: n.into() };
    let got = w.library.watching_elsewhere(&who, film("11"), "", &s).await.unwrap();
    assert_eq!(got.here.unwrap().id, id);
    let got = w.library.watching_elsewhere(&who, film("99"), "", &s).await.unwrap();
    assert!(got.here.is_none() && got.offers.is_empty() && got.reason.is_some());
    assert!(w.library.watching_elsewhere(&who, film("11/../x"), "", &s).await.is_err());

    // Without a key there is a reason, not a failure; a title nobody matched says so.
    let (bare, _) = sources(&w, FixtureFetch::new(), Config { tmdb_key: None, ..config() });
    let got = w.library.watching(&who, id, "FR", &bare).await.unwrap();
    assert_eq!(got.reason, Some(NoOffers::NoKey));
    let unknown = add_film(&w, "Nobody Knows This.mkv").await;
    assert_eq!(w.library.watching(&who, unknown, "", &s).await.unwrap().reason, Some(NoOffers::NotMatched));
}

/// A library whose module is gone is listed with the module's name, from what is stored.
#[tokio::test]
async fn health_names_the_module_a_library_is_missing() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    w.db.write(move |tx| {
        tx.execute("UPDATE items SET identified_by = 'shelf' WHERE id = ?1", [id])?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    let q = HealthQuery { limit: 25, unscanned: vec![(1, None)], ..HealthQuery::default() };
    let r = w.library.health(q).await.unwrap();
    let missing = section(&r, "modules");
    assert_eq!(missing.count, 1);
    assert!(missing.rows[0].detail.contains("shelf"), "{missing:?}");
}

#[tokio::test]
async fn checking_local_artwork_again_makes_the_scans_choice_and_keeps_a_persons() {
    let w = world().await;
    let lamp = add_film(&w, "Lamp (2011)/Lamp (2011).mkv").await;
    let kite = add_film(&w, "Kite (2012)/Kite (2012).mkv").await;
    let at =
        |file: &str| w.media.join(file).components().collect::<std::path::PathBuf>().to_string_lossy().into_owned();
    for file in [
        "Lamp (2011)/poster.png",
        "Lamp (2011)/Lamp (2011)-poster.png",
        "Kite (2012)/poster.png",
        "Kite (2012)/Kite (2012)-poster.png",
    ] {
        std::fs::write(w.media.join(file), png()).unwrap();
    }
    let (older, chosen) = (at("Lamp (2011)/Lamp (2011)-poster.png"), at("Kite (2012)/Kite (2012)-poster.png"));
    w.db.write(move |tx| {
        let sql = "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, 'poster', ?2, ?3)";
        tx.execute(sql, wms_db::rusqlite::params![lamp, "beside", older])?;
        tx.execute(sql, wms_db::rusqlite::params![kite, "chosen", chosen])?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    assert_eq!(w.library.recheck_local_art(1, |_, _| true).await.unwrap(), 1);
    let posters: Vec<String> =
        w.db.read(move |c| {
            let mut q = c.prepare("SELECT location FROM item_pictures WHERE role = 'poster' ORDER BY item_id")?;
            let rows = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok::<_, wms_library::Error>(rows)
        })
        .await
        .unwrap();
    assert_eq!(posters[0], at("Lamp (2011)/poster.png"), "in a folder of one film the shared name comes first");
    assert_eq!(posters[1], at("Kite (2012)/Kite (2012)-poster.png"));
    assert_eq!(w.library.recheck_local_art(1, |_, _| true).await.unwrap(), 0);
}

/// Makes what the "no poster" setting says after a scan, as the server does.
struct Posters(Library, Sources);

impl wms_library::ScanHooks for Posters {
    async fn pictures(&self, library: i64, _items: Vec<i64>) {
        self.0.make_posters(library, &self.1, None).await.unwrap();
    }
}

fn picture(path: &Path, width: u32, height: u32) {
    image::RgbaImage::from_pixel(width, height, image::Rgba([30, 30, 200, 255])).save(path).unwrap();
}

#[tokio::test]
async fn the_next_scan_looks_again_at_posters_chosen_by_older_rules_once() {
    let w = world().await;
    let mut films = Vec::new();
    // A sheet of stills saved as a poster, one the owner chose by hand, and a proper poster.
    for (name, width, height) in [("Lamp (2011)", 48, 27), ("Kite (2012)", 48, 27), ("Moth (2013)", 8, 12)] {
        let dir = w.media.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::File::create(dir.join(format!("{name}.mkv"))).unwrap().set_len(6 << 20).unwrap();
        picture(&dir.join("poster.png"), width, height);
        films.push(dir.join("poster.png").to_string_lossy().into_owned());
    }
    let folders = vec![w.media.to_string_lossy().into_owned()];
    let draft = wms_core::LibraryDraft { name: "Films".into(), kind: wms_core::LibraryKind::Movies, folders };
    let library = w.core.create_library(draft).await.unwrap().id;
    let (mut s, _) = sources(&w, FixtureFetch::new(), config());
    s.settings.no_poster = wms_pictures::NoPoster::Title;
    let hooks = Posters(w.library.clone(), s);
    let scanner = wms_library::Scanner::new(w.library.clone(), hooks, wms_library::ScanConfig::default());
    let scan = async || {
        scanner.start(library, wms_library::ScanMode::Changes).await.unwrap();
        for _ in 0..1500 {
            if !scanner.running(library) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the scan never ended");
    };
    let posters = async || {
        w.db.read(|c| {
            let sql = "SELECT p.source, p.location FROM item_pictures p JOIN items i ON i.id = p.item_id
                       WHERE p.role = 'poster' ORDER BY i.title";
            let mut q = c.prepare(sql)?;
            let rows = q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            Ok::<_, wms_library::Error>(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap()
    };
    scan().await;
    // As an older build left it: the sheet kept as a poster, and nothing noted about the rules.
    let older = async |sheet: String, chosen: String| {
        w.db.write(move |tx| {
            for (title, source, location) in [("Lamp", "beside", sheet), ("Kite", "you", chosen)] {
                tx.execute(
                    "INSERT OR REPLACE INTO item_pictures (item_id, role, source, location)
                     SELECT id, 'poster', ?2, ?3 FROM items WHERE title = ?1",
                    wms_db::rusqlite::params![title, source, location],
                )?;
            }
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap()
    };
    older(films[0].clone(), films[1].clone()).await;
    w.db.write(|tx| Ok::<_, wms_library::Error>(tx.execute("DELETE FROM library_artwork_rules", [])?)).await.unwrap();
    scan().await;
    let now = posters().await;
    // By title: Kite, Lamp, Moth.
    assert_eq!(now[0], ("you".to_owned(), films[1].clone()), "a person's choice stays");
    assert_eq!(now[1].0, "made", "the sheet gave way to what a title without a poster gets");
    assert_eq!(now[2], ("beside".to_owned(), films[2].clone()), "a proper poster stays");
    // Done once: what is stored after that is left alone.
    older(films[0].clone(), films[1].clone()).await;
    scan().await;
    assert_eq!(posters().await[1], ("beside".to_owned(), films[0].clone()));
}

#[tokio::test]
async fn a_scan_never_replaces_a_chosen_or_locked_picture() {
    let w = world().await;
    // A hand-chosen poster, a locked one, and one the scan is free to change.
    let names = ["Kite (2012)", "Lamp (2011)", "Moth (2013)"];
    for name in names {
        let dir = w.media.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::File::create(dir.join(format!("{name}.mkv"))).unwrap().set_len(6 << 20).unwrap();
        picture(&dir.join(format!("{name}-poster.png")), 8, 12);
    }
    let folders = vec![w.media.to_string_lossy().into_owned()];
    let draft = wms_core::LibraryDraft { name: "Films".into(), kind: wms_core::LibraryKind::Movies, folders };
    let library = w.core.create_library(draft).await.unwrap().id;
    let scanner =
        wms_library::Scanner::new(w.library.clone(), wms_library::NoHooks, wms_library::ScanConfig::default());
    let scan = async |mode: wms_library::ScanMode| {
        scanner.start(library, mode).await.unwrap();
        for _ in 0..1500 {
            if !scanner.running(library) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the scan never ended");
    };
    scan(wms_library::ScanMode::Changes).await;
    let chosen = w.dir.path().join("chosen.png").to_string_lossy().into_owned();
    picture(Path::new(&chosen), 8, 12);
    let mine = chosen.clone();
    w.db.write(move |tx| {
        tx.execute(
            "UPDATE item_pictures SET source = 'you', location = ?1
             WHERE role = 'poster' AND item_id = (SELECT id FROM items WHERE title = 'Kite')",
            [mine],
        )?;
        tx.execute("UPDATE items SET locks = json_array('poster') WHERE title = 'Lamp'", [])?;
        Ok::<_, wms_library::Error>(())
    })
    .await
    .unwrap();
    // A file the rules like better turns up beside each.
    for name in names {
        picture(&w.media.join(name).join("poster.png"), 8, 12);
    }
    for mode in [wms_library::ScanMode::Changes, wms_library::ScanMode::Full] {
        scan(mode).await;
    }
    let posters: Vec<String> =
        w.db.read(|c| {
            let mut q = c.prepare(
                "SELECT p.location FROM item_pictures p JOIN items i ON i.id = p.item_id
                 WHERE p.role = 'poster' ORDER BY i.title",
            )?;
            let rows = q.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok::<_, wms_library::Error>(rows)
        })
        .await
        .unwrap();
    let beside = |name: &str, file: &str| w.media.join(name).join(file).to_string_lossy().into_owned();
    assert_eq!(posters[0], chosen, "chosen by hand");
    assert_eq!(posters[1], beside("Lamp (2011)", "Lamp (2011)-poster.png"), "locked");
    assert_eq!(posters[2], beside("Moth (2013)", "poster.png"), "free to change");
}

/// Describes what a scan hands over, as the server does.
struct Describes(Library, Sources);

impl wms_library::ScanHooks for Describes {
    async fn describe(&self, library: i64, items: Vec<i64>, full: bool) {
        self.0.describe_items(library, &items, full, &self.1).await.unwrap();
    }
}

/// A drawn contact sheet: columns by rows of different shapes, parted by white lines.
fn sheet(path: &Path, across: u32, down: u32, (w, h): (u32, u32)) {
    let line = 4;
    let size = (across * w + (across + 1) * line, down * h + (down + 1) * line);
    let img = image::GrayImage::from_fn(size.0, size.1, |x, y| {
        let (col, row) = (x / (w + line), y / (h + line));
        let (cx, cy) = (x % (w + line), y % (h + line));
        if cx < line || cy < line {
            return image::Luma([255]);
        }
        let shape = ((cx / (7 + col * 3)) + (cy / (5 + row))) % 3;
        image::Luma([(20 + shape * 70 + (col * 13 + row * 29) % 50) as u8])
    });
    img.save(path).unwrap();
}

#[tokio::test]
async fn the_next_scan_takes_a_sheet_of_scenes_off_an_unchanged_title_and_gives_it_the_services_pictures() {
    let w = world().await;
    let dir = w.media.join("The Paper Lantern (2011)");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::File::create(dir.join("The Paper Lantern (2011).mkv")).unwrap().set_len(6 << 20).unwrap();
    let folders = vec![w.media.to_string_lossy().into_owned()];
    let draft = wms_core::LibraryDraft { name: "Films".into(), kind: wms_core::LibraryKind::Movies, folders };
    let library = w.core.create_library(draft).await.unwrap().id;
    let (s, _) = sources(&w, with_second(lantern_fetch()), config());
    let hooks = Describes(w.library.clone(), s.clone());
    let scanner = wms_library::Scanner::new(w.library.clone(), hooks, wms_library::ScanConfig::default());
    let scan = async || {
        scanner.start(library, wms_library::ScanMode::Changes).await.unwrap();
        for _ in 0..1500 {
            if !scanner.running(library) {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("the scan never ended");
    };
    let pictures = async || {
        w.db.read(|c| {
            let sql = "SELECT role, source, location FROM item_pictures WHERE role IN ('poster', 'backdrop')
                       ORDER BY role DESC";
            let mut q = c.prepare(sql)?;
            let rows =
                q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?;
            Ok::<_, wms_library::Error>(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .await
        .unwrap()
    };
    scan().await;
    let from_service = pictures().await;
    assert_eq!(from_service.len(), 2);
    assert!(from_service.iter().all(|p| p.2.starts_with("cache:")), "{from_service:?}");
    let id: i64 =
        w.db.read(|c| Ok::<_, wms_library::Error>(c.query_row("SELECT id FROM items", [], |r| r.get(0))?))
            .await
            .unwrap();

    // Sheets as an older build left them: a poster and a backdrop, listed as described titles have them. The poster's
    // name is none the scan looks for by itself.
    sheet(&dir.join("art.png"), 3, 6, (128, 96));
    sheet(&dir.join("backdrop.png"), 6, 3, (160, 96));
    let art = dir.join("art.png").to_string_lossy().into_owned();
    let back = dir.join("backdrop.png").to_string_lossy().into_owned();
    let older = async |source: &'static str| {
        let (art, back) = (art.clone(), back.clone());
        w.db.write(move |tx| {
            for (role, location) in [("poster", art), ("backdrop", back)] {
                tx.execute(
                    "INSERT OR REPLACE INTO item_pictures (item_id, role, source, location) VALUES (?1, ?2, ?3, ?4)",
                    wms_db::rusqlite::params![id, role, source, location],
                )?;
            }
            tx.execute("UPDATE items SET sources = json_set(sources, '$.poster', ?1, '$.backdrop', ?1)", [source])?;
            tx.execute("DELETE FROM library_artwork_rules", [])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap()
    };
    older("local").await;
    scan().await;
    assert_eq!(pictures().await, from_service, "the service's pictures are back");

    // A match a person chose gets its picture back too, and stays theirs.
    w.library.match_apply(id, Source::Tmdb, "11", None, Some(1), &s).await.unwrap();
    older("local").await;
    scan().await;
    let now = pictures().await;
    assert!(now.len() == 2 && now.iter().all(|p| p.2.starts_with("cache:")), "{now:?}");
    assert_eq!(provider(&w, id).await, (Some("11".into()), "manual".into()));

    // A picture an administrator chose is never touched.
    older("you").await;
    scan().await;
    assert_eq!(pictures().await, [("poster".into(), "you".into(), art), ("backdrop".into(), "you".into(), back)]);
}

/// A scan that describes and makes posters, as the server does, with whatever keys and FFmpeg it is given.
struct Served(Library, Sources, Option<wms_library::Ffmpeg>);

impl wms_library::ScanHooks for Served {
    async fn describe(&self, library: i64, items: Vec<i64>, full: bool) {
        self.0.describe_items(library, &items, full, &self.1).await.unwrap();
    }
    async fn pictures(&self, library: i64, _items: Vec<i64>) {
        self.0.make_posters(library, &self.1, self.2.clone()).await.unwrap();
    }
}

async fn poster_of(w: &World) -> (String, String) {
    w.db.read(|c| {
        let sql = "SELECT source, location FROM item_pictures WHERE role = 'poster'";
        Ok::<_, wms_library::Error>(c.query_row(sql, [], |r| Ok((r.get(0)?, r.get(1)?)))?)
    })
    .await
    .unwrap()
}

async fn scanned(scanner: &wms_library::Scanner, library: i64) {
    scanner.start(library, wms_library::ScanMode::Changes).await.unwrap();
    for _ in 0..1500 {
        if !scanner.running(library) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the scan never ended");
}

/// A frame nobody should be shown: nearly black, with bars.
fn dark_ffmpeg() -> wms_library::Ffmpeg {
    Arc::new(|args: &[String]| {
        let img = image::RgbImage::from_pixel(320, 180, image::Rgb([9, 9, 9]));
        img.save(args.last().ok_or("no output")?).map_err(|e| e.to_string())
    })
}

#[tokio::test]
async fn a_bad_frame_is_replaced_by_the_next_scan_and_the_wide_picture_stands_in() {
    let w = world().await;
    let dir = w.media.join("Night Crossing (2001)");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::File::create(dir.join("Night Crossing (2001).mkv")).unwrap().set_len(6 << 20).unwrap();
    let wide = image::RgbImage::from_fn(640, 360, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, 120]));
    wide.save(dir.join("backdrop.png")).unwrap();
    let folders = vec![w.media.to_string_lossy().into_owned()];
    let draft = wms_core::LibraryDraft { name: "Films".into(), kind: wms_core::LibraryKind::Movies, folders };
    let library = w.core.create_library(draft).await.unwrap().id;
    let (s, _) = sources(&w, FixtureFetch::new(), Config { tmdb_key: None, ..config() });
    let hooks = Served(w.library.clone(), s.clone(), Some(dark_ffmpeg()));
    let scanner = wms_library::Scanner::new(w.library.clone(), hooks, wms_library::ScanConfig::default());
    scanned(&scanner, library).await;
    let (source, made) = poster_of(&w).await;
    assert_eq!(source, "made", "every frame is dark, so the wide picture stands in");
    let at = s.images.path_of(made.trim_start_matches("cache:")).unwrap();
    assert_eq!(image::image_dimensions(at).unwrap(), (1000, 1500));
    let report =
        w.library.health(HealthQuery { limit: 25, no_film_key: true, ..HealthQuery::default() }).await.unwrap();
    let artwork = section(&report, "artwork");
    assert!(artwork.rows[0].detail.contains("The Movie Database"), "{artwork:?}");

    // As an older build left it: one dark frame as the poster.
    let older = async |source: &'static str| {
        w.db.write(move |tx| {
            tx.execute(
                "UPDATE item_pictures SET source = ?1, location = 'cache:thumb-0123456789.jpg' WHERE role = 'poster'",
                [source],
            )?;
            tx.execute("DELETE FROM library_artwork_rules", [])?;
            Ok::<_, wms_library::Error>(())
        })
        .await
        .unwrap()
    };
    older("frame").await;
    scanned(&scanner, library).await;
    assert_eq!(poster_of(&w).await, ("made".into(), made));
    // A person's choice stays.
    older("you").await;
    scanned(&scanner, library).await;
    assert_eq!(poster_of(&w).await.0, "you");
}

#[tokio::test]
async fn a_key_added_later_gets_a_matched_film_its_poster_on_the_next_scan() {
    let w = world().await;
    let dir = w.media.join("The Paper Lantern (2011)");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::File::create(dir.join("The Paper Lantern (2011).mkv")).unwrap().set_len(6 << 20).unwrap();
    let folders = vec![w.media.to_string_lossy().into_owned()];
    let draft = wms_core::LibraryDraft { name: "Films".into(), kind: wms_core::LibraryKind::Movies, folders };
    let library = w.core.create_library(draft).await.unwrap().id;
    let (bare, _) = sources(&w, FixtureFetch::new(), Config { tmdb_key: None, ..config() });
    let hooks = Served(w.library.clone(), bare, Some(fake_ffmpeg()));
    let scanner = wms_library::Scanner::new(w.library.clone(), hooks, wms_library::ScanConfig::default());
    scanned(&scanner, library).await;
    assert_eq!(poster_of(&w).await.0, "frame");

    let change = wms_core::SettingsChange { tmdb_key: Some("tmdbsecretkey".into()), ..Default::default() };
    w.core.change_settings(change).await.unwrap();
    let (keyed, _) = sources(&w, lantern_fetch(), config());
    let hooks = Served(w.library.clone(), keyed, Some(fake_ffmpeg()));
    let scanner = wms_library::Scanner::new(w.library.clone(), hooks, wms_library::ScanConfig::default());
    scanned(&scanner, library).await;
    let (source, location) = poster_of(&w).await;
    assert!(source != "frame" && source != "made" && location.starts_with("cache:"), "{source} {location}");
}

/// A made-up article's box, as it once got into a description.
const RAW_TEXT: &str = "{{Infobox film | name = The Paper Lantern | image = {{small|{{a}}}} }} A film.";

#[tokio::test]
async fn a_stored_description_with_wiki_code_is_asked_for_again() {
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    w.db.write(move |tx| {
        Ok::<_, wms_library::Error>(tx.execute("UPDATE items SET overview = ?2 WHERE id = ?1", (id, RAW_TEXT))?)
    })
    .await
    .unwrap();
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!(fields(&w, id).await["overview"], "A lamp.");
}

// The names a service has in other languages are found by search, and go into a file the server makes.
#[tokio::test]
async fn a_services_names_in_other_languages_are_found_and_go_into_a_file_that_is_made() {
    use wms_library::{ConvertOptions, InfoTarget, StopFlag};
    let w = world().await;
    let id = add_film(&w, "The Paper Lantern (2011).mkv").await;
    let mine = add_film(&w, "sub/Paper Lantern Returns (2015) {tmdb-12}.mkv").await;
    let mut film = lantern();
    film["original_language"] = "ja".into();
    film["original_title"] = "紙のあかり".into();
    film["translations"] = json!({"translations": [
        {"iso_639_1": "de", "iso_3166_1": "DE", "data": {"title": "Die Papierlaterne"}},
        {"iso_639_1": "fr", "iso_3166_1": "FR", "data": {"title": "La \u{202E}lanterne"}}]});
    let mut second = film.clone();
    second["id"] = 12.into();
    second["title"] = "Paper Lantern Returns".into();
    second["release_date"] = "2015-01-01".into();
    let fetch = FixtureFetch::new()
        .json("/search/movie", lantern_search())
        .json("/search/tv", json!({"results": []}))
        .json("/movie/11", film)
        .json("/movie/12", second)
        .bytes("/w500/p.jpg", png())
        .bytes("/w1280/b.jpg", png());
    let (s, _) = sources(&w, fetch, config());
    w.library.describe_items(1, &[id, mine], false, &s).await.unwrap();
    assert_eq!(fields(&w, id).await["title"], "The Paper Lantern", "the name shown stays");
    let found = async |word: &str| {
        let q = wms_library::Browse { search: Some(word.into()), limit: 10, ..Default::default() };
        w.library.browse(&w.owner, q).await.unwrap().items.iter().map(|i| i.id).collect::<Vec<_>>()
    };
    assert_eq!(found("papierlaterne").await.len(), 2);
    assert_eq!(found("紙のあかり").await.len(), 2);

    // One a person named themself.
    let typed = BTreeMap::from([("title".to_string(), "Our lamp film".to_string())]);
    w.library.edit_item(mine, typed, true, None).await.unwrap();
    for at in ["The Paper Lantern (2011).nfo", "sub/Paper Lantern Returns (2015) {tmdb-12}.nfo"] {
        std::fs::write(w.media.join(at), "<movie><title>The Paper Lantern</title><plot>A lamp.</plot></movie>")
            .unwrap();
    }
    let o = ConvertOptions {
        beside: true,
        tool_version: "1".into(),
        at: "2026-12-29T10:00:00Z".into(),
        ..Default::default()
    };
    let told = |_: usize, _: usize, _: &str| {};
    let rep = w.library.gather_info(&[1], &o, &StopFlag::default(), &told).await.unwrap();
    assert_eq!((rep.titles_converted, rep.failed), (2, 0), "{rep:?}");
    let made = w.library.info_load(InfoTarget::Item(id)).await.unwrap().archive.unwrap();
    assert_eq!(made.doc.report.problems, vec![]);
    assert_eq!(made.doc.manifest["language"], "en");
    assert_eq!(
        made.doc.manifest["translations"],
        json!({"de": {"details": {"title": "Die Papierlaterne"}}, "fr": {"details": {"title": "La lanterne"}},
               "ja": {"details": {"title": "紙のあかり"}}})
    );
    let own = w.library.info_load(InfoTarget::Item(mine)).await.unwrap().archive.unwrap();
    assert!(!own.doc.manifest.contains_key("translations"), "a title someone named isn't given other names");

    // Matched with nothing any more, and its file gone: the names go too.
    w.library.info_forget(InfoTarget::Item(id), true, true).await.unwrap();
    assert!(found("papierlaterne").await.contains(&id), "still what its service calls it");
    w.library.match_remove(id, None).await.unwrap();
    assert!(!found("papierlaterne").await.contains(&id));
}
