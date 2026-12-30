// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title's details between the database and [`TitleState`] (LIB-043, LIB-044): each field with where it came from,
//! the locks, the match. The item row holds the values, `sources` and `locks` hold their history, and `item_meta`
//! holds the match.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use wms_db::rusqlite::{Connection, OptionalExtension, params};
use wms_metadata::Source;
use wms_metadata::merge::{Baseline, MatchState, TitleKind, TitleMeta, TitleState, field_names};

use crate::module_rating::{FIELD as RATING, ModuleRating, OTHER_RATING, Other, in_force};
use crate::{Error, ItemKind, now};

/// The fields whose values live in the item's `extra` JSON, not in a column.
const EXTRA_FIELDS: [&str; 7] = ["director", "edition", "series", "network", "status", "introStart", "introEnd"];

/// The four pictures a title has, as field names.
pub(crate) const ART_FIELDS: [&str; 4] = ["poster", "backdrop", "banner", "logo"];

/// What kind of title an item is, for which fields it has. None for what describing doesn't cover (seasons, music).
pub(crate) fn title_kind(kind: ItemKind) -> Option<TitleKind> {
    match kind {
        ItemKind::Movie | ItemKind::Video | ItemKind::Extra => Some(TitleKind::Film),
        ItemKind::Show => Some(TitleKind::Show),
        ItemKind::Episode => Some(TitleKind::Episode),
        _ => None,
    }
}

/// The picture role a field is kept under: an episode's poster is its still.
pub(crate) fn role_of(kind: TitleKind, field: &str) -> &'static str {
    match field {
        "poster" if kind == TitleKind::Episode => "thumbnail",
        "poster" => "poster",
        "backdrop" => "backdrop",
        "banner" => "banner",
        _ => "logo",
    }
}

/// An item as describing sees it.
#[derive(Debug, Clone)]
pub(crate) struct Title {
    pub id: i64,
    pub library_id: i64,
    pub parent_id: Option<i64>,
    pub item_kind: ItemKind,
    pub key: String,
    pub state: TitleState,
    pub runtime_ms: Option<i64>,
    pub ids: BTreeMap<String, String>,
    pub extra: Map<String, Value>,
    pub facts_asked: bool,
    /// The match state word the row had.
    pub match_word: String,
    /// Its module's rating was put aside to look the title up ([`Title::set_module_rating_aside`]).
    pub aside: bool,
    /// A stored description was wiki code and has been taken out ([`TitleState::drop_wiki_code`]).
    pub dropped_text: bool,
}

/// Everything a change could touch, to put back (LIB-047).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    pub state: TitleState,
    pub runtime_ms: Option<i64>,
    pub ids: BTreeMap<String, String>,
    #[serde(default)]
    pub credits: Vec<crate::describe::credits::StoredCredit>,
}

fn list(text: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(text).unwrap_or_default()
}

fn joined(text: &str) -> String {
    list(text).join("|")
}

fn to_list(v: &str) -> String {
    let items: Vec<&str> = v.split('|').filter(|s| !s.is_empty()).collect();
    serde_json::to_string(&items).unwrap_or_else(|_| "[]".into())
}

fn mode_word(m: MatchState) -> &'static str {
    match m {
        MatchState::Auto => "auto",
        MatchState::Manual => "manual",
        MatchState::None => "none",
    }
}

fn mode_of(word: &str) -> MatchState {
    match word {
        "manual" => MatchState::Manual,
        "none" => MatchState::None,
        _ => MatchState::Auto,
    }
}

