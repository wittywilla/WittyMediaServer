// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! AniList (LIB-033, LIB-133): anime metadata from anilist.co, free, no key. AniList marks adult
//! titles, which become an 18 rating so parental limits hide them.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex_lite::Regex;
use serde_json::{Value, json};

use crate::config::TitleLang;
use crate::error::{Error, Result};
use crate::fetch::Request;
use crate::jv::{arr, at, i, opt_f, s};
use crate::model::{Candidate, Details, EpisodeMeta, Episodes, Kind, Source};
use crate::sources::Sources;
use crate::text::plain;

const FIELDS: &str = "id title { romaji english native } description(asHtml: false) startDate { year }
 genres averageScore status countryOfOrigin episodes isAdult coverImage { extraLarge large } bannerImage
 studios(isMain: true) { nodes { name } } streamingEpisodes { title thumbnail }";

/// The names of an entry by language. The native one is in the language of the country the series is from, and the
/// romanised one in Latin letters of the same; with a country that isn't known, only the English one is told.
fn titles_of(m: &Value) -> BTreeMap<String, String> {
    let t = at(m, "title");
    let native = match s(at(m, "countryOfOrigin")).as_str() {
        "JP" => "ja",
        "KR" => "ko",
        "CN" => "zh-Hans",
        "TW" => "zh-Hant",
        _ => "",
    };
    let latin = match native {
        "" => String::new(),
        n => format!("{}-Latn", crate::language::short(n)),
    };
    [("en", "english"), (native, "native"), (latin.as_str(), "romaji")]
        .into_iter()
        .map(|(tag, key)| (tag.to_owned(), s(at(t, key))))
        .filter(|(tag, name)| !tag.is_empty() && !name.is_empty())
        .collect()
}

static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<br\s*/?>").expect("a fixed pattern"));
static EPISODE_TITLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^episode\s+(\d+)\s*[-:]\s*(.*)$").expect("a fixed pattern"));

impl Sources {
    async fn anilist_query(&self, q: &str, vars: Value) -> Result<Value> {
        self.kept.gates.anilist.pass(self.cfg.pacing.anilist).await;
        let body = json!({"query": q, "variables": vars}).to_string();
        let req = Request::post_json(self.cfg.urls.anilist.clone(), body)
            .header("Accept", "application/json")
            .limits(crate::limits::ANILIST)
            .timeout(std::time::Duration::from_secs(20));
        let res = self.http.fetch(req).await?;
        match res.status {
            200 => {}
            404 => return Err(Error::NotFound),
            status => {
                let detail =
                    crate::text::clean_text(&String::from_utf8_lossy(&res.body[..res.body.len().min(300)]), 200, false);
                return Err(Error::Status {
                    source_name: "AniList",
                    status,
                    detail: if detail.is_empty() { String::new() } else { format!(": {detail}") },
                });
            }
        }
        let v: Value = serde_json::from_slice(&res.body).map_err(|_| Error::Parse { source_name: "AniList" })?;
        if let Some(e) = arr(at(&v, "errors")).first() {
            if s(at(e, "message")).to_lowercase().contains("not found") {
                return Err(Error::NotFound);
            }
            return Err(Error::Status {
                source_name: "AniList",
                status: 200,
                detail: format!(": {}", crate::text::clean_text(&s(at(e, "message")), 200, false)),
            });
        }
        Ok(at(&v, "data").clone())
    }

    async fn anilist_media(&self, q: &str, vars: Value) -> Result<Value> {
        let d = self.anilist_query(q, vars).await?;
        let m = at(&d, "Media");
        if m.is_null() { Err(Error::NotFound) } else { Ok(m.clone()) }
    }

    fn al_title(&self, m: &Value) -> String {
        let t = at(m, "title");
        match self.cfg.anime_titles {
            TitleLang::Romaji if !s(at(t, "romaji")).is_empty() => return s(at(t, "romaji")),
            TitleLang::Native if !s(at(t, "native")).is_empty() => return s(at(t, "native")),
            _ => {}
        }
        if s(at(t, "english")).is_empty() { s(at(t, "romaji")) } else { s(at(t, "english")) }
    }

