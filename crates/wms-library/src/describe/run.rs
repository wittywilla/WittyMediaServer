// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Describing items (LIB-033 to LIB-036, LIB-051, LIB-054, LIB-057 to LIB-060, LIB-133): what a scan found is read
//! beside the media, then looked up. A lookup fills only what is missing, never what a person owns, and a failure is
//! logged and the rest goes on.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::Value;
use wms_core::Change;
use wms_db::rusqlite::{self, Connection, OptionalExtension};
use wms_metadata::SearchQuery;
use wms_metadata::merge::{self, MatchState, TitleKind, TitleState};
use wms_metadata::model::{Details, Episodes, Source};
use wms_scan::names;
use wms_scan::names::rules::RuleSet;

use super::local::{self, Where};
use super::store::{self, ART_FIELDS, Title};
use super::{LibCtx, Sources, agents, art, credits};
use crate::{Error, ItemKind, Library};

/// What a describe pass did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DescribeReport {
    /// Titles looked at.
    pub described: usize,
    /// Titles an online source was asked about.
    pub looked_up: usize,
    /// Titles that found a match.
    pub matched: usize,
    /// Titles no source could place.
    pub unmatched: usize,
    /// Titles that have nothing to describe (or were gone).
    pub skipped: usize,
    /// Titles changed.
    pub changed: usize,
    /// Episodes filled from their show's list.
    pub episodes: usize,
    /// What went wrong, by item id: a lookup that failed, or a file that couldn't be read.
    pub problems: Vec<(i64, String)>,
}

/// What a describe pass needs to know about one item before it looks anything up.
#[derive(Debug)]
pub(crate) struct Inputs {
    pub title: Title,
    pub lib: LibCtx,
    pub at: Where,
    /// The name the file or folder suggests.
    pub file_name: String,
    pub file_year: Option<i32>,
    /// A show's episodes: id, season, number, end.
    pub episodes: Vec<(i64, i32, i32)>,
    /// The id a name carries (`[tmdbid-123]`).
    pub named_id: Option<names::MatchRef>,
    /// Where the library's naming rule says to look: `auto` (or empty), `none`, or one source (LIB-030).
    pub rule_lookup: String,
    /// Whether a service's credits are kept for it.
    pub has_credits: bool,
}

fn media_of(c: &Connection, id: i64) -> Result<Option<PathBuf>, Error> {
    Ok(c.query_row(
        "SELECT path FROM media_files WHERE item_id = ?1 AND missing = 0 ORDER BY part LIMIT 1",
        [id],
        |r| r.get::<_, String>(0),
    )
    .optional()?
    .map(PathBuf::from))
}

/// The folder a show lives in: its key when that is a folder, else under a library folder, else above its first file.
pub(crate) fn show_dir_of(c: &Connection, show: i64, key: &str, roots: &[PathBuf]) -> Result<Option<PathBuf>, Error> {
    let relative = key;
    let key = Path::new(key);
    if key.is_absolute() && key.is_dir() {
        return Ok(Some(key.to_path_buf()));
    }
    for r in roots {
        let p = r.join(relative);
        if p.is_dir() {
            return Ok(Some(p));
        }
    }
    let first: Option<String> = c
        .query_row(
            "SELECT m.path FROM media_files m JOIN items e ON e.id = m.item_id
             LEFT JOIN items s ON s.id = e.parent_id
             WHERE (e.parent_id = ?1 OR s.parent_id = ?1) AND m.missing = 0 ORDER BY m.path LIMIT 1",
            [show],
            |r| r.get(0),
        )
        .optional()?;
    let Some(first) = first else { return Ok(None) };
    // The folder above the file, and above a season folder.
    let mut dir = Path::new(&first).parent().map(Path::to_path_buf);
    if let Some(d) = &dir
        && d.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| names::episode::season_dir_number(n).is_some() || names::episode::is_specials_dir(n))
    {
        dir = d.parent().map(Path::to_path_buf);
    }
    Ok(dir)
}

