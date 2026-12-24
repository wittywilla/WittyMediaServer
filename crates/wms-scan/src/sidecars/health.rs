// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Library health (LIB-125): what in the libraries needs a look, in one place, each with the fix that exists for it. It
//! is a pure function of what the library stores, handed in as plain rows ([`HealthInput`]); reading the sidecar files is
//! the one check that touches the disk ([`check_sidecars`]). Nothing here renames, moves or deletes a media file.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;

use super::MAX_NFO;
use crate::names::kinds::LibraryKind;
use crate::names::title::release_name;

/// The sections, in the order they're shown.
pub const SECTIONS: [&str; 10] =
    ["missing", "unmatched", "ratings", "duplicates", "names", "nfo", "artwork", "unreadable", "endsearly", "modules"];

/// The file has gone, and scans keep what is known in case it comes back.
pub const MISSING: &str = "missing";
/// Titles with no match.
pub const UNMATCHED: &str = "unmatched";
/// Titles with an age rating nobody here knows.
pub const RATINGS: &str = "ratings";
/// The same thing twice.
pub const DUPLICATES: &str = "duplicates";
/// Names the scan could not read well.
pub const NAMES: &str = "names";
/// Sidecar files that can't be used.
pub const NFO: &str = "nfo";
/// No poster.
pub const ARTWORK: &str = "artwork";
/// Files whose details couldn't be read.
pub const UNREADABLE: &str = "unreadable";
/// Files that end before their container says.
pub const ENDS_EARLY: &str = "endsearly";
/// Libraries whose module isn't installed or is off.
pub const MODULES: &str = "modules";

/// The fixes a row can offer. The page draws a button for each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Fix {
    /// The file is gone for good: forget the title and its history.
    Forget,
    /// Scan the library again.
    Scan,
    /// Choose the match.
    Match,
    /// Leave it with no match.
    Leave,
    /// Keep them as versions of one film.
    Versions,
    /// Open the title, to edit it.
    Open,
    /// Naming rules.
    Rules,
    /// Fetch its details and artwork again.
    Refresh,
    /// Read the file's details again.
    Probe,
    /// It's fine as it is: stop showing it.
    SetAside,
    /// Rate it as one for all ages.
    Allow,
}

/// One of the titles in a group of duplicates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Member {
    /// Its number.
    pub id: i64,
    /// Its title.
    pub title: String,
    /// Its file.
    pub path: String,
    /// The picture's height.
    #[serde(skip_serializing_if = "is_zero_i")]
    pub height: i64,
    /// The file's size.
    #[serde(skip_serializing_if = "is_zero_i")]
    pub size: i64,
}

fn is_zero_i(n: &i64) -> bool {
    *n == 0
}

/// One thing to look at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    /// Stable, to set it aside.
    pub key: String,
    /// "item" or "show".
    pub target: String,
    /// Which one.
    pub id: i64,
    /// Which library.
    pub library_id: i64,
    /// Its title.
    pub title: String,
    /// Its year.
    pub year: Option<i32>,
    /// Its file or folder.
    pub path: String,
    /// What's wrong, in words.
    pub detail: String,
    /// The titles of a group.
    pub members: Vec<Member>,
    /// The fixes it offers.
    pub fixes: Vec<Fix>,
}

impl Row {
    fn new(key: String, target: &str, id: i64, library_id: i64, title: &str, year: Option<i32>, path: &str) -> Row {
        Row {
            key,
            target: target.into(),
            id,
            library_id,
            title: title.into(),
            year,
            path: path.into(),
            detail: String::new(),
            members: Vec::new(),
            fixes: Vec::new(),
        }
    }
}

/// One kind of problem: how many, and the first few.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Section {
    /// Which section.
    pub id: String,
    /// How many.
    pub count: usize,
    /// The first few.
    pub rows: Vec<Row>,
    /// When the files were last read, for a section that reads them (seconds).
    pub checked: Option<i64>,
}

/// The page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Each section looked at.
    pub sections: Vec<Section>,
    /// Rows hidden because someone said they're fine.
    pub set_aside: usize,
    /// Libraries being scanned, whose numbers are moving.
    pub scanning: Vec<i64>,
}

/// What the last sidecar check found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SidecarCheck {
    /// When it ran (seconds).
    pub at: i64,
    /// A row for each file it couldn't use.
    pub rows: Vec<Row>,
    /// It ran out of time or files before the end.
    pub stopped: bool,
}

/// What to look at.
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// One library, or every one.
    pub library: Option<i64>,
    /// Rows a section, at most (default 25, up to 500).
    pub limit: usize,
    /// One section, or every one.
    pub only: Option<String>,
    /// Keys someone said are fine.
    pub set_aside: BTreeSet<String>,
    /// The last NFO check's rows.
    pub sidecars: Option<SidecarCheck>,
    /// A row for each library whose module isn't there.
    pub modules: Vec<Row>,
    /// A row for each title whose age rating isn't known.
    pub ratings: Vec<Row>,
    /// What keeps libraries from getting artwork, listed first in [`ARTWORK`].
    pub artwork_notes: Vec<Row>,
}

const MAX_ROWS: usize = 500;

impl Options {
    fn limit(&self) -> usize {
        match self.limit {
            0 => 25,
            n => n.min(MAX_ROWS),
        }
    }
}

/// The row of a library whose module isn't there. `module` names it, when that is known.
pub fn module_row(library: i64, name: &str, module: Option<&str>) -> Row {
    let mut row = Row::new(format!("modules:{library}"), "library", library, library, name, None, "");
    let who = module.map_or_else(|| "The module for this library".to_owned(), |m| format!("The module {m}"));
    row.detail = format!("{who} isn't installed or is turned off. The library's titles are kept as they are.");
    row
}

