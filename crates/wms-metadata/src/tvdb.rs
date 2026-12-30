// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! TheTVDB API v4 (LIB-033, LIB-122). Metadata provided by TheTVDB; attribution is required by
//! their terms. A login token is kept per key for a day, so a scan of a thousand episodes logs in once.

use std::time::{Duration, Instant};

use serde_json::Value;

use crate::certificate::{iso2, iso3, pick_certificate};
use crate::error::{Error, Result};
use crate::fetch::Request;
use crate::jv::{arr, at, f, i, s};
use crate::model::{Candidate, CreditIn, Details, EpisodeMeta, Episodes, Kind, PersonIds, Role, Source};
use crate::sources::Sources;
use crate::text::{readable, web_url, year_of};
use crate::tmdb::enc;

const TVDB_ART_POSTER: i64 = 2;
const TVDB_ART_BACKGROUND: i64 = 3;
const TVDB_ART_SEASON_POSTER: i64 = 7;
const TOKEN_FOR: Duration = Duration::from_secs(24 * 3600);
/// The most credits a source may give one title.
pub(crate) const MAX_CREDITS_PER_TITLE: usize = 600;

impl Sources {
    async fn tvdb_login(&self, fresh: bool) -> Result<String> {
        let (key, pin) = self.cfg.tvdb_key().ok_or_else(|| Error::NotAvailable("TheTVDB".into()))?;
        let ck = format!("{}|{}|{}", self.cfg.urls.tvdb, key.expose(), pin.expose());
        if !fresh
            && let Ok(m) = self.kept.tvdb_token.lock()
            && let Some((t, until)) = m.get(&ck)
            && Instant::now() < *until
        {
            return Ok(t.clone());
        }
        let mut body = serde_json::json!({"apikey": key.expose()});
        if !pin.is_empty() {
            body["pin"] = pin.expose().into();
        }
        let req =
            Request::post_json(format!("{}/login", self.cfg.urls.tvdb), body.to_string()).limits(crate::limits::TVDB);
        let res = self.http.fetch(req).await?;
        if res.status != 200 {
            return Err(Error::Status { source_name: "TheTVDB login", status: res.status, detail: String::new() });
        }
        let v: Value = serde_json::from_slice(&res.body).map_err(|_| Error::Parse { source_name: "TheTVDB" })?;
        let token = s(at(at(&v, "data"), "token"));
        if token.is_empty() {
            return Err(Error::Parse { source_name: "TheTVDB login" });
        }
        if let Ok(mut m) = self.kept.tvdb_token.lock() {
            m.insert(ck, (token.clone(), Instant::now() + TOKEN_FOR));
        }
        Ok(token)
    }