/// A film's title from its file's name, as a scan gives it: with what tells it from the others in its folder that would
/// be called the same.
pub(crate) fn told_apart(c: &Connection, inp: &Inputs) -> Result<String, Error> {
    let alone = || inp.file_name.clone();
    let Some(media) = inp.at.media.as_deref().filter(|_| !inp.at.disc) else { return Ok(alone()) };
    let Some(dir) = media.parent() else { return Ok(alone()) };
    if inp.lib.kind.is_creator() || inp.lib.kind == names::LibraryKind::Commercials {
        return Ok(alone());
    }
    // Between "folder/" and the character after "/": the index on path finds them.
    let within = format!("{}{}", dir.to_string_lossy(), std::path::MAIN_SEPARATOR);
    let beside: Vec<PathBuf> = c
        .prepare_cached(
            "SELECT m.path FROM media_files m JOIN items i ON i.id = m.item_id
             WHERE m.path > ?1 AND m.path < ?1 || char(0x10FFFF) AND i.library_id = ?2 AND i.kind = 'movie'
               AND m.missing = 0 AND m.part = (SELECT min(part) FROM media_files WHERE item_id = i.id)
             ORDER BY m.path",
        )?
        .query_map(rusqlite::params![within, inp.lib.id], |r| r.get::<_, String>(0))?
        .map(|p| p.map(PathBuf::from))
        .collect::<Result<_, _>>()?;
    let rules = RuleSet::lenient(inp.lib.roots.clone(), crate::rules::rules_of(c, inp.lib.id)?);
    let opts = names::ParseOptions { rules: Some(&rules), ..names::ParseOptions::default() };
    let mut files = Vec::new();
    for path in beside.iter().filter(|p| p.parent() == Some(dir)) {
        let p = names::parse_path_with(inp.lib.kind, &names::rules::root_for(&inp.lib.roots, path), path, &opts);
        let named = p.rule.as_ref().is_some_and(|r| r.title.is_some());
        let same = p.title.to_lowercase() == inp.file_name.to_lowercase() && p.year == inp.file_year;
        if same && !named && p.extra.is_none() {
            files.push((path.as_path() == media, path.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
        }
    }
    let Some(own) = files.iter().position(|(own, _)| *own).filter(|_| files.len() > 1) else { return Ok(alone()) };
    let names: Vec<&str> = files.iter().map(|(_, n)| n.as_ref()).collect();
    Ok(names::told_apart(&inp.file_name, inp.file_year, &names).swap_remove(own))
}

/// Reads an item and what is around it.
pub(crate) fn read_inputs(c: &Connection, id: i64) -> Result<Inputs, Error> {
    let title = store::load(c, id)?;
    let lib = super::lib_ctx(c, title.library_id, &store::default_country(c))?;
    let mut at = Where::default();
    let mut file_name = String::new();
    let mut file_year = None;
    let mut named_id = None;
    let mut rule_lookup = String::new();
    let mut episodes = Vec::new();
    match title.state.kind {
        TitleKind::Show => {
            let base = Path::new(&title.key)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| title.key.clone());
            let (n, y) = names::parse_name(&base);
            file_name = n;
            file_year = y;
            named_id = names::id_tag(&base);
            at.show_dir = show_dir_of(c, title.id, &title.key, &lib.roots)?;
            let mut stmt = c.prepare_cached(
                "SELECT e.id, coalesce(s.number, 0), coalesce(e.number, 0) FROM items e JOIN items s ON s.id = e.parent_id
                 WHERE s.parent_id = ?1 AND e.kind = 'episode' AND e.number IS NOT NULL AND s.kind = 'season'",
            )?;
            episodes = stmt
                .query_map([id], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as i32, r.get::<_, i64>(2)? as i32)))?
                .collect::<Result<_, _>>()?;
            // What a person renumbered stands even if a rescan has put the row back (LIB-044, LIB-051).
            for e in &mut episodes {
                if let Ok(t) = store::load(c, e.0) {
                    e.1 = t.state.field("season").parse().unwrap_or(e.1);
                    e.2 = t.state.field("episode").parse().unwrap_or(e.2);
                }
            }
        }
        TitleKind::Episode => {
            at.media = media_of(c, id)?;
            at.name_year = None;
        }
        TitleKind::Film => {
            at.media = media_of(c, id)?;
            if let Some(m) = &at.media {
                let root = lib
                    .roots
                    .iter()
                    .find(|r| m.starts_with(r))
                    .cloned()
                    .unwrap_or_else(|| m.parent().unwrap_or(m).to_path_buf());
                at.disc = m.is_dir();
                let rules = RuleSet::lenient(lib.roots.clone(), crate::rules::rules_of(c, lib.id)?);
                let opts = names::ParseOptions { disc: at.disc, rules: Some(&rules), ..names::ParseOptions::default() };
                let p = names::parse_path_with(lib.kind, &root, m, &opts);
                rule_lookup = p.rule.map(|r| r.lookup).unwrap_or_default();
                file_name = p.title;
                file_year = p.year;
                named_id = p.id;
                at.name_year = file_year;
            }
            if file_name.is_empty() {
                let base = Path::new(&title.key)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| title.key.clone());
                let (n, y) = names::parse_name(&base);
                file_name = n;
                file_year = y;
            }
        }
    }
    at.stored_info = c
        .query_row(
            "SELECT body FROM wittyinfo WHERE target = ?1 AND target_id = ?2 AND season = -1 AND length(body) > 0",
            (if title.state.kind == TitleKind::Show { "show" } else { "item" }, id),
            |r| r.get::<_, Vec<u8>>(0),
        )
        .optional()?;
    let has_credits = c.query_row(
        "SELECT EXISTS (SELECT 1 FROM credits WHERE item_id = ?1 AND source IN ('tmdb', 'tvdb', 'tvmaze'))",
        [id],
        |r| r.get(0),
    )?;
    Ok(Inputs { title, lib, at, file_name, file_year, episodes, named_id, rule_lookup, has_credits })
}

