// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Tests of the sources against recorded answers (invented titles; no network).

use std::sync::Arc;

use serde_json::json;

use crate::config::{Config, Pacing, Secret};
use crate::fetch::{FixtureFetch, Method, Response};
use crate::listings::{LISTINGS_VERSION, ListingsError, validate_request};
use crate::logos::{LogoConsent, LogoKind};
use crate::merge::TitleKind;
use crate::model::{Kind, LibType, Source};
use crate::sources::{SearchQuery, Sources};

fn cfg() -> Config {
    Config { tmdb_key: Some(Secret::new("tmdbsecretkey")), pacing: Pacing::off(), ..Default::default() }
}

fn sources(c: Config, f: FixtureFetch) -> (Sources, Arc<FixtureFetch>) {
    let f = Arc::new(f);
    (Sources::new(c, f.clone()), f)
}

fn run<T>(f: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread().enable_time().build().expect("runtime").block_on(f)
}

fn movie_search() -> serde_json::Value {
    json!({"results":[
        {"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01", "vote_average": 7.5, "overview": "A lamp.", "poster_path": "/a.jpg"},
        {"id": 12, "title": "Paper Lantern Returns", "release_date": "2015-01-01", "vote_average": 0, "overview": "", "poster_path": null}
    ]})
}

// LIB-036, LIB-039, LIB-040: search orders, scores and says why; sources are asked together.
#[test]
fn a_search_scores_best_first_and_says_why() {
    let f = FixtureFetch::new().json("/search/movie", movie_search()).json("/search/tv", json!({"results": []}));
    let mut c = cfg();
    c.tvmaze_on = false;
    let (s, _) = sources(c, f);
    let res = run(s.search(&SearchQuery::auto(TitleKind::Film, LibType::Movies, "The Paper Lantern", Some(2011))));
    assert_eq!(res.results[0].id, "11");
    assert!(res.results[0].score >= 85 && res.results[0].score > res.results[1].score);
    assert!(!res.results[0].reasons.is_empty());
    assert_eq!(res.sources, vec!["TMDB", "TMDB"]);
}

// LIB-032: sources and their order.
#[test]
fn sources_are_asked_in_order() {
    let mut c = cfg();
    c.tvdb = Some((Secret::new("k"), Secret::new("")));
    let (s, _) = sources(c, FixtureFetch::new());
    assert_eq!(
        s.source_labels(TitleKind::Film, LibType::Anime, "anime"),
        ["TMDB", "TMDB", "TheTVDB", "TVmaze", "AniList"]
    );
    let mut c = Config { pacing: Pacing::off(), ..Default::default() };
    c.tvmaze_on = false;
    let (s, _) = sources(c, FixtureFetch::new());
    assert_eq!(s.source_labels(TitleKind::Film, LibType::Movies, "movies"), ["Wikidata"]);
    assert!(s.source_labels(TitleKind::Show, LibType::Shows, "shows").is_empty());
}

// LIB-040: a source that fails is a warning, not an empty answer.
#[test]
fn a_failing_source_is_a_warning() {
    let f = FixtureFetch::new().status("/search/movie", 500, "boom").json("/search/tv", json!({"results": []}));
    let mut c = cfg();
    c.tvmaze_on = false;
    let (s, _) = sources(c, f);
    let res = run(s.search(&SearchQuery::typed(TitleKind::Film, LibType::Movies, "Anything", None)));
    assert!(res.results.is_empty());
    assert_eq!(res.warnings, vec!["TMDB couldn't answer just now."]);
    assert!(crate::sources::pick_suggestions(&res).is_err());
}

// Descriptions and posters in another language lie over the English ones; what is missing stays English.
#[test]
fn another_language_lies_over_the_english() {
    let english = json!({"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01", "overview": "A lamp.",
        "tagline": "Light.", "poster_path": "/a.jpg"});
    let german = json!({"overview": "Eine Lampe.", "tagline": "",
        "images": {"posters": [{"iso_639_1": "de", "file_path": "/de.jpg"}]}});
    let f = FixtureFetch::new().json("language=de", german).json("/movie/11", english.clone());
    let mut c = cfg();
    c.language = "de".into();
    let (s, _) = sources(c, f);
    let d = run(s.details(&Source::Tmdb, "11")).expect("details");
    assert_eq!(
        (d.title.as_str(), d.overview.as_str(), d.tagline.as_str()),
        ("The Paper Lantern", "Eine Lampe.", "Light.")
    );
    assert!(d.poster.ends_with("/de.jpg") && d.posters[0] == d.poster);
    let mut c = cfg();
    c.language = "en".into();
    let (s, f) = sources(c, FixtureFetch::new().json("/movie/11", english));
    assert_eq!(run(s.details(&Source::Tmdb, "11")).expect("details").overview, "A lamp.");
    assert_eq!(f.requests().len(), 1);
}

#[test]
fn a_numbered_stand_in_is_not_an_episode_name() {
    use crate::language::placeholder;
    assert!(placeholder("Folge 3", 3, "The Lamp") && !placeholder("Die Lampe", 3, "The Lamp"));
    assert!(!placeholder("Teil 3", 3, "Part 3"));
}

// LIB-041: an exact id finds exactly that.
#[test]
fn an_exact_id_scores_a_hundred() {
    let f = FixtureFetch::new().json(
        "/movie/11",
        json!({"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01", "overview": "A lamp."}),
    );
    let (s, _) = sources(cfg(), f);
    let res = run(s.search(&SearchQuery::typed(TitleKind::Film, LibType::Movies, "tmdb:11", None)));
    assert!(res.exact);
    assert_eq!(res.results[0].score, 100);
    let none = run(s.search(&SearchQuery::typed(TitleKind::Film, LibType::Movies, "tmdb:999", None)));
    assert_eq!(none.warnings, vec!["Nothing has that id."]);
}

