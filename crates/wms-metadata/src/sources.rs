// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! [`Sources`]: every metadata service behind one object (LIB-032, LIB-036 to LIB-041).
//!
//! Built from a [`Config`] and a [`Fetch`]. It searches every source at once (each with its own
//! time limit, so one slow source holds up nobody), scores and orders what comes back, reads one
//! title's details, a show's episodes, artwork, credits, logos and listings.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::clean::{clean_candidate, clean_details};
use crate::config::Config;
use crate::error::{Error, Result};
use crate::fetch::{Fetch, Request, Response};
use crate::matching::{
    AUTO_MATCH_SCORE, MatchRef, parse_match_ref, parse_name, score_match, search_tries, valid_provider_id,
};
use crate::merge::{TitleKind, TitleState};
use crate::model::{Candidate, Details, Episodes, Kind, LibType, Source};

/// Each source's own time limit during a search.
pub const SOURCE_TIME_LIMIT: Duration = Duration::from_secs(25);

/// The most results one search keeps.
pub const MAX_RESULTS: usize = 60;

/// One service a title can be searched in.
#[derive(Debug, Clone)]
pub(crate) enum Svc {
    Agent(crate::agents::Agent),
    TmdbMovies,
    TmdbShows,
    Tvdb,
    Tvmaze,
    Anilist,
    Wikidata,
}

impl Svc {
    pub(crate) fn label(&self) -> String {
        match self {
            Svc::Agent(a) => a.name.clone(),
            Svc::TmdbMovies | Svc::TmdbShows => "TMDB".into(),
            Svc::Tvdb => "TheTVDB".into(),
            Svc::Tvmaze => "TVmaze".into(),
            Svc::Anilist => "AniList".into(),
            Svc::Wikidata => "Wikidata".into(),
        }
    }
}

/// Spaces out the requests to one service.
#[derive(Default)]
pub(crate) struct Gate(Mutex<Option<Instant>>);

impl Gate {
    pub(crate) async fn pass(&self, gap: Duration) {
        if gap.is_zero() {
            return;
        }
        let wait = {
            let Ok(mut next) = self.0.lock() else { return };
            let now = Instant::now();
            let at = next.map_or(now, |n| n.max(now));
            *next = Some(at + gap);
            at.saturating_duration_since(now)
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }
}

#[derive(Default)]
pub(crate) struct Gates {
    pub anilist: Gate,
    pub tvmaze: Gate,
    pub wikimedia: Gate,
}

/// What to search for: the title's file name and what is known of it, or what someone typed.
#[derive(Debug, Clone)]
pub struct SearchQuery {
    /// Film, show or episode.
    pub title_kind: TitleKind,
    /// The library's type.
    pub lib: LibType,
    /// What someone typed: a name, a name and a year, or an exact id or address. Empty for an
    /// automatic search (which then also retries without the first words).
    pub typed: String,
    /// The name the file or folder suggests.
    pub file_name: String,
    /// The year the file suggests.
    pub file_year: Option<i32>,
    /// A year chosen in the search box; wins over every other year.
    pub year: Option<i32>,
    /// The name the owner or an NFO gave, which is then what is compared.
    pub own_name: Option<String>,
    /// A year the owner or a file beside it gave (one a match gave says nothing).
    pub own_year: Option<i32>,
}

impl SearchQuery {
    /// An automatic search for a name and year, as for a new title.
    pub fn auto(title_kind: TitleKind, lib: LibType, name: &str, year: Option<i32>) -> Self {
        SearchQuery {
            title_kind,
            lib,
            typed: String::new(),
            file_name: name.to_string(),
            file_year: year,
            year: None,
            own_name: None,
            own_year: None,
        }
    }

    /// A typed search.
    pub fn typed(title_kind: TitleKind, lib: LibType, typed: &str, year: Option<i32>) -> Self {
        SearchQuery { typed: typed.to_string(), year, ..SearchQuery::auto(title_kind, lib, "", None) }
    }

