// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! TMDB: films (LIB-035), shows, artwork choices (LIB-121), credits (LIB-122) and the IMDb finder.
//! Attribution is required by TMDB's terms ("This product uses the TMDB API but is not endorsed
//! or certified by TMDB").

use std::collections::BTreeMap;

use serde_json::Value;

use crate::certificate::pick_certificate;
use crate::error::{Error, Result};
use crate::fetch::Request;
use crate::jv::{arr, at, i, positive, s};
use crate::model::{Candidate, CreditIn, Details, EpisodeMeta, Episodes, Kind, PersonIds, Role, Source};
use crate::sources::Sources;
use crate::text::{readable, year_of};

/// A title's names by language: English as asked for, the original, and every translation that has one. TMDB leaves the
/// name of a translation empty when it is the original's.
fn titles_of(m: &Value, key: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for t in arr(at(at(m, "translations"), "translations")) {
        let (language, region, name) = (s(at(t, "iso_639_1")), s(at(t, "iso_3166_1")), s(at(at(t, "data"), key)));
        if name.is_empty() || language.is_empty() {
            continue;
        }
        // The first of a language stands for all of it; one of another country is kept when it says something else.
        match out.get(&language) {
            None => drop(out.insert(language, name)),
            Some(first) if *first != name && !region.is_empty() => {
                drop(out.insert(format!("{language}-{region}"), name))
            }
            Some(_) => {}
        }
    }
    let (language, original, english) =
        (s(at(m, "original_language")), s(at(m, &format!("original_{key}"))), s(at(m, key)));
    // A title without an English name is answered with its original one.
    if !english.is_empty() && (english != original || language == "en") {
        out.insert("en".into(), english);
    }
    if !language.is_empty() && !original.is_empty() {
        out.insert(language, original);
    }
    out
}

impl Sources {
    /// The address of a picture at TMDB: `size` is `w500`, `w1280`, `w185`...
    pub(crate) fn tmdb_img(&self, size: &str, path: &str) -> String {
        if path.is_empty() { String::new() } else { format!("{}{size}{path}", self.cfg.urls.tmdb_image) }
    }

    /// One GET. TMDB hands out two credentials on the same page: the short v3 "API key" and the
    /// long v4 "API Read Access Token". Either works. Errors never hold the address: it holds the key.
    pub(crate) async fn tmdb_get(&self, path: &str, query: &[(&str, &str)]) -> Result<Value> {
        let key = self.cfg.tmdb().ok_or_else(|| Error::NotAvailable("TMDB".into()))?;
        let bearer = key.expose().starts_with("eyJ");
        // The serializer isn't Sync, so it is finished in its own block: held across an await, it would make every
        // future above this one unable to move between threads.
        let query = {
            let mut q = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in query {
                q.append_pair(k, v);
            }
            if !bearer {
                q.append_pair("api_key", key.expose());
            }
            q.finish()
        };
        let mut req = Request::get(format!("{}{path}?{query}", self.cfg.urls.tmdb))
            .limits(crate::limits::TMDB)
            .timeout(std::time::Duration::from_secs(15));
        if bearer {
            req = req.header("Authorization", &format!("Bearer {}", key.expose()));
        }
        req = req.header("Accept", "application/json");
        match self.json("TMDB", req).await {
            Err(Error::Status { source_name, status, detail }) => {
                Err(Error::Status { source_name, status, detail: key.scrub(&detail) })
            }
            r => r,
        }
    }

    /// Checks the key with a cheap request (for the setup wizard).
    pub async fn check_tmdb(&self) -> Result<()> {
        self.tmdb_get("/configuration", &[]).await.map(|_| ())
    }

    fn tmdb_candidate(&self, r: &Value, source: Source, kind: Kind, title_key: &str, date_key: &str) -> Candidate {
        let mut c = Candidate::new(source, i(at(r, "id")).to_string(), kind, s(at(r, title_key)));
        c.year = year_of(&s(at(r, date_key)));
        c.rating = positive(at(r, "vote_average"));
        c.overview = s(at(r, "overview"));
        c.poster = self.tmdb_img("w500", &s(at(r, "poster_path")));
        c
    }

    pub(crate) fn tmdb_movie_candidate(&self, r: &Value) -> Candidate {
        self.tmdb_candidate(r, Source::Tmdb, Kind::Movie, "title", "release_date")
    }

    pub(crate) async fn tmdb_search_movies(&self, q: &str) -> Result<Vec<Candidate>> {
        let v = self.tmdb_get("/search/movie", &[("query", q), ("include_adult", "false")]).await?;
        Ok(arr(at(&v, "results"))
            .iter()
            .map(|r| self.tmdb_candidate(r, Source::Tmdb, Kind::Movie, "title", "release_date"))
            .collect())
    }

