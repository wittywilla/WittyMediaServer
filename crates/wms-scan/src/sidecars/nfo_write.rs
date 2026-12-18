// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Metadata saved beside the media as NFO files and artwork in the common layout other media software reads
//! (LIB-055, LIB-056), so a library can move between servers:
//!
//! ```text
//! Movie in its own folder:    movie folder/<name>.nfo, poster.jpg, fanart.jpg
//! Movies sharing a folder:    <name>.nfo, <name>-poster.jpg, <name>-fanart.jpg
//! VIDEO_TS folder:            <folder>/movie.nfo, poster.jpg, fanart.jpg
//! TV show:                    <show>/tvshow.nfo, poster.jpg, fanart.jpg, seasonNN-poster.jpg
//! Episode:                    <name>.nfo (episodedetails), <name>-thumb.jpg
//! ```
//!
//! NFOs this server did not write are kept as `<name>.nfo.bak` before being replaced. Nothing is written unless the
//! library asks for it ("saveMetadata", on by default) and isn't read-only.

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Component, Path, PathBuf};

use super::nfo::{MARKER, is_ours};
use super::people::{CreditIn, DEPARTMENTS, Role, person_key, rank_job};
use crate::names::kinds::{FileClass, classify};

/// What a library says about writing beside its media.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveSettings {
    /// "saveMetadata" (default on): write NFO files and artwork beside the media.
    pub save_metadata: bool,
    /// A read-only library is never written to.
    pub read_only: bool,
}

impl Default for SaveSettings {
    fn default() -> Self {
        SaveSettings { save_metadata: true, read_only: false }
    }
}

impl SaveSettings {
    /// Whether anything may be written beside the media.
    pub fn may_write(self) -> bool {
        self.save_metadata && !self.read_only
    }

    /// Whether a scan writes metadata for a newly indexed title: only when writing is on and the title has no NFO yet.
    /// Existing NFOs are the user's and are never touched by a scan.
    pub fn write_on_scan(self, nfo_exists: bool) -> bool {
        self.may_write() && !nfo_exists
    }
}

/// What kind of file a title is, for where its files go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleKind {
    /// A film (or any video that isn't an episode).
    Film,
    /// An episode of a show.
    Episode,
    /// A VIDEO_TS or BDMV folder.
    DiscFolder,
    /// A game: a file or archive in a folder of games.
    Game,
}

/// Where a title's poster, backdrop and NFO live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtPaths {
    /// The poster (an episode's thumbnail).
    pub poster: PathBuf,
    /// The backdrop; none for an episode.
    pub backdrop: Option<PathBuf>,
    /// The NFO.
    pub nfo: PathBuf,
}

const MULTI_EXT: &[&str] = &[".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst", ".tgz"];

fn file_stem(name: &str) -> &str {
    let low = name.to_ascii_lowercase();
    for e in MULTI_EXT {
        if low.ends_with(e) {
            return &name[..name.len() - e.len()];
        }
    }
    match name.rfind('.') {
        Some(i) if i > 0 => &name[..i],
        _ => name,
    }
}

/// Whether `path` is the only video or disc file in its folder.
pub fn sole_media(dir: &Path, path: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    // By name, not by whole path: the path given may spell its separators or letters otherwise than the listing
    // does (a Windows path with a `/` in it), and it is the folder's own entry that is looked for.
    let own = path.file_name().map(|n| n.to_string_lossy().to_lowercase());
    for e in entries.flatten() {
        if e.file_type().is_ok_and(|t| t.is_dir())
            || own.as_deref().is_some_and(|n| e.file_name().to_string_lossy().to_lowercase() == n)
        {
            continue;
        }
        if matches!(classify(&e.file_name().to_string_lossy()), FileClass::Video | FileClass::DiscImage) {
            return false;
        }
    }
    true
}