/// The row of a title, or a whole show, with an age rating nobody here knows.
pub fn rating_row(id: i64, kind: &str, library: i64, title: &str, year: Option<i32>, rating: &str) -> Row {
    let target = if kind == "show" { "show" } else { "item" };
    let mut row = Row::new(format!("ratings:{id}:{rating}"), target, id, library, title, year, "");
    row.detail = format!(
        "The age rating {rating} isn't one the server knows, so people with an age limit don't see this. Open it and \
         choose a rating to change that."
    );
    // Only what has a rating field of its own can be given one here.
    let allow = matches!(kind, "movie" | "show" | "episode").then_some(Fix::Allow);
    row.fixes = [Some(Fix::Open), allow, Some(Fix::SetAside)].into_iter().flatten().collect();
    row
}

/// What an administrator is told while films can't get posters for want of a key, and what to do about it.
pub const FILM_KEY_WAY: &str = "Most films only get their poster with your own free key for The Movie Database. \
Add it in Settings under Titles and artwork.";

/// The row of a film library that goes without posters for want of a key: `films` of them have none but what the
/// server made.
pub fn key_row(library: i64, name: &str, films: i64) -> Row {
    let mut row = Row::new(format!("artwork:library:{library}"), "library", library, library, name, None, "");
    let who = if films == 1 { "1 film here has".to_owned() } else { format!("{films} films here have") };
    row.detail = format!("{who} no real poster. {way}", way = FILM_KEY_WAY);
    row.fixes = vec![Fix::SetAside];
    row
}

/// A library.
#[derive(Debug, Clone)]
pub struct LibraryIn {
    /// Its number.
    pub id: i64,
    /// What it holds.
    pub kind: LibraryKind,
    /// A scan is running, so its numbers are moving.
    pub scanning: bool,
}

/// A film, an episode or a loose file, as stored.
#[derive(Debug, Clone, Default)]
pub struct ItemIn {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// "video", "radio", ...
    pub kind: String,
    /// Its file.
    pub path: String,
    /// Its title.
    pub title: String,
    /// Its year.
    pub year: Option<i32>,
    /// Its show, if an episode.
    pub show_id: Option<i64>,
    /// Season.
    pub season: Option<i32>,
    /// Episode.
    pub episode: Option<i32>,
    /// It has an air date.
    pub has_aired: bool,
    /// The file has gone.
    pub missing: bool,
    /// The service it matched.
    pub provider: String,
    /// Its id there.
    pub provider_id: String,
    /// Picture height.
    pub height: i64,
    /// File size.
    pub size: i64,
    /// Its poster.
    pub poster: String,
    /// The container, empty when the probe failed.
    pub container: String,
    /// Attached to another title as a version.
    pub linked: bool,
    /// Someone removed it on purpose.
    pub removed: bool,
    /// The file ends early: where it ends and where the container says it ends (ms).
    pub ends_early: Option<(i64, i64)>,
}

/// A show, as stored.
#[derive(Debug, Clone, Default)]
pub struct ShowIn {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// Its title.
    pub title: String,
    /// Its folder.
    pub path: String,
    /// Its year.
    pub year: Option<i32>,
    /// The folder has gone.
    pub missing: bool,
    /// Its poster.
    pub poster: String,
    /// The service it matched.
    pub provider: String,
    /// Someone removed it on purpose.
    pub removed: bool,
}

/// A title waiting for a match, from the match queue.
#[derive(Debug, Clone, Default)]
pub struct UnmatchedIn {
    /// "item" or "show".
    pub target: String,
    /// Which one.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// Its title.
    pub title: String,
    /// Its year.
    pub year: Option<i32>,
    /// Its file.
    pub file: String,
    /// How many suggestions there are.
    pub suggestions: usize,
}

/// Everything the checks read.
#[derive(Debug, Clone, Default)]
pub struct HealthInput {
    /// The libraries.
    pub libraries: Vec<LibraryIn>,
    /// Every title with a file.
    pub items: Vec<ItemIn>,
    /// Every show.
    pub shows: Vec<ShowIn>,
    /// The match queue's rows, at most 500.
    pub unmatched: Vec<UnmatchedIn>,
    /// How many more there are than were handed in.
    pub unmatched_more: usize,
}

fn row_key(section: &str, target: &str, id: i64) -> String {
    format!("{section}:{target}:{id}")
}

fn episode_words(season: Option<i32>, episode: Option<i32>) -> String {
    match (season, episode) {
        (Some(s), Some(e)) => format!(", season {s} episode {e}"),
        (Some(s), None) => format!(", season {s}"),
        _ => String::new(),
    }
}

/// A time as a person reads it: 1:02:03 or 4:05.
pub fn clock(ms: i64) -> String {
    let s = (ms.max(0)) / 1000;
    let (h, m, sec) = (s / 3600, s % 3600 / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m}:{sec:02}") }
}

struct Run<'a> {
    input: &'a HealthInput,
    kinds: HashMap<i64, LibraryKind>,
    scanning: BTreeSet<i64>,
    uncounted: usize,
}