/// Loads an item for describing; `NotFound` when there is none.
pub(crate) fn load(c: &Connection, id: i64) -> Result<Title, Error> {
    type Row = (
        i64,
        i64,
        Option<i64>,
        String,
        String,
        String,
        String,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<String>,
        Option<String>,
        Option<String>,
        String,
        String,
        String,
        Option<f64>,
        Option<String>,
        Option<i64>,
        String,
        String,
        String,
        String,
        String,
        Option<i64>,
        Option<String>,
    );
    let row: Row = c
        .query_row(
            "SELECT i.id, i.library_id, i.parent_id, i.kind, i.key, i.title, i.sort_title, i.number, i.number_end,
               i.year, i.released, i.overview, i.tagline, i.genres, i.studios, i.tags, i.rating, i.content_rating,
               i.runtime_ms, i.ids, i.sources, i.locks, i.match_state, i.extra, p.number, p.kind
             FROM items i LEFT JOIN items p ON p.id = i.parent_id WHERE i.id = ?1",
            [id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                    r.get(12)?,
                    r.get(13)?,
                    r.get(14)?,
                    r.get(15)?,
                    r.get(16)?,
                    r.get(17)?,
                    r.get(18)?,
                    r.get(19)?,
                    r.get(20)?,
                    r.get(21)?,
                    r.get(22)?,
                    r.get(23)?,
                    r.get(24)?,
                    r.get(25)?,
                ))
            },
        )
        .optional()?
        .ok_or(Error::NotFound)?;
    let item_kind = ItemKind::from_word(&row.3).unwrap_or(ItemKind::Video);
    let kind = title_kind(item_kind)
        .ok_or_else(|| Error::invalid("item", "Only movies, shows and episodes have details to look up."))?;
    let extra: Map<String, Value> = serde_json::from_str(&row.23).unwrap_or_default();
    let mut st = TitleState::new(kind, &[]);
    let mut put = |f: &str, v: String| {
        if field_names(kind).contains(&f) {
            st.fields.insert(f.to_string(), v);
        }
    };
    put("title", row.5.clone());
    put("sortTitle", row.6.clone());
    put("year", row.9.map(|y| y.to_string()).unwrap_or_default());
    put("overview", row.11.clone().unwrap_or_default());
    put("tagline", row.12.clone().unwrap_or_default());
    put("genres", joined(&row.13));
    put("studios", joined(&row.14));
    put("tags", joined(&row.15));
    put("rating", row.16.map(wms_metadata::model::float_str).unwrap_or_default());
    put("contentRating", row.17.clone().unwrap_or_default());
    put("aired", row.10.clone().unwrap_or_default());
    put("episode", row.7.map(|n| n.to_string()).unwrap_or_default());
    put("episodeEnd", row.8.map(|n| n.to_string()).unwrap_or_default());
    if row.25.as_deref() == Some("season") {
        put("season", row.24.map(|n| n.to_string()).unwrap_or_default());
    } else {
        put("season", String::new());
    }
    for f in EXTRA_FIELDS {
        let v = match extra.get(f) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        put(f, v);
    }
    // Pictures.
    let mut stmt = c.prepare_cached("SELECT role, source, location FROM item_pictures WHERE item_id = ?1")?;
    let pics: Vec<(String, String, String)> =
        stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    let sources_json: BTreeMap<String, String> = serde_json::from_str(&row.20).unwrap_or_default();
    let mut sources: BTreeMap<String, Source> = BTreeMap::new();
    for (f, s) in &sources_json {
        if field_names(kind).contains(&f.as_str()) {
            sources.insert(f.clone(), Source::parse(s));
        }
    }
    for f in ART_FIELDS {
        let role = role_of(kind, f);
        if let Some((_, source, location)) = pics.iter().find(|(r, _, _)| r == role) {
            put(f, location.clone());
            if !sources.contains_key(f) {
                let s = match source.as_str() {
                    "beside" | "module" => Source::Local,
                    "embedded" => Source::Probe,
                    other => Source::parse(other),
                };
                sources.insert(f.to_string(), s);
            }
        }
    }
    let _ = &mut put;
    let locks: BTreeSet<String> =
        serde_json::from_str::<Vec<String>>(&row.21).unwrap_or_default().into_iter().collect();
    let mut meta = TitleMeta { locks, sources, ..TitleMeta::default() };
    let m: Option<(String, String, String, String, i64, String)> = c
        .query_row(
            "SELECT provider, provider_id, mode, baseline, facts_asked, owned FROM item_meta WHERE item_id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )
        .optional()?;
    let mut facts_asked = false;
    let mut owned: BTreeMap<String, String> = BTreeMap::new();
    if let Some((provider, provider_id, mode, baseline, asked, own)) = m {
        owned = serde_json::from_str(&own).unwrap_or_default();
        if !provider.is_empty() {
            st.provider = Some((Source::parse(&provider), provider_id));
        }
        meta.match_state = mode_of(&mode);
        let base: BTreeMap<String, (String, String)> = serde_json::from_str(&baseline).unwrap_or_default();
        meta.baseline = base
            .into_iter()
            .map(|(f, (value, source))| {
                (f, Baseline { value, source: (!source.is_empty()).then(|| Source::parse(&source)) })
            })
            .collect();
        facts_asked = asked != 0;
    }
    // What was suggested in the background.
    let sug: Option<(String, i64)> = c
        .query_row("SELECT candidates, at FROM match_suggestions WHERE item_id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    if let Some((cands, at)) = sug {
        meta.suggestions = serde_json::from_str(&cands).unwrap_or_default();
        meta.suggested_at = at;
    }
    st.meta = meta;
    // What a person owns stands even if something rewrote the row since (a rescan): LIB-044.
    for (f, v) in &owned {
        if (st.meta.locks.contains(f) || st.meta.sources.get(f) == Some(&Source::You))
            && field_names(kind).contains(&f.as_str())
        {
            st.fields.insert(f.clone(), v.clone());
        }
    }
    let dropped_text = st.drop_wiki_code();
    let ids: BTreeMap<String, String> = serde_json::from_str(&row.19).unwrap_or_default();
    Ok(Title {
        id: row.0,
        library_id: row.1,
        parent_id: row.2,
        item_kind,
        key: row.4,
        state: st,
        runtime_ms: row.18,
        ids,
        extra,
        facts_asked,
        match_word: row.22,
        aside: false,
        dropped_text,
    })
}