// LIB-041: an IMDb id is found through TMDB.
#[test]
fn an_imdb_id_is_found_through_tmdb() {
    let f = FixtureFetch::new().json("/find/tt0000001", json!({"movie_results":[{"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01"}], "tv_results": []}));
    let (s, _) = sources(cfg(), f);
    let res = run(s.search(&SearchQuery::typed(
        TitleKind::Film,
        LibType::Movies,
        "https://www.imdb.com/title/tt0000001/",
        None,
    )));
    assert_eq!(res.results[0].source, Source::Tmdb);
}

// LIB-035, LIB-042: a film's details, certificate by country, credits, images, collection.
#[test]
fn tmdb_film_details_are_read_in_full() {
    let movie = json!({"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01", "overview": "A lamp.", "tagline": "Lit.", "vote_average": 7.25, "runtime": 98,
        "poster_path": "/p.jpg", "backdrop_path": "/b.jpg", "genres": [{"name": "Drama"}], "production_companies": [{"name": "Small Pictures"}],
        "belongs_to_collection": {"name": "Lantern Collection"},
        "release_dates": {"results": [{"iso_3166_1": "GB", "release_dates": [{"certification": "12A"}]}, {"iso_3166_1": "US", "release_dates": [{"certification": "PG-13"}]}]},
        "credits": {"cast": [{"id": 5, "name": "Ada Example", "character": "Mara", "order": 0, "profile_path": "/f.jpg"}], "crew": [{"id": 6, "name": "Ben Sample", "job": "Director", "department": "Directing"}]},
        "images": {"posters": [{"file_path": "/p1.jpg"}, {"file_path": "/p2.jpg"}], "backdrops": [{"file_path": "/b1.jpg"}], "logos": [{"file_path": "/l.png"}]}});
    let f = FixtureFetch::new().json("/movie/11", movie);
    let mut c = cfg();
    c.rating_country = "GB".into();
    let (s, _) = sources(c, f);
    let d = run(s.details(&Source::Tmdb, "11")).expect("details");
    assert_eq!(
        (d.title.as_str(), d.year, d.runtime_min, d.content_rating.as_str()),
        ("The Paper Lantern", Some(2011), 98, "12A")
    );
    assert_eq!(d.director, "Ben Sample");
    assert_eq!(d.series, "Lantern Collection");
    assert_eq!(d.posters.len(), 2);
    assert!(d.poster.ends_with("w500/p.jpg") && d.backdrop.ends_with("w1280/b.jpg"));
    assert!(!d.logo.is_empty());
    assert_eq!(d.credits.len(), 2);
    assert!(d.credits[0].photo.contains("w185"));
    assert!(d.credits_read);
}

// Keys: never in an error, bearer tokens go in a header.
#[test]
fn keys_stay_out_of_errors_and_tokens_go_in_a_header() {
    let (s, f) = sources(cfg(), FixtureFetch::new().status("/movie/1", 401, "bad key tmdbsecretkey"));
    let e = run(s.details(&Source::Tmdb, "1")).unwrap_err().to_string();
    assert!(!e.contains("tmdbsecretkey"), "{e}");
    assert!(f.requests()[0].url.contains("api_key="));
    let mut c = cfg();
    c.tmdb_key = Some(Secret::new("eyJlongtoken"));
    let (s, f) = sources(c, FixtureFetch::new().json("/configuration", json!({})));
    run(s.check_tmdb()).expect("ok");
    let r = &f.requests()[0];
    assert!(
        !r.url.contains("eyJ") && r.headers.iter().any(|(k, v)| k == "Authorization" && v.starts_with("Bearer eyJ"))
    );
}

// LIB-033: shows from TMDB, with episodes.
#[test]
fn tmdb_shows_and_their_episodes() {
    let show = json!({"id": 21, "name": "Harbour Nights", "first_air_date": "2019-03-01", "status": "Returning Series", "networks": [{"name": "Coast TV"}], "created_by": [{"id": 9, "name": "Cy Maker"}],
        "content_ratings": {"results": [{"iso_3166_1": "US", "rating": "TV-14"}]}, "seasons": [{"season_number": 1, "poster_path": "/s1.jpg"}],
        "aggregate_credits": {"cast": [{"id": 3, "name": "Dee Player", "roles": [{"character": "Skipper"}, {"character": "Twin"}], "order": 0}]}});
    let f = FixtureFetch::new()
        .json("/tv/21/season/1", json!({"episodes": [{"id": 1, "episode_number": 1, "name": "Landfall", "air_date": "2019-03-01", "runtime": 44, "guest_stars": [{"id": 4, "name": "Gus Test", "character": "Pilot"}]}]}))
        .json("/tv/21", show);
    let (s, _) = sources(cfg(), f);
    let d = run(s.details(&Source::TmdbTv, "21")).expect("show");
    assert_eq!((d.status.as_str(), d.network.as_str(), d.content_rating.as_str()), ("Continuing", "Coast TV", "TV-14"));
    assert_eq!(d.credits.iter().filter(|c| c.role == crate::model::Role::Cast).count(), 2);
    assert!(d.credits.iter().any(|c| c.job == "Creator"));
    assert!(d.season_posters[&1].contains("w500/s1.jpg"));
    let eps = run(s.episodes(&Source::TmdbTv, "21")).expect("episodes");
    assert_eq!(eps[&(1, 1)].title, "Landfall");
    assert_eq!(eps[&(1, 1)].credits[0].role, crate::model::Role::Guest);
}