impl Run<'_> {
    fn looked_at(&self, library: i64) -> bool {
        self.kinds.contains_key(&library)
    }
    fn settled(&self, library: i64) -> bool {
        self.looked_at(library) && !self.scanning.contains(&library)
    }

    fn show_title(&self, id: Option<i64>) -> Option<&ShowIn> {
        id.and_then(|i| self.input.shows.iter().find(|s| s.id == i))
    }

    fn missing(&self) -> Vec<Row> {
        let mut items: Vec<&ItemIn> =
            self.input.items.iter().filter(|i| i.missing && !i.removed && self.looked_at(i.library_id)).collect();
        items.sort_by_key(|a| (a.library_id, a.title.to_lowercase()));
        let mut out = Vec::new();
        for i in items {
            let show = self.show_title(i.show_id);
            if show.is_some_and(|s| s.missing) {
                continue; // the show's own row says it
            }
            let mut r = Row::new(row_key(MISSING, "item", i.id), "item", i.id, i.library_id, &i.title, i.year, &i.path);
            if let Some(s) = show {
                r.detail = format!("{}{}", s.title, episode_words(i.season, i.episode));
            }
            r.fixes = vec![Fix::Scan, Fix::Forget, Fix::SetAside];
            out.push(r);
        }
        for s in self.input.shows.iter().filter(|s| s.missing && !s.removed && self.looked_at(s.library_id)) {
            let mut r = Row::new(row_key(MISSING, "show", s.id), "show", s.id, s.library_id, &s.title, s.year, &s.path);
            r.detail = "A whole show's folder".into();
            r.fixes = vec![Fix::Scan, Fix::Forget, Fix::SetAside];
            out.push(r);
        }
        out
    }

    fn unmatched(&mut self) -> Vec<Row> {
        let mut out = Vec::new();
        for u in &self.input.unmatched {
            if !self.looked_at(u.library_id) || self.scanning.contains(&u.library_id) {
                continue; // the scan is still matching them
            }
            let mut r =
                Row::new(row_key(UNMATCHED, &u.target, u.id), &u.target, u.id, u.library_id, &u.title, u.year, &u.file);
            if u.suggestions > 0 {
                r.detail = if u.suggestions == 1 {
                    "1 suggestion to choose from".into()
                } else {
                    format!("{} suggestions to choose from", u.suggestions)
                };
            }
            r.fixes = vec![Fix::Match, Fix::Leave];
            out.push(r);
        }
        // The queue pages: the ones past the page are counted, not listed.
        self.uncounted += self.input.unmatched_more;
        out
    }

    /// Films: titles not in a show and not attached to another, in settled libraries of these kinds.
    fn films(&self, kinds: &[LibraryKind]) -> Vec<&ItemIn> {
        let mut v: Vec<&ItemIn> = self
            .input
            .items
            .iter()
            .filter(|i| {
                !i.missing
                    && i.show_id.is_none()
                    && !i.linked
                    && self.settled(i.library_id)
                    && kinds.contains(&self.kinds[&i.library_id])
            })
            .collect();
        v.sort_by_key(|i| i.id);
        v
    }

    fn duplicates(&self) -> Vec<Row> {
        let films = self.films(&[LibraryKind::Movies, LibraryKind::Discs]);
        // Copies are the same match, or the same title and year where one of them has no match (a copy the NFO matched
        // beside one that found nothing). Two films matched to different titles are never the same, whatever they're
        // called. Only with a year: remakes share names.
        let mut uf = Groups::new(films.len());
        let mut by_match: HashMap<String, usize> = HashMap::new();
        let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, f) in films.iter().enumerate() {
            let lib = format!("{}\0", f.library_id);
            if !f.provider.is_empty() && !f.provider_id.is_empty() {
                let k = format!("{lib}{}\0{}", f.provider, f.provider_id);
                uf.set_match(i, &k);
                match by_match.get(&k) {
                    Some(&j) => uf.join(i, j),
                    None => {
                        by_match.insert(k, i);
                    }
                }
            }
            let t = f.title.trim().to_lowercase();
            if let (false, Some(y)) = (t.is_empty(), f.year) {
                let k = format!("{lib}{t}\0{y}");
                for &j in by_name.get(&k).map_or(&[][..], Vec::as_slice) {
                    uf.join(i, j);
                }
                by_name.entry(k).or_default().push(i);
            }
        }
        let mut groups: BTreeMap<usize, Vec<&ItemIn>> = BTreeMap::new();
        let mut order = Vec::new();
        for (i, f) in films.iter().enumerate() {
            let r = uf.find(i);
            if !groups.contains_key(&r) {
                order.push(r);
            }
            groups.entry(r).or_default().push(f);
        }
        let mut out = Vec::new();
        for k in order {
            let mut g = groups.remove(&k).unwrap_or_default();
            if g.len() < 2 {
                continue;
            }
            g.sort_by(|a, b| better(a, b));
            let mut r = Row::new(String::new(), "item", g[0].id, g[0].library_id, &g[0].title, g[0].year, "");
            r.detail = format!("{} copies in one library", g.len());
            r.fixes = vec![Fix::Versions, Fix::Open, Fix::SetAside];
            let mut ids: Vec<String> = g.iter().map(|f| f.id.to_string()).collect();
            for f in &g {
                r.members.push(Member {
                    id: f.id,
                    title: f.title.clone(),
                    path: f.path.clone(),
                    height: f.height,
                    size: f.size,
                });
            }
            ids.sort();
            r.key = format!("duplicates:films:{}", ids.join(","));
            out.push(r);
        }
        // Episodes: one show, one number, two files. A version is for films only, so the fix is a person's: keep the
        // better file.
        let mut eps: BTreeMap<(i64, i32, i32), Vec<&ItemIn>> = BTreeMap::new();
        for i in &self.input.items {
            let (Some(show), Some(s), Some(e)) = (i.show_id, i.season, i.episode) else { continue };
            if i.missing
                || i.linked
                || !self.settled(i.library_id)
                || self.show_title(Some(show)).is_none_or(|sh| sh.missing)
            {
                continue;
            }
            eps.entry((show, s, e)).or_default().push(i);
        }
        for ((show, s, e), mut g) in eps {
            if g.len() < 2 {
                continue;
            }
            g.sort_by_key(|i| i.id);
            let sh = self.show_title(Some(show));
            let mut r = Row::new(
                format!("duplicates:episode:{show}:{s}:{e}"),
                "show",
                show,
                g[0].library_id,
                sh.map_or("", |x| x.title.as_str()),
                None,
                "",
            );
            r.detail = format!("Season {s} episode {e} is in more than one file");
            r.fixes = vec![Fix::Open, Fix::SetAside];
            r.members = g
                .iter()
                .map(|i| Member {
                    id: i.id,
                    title: i.title.clone(),
                    path: i.path.clone(),
                    height: i.height,
                    size: i.size,
                })
                .collect();
            out.push(r);
        }
        // One show in two folders: parts of one show, or two shows with a name in common.
        let mut shows: BTreeMap<(i64, String, i32), Vec<&ShowIn>> = BTreeMap::new();
        for s in &self.input.shows {
            if s.missing || !self.settled(s.library_id) {
                continue;
            }
            shows.entry((s.library_id, s.title.to_lowercase(), s.year.unwrap_or(0))).or_default().push(s);
        }
        for ((_, _, _), mut g) in shows {
            if g.len() < 2 {
                continue;
            }
            g.sort_by_key(|s| s.id);
            let ids: Vec<String> = g.iter().map(|s| s.id.to_string()).collect();
            let mut r = Row::new(
                format!("duplicates:shows:{}", ids.join(",")),
                "show",
                g[0].id,
                g[0].library_id,
                &g[0].title,
                g[0].year,
                "",
            );
            r.detail = format!("{} folders with the same name", g.len());
            r.members = g
                .iter()
                .map(|s| Member { id: s.id, title: g[0].title.clone(), path: s.path.clone(), height: 0, size: 0 })
                .collect();
            r.fixes = vec![Fix::Open, Fix::SetAside];
            out.push(r);
        }
        out
    }

    /// Files whose names the scan couldn't read well: an episode with no number; a file in a shows library that isn't in
    /// a show; a film whose title is a release name.
    fn names(&self) -> Vec<Row> {
        let mut out = Vec::new();
        let mut items: Vec<&ItemIn> = self
            .input
            .items
            .iter()
            .filter(|i| {
                !i.missing
                    && !i.linked
                    && self.settled(i.library_id)
                    && ((i.show_id.is_some() && i.episode.is_none() && !i.has_aired)
                        || (i.show_id.is_none()
                            && matches!(self.kinds[&i.library_id], LibraryKind::Shows | LibraryKind::Anime)))
            })
            .collect();
        items.sort_by(|a, b| (a.library_id, &a.path).cmp(&(b.library_id, &b.path)));
        for i in items {
            let mut r = Row::new(row_key(NAMES, "item", i.id), "item", i.id, i.library_id, &i.title, None, &i.path);
            r.detail = match self.show_title(i.show_id) {
                Some(s) => format!("In {}, but the name has no episode number, such as S01E02", s.title),
                None => "In a shows library, but not in a show's folder, or the name doesn't say which show".into(),
            };
            r.fixes = vec![Fix::Open, Fix::SetAside];
            out.push(r);
        }
        for f in self.films(&[LibraryKind::Movies, LibraryKind::Discs]) {
            if !release_name(&f.title) {
                continue;
            }
            let mut r = Row::new(row_key(NAMES, "item", f.id), "item", f.id, f.library_id, &f.title, f.year, &f.path);
            r.detail = "The title is the file's release name".into();
            r.fixes = vec![Fix::Match, Fix::Open, Fix::SetAside];
            out.push(r);
        }
        out
    }

    /// Films and shows with no poster, in the libraries that look titles up.
    fn artwork(&self) -> Vec<Row> {
        let mut out = Vec::new();
        for f in self.films(&[LibraryKind::Movies, LibraryKind::Discs]) {
            if !f.poster.is_empty() {
                continue; // a file loose in a shows library is under names
            }
            let mut r = Row::new(row_key(ARTWORK, "item", f.id), "item", f.id, f.library_id, &f.title, f.year, &f.path);
            r.fixes = art_fixes(&f.provider);
            out.push(r);
        }
        let mut shows: Vec<&ShowIn> = self
            .input
            .shows
            .iter()
            .filter(|s| !s.missing && s.poster.is_empty() && self.settled(s.library_id))
            .collect();
        shows.sort_by_key(|s| s.title.to_lowercase());
        for s in shows {
            let mut r = Row::new(row_key(ARTWORK, "show", s.id), "show", s.id, s.library_id, &s.title, s.year, &s.path);
            r.fixes = art_fixes(&s.provider);
            out.push(r);
        }
        out
    }

    /// Video files whose details couldn't be read, so they may not play. A scan leaves the container empty when the
    /// probe fails.
    fn unreadable(&self) -> Vec<Row> {
        let mut items: Vec<&ItemIn> = self
            .input
            .items
            .iter()
            .filter(|i| {
                !i.missing
                    && i.kind == "video"
                    && i.container.is_empty()
                    && !i.path.contains("://")
                    && self.settled(i.library_id)
            })
            .collect();
        items.sort_by_key(|a| (a.library_id, a.title.to_lowercase()));
        items
            .into_iter()
            .map(|i| {
                let mut r =
                    Row::new(row_key(UNREADABLE, "item", i.id), "item", i.id, i.library_id, &i.title, i.year, &i.path);
                if let Some(s) = self.show_title(i.show_id) {
                    r.detail = format!("{}{}", s.title, episode_words(i.season, i.episode));
                }
                if r.detail.is_empty() {
                    let kind = Path::new(&i.path).extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
                    let what = kind.map_or_else(|| "This file".to_owned(), |e| format!("This .{e} file"));
                    r.detail = format!("{what} couldn't be read. Read it again, or replace it with another copy.");
                }
                r.fixes = vec![Fix::Probe, Fix::Open, Fix::SetAside];
                r
            })
            .collect()
    }

    fn ends_early(&self) -> Vec<Row> {
        let mut items: Vec<&ItemIn> = self
            .input
            .items
            .iter()
            .filter(|i| !i.missing && i.ends_early.is_some() && self.settled(i.library_id))
            .collect();
        items.sort_by_key(|a| (a.library_id, a.title.to_lowercase()));
        items
            .into_iter()
            .map(|i| {
                let (end, says) = i.ends_early.unwrap_or((0, 0));
                let mut r =
                    Row::new(row_key(ENDS_EARLY, "item", i.id), "item", i.id, i.library_id, &i.title, None, &i.path);
                r.detail = format!("{} / {}", clock(end), clock(says));
                r.fixes = vec![Fix::Probe, Fix::Open, Fix::SetAside];
                r
            })
            .collect()
    }
}