    /// The search for a stored title: the name its file suggests, unless the owner or an NFO set
    /// the name; a year from a file beside it, typed, or kept from before counts like one in the
    /// file's name, but one a match gave says nothing about whether that match was right.
    pub fn for_title(t: &TitleState, lib: LibType, file_name: &str, file_year: Option<i32>) -> Self {
        let name_src = t.meta.sources.get("title");
        let own_name = matches!(name_src, Some(Source::You | Source::Nfo)).then(|| t.field("title").to_string());
        let year_src = t.source_of("year");
        let stored = t.field("year").parse::<i32>().ok();
        let own_year = match &year_src {
            Some(s) if s.is_service() && *s != Source::Saved => None,
            _ => stored,
        };
        SearchQuery {
            title_kind: t.kind,
            lib,
            typed: String::new(),
            file_name: file_name.to_string(),
            file_year,
            year: None,
            own_name,
            own_year,
        }
    }
}

/// The answer to a search.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SearchResult {
    /// What was found, best first.
    pub results: Vec<Candidate>,
    /// Sources that couldn't answer, so an empty list isn't taken for "nothing exists".
    pub warnings: Vec<String>,
    /// Who was asked, for saying so.
    pub sources: Vec<String>,
    /// An exact id was asked for.
    pub exact: bool,
}

/// What the sources remember between two uses: when each service may be asked again, a sign-in, and what was answered
/// a moment ago. A server builds its [`Sources`] anew whenever it needs them, as the settings are then, and gives each
/// the same one of these: what a search found can then be chosen in the next request.
#[derive(Default)]
pub struct Kept {
    pub(crate) gates: Gates,
    pub(crate) tvdb_token: Mutex<HashMap<String, (String, Instant)>>,
    pub(crate) agent_answers: Mutex<HashMap<String, (crate::agents::AgentResult, Instant)>>,
    pub(crate) commons_cache: Mutex<HashMap<String, (Instant, Option<crate::wikidata::CommonsPicture>)>>,
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept").finish_non_exhaustive()
    }
}

/// All the sources.
pub struct Sources {
    pub(crate) cfg: Config,
    pub(crate) http: Arc<dyn Fetch>,
    pub(crate) kept: Arc<Kept>,
    pub(crate) watch: Arc<dyn crate::listings::WatchStore>,
}

impl Sources {
    /// Asks one custom agent about a title, and keeps nothing. Also how the settings page tries an agent.
    pub async fn ask_agent(
        &self,
        a: &crate::agents::Agent,
        title: &str,
        year: Option<i32>,
        lib_word: &str,
    ) -> Result<crate::agents::AgentResult> {
        let res = self.http.fetch(a.request(title, year, lib_word)).await?;
        crate::agents::read_answer(a, &res)
    }

    /// The custom agents that serve a type of library, in the owner's order.
    pub fn agents_for<'a>(&'a self, lib_word: &'a str) -> impl Iterator<Item = &'a crate::agents::Agent> {
        self.cfg.agents.iter().filter(move |a| a.serves(lib_word))
    }

    /// The request for a picture this source named. One on a custom agent's own server is asked for as the agent is,
    /// with its key, and may be on the home network. Any other comes from the internet only.
    pub fn picture_request(&self, source: Option<&Source>, url: &str) -> Request {
        source
            .and_then(|s| self.svc_named(s))
            .and_then(|svc| if let Svc::Agent(a) = svc { a.picture_request(url) } else { None })
            .unwrap_or_else(|| Request::get(url))
    }

    /// Asks a custom agent about a title; its answer is kept ten minutes, so choosing it is quick.
    pub(crate) async fn agent_search(
        &self,
        a: &crate::agents::Agent,
        q: &str,
        year: Option<i32>,
        lib_word: &str,
    ) -> Result<Vec<Candidate>> {
        let r = self.ask_agent(a, q, year, lib_word).await?;
        let id = if r.id.is_empty() { q.to_string() } else { r.id.clone() };
        let mut c = Candidate::new(a.source(), id.clone(), Kind::Movie, r.title.clone());
        c.year = (r.year > 1800 && r.year < 3000).then_some(r.year);
        c.rating = (r.rating > 0.0 && r.rating <= 10.0).then_some(r.rating);
        c.overview = r.overview.clone();
        c.poster = crate::text::web_url(&r.poster);
        if let Ok(mut m) = self.kept.agent_answers.lock() {
            m.retain(|_, (_, t)| t.elapsed() < Duration::from_secs(600));
            m.insert(format!("{}|{}|{id}", a.id, a.url), (r, Instant::now()));
        }
        Ok(vec![c])
    }