fn tvdb_fixture() -> FixtureFetch {
    FixtureFetch::new()
        .reply(Some(Method::Post), "/login", |_| Ok(Response::ok(json!({"data": {"token": "tok"}}).to_string())))
        .json("/search", json!({"data": [{"tvdb_id": "2", "name": "Other Show", "year": "2001"}, {"tvdb_id": "1", "name": "Harbour Nights", "year": "2019"}]}))
        .json("/series/1/translations/eng", json!({"data": {"name": "Harbour Nights", "overview": "English plot."}}))
        .json("/series/2/translations/eng", json!({"data": {}}))
        .json("/series/1/episodes/default/eng", json!({"data": {"episodes": [{"id": 7, "seasonNumber": 1, "number": 2, "name": "Tide", "aired": "2019-03-08", "runtime": 43}]}, "links": {"next": null}}))
        .json("/series/1/extended", json!({"data": {"name": "Nuit", "overview": "Plot.", "year": "2019", "image": "https://x/poster.jpg", "status": {"name": "Continuing"},
            "originalNetwork": {"name": "Coast TV"}, "airsTime": "21:00", "airsDays": {"monday": true, "tuesday": false},
            "contentRatings": [{"country": "usa", "name": "TV-14"}], "genres": [{"name": "Drama"}],
            "seasons": [{"id": 50, "number": 1, "type": {"type": "official"}, "image": "https://x/s1.jpg"}],
            "artworks": [{"type": 2, "image": "https://x/lowposter.jpg", "score": 1, "language": "fra"}, {"type": 2, "image": "https://x/best.jpg", "score": 5, "language": "eng"}, {"type": 3, "image": "https://x/bg.jpg", "score": 2}, {"type": 23, "image": "https://x/logo.png"}, {"type": 1, "image": "https://x/banner.jpg"}],
            "characters": [{"peopleType": "Actor", "personName": "Dee Player", "name": "Skipper", "peopleId": 3, "sort": 1}, {"peopleType": "Guest Star", "personName": "Gus Test", "name": "Pilot", "peopleId": 4, "episodeId": 7}, {"peopleType": "Director", "personName": "Ben Sample", "peopleId": 6}]}}))
        .json("/series/2/extended", json!({"data": {"name": "Other Show", "year": "2001"}}))
}

// LIB-033: TheTVDB logs in once, sorts same-name and same-year first, reads artwork and people.
#[test]
fn tvdb_series_search_details_and_episodes() {
    let mut c = cfg();
    c.tvdb = Some((Secret::new("tvdbsecret"), Secret::new("")));
    let (s, f) = sources(c, tvdb_fixture());
    let found = run(s.search(&SearchQuery::auto(TitleKind::Show, LibType::Shows, "Harbour Nights", Some(2019))));
    let tvdb: Vec<_> = found.results.iter().filter(|r| r.source == Source::Tvdb).collect();
    assert_eq!(tvdb[0].id, "1");
    let d = run(s.details(&Source::Tvdb, "1")).expect("series");
    assert_eq!((d.title.as_str(), d.overview.as_str()), ("Harbour Nights", "English plot."));
    assert_eq!(
        (d.poster.as_str(), d.network.as_str(), d.air_days.clone()),
        ("https://x/best.jpg", "Coast TV", vec!["monday".to_string()])
    );
    assert_eq!(
        (d.backdrop.as_str(), d.logo.as_str(), d.banner.as_str()),
        ("https://x/bg.jpg", "https://x/logo.png", "https://x/banner.jpg")
    );
    assert_eq!(d.season_posters[&1], "https://x/s1.jpg");
    assert_eq!(d.content_rating, "TV-14");
    assert_eq!(d.credits.len(), 2); // the actor and the director; the guest belongs to an episode
    assert_eq!(d.episode_credits.as_ref().expect("map")["7"][0].name, "Gus Test");
    let eps = run(s.episodes(&Source::Tvdb, "1")).expect("episodes");
    assert_eq!(eps[&(1, 2)].title, "Tide");
    assert_eq!(f.count("/login"), 1, "one login for the whole session");
}

// TheTVDB: an expired token logs in again once.
#[test]
fn tvdb_logs_in_again_on_401() {
    let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n2 = n.clone();
    let f = FixtureFetch::new()
        .reply(Some(Method::Post), "/login", |_| Ok(Response::ok(json!({"data": {"token": "t"}}).to_string())))
        .reply(None, "/series/1/extended", move |_| {
            if n2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                Ok(Response { status: 401, headers: vec![], body: vec![] })
            } else {
                Ok(Response::ok(json!({"data": {"name": "Harbour Nights"}}).to_string()))
            }
        });
    let mut c = cfg();
    c.tvdb = Some((Secret::new("k"), Secret::new("")));
    let (s, f) = sources(c, f);
    assert!(run(s.details(&Source::Tvdb, "1")).is_ok());
    assert_eq!(f.count("/login"), 2);
}