/// Where a title's poster, backdrop and NFO live. `sole` says whether the file is the only media in its folder (see
/// [`sole_media`]).
pub fn art_paths(kind: TitleKind, path: &Path, sole: bool) -> ArtPaths {
    if kind == TitleKind::DiscFolder {
        return ArtPaths {
            poster: path.join("poster.jpg"),
            backdrop: Some(path.join("fanart.jpg")),
            nfo: path.join("movie.nfo"),
        };
    }
    let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if kind == TitleKind::Game {
        // A folder of games has no one game to call its poster.jpg after.
        let base = file_stem(&file);
        return ArtPaths {
            poster: dir.join(format!("{base}-poster.jpg")),
            backdrop: Some(dir.join(format!("{base}-fanart.jpg"))),
            nfo: dir.join(format!("{base}.nfo")),
        };
    }
    let base = match file.rfind('.') {
        Some(i) if i > 0 => &file[..i],
        _ => file.as_str(),
    };
    let nfo = dir.join(format!("{base}.nfo"));
    if kind == TitleKind::Episode {
        return ArtPaths { poster: dir.join(format!("{base}-thumb.jpg")), backdrop: None, nfo };
    }
    if sole {
        return ArtPaths { poster: dir.join("poster.jpg"), backdrop: Some(dir.join("fanart.jpg")), nfo };
    }
    ArtPaths {
        poster: dir.join(format!("{base}-poster.jpg")),
        backdrop: Some(dir.join(format!("{base}-fanart.jpg"))),
        nfo,
    }
}

/// A show's files: `tvshow.nfo`, `poster.jpg`, `fanart.jpg` in its folder.
pub fn show_art_paths(show_dir: &Path) -> ArtPaths {
    ArtPaths {
        poster: show_dir.join("poster.jpg"),
        backdrop: Some(show_dir.join("fanart.jpg")),
        nfo: show_dir.join("tvshow.nfo"),
    }
}

/// The name of a season's poster: `season01-poster.jpg`, and `season-specials-poster.jpg` for season 0.
pub fn season_poster_name(season: i32) -> String {
    if season == 0 { "season-specials-poster.jpg".into() } else { format!("season{season:02}-poster.jpg") }
}

// ---------------------------------------------------------------- the documents

/// An `<actor>` as written.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ActorOut {
    /// Name.
    pub name: String,
    /// Role (parts joined with " / ").
    pub role: String,
    /// Actor or GuestStar; empty for a film.
    pub kind: String,
    /// Billing order.
    pub order: usize,
    /// A picture's web address.
    pub thumb: String,
    /// The TMDB number.
    pub tmdb_id: String,
}

/// The crew tags, in the order they are written.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CrewOut {
    /// `<director>`
    pub directors: Vec<String>,
    /// `<credits>`: the writers.
    pub credits: Vec<String>,
    /// `<producer>`
    pub producers: Vec<String>,
    /// `<composer>`
    pub composers: Vec<String>,
    /// `<cinematographer>`
    pub cinematographers: Vec<String>,
    /// `<editor>`
    pub editors: Vec<String>,
    /// `<productiondesigner>`
    pub production_designers: Vec<String>,
    /// `<artdirector>`
    pub art_directors: Vec<String>,
    /// `<setdecorator>`
    pub set_decorators: Vec<String>,
    /// `<costumedesigner>`
    pub costume_designers: Vec<String>,
}

/// A film's NFO.
#[derive(Debug, Clone, Default)]
pub struct MovieOut {
    /// Title.
    pub title: String,
    /// Sort title; written only when it differs from the title.
    pub sort_title: String,
    /// Year.
    pub year: Option<i32>,
    /// Plot.
    pub plot: String,
    /// Tagline.
    pub tagline: String,
    /// Runtime in minutes.
    pub runtime_min: u32,
    /// Content rating.
    pub mpaa: String,
    /// Rating.
    pub rating: f64,
    /// Genres.
    pub genres: Vec<String>,
    /// Studio.
    pub studio: String,
    /// (service, id), the first the default.
    pub unique_ids: Vec<(String, String)>,
    /// A poster's web address.
    pub thumb: String,
    /// A backdrop's web address.
    pub fanart: String,
    /// Crew.
    pub crew: CrewOut,
    /// Cast.
    pub actors: Vec<ActorOut>,
}