    /// What an agent answered a moment ago for this id.
    pub(crate) fn agent_details(&self, a: &crate::agents::Agent, id: &str) -> Result<Details> {
        let r = self
            .kept
            .agent_answers
            .lock()
            .ok()
            .and_then(|m| m.get(&format!("{}|{}|{id}", a.id, a.url)).map(|(r, _)| r.clone()))
            .ok_or(Error::NotFound)?;
        Ok(Details {
            source: Some(a.source()),
            id: id.to_string(),
            kind: Some(Kind::Movie),
            title: r.title,
            year: (r.year > 1800 && r.year < 3000).then_some(r.year),
            overview: r.overview,
            tagline: r.tagline,
            genres: r.genres,
            rating: (r.rating > 0.0 && r.rating <= 10.0).then_some(r.rating),
            content_rating: r.content_rating,
            studios: if r.studio.is_empty() { vec![] } else { vec![r.studio] },
            runtime_min: r.runtime_minutes,
            poster: r.poster,
            backdrop: r.backdrop,
            ..Default::default()
        })
    }

    /// Builds the sources over a way to reach the internet.
    pub fn new(cfg: Config, http: Arc<dyn Fetch>) -> Self {
        Sources { cfg, http, kept: Arc::default(), watch: Arc::new(crate::listings::MemoryWatchStore::default()) }
    }

    /// Uses this store for kept where-to-watch answers (the library keeps them in its database).
    pub fn with_watch_store(mut self, store: Arc<dyn crate::listings::WatchStore>) -> Self {
        self.watch = store;
        self
    }

    /// Uses what earlier sources remembered.
    pub fn with_kept(mut self, kept: Arc<Kept>) -> Self {
        self.kept = kept;
        self
    }

    /// The settings it was built from.
    pub fn config(&self) -> &Config {
        &self.cfg
    }

    /// One request, its answer read as loose JSON. 404 is `NotFound`; other failures say who and
    /// what status, never the address.
    pub(crate) async fn json(&self, who: &'static str, req: Request) -> Result<Value> {
        let res = self.send(who, req).await?;
        serde_json::from_slice(&res.body).map_err(|_| Error::Parse { source_name: who })
    }

    pub(crate) async fn send(&self, who: &'static str, req: Request) -> Result<Response> {
        let res = self.http.fetch(req).await?;
        match res.status {
            200 => Ok(res),
            404 => Err(Error::NotFound),
            status => {
                let detail = String::from_utf8_lossy(&res.body[..res.body.len().min(300)]).trim().to_string();
                let detail = crate::text::clean_text(&crate::text::plain(&detail), 200, false);
                Err(Error::Status {
                    source_name: who,
                    status,
                    detail: if detail.is_empty() { String::new() } else { format!(": {detail}") },
                })
            }
        }
    }

    /// The sources to search for a title, in the order they are believed (LIB-032): the library's
    /// own custom agents; TMDB for films (or Wikidata when there is no TMDB key); TMDB for shows;
    /// TheTVDB when a key is set; TVmaze when on; AniList for anime.
    pub(crate) fn match_sources(&self, kind: TitleKind, lib: LibType, lib_word: &str) -> Vec<Svc> {
        let mut out = Vec::new();
        let tmdb = self.cfg.tmdb().is_some();
        if kind != TitleKind::Show {
            for a in &self.cfg.agents {
                if a.serves(lib_word) {
                    out.push(Svc::Agent(a.clone()));
                }
            }
            if tmdb {
                out.push(Svc::TmdbMovies);
            } else if self.cfg.wikidata_on {
                out.push(Svc::Wikidata);
            }
        }
        if tmdb {
            out.push(Svc::TmdbShows);
        }
        if self.cfg.tvdb_key().is_some() {
            out.push(Svc::Tvdb);
        }
        if self.cfg.tvmaze_on {
            out.push(Svc::Tvmaze);
        }
        if lib == LibType::Anime {
            out.push(Svc::Anilist);
        }
        out
    }