/// Set on a title that is asked its length again although it has everything else.
pub(crate) const ASK_LENGTH: &str = "askLength";

/// Which of the lengths a disc has is the film's, by the lengths found under its name, all in milliseconds. A disc's
/// longest title may be an extra. None: a found one that fits none of them is set aside.
fn length_on_disc(on_disc: &[i64], found: &[i64]) -> Option<i64> {
    found.iter().find_map(|found| {
        let off = |ms: &i64| (ms - found).abs();
        on_disc.iter().copied().min_by_key(off).filter(|ms| off(ms) <= (found / 10).max(60_000))
    })
}

impl Title {
    /// Takes the first of the lengths found under a title's name, in milliseconds, unless its files say their own.
    pub(crate) fn take_length(&mut self, found: &[i64]) {
        let on_disc = self.extra.get("discLength").and_then(|d| d.get("titles")).and_then(Value::as_array);
        let on_disc: Vec<i64> = on_disc.into_iter().flatten().filter_map(Value::as_i64).collect();
        self.runtime_ms = if on_disc.is_empty() {
            self.runtime_ms.or(found.first().copied())
        } else {
            length_on_disc(&on_disc, found).or(self.runtime_ms)
        };
    }

    /// Before a title is looked up: puts what a service or a file said of its rating back in the place of its module's,
    /// so that what is found now is weighed against that. [`save`] has the stricter hold again.
    pub(crate) fn set_module_rating_aside(&mut self) {
        let Some(r) = ModuleRating::of(&self.extra) else { return };
        let meta = &mut self.state.meta;
        if self.aside || meta.sources.get(RATING) == Some(&Source::You) || meta.locks.contains(RATING) {
            return;
        }
        self.aside = true;
        if self.state.fields.get(RATING) != Some(&r.value) {
            return;
        }
        let other = Other::of(&self.extra).unwrap_or_default();
        match other.source {
            Some(s) => meta.sources.insert(RATING.into(), Source::parse(&s)),
            None => meta.sources.remove(RATING),
        };
        self.state.fields.insert(RATING.into(), other.value.unwrap_or_default());
    }
}

