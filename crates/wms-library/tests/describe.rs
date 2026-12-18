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
use wms_library::{ForgetWhat, HealthQuery, StopFlag};
use wms_metadata::config::{Config, Pacing, Secret};
use wms_metadata::{FixtureFetch, Source};
use wms_pictures::ImageCache;

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

pub struct World {
    pub dir: tempfile::TempDir,
    pub db: Db,
    pub library: Library,
    pub media: PathBuf,
}

pub async fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::open(&dir.path().join("data")).unwrap();
    let core = Core::new(db.clone()).await.unwrap();
    core.create_first_account("Owner", "a long password here".into(), "test".into(), None, HERE).await.unwrap();
    let library = Library::start(db.clone(), core).await.unwrap();
    let media = dir.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    World { dir, db, library, media }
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
    let meta = Arc::new(wms_metadata::Sources::new(cfg, f.clone()));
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
    std::fs::write(&path, b"x").unwrap();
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
    w.library.match_apply(id, Source::Tmdb, "12", None, None, &s).await.unwrap();
    assert_eq!(provider(&w, id).await, (Some("12".into()), "manual".into()));
    w.library.refresh_item(id, None, &s).await.unwrap();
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
    w.library.refresh_item(id, None, &s).await.unwrap();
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
    let (s, _) = sources(&w, lantern_fetch(), config());
    w.library.describe_items(1, &[id], false, &s).await.unwrap();
    w.library.match_remove(id, None).await.unwrap();
    assert_eq!(provider(&w, id).await, (None, "none".into()));
    assert_eq!(fields(&w, id).await["overview"], "");
    let rep = w.library.describe_items(1, &[id], false, &s).await.unwrap();
    assert_eq!(rep.matched, 0);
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