/// An episode's NFO.
#[derive(Debug, Clone, Default)]
pub struct EpisodeOut {
    /// Title.
    pub title: String,
    /// The show's title.
    pub show_title: String,
    /// Season.
    pub season: i32,
    /// Episode.
    pub episode: i32,
    /// Plot.
    pub plot: String,
    /// Air date.
    pub aired: String,
    /// Runtime in minutes.
    pub runtime_min: u32,
    /// Rating.
    pub rating: f64,
    /// (service, id).
    pub unique_ids: Vec<(String, String)>,
    /// Crew.
    pub crew: CrewOut,
    /// Show regulars and guests.
    pub actors: Vec<ActorOut>,
}

/// A show's tvshow.nfo.
#[derive(Debug, Clone, Default)]
pub struct ShowOut {
    /// Title.
    pub title: String,
    /// Sort title; written only when it differs from the title.
    pub sort_title: String,
    /// Year.
    pub year: Option<i32>,
    /// Plot.
    pub plot: String,
    /// Content rating.
    pub mpaa: String,
    /// Rating.
    pub rating: f64,
    /// Genres.
    pub genres: Vec<String>,
    /// Network.
    pub studio: String,
    /// Status.
    pub status: String,
    /// (service, id).
    pub unique_ids: Vec<(String, String)>,
    /// `<tvdbid>`, which older readers look for.
    pub tvdb_compat: String,
    /// Crew.
    pub crew: CrewOut,
    /// Cast.
    pub actors: Vec<ActorOut>,
}

fn esc(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if c < ' ' && !matches!(c, '\t' | '\n' | '\r') => {}
            '\u{FFFE}' | '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
}

struct Xml {
    s: String,
}

impl Xml {
    fn new(root: &str) -> Xml {
        let mut s = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
        s.push_str(MARKER);
        s.push('\n');
        let _ = writeln!(s, "<{root}>");
        Xml { s }
    }
    fn tag(&mut self, name: &str, v: &str) {
        let _ = write!(self.s, "  <{name}>");
        esc(v, &mut self.s);
        let _ = writeln!(self.s, "</{name}>");
    }
    fn opt(&mut self, name: &str, v: &str) {
        if !v.is_empty() {
            self.tag(name, v);
        }
    }
    fn num(&mut self, name: &str, v: Option<i64>) {
        if let Some(v) = v.filter(|v| *v != 0) {
            self.tag(name, &v.to_string());
        }
    }
    fn rating(&mut self, v: f64) {
        if v != 0.0 {
            self.tag("rating", &format!("{v}"));
        }
    }
    fn list(&mut self, name: &str, items: &[String]) {
        for i in items {
            self.tag(name, i);
        }
    }
    fn ids(&mut self, ids: &[(String, String)]) {
        for (i, (t, id)) in ids.iter().enumerate() {
            let _ = write!(self.s, "  <uniqueid type=\"");
            esc(t, &mut self.s);
            let _ = write!(self.s, "\"{}>", if i == 0 { " default=\"true\"" } else { "" });
            esc(id, &mut self.s);
            let _ = writeln!(self.s, "</uniqueid>");
        }
    }
    fn crew(&mut self, c: &CrewOut) {
        self.list("director", &c.directors);
        self.list("credits", &c.credits);
        self.list("producer", &c.producers);
        self.list("composer", &c.composers);
        self.list("cinematographer", &c.cinematographers);
        self.list("editor", &c.editors);
        self.list("productiondesigner", &c.production_designers);
        self.list("artdirector", &c.art_directors);
        self.list("setdecorator", &c.set_decorators);
        self.list("costumedesigner", &c.costume_designers);
    }
    fn actors(&mut self, list: &[ActorOut]) {
        for a in list {
            self.s.push_str("  <actor>\n");
            let mut inner = |name: &str, v: &str, always: bool| {
                if always || !v.is_empty() {
                    let _ = write!(self.s, "    <{name}>");
                    esc(v, &mut self.s);
                    let _ = writeln!(self.s, "</{name}>");
                }
            };
            inner("name", &a.name, true);
            inner("role", &a.role, false);
            inner("type", &a.kind, false);
            inner("order", &a.order.to_string(), true);
            inner("thumb", &a.thumb, false);
            inner("tmdbid", &a.tmdb_id, false);
            self.s.push_str("  </actor>\n");
        }
    }
    fn done(mut self, root: &str) -> String {
        let _ = writeln!(self.s, "</{root}>");
        self.s
    }
}