/// The id key a service goes under in an item's `ids`.
pub(crate) fn id_key(s: &Source) -> String {
    match s {
        Source::TmdbTv => "tmdb".into(),
        other => other.as_str(),
    }
}

/// Finds the season of a show with this number, or makes it. Returns its id.
fn season_of(c: &Connection, show: i64, library: i64, number: i64) -> Result<i64, Error> {
    if let Some(id) = c
        .query_row(
            "SELECT id FROM items WHERE parent_id = ?1 AND kind = 'season' AND number = ?2",
            params![show, number],
            |r| r.get(0),
        )
        .optional()?
    {
        return Ok(id);
    }
    // A season's key is its show's, then its number: keys are unique in a library.
    let show_key: String = c.query_row("SELECT key FROM items WHERE id = ?1", [show], |r| r.get(0))?;
    let name = if number == 0 { "Specials".to_string() } else { format!("Season {number}") };
    let t = now();
    c.execute(
        "INSERT INTO items (library_id, parent_id, kind, key, title, sort_title, number, added_at, updated_at)
         VALUES (?1, ?2, 'season', ?3, ?4, ?5, ?6, ?7, ?7)",
        params![library, show, format!("{show_key}\nseason:{number}"), name, name.to_lowercase(), number, t],
    )?;
    Ok(c.last_insert_rowid())
}

fn opt_int(v: &str) -> Option<i64> {
    v.trim().parse().ok()
}