    pub(crate) async fn tmdb_search_shows(&self, q: &str) -> Result<Vec<Candidate>> {
        let v = self.tmdb_get("/search/tv", &[("query", q), ("include_adult", "false")]).await?;
        Ok(arr(at(&v, "results"))
            .iter()
            .map(|r| self.tmdb_candidate(r, Source::TmdbTv, Kind::Show, "name", "first_air_date"))
            .collect())
    }

    /// Finds a title by its IMDb id.
    pub(crate) async fn tmdb_find_external(&self, id: &str) -> Result<Vec<Candidate>> {
        let v = self.tmdb_get(&format!("/find/{}", enc(id)), &[("external_source", "imdb_id")]).await?;
        let mut out: Vec<Candidate> = arr(at(&v, "movie_results"))
            .iter()
            .map(|r| self.tmdb_candidate(r, Source::Tmdb, Kind::Movie, "title", "release_date"))
            .collect();
        out.extend(
            arr(at(&v, "tv_results"))
                .iter()
                .map(|r| self.tmdb_candidate(r, Source::TmdbTv, Kind::Show, "name", "first_air_date")),
        );
        Ok(out)
    }

    fn add_images(&self, d: &mut Details, images: &Value) {
        let path = |x: &Value| s(at(x, "file_path"));
        d.posters.extend(arr(at(images, "posters")).iter().map(|p| self.tmdb_img("w500", &path(p))));
        d.backdrops.extend(arr(at(images, "backdrops")).iter().map(|p| self.tmdb_img("w1280", &path(p))));
        d.logos.extend(arr(at(images, "logos")).iter().map(|p| self.tmdb_img("w500", &path(p))));
        if d.logo.is_empty() && !d.logos.is_empty() {
            d.logo = d.logos[0].clone();
        }
    }

    fn names(&self, v: &Value) -> Vec<String> {
        arr(v).iter().map(|g| s(at(g, "name"))).collect()
    }

    /// A film in full (LIB-035): plot, genres, rating, runtime, studios, cast and crew, images.
    pub(crate) async fn tmdb_movie(&self, id: &str) -> Result<Details> {
        let m = self
            .tmdb_get(
                &format!("/movie/{}", enc(id)),
                &[
                    ("append_to_response", "release_dates,credits,images,translations"),
                    ("include_image_language", "en,null"),
                ],
            )
            .await?;
        let mid = i(at(&m, "id"));
        let mut d = Details {
            source: Some(Source::Tmdb),
            id: if mid > 0 { mid.to_string() } else { id.to_string() },
            kind: Some(Kind::Movie),
            title: s(at(&m, "title")),
            year: year_of(&s(at(&m, "release_date"))),
            overview: s(at(&m, "overview")),
            tagline: s(at(&m, "tagline")),
            rating: positive(at(&m, "vote_average")),
            runtime_min: i(at(&m, "runtime")) as i32,
            poster: self.tmdb_img("w500", &s(at(&m, "poster_path"))),
            backdrop: self.tmdb_img("w1280", &s(at(&m, "backdrop_path"))),
            genres: self.names(at(&m, "genres")),
            studios: self.names(at(&m, "production_companies")),
            ..Default::default()
        };
        d.url = crate::matching::source_url(&Source::Tmdb, id);
        d.titles = titles_of(&m, "title");
        let credits = at(&m, "credits");
        d.director = director_names(credits);
        d.credits = person_list(credits, Role::Cast, self);
        d.credits_read = true;
        d.series = s(at(at(&m, "belongs_to_collection"), "name"));
        d.content_rating = pick_certificate(&self.cfg.rating_country, |iso| {
            for r in arr(at(at(&m, "release_dates"), "results")) {
                if s(at(r, "iso_3166_1")) == iso {
                    for rd in arr(at(r, "release_dates")) {
                        let c = s(at(rd, "certification"));
                        if !c.is_empty() {
                            return c;
                        }
                    }
                }
            }
            String::new()
        });
        self.add_images(&mut d, at(&m, "images"));
        self.tmdb_localize(&format!("/movie/{}", enc(id)), &mut d).await;
        Ok(d)
    }