/// A film's NFO, with the server's marker.
pub fn movie_nfo(m: &MovieOut) -> String {
    let mut x = Xml::new("movie");
    x.tag("title", &m.title);
    if m.sort_title != m.title {
        x.opt("sorttitle", &m.sort_title);
    }
    x.num("year", m.year.map(i64::from));
    x.opt("plot", &m.plot);
    x.opt("tagline", &m.tagline);
    x.num("runtime", Some(i64::from(m.runtime_min)));
    x.opt("mpaa", &m.mpaa);
    x.rating(m.rating);
    x.list("genre", &m.genres);
    x.opt("studio", &m.studio);
    x.ids(&m.unique_ids);
    x.opt("thumb", &m.thumb);
    if !m.fanart.is_empty() {
        x.s.push_str("  <fanart>\n");
        let _ = write!(x.s, "    <thumb>");
        esc(&m.fanart, &mut x.s);
        x.s.push_str("</thumb>\n  </fanart>\n");
    }
    x.crew(&m.crew);
    x.actors(&m.actors);
    x.done("movie")
}

/// An episode's NFO, with the server's marker.
pub fn episode_nfo(e: &EpisodeOut) -> String {
    let mut x = Xml::new("episodedetails");
    x.tag("title", &e.title);
    x.opt("showtitle", &e.show_title);
    x.tag("season", &e.season.to_string());
    x.tag("episode", &e.episode.to_string());
    x.opt("plot", &e.plot);
    x.opt("aired", &e.aired);
    x.num("runtime", Some(i64::from(e.runtime_min)));
    x.rating(e.rating);
    x.ids(&e.unique_ids);
    x.crew(&e.crew);
    x.actors(&e.actors);
    x.done("episodedetails")
}

/// A show's tvshow.nfo, with the server's marker.
pub fn show_nfo(s: &ShowOut) -> String {
    let mut x = Xml::new("tvshow");
    x.tag("title", &s.title);
    if s.sort_title != s.title {
        x.opt("sorttitle", &s.sort_title);
    }
    x.num("year", s.year.map(i64::from));
    x.opt("plot", &s.plot);
    x.opt("mpaa", &s.mpaa);
    x.rating(s.rating);
    x.list("genre", &s.genres);
    x.opt("studio", &s.studio);
    x.opt("status", &s.status);
    x.ids(&s.unique_ids);
    x.opt("tvdbid", &s.tvdb_compat);
    x.crew(&s.crew);
    x.actors(&s.actors);
    x.done("tvshow")
}

// ---------------------------------------------------------------- people as written

/// Limits on what one NFO lists.
pub const MAX_NFO_ACTORS: usize = 250;
/// At most this many names in one crew tag.
pub const MAX_NFO_CREW_TAG: usize = 50;

fn contains_fold(list: &[&str], v: &str) -> bool {
    list.iter().any(|x| x.eq_ignore_ascii_case(v))
}

/// Lists people as `<actor>`: one each, their parts joined as Kodi writes them. `skip` holds people (by key) already
/// listed elsewhere.
pub fn nfo_actors(list: &[CreditIn], kind: &str, skip: &HashSet<String>, mut out: Vec<ActorOut>) -> Vec<ActorOut> {
    let mut sorted: Vec<&CreditIn> = list.iter().collect();
    sorted.sort_by_key(|c| c.order);
    let mut at = std::collections::HashMap::new();
    for c in sorted {
        let k = person_key(&c.name);
        if skip.contains(&k) {
            continue;
        }
        if let Some(&i) = at.get(&k) {
            let i: usize = i;
            let parts: Vec<String> = out[i].role.split(" / ").map(str::to_owned).collect();
            let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
            if !c.character.is_empty() && !contains_fold(&refs, &c.character) {
                let joined = format!("{} / {}", out[i].role, c.character);
                out[i].role = joined.trim_start_matches(" / ").to_owned();
            }
            continue;
        }
        if out.len() >= MAX_NFO_ACTORS {
            break;
        }
        let thumb = if c.photo.to_ascii_lowercase().starts_with("http") { c.photo.clone() } else { String::new() };
        at.insert(k, out.len());
        out.push(ActorOut {
            name: c.name.clone(),
            role: c.character.clone(),
            kind: kind.into(),
            order: out.len(),
            thumb,
            tmdb_id: c.ids.tmdb.clone(),
        });
    }
    out
}

