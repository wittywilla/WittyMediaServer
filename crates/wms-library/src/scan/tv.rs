// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Scanning shows and anime: a show holds seasons and a season holds episodes (LIB-011, LIB-025, LIB-026, LIB-100).

use std::path::Path;

use serde_json::json;
use wms_media::MediaInfo;
use wms_scan::names::rules::root_for;
use wms_scan::names::{EpisodeRef, parse_name};
use wms_scan::sidecars::pictures::{FolderPictures, Role};
use wms_scan::walk::WalkItem;

use super::disc::DiscKind;
use super::index::{Job, apply_probe, subtitle_rows};
use super::job::{R, Runner};
use super::store::{Draft, Pic};
use super::video::{Unit, process};

/// What a file's name says about its show, season and episode; a file whose name numbers nothing is put with its show
/// all the same.
fn episode_of(r: &Runner, u: &Unit) -> EpisodeRef {
    if let Some(e) = &u.parsed.episode {
        return e.clone();
    }
    let path = &u.cands[0].path;
    let root = root_for(&r.roots, path);
    let rel = path.strip_prefix(&root).unwrap_or(path);
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let title = wms_scan::names::episode::clean_episode_title(&name);
    let (show, show_year, show_dir) = if parts.len() > 1 {
        let (s, y) = parse_name(&parts[0]);
        (s, y, root.join(&parts[0]))
    } else {
        let (s, y) = parse_name(&name);
        let dir = root.join(&s);
        (s, y, dir)
    };
    EpisodeRef { show, show_year, show_dir, season: u32::MAX, episode: 0, episode_end: None, title, absolute: false }
}

fn season_words(n: u32) -> String {
    if n == 0 { "Specials".into() } else { format!("Season {n}") }
}

fn stem_lower(p: &Path) -> String {
    p.file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// A show's own pictures (LIB-059).
fn show_pictures(show_dir: &Path) -> Vec<Pic> {
    let f = FolderPictures::read(show_dir);
    let base = show_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut out = Vec::new();
    if let Some(p) = f.find(Role::Poster, &base) {
        out.push(Pic { role: "poster", source: "beside", location: p.to_string_lossy().into_owned() });
    }
    if let Some(p) = f.find(Role::Backdrop, &base) {
        out.push(Pic { role: "backdrop", source: "beside", location: p.to_string_lossy().into_owned() });
    }
    out
}

/// A season's poster: its own file in the show's folder ("season01-poster"), or one in the season's folder.
fn season_pictures(show_dir: &Path, season_dir: &Path, n: u32) -> Vec<Pic> {
    let generic = ["poster", "folder", "cover", "movie"];
    let name = if n == 0 { "season-specials".to_owned() } else { format!("season{n:02}") };
    let mut found = FolderPictures::read(show_dir).find(Role::Poster, &name).map(Path::to_path_buf);
    found = found.filter(|p| !generic.contains(&stem_lower(p).as_str()));
    if found.is_none() && season_dir != show_dir {
        found = FolderPictures::read(season_dir).find(Role::Poster, "").map(Path::to_path_buf);
    }
    found
        .map(|p| vec![Pic { role: "poster", source: "beside", location: p.to_string_lossy().into_owned() }])
        .unwrap_or_default()
}

fn build(r: &Runner, u: &Unit, infos: &[Option<MediaInfo>], disc: Option<DiscKind>, pics: &FolderPictures) -> Job {
    let first = &u.cands[0];
    // A disc in a show library is a disc with its own menus, not read into episodes (LIB-100).
    if first.folder.is_some() || disc.is_some() {
        let mut job = r.video_job(u, infos, disc, pics);
        job.draft.kind = "video".into();
        job.draft.extra.insert("episodeDisc".into(), json!(true));
        return job;
    }
    let ep = episode_of(r, u);
    let numbered = ep.season != u32::MAX;
    let show_key = ep.show_dir.to_string_lossy().into_owned();
    let mut ancestors = Vec::new();
    if !r.cache.contains_key(&("show".to_owned(), show_key.clone())) {
        let mut show = Draft::new("show", show_key.clone(), ep.show.clone());
        show.year = ep.show_year.map(i64::from);
        show.describe = true;
        show.reidentify = true;
        show.extra.insert("showDir".into(), json!(show_key));
        if let Some(id) = wms_scan::names::id_tag(&show_key) {
            show.extra.insert("nameId".into(), json!({"source": id.source, "id": id.id}));
        }
        show.pictures = Some(show_pictures(&ep.show_dir));
        ancestors.push(show);
    } else {
        ancestors.push(Draft::new("show", show_key.clone(), ep.show.clone()));
    }
    let (season_number, season_title) =
        if numbered { (Some(i64::from(ep.season)), season_words(ep.season)) } else { (None, "Episodes".to_owned()) };
    let season_key = format!("{show_key}\nseason:{}", season_number.map_or("-".to_owned(), |n| n.to_string()));
    let mut season = Draft::new("season", season_key.clone(), season_title);
    season.number = season_number;
    season.describe = true;
    if !r.cache.contains_key(&("season".to_owned(), season_key)) {
        let dir = first.path.parent().unwrap_or(Path::new(""));
        season.pictures = Some(season_pictures(&ep.show_dir, dir, ep.season.min(1000)));
    }
    ancestors.push(season);

    let title = if !ep.title.is_empty() {
        ep.title.clone()
    } else if numbered {
        format!("Episode {}", ep.episode)
    } else {
        u.parsed.title.clone()
    };
    let mut d = Draft::new("episode", first.key(), title);
    d.describe = true;
    d.reidentify = true;
    if numbered {
        d.number = Some(i64::from(ep.episode));
        d.number_end = ep.episode_end.map(i64::from);
    }
    if ep.absolute {
        d.extra.insert("absolute".into(), json!(true));
    }
    d.extra.insert("show".into(), json!(ep.show));
    if let Some(info) = infos.first().and_then(Option::as_ref) {
        apply_probe(&mut d, info);
    }
    d.files = vec![first.file_row(infos.first().and_then(Option::as_ref))];
    d.subtitles = Some(subtitle_rows(&first.path));
    let base = stem_lower(&first.path);
    let thumb = pics.find(Role::Thumb, &base).filter(|p| stem_lower(p).starts_with(&base));
    d.pictures = Some(
        thumb
            .map(|p| vec![Pic { role: "thumbnail", source: "beside", location: p.to_string_lossy().into_owned() }])
            .unwrap_or_default(),
    );
    Job { ancestors, draft: d, attach: None, made: None }
}

/// One folder of a show.
pub(crate) async fn group(r: &mut Runner, dir: &Path, items: Vec<WalkItem>) -> R<()> {
    let cands = Box::pin(r.candidates(items)).await?;
    let units = r.units(dir, cands);
    process(r, dir, units, build).await
}
