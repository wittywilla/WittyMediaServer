// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Scanning films, discs, videos, commercials and the videos of creators (LIB-016 to LIB-029, LIB-052, LIB-053,
//! LIB-098, LIB-101, LIB-103, LIB-104).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use wms_media::MediaInfo;
use wms_scan::names::kinds::FileClass;
use wms_scan::names::rules::root_for;
use wms_scan::names::{ParseOptions, Parsed, disc_folder_name, parse_path_with};
use wms_scan::sidecars::pictures::{FolderPictures, Role};
use wms_scan::walk::WalkItem;

use super::disc::{DiscKind, disc_source_of, image_kind};
use super::index::{Attach, Cand, Job, apply_probe, subtitle_rows};
use super::job::{R, Runner};
use super::store::{Draft, Pic};

/// One title: its files (several when it is split) and what their names say.
pub(crate) struct Unit {
    pub cands: Vec<Cand>,
    pub parsed: Parsed,
}

/// Gives the titles of a folder that would be called the same what tells them apart. A commercial has its file's whole
/// name already, and a creator's video or one a rule named is called what they say.
fn tell_apart(kind: wms_scan::names::LibraryKind, units: &mut [Unit]) {
    if kind.is_creator() || kind == wms_scan::names::LibraryKind::Commercials {
        return;
    }
    let mut same: HashMap<(String, Option<i32>), Vec<usize>> = HashMap::new();
    for (i, u) in units.iter().enumerate() {
        let p = &u.parsed;
        let named = p.rule.as_ref().is_some_and(|r| r.title.is_some());
        // An extra belongs to its film, and an episode has its number.
        if p.extra.is_none() && p.episode.is_none() && !named && !p.title.trim().is_empty() {
            same.entry((p.title.to_lowercase(), p.year)).or_default().push(i);
        }
    }
    for ((_, year), of) in same.into_iter().filter(|(_, of)| of.len() > 1) {
        let files: Vec<String> = of
            .iter()
            .map(|i| {
                let c = &units[*i].cands[0];
                match c.folder {
                    // A disc's folder has no ending: this one is cut off again.
                    Some(_) => format!("{}.disc", disc_folder_name(&c.path)),
                    None => c.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                }
            })
            .collect();
        let files: Vec<&str> = files.iter().map(String::as_str).collect();
        let title = units[of[0]].parsed.title.clone();
        for (i, told) in of.iter().zip(wms_scan::names::told_apart(&title, year, &files)) {
            let p = &mut units[*i].parsed;
            p.sort_title = wms_scan::names::sort_title(&told);
            p.title = told;
        }
    }
}

/// How a library of this kind calls a plain title.
fn item_kind(kind: wms_scan::names::LibraryKind) -> &'static str {
    let _ = kind;
    "movie"
}

fn is_clip_library(kind: wms_scan::names::LibraryKind) -> bool {
    use wms_scan::names::LibraryKind as K;
    matches!(kind, K::Videos | K::Commercials | K::Shorts | K::Channels | K::Musicvideos)
}

impl Runner {
    /// Reads what each file's name says and joins the files of a split film (LIB-024).
    pub(crate) fn units(&self, dir: &Path, cands: Vec<Cand>) -> Vec<Unit> {
        let _ = dir;
        let mut parsed: Vec<(Cand, Parsed)> = Vec::with_capacity(cands.len());
        let cands = super::disc::without_sheet_tracks(cands);
        for c in cands {
            let root = root_for(&self.roots, &c.path);
            let opts = ParseOptions {
                rules: Some(&self.rules),
                size: (c.folder.is_none()).then_some(c.size),
                disc: c.folder.is_some(),
                roots: &self.roots,
            };
            let p = parse_path_with(self.kind, &root, &c.path, &opts);
            if p.skipped.is_some() {
                continue; // a sample, a "._" file, a converted copy: never a title (LIB-016, LIB-018, LIB-019)
            }
            parsed.push((c, p));
        }
        // Stacks: the parts of one film in one folder.
        let mut stacks: HashMap<String, Vec<(u32, usize)>> = HashMap::new();
        for (i, (_, p)) in parsed.iter().enumerate() {
            if let Some((base, n)) = &p.part
                && p.extra.is_none()
            {
                stacks.entry(base.clone()).or_default().push((*n, i));
            }
        }
        let mut joined: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut absorbed = vec![false; parsed.len()];
        for (_, mut parts) in stacks {
            if parts.len() < 2 {
                continue;
            }
            parts.sort();
            parts.dedup_by_key(|(n, _)| *n);
            if parts.len() < 2 {
                continue;
            }
            let first = parts[0].1;
            for (_, i) in &parts[1..] {
                absorbed[*i] = true;
            }
            joined.insert(first, parts[1..].iter().map(|(_, i)| *i).collect());
        }
        let mut out = Vec::new();
        let mut slots: Vec<Option<(Cand, Parsed)>> = parsed.into_iter().map(Some).collect();
        for i in 0..slots.len() {
            if absorbed[i] {
                continue;
            }
            let Some((c, p)) = slots[i].take() else { continue };
            let mut cands = vec![c];
            if let Some(more) = joined.get(&i) {
                for j in more {
                    if let Some((c2, _)) = slots[*j].take() {
                        cands.push(c2);
                    }
                }
            }
            out.push(Unit { cands, parsed: p });
        }
        out
    }