/// Fields a lookup may fill: empty ones, ones read from the file name, a picture the server made itself.
pub(crate) fn fillable(t: &TitleState, d: &Details) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for f in d.fields().keys() {
        if !t.has_field(f) || t.meta.locks.contains(f.as_str()) {
            continue;
        }
        let cur = t.field(f);
        let src = t.source_of(f);
        let ok = cur.is_empty()
            || matches!(src, Some(Source::File | Source::Frame | Source::Made))
            || (f == "sortTitle" && t.source_of("title") == Some(Source::File));
        if ok {
            out.insert(f.clone());
        }
    }
    out
}

/// Set in a title's `extra` by the artwork check when it took a picture away.
const ART_REFILL: &str = "artRefill";

/// The art fields among a set.
/// A poster that came from somewhere, not one this server made for want of any.
fn real_poster(t: &TitleState) -> bool {
    !t.field("poster").is_empty() && !matches!(t.source_of("poster"), Some(Source::Frame | Source::Made))
}

/// Wikidata has a poster only where a free one exists, which for most films is nowhere. With a key for The Movie
/// Database, a film that Wikidata matched gets its pictures there: pictures only, the match stays.
async fn tmdb_art(s: &Sources, inp: &Inputs, t: &TitleState, found: &Details, missed: &mut bool) -> Option<Details> {
    if inp.title.state.kind != TitleKind::Film || s.meta.config().tmdb().is_none() {
        return None;
    }
    let title = if found.title.is_empty() { t.field("title") } else { found.title.as_str() };
    let year = found.year.or(inp.file_year);
    let got = match Box::pin(s.meta.lookup_film(title, year)).await {
        Ok(got) => got,
        Err(e) => {
            *missed |= !matches!(e, wms_metadata::Error::NotFound);
            return None;
        }
    };
    if !same_film(title, year, &got) {
        return None;
    }
    let mut art = Details {
        source: got.source,
        id: got.id,
        poster: got.poster,
        backdrop: if t.field("backdrop").is_empty() { got.backdrop } else { String::new() },
        ..Details::default()
    };
    let wanted = ["poster", "backdrop"].map(str::to_owned).into();
    let had = art.poster.starts_with("http");
    art::localize(s, &mut art, t, &wanted).await;
    *missed |= had && art.poster == t.field("poster");
    Some(art)
}

/// Whether another source's answer is about the film asked for.
fn same_film(title: &str, year: Option<i32>, got: &Details) -> bool {
    match (year, got.year) {
        (Some(a), Some(b)) => a.abs_diff(b) <= 1,
        _ => got.title.eq_ignore_ascii_case(title),
    }
}

/// The next source for a film whose description from The Movie Database couldn't be used: Wikipedia's, found through
/// Wikidata. The description only, under its own source's name; the match stays.
async fn wikidata_plot(s: &Sources, inp: &Inputs, t: &TitleState, found: &Details) -> Option<Details> {
    let cfg = s.meta.config();
    if inp.title.state.kind != TitleKind::Film || found.source != Some(Source::Tmdb) || !cfg.wikidata_on {
        return None;
    }
    if !t.field("overview").is_empty() {
        return None;
    }
    let title = if found.title.is_empty() { t.field("title") } else { found.title.as_str() };
    let year = found.year.or(inp.file_year);
    let got = Box::pin(s.meta.lookup_film_wikidata(title, year)).await.ok()?;
    (same_film(title, year, &got) && !got.overview.is_empty()).then(|| Details {
        source: got.source,
        id: got.id,
        overview: got.overview,
        ..Details::default()
    })
}