// LIB-033, LIB-122: TVmaze with credits, specials as season 0, a 429 retried.
#[test]
fn tvmaze_series_episodes_and_patience() {
    let n = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let n2 = n.clone();
    let f = FixtureFetch::new()
        .json("/shows/3/images", json!([{"type": "poster", "resolutions": {"original": {"url": "https://m/p.jpg"}}}, {"type": "background", "main": true, "resolutions": {"original": {"url": "https://m/bg.jpg"}}}]))
        .json("/shows/3/seasons", json!([{"number": 1, "image": {"original": "https://m/s1.jpg"}}]))
        .json("/shows/3/episodes", json!([{"id": 1, "season": 1, "number": 1, "name": "One", "summary": "<p>Plot <b>here</b>.</p>"}, {"id": 2, "season": 1, "number": null, "name": "A Special"}]))
        .reply(None, "/shows/3?", move |_| {
            if n2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                Ok(Response { status: 429, headers: vec![("retry-after".into(), "0".into())], body: vec![] })
            } else {
                Ok(Response::ok(json!({"id": 3, "name": "Harbour Nights", "premiered": "2019-03-01", "summary": "<p>A show.</p>", "status": "Running", "network": {"name": "Coast TV"},
                    "schedule": {"days": ["Monday"], "time": "21:00"}, "rating": {"average": 8.1},
                    "_embedded": {"cast": [{"person": {"id": 8, "name": "Dee Player", "image": {"medium": "https://m/f.jpg"}}, "character": {"name": "Skipper"}}], "crew": [{"type": "Creator", "person": {"id": 9, "name": "Cy Maker"}}]}}).to_string()))
            }
        });
    let (s, f) = sources(cfg(), f);
    let d = run(s.details(&Source::Tvmaze, "3")).expect("show");
    assert_eq!((d.overview.as_str(), d.status.as_str(), d.air_time.as_str()), ("A show.", "Continuing", "21:00"));
    assert_eq!((d.backdrop.as_str(), d.season_posters[&1].as_str()), ("https://m/bg.jpg", "https://m/s1.jpg"));
    assert_eq!(d.credits.len(), 2);
    assert!(f.count("/shows/3?") >= 2);
    let eps = run(s.episodes(&Source::Tvmaze, "3")).expect("episodes");
    assert_eq!(eps[&(1, 1)].overview, "Plot here.");
    assert_eq!(eps[&(0, 1)].title, "A Special");
}

// LIB-033, LIB-133: AniList titles by language, adult becomes 18.
#[test]
fn anilist_titles_and_the_adult_flag() {
    let media = |adult: bool| {
        json!({"data": {"Media": {"id": 5, "title": {"romaji": "Hoshi no Tou", "english": "Star Tower", "native": "x"}, "description": "A tower.<br>More.", "startDate": {"year": 2020},
        "genres": ["Fantasy"], "averageScore": 82, "status": "RELEASING", "isAdult": adult, "coverImage": {"extraLarge": "https://a/c.jpg"}, "bannerImage": "https://a/b.jpg", "studios": {"nodes": [{"name": "Lamp Studio"}]}}}})
    };
    let (s, _) = sources(cfg(), FixtureFetch::new().json("graphql", media(false)));
    let d = run(s.details(&Source::Anilist, "5")).expect("anime");
    assert_eq!(
        (d.title.as_str(), d.status.as_str(), d.rating, d.content_rating.as_str(), d.network.as_str()),
        ("Star Tower", "Continuing", Some(8.2), "", "Lamp Studio")
    );
    assert_eq!(d.genres[0], "Anime");
    let mut c = cfg();
    c.anime_titles = crate::config::TitleLang::Romaji;
    let (s, _) = sources(c, FixtureFetch::new().json("graphql", media(true)));
    let d = run(s.details(&Source::Anilist, "5")).expect("anime");
    assert_eq!((d.title.as_str(), d.content_rating.as_str()), ("Hoshi no Tou", "18"));
    let (s, _) = sources(cfg(), FixtureFetch::new().json("graphql", json!({"data": {"Media": {"id": 5, "streamingEpisodes": [{"title": "Episode 3 - Rain", "thumbnail": "https://a/t.jpg"}]}}})));
    let eps = run(s.episodes(&Source::Anilist, "5")).expect("eps");
    assert_eq!(eps[&(1, 3)].title, "Rain");
}

fn wd_film(year: i32) -> serde_json::Value {
    json!({"descriptions": {"en": {"value": format!("{year} film")}}, "labels": {"en": {"value": "Joy Lamp"}},
        "claims": {"P31": [{"mainsnak": {"datavalue": {"value": {"id": "Q11424"}}}}], "P577": [{"mainsnak": {"datavalue": {"value": {"time": format!("+{year}-01-01T00:00:00Z")}}}}]}})
}

// LIB-034: Wikidata looks again with the year when no film of the year is named.
#[test]
fn wikidata_looks_again_with_the_year() {
    let f = FixtureFetch::new()
        .reply(None, "wbsearchentities", |_| {
            Ok(Response::ok(json!({"search": [{"id": "Q2001", "description": "2001 film"}]}).to_string()))
        })
        .reply(None, "list=search", |r| {
            let body = if r.url.contains("2023") {
                json!({"query": {"search": [{"title": "Q2023"}]}})
            } else {
                json!({"query": {"search": []}})
            };
            Ok(Response::ok(body.to_string()))
        })
        .reply(None, "wbgetentities", |r| {
            let mut ents = serde_json::Map::new();
            if r.url.contains("Q2001") {
                ents.insert("Q2001".into(), wd_film(2001));
            }
            if r.url.contains("Q2023") {
                ents.insert("Q2023".into(), wd_film(2023));
            }
            Ok(Response::ok(json!({"entities": ents}).to_string()))
        });
    let mut c = Config { pacing: Pacing::off(), ..Default::default() };
    c.tvmaze_on = false;
    let (s, _) = sources(c, f);
    let d = run(s.lookup_film("Joy Lamp", Some(2023))).expect("found");
    assert_eq!((d.id.as_str(), d.year), ("Q2023", Some(2023)));
    assert!(matches!(run(s.lookup_film("Joy Lamp", Some(1950))), Err(crate::Error::NotFound)));
}

