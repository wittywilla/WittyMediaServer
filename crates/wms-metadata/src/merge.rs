// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a match may change and what it may not (LIB-043 to LIB-048), as pure rules over a field map.
//!
//! A title (a film, a show or an episode) is one list of fields, each with its value, where the
//! value came from, and whether a person owns it. A locked field is never changed by a scan, a
//! refresh, a new match, an NFO or a sidecar. Only a person can change it. The library keeps the
//! [`TitleState`] in its database; everything here works on it in memory, so a preview changes
//! nothing and an apply is one function call.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::matching::source_url;
use crate::model::{Candidate, CreditIn, Details, EpisodeMeta, Episodes, Kind, Source};
use crate::text::{clean_list, clean_text, is_wiki_code, sort_title};

/// What a title is, for which fields it has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TitleKind {
    /// A film (or disc).
    Film,
    /// A show.
    Show,
    /// An episode of a show.
    Episode,
}

impl TitleKind {
    /// Film or show, as a service says it.
    pub fn kind(self) -> Kind {
        if self == TitleKind::Show { Kind::Show } else { Kind::Movie }
    }
}

const FILM_FIELDS: &[&str] = &[
    "title",
    "sortTitle",
    "year",
    "director",
    "edition",
    "series",
    "tagline",
    "overview",
    "genres",
    "tags",
    "contentRating",
    "rating",
    "studios",
    "poster",
    "backdrop",
    "banner",
    "logo",
    "introEnd",
];
const SHOW_FIELDS: &[&str] = &[
    "title",
    "sortTitle",
    "year",
    "director",
    "overview",
    "genres",
    "tags",
    "contentRating",
    "rating",
    "network",
    "studios",
    "status",
    "poster",
    "backdrop",
    "banner",
    "logo",
    "introStart",
    "introEnd",
];
const EPISODE_FIELDS: &[&str] = &[
    "title",
    "sortTitle",
    "overview",
    "contentRating",
    "rating",
    "poster",
    "season",
    "episode",
    "episodeEnd",
    "aired",
    "introStart",
    "introEnd",
];

/// The fields a person can see and edit, in the order the edit dialog shows them.
pub fn field_names(kind: TitleKind) -> &'static [&'static str] {
    match kind {
        TitleKind::Film => FILM_FIELDS,
        TitleKind::Show => SHOW_FIELDS,
        TitleKind::Episode => EPISODE_FIELDS,
    }
}

/// A field's name for people.
pub fn field_label(f: &str) -> &'static str {
    match f {
        "title" => "Title",
        "sortTitle" => "Sort name",
        "year" => "Year",
        "director" => "Director",
        "edition" => "Edition",
        "series" => "Collection",
        "tagline" => "Tagline",
        "overview" => "Overview",
        "genres" => "Genres",
        "tags" => "Tags",
        "contentRating" => "Content rating",
        "rating" => "Rating",
        "studios" => "Studios",
        "network" => "Network",
        "status" => "Status",
        "poster" => "Poster",
        "backdrop" => "Backdrop",
        "banner" => "Banner",
        "logo" => "Logo",
        "introStart" => "Intro starts",
        "introEnd" => "Intro ends",
        "season" => "Season",
        "episode" => "Episode",
        "episodeEnd" => "Last episode",
        "aired" => "Aired",
        _ => "",
    }
}

fn is_art_field(f: &str) -> bool {
    matches!(f, "poster" | "backdrop" | "banner" | "logo")
}

/// What has been decided about a title's match.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MatchState {
    /// Whatever the scan found.
    #[default]
    Auto,
    /// A person chose it: lookups leave it alone.
    Manual,
    /// A person said it has no match: nothing is looked up for it.
    None,
}

/// What a source said before someone typed over it, for Revert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Baseline {
    /// The value.
    pub value: String,
    /// Where it came from.
    pub source: Option<Source>,
}

/// Everything kept about how a title's fields came to be.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TitleMeta {
    /// Fields a person owns.
    pub locks: BTreeSet<String>,
    /// Where each field's value came from.
    pub sources: BTreeMap<String, Source>,
    /// What a source said before a person typed over it.
    pub baseline: BTreeMap<String, Baseline>,
    /// The state of the match.
    pub match_state: MatchState,
    /// Matches suggested in the background, kept for the queue.
    pub suggestions: Vec<Candidate>,
    /// When they were found (unix seconds).
    pub suggested_at: i64,
}

/// A title's fields and what is known about them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TitleState {
    /// Film, show or episode.
    pub kind: TitleKind,
    /// Each field's value as text; a list is joined with `|`.
    pub fields: BTreeMap<String, String>,
    /// The service and id of its match.
    pub provider: Option<(Source, String)>,
    /// Provenance, locks and the match state.
    pub meta: TitleMeta,
}

/// A field a title can't take (the value is refused).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct FieldError(pub String);

fn parse_opt_int(v: &str, lo: i32, hi: i32, what: &str) -> Result<String, FieldError> {
    let v = v.trim();
    if v.is_empty() {
        return Ok(String::new());
    }
    match v.parse::<i32>() {
        Ok(n) if (lo..=hi).contains(&n) => Ok(n.to_string()),
        _ => Err(FieldError(what.to_string())),
    }
}

fn parse_opt_float(v: &str, lo: f64, hi: f64, what: &str) -> Result<String, FieldError> {
    let v = v.trim();
    if v.is_empty() {
        return Ok(String::new());
    }
    match v.parse::<f64>() {
        Ok(n) if n.is_finite() && n >= lo && n <= hi => Ok(crate::model::float_str(n)),
        _ => Err(FieldError(what.to_string())),
    }
}

