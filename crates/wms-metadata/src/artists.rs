// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What is known online about an artist: the opening of their Wikipedia article (CC BY-SA 4.0, credited by its address)
//! and its picture. Only the name is told to Wikipedia.

use std::time::Duration;

use serde::Deserialize;

use crate::fetch::{Fetch, FetchError, Request};
use crate::text::is_wiki_code;
use crate::wikidata::wikimedia_host;

/// Where a page's summary is asked for, the page's name after it.
pub const SUMMARY_URL: &str = "https://en.wikipedia.org/api/rest_v1/page/summary/";
/// The most of a biography that is kept, in bytes.
pub const MAX_BIO: usize = 6 << 10;
/// The largest artist picture fetched.
pub const MAX_PICTURE: usize = 8 << 20;
const AGENT: &str = "WittyMediaServer/0.10 (https://github.com/wittywilla/WittyMediaServer)";
/// Words that say an article is about a musician, not someone or something else of the same name.
const MUSIC_WORDS: [&str; 17] = [
    "singer",
    "songwriter",
    "musician",
    "band",
    "rapper",
    "composer",
    "vocalist",
    "guitarist",
    "pianist",
    "drummer",
    "producer",
    "dj",
    "duo",
    "orchestra",
    "ensemble",
    "artist",
    "music",
];

/// What was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistArticle {
    /// The article's title.
    pub title: String,
    /// Its opening.
    pub bio: String,
    /// Its address, for the credit: always on wikipedia.org.
    pub url: String,
    /// Its picture's address, on Wikimedia's own servers.
    pub picture: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Summary {
    r#type: String,
    title: String,
    description: String,
    extract: String,
    thumbnail: Thumbnail,
    content_urls: Urls,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Thumbnail {
    source: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Urls {
    desktop: Page,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Page {
    page: String,
}

fn about_music(text: &str) -> bool {
    text.split(|c: char| !c.is_alphanumeric()).any(|w| MUSIC_WORDS.iter().any(|m| w.eq_ignore_ascii_case(m)))
}

fn encoded(page: &str) -> String {
    let mut out = String::new();
    for b in page.replace(' ', "_").bytes() {
        if b.is_ascii_alphanumeric() || b"-_.()!~*'".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn article_url(given: &str, title: &str) -> String {
    let on_wikipedia = url::Url::parse(given)
        .is_ok_and(|u| u.scheme() == "https" && u.host_str().is_some_and(|h| h.ends_with(".wikipedia.org")));
    if on_wikipedia { given.to_owned() } else { format!("https://en.wikipedia.org/wiki/{}", encoded(title)) }
}

fn clip(mut text: String) -> String {
    if text.len() <= MAX_BIO {
        return text;
    }
    let mut end = MAX_BIO;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text.push('…');
    text
}

/// Looks an artist up by name. `Ok(None)`: there is no article about a musician of this name. An error is a lookup
/// that didn't happen, to be tried again.
pub async fn artist_article(fetch: &dyn Fetch, base: &str, name: &str) -> Result<Option<ArtistArticle>, FetchError> {
    let name = name.trim();
    if name.is_empty() {
        return Ok(None);
    }
    for suffix in ["", " (band)", " (singer)", " (musician)", " (rapper)"] {
        let request = Request::get(format!("{base}{}", encoded(&format!("{name}{suffix}"))))
            .header("User-Agent", AGENT)
            .limits(crate::limits::WIKIDATA)
            .timeout(Duration::from_secs(10));
        let answer = fetch.fetch(request).await?;
        match answer.status {
            200 => {}
            404 => continue,
            // Busy or broken: nothing is known either way.
            status => return Err(FetchError::Network(format!("the service answered {status}"))),
        }
        let page: Summary = serde_json::from_slice(&answer.body).unwrap_or_default();
        if page.r#type != "standard"
            || is_wiki_code(&page.extract)
            || !about_music(&format!("{} {}", page.description, page.extract))
        {
            continue;
        }
        let picture = Some(page.thumbnail.source).filter(|s| wikimedia_host(s));
        return Ok(Some(ArtistArticle {
            url: article_url(&page.content_urls.desktop.page, &page.title),
            title: page.title,
            bio: clip(page.extract),
            picture,
        }));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FixtureFetch;
    use serde_json::json;

    #[tokio::test]
    async fn the_article_about_a_musician_is_taken_and_only_safe_addresses_kept() {
        let fetch = FixtureFetch::new()
            .json(
                "Tin_Lantern_(band)",
                json!({"type": "standard", "title": "Tin Lantern (band)", "description": "Made-up band",
                    "extract": "Tin Lantern are a band.", "thumbnail": {"source": "https://evil.example/x.jpg"},
                    "content_urls": {"desktop": {"page": "javascript:alert(1)"}}}),
            )
            .json(
                "Tin_Lantern",
                json!({"type": "standard", "title": "Tin Lantern", "description": "A lamp",
                    "extract": "A lamp made of tin."}),
            );
        let got = artist_article(&fetch, "http://wiki.test/", "Tin Lantern").await.unwrap().unwrap();
        assert_eq!(got.url, "https://en.wikipedia.org/wiki/Tin_Lantern_(band)");
        assert_eq!(got.picture, None);
        let none = FixtureFetch::new().status("", 404, "");
        assert_eq!(artist_article(&none, "http://wiki.test/", "Nobody").await.unwrap(), None);
        let busy = FixtureFetch::new().status("", 503, "");
        assert!(artist_article(&busy, "http://wiki.test/", "Nobody").await.is_err());
    }
}