    /// A show in full.
    pub(crate) async fn tmdb_show(&self, id: &str) -> Result<Details> {
        let m = self
            .tmdb_get(
                &format!("/tv/{}", enc(id)),
                &[
                    ("append_to_response", "content_ratings,images,aggregate_credits,credits,translations"),
                    ("include_image_language", "en,null"),
                ],
            )
            .await?;
        let mid = i(at(&m, "id"));
        let mut d = Details {
            source: Some(Source::TmdbTv),
            id: if mid > 0 { mid.to_string() } else { id.to_string() },
            kind: Some(Kind::Show),
            title: s(at(&m, "name")),
            year: year_of(&s(at(&m, "first_air_date"))),
            overview: s(at(&m, "overview")),
            tagline: s(at(&m, "tagline")),
            rating: positive(at(&m, "vote_average")),
            poster: self.tmdb_img("w500", &s(at(&m, "poster_path"))),
            backdrop: self.tmdb_img("w1280", &s(at(&m, "backdrop_path"))),
            genres: self.names(at(&m, "genres")),
            studios: self.names(at(&m, "production_companies")),
            ..Default::default()
        };
        d.url = crate::matching::source_url(&Source::TmdbTv, id);
        d.titles = titles_of(&m, "name");
        d.status = match s(at(&m, "status")).as_str() {
            "Returning Series" => "Continuing".into(),
            other => other.to_string(),
        };
        d.network = arr(at(&m, "networks")).first().map(|n| s(at(n, "name"))).unwrap_or_default();
        let creators = arr(at(&m, "created_by"));
        d.director = creators.iter().map(|c| s(at(c, "name"))).collect::<Vec<_>>().join(", ");
        d.credits = self.tmdb_show_credits(at(&m, "aggregate_credits"), at(&m, "credits"), creators);
        d.credits_read = true;
        d.content_rating = pick_certificate(&self.cfg.rating_country, |iso| {
            arr(at(at(&m, "content_ratings"), "results"))
                .iter()
                .find(|r| s(at(r, "iso_3166_1")) == iso)
                .map(|r| s(at(r, "rating")))
                .unwrap_or_default()
        });
        for sn in arr(at(&m, "seasons")) {
            let p = s(at(sn, "poster_path"));
            if !p.is_empty() {
                d.season_posters.insert(i(at(sn, "season_number")) as i32, self.tmdb_img("w500", &p));
            }
        }
        self.add_images(&mut d, at(&m, "images"));
        self.tmdb_localize(&format!("/tv/{}", enc(id)), &mut d).await;
        Ok(d)
    }

    /// Lays what TMDB has in the chosen language over a film or show read in English. What it lacks stays, and so
    /// does everything when it can't answer.
    async fn tmdb_localize(&self, path: &str, d: &mut Details) {
        let Some(tag) = self.cfg.other_language() else { return };
        let query = [
            ("language", crate::language::tmdb(tag)),
            ("append_to_response", "images"),
            ("include_image_language", crate::language::short(tag)),
        ];
        let Ok(m) = self.tmdb_get(path, &query).await else { return };
        for (text, key) in [(&mut d.overview, "overview"), (&mut d.tagline, "tagline")] {
            let there = s(at(&m, key));
            if readable(&there) {
                *text = there;
            }
        }
        let posters: Vec<String> = arr(at(at(&m, "images"), "posters"))
            .iter()
            .filter(|p| s(at(p, "iso_639_1")) == crate::language::short(tag))
            .map(|p| self.tmdb_img("w500", &s(at(p, "file_path"))))
            .filter(|u| !u.is_empty())
            .collect();
        if let Some(first) = posters.first() {
            d.poster = first.clone();
            d.posters.retain(|p| !posters.contains(p));
            d.posters.splice(0..0, posters);
        }
        for sn in arr(at(&m, "seasons")) {
            let p = s(at(sn, "poster_path"));
            if !p.is_empty() {
                d.season_posters.insert(i(at(sn, "season_number")) as i32, self.tmdb_img("w500", &p));
            }
        }
    }

    /// A show's episodes, read a season at a time (at most 100 seasons).
    pub(crate) async fn tmdb_episodes(&self, id: &str) -> Result<Episodes> {
        let m = self.tmdb_get(&format!("/tv/{}", enc(id)), &[]).await?;
        let mut out = Episodes::new();
        for sn in arr(at(&m, "seasons")).iter().take(100) {
            let n = i(at(sn, "season_number")) as i32;
            let season = self.tmdb_get(&format!("/tv/{}/season/{n}", enc(id)), &[]).await?;
            for e in arr(at(&season, "episodes")) {
                let number = i(at(e, "episode_number")) as i32;
                // Who is in it and who made it: the season's answer has both.
                let people = serde_json::json!({"guest_stars": at(e, "guest_stars"), "crew": at(e, "crew")});
                out.insert(
                    (n, number),
                    EpisodeMeta {
                        id: i(at(e, "id")).to_string(),
                        season: n,
                        number,
                        title: s(at(e, "name")),
                        overview: s(at(e, "overview")),
                        aired: s(at(e, "air_date")),
                        runtime_min: i(at(e, "runtime")) as i32,
                        image: self.tmdb_img("w500", &s(at(e, "still_path"))),
                        credits: person_list(&people, Role::Guest, self),
                        credits_read: true,
                    },
                );
            }
            if let Some(tag) = self.cfg.other_language() {
                let query = [("language", crate::language::tmdb(tag))];
                let Ok(there) = self.tmdb_get(&format!("/tv/{}/season/{n}", enc(id)), &query).await else { continue };
                for e in arr(at(&there, "episodes")) {
                    let number = i(at(e, "episode_number")) as i32;
                    let Some(episode) = out.get_mut(&(n, number)) else { continue };
                    let (title, overview) = (s(at(e, "name")), s(at(e, "overview")));
                    if !title.is_empty() && !crate::language::placeholder(&title, number, &episode.title) {
                        episode.title = title;
                    }
                    if readable(&overview) {
                        episode.overview = overview;
                    }
                }
            }
        }
        Ok(out)
    }

