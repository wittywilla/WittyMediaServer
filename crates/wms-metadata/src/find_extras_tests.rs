// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Made-up answers only: the real services are never asked.

#![allow(clippy::unwrap_used)]

use serde_json::json;

use super::*;
use crate::fetch::FetchError;
use crate::fetch::FixtureFetch;

#[test]
fn only_public_domain_and_creative_commons_are_free() {
    let url = |u: &str| License::from_url(Some(&json!(u)));
    for free in [
        "http://creativecommons.org/publicdomain/zero/1.0/",
        "https://creativecommons.org/publicdomain/mark/1.0/",
        "http://creativecommons.org/licenses/publicdomain/",
        "https://creativecommons.org/licenses/by/4.0/",
        "http://creativecommons.org/licenses/by-nc-nd/3.0/us/",
    ] {
        assert!(url(free).is_free(), "{free}");
    }
    for not in [
        "https://example.test/licenses/by/4.0/",
        "https://creativecommons.org.example.test/licenses/by/4.0/",
        "https://example.test/?u=creativecommons.org/publicdomain/zero/1.0/",
        "https://creativecommons.org/licenses/sampling/1.0/",
        "https://creativecommons.org/choose/",
        "javascript:alert(1)",
        "all rights reserved",
        "public domain",
    ] {
        assert_eq!(url(not), License::Other, "{not}");
    }
    assert_eq!(License::from_url(None), License::Missing);
    assert_eq!(url("  "), License::Missing);
    assert_eq!(License::from_url(Some(&json!(["https://creativecommons.org/licenses/by/4.0/", "x"]))), License::Other);

    for free in ["cc0", "pd", "PD-old-70", "cc-by-4.0", "cc-by-sa-3.0-de", "cc-by-nc"] {
        assert!(License::from_code(Some(free)).is_free(), "{free}");
    }
    for not in ["gfdl", "fal", "attribution", "cc-sampling-1.0", "cc-by-evil-4.0", "cc-by-4.0-and-more-x", "pdx"] {
        assert_eq!(License::from_code(Some(not)), License::Other, "{not}");
    }
    assert_eq!(License::from_code(None), License::Missing);
}

#[test]
fn a_match_is_sure_only_with_title_and_year() {
    let at = |found: &str, year| matched("Harbor Lights", Some(1999), found, year);
    assert_eq!(at("Harbor Lights - Official Trailer (1999)", None), Some(("trailer", true)));
    assert_eq!(at("Harbor Lights trailer", Some(2000)), Some(("trailer", true)));
    assert_eq!(at("Harbor Lights trailer", None), Some(("trailer", false)));
    assert_eq!(at("Harbor Lights trailer (2015)", Some(1999)), Some(("trailer", false)));
    assert_eq!(at("Harbor Lights of the north trailer", Some(1999)), Some(("trailer", false)));
    assert_eq!(at("Making of Harbor Lights", Some(1999)), Some(("featurette", true)));
    assert_eq!(at("Harbor Lights (1999)", Some(1999)), None, "the title itself is no special feature");
    assert_eq!(at("Harbor trailer", Some(1999)), None);
    assert_eq!(search_words("Owl's Night: \"AND\" (Part 2)"), "Owl's Night AND Part 2");
}

fn archive_answers() -> FixtureFetch {
    let item = |license: serde_json::Value| {
        let mut about = json!({ "title": "x" });
        if !license.is_null() {
            about["licenseurl"] = license;
        }
        json!({ "metadata": about, "files": [
            { "name": "a.txt", "source": "original" },
            { "name": "small.mp4", "source": "derivative", "size": "10", "length": "90" },
            { "name": "clip.mkv", "source": "original", "size": "2048", "length": "1:30" },
        ]})
    };
    FixtureFetch::new()
        .json(
            "advancedsearch.php",
            json!({ "response": { "docs": [
                { "identifier": "free-one", "title": "Harbor Lights trailer", "year": 1999 },
                { "identifier": "no-license", "title": ["Harbor Lights interview"], "year": "1999" },
                { "identifier": "../../etc", "title": "Harbor Lights trailer", "year": 1999 },
                { "identifier": "unrelated", "title": "Another thing", "year": 1999 },
            ]}}),
        )
        .json("metadata/free-one", item(json!("https://creativecommons.org/licenses/by-sa/4.0/")))
        .json("metadata/no-license", item(serde_json::Value::Null))
}