    /// The labels of the sources a title would be searched in.
    pub fn source_labels(&self, kind: TitleKind, lib: LibType, lib_word: &str) -> Vec<String> {
        self.match_sources(kind, lib, lib_word).iter().map(Svc::label).collect()
    }

    /// Finds a source by its name, for applying a choice or a refresh. `None` when it isn't
    /// available (no key, or turned off).
    pub(crate) fn svc_named(&self, source: &Source) -> Option<Svc> {
        match source {
            Source::Tmdb => self.cfg.tmdb().map(|_| Svc::TmdbMovies),
            Source::TmdbTv => self.cfg.tmdb().map(|_| Svc::TmdbShows),
            Source::Tvdb => self.cfg.tvdb_key().map(|_| Svc::Tvdb),
            Source::Tvmaze => self.cfg.tvmaze_on.then_some(Svc::Tvmaze),
            Source::Wikidata => self.cfg.wikidata_on.then_some(Svc::Wikidata),
            Source::Anilist => Some(Svc::Anilist),
            Source::Agent(id) => self.cfg.agents.iter().find(|a| &a.id == id).map(|a| Svc::Agent(a.clone())),
            _ => None,
        }
    }

    /// Whether a source can be asked now.
    pub fn is_available(&self, source: &Source) -> bool {
        self.svc_named(source).is_some()
    }

    async fn svc_search(&self, svc: &Svc, q: &str, year: Option<i32>, lib_word: &str) -> Result<Vec<Candidate>> {
        match svc {
            Svc::Agent(a) => self.agent_search(a, q, year, lib_word).await,
            Svc::TmdbMovies => self.tmdb_search_movies(q).await,
            Svc::TmdbShows => self.tmdb_search_shows(q).await,
            Svc::Tvdb => self.tvdb_candidates(q, year).await,
            Svc::Tvmaze => self.tvmaze_search(q).await,
            Svc::Anilist => self.anilist_search(q).await,
            Svc::Wikidata => self.wikidata_search(q).await,
        }
    }

    pub(crate) async fn svc_details(&self, svc: &Svc, id: &str) -> Result<Details> {
        match svc {
            Svc::Agent(a) => self.agent_details(a, id),
            Svc::TmdbMovies => self.tmdb_movie(id).await,
            Svc::TmdbShows => self.tmdb_show(id).await,
            Svc::Tvdb => self.tvdb_series(id).await,
            Svc::Tvmaze => self.tvmaze_series(id).await,
            Svc::Anilist => self.anilist_series(id).await,
            Svc::Wikidata => self.wikidata_details(id).await,
        }
    }

    /// Everything one service knows about one title, cleaned (LIB-042).
    pub async fn details(&self, source: &Source, id: &str) -> Result<Details> {
        if !valid_provider_id(id) {
            return Err(Error::Refused("that isn't an id".into()));
        }
        let svc = self.svc_named(source).ok_or_else(|| Error::NotAvailable(source.label()))?;
        Ok(clean_details(self.svc_details(&svc, id).await?))
    }

    /// A show's episodes from the service that lists them (TMDB shows, TheTVDB, TVmaze, AniList).
    pub async fn episodes(&self, source: &Source, id: &str) -> Result<Episodes> {
        if !valid_provider_id(id) {
            return Err(Error::Refused("that isn't an id".into()));
        }
        match self.svc_named(source) {
            Some(Svc::TmdbShows) => self.tmdb_episodes(id).await,
            Some(Svc::Tvdb) => self.tvdb_episodes(id).await,
            Some(Svc::Tvmaze) => self.tvmaze_episodes(id).await,
            Some(Svc::Anilist) => self.anilist_episodes(id).await,
            _ => Err(Error::NotAvailable(source.label())),
        }
    }