pub(crate) fn art_in(set: &BTreeSet<String>) -> BTreeSet<String> {
    set.iter().filter(|f| ART_FIELDS.contains(&f.as_str())).cloned().collect()
}

/// The lookup of a title that has none: an id in its name, else the library's own automatic lookup.
async fn lookup(s: &Sources, inp: &Inputs) -> Result<Option<Details>, String> {
    let kind = inp.title.state.kind;
    let lib = inp.lib.lib;
    let only = inp.rule_lookup.as_str();
    if let Some(r) = &inp.named_id {
        let typed = format!("{}:{}", r.source, r.id);
        let res = Box::pin(s.meta.search(&SearchQuery::typed(kind, lib, &typed, None))).await;
        if let Some(c) = res.results.first() {
            return Box::pin(s.meta.details(&c.source, &c.id)).await.map(Some).map_err(|e| e.to_string());
        }
    }
    // A rule that names one source: a film has two automatic ones, TMDB with a key and Wikidata without (LIB-030).
    let keyed = s.meta.config().tmdb().is_some();
    let asks = matches!(only, "" | "auto") || (only == "tmdb" && keyed) || (only == "wikidata" && !keyed);
    if !asks {
        return Ok(None);
    }
    let year = inp.file_year;
    let r = if kind == TitleKind::Show {
        Box::pin(s.meta.lookup_series(lib, &inp.file_name, year)).await
    } else {
        Box::pin(s.meta.lookup_film(&inp.file_name, year)).await
    };
    match r {
        Ok(d) => Ok(Some(d)),
        Err(wms_metadata::Error::NotFound) => Ok(None),
        Err(wms_metadata::Error::NotAvailable(_)) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

/// Which items of this library kind are looked up online.
fn lookup_applies(inp: &Inputs) -> bool {
    match inp.title.state.kind {
        TitleKind::Show => inp.lib.lib.is_tv(),
        TitleKind::Film => inp.lib.lib.is_film() && matches!(inp.title.item_kind, ItemKind::Movie),
        TitleKind::Episode => false,
    }
}

/// What the lookups of one item found, ready to be written.
#[derive(Default)]
pub(crate) struct Found {
    /// What the owner's own agents answered, in their order. They go before the services.
    pub agents: Vec<Details>,
    pub details: Option<Details>,
    pub only: Option<BTreeSet<String>>,
    pub art_credits: BTreeMap<String, Value>,
    pub failure: Option<String>,
    pub asked: bool,
    /// A source or a picture couldn't be reached: worth asking again later.
    pub missed: bool,
    /// The title has no credits kept: take the service's even though nothing else is missing.
    pub backfill: bool,
}

/// Looks a title up when it needs one (LIB-033 to LIB-035, LIB-036). `full` refreshes a match from its source too.
pub(crate) async fn find_details(s: &Sources, inp: &Inputs, full: bool) -> Found {
    let mut out = Found::default();
    let t = &inp.title.state;
    // A picture was taken away from the title: the match it has is asked for another, a chosen match too.
    // One whose length was in doubt is asked again too.
    let refill = inp.title.extra.contains_key(ART_REFILL) || inp.title.extra.contains_key(store::ASK_LENGTH);
    if t.meta.match_state == MatchState::None || t.meta.match_state == MatchState::Manual && !full && !refill {
        return out;
    }
    // The services fill what the agents left.
    let asked = Box::pin(agents::ask(s, inp, full)).await;
    out.asked = asked.asked;
    out.failure = asked.failure;
    out.agents = asked.answers;
    let t = &asked.state;
    if !lookup_applies(inp) {
        return out;
    }
    let has = |f| !t.field(f).is_empty();
    if matches!(t.provider, Some((Source::Agent(_), _))) && has("overview") && has("poster") {
        return out;
    }
    let provider = t
        .provider
        .clone()
        .filter(|(src, id)| !id.is_empty() && s.meta.is_available(src) && !matches!(src, Source::Agent(_)));
    let backfill = !inp.has_credits
        && matches!(provider, Some((Source::Tmdb | Source::TmdbTv | Source::Tvdb | Source::Tvmaze, _)));
    out.backfill = backfill;
    let done = !t.field("overview").is_empty() && real_poster(t) && !backfill && !refill;
    let details = if let Some((src, id)) = provider {
        if done && !full {
            return out;
        }
        out.asked = true;
        match Box::pin(s.meta.details(&src, &id)).await {
            Ok(d) => Some(d),
            Err(e) => {
                out.failure = Some(e.to_string());
                None
            }
        }
    } else {
        // A rule that says `none` asks nobody, not even about an id in the name (LIB-030).
        if t.meta.match_state == MatchState::Manual || inp.rule_lookup == "none" {
            return out;
        }
        out.asked = true;
        match Box::pin(lookup(s, inp)).await {
            Ok(d) => d,
            Err(e) => {
                out.failure = Some(e);
                None
            }
        }
    };
    let Some(mut d) = details else { return out };
    let matched_before = inp.title.state.provider.is_some();
    // A refresh of a match from its source takes what the source says now; a first lookup fills gaps.
    let mut only =
        if full && matched_before && t.meta.match_state == MatchState::Auto { None } else { Some(fillable(t, &d)) };
    // A chosen match asked only for its picture changes nothing else.
    if t.meta.match_state == MatchState::Manual && !full {
        only = only.map(|o| art_in(&o));
    }
    let wanted: BTreeSet<String> = match &only {
        Some(o) => art_in(o),
        None => ART_FIELDS.iter().map(|f| (*f).to_string()).filter(|f| t.has_field(f)).collect(),
    };
    let had = d.poster.starts_with("http");
    out.art_credits = Box::pin(art::localize(s, &mut d, t, &wanted)).await;
    // A picture that couldn't be fetched leaves the title with the one it had.
    out.missed = had && d.poster == t.field("poster");
    if d.source == Some(Source::Wikidata)
        && d.poster.is_empty()
        && !real_poster(t)
        && let Some(art) = tmdb_art(s, inp, t, &d, &mut out.missed).await
    {
        out.agents.push(art);
    }
    if d.refused_overview
        && let Some(plot) = wikidata_plot(s, inp, t, &d).await
    {
        out.agents.push(plot);
    }
    out.only = only;
    out.details = Some(d);
    out
}

/// Writes what was found onto a title: local readers first, then the lookup. Returns the credits to keep.
pub(crate) struct Applied {
    pub changed: bool,
    pub credits: Option<(Option<&'static str>, Vec<credits::StoredCredit>)>,
    pub air: Option<(Vec<String>, String)>,
}

pub(crate) fn apply_found(t: &mut Title, found: &Found, loc: &local::Local) -> Applied {
    let before = t.state.clone();
    let before_rt = t.runtime_ms;
    let mut told = None;
    for layer in &loc.layers {
        local::apply_layer(&mut t.state, layer, &mut told);
    }
    let mut lengths = Vec::from_iter(told);
    crate::other_titles::note_file(&mut t.extra, &loc.titles);
    // Pictures beside the media: they beat a service's and a made one, never a person's.
    for (f, p) in &loc.art {
        local::put(&mut t.state, f, &p.to_string_lossy(), &Source::Local);
    }
    for d in &found.agents {
        if let Some(m) = agents::apply(&mut t.state, d) {
            lengths.push(i64::from(m) * 60_000);
        }
    }
    let mut out = Applied { changed: false, credits: None, air: None };
    if let Some(d) = &found.details {
        let prev = t.state.clone();
        let rep = match &found.only {
            Some(o) => merge::apply_details(&mut t.state, d, Some(o)),
            None => merge::apply_refresh(&mut t.state, d, None),
        };
        agents::keep(&mut t.state, &prev);
        // A lookup must never move what a person owns.
        t.state.keep_locked(&prev);
        crate::other_titles::note(&mut t.extra, t.state.provider.as_ref(), d);
        art::set_art_credits(&mut t.extra, &rep.applied, &found.art_credits);
        lengths.extend(rep.runtime_min.map(|m| i64::from(m) * 60_000));
        if let Some(c) = rep.credits {
            let list = c.iter().filter_map(|c| credits::stored_of(rep.credits_source.unwrap_or("tmdb"), c)).collect();
            out.credits = Some((rep.credits_source, list));
        }
        if out.credits.is_none()
            && found.backfill
            && !d.credits.is_empty()
            && let Some(src) = d.source.as_ref().and_then(merge::credit_source_of)
        {
            let list = d.credits.iter().filter_map(|c| credits::stored_of(src, c)).collect();
            out.credits = Some((Some(src), list));
        }
        out.air = rep.air;
        if let Some(air) = &out.air {
            let (days, time) = air;
            if days.is_empty() && time.is_empty() {
                t.extra.remove("airDays");
                t.extra.remove("airTime");
            } else {
                t.extra.insert("airDays".into(), Value::from(days.clone()));
                t.extra.insert("airTime".into(), Value::from(time.clone()));
            }
        }
    }
    t.take_length(&lengths);
    out.changed = t.state != before || t.runtime_ms != before_rt;
    out
}

/// Fills an episode from its show's list (LIB-051). Returns whether it changed.
pub(crate) fn fill_episode(t: &mut Title, provider: &Source, eps: &Episodes) -> Option<merge::ApplyReport> {
    let prev = t.state.clone();
    let title_src = t.state.source_of("title");
    let keep_text = matches!(title_src, Some(Source::You | Source::Nfo | Source::WittyInfo | Source::Local));
    let rep = merge::apply_episode_meta(&mut t.state, provider, eps, keep_text)?;
    if !keep_text {
        t.state.meta.sources.insert("title".into(), provider.clone());
        t.state.meta.sources.insert("sortTitle".into(), provider.clone());
    }
    if !t.state.field("overview").is_empty()
        && t.state.source_of("overview").is_none_or(|s| !matches!(s, Source::You | Source::Nfo | Source::WittyInfo))
    {
        t.state.meta.sources.insert("overview".into(), provider.clone());
    }
    t.state.keep_locked(&prev);
    if let Some(m) = rep.runtime_min {
        t.take_length(&[i64::from(m) * 60_000]);
    }
    Some(rep)
}

/// Writes what was found for one title, and fills its episodes from the show's list: all in one transaction.
#[inline(never)]
fn apply_described(
    tx: &wms_db::rusqlite::Transaction<'_>,
    id: i64,
    found: &Found,
    loc2: &local::Local,
    eps: Option<&(Source, Episodes)>,
    ep_ids: &[i64],
    country: &str,
) -> Result<(bool, bool, usize), Error> {
    let mut t = store::load(tx, id)?;
    t.set_module_rating_aside();
    let before_provider = t.state.provider.clone();
    let applied = apply_found(&mut t, found, loc2);
    let had_match = t.state.provider.is_some();
    let mut changed = applied.changed || t.dropped_text;
    if let Some((src, list)) = &applied.credits {
        if let Some(src) = src {
            credits::set_source(tx, id, src, list)?;
            credits::drop_other_services(tx, id, src)?;
        }
        changed = true;
    }
    if !loc2.credits.is_empty() {
        credits::set_source(tx, id, "nfo", &loc2.credits)?;
    }
    t.state.meta.suggestions.clear();
    t.extra.remove(ART_REFILL);
    if found.failure.is_none() {
        t.extra.remove(store::ASK_LENGTH);
    }
    if found.asked {
        let again = (found.missed || found.failure.is_some()) && !real_poster(&t.state);
        super::recheck::note_try(&mut t.extra, again, crate::now());
    }
    store::save(tx, &mut t, country)?;
    tx.execute("UPDATE items SET describe = 0 WHERE id = ?1", [id])?;
    let mut filled = 0;
    if let Some((src, list)) = eps {
        for eid in ep_ids {
            let mut e = store::load(tx, *eid)?;
            e.set_module_rating_aside();
            let before = e.state.clone();
            if let Some(rep) = fill_episode(&mut e, src, list) {
                if let Some(c) = rep.credits {
                    let src = rep.credits_source.unwrap_or("tmdb");
                    let l: Vec<_> = c.iter().filter_map(|c| credits::stored_of(src, c)).collect();
                    credits::set_source(tx, *eid, src, &l)?;
                }
                if e.state != before || e.dropped_text {
                    store::save(tx, &mut e, country)?;
                    filled += 1;
                }
            }
        }
    }
    Ok::<_, Error>((had_match && before_provider.is_none(), changed, filled))
}

impl Library {
    /// Identifies and describes these items (LIB-032 to LIB-060): what sits beside the media is read, what a service
    /// knows fills what is missing, and what a person owns stays as it is. `full` is a full rescan: matches are
    /// refreshed from their service too. A failed lookup is noted in the report and the rest goes on.
    pub async fn describe_items(
        &self,
        library: i64,
        items: &[i64],
        full: bool,
        sources: &Sources,
    ) -> Result<DescribeReport, Error> {
        let mut report = DescribeReport::default();
        let country = sources.meta.config().rating_country.clone();
        {
            let country = country.clone();
            self.db
                .write(move |c| {
                    c.execute(
                        "INSERT INTO describe_kv (key, value) VALUES ('ratingCountry', ?1)
                         ON CONFLICT (key) DO UPDATE SET value = ?1",
                        [country],
                    )?;
                    Ok::<_, Error>(())
                })
                .await?;
        }
        let mut changed_any = false;
        // Shows first, so their episodes are filled with the show.
        let mut order: Vec<i64> = items.to_vec();
        order.sort_unstable();
        order.dedup();
        for id in order {
            let inp = match Box::pin(self.db.read(move |c0| read_inputs(c0, id))).await {
                Ok(i) => i,
                Err(Error::NotFound) | Err(Error::Invalid { .. }) => {
                    report.skipped += 1;
                    continue;
                }
                Err(e) => return Err(e),
            };
            if inp.lib.id != library {
                report.skipped += 1;
                continue;
            }
            report.described += 1;
            let loc = {
                let (kind, lib, at) = (inp.title.state.kind, inp.lib.clone(), inp.at.clone());
                tokio::task::spawn_blocking(move || local::read(kind, &lib, &at)).await.unwrap_or_default()
            };
            for p in loc.problems.iter().filter(|p| local::is_error(p)) {
                report.problems.push((id, p.to_string()));
            }
            let found = Box::pin(find_details(sources, &inp, full)).await;
            if found.asked {
                report.looked_up += 1;
            }
            if let Some(f) = &found.failure {
                tracing::warn!(item = id, error = %f, "a metadata lookup failed");
                report.problems.push((id, f.clone()));
            }
            // A show's episodes, from the source it is now matched with.
            let mut eps: Option<(Source, Episodes)> = None;
            if inp.title.state.kind == TitleKind::Show {
                let provider = found
                    .details
                    .as_ref()
                    .and_then(|d| d.source.clone().map(|s| (s, d.id.clone())))
                    .or_else(|| inp.title.state.provider.clone());
                if let Some((src, pid)) = provider
                    && !inp.episodes.is_empty()
                    && (found.details.is_some() || full)
                    && let Ok(list) = Box::pin(sources.meta.series_episodes(inp.lib.lib, Some(&src), &pid)).await
                {
                    eps = Some((src, list));
                }
            }
            let (asked, no_details) = (found.asked, found.details.is_none());
            let ep_ids: Vec<i64> = inp.episodes.iter().map(|e| e.0).collect();
            let ep_ids_to_save = ep_ids.clone();
            let country = inp.lib.country.clone();
            let loc2 = loc;
            let (matched, changed, filled) = self
                .db
                .write(move |tx| apply_described(tx, id, &found, &loc2, eps.as_ref(), &ep_ids, &country))
                .await?;
            if matched {
                report.matched += 1;
            } else if asked && no_details {
                report.unmatched += 1;
            }
            if changed {
                report.changed += 1;
                changed_any = true;
            }
            report.episodes += filled;
            if filled > 0 {
                changed_any = true;
            }
            // What was just learned is written beside the media when the owner wants that, the show before its episodes.
            if sources.settings.save_metadata && (matched || filled > 0) {
                let episodes = if filled > 0 { ep_ids_to_save.as_slice() } else { &[] };
                for &title in std::iter::once(&id).chain(episodes) {
                    if let Err(error) = self.save_new_item_metadata(title, sources).await {
                        report.problems.push((title, error.to_string()));
                    }
                }
            }
        }
        if changed_any {
            self.core.tell(Change::Items { library });
        }
        Ok(report)
    }
}

/// A title as a search wants it: used by the match tools and the queue.
pub(crate) fn query_for(inp: &Inputs) -> SearchQuery {
    SearchQuery::for_title(&inp.title.state, inp.lib.lib, &inp.file_name, inp.file_year)
}