#[tokio::test]
async fn the_archive_is_read_and_a_missing_license_is_link_only() {
    let fetch = Arc::new(archive_answers());
    let finder = Finder::new(fetch.clone(), Duration::ZERO);
    let found = finder.search(&[Site::Archive], "Harbor Lights", Some(1999)).await;
    assert!(found.failed.is_empty());
    let ids: Vec<&str> = found.hits.iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, ["free-one", "no-license"]);
    let free = &found.hits[0];
    assert!(free.downloadable() && free.sure);
    assert_eq!((free.file.as_deref(), free.runtime_ms, free.size), (Some("clip.mkv"), Some(90_000), Some(2048)));
    assert_eq!(free.page, "https://archive.org/details/free-one");
    assert!(!found.hits[1].downloadable());
    assert_eq!(found.hits[1].license, License::Missing);
    for asked in fetch.requests() {
        assert!(asked.url.starts_with("https://archive.org/"), "{}", asked.url);
        assert!(!asked.follow_redirects && !asked.trusted_host);
        assert!(!asked.url.contains("1999"), "the year stays here");
    }
}

#[tokio::test]
async fn commons_is_read_and_addresses_elsewhere_are_dropped() {
    let page = |title: &str, url: &str, license: &str| {
        json!({ "title": title, "imageinfo": [{ "url": url, "thumburl": "https://example.test/t.jpg",
            "size": 5, "duration": 12.5, "extmetadata": { "License": { "value": license } } }] })
    };
    let fetch = FixtureFetch::new().json(
        "commons.wikimedia.org/w/api.php",
        json!({ "query": { "pages": [
            page("File:Harbor Lights trailer.webm", "https://upload.wikimedia.org/a.webm", "cc-by-4.0"),
            page("File:Harbor Lights teaser.webm", "http://192.168.0.1/a.webm", "cc0"),
        ]}}),
    );
    let finder = Finder::new(Arc::new(fetch), Duration::ZERO);
    let found = finder.search(&[Site::Commons], "Harbor Lights", None).await;
    assert_eq!(found.hits.len(), 2);
    assert!(found.hits[0].downloadable() && !found.hits[0].sure && !found.hits[0].picture);
    assert_eq!(found.hits[0].page, "https://commons.wikimedia.org/wiki/File:Harbor_Lights_trailer.webm");
    assert!(!found.hits[1].downloadable(), "a file elsewhere is never taken");
}

#[tokio::test]
async fn a_picture_follows_redirects_only_on_the_sources_own_hosts() {
    let to = |target: &'static str| {
        move |_: &Request| {
            Ok(Response { status: 302, headers: vec![("location".into(), target.into())], body: Vec::new() })
        }
    };
    let fetch = Arc::new(
        archive_answers()
            .reply(None, "services/img/free-one", to("https://ia1.us.archive.org/p.jpg"))
            .bytes("ia1.us.archive.org/p.jpg", vec![1, 2, 3])
            .reply(None, "services/img/no-license", to("https://127.0.0.1/p.jpg")),
    );
    let finder = Finder::new(fetch.clone(), Duration::ZERO);
    assert_eq!(finder.picture(Site::Archive, "free-one").await, None, "only what a search found");
    finder.search(&[Site::Archive], "Harbor Lights", Some(1999)).await;
    assert_eq!(finder.picture(Site::Archive, "free-one").await, Some(vec![1, 2, 3]));
    assert_eq!(finder.picture(Site::Archive, "no-license").await, None);
    assert_eq!(fetch.count("127.0.0.1"), 0);
}