    /// An authenticated GET, logging in again once on 401.
    pub(crate) async fn tvdb_get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let mut url = format!("{}{path}", self.cfg.urls.tvdb);
        if !query.is_empty() {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in query {
                q.append_pair(k, v);
            }
            url = format!("{url}?{}", q.finish());
        }
        for attempt in 0..2 {
            let token = self.tvdb_login(attempt > 0).await?;
            let req = Request::get(url.clone())
                .header("Authorization", &format!("Bearer {token}"))
                .header("Accept", "application/json")
                .limits(crate::limits::TVDB);
            let res = self.http.fetch(req).await?;
            if res.status == 401 && attempt == 0 {
                continue;
            }
            return match res.status {
                200 => serde_json::from_slice(&res.body).map_err(|_| Error::Parse { source_name: "TheTVDB" }),
                404 => Err(Error::NotFound),
                status => Err(Error::Status { source_name: "TheTVDB", status, detail: String::new() }),
            };
        }
        Err(Error::Status { source_name: "TheTVDB", status: 401, detail: ": unauthorized".into() })
    }

    /// Checks the key (and PIN) by logging in (for the setup wizard).
    pub async fn check_tvdb(&self) -> Result<()> {
        self.tvdb_login(true).await.map(|_| ())
    }

    /// Candidate series ids for a name, best first: the same name first, then the same year, then
    /// the service's own order.
    pub(crate) async fn tvdb_search_ids(&self, name: &str, year: Option<i32>) -> Result<Vec<String>> {
        let mut q: Vec<(&str, String)> =
            vec![("query", name.to_string()), ("type", "series".into()), ("limit", "10".into())];
        if let Some(y) = year {
            q.push(("year", y.to_string()));
        }
        let run = |q: &Vec<(&str, String)>| {
            let q2: Vec<(String, String)> = q.iter().map(|(k, v)| ((*k).to_string(), v.clone())).collect();
            async move {
                let pairs: Vec<(&str, &str)> = q2.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                self.tvdb_get("/search", &pairs).await
            }
        };
        let mut out = run(&q).await?;
        if arr(at(&out, "data")).is_empty() && year.is_some() {
            q.retain(|(k, _)| *k != "year");
            out = run(&q).await?;
        }
        let norm = |t: &str| -> String {
            t.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect()
        };
        let want = norm(name);
        let mut cs: Vec<(String, i64)> = Vec::new();
        for (idx, d) in arr(at(&out, "data")).iter().enumerate() {
            let id = s(at(d, "tvdb_id"));
            if id.is_empty() {
                continue;
            }
            let mut sc = 100 - idx as i64; // the API's relevance order is the tie-breaker
            if norm(&s(at(d, "name"))) == want {
                sc += 1000;
            }
            if let Some(y) = year
                && s(at(d, "year")) == y.to_string()
            {
                sc += 500;
            }
            cs.push((id, sc));
        }
        cs.sort_by_key(|c| std::cmp::Reverse(c.1));
        Ok(cs.into_iter().map(|(id, _)| id).collect())
    }

    /// The search as a source: up to six series, each a request of its own.
    pub(crate) async fn tvdb_candidates(&self, q: &str, year: Option<i32>) -> Result<Vec<Candidate>> {
        let ids = self.tvdb_search_ids(q, year).await?;
        let mut out = Vec::new();
        for id in ids.iter().take(6) {
            let Ok(d) = self.tvdb_series(id).await else { continue };
            let mut c = Candidate::new(Source::Tvdb, d.id.clone(), Kind::Show, d.title.clone());
            c.year = d.year;
            c.rating = d.rating;
            c.overview = d.overview.clone();
            c.poster = d.poster.clone();
            out.push(c);
        }
        Ok(out)
    }

    /// A series with English text where there is any.
    pub(crate) async fn tvdb_series(&self, id: &str) -> Result<Details> {
        let out = self.tvdb_get(&format!("/series/{}/extended", enc(id)), &[("short", "false")]).await?;
        let d = at(&out, "data");
        let mut m = Details {
            source: Some(Source::Tvdb),
            id: id.to_string(),
            kind: Some(Kind::Show),
            title: s(at(d, "name")),
            poster: s(at(d, "image")),
            ..Default::default()
        };
        m.url = crate::matching::source_url(&Source::Tvdb, id);
        let (show, eps) = tvdb_people(arr(at(d, "characters")));
        m.credits = show;
        m.episode_credits = Some(eps);
        m.credits_read = true;
        m.overview = s(at(d, "overview"));
        m.year = year_of(&s(at(d, "year"))).or_else(|| year_of(&s(at(d, "firstAired"))));
        m.status = s(at(at(d, "status"), "name"));
        m.network = {
            let o = s(at(at(d, "originalNetwork"), "name"));
            if o.is_empty() { s(at(at(d, "latestNetwork"), "name")) } else { o }
        };
        m.air_time = s(at(d, "airsTime"));
        for day in ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"] {
            if at(at(d, "airsDays"), day).as_bool() == Some(true) {
                m.air_days.push(day.to_string());
            }
        }
        m.genres = arr(at(d, "genres")).iter().map(|g| s(at(g, "name"))).collect();
        // TheTVDB names countries with three letters. The chosen country's certificate, or the US
        // one; failing both, the first it gives, with its country written in front so it is read
        // by that country's table and not taken for one of ours.
        let ratings = arr(at(d, "contentRatings"));
        m.content_rating = pick_certificate(&self.cfg.rating_country, |iso| {
            let three = iso3(iso).unwrap_or("");
            ratings
                .iter()
                .find(|r| s(at(r, "country")).eq_ignore_ascii_case(three))
                .map(|r| s(at(r, "name")))
                .unwrap_or_default()
        });
        if m.content_rating.is_empty()
            && let Some(r) = ratings.first()
        {
            m.content_rating = s(at(r, "name"));
            if let Some(two) = iso2(&s(at(r, "country"))) {
                m.content_rating = format!("{two}:{}", m.content_rating);
            }
        }
        let original = s(at(d, "originalLanguage"));
        if original.len() == 3 {
            m.titles.insert(original, m.title.clone());
        }
        // English translation (the base record is in the original language).
        if let Ok(tr) = self.tvdb_get(&format!("/series/{}/translations/eng", enc(id)), &[]).await {
            let t = at(&tr, "data");
            if !s(at(t, "name")).is_empty() {
                m.title = s(at(t, "name"));
                m.titles.insert("en".into(), m.title.clone());
            }
            if readable(&s(at(t, "overview"))) {
                m.overview = s(at(t, "overview"));
            }
        }
        // The chosen language over it, where there is a text in it.
        let chosen = self.cfg.other_language().and_then(crate::language::tvdb);
        if let Some(code) = chosen
            && let Ok(tr) = self.tvdb_get(&format!("/series/{}/translations/{code}", enc(id)), &[]).await
        {
            let name = s(at(at(&tr, "data"), "name"));
            if let Some(tag) = self.cfg.other_language().filter(|_| !name.is_empty()) {
                m.titles.insert(tag.to_owned(), name);
            }
            let there = s(at(at(&tr, "data"), "overview"));
            if readable(&there) {
                m.overview = there;
            }
        }
        // Artwork: highest score, preferring the chosen language, then English or language-neutral images.
        let mut season_by_id = std::collections::HashMap::new();
        for sn in arr(at(d, "seasons")) {
            let t = s(at(at(sn, "type"), "type"));
            if t.is_empty() || t == "official" || t == "default" {
                let n = i(at(sn, "number")) as i32;
                season_by_id.insert(i(at(sn, "id")), n);
                let img = s(at(sn, "image"));
                if !img.is_empty() {
                    m.season_posters.insert(n, img);
                }
            }
        }
        let art = arr(at(d, "artworks"));
        for a in art {
            match i(at(a, "type")) {
                1 => m.banners.push(s(at(a, "image"))),
                23 => m.logos.push(s(at(a, "image"))),
                _ => {}
            }
        }
        let mut posters: Vec<(String, f64)> = vec![];
        let mut backdrops: Vec<(String, f64)> = vec![];
        let mut best: std::collections::HashMap<i64, f64> = std::collections::HashMap::new();
        let mut season_best: std::collections::HashMap<i32, f64> = std::collections::HashMap::new();
        for a in art {
            let image = s(at(a, "image"));
            if image.is_empty() {
                continue;
            }
            let mut score = f(at(a, "score"));
            let lang = s(at(a, "language"));
            if lang.is_empty() || lang == "eng" {
                score += 1e9;
            }
            if chosen == Some(lang.as_str()) {
                score += 2e9;
            }
            let t = i(at(a, "type"));
            match t {
                TVDB_ART_POSTER | TVDB_ART_BACKGROUND => {
                    if t == TVDB_ART_POSTER {
                        posters.push((image.clone(), score));
                    } else {
                        backdrops.push((image.clone(), score));
                    }
                    if score > best.get(&t).copied().unwrap_or(0.0) {
                        best.insert(t, score);
                        if t == TVDB_ART_POSTER { m.poster = image } else { m.backdrop = image }
                    }
                }
                TVDB_ART_SEASON_POSTER => {
                    if let Some(n) = season_by_id.get(&i(at(a, "seasonId"))).copied()
                        && score > season_best.get(&n).copied().unwrap_or(0.0)
                    {
                        season_best.insert(n, score);
                        m.season_posters.insert(n, image);
                    }
                }
                _ => {}
            }
        }
        posters.sort_by(|a, b| b.1.total_cmp(&a.1));
        backdrops.sort_by(|a, b| b.1.total_cmp(&a.1));
        m.posters = posters.into_iter().map(|(u, _)| u).collect();
        m.backdrops = backdrops.into_iter().map(|(u, _)| u).collect();
        if let Some(b) = m.banners.first() {
            m.banner = b.clone();
        }
        if let Some(l) = m.logos.first() {
            m.logo = l.clone();
        }
        Ok(m)
    }

    /// Every episode in aired order, keyed by season and number.
    pub(crate) async fn tvdb_episodes(&self, id: &str) -> Result<Episodes> {
        let mut out = Episodes::new();
        for page in 0..50 {
            let p = page.to_string();
            let r = match self.tvdb_get(&format!("/series/{}/episodes/default/eng", enc(id)), &[("page", &p)]).await {
                Ok(r) => r,
                Err(e) if page == 0 => return Err(e),
                Err(_) => break,
            };
            let list = arr(at(at(&r, "data"), "episodes"));
            for e in list {
                let (season, number) = (i(at(e, "seasonNumber")) as i32, i(at(e, "number")) as i32);
                out.insert(
                    (season, number),
                    EpisodeMeta {
                        id: s(at(e, "id")),
                        season,
                        number,
                        title: s(at(e, "name")),
                        overview: s(at(e, "overview")),
                        aired: s(at(e, "aired")),
                        runtime_min: i(at(e, "runtime")) as i32,
                        image: s(at(e, "image")),
                        ..Default::default()
                    },
                );
            }
            if s(at(at(&r, "links"), "next")).is_empty() || list.is_empty() {
                break;
            }
        }
        if let Some(code) = self.cfg.other_language().and_then(crate::language::tvdb) {
            for page in 0..50 {
                let p = page.to_string();
                let path = format!("/series/{}/episodes/default/{code}", enc(id));
                let Ok(r) = self.tvdb_get(&path, &[("page", &p)]).await else { break };
                let list = arr(at(at(&r, "data"), "episodes"));
                for e in list {
                    let key = (i(at(e, "seasonNumber")) as i32, i(at(e, "number")) as i32);
                    let Some(episode) = out.get_mut(&key) else { continue };
                    let (title, overview) = (s(at(e, "name")), s(at(e, "overview")));
                    if !title.is_empty() {
                        episode.title = title;
                    }
                    if readable(&overview) {
                        episode.overview = overview;
                    }
                }
                if s(at(at(&r, "links"), "next")).is_empty() || list.is_empty() {
                    break;
                }
            }
        }
        Ok(out)
    }

    /// A series' people alone, for a show matched before credits existed.
    pub(crate) async fn tvdb_series_people(
        &self,
        id: &str,
    ) -> Result<(Vec<CreditIn>, std::collections::BTreeMap<String, Vec<CreditIn>>)> {
        let out = self.tvdb_get(&format!("/series/{}/extended", enc(id)), &[("short", "false")]).await?;
        Ok(tvdb_people(arr(at(at(&out, "data"), "characters"))))
    }
}

