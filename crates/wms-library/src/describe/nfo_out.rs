// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Metadata saved beside the media (LIB-055, LIB-056): an NFO for each film, show and episode, and artwork, in the
//! common layout other media software reads. Only with "saveMetadata" on and never into a read-only library. An NFO the
//! server didn't write is kept as `name.nfo.bak` first, and a picture someone else put there is left alone. Every file
//! written is recorded, so forgetting removes only those.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use wms_db::rusqlite::{Connection, params};
use wms_metadata::merge::TitleKind;
use wms_scan::sidecars::nfo_write::{
    self as w, ActorOut, EpisodeOut, MovieOut, SaveSettings, ShowOut, art_paths, best_parts, episode_nfo, movie_nfo,
    nfo_actors, nfo_crew, show_art_paths, show_nfo, sole_media, write_beside, write_nfo,
};
use wms_scan::sidecars::people::{CreditIn, PersonIds, Role};

use super::credits::{self, StoredCredit};
use super::run::read_inputs;
use super::store::{ART_FIELDS, Title};
use super::{LibCtx, Sources};
use crate::{Error, Library, now};

/// What saving did for one title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaveReport {
    /// Files written (new or replaced).
    pub written: Vec<PathBuf>,
    /// An NFO that wasn't the server's was kept as `.bak` first.
    pub backed_up: usize,
    /// Why nothing was written, when nothing was.
    pub skipped: Option<String>,
}

fn scan_credit(c: &StoredCredit) -> CreditIn {
    let id = |k: &str| c.ids.get(k).cloned().unwrap_or_default();
    CreditIn {
        name: c.name.clone(),
        ids: PersonIds { tmdb: id("tmdb"), imdb: id("imdb"), tvdb: id("tvdb"), tvmaze: id("tvmaze") },
        photo: c.photo.clone(),
        role: match c.role.as_str() {
            "crew" => Role::Crew,
            "guest" => Role::Guest,
            _ => Role::Cast,
        },
        department: c.department.clone(),
        job: c.job.clone(),
        character: c.character.clone(),
        order: c.position as i32,
    }
}

fn rank(source: &str) -> u8 {
    match source {
        "tmdb" => 1,
        "tvdb" => 2,
        "tvmaze" => 3,
        "nfo" => 4,
        _ => 5,
    }
}

/// The people of a title as the NFO writes them: the best source's list for each part.
fn people(list: &[StoredCredit]) -> (Vec<ActorOut>, Vec<ActorOut>, w::CrewOut) {
    let mut by: HashMap<&str, Vec<CreditIn>> = HashMap::new();
    for c in list {
        by.entry(c.source.as_str()).or_default().push(scan_credit(c));
    }
    let by: Vec<(u8, Vec<CreditIn>)> = by.into_iter().map(|(s, l)| (rank(s), l)).collect();
    let parts = best_parts(&by);
    let skip = HashSet::new();
    let cast = nfo_actors(parts.get("cast").map_or(&[][..], Vec::as_slice), "", &skip, vec![]);
    let guests = nfo_actors(parts.get("guest").map_or(&[][..], Vec::as_slice), "GuestStar", &skip, vec![]);
    (cast, guests, nfo_crew(&parts))
}

fn unique_ids(t: &Title) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    if let Some((s, id)) = &t.state.provider {
        out.push((super::store::id_key(s), id.clone()));
    }
    for (k, v) in &t.ids {
        if !out.iter().any(|(s, _)| s == k) {
            out.push((k.clone(), v.clone()));
        }
    }
    out
}

fn number(s: &str) -> Option<f64> {
    s.parse().ok()
}

/// Whether the server may overwrite a picture here: there is none, or the server wrote it.
fn ours_or_free(c: &Connection, path: &Path) -> bool {
    !path.exists()
        || c.query_row("SELECT 1 FROM written_files WHERE path = ?1", [path.to_string_lossy()], |_| Ok(())).is_ok()
}