impl TitleState {
    /// A title with these values and no history.
    pub fn new(kind: TitleKind, fields: &[(&str, &str)]) -> Self {
        let mut t = TitleState { kind, fields: BTreeMap::new(), provider: None, meta: TitleMeta::default() };
        for (k, v) in fields {
            t.fields.insert((*k).to_string(), (*v).to_string());
        }
        t
    }

    /// A field as text ("" when it has none).
    pub fn field(&self, f: &str) -> &str {
        self.fields.get(f).map(String::as_str).unwrap_or("")
    }

    /// Whether this kind of title has the field.
    pub fn has_field(&self, f: &str) -> bool {
        field_names(self.kind).contains(&f)
    }

    /// The service of its match.
    pub fn provider_source(&self) -> Option<&Source> {
        self.provider.as_ref().map(|(s, _)| s)
    }

    /// Where a field's value came from. Titles saved before this was kept say what can be worked
    /// out: their match, or the file's own name. `None` means nothing is there.
    pub fn source_of(&self, f: &str) -> Option<Source> {
        if let Some(s) = self.meta.sources.get(f) {
            return Some(s.clone());
        }
        source_guess(f, self.field(f), self.provider_source())
    }

    /// Takes out a stored description that is wiki code, so it counts as missing and is asked for again. One a person
    /// locked or wrote stays. Returns whether anything went.
    pub fn drop_wiki_code(&mut self) -> bool {
        let mut dropped = false;
        for f in ["overview", "tagline"] {
            let by_hand = matches!(self.source_of(f), Some(Source::You | Source::WittyInfo));
            if by_hand || self.meta.locks.contains(f) || !is_wiki_code(self.field(f)) {
                continue;
            }
            self.fields.insert(f.to_string(), String::new());
            self.meta.sources.remove(f);
            dropped = true;
        }
        dropped
    }

    /// Writes a field from text. Everything going into a field passes through here, from a person
    /// or a source, so nothing unbounded or odd gets in.
    pub fn set_field(&mut self, f: &str, v: &str) -> Result<(), FieldError> {
        let list = |max_items, max_len| {
            clean_list(&v.split('|').map(str::to_string).collect::<Vec<_>>(), max_items, max_len).join("|")
        };
        let text = |n| clean_text(v, n, false);
        let value = match f {
            "director" => text(300),
            "edition" => list(8, 60),
            "tags" => list(50, 60),
            "series" => text(120),
            "banner" | "logo" | "poster" | "backdrop" => text(2000),
            "studios" => list(12, 120),
            "title" => {
                let n = text(300);
                if n.is_empty() {
                    return Err(FieldError("a title can't be empty".into()));
                }
                n
            }
            "sortTitle" => {
                let n = text(300);
                if n.is_empty() { sort_title(self.field("title")) } else { n }
            }
            "year" => parse_opt_int(v, 1800, 3000, "a year must be between 1800 and 3000")?,
            "overview" => clean_text(v, 20000, true),
            "tagline" => text(500),
            "genres" => list(30, 60),
            "contentRating" => text(20),
            "rating" => parse_opt_float(v, 0.0, 10.0, "a rating must be from 0 to 10")?,
            "network" => text(120),
            "status" => text(40),
            "aired" => text(20),
            "season" => parse_opt_int(v, 0, 9999, "a season must be a number")?,
            "episode" | "episodeEnd" => parse_opt_int(v, 0, 99999, "an episode must be a number")?,
            "introStart" => parse_opt_float(v, 0.0, 86400.0, "that isn't a time")?,
            "introEnd" => {
                let p = parse_opt_float(v, 0.0, 86400.0, "that isn't a time")?;
                if p.is_empty() {
                    self.fields.insert("introStart".into(), String::new());
                } else if self.field("introStart").is_empty() {
                    self.fields.insert("introStart".into(), "0".into());
                }
                p
            }
            _ => return Err(FieldError(format!("unknown field: {f}"))),
        };
        self.fields.insert(f.to_string(), value);
        Ok(())
    }

    /// Applies what a person typed. Each changed field becomes theirs: it remembers what the
    /// source said, for Revert, and is locked unless they say not to (LIB-044).
    pub fn edit_fields(&mut self, changes: &BTreeMap<String, String>, lock: bool) -> Result<(), FieldError> {
        for (f, v) in changes {
            if !self.has_field(f) {
                return Err(FieldError(format!("this title has no field called {f}")));
            }
            let old = self.field(f).to_string();
            let old_source = self.source_of(f);
            self.set_field(f, v)?;
            if self.field(f) == old {
                continue;
            }
            if !self.meta.baseline.contains_key(f) && old_source != Some(Source::You) {
                self.meta.baseline.insert(f.clone(), Baseline { value: old, source: old_source });
            }
            self.meta.sources.insert(f.clone(), Source::You);
            if lock {
                self.meta.locks.insert(f.clone());
            }
        }
        // An intro ends after it starts; one that ends at 0 is none.
        if changes.contains_key("introStart") || changes.contains_key("introEnd") {
            let at = |f: &str| self.field(f).parse::<f64>().ok();
            match (at("introStart"), at("introEnd")) {
                (_, Some(0.0)) => self.set_field("introEnd", "")?,
                (Some(start), Some(end)) if start >= end => {
                    return Err(FieldError("an intro has to end after it starts".to_string()));
                }
                _ => {}
            }
        }
        // A new title files under its new name, unless someone has said otherwise.
        if !changes.contains_key("sortTitle")
            && changes.get("title").is_some_and(|t| !t.is_empty())
            && !self.meta.locks.contains("sortTitle")
        {
            let st = sort_title(self.field("title"));
            let _ = self.set_field("sortTitle", &st);
        }
        Ok(())
    }