fn art_fixes(provider: &str) -> Vec<Fix> {
    if provider.is_empty() {
        vec![Fix::Match, Fix::Open, Fix::SetAside] // nothing to fetch it from yet
    } else {
        vec![Fix::Refresh, Fix::Open, Fix::SetAside]
    }
}

/// The copy to keep as the main version: the larger picture, then the larger file, then the older.
fn better(a: &ItemIn, b: &ItemIn) -> std::cmp::Ordering {
    b.height.cmp(&a.height).then(b.size.cmp(&a.size)).then(a.id.cmp(&b.id))
}

/// Groups with a match kept on each group's root: two groups matched to different titles never join.
struct Groups {
    parent: Vec<usize>,
    matched: Vec<String>,
}

impl Groups {
    fn new(n: usize) -> Groups {
        Groups { parent: (0..n).collect(), matched: vec![String::new(); n] }
    }
    fn find(&mut self, mut i: usize) -> usize {
        while self.parent[i] != i {
            self.parent[i] = self.parent[self.parent[i]];
            i = self.parent[i];
        }
        i
    }
    fn set_match(&mut self, i: usize, k: &str) {
        self.matched[i] = k.to_owned();
    }
    fn join(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra == rb
            || (!self.matched[ra].is_empty() && !self.matched[rb].is_empty() && self.matched[ra] != self.matched[rb])
        {
            return;
        }
        self.parent[ra] = rb;
        if self.matched[rb].is_empty() {
            self.matched[rb] = std::mem::take(&mut self.matched[ra]);
        }
    }
}