fn commons_info(license: &str) -> serde_json::Value {
    json!({"query": {"pages": {"1": {"title": "File:Lantern poster.jpg", "imageinfo": [{"thumburl": "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Lantern_poster.jpg/500px-Lantern_poster.jpg?x=1", "descriptionurl": "https://commons.wikimedia.org/wiki/File:Lantern_poster.jpg",
        "extmetadata": {"LicenseShortName": {"value": license}, "LicenseUrl": {"value": "https://creativecommons.org/publicdomain/zero/1.0/"}, "Artist": {"value": "<span style=\"display:none\">x</span><a href=\"u\">Ada  Example</a>"}}}]}}}})
}

// LIB-120: Commons posters only when the licence is free; credits are kept six hours.
#[test]
fn commons_posters_need_a_free_licence_and_are_credited() {
    let film = json!({"entities": {"Q9": {"labels": {"en": {"value": "Lantern"}}, "descriptions": {"en": {"value": "1920 film"}}, "claims": {"P3383": [{"mainsnak": {"datavalue": {"value": "Lantern poster.jpg"}}}], "P577": [{"mainsnak": {"datavalue": {"value": {"time": "+1920-01-01T00:00:00Z"}}}}]}}}});
    let (s, _) =
        sources(cfg(), FixtureFetch::new().json("wbgetentities", film.clone()).json("commons", commons_info("CC0")));
    assert!(run(s.wikidata_poster("Q9")).ends_with("500px-Lantern_poster.jpg"), "statistics query stripped");
    let (s, _) =
        sources(cfg(), FixtureFetch::new().json("wbgetentities", film).json("commons", commons_info("CC BY-NC 4.0")));
    assert_eq!(run(s.wikidata_poster("Q9")), "");
    let addr = "https://upload.wikimedia.org/wikipedia/commons/thumb/a/ab/Lantern_poster.jpg/500px-Lantern_poster.jpg"
        .to_string();
    assert_eq!(crate::wikidata::commons_file_of(&addr), "Lantern poster.jpg");
    assert_eq!(crate::wikidata::commons_file_of("https://example.com/a/ab/x.jpg"), "");
    let (s, f) = sources(cfg(), FixtureFetch::new().json("commons", commons_info("CC0")));
    let credits = run(s.commons_credits(&[addr.clone(), "https://example.com/x.jpg".into()]));
    assert_eq!(credits.len(), 1);
    assert_eq!(credits[&addr].credit, "Ada Example");
    run(s.commons_credits(std::slice::from_ref(&addr)));
    assert_eq!(f.count("commons"), 1, "kept, not asked again");
    assert!(
        crate::wikidata::free_license("Public domain")
            && !crate::wikidata::free_license("CC BY-ND 4.0")
            && !crate::wikidata::free_license("All rights reserved")
    );
}

// LIB-118, LIB-119: listings count only what is on a service; every statement is needed.
#[test]
fn listings_count_only_what_is_on_a_service() {
    let body = json!({"results": {"GB": {"link": "https://www.themoviedb.org/movie/11/watch?locale=GB", "flatrate": [{"provider_id": 1, "provider_name": "Lantern Plus", "logo_path": "/l.jpg", "display_priority": 1}],
        "rent": [{"provider_id": 2, "provider_name": "Rent Corner"}], "ads": [{"provider_id": 3, "provider_name": "Free Lamp"}]}}});
    let (s, f) = sources(cfg(), FixtureFetch::new().json("/movie/11/watch/providers", body));
    let offers = run(s.listing_offers(false, "11", "GB")).expect("offers");
    assert_eq!(offers.iter().map(|o| o.offer.as_str()).collect::<Vec<_>>(), ["subscription", "ads"]);
    assert!(run(s.watch_offers(false, "11", "GB")).expect("all").link.starts_with("https://www.themoviedb.org/"));
    assert_eq!(f.count("watch/providers"), 1, "kept");
    assert!(run(s.listing_offers(false, "11", "US")).expect("none").is_empty());
    assert!(run(s.watch_offers(false, "11", "gbr")).is_err());
    let all: Vec<String> = crate::listings::ACKNOWLEDGEMENTS.iter().map(|a| a.to_string()).collect();
    assert_eq!(validate_request(true, "gb", &all, false, true), Ok("GB".into()));
    assert_eq!(validate_request(true, "GB", &all[..3], false, true), Err(ListingsError::NotAccepted));
    assert_eq!(validate_request(true, "GB", &[], true, true), Ok("GB".into()));
    assert_eq!(validate_request(true, "GB", &all, false, false), Err(ListingsError::NoKey));
    assert_eq!(validate_request(false, "GBR", &[], false, false), Err(ListingsError::BadRegion));
    assert_eq!(LISTINGS_VERSION, "1");
    assert!(crate::listings::ATTRIBUTION.contains("JustWatch"));
}

// LIB-118: a title with no TMDB match is found by name only when nearly certain.
#[test]
fn a_listing_by_name_needs_a_near_certain_match() {
    let providers = json!({"results": {"US": {"flatrate": [{"provider_id": 1, "provider_name": "Lantern Plus"}]}}});
    let f = FixtureFetch::new().json("/search/movie", movie_search()).json("/movie/11/watch/providers", providers);
    let (s, _) = sources(cfg(), f);
    let (kind, id, offers) =
        run(s.check_listing(TitleKind::Film, "The Paper Lantern", Some(2011), None, false, "US")).expect("checked");
    assert_eq!((kind.as_str(), id.as_str(), offers.len()), ("movie", "11", 1));
    let (_, id, _) = run(s.check_listing(TitleKind::Film, "Something Else Entirely", Some(1999), None, false, "US"))
        .expect("checked");
    assert_eq!(id, "");
    let (_, id, _) =
        run(s.check_listing(TitleKind::Film, "The Paper Lantern", Some(2011), None, true, "US")).expect("checked");
    assert_eq!(id, "", "no match means no guess");
}