    /// Goes back to what the source said, and unlocks the field.
    pub fn revert_field(&mut self, f: &str) -> Result<(), FieldError> {
        if !self.has_field(f) {
            return Err(FieldError(format!("this title has no field called {f}")));
        }
        self.meta.locks.remove(f);
        let Some(b) = self.meta.baseline.remove(f) else { return Ok(()) };
        self.set_field(f, &b.value)?;
        match b.source {
            None => {
                self.meta.sources.remove(f);
            }
            Some(s) => {
                self.meta.sources.insert(f.to_string(), s);
            }
        }
        Ok(())
    }

    /// Puts locked fields back on a title a scan has rebuilt from `previous` (the state before),
    /// and the whole match if a person chose it or said there is none. The scan may have read an
    /// NFO, a sidecar or asked a service; none of that may change what a person owns (LIB-044).
    pub fn keep_locked(&mut self, previous: &TitleState) {
        let m = &previous.meta;
        for f in &m.locks {
            let v = previous.field(f).to_string();
            let _ = self.set_field(f, &v);
        }
        match m.match_state {
            MatchState::Manual => {
                self.provider = previous.provider.clone();
                // A better copy of the same film: everything the match gave stays.
                for (f, src) in &m.sources {
                    if src.is_service() {
                        let v = previous.field(f).to_string();
                        let _ = self.set_field(f, &v);
                    }
                }
            }
            MatchState::None => self.provider = None,
            MatchState::Auto => {}
        }
    }

    /// Takes a title's match away (LIB-048). What came from a service goes, what a person typed
    /// and what is beside the file stay, and a title that came from a service is named after its
    /// file again. Nothing is looked up for it until someone chooses a match.
    pub fn remove_match(&mut self, file_name: &str, file_year: Option<i32>) {
        for f in field_names(self.kind) {
            let service = self.source_of(f).is_some_and(|s| s.is_service());
            if self.meta.locks.contains(*f) || !service {
                continue;
            }
            let v = match *f {
                "title" => file_name.to_string(),
                "sortTitle" => sort_title(file_name),
                "year" => file_year.map(|y| y.to_string()).unwrap_or_default(),
                _ => String::new(),
            };
            if self.set_field(f, &v).is_err() {
                continue;
            }
            self.meta.baseline.remove(*f);
            if self.field(f).is_empty() {
                self.meta.sources.remove(*f);
            } else {
                self.meta.sources.insert((*f).to_string(), Source::File);
            }
        }
        self.provider = None;
        self.meta.match_state = MatchState::None;
        self.meta.suggestions.clear();
        self.meta.suggested_at = 0;
    }

    /// Everything a change could touch, to put back (Undo).
    pub fn snapshot(&self) -> TitleState {
        self.clone()
    }

    /// Puts a snapshot back.
    pub fn restore(&mut self, snap: &TitleState) {
        *self = snap.clone();
    }
}

fn source_guess(f: &str, v: &str, provider: Option<&Source>) -> Option<Source> {
    if v.is_empty() {
        return None;
    }
    match f {
        "poster" | "backdrop" | "banner" | "logo" => {
            if v.starts_with("cache:thumb-") || v == "lazy:" {
                Some(Source::Frame)
            } else if v.starts_with("cache:made-") || v.starts_with("cache:auto-") {
                Some(Source::Made)
            } else if v.starts_with("http://") || v.starts_with("https://") || v.starts_with("cache:") {
                provider.cloned()
            } else {
                Some(Source::Local)
            }
        }
        "title" | "sortTitle" | "year" if provider.is_none() => Some(Source::File),
        "season" | "episode" | "episodeEnd" => Some(Source::File),
        _ => provider.cloned(),
    }
}

/// One row of "here's what would change".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldChange {
    /// The field.
    pub field: String,
    /// Its name for people.
    pub label: String,
    /// What it is now.
    pub current: String,
    /// What the match says.
    pub incoming: String,
    /// Where the current value came from.
    pub source: Option<Source>,
    /// A person owns it: it stays.
    pub locked: bool,
    /// The values differ.
    pub change: bool,
    /// It would be changed unless someone unticks it.
    pub apply: bool,
    /// Why, when it isn't plain.
    pub note: String,
}

/// Compares what a service says with what a title has (LIB-045). Locked fields are shown so
/// nobody wonders why they didn't change. Text someone typed, an NFO and pictures beside the file
/// are not replaced unless someone ticks them.
pub fn diff_details(t: &TitleState, d: &Details) -> Vec<FieldChange> {
    let incoming = d.fields();
    let mut out: Vec<FieldChange> = Vec::new();
    for f in field_names(t.kind) {
        let Some(inc) = incoming.get(*f) else { continue };
        let cur = t.field(f);
        if cur == inc {
            continue;
        }
        let src = t.source_of(f);
        let locked = t.meta.locks.contains(*f);
        let mut c = FieldChange {
            field: (*f).to_string(),
            label: field_label(f).to_string(),
            current: cur.to_string(),
            incoming: inc.clone(),
            source: src.clone(),
            locked,
            change: true,
            apply: false,
            note: String::new(),
        };
        let service = src.as_ref().is_some_and(Source::is_service);
        if locked {
            c.note = "Locked, so it stays".into();
        } else if inc.is_empty() && d.refused_overview && *f == "overview" {
            continue; // what the source sent couldn't be used: what is here stays
        } else if inc.is_empty() && !service {
            continue; // the source has nothing, and what is here isn't from a service
        } else if inc.is_empty() {
            c.apply = true;
            c.note = "This source has nothing here, so what the last match gave goes".into();
        } else if is_art_field(f) && matches!(src, Some(Source::Local | Source::You)) {
            c.note = "A picture of yours. Tick it to replace it".into();
        } else if src == Some(Source::You) {
            c.note = "You typed this. Tick it to replace it".into();
        } else if src == Some(Source::Nfo) {
            c.note = "From an NFO file. Tick it to replace it".into();
        } else {
            c.apply = true;
        }
        out.push(c);
    }
    // The sort name goes with the title, wherever it came from.
    let title_applies = out.iter().any(|c| c.field == "title" && c.apply);
    for c in &mut out {
        if c.field == "sortTitle" && !c.locked && title_applies {
            c.apply = true;
            c.note.clear();
        }
    }
    out
}