fn record(c: &Connection, lib: i64, path: &Path) -> Result<(), Error> {
    let size = std::fs::metadata(path).map_or(0, |m| m.len() as i64);
    c.execute(
        "INSERT INTO written_files (path, library_id, written_at, size) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (path) DO UPDATE SET written_at = ?3, size = ?4",
        params![path.to_string_lossy(), lib, now(), size],
    )?;
    Ok(())
}

/// The picture of a field as bytes, when it is one the server holds.
fn picture_bytes(s: &Sources, t: &Title, field: &str) -> Option<Vec<u8>> {
    let v = t.state.field(field);
    let name = v.strip_prefix("cache:")?;
    s.images.read(name).ok()
}

/// Where a title's files go and who is in it.
struct Place<'a> {
    media: Option<&'a Path>,
    show_dir: Option<&'a Path>,
    show_title: &'a str,
    list: &'a [StoredCredit],
    /// Only where there is no NFO yet: what a scan does, which never touches one that is there.
    only_new: bool,
}

/// Writes the files of one title. Runs on a blocking thread.
fn write_title(c: &Connection, s: &Sources, lib: &LibCtx, t: &Title, at: Place<'_>) -> Result<SaveReport, Error> {
    let Place { media, show_dir, show_title, list, only_new } = at;
    let mut rep = SaveReport::default();
    let settings = SaveSettings { save_metadata: s.settings.save_metadata, read_only: lib.read_only };
    if !settings.may_write() {
        rep.skipped = Some(if lib.read_only {
            "This library is read-only.".into()
        } else {
            "Saving beside the media is off.".into()
        });
        return Ok(rep);
    }
    let f = |n: &str| t.state.field(n).to_string();
    let year = f("year").parse::<i32>().ok();
    let genres: Vec<String> = f("genres").split('|').filter(|g| !g.is_empty()).map(str::to_owned).collect();
    let runtime = t.runtime_ms.map_or(0, |ms| (ms / 60_000) as u32);
    let (cast, guests, crew) = people(list);
    let roots = lib.roots.clone();
    let (paths, xml) = match t.state.kind {
        TitleKind::Film => {
            let Some(media) = media else {
                rep.skipped = Some("It has no file to write beside.".into());
                return Ok(rep);
            };
            let disc = media.is_dir();
            let sole = !disc && media.parent().is_some_and(|d| sole_media(d, media));
            let paths = art_paths(if disc { w::TitleKind::DiscFolder } else { w::TitleKind::Film }, media, sole);
            let web = |n: &str| Some(f(n)).filter(|v| v.starts_with("http")).unwrap_or_default();
            let xml = movie_nfo(&MovieOut {
                title: f("title"),
                sort_title: f("sortTitle"),
                year,
                plot: f("overview"),
                tagline: f("tagline"),
                runtime_min: runtime,
                mpaa: f("contentRating"),
                rating: number(&f("rating")).unwrap_or(0.0),
                genres,
                studio: f("studios").split('|').next().unwrap_or("").to_string(),
                unique_ids: unique_ids(t),
                thumb: web("poster"),
                fanart: web("backdrop"),
                crew,
                actors: cast,
            });
            (paths, xml)
        }
        TitleKind::Episode => {
            let Some(media) = media else {
                rep.skipped = Some("It has no file to write beside.".into());
                return Ok(rep);
            };
            let paths = art_paths(w::TitleKind::Episode, media, false);
            let mut actors = cast;
            actors.extend(guests);
            let xml = episode_nfo(&EpisodeOut {
                title: f("title"),
                show_title: show_title.to_string(),
                season: f("season").parse().unwrap_or(0),
                episode: f("episode").parse().unwrap_or(0),
                plot: f("overview"),
                aired: f("aired"),
                runtime_min: runtime,
                rating: number(&f("rating")).unwrap_or(0.0),
                unique_ids: unique_ids(t),
                crew,
                actors,
            });
            (paths, xml)
        }
        TitleKind::Show => {
            let Some(dir) = show_dir else {
                rep.skipped = Some("Its folder isn't there.".into());
                return Ok(rep);
            };
            let paths = show_art_paths(dir);
            let tvdb = t.ids.get("tvdb").cloned().unwrap_or_default();
            let xml = show_nfo(&ShowOut {
                title: f("title"),
                sort_title: f("sortTitle"),
                year,
                plot: f("overview"),
                mpaa: f("contentRating"),
                rating: number(&f("rating")).unwrap_or(0.0),
                genres,
                studio: f("network"),
                status: f("status"),
                unique_ids: unique_ids(t),
                tvdb_compat: tvdb,
                crew,
                actors: cast,
            });
            (paths, xml)
        }
    };
    if only_new && paths.nfo.exists() {
        rep.skipped = Some("It has an NFO already.".into());
        return Ok(rep);
    }
    let nfo_ok = ours_or_free(c, &paths.nfo) || wms_scan::sidecars::nfo::file_is_ours(&paths.nfo) || paths.nfo.exists();
    if nfo_ok {
        match write_nfo(&paths.nfo, &xml, &roots) {
            Ok(backed) => {
                rep.backed_up += usize::from(backed);
                record(c, lib.id, &paths.nfo)?;
                rep.written.push(paths.nfo.clone());
            }
            Err(e) => rep.skipped = Some(e.to_string()),
        }
    }
    let art = [("poster", Some(paths.poster.clone())), ("backdrop", paths.backdrop.clone())];
    for (field, dest) in art {
        let Some(dest) = dest else { continue };
        if !ART_FIELDS.contains(&field) {
            continue;
        }
        let Some(bytes) = picture_bytes(s, t, field) else { continue };
        if !ours_or_free(c, &dest) {
            continue; // someone else's picture
        }
        if write_beside(&dest, &bytes, &roots).is_ok() {
            record(c, lib.id, &dest)?;
            rep.written.push(dest);
        }
    }
    Ok(rep)
}