/// The NFO tag a crew job is written in, "" for one no media server reads.
pub fn crew_tag_of(dept: &str, job: &str) -> &'static str {
    let j = job.to_lowercase();
    match dept {
        "directing" if matches!(j.as_str(), "director" | "co-director" | "series director") => "director",
        "writing" => "credits",
        "production" if j.contains("producer") => "producer",
        "sound" if j.contains("composer") || j == "music" => "composer",
        "camera" if j == "director of photography" || j.starts_with("cinematograph") => "cinematographer",
        "editing" if j == "editor" => "editor",
        "art" if j.starts_with("production design") => "productiondesigner",
        "art" if j.starts_with("art direct") => "artdirector",
        "art" if j.starts_with("set decorat") => "setdecorator",
        "costume" if j.starts_with("costume design") => "costumedesigner",
        _ => "",
    }
}

/// Puts each department's people in the tags their jobs are written in. `parts` maps a department key to its credits.
pub fn nfo_crew(parts: &std::collections::HashMap<String, Vec<CreditIn>>) -> CrewOut {
    let mut out = CrewOut::default();
    for (key, _) in DEPARTMENTS {
        let Some(list) = parts.get(*key) else { continue };
        let mut list: Vec<&CreditIn> = list.iter().collect();
        list.sort_by_key(|c| rank_job(&c.job));
        for c in list {
            let slot = match crew_tag_of(key, &c.job) {
                "director" => &mut out.directors,
                "credits" => &mut out.credits,
                "producer" => &mut out.producers,
                "composer" => &mut out.composers,
                "cinematographer" => &mut out.cinematographers,
                "editor" => &mut out.editors,
                "productiondesigner" => &mut out.production_designers,
                "artdirector" => &mut out.art_directors,
                "setdecorator" => &mut out.set_decorators,
                "costumedesigner" => &mut out.costume_designers,
                _ => continue,
            };
            let refs: Vec<&str> = slot.iter().map(String::as_str).collect();
            if slot.len() < MAX_NFO_CREW_TAG && !contains_fold(&refs, &c.name) {
                slot.push(c.name.clone());
            }
        }
    }
    out
}

/// Keeps, for each part (the cast, the guests, each crew department), the best source's list. `by` maps a source's
/// rank (lower is better) to its credits.
pub fn best_parts(by: &[(u8, Vec<CreditIn>)]) -> std::collections::HashMap<String, Vec<CreditIn>> {
    fn part(c: &CreditIn) -> String {
        match c.role {
            Role::Crew => c.department.clone(),
            Role::Cast => "cast".into(),
            Role::Guest => "guest".into(),
        }
    }
    let mut best: std::collections::HashMap<String, u8> = std::collections::HashMap::new();
    for (rank, list) in by {
        for c in list {
            let e = best.entry(part(c)).or_insert(*rank);
            *e = (*e).min(*rank);
        }
    }
    let mut out: std::collections::HashMap<String, Vec<CreditIn>> = std::collections::HashMap::new();
    for (rank, list) in by {
        for c in list {
            let p = part(c);
            if best.get(&p) == Some(rank) {
                out.entry(p).or_default().push(c.clone());
            }
        }
    }
    out
}

// ---------------------------------------------------------------- writing files

/// Why something wasn't written.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The place is outside the library's folders.
    #[error("{0} is outside the library's folders")]
    Outside(String),
    /// The disk said no.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