/// What applying a match asks the library to do besides the fields.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ApplyReport {
    /// The fields that were changed.
    pub applied: Vec<String>,
    /// A runtime to set, when the title has none and the service gave a believable one.
    pub runtime_min: Option<i32>,
    /// Which credits source the match belongs to (the others' are dropped): `tmdb`, `tvdb`, `tvmaze`.
    pub credits_source: Option<&'static str>,
    /// What the match says of the people, when it was asked.
    pub credits: Option<Vec<CreditIn>>,
    /// For a show, the days and time it aired.
    pub air: Option<(Vec<String>, String)>,
}

/// The credits source of a match's provider (`None` for one that gives no people).
pub fn credit_source_of(s: &Source) -> Option<&'static str> {
    match s {
        Source::Tmdb | Source::TmdbTv => Some("tmdb"),
        Source::Tvdb => Some("tvdb"),
        Source::Tvmaze => Some("tvmaze"),
        _ => None,
    }
}

/// Changes a title to what a service says (LIB-046). `only`, if given, names the fields to
/// change, ticked or unticked; `None` takes the defaults [`diff_details`] gives. Locked fields
/// never change either way. The provider is set either way.
pub fn apply_details(t: &mut TitleState, d: &Details, only: Option<&BTreeSet<String>>) -> ApplyReport {
    let mut rep = ApplyReport::default();
    let source = d.source.clone().unwrap_or(Source::Other(String::new()));
    for c in diff_details(t, d) {
        if c.locked {
            continue;
        }
        match only {
            Some(o) if !o.contains(&c.field) => continue,
            None if !c.apply => continue,
            _ => {}
        }
        if t.set_field(&c.field, &c.incoming).is_err() {
            continue; // a source's nonsense doesn't stop the rest
        }
        if c.incoming.is_empty() {
            t.meta.sources.remove(&c.field);
        } else {
            t.meta.sources.insert(c.field.clone(), source.clone());
        }
        t.meta.baseline.remove(&c.field);
        rep.applied.push(c.field);
    }
    t.provider = d.source.clone().map(|s| (s, d.id.clone()));
    rep.credits_source = credit_source_of(&source);
    if d.credits_read {
        rep.credits = Some(d.credits.clone());
    }
    if t.kind != TitleKind::Show && d.runtime_min > 0 && d.runtime_min < 10000 {
        rep.runtime_min = Some(d.runtime_min);
    }
    if t.kind == TitleKind::Show {
        rep.air = Some((d.air_days.clone(), d.air_time.clone()));
    }
    rep
}

/// Choosing a result: applies it and remembers that a person chose it, so no scan or refresh
/// changes it to anything else. Takes any suggestions away.
pub fn apply_match(
    t: &mut TitleState,
    d: &Details,
    only: Option<&BTreeSet<String>>,
) -> Result<ApplyReport, FieldError> {
    check_match_source(t.kind, d.source.as_ref())?;
    let rep = apply_details(t, d, only);
    t.meta.match_state = MatchState::Manual;
    t.meta.suggestions.clear();
    t.meta.suggested_at = 0;
    Ok(rep)
}

/// A refresh keeps its match and everything locked; it does not make the match a person's choice.
pub fn apply_refresh(t: &mut TitleState, d: &Details, only: Option<&BTreeSet<String>>) -> ApplyReport {
    apply_details(t, d, only)
}

/// A show can only be matched with a show: TMDB's film lists and Wikidata give films.
pub fn check_match_source(kind: TitleKind, source: Option<&Source>) -> Result<(), FieldError> {
    if kind == TitleKind::Show && matches!(source, Some(Source::Tmdb | Source::Wikidata)) {
        return Err(FieldError("a show needs a show from TMDB, TheTVDB, TVmaze or AniList".into()));
    }
    Ok(())
}

/// What choosing a result would do (LIB-045): nothing is changed to make this.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchPreview {
    /// The service.
    pub source: Option<Source>,
    /// Its id.
    pub id: String,
    /// Film or show.
    pub kind: Option<Kind>,
    /// The title's page.
    pub url: String,
    /// The service's name for people.
    pub source_label: String,
    /// The name it gives.
    pub title: String,
    /// The changes.
    pub changes: Vec<FieldChange>,
    /// How many fields the match has that are already the same.
    pub unchanged: usize,
    /// For a show, how many of its episodes the service knows.
    pub episodes: Option<EpisodePreview>,
}

/// What a match does for a show's episodes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodePreview {
    /// Episodes with numbers.
    pub total: usize,
    /// Those the service lists.
    pub known: usize,
    /// The numbers it doesn't know (`S01E02`), up to 50, for fixing them.
    pub unknown: Vec<String>,
}