/// TheTVDB's people type numbers, for a record without the name.
fn people_type(n: i64) -> &'static str {
    match n {
        1 => "Director",
        2 => "Writer",
        3 => "Actor",
        4 => "Guest Star",
        5 => "Crew",
        6 => "Creator",
        7 => "Producer",
        8 => "Showrunner",
        9 => "Musical Guest",
        10 => "Host",
        11 => "Executive Producer",
        _ => "",
    }
}

/// Sorts a series' "characters" (TheTVDB's word for every person in it) into the show's people
/// and, by episode id, the guest stars and crew of its episodes. The map is never missing: a
/// series read names who is in which episode, even when that is nobody.
pub fn tvdb_people(chars: &[Value]) -> (Vec<CreditIn>, std::collections::BTreeMap<String, Vec<CreditIn>>) {
    let mut show: Vec<CreditIn> = Vec::new();
    let mut episodes: std::collections::BTreeMap<String, Vec<CreditIn>> = std::collections::BTreeMap::new();
    let mut orders: Vec<i32> = Vec::new();
    for (idx, c) in chars.iter().enumerate() {
        if idx == MAX_CREDITS_PER_TITLE * 2 {
            break;
        }
        let mut typ = s(at(c, "peopleType")).trim().to_string();
        if typ.is_empty() {
            typ = people_type(i(at(c, "type"))).to_string();
        }
        let mut ep = s(at(c, "episodeId")).trim().to_string();
        if ep == "0" {
            ep.clear();
        }
        let sort = i(at(c, "sort")) as i32;
        let mut input = CreditIn {
            name: s(at(c, "personName")),
            ids: PersonIds { tvdb: s(at(c, "peopleId")).trim().to_string(), ..Default::default() },
            photo: web_url(&s(at(c, "personImgURL"))),
            order: sort,
            ..Default::default()
        };
        let name = s(at(c, "name"));
        match typ.to_lowercase().replace(' ', "").as_str() {
            "actor" => {
                input.role = Role::Cast;
                input.character = name;
            }
            "host" => {
                input.role = Role::Cast;
                input.character = if name.is_empty() { "Host".into() } else { name };
            }
            "gueststar" | "musicalguest" => {
                input.role = Role::Guest;
                input.character = name;
            }
            "" => continue,
            _ => {
                input.role = Role::Crew;
                input.job = typ.clone();
            }
        }
        if !ep.is_empty() {
            if input.role == Role::Cast {
                input.role = Role::Guest; // an actor named for one episode is in that episode
            }
            episodes.entry(ep).or_default().push(input);
        } else if input.role == Role::Guest {
            // A guest star of no episode in particular has nowhere to be shown.
        } else {
            if input.role == Role::Cast {
                orders.push(sort);
            }
            show.push(input);
        }
    }
    // The cast in TheTVDB's order: its sort numbers, or the order it lists them in.
    let any = orders.iter().any(|o| *o > 0);
    for (n, c) in show.iter_mut().filter(|c| c.role == Role::Cast).enumerate() {
        c.order = if any && n < orders.len() { orders[n] } else { n as i32 };
    }
    (show, episodes)
}