    /// Searches every source at once for a title, or finds the exact thing if the query is an id
    /// or an address (LIB-039, LIB-040). Sources are asked at the same time, each with its own
    /// time limit, so one being slow only costs its own answers.
    pub async fn search(&self, q: &SearchQuery) -> SearchResult {
        let lib_word = lib_word(q.lib);
        let mut want_name = q.own_name.clone().unwrap_or_else(|| q.file_name.clone());
        let mut want_year = q.file_year.or(q.own_year);
        let typed = q.typed.trim().to_string();
        if let Some(y) = q.year {
            want_year = Some(y);
        }
        let mut res = SearchResult::default();
        if let Some(r) = parse_match_ref(&typed) {
            res.exact = true;
            match self.resolve_ref(&r, q.title_kind).await {
                Ok(list) => {
                    res.results = list;
                    for c in &mut res.results {
                        c.score = 100;
                        c.reasons = vec!["You asked for exactly this".into()];
                    }
                }
                Err(Error::NotFound) => res.warnings.push("Nothing has that id.".into()),
                Err(e) => res.warnings.push(e.to_string()),
            }
            return res;
        }
        let auto = typed.is_empty();
        let mut query = want_name.clone();
        if !auto {
            // Someone typing a name knows what they want, so what they typed is what is compared.
            let (name, year) = parse_name(&typed);
            query = if name.is_empty() { typed.clone() } else { name };
            if let Some(y) = year {
                want_year = Some(y);
            }
            want_name = query.clone();
        }
        if query.is_empty() {
            return res;
        }
        let svcs = self.match_sources(q.title_kind, q.lib, lib_word);
        res.sources = svcs.iter().map(Svc::label).collect();
        let tries = if auto { search_tries(&query) } else { vec![query.clone()] };
        for t in tries {
            self.ask_sources(&svcs, &t, &want_name, want_year, q.lib, lib_word, &mut res).await;
            if !res.results.is_empty() {
                break;
            }
        }
        res.results.sort_by_key(|c| std::cmp::Reverse(c.score)); // stable: ties keep the source order
        res
    }

    #[allow(clippy::too_many_arguments)]
    async fn ask_sources(
        &self,
        svcs: &[Svc],
        query: &str,
        want_name: &str,
        want_year: Option<i32>,
        lib: LibType,
        lib_word: &str,
        res: &mut SearchResult,
    ) {
        let futs = svcs.iter().map(|svc| async move {
            match tokio::time::timeout(SOURCE_TIME_LIMIT, self.svc_search(svc, query, want_year, lib_word)).await {
                Ok(r) => r,
                Err(_) => Err(Error::Fetch(crate::fetch::FetchError::Timeout)),
            }
        });
        let answers = futures_util::future::join_all(futs).await;
        let mut seen: HashSet<String> = res.results.iter().map(|c| format!("{}|{}", c.source, c.id)).collect();
        for (svc, ans) in svcs.iter().zip(answers) {
            let list = match ans {
                Ok(l) => l,
                Err(Error::NotFound) => continue,
                Err(_) => {
                    let w = format!("{} couldn't answer just now.", svc.label());
                    if !res.warnings.contains(&w) {
                        res.warnings.push(w);
                    }
                    continue;
                }
            };
            for mut c in list {
                if res.results.len() >= MAX_RESULTS {
                    break;
                }
                clean_candidate(&mut c);
                let k = format!("{}|{}", c.source, c.id);
                if c.title.is_empty() || !seen.insert(k) {
                    continue;
                }
                let (score, why) = score_match(want_name, want_year, lib, &c.title, c.year, c.kind);
                c.score = score;
                c.reasons = why;
                res.results.push(c);
            }
        }
    }

