// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! TVmaze (LIB-033, LIB-122): free, no key, data under CC BY-SA 4.0 (credited in the app and the
//! docs). Used for shows whenever no TheTVDB key is set, so TV libraries get posters and episode
//! names out of the box. TVmaze has no content ratings.

use serde_json::Value;

use crate::error::{Error, Result};
use crate::fetch::Request;
use crate::jv::{arr, at, i, opt_f, s};
use crate::model::{Candidate, CreditIn, Details, EpisodeMeta, Episodes, Kind, PersonIds, Role, Source};
use crate::sources::Sources;
use crate::text::{plain, web_url, year_of};
use crate::tmdb::{enc, number_id};

const UA: &str = "WittyMediaServer (+https://github.com/wittywilla/WittyMediaServer)";
/// Asks TVmaze for a show with its cast and crew in the same answer.
const SHOW_QUERY: &str = "?embed%5B%5D=cast&embed%5B%5D=crew";

/// A TVmaze picture: the original, else the medium one.
fn best_image(v: &Value) -> String {
    let o = s(at(v, "original"));
    if o.is_empty() { s(at(v, "medium")) } else { o }
}

impl Sources {
    /// One GET, paced to TVmaze's limit (20 per 10 seconds) and patient when it says "too many".
    pub(crate) async fn tvmaze_get(&self, path: &str) -> Result<Value> {
        for _ in 0..3 {
            self.kept.gates.tvmaze.pass(self.cfg.pacing.tvmaze).await;
            let res = self
                .http
                .fetch(
                    Request::get(format!("{}{path}", self.cfg.urls.tvmaze))
                        .header("User-Agent", UA)
                        .limits(crate::limits::TVMAZE),
                )
                .await?;
            match res.status {
                429 => {
                    let secs = res.header("retry-after").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(0);
                    let wait = std::time::Duration::from_secs(secs).max(self.cfg.pacing.retry_floor);
                    if !wait.is_zero() {
                        tokio::time::sleep(wait).await;
                    }
                }
                200 => return serde_json::from_slice(&res.body).map_err(|_| Error::Parse { source_name: "TVmaze" }),
                404 => return Err(Error::NotFound),
                status => {
                    let detail = crate::text::clean_text(
                        &String::from_utf8_lossy(&res.body[..res.body.len().min(300)]),
                        200,
                        false,
                    );
                    return Err(Error::Status {
                        source_name: "TVmaze",
                        status,
                        detail: if detail.is_empty() { String::new() } else { format!(": {detail}") },
                    });
                }
            }
        }
        Err(Error::Status { source_name: "TVmaze", status: 429, detail: ": too many requests".into() })
    }

    fn maze_candidate(&self, sh: &Value) -> Candidate {
        let mut c = Candidate::new(Source::Tvmaze, i(at(sh, "id")).to_string(), Kind::Show, s(at(sh, "name")));
        c.year = year_of(&s(at(sh, "premiered")));
        c.rating = opt_f(at(at(sh, "rating"), "average"));
        c.overview = plain(&s(at(sh, "summary")));
        c.poster = best_image(at(sh, "image"));
        c
    }

    pub(crate) async fn tvmaze_search(&self, q: &str) -> Result<Vec<Candidate>> {
        let v = self.tvmaze_get(&format!("/search/shows?q={}", form(q))).await?;
        Ok(arr(&v).iter().map(|r| self.maze_candidate(at(r, "show"))).collect())
    }

    /// The show with this IMDb id.
    pub(crate) async fn tvmaze_by_imdb(&self, id: &str) -> Result<Vec<Candidate>> {
        let sh = self.tvmaze_get(&format!("/lookup/shows?imdb={}", form(id))).await?;
        if i(at(&sh, "id")) == 0 {
            return Ok(vec![]);
        }
        Ok(vec![self.maze_candidate(&sh)])
    }

    /// Searches by name, preferring the given first-air year, and reads the best show.
    pub(crate) async fn tvmaze_find(&self, name: &str, year: Option<i32>) -> Result<Details> {
        let v = self.tvmaze_get(&format!("/search/shows?q={}", form(name))).await?;
        let list = arr(&v);
        let Some(first) = list.first() else { return Err(Error::NotFound) };
        let mut best = at(first, "show");
        if let Some(y) = year
            && let Some(r) = list.iter().find(|r| year_of(&s(at(at(r, "show"), "premiered"))) == Some(y))
        {
            best = at(r, "show");
        }
        self.tvmaze_series(&i(at(best, "id")).to_string()).await
    }