fn wd_logo_fixture(license: &str) -> FixtureFetch {
    FixtureFetch::new()
        .json("wbsearchentities", json!({"search": [{"id": "Q1"}, {"id": "Q2"}]}))
        .json("wbgetentities", json!({"entities": {
            "Q1": {"labels": {"en": {"value": "Small Pictures"}}, "descriptions": {"en": {"value": "film studio"}}, "claims": {"P154": [
                {"rank": "normal", "mainsnak": {"datavalue": {"value": "Old.svg"}}},
                {"rank": "preferred", "mainsnak": {"datavalue": {"value": "Small Pictures logo.svg"}}}]}},
            "Q2": {"labels": {"en": {"value": "Small Pictures Song"}}, "descriptions": {"en": {"value": "song by someone"}}, "claims": {"P154": [{"mainsnak": {"datavalue": {"value": "Song.svg"}}}]}}}}))
        .json("commons", json!({"query": {"pages": {"1": {"title": "File:Small Pictures logo.svg", "imageinfo": [{"thumburl": "https://upload.wikimedia.org/x/640px-logo.png", "descriptionurl": "https://commons.wikimedia.org/wiki/File:Small_Pictures_logo.svg", "extmetadata": {"LicenseShortName": {"value": license}}}]}}}}))
        .bytes("640px-logo.png", vec![0x89, b'P', b'N', b'G'])
}

// LIB-127, LIB-128: logos come only with consent, only free, only exact names without a choice.
#[test]
fn logos_need_consent_a_free_licence_and_an_exact_name() {
    let (s, _) = sources(cfg(), wd_logo_fixture("CC0"));
    assert!(run(s.logo(LogoConsent::Unasked, LogoKind::Studio, "Small Pictures")).expect("ok").is_none());
    let (c, bytes) = run(s.logo(LogoConsent::Yes, LogoKind::Studio, "Small Pictures")).expect("ok").expect("found");
    assert!(c.exact && c.source_id == "Small Pictures logo.svg" && bytes.len() == 4);
    // a name that is only near is offered, never taken
    assert!(run(s.logo(LogoConsent::Yes, LogoKind::Studio, "Small Pictures Studio")).expect("ok").is_none());
    let (s, _) = sources(cfg(), wd_logo_fixture("CC BY-NC 4.0"));
    assert!(run(s.logo_find(LogoKind::Studio, "Small Pictures")).expect("ok").is_empty());
    assert_eq!(crate::logos::brand_key("Small Pictures, Inc."), crate::logos::brand_key("small  pictures"));
    assert_eq!(crate::logos::channel_brand_name("US: Coast TV HD"), "Coast TV");
    assert_eq!(crate::logos::channel_brand_name("Channel 12"), "");
    assert!(crate::logos::needs_remake("1") && !crate::logos::needs_remake(crate::logos::LOGO_MATTE_VERSION));
    assert_eq!(LogoConsent::from_setting("1"), LogoConsent::Yes);
    assert_eq!(LogoConsent::from_setting("0"), LogoConsent::No);
}

// LIB-127: network facts fill only what is missing.
#[test]
fn network_facts_fill_only_what_is_missing() {
    let d = crate::model::Details {
        network: "Coast TV".into(),
        air_days: vec!["monday".into()],
        air_time: "21:00".into(),
        ..Default::default()
    };
    let (mut n, mut days, mut time) = (String::new(), vec![], String::new());
    assert!(Sources::merge_network_facts(&mut n, &mut days, &mut time, &d));
    assert_eq!((n.as_str(), time.as_str()), ("Coast TV", "21:00"));
    let mut mine = "My Channel".to_string();
    Sources::merge_network_facts(&mut mine, &mut days, &mut time, &d);
    assert_eq!(mine, "My Channel");
}

// LIB-122, LIB-121: credits and artwork choices through the sources.
#[test]
fn credits_and_artwork_come_through_the_sources() {
    let credits = json!({"cast": [{"id": 5, "name": "Ada Example", "character": "Mara", "order": 0}], "crew": []});
    let (s, _) = sources(cfg(), FixtureFetch::new().json("/movie/11/credits", credits));
    assert_eq!(run(s.credits(&Source::Tmdb, "11")).expect("credits")[0].name, "Ada Example");
    assert!(run(s.credits(&Source::Wikidata, "Q1")).is_err());
    let (s, _) = sources(cfg(), FixtureFetch::new().json("/movie/11", json!({"id": 11, "title": "X", "poster_path": "/p.jpg", "images": {"posters": [{"file_path": "/p.jpg"}, {"file_path": "/q.jpg"}]}})));
    let art = run(s.artwork(&Source::Tmdb, "11")).expect("art");
    assert_eq!(art.posters.len(), 2);
}

// LIB-036: a refresh asks the match it has, else only a near-certain search result.
#[test]
fn a_refresh_uses_the_match_or_a_sure_search() {
    let f = FixtureFetch::new().json("/search/movie", movie_search()).json("/search/tv", json!({"results": []}));
    let mut c = cfg();
    c.tvmaze_on = false;
    let (s, _) = sources(c, f);
    let mut t = crate::merge::TitleState::new(TitleKind::Film, &[("title", "The Paper Lantern")]);
    let q = SearchQuery::auto(TitleKind::Film, LibType::Movies, "The Paper Lantern", Some(2011));
    assert_eq!(run(s.refresh_target(&t, &q)), Ok((Source::Tmdb, "11".into())));
    t.provider = Some((Source::Tmdb, "99".into()));
    assert_eq!(run(s.refresh_target(&t, &q)), Ok((Source::Tmdb, "99".into())));
    t.provider = None;
    t.meta.match_state = crate::merge::MatchState::None;
    assert!(run(s.refresh_target(&t, &q)).is_err());
}