impl Library {
    /// Saves a title's details beside its media as an NFO and artwork (LIB-055, LIB-056), when the server's setting
    /// and the library allow it. A show's own NFO is written for a show, an episode's for an episode.
    pub async fn save_item_metadata(&self, item: i64, s: &Sources) -> Result<SaveReport, Error> {
        self.save_beside(item, s, false).await
    }

    /// The same for a title a scan has just matched: nothing is done where there is an NFO already (LIB-055).
    pub(crate) async fn save_new_item_metadata(&self, item: i64, s: &Sources) -> Result<SaveReport, Error> {
        self.save_beside(item, s, true).await
    }

    async fn save_beside(&self, item: i64, s: &Sources, only_new: bool) -> Result<SaveReport, Error> {
        let s = s.clone();
        self.db
            .write(move |tx| {
                let inp = read_inputs(tx, item)?;
                let list = credits::credits_of(tx, item)?;
                let show_title = match inp.title.state.kind {
                    TitleKind::Episode => tx
                        .query_row(
                            "SELECT s.title FROM items e JOIN items p ON p.id = e.parent_id
                             JOIN items s ON s.id = CASE WHEN p.kind = 'season' THEN p.parent_id ELSE p.id END
                             WHERE e.id = ?1",
                            [item],
                            |r| r.get::<_, String>(0),
                        )
                        .unwrap_or_default(),
                    _ => String::new(),
                };
                write_title(
                    tx,
                    &s,
                    &inp.lib,
                    &inp.title,
                    Place {
                        media: inp.at.media.as_deref(),
                        show_dir: inp.at.show_dir.as_deref(),
                        show_title: &show_title,
                        list: &list,
                        only_new,
                    },
                )
            })
            .await
    }

    /// Saves every film, show and episode of a library beside its media.
    pub async fn save_library_metadata(&self, library: i64, s: &Sources) -> Result<usize, Error> {
        let ids: Vec<i64> = self
            .db
            .read(move |c| {
                let mut stmt = c.prepare(
                    "SELECT id FROM items WHERE library_id = ?1 AND kind IN ('movie', 'show', 'episode') AND missing = 0",
                )?;
                Ok::<_, Error>(stmt.query_map([library], |r| r.get(0))?.collect::<Result<_, _>>()?)
            })
            .await?;
        let mut n = 0;
        for id in ids {
            n += self.save_item_metadata(id, s).await?.written.len();
        }
        Ok(n)
    }
}