/// Says what choosing this would change, without changing anything.
pub fn preview_match(
    t: &TitleState,
    d: &Details,
    episodes: Option<EpisodePreview>,
) -> Result<MatchPreview, FieldError> {
    check_match_source(t.kind, d.source.as_ref())?;
    let changes = diff_details(t, d);
    let id = d.id.clone();
    Ok(MatchPreview {
        source: d.source.clone(),
        url: d.source.as_ref().map(|s| source_url(s, &id)).unwrap_or_default(),
        source_label: d.source.as_ref().map(Source::label).unwrap_or_default(),
        id,
        kind: d.kind,
        title: d.title.clone(),
        unchanged: d.fields().len().saturating_sub(changes.len()),
        changes,
        episodes,
    })
}

/// How many of a show's numbered files the service lists.
pub fn preview_episodes(files: &[(i32, i32)], listed: &Episodes) -> EpisodePreview {
    let mut out = EpisodePreview::default();
    for (s, e) in files {
        out.total += 1;
        if listed.contains_key(&(*s, *e)) {
            out.known += 1;
        } else if out.unknown.len() < 50 {
            out.unknown.push(format!("S{s:02}E{e:02}"));
        }
    }
    out
}

/// Fills an episode's fields from what its service says that number is (LIB-051). `keep_text`
/// keeps a title and plot that are already there.
pub fn apply_episode_meta(
    t: &mut TitleState,
    provider: &Source,
    eps: &Episodes,
    keep_text: bool,
) -> Option<ApplyReport> {
    let n = |f: &str| t.field(f).parse::<i32>().ok();
    let (season, number) = (n("season")?, n("episode")?);
    let end = n("episodeEnd");
    let e: &EpisodeMeta = eps.get(&(season, number))?;
    let mut rep = ApplyReport::default();
    t.provider = Some((provider.clone(), e.id.clone()));
    if e.credits_read {
        rep.credits = Some(e.credits.clone());
    }
    rep.credits_source = credit_source_of(provider);
    if !keep_text || t.field("title").is_empty() {
        let mut title = e.title.clone();
        if let Some(end) = end
            && let Some(e2) = eps.get(&(season, end))
            && !e2.title.is_empty()
            && e2.title != e.title
        {
            title = format!("{} / {}", e.title, e2.title);
        }
        let _ = t.set_field("title", &title);
    }
    if (!keep_text || t.field("overview").is_empty()) && !e.overview.is_empty() {
        let _ = t.set_field("overview", &e.overview);
    }
    if !e.aired.is_empty() {
        let _ = t.set_field("aired", &e.aired);
    }
    let poster = t.field("poster").to_string();
    if (poster.is_empty()
        || poster.starts_with("http://")
        || poster.starts_with("https://")
        || poster.starts_with("cache:made-")
        || poster.starts_with("cache:auto-"))
        && !e.image.is_empty()
    {
        let _ = t.set_field("poster", &e.image);
    }
    if e.runtime_min > 0 {
        rep.runtime_min = Some(e.runtime_min);
    }
    let sort = sort_title(t.field("title"));
    let _ = t.set_field("sortTitle", &sort);
    Some(rep)
}

/// A new number for a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EpisodeNumber {
    /// The file's id.
    pub id: i64,
    /// New season.
    pub season: Option<i32>,
    /// New episode.
    pub episode: Option<i32>,
    /// New last episode.
    pub episode_end: Option<i32>,
}