    /// A film's cast and crew alone, for a film matched before credits existed (LIB-122).
    pub async fn tmdb_movie_credits(&self, id: &str) -> Result<Vec<CreditIn>> {
        let c = self.tmdb_get(&format!("/movie/{}/credits", enc(id)), &[]).await?;
        Ok(person_list(&c, Role::Cast, self))
    }

    /// A show's people: its regular cast over every season (aggregate credits, which also count
    /// the regulars of seasons past), the crew it names as the show's own, and its creators.
    fn tmdb_show_credits(&self, aggregate: &Value, current: &Value, creators: &[Value]) -> Vec<CreditIn> {
        let cast = if arr(at(aggregate, "cast")).is_empty() { at(current, "cast") } else { at(aggregate, "cast") };
        let both = serde_json::json!({"cast": cast, "crew": at(current, "crew")});
        let mut out = person_list(&both, Role::Cast, self);
        for c in creators {
            out.push(CreditIn {
                name: s(at(c, "name")),
                ids: PersonIds { tmdb: number_id(i(at(c, "id"))), ..Default::default() },
                photo: self.tmdb_profile(&s(at(c, "profile_path"))),
                role: Role::Crew,
                department: "Writing".into(),
                job: "Creator".into(),
                ..Default::default()
            });
        }
        out
    }

    /// The address of a person's picture at TMDB, at the size a row of faces needs.
    pub(crate) fn tmdb_profile(&self, p: &str) -> String {
        if p.starts_with('/') { self.tmdb_img("w185", p) } else { String::new() }
    }
}

/// A path piece, escaped.
pub(crate) fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect::<String>().replace('+', "%20")
}

/// An id a source sends as a number, as text; 0 is none.
pub(crate) fn number_id(n: i64) -> String {
    if n <= 0 { String::new() } else { n.to_string() }
}

/// The film's directors, for the Director field.
fn director_names(credits: &Value) -> String {
    arr(at(credits, "crew"))
        .iter()
        .filter(|p| s(at(p, "job")) == "Director")
        .map(|p| s(at(p, "name")))
        .collect::<Vec<_>>()
        .join(", ")
}

/// One TMDB person as credits: one for each part played or job done.
fn person_in(p: &Value, role: Role, src: &Sources) -> Vec<CreditIn> {
    let base = CreditIn {
        name: s(at(p, "name")),
        ids: PersonIds { tmdb: number_id(i(at(p, "id"))), ..Default::default() },
        photo: src.tmdb_profile(&s(at(p, "profile_path"))),
        role,
        order: i(at(p, "order")) as i32,
        ..Default::default()
    };
    let mut out = Vec::new();
    if role == Role::Crew {
        let jobs: Vec<String> = if arr(at(p, "jobs")).is_empty() {
            vec![s(at(p, "job"))]
        } else {
            arr(at(p, "jobs")).iter().map(|j| s(at(j, "job"))).collect()
        };
        for j in jobs {
            out.push(CreditIn { department: s(at(p, "department")), job: j, ..base.clone() });
        }
    } else {
        let chars: Vec<String> = if arr(at(p, "roles")).is_empty() {
            vec![s(at(p, "character"))]
        } else {
            arr(at(p, "roles")).iter().map(|r| s(at(r, "character"))).collect()
        };
        for ch in chars {
            out.push(CreditIn { character: ch, ..base.clone() });
        }
    }
    out
}

/// Everyone in TMDB's credits: the cast in `cast_role`, then the guest stars and the crew.
fn person_list(c: &Value, cast_role: Role, src: &Sources) -> Vec<CreditIn> {
    let mut out = Vec::new();
    for p in arr(at(c, "cast")) {
        out.extend(person_in(p, cast_role, src));
    }
    for p in arr(at(c, "guest_stars")) {
        out.extend(person_in(p, Role::Guest, src));
    }
    for p in arr(at(c, "crew")) {
        out.extend(person_in(p, Role::Crew, src));
    }
    out
}