#[test]
fn lookups_pick_the_source_by_library() {
    let f = FixtureFetch::new()
        .json("/search/movie", movie_search())
        .json("/movie/11", json!({"id": 11, "title": "The Paper Lantern", "release_date": "2011-05-01"}));
    let (s, _) = sources(cfg(), f);
    assert_eq!(run(s.lookup_film("The Paper Lantern", Some(2011))).expect("film").id, "11");
    assert!(!Kind::Movie.as_str().is_empty());
}

// LIB-033: a new show is looked up by AniList for anime, else TheTVDB with a key, else TVmaze, else nowhere.
#[test]
fn a_new_show_is_looked_up_by_anilist_then_thetvdb_then_tvmaze() {
    let anime = FixtureFetch::new().json(
        "graphql",
        json!({"data": {"Media": {"id": 5, "title": {"english": "Star Tower"}, "startDate": {"year": 2020}}}}),
    );
    let (s, f) = sources(cfg(), anime);
    assert_eq!(run(s.lookup_series(LibType::Anime, "Star Tower", Some(2020))).expect("anime").title, "Star Tower");
    assert_eq!(f.count("graphql"), 1);

    let mut c = cfg();
    c.tvdb = Some((Secret::new("tvdbsecret"), Secret::new("")));
    let (s, f) = sources(c, tvdb_fixture());
    assert_eq!(
        run(s.lookup_series(LibType::Shows, "Harbour Nights", Some(2019))).expect("tvdb").title,
        "Harbour Nights"
    );
    assert_eq!(f.count("tvmaze"), 0, "with a TheTVDB key TVmaze is not asked");

    let mut c = cfg();
    c.tvmaze_on = true;
    let f = FixtureFetch::new()
        .json("/search/shows", json!([{"show": {"id": 3, "name": "Harbour Nights", "premiered": "2019-03-01"}}]))
        .json(
            "/shows/3",
            json!({"id": 3, "name": "Harbour Nights", "premiered": "2019-03-01", "summary": "<p>A show.</p>"}),
        );
    let (s, _) = sources(c, f);
    assert_eq!(run(s.lookup_series(LibType::Shows, "Harbour Nights", Some(2019))).expect("tvmaze").overview, "A show.");

    let mut c = cfg();
    c.tvmaze_on = false;
    let (s, _) = sources(c, FixtureFetch::new());
    assert!(run(s.lookup_series(LibType::Shows, "Harbour Nights", None)).is_err(), "no source, no answer");
}

// LIB-036: a best result under 85 is never taken without asking.
#[test]
fn a_weak_search_result_is_not_taken_without_asking() {
    let f = FixtureFetch::new().json("/search/movie", movie_search()).json("/search/tv", json!({"results": []}));
    let mut c = cfg();
    c.tvmaze_on = false;
    let (s, _) = sources(c, f);
    let q = SearchQuery::auto(TitleKind::Film, LibType::Movies, "Quite Another Picture", None);
    let t = crate::merge::TitleState::new(TitleKind::Film, &[("title", "Quite Another Picture")]);
    let found = run(s.search(&q));
    assert!(
        found.results.iter().all(|r| r.score < 85),
        "{:?}",
        found.results.iter().map(|r| r.score).collect::<Vec<_>>()
    );
    assert!(run(s.refresh_target(&t, &q)).is_err());
}

// LIB-039: an automatic search tries again without the first words; a typed one does not.
#[test]
fn an_automatic_search_retries_without_the_first_words_and_a_typed_one_does_not() {
    let f = FixtureFetch::new()
        .reply(None, "/search/movie", |r| {
            let body = if r.url.contains("Zzyzx") { json!({"results": []}) } else { movie_search() };
            Ok(Response::ok(body.to_string()))
        })
        .json("/search/tv", json!({"results": []}));
    let mut c = cfg();
    c.tvmaze_on = false;
    let (s, f) = sources(c, f);
    let auto =
        run(s.search(&SearchQuery::auto(TitleKind::Film, LibType::Movies, "Zzyzx The Paper Lantern", Some(2011))));
    assert_eq!(auto.results[0].id, "11", "found once the first word was left out");
    assert!(f.count("/search/movie") >= 2);
    let before = f.count("/search/movie");
    let typed = run(s.search(&SearchQuery::typed(TitleKind::Film, LibType::Movies, "Zzyzx The Paper Lantern", None)));
    assert!(typed.results.is_empty());
    assert_eq!(f.count("/search/movie"), before + 1, "a typed search asks once");
}

/// TMDB never answers; everyone else answers from the fixtures.
struct OneHangs(FixtureFetch);

impl crate::fetch::Fetch for OneHangs {
    fn fetch(
        &self,
        req: crate::fetch::Request,
    ) -> crate::fetch::BoxFuture<'_, Result<Response, crate::fetch::FetchError>> {
        if req.url.contains("themoviedb") { Box::pin(std::future::pending()) } else { self.0.fetch(req) }
    }
}

// LIB-032: the sources are asked at once, each with a limit, so one that hangs costs only its own answer.
#[test]
fn a_source_that_hangs_does_not_hold_the_others_back() {
    let f = FixtureFetch::new()
        .json("/search/shows", json!([{"show": {"id": 3, "name": "Harbour Nights", "premiered": "2019-03-01"}}]));
    let s = Sources::new(cfg(), Arc::new(OneHangs(f)));
    let rt = tokio::runtime::Builder::new_current_thread().enable_time().start_paused(true).build().expect("runtime");
    let res = rt.block_on(s.search(&SearchQuery::auto(TitleKind::Show, LibType::Shows, "Harbour Nights", None)));
    assert_eq!(res.results.first().map(|c| c.id.as_str()), Some("3"), "{res:?}");
    assert!(res.warnings.iter().any(|w| w.starts_with("TMDB")), "{res:?}");
}