/// Renumbers one episode (LIB-051): the numbers are locked so a scan keeps them, and the rest is
/// filled from what the service says that number is. Returns whether anything changed.
pub fn remap_episode(
    t: &mut TitleState,
    n: &EpisodeNumber,
    provider: Option<&Source>,
    eps: Option<&Episodes>,
) -> Result<bool, FieldError> {
    let s = |v: Option<i32>| v.map(|v| v.to_string()).unwrap_or_default();
    if t.field("season") == s(n.season)
        && t.field("episode") == s(n.episode)
        && t.field("episodeEnd") == s(n.episode_end)
    {
        return Ok(false);
    }
    let mut changes = BTreeMap::new();
    changes.insert("season".to_string(), s(n.season));
    changes.insert("episode".to_string(), s(n.episode));
    changes.insert("episodeEnd".to_string(), s(n.episode_end));
    t.edit_fields(&changes, true)?;
    if let (Some(eps), Some(p)) = (eps, provider) {
        let prev = t.clone();
        if apply_episode_meta(t, p, eps, false).is_some() {
            t.keep_locked(&prev);
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn film() -> TitleState {
        let mut t = TitleState::new(
            TitleKind::Film,
            &[
                ("title", "Harbour Lights"),
                ("sortTitle", "Harbour Lights"),
                ("year", "1998"),
                ("overview", "The wrong one."),
                ("genres", "Drama"),
                ("rating", "5"),
                ("poster", "https://img.example/wrong.jpg"),
            ],
        );
        t.provider = Some((Source::Tmdb, "1".into()));
        t
    }

    fn right() -> Details {
        Details {
            source: Some(Source::Tmdb),
            id: "2".into(),
            kind: Some(Kind::Movie),
            title: "Harbour Lights".into(),
            year: Some(2004),
            overview: "The right one.".into(),
            tagline: "Ten words".into(),
            genres: vec!["Comedy".into(), "Sci-Fi".into()],
            rating: Some(8.0),
            studios: vec!["Lantern Works".into(), "Small Pictures".into()],
            director: "Dee Rector".into(),
            poster: "https://img.example/right.jpg".into(),
            runtime_min: 101,
            ..Default::default()
        }
    }

    fn changes(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn a_new_match_replaces_what_a_service_gave() {
        let mut t = film();
        let rep = apply_match(&mut t, &right(), None).unwrap();
        assert_eq!(t.field("overview"), "The right one.");
        assert_eq!(t.field("year"), "2004");
        assert_eq!(t.field("rating"), "8");
        assert_eq!(t.field("studios"), "Lantern Works|Small Pictures");
        assert_eq!(t.provider, Some((Source::Tmdb, "2".into())));
        assert_eq!(t.meta.match_state, MatchState::Manual);
        assert_eq!(t.meta.sources["overview"], Source::Tmdb);
        assert_eq!(rep.runtime_min, Some(101));
        assert_eq!(rep.credits_source, Some("tmdb"));
    }

    #[test]
    fn locked_fields_survive_a_new_match_a_refresh_and_a_rescan() {
        let mut t = film();
        t.edit_fields(&changes(&[("title", "My Own Name"), ("overview", "What I typed.")]), true).unwrap();
        assert!(t.meta.locks.contains("title") && t.meta.locks.contains("overview"));
        assert_eq!(t.meta.baseline["title"].value, "Harbour Lights");
        // Even when someone ticks them, a lock holds.
        let all: BTreeSet<String> = field_names(TitleKind::Film).iter().map(|s| s.to_string()).collect();
        apply_match(&mut t, &right(), Some(&all)).unwrap();
        assert_eq!((t.field("title"), t.field("overview")), ("My Own Name", "What I typed."));
        apply_refresh(&mut t, &right(), None);
        assert_eq!((t.field("title"), t.field("overview")), ("My Own Name", "What I typed."));
        // A scan rebuilds the title from the file and an NFO; the locks are put back.
        let previous = t.clone();
        let mut rebuilt =
            TitleState::new(TitleKind::Film, &[("title", "From An NFO"), ("overview", "NFO plot"), ("year", "2004")]);
        rebuilt.meta = previous.meta.clone();
        rebuilt.keep_locked(&previous);
        assert_eq!((rebuilt.field("title"), rebuilt.field("overview")), ("My Own Name", "What I typed."));
        assert_eq!(rebuilt.field("year"), "2004", "what isn't locked is the scan's");
        // The locked fields are listed as locked in the diff.
        let diff = diff_details(&t, &right());
        let title = diff.iter().find(|c| c.field == "title");
        assert!(title.is_none_or(|c| c.locked && !c.apply), "{title:?}");
        let ov = diff.iter().find(|c| c.field == "overview").unwrap();
        assert!(ov.locked && !ov.apply && ov.note == "Locked, so it stays");
    }

    #[test]
    fn a_chosen_match_stays_through_a_rescan() {
        let mut t = film();
        apply_match(&mut t, &right(), None).unwrap();
        let previous = t.clone();
        // The file changed: the scan rebuilt it from nothing and found the first result again.
        let mut rebuilt = TitleState::new(
            TitleKind::Film,
            &[("title", "Harbour Lights"), ("year", "1998"), ("overview", "The wrong one.")],
        );
        rebuilt.provider = Some((Source::Tmdb, "1".into()));
        rebuilt.meta = previous.meta.clone();
        rebuilt.keep_locked(&previous);
        assert_eq!(rebuilt.provider, Some((Source::Tmdb, "2".into())));
        assert_eq!((rebuilt.field("overview"), rebuilt.field("year")), ("The right one.", "2004"));
    }

    #[test]
    fn a_title_with_no_match_forgets_its_provider_on_rescan() {
        let mut t = film();
        t.remove_match("Harbour Lights", None);
        let previous = t.clone();
        let mut rebuilt = film();
        rebuilt.meta = previous.meta.clone();
        rebuilt.keep_locked(&previous);
        assert_eq!(rebuilt.provider, None);
    }

    #[test]
    fn a_preview_changes_nothing_and_says_what_would_happen() {
        let mut t = film();
        t.edit_fields(&changes(&[("tagline", "Mine.")]), true).unwrap();
        let before = t.clone();
        let p = preview_match(&t, &right(), None).unwrap();
        assert_eq!(t, before, "a preview must not change the title");
        let by: BTreeMap<_, _> = p.changes.iter().map(|c| (c.field.as_str(), c)).collect();
        let ov = by["overview"];
        assert_eq!((ov.current.as_str(), ov.incoming.as_str(), ov.apply), ("The wrong one.", "The right one.", true));
        assert_eq!(by["year"].incoming, "2004");
        let tag = by["tagline"];
        assert!(tag.locked && !tag.apply);
        assert_eq!(p.source_label, "TMDB");
        assert_eq!(p.url, "https://www.themoviedb.org/movie/2");
        assert!(p.unchanged >= 1, "the title is the same");
        assert_eq!(t.provider, Some((Source::Tmdb, "1".into())));
    }

    #[test]
    fn typed_text_nfo_text_and_own_pictures_need_a_tick() {
        let mut t = film();
        t.meta.sources.insert("overview".into(), Source::Nfo);
        t.meta.sources.insert("genres".into(), Source::You);
        t.meta.sources.insert("poster".into(), Source::Local);
        let diff = diff_details(&t, &right());
        let by: BTreeMap<_, _> = diff.iter().map(|c| (c.field.as_str(), c)).collect();
        assert!(!by["overview"].apply && by["overview"].note.contains("NFO"));
        assert!(!by["genres"].apply && by["genres"].note.contains("You typed this"));
        assert!(!by["poster"].apply && by["poster"].note.contains("picture of yours"));
        // Ticked, they change.
        let only: BTreeSet<String> = ["overview".to_string()].into();
        apply_match(&mut t, &right(), Some(&only)).unwrap();
        assert_eq!(t.field("overview"), "The right one.");
        assert_eq!(t.field("genres"), "Drama", "not ticked, not changed");
        // Empty from the service: only a service's value goes.
        let mut empty = right();
        empty.tagline = String::new();
        let mut t2 = film();
        t2.fields.insert("tagline".into(), "From a person".into());
        t2.meta.sources.insert("tagline".into(), Source::You);
        assert!(diff_details(&t2, &empty).iter().all(|c| c.field != "tagline"));
        t2.meta.sources.insert("tagline".into(), Source::Tmdb);
        let c = diff_details(&t2, &empty).into_iter().find(|c| c.field == "tagline").unwrap();
        assert!(c.apply && c.note.contains("nothing here"));
    }

    #[test]
    fn the_sort_name_goes_with_the_title() {
        let mut t = film();
        let mut d = right();
        d.title = "The Paper Lantern".into();
        let diff = diff_details(&t, &d);
        assert!(diff.iter().find(|c| c.field == "sortTitle").unwrap().apply);
        apply_match(&mut t, &d, None).unwrap();
        assert_eq!(t.field("title"), "The Paper Lantern");
        assert_eq!(t.field("sortTitle"), "Paper Lantern");
    }

    #[test]
    fn undo_puts_everything_back() {
        let mut t = film();
        let snap = t.snapshot();
        apply_match(&mut t, &right(), None).unwrap();
        assert_ne!(t, snap);
        t.restore(&snap);
        assert_eq!(t, snap);
        assert_eq!(t.meta.match_state, MatchState::Auto);
        assert_eq!(t.field("overview"), "The wrong one.");
    }

    #[test]
    fn removing_a_match_keeps_what_was_typed() {
        let mut t = film();
        apply_match(&mut t, &right(), None).unwrap();
        t.edit_fields(&changes(&[("tagline", "Mine.")]), true).unwrap();
        t.remove_match("Harbour Lights", Some(2004));
        assert_eq!(t.provider, None);
        assert_eq!(t.field("overview"), "");
        assert_eq!(t.field("tagline"), "Mine.");
        assert_eq!(t.field("title"), "Harbour Lights");
        assert_eq!(t.field("year"), "2004");
        assert_eq!(t.meta.sources["title"], Source::File);
        assert_eq!(t.meta.match_state, MatchState::None);
        assert!(t.meta.suggestions.is_empty());
    }

    #[test]
    fn a_show_cannot_take_a_films_match() {
        let t = TitleState::new(TitleKind::Show, &[("title", "Harbour Watch")]);
        assert!(preview_match(&t, &right(), None).is_err());
        let mut t = t;
        assert!(apply_match(&mut t, &right(), None).is_err());
        let mut wd = right();
        wd.source = Some(Source::Wikidata);
        assert!(preview_match(&t, &wd, None).is_err());
        wd.source = Some(Source::Tvmaze);
        assert!(preview_match(&t, &wd, None).is_ok());
    }

    #[test]
    fn revert_goes_back_to_the_service_and_unlocks() {
        let mut t = film();
        t.meta.sources.insert("title".into(), Source::Tmdb);
        t.edit_fields(&changes(&[("title", "Mine")]), true).unwrap();
        assert_eq!(t.source_of("title"), Some(Source::You));
        t.revert_field("title").unwrap();
        assert_eq!(t.field("title"), "Harbour Lights");
        assert!(!t.meta.locks.contains("title"));
        assert_eq!(t.source_of("title"), Some(Source::Tmdb));
        assert!(t.revert_field("nonsense").is_err());
    }

    #[test]
    fn fields_are_bounded_and_checked() {
        let mut t = film();
        assert!(t.set_field("year", "1700").is_err());
        assert!(t.set_field("rating", "11").is_err());
        assert!(t.set_field("title", "  ").is_err());
        assert!(t.set_field("season", "x").is_err());
        t.set_field("overview", &"x".repeat(30000)).unwrap();
        assert_eq!(t.field("overview").chars().count(), 20000);
        t.set_field("introEnd", "90").unwrap();
        assert_eq!(t.field("introStart"), "0");
        t.set_field("introEnd", "").unwrap();
        assert_eq!(t.field("introStart"), "");
        assert!(film().edit_fields(&changes(&[("network", "x")]), true).is_err(), "a film has no network");
    }

    #[test]
    fn where_a_value_came_from_can_be_worked_out() {
        let mut t = TitleState::new(
            TitleKind::Film,
            &[
                ("title", "X"),
                ("poster", "cache:thumb-1"),
                ("backdrop", "/media/x/fanart.jpg"),
                ("banner", "cache:made-1"),
                ("logo", "https://a.example/l.png"),
            ],
        );
        assert_eq!(t.source_of("title"), Some(Source::File));
        assert_eq!(t.source_of("poster"), Some(Source::Frame));
        assert_eq!(t.source_of("backdrop"), Some(Source::Local));
        assert_eq!(t.source_of("banner"), Some(Source::Made));
        assert_eq!(t.source_of("logo"), None);
        assert_eq!(t.source_of("year"), None);
        t.provider = Some((Source::Tmdb, "1".into()));
        assert_eq!(t.source_of("title"), Some(Source::Tmdb));
        assert_eq!(t.source_of("logo"), Some(Source::Tmdb));
    }

    #[test]
    fn sources_have_names_and_labels() {
        for (s, name, label) in [
            (Source::You, "you", "You"),
            (Source::File, "file", "File name"),
            (Source::Nfo, "nfo", "NFO file"),
            (Source::Local, "local", "Beside the file"),
            (Source::WittyInfo, "wittyinfo", "The title\u{2019}s .wittyinfo"),
            (Source::Frame, "frame", "From the video"),
            (Source::Made, "made", "Made from its title"),
            (Source::Probe, "probe", "The file itself"),
            (Source::Saved, "saved", "Saved earlier"),
            (Source::Tmdb, "tmdb", "TMDB"),
            (Source::TmdbTv, "tmdb-tv", "TMDB"),
            (Source::Tvdb, "tvdb", "TheTVDB"),
            (Source::Tvmaze, "tvmaze", "TVmaze"),
            (Source::Anilist, "anilist", "AniList"),
            (Source::Wikidata, "wikidata", "Wikidata"),
            (Source::Agent("mine".into()), "agent:mine", "Custom agent"),
        ] {
            assert_eq!(s.as_str(), name);
            assert_eq!(s.label(), label);
            assert_eq!(Source::parse(name), s);
        }
        assert!(!Source::You.is_service() && !Source::File.is_service() && !Source::Nfo.is_service());
        assert!(Source::Saved.is_service() && Source::Tmdb.is_service() && Source::Agent("x".into()).is_service());
        assert_eq!(Source::parse("somewhere").label(), "somewhere");
        assert_eq!(serde_json::to_string(&Source::TmdbTv).unwrap(), "\"tmdb-tv\"");
    }

    fn eps() -> Episodes {
        let mut m = Episodes::new();
        m.insert(
            (1, 1),
            EpisodeMeta {
                id: "a".into(),
                season: 1,
                number: 1,
                title: "Pilot".into(),
                overview: "First.".into(),
                aired: "2010-01-01".into(),
                runtime_min: 22,
                image: "https://img.example/e.jpg".into(),
                ..Default::default()
            },
        );
        m.insert(
            (3, 7),
            EpisodeMeta { id: "b".into(), season: 3, number: 7, title: "Seven".into(), ..Default::default() },
        );
        m.insert(
            (3, 8),
            EpisodeMeta { id: "c".into(), season: 3, number: 8, title: "Eight".into(), ..Default::default() },
        );
        m
    }

    #[test]
    fn episodes_are_listed_and_matched() {
        let p = preview_episodes(&[(1, 1), (1, 2), (3, 7)], &eps());
        assert_eq!((p.total, p.known, p.unknown.clone()), (3, 2, vec!["S01E02".to_string()]));
        let mut t = TitleState::new(TitleKind::Episode, &[("title", "S01E01"), ("season", "1"), ("episode", "1")]);
        let rep = apply_episode_meta(&mut t, &Source::Tvmaze, &eps(), false).unwrap();
        assert_eq!(
            (t.field("title"), t.field("overview"), t.field("aired"), t.field("poster")),
            ("Pilot", "First.", "2010-01-01", "https://img.example/e.jpg")
        );
        assert_eq!(rep.runtime_min, Some(22));
        assert_eq!(t.provider, Some((Source::Tvmaze, "a".into())));
        // A double episode is named after both.
        let mut d = TitleState::new(TitleKind::Episode, &[("season", "3"), ("episode", "7"), ("episodeEnd", "8")]);
        apply_episode_meta(&mut d, &Source::Tvmaze, &eps(), false).unwrap();
        assert_eq!(d.field("title"), "Seven / Eight");
        // Text kept when asked.
        let mut k = TitleState::new(TitleKind::Episode, &[("title", "Mine"), ("season", "1"), ("episode", "1")]);
        apply_episode_meta(&mut k, &Source::Tvmaze, &eps(), true).unwrap();
        assert_eq!(k.field("title"), "Mine");
        // A number the service doesn't know changes nothing.
        let mut u = TitleState::new(TitleKind::Episode, &[("title", "X"), ("season", "9"), ("episode", "9")]);
        assert!(apply_episode_meta(&mut u, &Source::Tvmaze, &eps(), false).is_none());
        assert_eq!(u.field("title"), "X");
    }

    #[test]
    fn renumbered_episodes_stay() {
        let mut t = TitleState::new(TitleKind::Episode, &[("title", "S01E01"), ("season", "1"), ("episode", "1")]);
        let n = EpisodeNumber { id: 1, season: Some(3), episode: Some(7), episode_end: None };
        assert!(remap_episode(&mut t, &n, Some(&Source::Tvmaze), Some(&eps())).unwrap());
        assert_eq!((t.field("season"), t.field("episode"), t.field("title")), ("3", "7", "Seven"));
        assert!(t.meta.locks.contains("episode") && t.meta.locks.contains("season"));
        // A scan rebuilds it from the file name (S01E01); the locked numbers are put back.
        let previous = t.clone();
        let mut rebuilt =
            TitleState::new(TitleKind::Episode, &[("title", "S01E01"), ("season", "1"), ("episode", "1")]);
        rebuilt.keep_locked(&previous);
        assert_eq!((rebuilt.field("season"), rebuilt.field("episode")), ("3", "7"));
        // Same numbers again: nothing to do.
        assert!(!remap_episode(&mut t, &n, Some(&Source::Tvmaze), Some(&eps())).unwrap());
        // Without a service the numbers still move.
        let mut u = TitleState::new(TitleKind::Episode, &[("season", "1"), ("episode", "1")]);
        assert!(
            remap_episode(
                &mut u,
                &EpisodeNumber { id: 2, season: Some(2), episode: Some(2), episode_end: Some(3) },
                None,
                None
            )
            .unwrap()
        );
        assert_eq!((u.field("season"), u.field("episode"), u.field("episodeEnd")), ("2", "2", "3"));
    }
}
