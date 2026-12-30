// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What sits beside the media (LIB-054, LIB-057 to LIB-060): NFO files, a title's own JSON, its `.wittyinfo`, and
//! pictures named the usual way. Everything is size-limited and read without trust (the readers are in `wms-scan`);
//! this puts what they found onto a title, never over what a person owns.

use std::path::{Path, PathBuf};

use wms_metadata::Source;
use wms_metadata::merge::{TitleKind, TitleState};
use wms_metadata::text::is_wiki_code;
use wms_scan::names::LibraryKind;
use wms_scan::sidecars::json::{json_sidecars_read, metadata_json_paths, video_sidecar_for};
use wms_scan::sidecars::nfo::{self, Facts, NfoKind};
use wms_scan::sidecars::pictures::{self, FolderPictures};
use wms_scan::sidecars::wittyinfo;
use wms_scan::sidecars::{Problem, Severity};

use super::LibCtx;
use super::credits::{StoredCredit, stored_of_file};

/// One reader's findings, in the order they are applied (later wins).
#[derive(Debug, Clone)]
pub(crate) struct Layer {
    pub source: Source,
    pub facts: Facts,
}

/// Everything read beside one title.
#[derive(Debug, Default)]
pub(crate) struct Local {
    pub layers: Vec<Layer>,
    pub credits: Vec<StoredCredit>,
    /// Pictures beside the media: field and file.
    pub art: Vec<(&'static str, PathBuf)>,
    pub problems: Vec<Problem>,
    /// The title's names in other languages, from its `.wittyinfo`.
    pub titles: Vec<(String, String)>,
}

/// Where a title is on disk, as far as describing needs.
#[derive(Debug, Clone, Default)]
pub(crate) struct Where {
    /// The media file of a film or an episode.
    pub media: Option<PathBuf>,
    /// A show's folder.
    pub show_dir: Option<PathBuf>,
    /// The year the file name gave (a downloader's NFO doesn't move it).
    pub name_year: Option<i32>,
    /// The media is a disc folder.
    pub disc: bool,
    /// The `.wittyinfo` the server keeps for the title, when it does.
    pub stored_info: Option<Vec<u8>>,
}

/// Reads what is beside a title. `read_nfo` is false for a title whose NFO the library doesn't read.
pub(crate) fn read(kind: TitleKind, lib: &LibCtx, at: &Where) -> Local {
    let mut out = Local::default();
    let settings = lib.nfo_settings();
    let (dir, base): (Option<PathBuf>, String) = match (kind, &at.media, &at.show_dir) {
        (TitleKind::Show, _, Some(d)) => (Some(d.clone()), String::new()),
        (_, Some(m), _) => (
            m.parent().map(Path::to_path_buf),
            m.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
        ),
        _ => (None, String::new()),
    };
    let Some(dir) = dir else { return out };
    // What the archiver of a creator's video wrote beside it, under everything a person wrote.
    if lib.kind.is_creator()
        && let Some(media) = &at.media
    {
        let (side, problems) = video_sidecar_for(media);
        out.problems.extend(problems);
        if let Some(side) = side {
            let some = |s: &str| (!s.is_empty()).then(|| s.to_owned());
            let age = side.age_limit.filter(|a| *a > 0).map(|a| format!("{a}+"));
            let facts = Facts {
                title: some(&side.title),
                overview: some(&side.description),
                genres: if side.genres.is_empty() { side.categories.clone() } else { side.genres.clone() },
                content_rating: some(&side.content_rating).or(age),
                ..Facts::default()
            };
            out.layers.push(Layer { source: Source::Local, facts });
        }
    }
    // A title's own JSON.
    if kind != TitleKind::Show
        && json_sidecars_read(lib.kind)
        && let Some(media) = &at.media
    {
        for p in metadata_json_paths(media, kind == TitleKind::Film) {
            match wms_scan::sidecars::json::read_file(&p) {
                Ok(Some(j)) => {
                    out.layers.push(Layer { source: Source::Local, facts: j.facts(&dir) });
                    break;
                }
                Ok(None) => {}
                Err(p) => out.problems.push(p),
            }
        }
    }
    // The NFO.
    let nfo_paths: Vec<PathBuf> = match kind {
        TitleKind::Show => vec![dir.join("tvshow.nfo")],
        TitleKind::Episode => vec![dir.join(format!("{base}.nfo"))],
        TitleKind::Film => vec![dir.join(format!("{base}.nfo")), dir.join("movie.nfo")],
    };
    let want = match kind {
        TitleKind::Show => Some(NfoKind::Show),
        TitleKind::Episode => Some(NfoKind::Episode),
        TitleKind::Film if lib.kind == LibraryKind::Musicvideos => Some(NfoKind::MusicVideo),
        TitleKind::Film => Some(NfoKind::Movie),
    };
    for p in &nfo_paths {
        match nfo::read_file(p, want, settings) {
            Ok(Some(n)) => {
                let facts = match kind {
                    TitleKind::Show => n.show_facts(),
                    TitleKind::Episode => n.episode_facts(),
                    TitleKind::Film if want == Some(NfoKind::MusicVideo) => n.music_video_facts(),
                    TitleKind::Film => n.movie_facts(at.name_year),
                };
                if kind != TitleKind::Film || n.says_something() {
                    let ours = nfo::file_is_ours(p);
                    let actors_dir = dir.clone();
                    let credits = n.credits(&[actors_dir.as_path()]);
                    out.credits.extend(credits.iter().map(|c| stored_of_file("nfo", c)));
                    // What this server wrote earlier holds what a match said: it isn't a person's file.
                    out.layers.push(Layer { source: if ours { Source::Saved } else { Source::Nfo }, facts });
                    break;
                }
            }
            Ok(None) => {}
            Err(p) => out.problems.push(p),
        }
    }
    // A `.wittyinfo`: what a person added by hand.
    let paths: Vec<PathBuf> = match (kind, &at.media) {
        (TitleKind::Show, _) => wittyinfo::show_paths(&dir, None, None),
        (_, Some(m)) => wittyinfo::item_paths(&m.to_string_lossy(), false, at.disc),
        _ => vec![],
    };
    let loaded = wittyinfo::load(
        &paths,
        |p| match std::fs::File::open(p) {
            Ok(f) => {
                let size = f.metadata().map(|m| m.len()).unwrap_or(0);
                if !f.metadata().is_ok_and(|m| m.is_file()) {
                    return wittyinfo::Found::Nothing;
                }
                match wittyinfo::read_limited(f, size, wittyinfo::MAX_FILE) {
                    Ok(b) => wittyinfo::Found::File(wittyinfo::parse(&b)),
                    Err(e) => wittyinfo::Found::File(Err(wittyinfo::InfoError(e.to_string()))),
                }
            }
            Err(_) => wittyinfo::Found::Nothing,
        },
        at.stored_info.as_deref(),
    );
    if let Some(e) = &loaded.file_error {
        let name = loaded.path.as_ref().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        out.problems.push(Problem::warning(&name, 0, "", format!("This file can't be read: {}", e.0)));
    }
    out.titles = loaded.info.as_ref().map(witty_format::info::translated_titles).unwrap_or_default();
    if let Some(m) = loaded.info.map(|doc| witty_format::info::details(&doc))
        && m != witty_format::info::Details::default()
    {
        let facts = Facts {
            title: m.title,
            sort_title: m.sort_title,
            year: m.year.and_then(|y| i32::try_from(y).ok()),
            overview: m.overview,
            tagline: m.tagline,
            genres: m.genres,
            content_rating: m.content_rating,
            studio: m.studios.into_iter().next(),
            ..Facts::default()
        };
        out.layers.push(Layer { source: Source::WittyInfo, facts });
    }
    // Pictures by their usual names.
    let folder = FolderPictures::read(&dir);
    let show_names = kind == TitleKind::Show;
    let base_for = if show_names { "" } else { base.as_str() };
    // An episode's own picture is often a frame of it, which is wide.
    let shaped = kind != TitleKind::Episode;
    let poster = if shaped { folder.poster(base_for) } else { folder.find(pictures::Role::Poster, base_for) };
    if let Some(p) = poster {
        out.art.push(("poster", p.to_path_buf()));
    }
    if kind != TitleKind::Episode
        && let Some(p) = folder.backdrop(base_for)
    {
        out.art.push(("backdrop", p.to_path_buf()));
    }
    out
}

/// How much a source's word counts against another's when both have a value.
fn rank(s: Option<&Source>) -> u8 {
    match s {
        Some(Source::You) => 6,
        Some(Source::WittyInfo) => 5,
        Some(Source::Nfo | Source::Local) => 4,
        Some(Source::Probe | Source::Frame | Source::Made) => 1,
        Some(Source::Saved) => 2,
        Some(Source::File) => 1,
        Some(_) => 3, // a service
        None => 0,
    }
}

/// Puts one value on a title, unless a person owns the field or something that counts for more already says it.
/// Returns whether it changed.
pub(crate) fn put(t: &mut TitleState, field: &str, value: &str, src: &Source) -> bool {
    if !t.has_field(field) || t.meta.locks.contains(field) || value.is_empty() {
        return false;
    }
    let cur = t.source_of(field);
    let have = !t.field(field).is_empty();
    // Beside-the-media sources replace a service's words; a service's never replace a file's.
    let replaces = rank(Some(src)) > rank(cur.as_ref()) || cur.as_ref() == Some(src);
    if have && !replaces {
        return false;
    }
    let old = t.field(field).to_string();
    if t.set_field(field, value).is_err() {
        return false;
    }
    t.meta.sources.insert(field.to_string(), src.clone());
    t.field(field) != old
}

/// Applies a reader's findings. A web address for a picture only fills a gap, and the file name's own numbers stay.
pub(crate) fn apply_layer(t: &mut TitleState, layer: &Layer, runtime_ms: &mut Option<i64>) -> bool {
    let f = &layer.facts;
    let s = &layer.source;
    let mut changed = false;
    let mut set = |t: &mut TitleState, name: &str, v: &str| {
        changed |= put(t, name, v, s);
    };
    if let Some(v) = &f.title {
        set(t, "title", v);
        if f.sort_title.is_none() && t.meta.sources.get("title") == Some(s) && !t.meta.locks.contains("sortTitle") {
            let st = wms_metadata::text::sort_title(t.field("title"));
            set(t, "sortTitle", &st);
        }
    }
    if let Some(v) = &f.sort_title {
        set(t, "sortTitle", v);
    }
    if let Some(y) = f.year {
        set(t, "year", &y.to_string());
    }
    // What a person added by hand is taken as it is; other files' wiki code is not.
    let usable = |v: &&String| *s == Source::WittyInfo || !is_wiki_code(v);
    if let Some(v) = f.overview.as_ref().filter(usable) {
        set(t, "overview", v);
    }
    if let Some(v) = f.tagline.as_ref().filter(usable) {
        set(t, "tagline", v);
    }
    if !f.genres.is_empty() {
        set(t, "genres", &f.genres.join("|"));
    }
    if let Some(r) = f.rating {
        set(t, "rating", &wms_metadata::model::float_str(r));
    }
    if let Some(v) = &f.content_rating {
        set(t, "contentRating", v);
    }
    if let Some(v) = &f.studio {
        if t.kind == TitleKind::Show {
            set(t, "network", v);
        } else {
            set(t, "studios", v);
        }
    }
    if let Some(v) = &f.series {
        set(t, "series", v);
    }
    if let Some(v) = &f.status {
        set(t, "status", v);
    }
    if let Some(v) = &f.aired {
        set(t, "aired", v);
    }
    if let Some(sec) = f.runtime_sec
        && runtime_ms.is_none()
        && sec > 0.0
    {
        *runtime_ms = Some((sec * 1000.0) as i64);
    }
    // A match named by a file: it is the title's match when it has none, and a person's choice stands.
    if let Some((svc, id)) = &f.provider
        && t.provider.is_none()
        && t.meta.match_state == wms_metadata::merge::MatchState::Auto
        && !id.is_empty()
    {
        let mut src = Source::parse(svc);
        if src == Source::Tmdb && t.kind == TitleKind::Show {
            src = Source::TmdbTv;
        }
        t.provider = Some((src, id.clone()));
        changed = true;
    }
    for (name, v) in [("poster", &f.poster), ("backdrop", &f.backdrop)] {
        if let Some(v) = v
            && t.has_field(name)
            && t.field(name).is_empty()
            && !t.meta.locks.contains(name)
            && t.set_field(name, v).is_ok()
        {
            t.meta.sources.insert(name.to_string(), Source::Local);
            changed = true;
        }
    }
    changed
}

/// Whether a problem is one worth telling the owner about.
pub(crate) fn is_error(p: &Problem) -> bool {
    p.severity == Severity::Error
}