/// Works out the report.
pub fn health(input: &HealthInput, o: &Options) -> Result<Report, HealthError> {
    let mut run = Run { input, kinds: HashMap::new(), scanning: BTreeSet::new(), uncounted: 0 };
    let mut rep = Report::default();
    for l in &input.libraries {
        if o.library.is_none_or(|x| x == l.id) {
            run.kinds.insert(l.id, l.kind);
        }
        if l.scanning {
            rep.scanning.push(l.id);
            run.scanning.insert(l.id);
        }
    }
    if let Some(l) = o.library
        && !run.kinds.contains_key(&l)
    {
        return Err(HealthError::NoSuchLibrary(l));
    }
    for id in SECTIONS {
        if o.only.as_deref().is_some_and(|x| x != id) {
            continue;
        }
        let mut sec = Section { id: id.into(), count: 0, rows: Vec::new(), checked: None };
        let rows = match id {
            MISSING => run.missing(),
            UNMATCHED => run.unmatched(),
            DUPLICATES => run.duplicates(),
            NAMES => run.names(),
            NFO => match &o.sidecars {
                Some(sc) => {
                    sec.checked = Some(sc.at);
                    sc.rows.iter().filter(|r| run.kinds.contains_key(&r.library_id)).cloned().collect()
                }
                None => Vec::new(),
            },
            ARTWORK => {
                let notes = o.artwork_notes.iter().filter(|r| run.kinds.contains_key(&r.library_id)).cloned();
                notes.chain(run.artwork()).collect()
            }
            UNREADABLE => run.unreadable(),
            RATINGS => o.ratings.iter().filter(|r| run.kinds.contains_key(&r.library_id)).cloned().collect(),
            MODULES => o.modules.iter().filter(|r| run.kinds.contains_key(&r.library_id)).cloned().collect(),
            _ => run.ends_early(),
        };
        for r in rows {
            if o.set_aside.contains(&r.key) {
                rep.set_aside += 1;
                continue;
            }
            sec.count += 1;
            if sec.rows.len() < o.limit() {
                sec.rows.push(r);
            }
        }
        sec.count += std::mem::take(&mut run.uncounted);
        rep.sections.push(sec);
    }
    Ok(rep)
}

/// Why a report couldn't be made.
#[derive(Debug, thiserror::Error)]
pub enum HealthError {
    /// The library asked about isn't there.
    #[error("there is no library {0}")]
    NoSuchLibrary(i64),
}

// ---------------------------------------------------------------- the files beside the titles