#[tokio::test]
async fn a_source_that_does_not_answer_is_named() {
    let finder = Finder::new(Arc::new(FixtureFetch::new()), Duration::ZERO);
    let found = finder.search(&[Site::Archive, Site::Commons], "Harbor Lights", None).await;
    assert_eq!(found.failed, [Site::Archive, Site::Commons]);
}

#[tokio::test(start_paused = true)]
async fn requests_to_one_source_are_paced() {
    let finder = Finder::new(Arc::new(archive_answers()), PAUSE);
    let start = Instant::now();
    finder.search(&[Site::Archive], "Harbor Lights", Some(1999)).await;
    assert!(start.elapsed() >= PAUSE * 2, "a search and two titles");
}

struct Hop(&'static str, std::sync::Mutex<Vec<String>>);

struct Nothing;

impl crate::pull::Chunks for Nothing {
    fn next(&mut self) -> crate::fetch::BoxFuture<'_, Result<Option<Vec<u8>>, FetchError>> {
        Box::pin(async { Ok(None) })
    }
}

impl Pull for Hop {
    fn pull<'a>(
        &'a self,
        url: &'a Url,
        _: u64,
        _: Option<&'a str>,
    ) -> crate::fetch::BoxFuture<'a, Result<Pulled, FetchError>> {
        Box::pin(async move {
            let mut asked = self.1.lock().unwrap();
            asked.push(url.to_string());
            let first = asked.len() == 1;
            let headers = if first { vec![("location".to_owned(), self.0.to_owned())] } else { Vec::new() };
            Ok(Pulled { status: if first { 302 } else { 200 }, headers, body: Box::new(Nothing) })
        })
    }
}

#[tokio::test]
async fn a_download_is_redirected_only_within_the_sources_hosts() {
    let start = Url::parse("https://archive.org/download/a/b.mp4").unwrap();
    let own = Hop("https://ia1.us.archive.org/1/items/a/b.mp4", Default::default());
    assert_eq!(open(&own, Site::Archive, &start, 0, None).await.unwrap().status, 200);
    assert_eq!(own.1.lock().unwrap().len(), 2);
    for away in ["https://archive.org.example.test/b.mp4", "https://127.0.0.1/b.mp4", "https://archive.org:8443/b"] {
        let hop = Hop(away, Default::default());
        assert_eq!(open(&hop, Site::Archive, &start, 0, None).await.unwrap_err(), Gone::LedAway, "{away}");
        assert_eq!(hop.1.lock().unwrap().len(), 1, "{away} is never asked");
    }
}

#[tokio::test]
async fn commons_is_asked_again_about_one_file_and_its_credit_is_plain_words() {
    let answer = |url: &str| {
        json!({ "query": { "pages": [{ "title": "File:Harbor trailer.webm", "imageinfo": [{
            "url": url, "size": 10, "duration": 4.0,
            "extmetadata": { "License": { "value": "cc-by-sa-4.0" }, "Artist": { "value": "<a href=\"x\">A &amp; B</a>" } },
        }]}]}})
    };
    let id = "File:Harbor trailer.webm";
    let at = "https://upload.wikimedia.org/x/Harbor.webm";
    let finder = Finder::new(Arc::new(FixtureFetch::new().json("api.php", answer(at))), Duration::ZERO);
    let found = finder.details(Site::Commons, id, id).await.unwrap();
    assert!(found.downloadable());
    assert_eq!((found.url.as_str(), found.credit.as_str(), found.size), (at, "A & B", Some(10)));
    for (ref_, file) in [(id, "File:Other.webm"), ("File:a.webm|File:b.webm", "File:a.webm|File:b.webm")] {
        assert_eq!(finder.details(Site::Commons, ref_, file).await.unwrap_err(), Gone::NotThere);
    }
    let away = FixtureFetch::new().json("api.php", answer("https://example.test/x.webm"));
    let finder = Finder::new(Arc::new(away), Duration::ZERO);
    assert_eq!(finder.details(Site::Commons, id, id).await.unwrap_err(), Gone::NotThere);
}