    /// Finds what an id or address means.
    async fn resolve_ref(&self, r: &MatchRef, kind: TitleKind) -> Result<Vec<Candidate>> {
        if r.source == "imdb" {
            return self.find_imdb(&r.id, kind).await;
        }
        let mut src = Source::parse(&r.source);
        if src == Source::Tmdb && kind == TitleKind::Show {
            src = Source::TmdbTv; // a bare TMDB number on a show means the show of that number
        }
        let d = self.details(&src, &r.id).await?;
        Ok(vec![candidate_of(d)])
    }

    /// Looks an IMDb id up through TMDB, then TVmaze (shows), then Wikidata (films).
    async fn find_imdb(&self, id: &str, kind: TitleKind) -> Result<Vec<Candidate>> {
        let mut out = Vec::new();
        if self.cfg.tmdb().is_some()
            && let Ok(list) = self.tmdb_find_external(id).await
        {
            out = list;
        }
        if out.is_empty() && kind == TitleKind::Show && self.cfg.tvmaze_on {
            out = self.tvmaze_by_imdb(id).await.unwrap_or_default();
        }
        if out.is_empty()
            && kind != TitleKind::Show
            && self.cfg.wikidata_on
            && let Ok(Some(q)) = self.wikidata_by_imdb(id).await
            && let Ok(d) = self.details(&Source::Wikidata, &q).await
        {
            out.push(candidate_of(d));
        }
        if out.is_empty() {
            return Err(Error::NotFound);
        }
        for c in &mut out {
            clean_candidate(c);
        }
        Ok(out)
    }

    /// What a refresh asks (LIB-036): the match the title has (when its source is on and it isn't
    /// a custom agent's), or the best result of a search when the file name makes that nearly
    /// certain (score of 85 or more).
    pub async fn refresh_target(
        &self,
        t: &TitleState,
        q: &SearchQuery,
    ) -> std::result::Result<(Source, String), String> {
        if t.meta.match_state == crate::merge::MatchState::None {
            return Err(
                "you said this has no match, so nothing is looked up for it. Choose a match to change that".into()
            );
        }
        if let Some((s, id)) = &t.provider
            && !id.is_empty()
            && self.is_available(s)
            && !matches!(s, Source::Agent(_))
        {
            return Ok((s.clone(), id.clone()));
        }
        let res = self.search(q).await;
        choose_refresh(&res)
    }
}

/// The best result when it is sure enough, else why not.
pub fn choose_refresh(res: &SearchResult) -> std::result::Result<(Source, String), String> {
    if let Some(c) = res.results.first()
        && c.score >= AUTO_MATCH_SCORE
    {
        return Ok((c.source.clone(), c.id.clone()));
    }
    if let Some(w) = res.warnings.first() {
        return Err(w.clone());
    }
    Err("no source is sure enough about this. Use Search and match to choose one".into())
}

/// The library-type word agents are configured with.
pub(crate) fn lib_word(l: LibType) -> &'static str {
    match l {
        LibType::Movies => "movies",
        LibType::Discs => "discs",
        LibType::Shows => "shows",
        LibType::Anime => "anime",
        LibType::Other => "videos",
    }
}

/// A search result made from one title's details (for an exact id).
pub fn candidate_of(d: Details) -> Candidate {
    let d = clean_details(d);
    let mut c = Candidate::new(
        d.source.clone().unwrap_or(Source::Other(String::new())),
        d.id.clone(),
        d.kind.unwrap_or(Kind::Movie),
        d.title.clone(),
    );
    c.year = d.year;
    c.rating = d.rating;
    c.overview = d.overview.clone();
    c.poster = d.poster.clone();
    clean_candidate(&mut c);
    c
}

/// The suggestions to keep for a title: the best six results; an empty answer with warnings is
/// an error, so an unreachable source isn't taken for "nothing exists" (LIB-049, LIB-050).
pub fn pick_suggestions(res: &SearchResult) -> std::result::Result<Vec<Candidate>, String> {
    if res.results.is_empty()
        && let Some(w) = res.warnings.first()
    {
        return Err(w.clone());
    }
    Ok(res.results.iter().take(6).cloned().collect())
}