    /// One AniList entry as details: Anime is the first genre, adult titles get an 18 rating.
    fn al_meta(&self, m: &Value) -> Details {
        let id = i(at(m, "id")).to_string();
        let mut d = Details {
            source: Some(Source::Anilist),
            id: id.clone(),
            kind: Some(Kind::Show),
            title: self.al_title(m),
            ..Default::default()
        };
        d.url = crate::matching::source_url(&Source::Anilist, &id);
        d.titles = titles_of(m);
        d.year = at(at(m, "startDate"), "year").as_i64().map(|y| y as i32);
        d.genres = std::iter::once("Anime".to_string()).chain(arr(at(m, "genres")).iter().map(s)).collect();
        d.overview = plain(&BREAK.replace_all(&s(at(m, "description")), "\n"));
        d.backdrop = s(at(m, "bannerImage"));
        d.poster = s(at(at(m, "coverImage"), "extraLarge"));
        if d.poster.is_empty() {
            d.poster = s(at(at(m, "coverImage"), "large"));
        }
        if !d.poster.is_empty() {
            d.posters = vec![d.poster.clone()];
        }
        if !d.backdrop.is_empty() {
            d.backdrops = vec![d.backdrop.clone()];
        }
        d.rating = opt_f(at(m, "averageScore")).map(|r| r / 10.0);
        d.status = match s(at(m, "status")).as_str() {
            "RELEASING" => "Continuing".into(),
            "FINISHED" => "Ended".into(),
            "NOT_YET_RELEASED" => "Upcoming".into(),
            _ => String::new(),
        };
        d.network = arr(at(at(m, "studios"), "nodes")).first().map(|n| s(at(n, "name"))).unwrap_or_default();
        if at(m, "isAdult").as_bool() == Some(true) {
            d.content_rating = "18".into(); // AniList's adult flag: hidden from Kids and Guest profiles
        }
        d
    }

    pub(crate) async fn anilist_search(&self, q: &str) -> Result<Vec<Candidate>> {
        let query =
            format!("query ($s: String) {{ Page(perPage: 10) {{ media(search: $s, type: ANIME) {{ {FIELDS} }} }} }}");
        let d = self.anilist_query(&query, json!({"s": q})).await?;
        Ok(arr(at(at(&d, "Page"), "media"))
            .iter()
            .map(|m| {
                let m = self.al_meta(m);
                let mut c = Candidate::new(Source::Anilist, m.id, Kind::Show, m.title);
                c.year = m.year;
                c.rating = m.rating;
                c.overview = m.overview;
                c.poster = m.poster;
                c
            })
            .collect())
    }

    /// Searches anime by name (any title language), preferring the year.
    pub(crate) async fn anilist_find(&self, name: &str, year: Option<i32>) -> Result<Details> {
        let plain_q = format!("query ($s: String) {{ Media(search: $s, type: ANIME) {{ {FIELDS} }} }}");
        let m = match year {
            Some(y) => {
                let q = format!(
                    "query ($s: String, $y: Int) {{ Media(search: $s, type: ANIME, seasonYear: $y) {{ {FIELDS} }} }}"
                );
                match self.anilist_media(&q, json!({"s": name, "y": y})).await {
                    Err(Error::NotFound) => self.anilist_media(&plain_q, json!({"s": name})).await?,
                    r => r?,
                }
            }
            None => self.anilist_media(&plain_q, json!({"s": name})).await?,
        };
        Ok(self.al_meta(&m))
    }

    /// One anime by its AniList id.
    pub(crate) async fn anilist_series(&self, id: &str) -> Result<Details> {
        let n: i64 = id.parse().map_err(|_| Error::NotFound)?;
        let m = self
            .anilist_media(
                &format!("query ($id: Int) {{ Media(id: $id, type: ANIME) {{ {FIELDS} }} }}"),
                json!({"id": n}),
            )
            .await?;
        Ok(self.al_meta(&m))
    }

    /// AniList's streaming-episode list gives episode names and stills. Each entry is one season,
    /// so they are season 1 (and the absolute numbers anime releases use).
    pub(crate) async fn anilist_episodes(&self, id: &str) -> Result<Episodes> {
        let n: i64 = id.parse().map_err(|_| Error::NotFound)?;
        let m = self
            .anilist_media(
                "query ($id: Int) { Media(id: $id, type: ANIME) { id streamingEpisodes { title thumbnail } } }",
                json!({"id": n}),
            )
            .await?;
        let mut out = Episodes::new();
        for (idx, e) in arr(at(&m, "streamingEpisodes")).iter().enumerate() {
            let t = s(at(e, "title"));
            let (num, title) = match EPISODE_TITLE.captures(&t) {
                Some(c) => (c[1].parse::<i32>().unwrap_or(0), c[2].to_string()),
                None => (idx as i32 + 1, t.clone()),
            };
            out.insert(
                (1, num),
                EpisodeMeta {
                    id: format!("{id}-{num}"),
                    season: 1,
                    number: num,
                    title,
                    image: s(at(e, "thumbnail")),
                    ..Default::default()
                },
            );
        }
        Ok(out)
    }
}