/// Writes a title back: every column its kind has, the provenance, the match, the pictures and the search index.
/// `country` is the country whose certificates give the age limit.
pub(crate) fn save(c: &Connection, t: &mut Title, country: &str) -> Result<(), Error> {
    let kind = t.state.kind;
    let has = |name: &str| field_names(kind).contains(&name);
    // Of the rating its module gave it and what a service or a file says the stricter holds, but not over what a person
    // chose.
    let module_rating = ModuleRating::of(&t.extra).filter(|_| has(RATING));
    let given = module_rating.clone().filter(|_| t.state.meta.sources.get(RATING) != Some(&Source::You)).map(|r| {
        let said = t.state.field(RATING).to_owned();
        let kept = Other::of(&t.extra);
        let other = if !t.aside && said == r.value {
            kept
        } else if said.is_empty() {
            None
        } else {
            // One that says the same as before is held to at least what it was.
            let before = kept.filter(|k| k.value.as_deref() == Some(&*said));
            let age = wms_core::ratings::kept_age(&said, Some(country));
            Some(Other {
                age: age.max(before.as_ref().and_then(|b| b.age)),
                kind: before.and_then(|b| b.kind),
                source: t.state.meta.sources.get(RATING).map(Source::as_str),
                value: Some(said),
            })
        };
        let holds = in_force(&r, other.as_ref());
        t.state.fields.insert(RATING.into(), holds.value.clone().unwrap_or_default());
        let source = holds.source.as_deref().map_or(Source::Local, Source::parse);
        t.state.meta.sources.insert(RATING.into(), source);
        t.extra.insert(OTHER_RATING.into(), serde_json::json!(other));
        t.aside = false;
        holds
    });
    if module_rating.is_some() {
        // Whose limit it is held to goes with the rating.
        match given.as_ref().and_then(|g| g.kind.clone()) {
            Some(kind) => t.extra.insert("ratedAs".into(), kind.into()),
            None => t.extra.remove("ratedAs"),
        };
    }
    let f = |name: &str| t.state.field(name).to_string();
    for name in EXTRA_FIELDS {
        if has(name) {
            let v = f(name);
            if v.is_empty() {
                t.extra.remove(name);
            } else if matches!(name, "introStart" | "introEnd") {
                let n: f64 = v.parse().unwrap_or(0.0);
                t.extra.insert(name.into(), serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number));
            } else {
                t.extra.insert(name.into(), Value::String(v));
            }
        }
    }
    let age = if let Some(r) = &given {
        r.age
    } else if has("contentRating") && !f("contentRating").is_empty() {
        wms_core::ratings::kept_age(&f("contentRating"), Some(country))
    } else {
        None
    };
    let sources: BTreeMap<String, String> = t.state.meta.sources.iter().map(|(k, v)| (k.clone(), v.as_str())).collect();
    let locks: Vec<&String> = t.state.meta.locks.iter().collect();
    let provider = t.state.provider.clone();
    crate::other_titles::keep_only(&mut t.extra, provider.as_ref());
    if let Some((s, id)) = &provider
        && !id.is_empty()
    {
        t.ids.insert(id_key(s), id.clone());
    }
    let word = match (t.state.meta.match_state, &provider) {
        (MatchState::Manual, _) => "manual",
        (MatchState::None, _) => "none",
        (MatchState::Auto, Some(_)) => "matched",
        (MatchState::Auto, None) if t.match_word == "needs-look" && !t.state.meta.suggestions.is_empty() => {
            "needs-look"
        }
        (MatchState::Auto, None) => "unmatched",
    };
    t.match_word = word.to_string();
    // The season an episode sits in follows its season number.
    let mut parent = t.parent_id;
    if kind == TitleKind::Episode
        && let Some(n) = opt_int(&f("season"))
    {
        let (show, current): (Option<i64>, Option<i64>) = match t.parent_id {
            Some(p) => c.query_row(
                "SELECT CASE WHEN kind = 'season' THEN parent_id ELSE id END, number FROM items WHERE id = ?1",
                [p],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?,
            None => (None, None),
        };
        if let Some(show) = show
            && current != Some(n)
        {
            parent = Some(season_of(c, show, t.library_id, n)?);
        }
    }
    let numbers = (kind == TitleKind::Episode).then(|| (opt_int(&f("episode")), opt_int(&f("episodeEnd"))));
    c.execute(
        "UPDATE items SET title = ?2, sort_title = ?3, year = CASE WHEN ?4 THEN ?5 ELSE year END,
           overview = CASE WHEN ?6 THEN nullif(?7, '') ELSE overview END,
           tagline = CASE WHEN ?8 THEN nullif(?9, '') ELSE tagline END,
           genres = CASE WHEN ?10 THEN ?11 ELSE genres END, studios = CASE WHEN ?12 THEN ?13 ELSE studios END,
           tags = CASE WHEN ?14 THEN ?15 ELSE tags END,
           rating = CASE WHEN ?16 THEN ?17 ELSE rating END,
           content_rating = CASE WHEN ?18 THEN nullif(?19, '') ELSE content_rating END,
           min_age = CASE WHEN ?18 THEN ?20 ELSE min_age END,
           released = CASE WHEN ?21 THEN nullif(?22, '') ELSE released END,
           number = CASE WHEN ?23 THEN ?24 ELSE number END, number_end = CASE WHEN ?23 THEN ?25 ELSE number_end END,
           runtime_ms = ?26, ids = ?27, sources = ?28, locks = ?29, match_state = ?30, extra = ?31, parent_id = ?32,
           updated_at = ?33
         WHERE id = ?1",
        params![
            t.id,
            f("title"),
            if f("sortTitle").is_empty() { f("title").to_lowercase() } else { f("sortTitle") },
            has("year"),
            opt_int(&f("year")),
            has("overview"),
            f("overview"),
            has("tagline"),
            f("tagline"),
            has("genres"),
            to_list(&f("genres")),
            has("studios"),
            to_list(&f("studios")),
            has("tags"),
            to_list(&f("tags")),
            has("rating"),
            f("rating").parse::<f64>().ok(),
            has("contentRating"),
            f("contentRating"),
            age,
            has("aired"),
            f("aired"),
            numbers.is_some(),
            numbers.and_then(|n| n.0),
            numbers.and_then(|n| n.1),
            t.runtime_ms,
            serde_json::to_string(&t.ids).unwrap_or_else(|_| "{}".into()),
            serde_json::to_string(&sources).unwrap_or_else(|_| "{}".into()),
            serde_json::to_string(&locks).unwrap_or_else(|_| "[]".into()),
            word,
            serde_json::to_string(&t.extra).unwrap_or_else(|_| "{}".into()),
            parent,
            now(),
        ],
    )?;
    t.parent_id = parent;
    let (prov, prov_id) = provider.map(|(s, i)| (s.as_str(), i)).unwrap_or_default();
    let baseline: BTreeMap<&String, (String, String)> = t
        .state
        .meta
        .baseline
        .iter()
        .map(|(k, b)| (k, (b.value.clone(), b.source.as_ref().map(Source::as_str).unwrap_or_default())))
        .collect();
    let owned: BTreeMap<&String, &String> = t
        .state
        .fields
        .iter()
        .filter(|(f, _)| t.state.meta.locks.contains(*f) || t.state.meta.sources.get(*f) == Some(&Source::You))
        .collect();
    c.execute(
        "INSERT INTO item_meta (item_id, provider, provider_id, mode, baseline, facts_asked, owned)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (item_id) DO UPDATE SET provider = ?2, provider_id = ?3, mode = ?4, baseline = ?5, facts_asked = ?6,
           owned = ?7",
        params![
            t.id,
            prov,
            prov_id,
            mode_word(t.state.meta.match_state),
            serde_json::to_string(&baseline).unwrap_or_else(|_| "{}".into()),
            i64::from(t.facts_asked),
            serde_json::to_string(&owned).unwrap_or_else(|_| "{}".into()),
        ],
    )?;
    // Suggestions.
    if t.state.meta.suggestions.is_empty() {
        c.execute("DELETE FROM match_suggestions WHERE item_id = ?1", [t.id])?;
    } else {
        c.execute(
            "INSERT INTO match_suggestions (item_id, candidates, at) VALUES (?1, ?2, ?3)
             ON CONFLICT (item_id) DO UPDATE SET candidates = ?2, at = ?3",
            params![
                t.id,
                serde_json::to_string(&t.state.meta.suggestions).unwrap_or_else(|_| "[]".into()),
                if t.state.meta.suggested_at > 0 { t.state.meta.suggested_at } else { now() }
            ],
        )?;
    }
    // Pictures: only the four a match can give, and only for kinds that have them.
    for name in ART_FIELDS {
        if !has(name) {
            continue;
        }
        let role = role_of(kind, name);
        let v = f(name);
        if v.is_empty() {
            c.execute("DELETE FROM item_pictures WHERE item_id = ?1 AND role = ?2", params![t.id, role])?;
        } else {
            let source = t.state.source_of(name).map(|s| s.as_str()).unwrap_or_else(|| "made".into());
            c.execute(
                "INSERT INTO item_pictures (item_id, role, source, location) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (item_id, role) DO UPDATE SET source = ?3, location = ?4",
                params![t.id, role, source, v],
            )?;
        }
    }
    crate::search::index(c, t.id)?;
    Ok(())
}

/// The country whose certificates a library keeps: its option, else the server's.
pub(crate) fn country_of(options: &Value, default: &str) -> String {
    options.get("ratingCountry").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or(default).to_string()
}

/// The country whose certificates the server keeps, as last told by whoever built the sources.
pub(crate) fn default_country(c: &Connection) -> String {
    c.query_row("SELECT value FROM describe_kv WHERE key = 'ratingCountry'", [], |r| r.get::<_, String>(0))
        .optional()
        .ok()
        .flatten()
        .unwrap_or_else(|| "US".into())
}

#[cfg(test)]
mod tests {
    use super::length_on_disc;

    #[test]
    fn a_found_length_picks_the_film_among_a_discs_titles() {
        let disc = [1_310_409, 800_000, 656_400, 600_500, 14_000];
        assert_eq!(length_on_disc(&disc, &[11 * 60_000]), Some(656_400), "the film, not the longer extra");
        assert_eq!(length_on_disc(&disc, &[635 * 60_000]), None, "no title is like it");
        assert_eq!(length_on_disc(&disc, &[635 * 60_000, 10 * 60_000]), Some(600_500), "the next one found");
        assert_eq!(length_on_disc(&disc, &[]), None);
    }
}