fn clean_path(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// Replaces a file beside the media in one step, so a crash or a full disk can't leave someone's file cut short. The
/// place has to be inside one of `roots`.
pub fn write_beside(path: &Path, data: &[u8], roots: &[PathBuf]) -> Result<(), WriteError> {
    let p = clean_path(path);
    if !roots.iter().any(|r| p.starts_with(clean_path(r))) {
        return Err(WriteError::Outside(p.to_string_lossy().into_owned()));
    }
    let dir = p.parent().ok_or_else(|| WriteError::Outside(p.to_string_lossy().into_owned()))?;
    // Where the folder really is, now: a folder swapped for a link out of the library is not written into, and neither
    // is a file swapped for a link (the write would land where the link leads).
    let outside = || WriteError::Outside(p.to_string_lossy().into_owned());
    let real = dir.canonicalize()?;
    if !roots.iter().any(|r| r.canonicalize().is_ok_and(|r| real.starts_with(r))) {
        return Err(outside());
    }
    if std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(outside());
    }
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = dir.join(format!(".wms-{}-{name}.tmp", std::process::id()));
    std::fs::write(&tmp, data)?;
    if let Err(e) = std::fs::rename(&tmp, &p) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// Writes an NFO. One this server didn't write is kept as `<name>.nfo.bak` first (unless a backup is already there).
/// Returns whether a backup was made.
pub fn write_nfo(path: &Path, xml: &str, roots: &[PathBuf]) -> Result<bool, WriteError> {
    let mut backed_up = false;
    if let Ok(old) = super::read_sidecar(path, super::MAX_NFO * 8) {
        let mut bak = path.as_os_str().to_owned();
        bak.push(".bak");
        let bak = PathBuf::from(bak);
        if !is_ours(&old) && std::fs::symlink_metadata(&bak).is_err() {
            // Saving goes on regardless, so their own file is about to go: a failed backup is only a warning.
            backed_up = write_beside(&bak, &old, roots).is_ok();
        }
    }
    write_beside(path, xml.as_bytes(), roots)?;
    Ok(backed_up)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidecars::nfo::{Nfo, NfoKind};

    #[cfg(unix)]
    #[test]
    fn a_folder_or_file_swapped_for_a_link_out_of_the_library_is_not_written() {
        let root = tempfile::tempdir().unwrap();
        let away = tempfile::tempdir().unwrap();
        let roots = vec![root.path().to_path_buf()];
        // A folder of the library that was swapped for a link to somewhere else.
        std::os::unix::fs::symlink(away.path(), root.path().join("Film (2001)")).unwrap();
        let there = root.path().join("Film (2001)").join("poster.jpg");
        assert!(matches!(write_beside(&there, b"x", &roots), Err(WriteError::Outside(_))));
        assert!(!away.path().join("poster.jpg").exists());
        // A file that was swapped for a link: what it leads to is left alone.
        std::fs::write(away.path().join("theirs.nfo"), "theirs").unwrap();
        std::os::unix::fs::symlink(away.path().join("theirs.nfo"), root.path().join("Film.nfo")).unwrap();
        assert!(matches!(write_beside(&root.path().join("Film.nfo"), b"ours", &roots), Err(WriteError::Outside(_))));
        assert_eq!(std::fs::read_to_string(away.path().join("theirs.nfo")).unwrap(), "theirs");
        // A plain file inside is written.
        write_beside(&root.path().join("Other.nfo"), b"ok", &roots).unwrap();
        assert_eq!(std::fs::read_to_string(root.path().join("Other.nfo")).unwrap(), "ok");
    }

    #[test]
    fn layout_follows_the_common_names() {
        let own = art_paths(TitleKind::Film, Path::new("/m/Swamptale (2001)/Swamptale (2001).mkv"), true);
        assert_eq!(own.poster, Path::new("/m/Swamptale (2001)/poster.jpg"));
        assert_eq!(own.nfo, Path::new("/m/Swamptale (2001)/Swamptale (2001).nfo"));
        let shared = art_paths(TitleKind::Film, Path::new("/m/Swamptale (2001)/Swamptale (2001).mkv"), false);
        assert!(
            shared.poster.ends_with("Swamptale (2001)-poster.jpg")
                && shared.backdrop.unwrap().ends_with("Swamptale (2001)-fanart.jpg")
        );
        let ep = art_paths(TitleKind::Episode, Path::new("/s/Show/S01E02.mkv"), false);
        assert!(ep.poster.ends_with("S01E02-thumb.jpg") && ep.backdrop.is_none());
        let disc = art_paths(TitleKind::DiscFolder, Path::new("/m/Film"), false);
        assert_eq!(disc.nfo, Path::new("/m/Film/movie.nfo"));
        let game = art_paths(TitleKind::Game, Path::new("/g/Game (USA).tar.gz"), false);
        assert!(game.nfo.ends_with("Game (USA).nfo"));
        assert_eq!(season_poster_name(1), "season01-poster.jpg");
        assert_eq!(season_poster_name(0), "season-specials-poster.jpg");
        assert!(show_art_paths(Path::new("/s/Show")).nfo.ends_with("tvshow.nfo"));
    }

    #[test]
    fn sole_media_looks_at_the_folder() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("A.mkv");
        std::fs::write(&a, b"x").unwrap();
        std::fs::write(d.path().join("A.srt"), b"x").unwrap();
        assert!(sole_media(d.path(), &a));
        std::fs::write(d.path().join("B.mkv"), b"x").unwrap();
        assert!(!sole_media(d.path(), &a));
    }

    #[test]
    fn writing_is_switched_by_the_library() {
        assert!(SaveSettings::default().may_write());
        assert!(!SaveSettings { save_metadata: false, read_only: false }.may_write());
        assert!(!SaveSettings { save_metadata: true, read_only: true }.may_write());
        assert!(!SaveSettings::default().write_on_scan(true));
        assert!(SaveSettings::default().write_on_scan(false));
    }

    #[test]
    fn a_film_nfo_reads_back_and_keeps_the_owners_file() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().to_path_buf();
        let nfo = root.join("Swamptale (2001).nfo");
        std::fs::write(&nfo, "<movie><title>Mine</title></movie>").unwrap();
        let m = MovieOut {
            title: "Swamptale & Co".into(),
            sort_title: "Swamptale & Co".into(),
            year: Some(2001),
            plot: "An ogre & its pond.".into(),
            genres: vec!["Animation".into(), "Comedy".into()],
            rating: 7.9,
            unique_ids: vec![("tmdb".into(), "808".into())],
            studio: "Pond".into(),
            runtime_min: 90,
            thumb: "https://example.org/p.jpg".into(),
            crew: CrewOut { directors: vec!["Cy Ford".into()], ..CrewOut::default() },
            actors: vec![ActorOut { name: "Ana Lima".into(), role: "Mara".into(), order: 0, ..ActorOut::default() }],
            ..MovieOut::default()
        };
        assert!(write_nfo(&nfo, &movie_nfo(&m), std::slice::from_ref(&root)).unwrap());
        assert!(root.join("Swamptale (2001).nfo.bak").exists());
        let bytes = std::fs::read(&nfo).unwrap();
        assert!(is_ours(&bytes));
        let back = Nfo::parse(&bytes, Some(NfoKind::Movie)).unwrap();
        let f = back.movie_facts(None);
        assert_eq!(
            (f.title.as_deref(), f.year, f.overview.as_deref()),
            (Some("Swamptale & Co"), Some(2001), Some("An ogre & its pond."))
        );
        assert_eq!(f.genres.len(), 2);
        assert_eq!(f.provider, Some(("tmdb".into(), "808".into())));
        assert_eq!(f.rating, Some(7.9));
        assert_eq!(f.runtime_sec, Some(5400.0));
        let people = back.people.credits(false, None);
        assert!(people.iter().any(|c| c.name == "Ana Lima" && c.character == "Mara"));
        assert!(people.iter().any(|c| c.name == "Cy Ford" && c.job == "Director"));
        // Written again: our own file isn't backed up again, and the first backup stays the owner's.
        assert!(!write_nfo(&nfo, &movie_nfo(&m), std::slice::from_ref(&root)).unwrap());
        assert!(std::fs::read_to_string(root.join("Swamptale (2001).nfo.bak")).unwrap().contains("Mine"));
    }

    #[test]
    fn a_show_and_an_episode_read_back() {
        let s = ShowOut {
            title: "Codename: Lanterns".into(),
            sort_title: "Codename: Lanterns".into(),
            year: Some(2002),
            plot: "Kids vs adults.".into(),
            genres: vec!["Animation".into()],
            studio: "Cable One".into(),
            status: "Ended".into(),
            unique_ids: vec![("tvdb".into(), "76163".into())],
            tvdb_compat: "76163".into(),
            ..ShowOut::default()
        };
        let back = Nfo::parse(show_nfo(&s).as_bytes(), Some(NfoKind::Show)).unwrap();
        let f = back.show_facts();
        assert_eq!(
            (f.title.as_deref(), f.year, f.studio.as_deref()),
            (Some("Codename: Lanterns"), Some(2002), Some("Cable One"))
        );
        assert_eq!(f.provider, Some(("tvdb".into(), "76163".into())));
        let e = EpisodeOut {
            title: "Pilot".into(),
            show_title: "S".into(),
            season: 1,
            episode: 2,
            plot: "p".into(),
            aired: "2002-01-01".into(),
            ..EpisodeOut::default()
        };
        let back = Nfo::parse(episode_nfo(&e).as_bytes(), Some(NfoKind::Episode)).unwrap().episode_facts();
        assert_eq!(
            (back.title.as_deref(), back.season, back.episode, back.aired.as_deref()),
            (Some("Pilot"), Some(1), Some(2), Some("2002-01-01"))
        );
    }

    #[test]
    fn nothing_is_written_outside_the_library() {
        let d = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        let r = write_beside(&other.path().join("a.nfo"), b"x", &[d.path().to_path_buf()]);
        assert!(matches!(r, Err(WriteError::Outside(_))));
        let r = write_beside(&d.path().join("../escape.nfo"), b"x", &[d.path().to_path_buf()]);
        assert!(matches!(r, Err(WriteError::Outside(_))));
    }

    #[test]
    fn people_are_written_in_the_tags_media_centres_read() {
        let mut a = CreditIn {
            name: "Ana Lima".into(),
            ids: Default::default(),
            photo: "https://x.org/a.jpg".into(),
            role: Role::Cast,
            department: String::new(),
            job: String::new(),
            character: "Mara".into(),
            order: 0,
        };
        let mut b = a.clone();
        b.character = "Mara's twin".into();
        let mut c = a.clone();
        c.name = "Bo Reed".into();
        c.order = 1;
        a.order = 0;
        let actors = nfo_actors(&[a, b, c], "Actor", &HashSet::new(), Vec::new());
        assert_eq!(actors.len(), 2);
        assert_eq!(actors[0].role, "Mara / Mara's twin");
        assert_eq!(actors[0].thumb, "https://x.org/a.jpg");
        let mk = |dept: &str, job: &str, name: &str| CreditIn {
            name: name.into(),
            ids: Default::default(),
            photo: String::new(),
            role: Role::Crew,
            department: dept.into(),
            job: job.into(),
            character: String::new(),
            order: 0,
        };
        let mut parts = std::collections::HashMap::new();
        parts.insert(
            "directing".to_string(),
            vec![mk("directing", "Director", "Cy Ford"), mk("directing", "Casting Director", "No Tag")],
        );
        parts.insert("writing".to_string(), vec![mk("writing", "Screenplay", "Di Gray")]);
        let crew = nfo_crew(&parts);
        assert_eq!(
            (crew.directors.as_slice(), crew.credits.as_slice()),
            (&["Cy Ford".to_string()][..], &["Di Gray".to_string()][..])
        );
        let best = best_parts(&[
            (1, vec![mk("directing", "Director", "Tmdb Name")]),
            (0, vec![mk("directing", "Director", "Nfo Name")]),
        ]);
        assert_eq!(best["directing"].len(), 1);
        assert_eq!(best["directing"][0].name, "Nfo Name");
    }
}