    /// One show with its artwork, season posters, cast and crew.
    pub(crate) async fn tvmaze_series(&self, id: &str) -> Result<Details> {
        let sh = self.tvmaze_get(&format!("/shows/{}{SHOW_QUERY}", enc(id))).await?;
        let mut m = Details {
            source: Some(Source::Tvmaze),
            id: i(at(&sh, "id")).to_string(),
            kind: Some(Kind::Show),
            title: s(at(&sh, "name")),
            year: year_of(&s(at(&sh, "premiered"))),
            overview: plain(&s(at(&sh, "summary"))),
            genres: arr(at(&sh, "genres")).iter().map(s).collect(),
            rating: opt_f(at(at(&sh, "rating"), "average")),
            poster: best_image(at(&sh, "image")),
            air_days: arr(at(at(&sh, "schedule"), "days")).iter().map(s).collect(),
            air_time: s(at(at(&sh, "schedule"), "time")),
            ..Default::default()
        };
        m.url = crate::matching::source_url(&Source::Tvmaze, &m.id);
        if let Some(e) = sh.get("_embedded") {
            m.credits = maze_people(e);
            m.credits_read = true;
        }
        m.status = match s(at(&sh, "status")).as_str() {
            "Running" => "Continuing".into(),
            "Ended" => "Ended".into(),
            other => other.to_string(),
        };
        m.network = {
            let n = s(at(at(&sh, "network"), "name"));
            if n.is_empty() { s(at(at(&sh, "webChannel"), "name")) } else { n }
        };
        if let Ok(imgs) = self.tvmaze_get(&format!("/shows/{}/images", enc(id))).await {
            for im in arr(&imgs) {
                let u = s(at(at(at(im, "resolutions"), "original"), "url"));
                match s(at(im, "type")).as_str() {
                    "poster" => m.posters.push(u),
                    "background" => {
                        if at(im, "main").as_bool() == Some(true) && m.backdrop.is_empty() {
                            m.backdrop = u.clone();
                        }
                        m.backdrops.push(u);
                    }
                    "banner" => m.banners.push(u),
                    _ => {}
                }
            }
            if m.backdrop.is_empty()
                && let Some(b) = m.backdrops.first()
            {
                m.backdrop = b.clone();
            }
            if let Some(b) = m.banners.first() {
                m.banner = b.clone();
            }
        }
        if let Ok(seasons) = self.tvmaze_get(&format!("/shows/{}/seasons", enc(id))).await {
            for sn in arr(&seasons) {
                let p = best_image(at(sn, "image"));
                if !p.is_empty() {
                    m.season_posters.insert(i(at(sn, "number")) as i32, p);
                }
            }
        }
        Ok(m)
    }

    /// The show's episodes (and specials, numbered in airing order as season 0, like most media servers).
    pub(crate) async fn tvmaze_episodes(&self, id: &str) -> Result<Episodes> {
        let v = self.tvmaze_get(&format!("/shows/{}/episodes?specials=1", enc(id))).await?;
        let mut out = Episodes::new();
        let mut special = 0;
        for e in arr(&v) {
            let (season, n) = if at(e, "number").is_null() {
                special += 1;
                (0, special)
            } else {
                (i(at(e, "season")) as i32, i(at(e, "number")) as i32)
            };
            out.insert(
                (season, n),
                EpisodeMeta {
                    id: i(at(e, "id")).to_string(),
                    season,
                    number: n,
                    title: s(at(e, "name")),
                    overview: plain(&s(at(e, "summary"))),
                    aired: s(at(e, "airdate")),
                    runtime_min: i(at(e, "runtime")) as i32,
                    image: best_image(at(e, "image")),
                    ..Default::default()
                },
            );
        }
        Ok(out)
    }

    /// A show's cast and crew alone, for a show matched before credits existed.
    pub async fn tvmaze_show_credits(&self, id: &str) -> Result<Vec<CreditIn>> {
        let sh = self.tvmaze_get(&format!("/shows/{}{SHOW_QUERY}", enc(id))).await?;
        Ok(maze_people(at(&sh, "_embedded")))
    }
}

fn form(q: &str) -> String {
    url::form_urlencoded::byte_serialize(q.as_bytes()).collect()
}

fn maze_credit(p: &Value) -> CreditIn {
    let img = at(p, "image");
    let mut photo = web_url(&s(at(img, "medium")));
    if photo.is_empty() {
        photo = web_url(&s(at(img, "original")));
    }
    CreditIn {
        name: s(at(p, "name")),
        ids: PersonIds { tvmaze: number_id(i(at(p, "id"))), ..Default::default() },
        photo,
        ..Default::default()
    }
}

/// A show's cast, in TVmaze's order, and its crew by what TVmaze calls each job ("Creator",
/// "Executive Producer", "Director of Photography").
fn maze_people(embedded: &Value) -> Vec<CreditIn> {
    let mut out = Vec::new();
    for (idx, c) in arr(at(embedded, "cast")).iter().enumerate() {
        out.push(CreditIn {
            role: Role::Cast,
            character: s(at(at(c, "character"), "name")),
            order: idx as i32,
            ..maze_credit(at(c, "person"))
        });
    }
    for c in arr(at(embedded, "crew")) {
        out.push(CreditIn { role: Role::Crew, job: s(at(c, "type")), ..maze_credit(at(c, "person")) });
    }
    out
}