/// A made-up article whose box got into its text, with templates inside templates.
const RAW_PAGE: &str = "{{Infobox film | name = The Paper Lantern | image = {{image|{{small|a.jpg}}}} | alt = A lamp \
    | caption = }} The Paper Lantern is a film.";

#[test]
fn wiki_code_is_told_from_words() {
    use crate::text::is_wiki_code;
    for raw in [
        RAW_PAGE,
        "A lamp. {{citation needed}}",
        "A [[lamp]].",
        "}} A lamp.",
        "A lamp.\n| runtime = 90",
        "x | name = y",
    ] {
        assert!(is_wiki_code(raw), "{raw}");
    }
    for words in ["A lamp [1] is lit: {really}.", "Name = nobody | or so they say.", "A lamp.\n\nIt goes out."] {
        assert!(!is_wiki_code(words), "{words}");
    }
}

#[test]
fn a_description_with_wiki_code_is_refused_whoever_sends_it() {
    let d = crate::clean::clean_details(crate::model::Details {
        overview: RAW_PAGE.into(),
        tagline: "{{tagline}}".into(),
        ..Default::default()
    });
    assert_eq!((d.overview.as_str(), d.tagline.as_str(), d.refused_overview), ("", "", true));
    let mut c = crate::model::Candidate::new(Source::Tmdb, "1", Kind::Movie, "The Paper Lantern");
    c.overview = RAW_PAGE.into();
    crate::clean::clean_candidate(&mut c);
    assert_eq!(c.overview, "");
    let answer = json!({"title": "The Paper Lantern", "overview": RAW_PAGE}).to_string();
    assert_eq!(crate::agents::parse_agent_answer(answer.as_bytes()).unwrap().overview, "");
}

#[test]
fn a_stored_description_with_wiki_code_counts_as_missing_unless_a_person_wrote_it() {
    use crate::merge::TitleState;
    let fields = [("title", "The Paper Lantern"), ("overview", RAW_PAGE)];
    let mut t = TitleState::new(TitleKind::Film, &fields);
    t.meta.sources.insert("overview".into(), Source::Wikidata);
    assert!(t.drop_wiki_code());
    assert_eq!((t.field("overview"), t.meta.sources.get("overview")), ("", None));
    let mut typed = TitleState::new(TitleKind::Film, &fields);
    typed.meta.sources.insert("overview".into(), Source::You);
    let mut locked = TitleState::new(TitleKind::Film, &fields);
    locked.meta.locks.insert("overview".into());
    for mut mine in [typed, locked] {
        assert!(!mine.drop_wiki_code());
        assert_eq!(mine.field("overview"), RAW_PAGE);
    }
}

#[test]
fn a_raw_extract_leaves_the_short_description() {
    let entity = json!({"entities": {"Q9": {
        "labels": {"en": {"value": "The Paper Lantern"}},
        "descriptions": {"en": {"value": "2011 film"}},
        "sitelinks": {"enwiki": {"title": "The Paper Lantern"}},
        "claims": {}
    }}});
    let f = FixtureFetch::new().json("wbgetentities", entity).json("page/summary", json!({"extract": RAW_PAGE}));
    let (s, _) = sources(Config { pacing: Pacing::off(), ..Default::default() }, f);
    let d = run(s.details(&Source::Wikidata, "Q9")).unwrap();
    assert_eq!(d.overview, "2011 film");
}

// The names in other languages come with the answers that are asked for anyway.
#[test]
fn names_in_other_languages_come_with_a_match() {
    let film = json!({"id": 12, "title": "The Paper Lantern", "original_title": "紙のあかり", "original_language": "ja",
        "translations": {"translations": [
            {"iso_639_1": "de", "iso_3166_1": "DE", "data": {"title": "Die <b>Papierlaterne</b>"}},
            {"iso_639_1": "pt", "iso_3166_1": "PT", "data": {"title": "A lanterna"}},
            {"iso_639_1": "pt", "iso_3166_1": "BR", "data": {"title": "A luz de papel"}},
            {"iso_639_1": "fr", "iso_3166_1": "FR", "data": {"title": ""}},
            {"iso_639_1": "it", "iso_3166_1": "IT", "data": {"title": "x".repeat(201)}}]}});
    let (s, f) = sources(cfg(), FixtureFetch::new().json("/movie/12", film));
    let d = run(s.details(&Source::Tmdb, "12")).expect("film");
    let got: Vec<(&str, &str)> = d.titles.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let want = [
        ("de", "Die Papierlaterne"),
        ("en", "The Paper Lantern"),
        ("ja", "紙のあかり"),
        ("pt", "A lanterna"),
        ("pt-BR", "A luz de papel"),
    ];
    assert_eq!(got, want, "a missing name and one that is too long are left out");
    assert_eq!(f.requests().len(), 1, "no further request");

    let only = json!({"id": 13, "title": "紙のあかり", "original_title": "紙のあかり", "original_language": "ja"});
    let (s, _) = sources(cfg(), FixtureFetch::new().json("/movie/13", only));
    let d = run(s.details(&Source::Tmdb, "13")).expect("film");
    assert_eq!(d.titles.keys().collect::<Vec<_>>(), ["ja"], "an original name isn't taken for an English one");

    let mut c = cfg();
    c.tvdb = Some((Secret::new("tvdbsecret"), Secret::new("")));
    let (s, _) = sources(c, tvdb_fixture());
    assert_eq!(run(s.details(&Source::Tvdb, "1")).expect("series").titles["en"], "Harbour Nights");
}