/// Keeps the NFO check from running for ever on a huge library.
#[derive(Debug, Clone, Copy)]
pub struct SidecarLimits {
    /// Files read, at most.
    pub files: usize,
    /// Stop at this time.
    pub deadline: Option<Instant>,
}

/// A title the sidecar check looks beside.
#[derive(Debug, Clone)]
pub struct SidecarItem {
    /// Its number.
    pub id: i64,
    /// Its library.
    pub library_id: i64,
    /// "video", "radio", ...
    pub kind: String,
    /// Its file; a track may end `#track=N`.
    pub path: String,
    /// Its title.
    pub title: String,
    /// Its show.
    pub show_id: Option<i64>,
    /// The show's title.
    pub show_title: String,
}

/// The files a scan would read beside a title: its own NFO, the sidecar JSON, a film's `movie.nfo`, and for an episode
/// the show's `tvshow.nfo` in its folder or the one above.
pub fn candidate_paths(file: &Path, in_show: bool) -> Vec<PathBuf> {
    let dir = file.parent().unwrap_or(Path::new(""));
    let stem = file.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = vec![
        dir.join(format!("{stem}.nfo")),
        dir.join(format!("{stem}.metadata.json")),
        {
            let mut s = file.as_os_str().to_owned();
            s.push(".metadata.json");
            PathBuf::from(s)
        },
        dir.join("movie.nfo"),
    ];
    if in_show {
        out.push(dir.join("tvshow.nfo"));
        out.push(dir.parent().unwrap_or(dir).join("tvshow.nfo"));
    }
    out
}

fn first_line(s: &str) -> String {
    let l = s.lines().next().unwrap_or("");
    if l.chars().count() > 200 { format!("{}...", l.chars().take(200).collect::<String>()) } else { l.to_owned() }
}

/// Reads one file, if it's there, the way a scan would. `problem` says what's wrong with its bytes, or "" if nothing.
fn sidecar_problem(p: &Path, problem: &dyn Fn(&Path, &[u8]) -> String) -> String {
    let Ok(md) = std::fs::symlink_metadata(p) else { return String::new() };
    if !md.is_file() {
        return String::new();
    }
    if md.len() > MAX_NFO {
        return "it's too big to be a metadata file, so it's ignored".into();
    }
    match std::fs::read(p) {
        Ok(b) => problem(p, &b),
        Err(e) => format!("it can't be read: {}", first_line(&e.to_string())),
    }
}