    /// The pictures beside a title (LIB-059): its poster and backdrop.
    /// `shaped` is for a film: its poster has to be upright and its backdrop wide. Other covers are any shape.
    pub(crate) fn pictures_beside(&self, pics: &FolderPictures, base: &str, shaped: bool) -> Vec<Pic> {
        let mut out = Vec::new();
        if let Some(p) = if shaped { pics.poster(base) } else { pics.find(Role::Poster, base) } {
            out.push(Pic { role: "poster", source: "beside", location: p.to_string_lossy().into_owned() });
        }
        if let Some(p) = if shaped { pics.backdrop(base) } else { pics.find(Role::Backdrop, base) } {
            out.push(Pic { role: "backdrop", source: "beside", location: p.to_string_lossy().into_owned() });
        }
        out
    }

    /// The draft of one title from what its name and its probe say.
    pub(crate) fn video_job(
        &self,
        u: &Unit,
        infos: &[Option<MediaInfo>],
        disc: Option<DiscKind>,
        pics: &FolderPictures,
    ) -> Job {
        let first = &u.cands[0];
        let p = &u.parsed;
        let commercials = self.kind == wms_scan::names::LibraryKind::Commercials;
        let is_extra = p.extra.is_some() || p.rule.as_ref().is_some_and(|r| r.extra.is_some());
        let kind = match disc {
            _ if is_extra => "extra",
            // An audio CD is music wherever it lies: as a film it would be looked up as one.
            Some(DiscKind::Cd) => "track",
            _ => item_kind(self.kind),
        };
        let mut title = p.title.clone();
        let info0 = infos.first().and_then(Option::as_ref);
        if title.trim().is_empty() {
            title = info0.and_then(|i| i.tags.get("title").cloned()).unwrap_or_else(|| {
                first.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
            });
        }
        let mut d = Draft::new(kind, first.key(), title);
        d.sort_title = if p.sort_title.is_empty() { d.sort_title } else { p.sort_title.clone() };
        d.year = p.year.map(i64::from);
        d.hidden = commercials && !self.opts.show_main;
        d.describe = true;
        d.reidentify = true;
        let base = if first.folder.is_some() {
            disc_folder_name(&first.path)
        } else {
            first.path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
        };
        let dir = if first.folder.is_some() {
            first.path.clone()
        } else {
            first.path.parent().map(Path::to_path_buf).unwrap_or_default()
        };
        // Facts the probe gave, over all parts.
        let mut runtime = 0i64;
        for info in infos.iter().flatten() {
            runtime += info.duration_ms.unwrap_or(0);
        }
        if let Some(info) = info0 {
            apply_probe(&mut d, info);
            if runtime > 0 {
                d.runtime_ms = Some(runtime);
            }
            if let Some(src) = disc_source_of(
                &first.path,
                info.video().map_or("", |s| s.codec.as_str()),
                info.video().and_then(|s| s.video.as_ref()).map_or(0, |v| v.height),
            ) {
                d.extra.insert("discSource".into(), json!(src));
            }
        } else if first.folder.is_none()
            && let Some(src) = disc_source_of(&first.path, "", 0)
        {
            d.extra.insert("discSource".into(), json!(src));
        }
        if u.cands.len() > 1 {
            d.extra.insert("parts".into(), json!(u.cands.len()));
        } else {
            d.extra.insert("parts".into(), Value::Null);
        }
        if let Some(f) = first.folder {
            d.extra.insert("disc".into(), json!({"format": f.as_str(), "source": "folder"}));
        } else if let Some(k) = disc {
            d.extra.insert("disc".into(), json!({"format": k.word(), "source": "image"}));
        }
        if let Some(id) = &p.id {
            d.extra.insert("nameId".into(), json!({"source": id.source, "id": id.id}));
        }
        if let Some(rule) = &p.rule {
            d.tags = rule.tags.clone();
            d.extra.insert("rule".into(), json!({"id": rule.rule, "lookup": rule.lookup, "edition": rule.edition}));
            if !rule.edition.is_empty() {
                d.extra.insert("edition".into(), json!(rule.edition.join("|")));
            }
        }
        if let Some(e) = &p.extra {
            d.extra.insert("extraType".into(), json!(e.kind.as_str()));
        } else if let Some(e) = p.rule.as_ref().and_then(|r| r.extra) {
            d.extra.insert("extraType".into(), json!(e.as_str()));
        }
        let made = (self.kind.is_creator() && first.folder.is_none()).then(|| {
            let size = info0.and_then(|i| i.video()).and_then(|s| s.video.as_ref());
            let size = size.map(|v| (i64::from(v.width), i64::from(v.height)));
            super::creators::read(self.kind, &self.roots, first, p.creator.as_ref(), size)
        });
        if let Some(made) = &made {
            d.year = made.upload_date.get(..4).and_then(|y| y.parse().ok()).or(d.year);
        }
        if let Some(c) = &p.creator {
            d.artist = Some(c.creator.clone());
            d.album = c.playlist.clone();
            d.extra.insert("creator".into(), json!(c.creator));
            d.extra.insert("playlist".into(), json!(c.playlist));
        }
        d.files = u
            .cands
            .iter()
            .zip(infos.iter().chain(std::iter::repeat(&None)))
            .map(|(c, i)| c.file_row(i.as_ref()))
            .collect();
        if first.folder.is_none() {
            d.subtitles = Some(subtitle_rows(&first.path));
        }
        let mut found = self.pictures_beside(pics, &base, true);
        if first.folder.is_some() && found.is_empty() {
            let up = FolderPictures::read(first.path.parent().unwrap_or(&dir));
            found = self.pictures_beside(&up, &base, true);
        }
        d.pictures = Some(found);
        let mut job = Job::of(d);
        job.made = made;
        if let Some(e) = &p.extra {
            let film_dir = match &e.owner_name {
                Some(_) => dir.clone(),
                None => dir.ancestors().nth(e.folder_depth + 1).map(Path::to_path_buf).unwrap_or(dir.clone()),
            };
            job.attach = Some(Attach { dir: film_dir, owner: e.owner_name.clone(), only_if_alone: false });
        } else if p.rule.as_ref().is_some_and(|r| r.extra.is_some()) {
            job.attach = Some(Attach { dir: dir.clone(), owner: None, only_if_alone: true });
        }
        job
    }
}

/// One folder of a film, video, commercial or creator library.
pub(crate) async fn group(r: &mut Runner, dir: &Path, items: Vec<WalkItem>) -> R<()> {
    let cands = Box::pin(r.candidates(items)).await?;
    // A canvas goes with a title and isn't a title (LIB-104): "canvas.mp4" goes with the folder, "Film.canvas.mp4" with
    // the film beside it.
    let stems: std::collections::HashSet<String> =
        cands.iter().filter_map(|c| c.path.file_stem().map(|s| s.to_string_lossy().to_lowercase())).collect();
    let keeps = !is_clip_library(r.kind);
    let cands: Vec<Cand> = cands
        .into_iter()
        .filter(|c| {
            if c.folder.is_some() || !keeps {
                return true;
            }
            match wms_scan::music::extras::canvas_owner(&c.path, c.size) {
                Some(o) => !(o.base.is_empty() || stems.contains(&o.base)),
                None => true,
            }
        })
        .collect();
    let mut units = r.units(dir, cands);
    tell_apart(r.kind, &mut units);
    process(r, dir, units, Runner::video_job).await
}

/// Reads and saves a folder's titles. `build` makes the item of one title from what its names and its probe say.
pub(crate) async fn process<F>(r: &mut Runner, dir: &Path, units: Vec<Unit>, build: F) -> R<()>
where
    F: Fn(&Runner, &Unit, &[Option<MediaInfo>], Option<DiscKind>, &FolderPictures) -> Job,
{
    let all: Vec<Cand> = units.iter().flat_map(|u| u.cands.clone()).collect();
    let known = Box::pin(r.known(&all)).await?;
    let mut same = Vec::new();
    let mut todo = Vec::new();
    for u in units {
        let unchanged = u
            .cands
            .iter()
            .all(|c| known.get(&c.key()).is_some_and(|k| super::store::unchanged(k, c.size, c.mtime_ns, &r.run)));
        // While listing, a file the library has already keeps what is known of it until it is read again.
        let later = !unchanged && r.listing && u.cands.iter().all(|c| known.contains_key(&c.key()));
        if unchanged || later {
            same.extend(u.cands.iter().map(Cand::key));
            r.to_read += if later { u.cands.len() as u64 } else { 0 };
        } else {
            todo.push(u);
        }
    }
    let fresh_files = todo.iter().map(|u| u.cands.len()).sum::<usize>();
    r.done += (if r.second { fresh_files } else { fresh_files + same.len() }) as u64;
    if r.listing {
        r.to_read += fresh_files as u64;
    }
    Box::pin(r.commit(Vec::new(), same)).await?;
    let pics = FolderPictures::read(dir);
    let window = (r.lookahead * 2).max(2);
    while !todo.is_empty() {
        r.point().await?;
        let rest = todo.split_off(window.min(todo.len()));
        let chunk = std::mem::replace(&mut todo, rest);
        let (current, done) = (chunk[0].cands[0].path.to_string_lossy().into_owned(), r.done);
        r.progress(|p| {
            p.current = current;
            p.done = done;
        });
        // Everything in the window is read at once, a few at a time, so the next files are read while one is saved.
        let mut paths = Vec::new();
        for u in &chunk {
            for c in &u.cands {
                if c.folder.is_none() && !matches!(c.class, FileClass::DiscImage | FileClass::MaybeDiscImage) {
                    paths.push(c.path.clone());
                }
            }
        }
        let infos = Box::pin(r.probe_window(paths.clone())).await;
        let mut by_path: HashMap<PathBuf, Option<MediaInfo>> = paths.into_iter().zip(infos).collect();
        let mut jobs = Vec::new();
        for u in chunk {
            let mut disc = None;
            if matches!(u.cands[0].class, FileClass::DiscImage | FileClass::MaybeDiscImage)
                && u.cands[0].folder.is_none()
            {
                let (p, s) = (u.cands[0].path.clone(), u.cands[0].size);
                disc = Box::pin(r.blocking(move || image_kind(&p, s))).await?;
                if disc.is_none() {
                    // Said once, by the listing.
                    if !r.second {
                        r.failed_file(&u.cands[0].path, "This file isn't a disc, so it was left out.");
                    }
                    continue;
                }
            }
            let mut infos: Vec<Option<MediaInfo>> = u.cands.iter().map(|c| by_path.remove(&c.path).flatten()).collect();
            // A file that ends before its header says is given the length where its picture really ends (LIB-103).
            if u.cands.len() == 1
                && let Some(info) = infos[0].as_mut()
                && let Some(end) = r.real_end(&u.cands[0].path, info).await
            {
                let says = info.duration_ms.unwrap_or(0);
                info.duration_ms = Some(end);
                let mut job = build(r, &u, &infos, disc, &pics);
                job.draft.extra.insert("endsEarly".into(), json!({"endMs": end, "saysMs": says}));
                jobs.push(job);
                continue;
            }
            let mut job = build(r, &u, &infos, disc, &pics);
            job.draft.extra.insert("endsEarly".into(), Value::Null);
            job.draft.unread = r.listing;
            jobs.push(job);
        }
        Box::pin(r.commit(jobs, Vec::new())).await?;
    }
    Ok(())
}