/// Reads the NFO and metadata files beside each title's file, the ones a scan would read, and returns a row for each it
/// can't use. `roots` are the folders of each library that are there (a folder that's away is skipped). `problem` says
/// what's wrong with one.
pub fn check_sidecars(
    items: &[SidecarItem],
    roots: &BTreeMap<i64, Vec<PathBuf>>,
    lim: SidecarLimits,
    problem: &dyn Fn(&Path, &[u8]) -> String,
    now: i64,
) -> SidecarCheck {
    let mut out = SidecarCheck { at: now, ..SidecarCheck::default() };
    let mut seen: BTreeSet<PathBuf> = BTreeSet::new();
    for x in items {
        if seen.len() > lim.files || lim.deadline.is_some_and(|d| Instant::now() > d) {
            out.stopped = true;
            break;
        }
        if x.kind == "radio" || x.path.contains("://") {
            continue;
        }
        let file_s = x.path.split("#track=").next().unwrap_or(&x.path);
        let file = Path::new(file_s);
        if !file.is_absolute() || !roots.get(&x.library_id).is_some_and(|rs| rs.iter().any(|r| file.starts_with(r))) {
            continue;
        }
        for p in candidate_paths(file, x.show_id.is_some()) {
            if !seen.insert(p.clone()) {
                continue;
            }
            let why = sidecar_problem(&p, problem);
            if why.is_empty() {
                continue;
            }
            let mut r = Row::new(
                format!("nfo:{}", p.display()),
                "item",
                x.id,
                x.library_id,
                &x.title,
                None,
                &p.to_string_lossy(),
            );
            r.detail = why;
            r.fixes = vec![Fix::Open, Fix::SetAside];
            if let (Some(show), true) = (x.show_id, p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("tvshow.nfo")))
            {
                r.target = "show".into();
                r.id = show;
                r.title = x.show_title.clone();
            }
            out.rows.push(r);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, lib: i64, path: &str, title: &str) -> ItemIn {
        ItemIn {
            id,
            library_id: lib,
            kind: "video".into(),
            path: path.into(),
            title: title.into(),
            container: "mkv".into(),
            poster: "p".into(),
            ..ItemIn::default()
        }
    }

    fn fixture() -> HealthInput {
        let mut i = HealthInput {
            libraries: vec![
                LibraryIn { id: 1, kind: LibraryKind::Movies, scanning: false },
                LibraryIn { id: 2, kind: LibraryKind::Shows, scanning: false },
                LibraryIn { id: 3, kind: LibraryKind::Movies, scanning: true },
            ],
            ..HealthInput::default()
        };
        let mut gone = item(1, 1, "/m/Gone.mkv", "Gone Film");
        gone.missing = true;
        let mut removed = item(2, 1, "/m/Removed.mkv", "Removed");
        removed.missing = true;
        removed.removed = true;
        let mut h1 = item(3, 1, "/m/Harbour.1080.mkv", "Harbour Lights");
        h1.year = Some(2001);
        h1.height = 1080;
        h1.size = 5;
        h1.provider = "tmdb".into();
        h1.provider_id = "7".into();
        let mut h2 = h1.clone();
        h2.id = 4;
        h2.path = "/m/Harbour.2160.mkv".into();
        h2.height = 2160;
        let mut t1 = item(5, 1, "/m/Treeline.mkv", "Treeline");
        t1.year = Some(1999);
        t1.provider = "tmdb".into();
        t1.provider_id = "9".into();
        let mut t2 = item(6, 1, "/m/Treeline.copy.mkv", "Treeline");
        t2.year = Some(1999);
        let mut other = item(7, 1, "/m/Treeline.other.mkv", "Treeline");
        other.year = Some(1999);
        other.provider = "tmdb".into();
        other.provider_id = "10".into();
        let mut rel = item(8, 1, "/m/Some.Film.2010.1080p.WEB-DL.x264-GRP.mkv", "Some.Film.2010.1080p.WEB-DL.x264-GRP");
        rel.poster = String::new();
        let mut broken = item(9, 1, "/m/Broken.mkv", "Broken");
        broken.container = String::new();
        broken.provider = "tmdb".into();
        broken.poster = "x".into();
        let mut loose = item(10, 2, "/tv/loose.mkv", "loose");
        loose.poster = String::new();
        let mut e1 = item(11, 2, "/tv/Lantern Bay/S01E02.mkv", "Two");
        e1.show_id = Some(100);
        e1.season = Some(1);
        e1.episode = Some(2);
        let mut e2 = e1.clone();
        e2.id = 12;
        e2.path = "/tv/Lantern Bay/S01E02 copy.mkv".into();
        let mut bonus = item(13, 2, "/tv/Lantern Bay/bonus thing.mkv", "bonus thing");
        bonus.show_id = Some(100);
        let mut early = item(14, 1, "/m/Short.mkv", "Short");
        early.ends_early = Some((3_723_000, 5_400_000));
        let mut scanning = item(15, 3, "/s/a.mkv", "Scanning");
        scanning.container = String::new();
        i.items = vec![gone, removed, h1, h2, t1, t2, other, rel, broken, loose, e1, e2, bonus, early, scanning];
        i.shows = vec![
            ShowIn {
                id: 100,
                library_id: 2,
                title: "Lantern Bay".into(),
                path: "/tv/Lantern Bay".into(),
                poster: "p".into(),
                ..ShowIn::default()
            },
            ShowIn {
                id: 101,
                library_id: 2,
                title: "Old Show".into(),
                path: "/tv/Old".into(),
                missing: true,
                ..ShowIn::default()
            },
            ShowIn {
                id: 102,
                library_id: 2,
                title: "Twin".into(),
                path: "/tv/Twin".into(),
                year: Some(2000),
                poster: "p".into(),
                ..ShowIn::default()
            },
            ShowIn {
                id: 103,
                library_id: 2,
                title: "twin".into(),
                path: "/tv/Twin 2".into(),
                year: Some(2000),
                poster: "p".into(),
                ..ShowIn::default()
            },
        ];
        i.unmatched = vec![
            UnmatchedIn {
                target: "item".into(),
                id: 8,
                library_id: 1,
                title: "Some".into(),
                file: "/m/x".into(),
                suggestions: 1,
                ..UnmatchedIn::default()
            },
            UnmatchedIn {
                target: "item".into(),
                id: 10,
                library_id: 2,
                title: "loose".into(),
                suggestions: 3,
                ..UnmatchedIn::default()
            },
            UnmatchedIn {
                target: "item".into(),
                id: 15,
                library_id: 3,
                title: "scanning".into(),
                ..UnmatchedIn::default()
            },
        ];
        i.unmatched_more = 4;
        i
    }

    fn sec<'a>(r: &'a Report, id: &str) -> &'a Section {
        r.sections.iter().find(|s| s.id == id).unwrap()
    }

    #[test]
    fn finds_each_kind() {
        let r = health(&fixture(), &Options::default()).unwrap();
        assert_eq!(r.sections.len(), SECTIONS.len());
        assert_eq!(r.scanning, vec![3]);
        let m = sec(&r, MISSING);
        // Gone Film, and the old show's folder; the one someone removed on purpose isn't there.
        assert_eq!(m.count, 2);
        assert_eq!(m.rows[0].title, "Gone Film");
        assert_eq!(m.rows[0].fixes, vec![Fix::Scan, Fix::Forget, Fix::SetAside]);
        assert_eq!(m.rows[1].detail, "A whole show's folder");
        let u = sec(&r, UNMATCHED);
        assert_eq!(u.rows.len(), 2); // the one being scanned is left out
        assert_eq!(u.count, 2 + 4);
        assert_eq!(u.rows[0].detail, "1 suggestion to choose from");
        assert_eq!(u.rows[1].detail, "3 suggestions to choose from");
        let d = sec(&r, DUPLICATES);
        assert_eq!(d.count, 4, "{:?}", d.rows.iter().map(|r| &r.key).collect::<Vec<_>>());
        let films = d.rows.iter().find(|r| r.title == "Harbour Lights").unwrap();
        assert_eq!(films.members.len(), 2);
        assert_eq!((films.members[0].height, films.id), (2160, 4)); // the better copy first
        assert_eq!(films.key, "duplicates:films:3,4");
        let tree = d.rows.iter().find(|r| r.title == "Treeline").unwrap();
        // The copy with no match joins the matched one, and the film matched elsewhere stays apart.
        assert_eq!(tree.members.iter().map(|m| m.id).collect::<Vec<_>>().len(), 2);
        assert!(tree.members.iter().all(|m| m.id != 7));
        let ep = d.rows.iter().find(|r| r.key.starts_with("duplicates:episode:")).unwrap();
        assert_eq!((ep.key.as_str(), ep.members.len()), ("duplicates:episode:100:1:2", 2));
        assert_eq!(ep.detail, "Season 1 episode 2 is in more than one file");
        let sh = d.rows.iter().find(|r| r.key == "duplicates:shows:102,103").unwrap();
        assert_eq!(sh.detail, "2 folders with the same name");
        let n = sec(&r, NAMES);
        let ids: Vec<i64> = n.rows.iter().map(|r| r.id).collect();
        assert_eq!(n.count, 3, "{ids:?}");
        for want in [8, 10, 13] {
            assert!(ids.contains(&want), "{want}");
        }
        let a = sec(&r, ARTWORK);
        assert_eq!((a.count, a.rows[0].id, a.rows[0].fixes[0]), (1, 8, Fix::Match));
        let un = sec(&r, UNREADABLE);
        assert_eq!((un.count, un.rows[0].id, un.rows[0].fixes[0]), (1, 9, Fix::Probe));
        let e = sec(&r, ENDS_EARLY);
        assert_eq!(e.rows[0].detail, "1:02:03 / 1:30:00");
        let nfo = sec(&r, NFO);
        assert_eq!((nfo.count, nfo.checked), (0, None));
    }

    #[test]
    fn filters_limits_and_sets_aside() {
        let input = fixture();
        let o = Options { library: Some(2), only: Some(DUPLICATES.into()), ..Options::default() };
        let r = health(&input, &o).unwrap();
        assert_eq!(r.sections.len(), 1);
        assert!(r.sections[0].rows.iter().all(|x| x.library_id == 2));
        assert!(matches!(
            health(&input, &Options { library: Some(99), ..Options::default() }),
            Err(HealthError::NoSuchLibrary(99))
        ));
        let mut o = Options { only: Some(MISSING.into()), limit: 1, ..Options::default() };
        let r = health(&input, &o).unwrap();
        assert_eq!((r.sections[0].count, r.sections[0].rows.len()), (2, 1));
        o.set_aside.insert("missing:item:1".into());
        let r = health(&input, &o).unwrap();
        assert_eq!((r.sections[0].count, r.set_aside), (1, 1));
        assert_eq!(Options { limit: 9999, ..Options::default() }.limit(), 500);
        assert_eq!(Options::default().limit(), 25);
    }

    #[test]
    fn sidecar_rows_come_from_the_last_check() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("Film (2001)");
        std::fs::create_dir_all(&dir).unwrap();
        let media = dir.join("Film (2001).mkv");
        std::fs::write(&media, b"x").unwrap();
        std::fs::write(dir.join("Film (2001).nfo"), b"<movie><broken").unwrap();
        std::fs::write(dir.join("movie.nfo"), b"<movie/>").unwrap();
        std::fs::write(dir.join("Film (2001).mkv.metadata.json"), vec![b' '; (MAX_NFO + 1) as usize]).unwrap();
        let item = |id, path: &Path, show| SidecarItem {
            id,
            library_id: 1,
            kind: "video".into(),
            path: path.to_string_lossy().into_owned(),
            title: "Film".into(),
            show_id: show,
            show_title: "Show".into(),
        };
        let items = vec![
            item(1, &media, None),
            item(2, Path::new("/elsewhere/a.mkv"), None),
            SidecarItem { kind: "radio".into(), ..item(3, &media, None) },
        ];
        let mut roots = BTreeMap::new();
        roots.insert(1, vec![d.path().to_path_buf()]);
        let check = |p: &Path, b: &[u8]| {
            if p.extension().is_some_and(|e| e == "nfo") && b.ends_with(b"<broken") {
                "it isn't well formed".to_owned()
            } else {
                String::new()
            }
        };
        let c = check_sidecars(&items, &roots, SidecarLimits { files: 100, deadline: None }, &check, 42);
        assert_eq!(c.at, 42);
        assert_eq!(c.rows.len(), 2, "{:?}", c.rows);
        assert!(c.rows.iter().any(|r| r.detail == "it isn't well formed" && r.key.starts_with("nfo:") && r.id == 1));
        assert!(c.rows.iter().any(|r| r.detail.contains("too big")));
        assert!(!c.stopped);
        // A show's own NFO is the show's row.
        std::fs::write(d.path().join("tvshow.nfo"), b"<tvshow><broken").unwrap();
        let ep = d.path().join("S01E01.mkv");
        std::fs::write(&ep, b"x").unwrap();
        let c =
            check_sidecars(&[item(5, &ep, Some(77))], &roots, SidecarLimits { files: 100, deadline: None }, &check, 1);
        assert_eq!((c.rows[0].target.as_str(), c.rows[0].id, c.rows[0].title.as_str()), ("show", 77, "Show"));
        // A check that runs out stops, and says so.
        let c = check_sidecars(&items, &roots, SidecarLimits { files: 0, deadline: None }, &check, 1);
        assert!(c.stopped);
        let rows = c.rows.clone();
        let o = Options {
            sidecars: Some(SidecarCheck { at: 99, rows, stopped: false }),
            only: Some(NFO.into()),
            ..Options::default()
        };
        let r = health(
            &HealthInput {
                libraries: vec![LibraryIn { id: 1, kind: LibraryKind::Movies, scanning: false }],
                ..HealthInput::default()
            },
            &o,
        )
        .unwrap();
        assert_eq!(r.sections[0].checked, Some(99));
        assert_eq!(candidate_paths(Path::new("/a/b/c.mkv"), true).len(), 6);
        assert_eq!(clock(65_000), "1:05");
    }
}
