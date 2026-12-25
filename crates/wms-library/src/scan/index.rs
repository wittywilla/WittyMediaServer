// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What every kind of scan shares: candidates, telling what changed, reading files ahead, and saving a folder's items.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::odd::Holds;
use crate::ItemChange;
use serde_json::json;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use wms_media::{MediaInfo, StreamKind};
use wms_scan::names::DiscFolder;
use wms_scan::names::kinds::{FileClass, is_flash};
use wms_scan::subtitles::{RealFs, find_subtitles};
use wms_scan::walk::{FileEntry, WalkItem};

use super::job::{R, Runner};
use super::store::{self, Draft, FileRow, Known, Run, Saved, SideRow};
use crate::Error;

/// A file or disc a walk found, ready to be told apart.
#[derive(Debug, Clone)]
pub(crate) struct Cand {
    pub path: PathBuf,
    pub size: u64,
    pub mtime_ns: i64,
    pub file_id: Option<u64>,
    pub class: FileClass,
    /// A disc folder (not a file).
    pub folder: Option<DiscFolder>,
}

impl Cand {
    pub(crate) fn name(&self) -> String {
        self.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    }

    pub(crate) fn key(&self) -> String {
        self.path.to_string_lossy().into_owned()
    }

    pub(crate) fn file_row(&self, info: Option<&MediaInfo>) -> FileRow {
        FileRow {
            path: self.key(),
            size: self.size as i64,
            modified: self.mtime_ns,
            file_id: self.file_id.map(|i| i.to_string()),
            probe: info.and_then(|i| serde_json::to_string(i).ok()),
            unread: None,
        }
    }
}

fn from_entry(f: FileEntry) -> Cand {
    Cand {
        path: f.path,
        size: f.stamp.size,
        mtime_ns: f.stamp.mtime_ns,
        file_id: f.stamp.file_id,
        class: f.class,
        folder: None,
    }
}

/// A scan's work on a folder.
pub(crate) struct Job {
    /// What holds the item, outermost first: a show and a season, an artist and an album.
    pub ancestors: Vec<Draft>,
    pub draft: Draft,
    /// Attach it to the film beside it, if there is exactly the one the name says.
    pub attach: Option<Attach>,
    /// Who made it, in a creators' library.
    pub made: Option<super::creators::Made>,
}

impl Job {
    pub(crate) fn of(draft: Draft) -> Job {
        Job { ancestors: Vec::new(), draft, attach: None, made: None }
    }
}

/// Which film an extra belongs to.
#[derive(Debug, Clone)]
pub(crate) struct Attach {
    /// The folder the film's file is in.
    pub dir: PathBuf,
    /// The film's name, when the extra's file name says which.
    pub owner: Option<String>,
    /// A rule marked it: it goes with the film only when that is alone in its folder (LIB-053).
    pub only_if_alone: bool,
}

/// Facts the probe gives, stored on the item.
pub(crate) fn apply_probe(d: &mut Draft, info: &MediaInfo) {
    if let Some(ms) = info.duration_ms.filter(|ms| *ms > 0) {
        d.runtime_ms = Some(ms);
    }
    let container = info.container.split(',').next().unwrap_or("").to_owned();
    d.extra.insert("container".into(), json!(container));
    if let Some(v) = info.video().and_then(|s| s.video.as_ref().map(|v| (s, v))) {
        d.extra.insert("videoCodec".into(), json!(v.0.codec));
        d.extra.insert("width".into(), json!(v.1.width));
        d.extra.insert("height".into(), json!(v.1.height));
    }
    let langs = |kind: StreamKind| -> Vec<String> {
        info.streams
            .iter()
            .filter(|s| s.kind == kind)
            .map(|s| s.language.clone().filter(|l| !l.is_empty()).unwrap_or_else(|| "und".into()))
            .collect()
    };
    d.extra.insert("audioLangs".into(), json!(langs(StreamKind::Audio)));
    let subs = langs(StreamKind::Subtitle);
    d.extra.insert("embeddedSubs".into(), json!(subs.len()));
    d.extra.insert("subLangs".into(), json!(subs));
    if let Some(a) = info.audio().next() {
        d.extra.insert("audioFormat".into(), json!(wms_media::audio_format_name(a)));
    }
    d.markers = Some(wms_scan::markers::from_media(info));
    if let Some(t) = info.tags.get("title").filter(|t| !t.trim().is_empty()) {
        d.extra.insert("fileTitle".into(), json!(t.trim()));
    }
}

/// Subtitle files beside a video, as side rows (LIB-014 and what the player offers).
pub(crate) fn subtitle_rows(video: &Path) -> Vec<SideRow> {
    find_subtitles(&RealFs, video)
        .into_iter()
        .map(|s| SideRow {
            role: "subtitle",
            path: s.path.to_string_lossy().into_owned(),
            facts: json!({
                "language": s.language, "forced": s.forced, "sdh": s.sdh, "default": s.default,
                "title": s.title, "format": s.format,
            }),
        })
        .collect()
}

/// A length of the picture that is shorter than the header says, by more than 2 percent or ten seconds (LIB-103).
pub(crate) fn is_cut_short(end_ms: i64, says_ms: i64) -> bool {
    end_ms > 0 && says_ms > 0 && (says_ms - end_ms) as f64 > f64::max(10_000.0, says_ms as f64 * 0.02)
}

impl Runner {
    /// Turns a folder's walk results into candidates. Files whose names don't say what they are are checked by their
    /// first bytes, within the scan's budget (LIB-020).
    pub(crate) async fn candidates(&mut self, items: Vec<WalkItem>) -> R<Vec<Cand>> {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            match item {
                WalkItem::File(f) => {
                    let mut c = from_entry(f);
                    if c.class == FileClass::Unnamed {
                        let audio = self.kind.is_audio();
                        let holds = match self.odd_answer(&c).await? {
                            Some(known) => Some(known),
                            None if self.sniffed(&c, audio).await? => Some(Holds { video: !audio, sound: audio }),
                            None => self.probe_odd(&c).await?,
                        };
                        // A library of sound takes what has sound and no picture; the others take pictures that move.
                        let keep = holds.is_some_and(|h| if audio { h.sound && !h.video } else { h.video });
                        if !keep {
                            continue;
                        }
                        c.class = if audio { FileClass::Audio } else { FileClass::Video };
                    }
                    out.push(c);
                }
                WalkItem::Disc(d) => out.push(Cand {
                    path: d.path,
                    size: 0,
                    mtime_ns: d.mtime_ns,
                    file_id: None,
                    class: FileClass::Video,
                    folder: Some(d.folder),
                }),
                _ => {}
            }
        }
        Ok(out)
    }

    /// Whether a file's first bytes say it is what this library takes, within the scan's budget of reads.
    async fn sniffed(&mut self, c: &Cand, audio: bool) -> R<bool> {
        let (path, name, size) = (c.path.clone(), c.name(), c.size);
        let mut budget = std::mem::take(&mut self.budget);
        let (budget, found) = self
            .blocking(move || {
                let found = if audio {
                    budget.allow(&name, size, false) && sniff_audio(&path)
                } else {
                    budget.sniff_file(&path, &name, size, false).unwrap_or(false)
                };
                (budget, found)
            })
            .await?;
        self.budget = budget;
        Ok(found)
    }

    /// What the library already knows of these files, in one go (LIB-012).
    pub(crate) async fn known(&self, cands: &[Cand]) -> R<HashMap<String, Known>> {
        let paths: Vec<String> = cands.iter().map(Cand::key).collect();
        Box::pin(self.read(move |c| store::known(c, &paths))).await
    }

    /// Splits a folder into what is unchanged (seen again, no need to read) and what is new or changed.
    pub(crate) fn tell_apart(&self, cands: Vec<Cand>, known: &HashMap<String, Known>) -> (Vec<String>, Vec<Cand>) {
        let run: Run = self.run;
        let mut same = Vec::new();
        let mut todo = Vec::new();
        for c in cands {
            match known.get(&c.key()) {
                Some(k) if store::unchanged(k, c.size, c.mtime_ns, &run) => same.push(c.key()),
                _ => todo.push(c),
            }
        }
        (same, todo)
    }

    /// Reads a window of files with ffprobe, a few at once; a probe that takes too long is given up (LIB-013).
    pub(crate) async fn probe_window(&mut self, paths: Vec<PathBuf>) -> Vec<Option<MediaInfo>> {
        let Some(tools) = self.inner.cfg.tools.clone().filter(|_| !self.listing) else {
            return vec![None; paths.len()];
        };
        let (timeout, count) = (self.inner.cfg.probe_timeout, paths.len());
        let done = read_ahead(paths, self.lookahead, move |path| {
            let tools = tools.clone();
            async move {
                if is_flash(&path.to_string_lossy()) {
                    return Err(String::new());
                }
                match tokio::time::timeout(timeout, tools.probe(&path)).await {
                    Ok(Ok(info)) => Ok(tools.with_length(&path, info).await),
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(_) => Err("it took too long to read".to_owned()),
                }
            }
        })
        .await;
        let mut out: Vec<Option<MediaInfo>> = Vec::new();
        out.resize(count, None);
        for (i, path, info) in done {
            self.ctl().moved();
            let said = match &info {
                Ok(info) if wms_media::unreadable::has_nothing_to_decode(info) => {
                    Some(wms_media::unreadable::explain(&path, "", Some(info)))
                }
                Ok(_) => None,
                // Nothing was asked of FFmpeg, so there is nothing to tell.
                Err(why) if why.is_empty() => None,
                Err(why) => Some(wms_media::unreadable::explain(&path, why, None)),
            };
            if let Some(said) = said {
                let (path, words) = (path.to_string_lossy().into_owned(), format!("{} {}", said.detail, said.fix));
                self.problem(&path, &words);
                self.unread.insert(path, words);
            }
            out[i] = info.ok();
        }
        out
    }

    /// Where a picture ends, when the file ends before its header says (LIB-103).
    pub(crate) async fn real_end(&self, path: &Path, info: &MediaInfo) -> Option<i64> {
        let tools = self.inner.cfg.tools.clone()?;
        let says = info.duration_ms?;
        info.video()?;
        let end = tokio::time::timeout(self.inner.cfg.probe_timeout, tools.last_packet_ms(path, 0)).await.ok()??;
        is_cut_short(end, says).then_some(end)
    }

    /// Saves a folder's work in one transaction: the items, what holds them, and the files seen unchanged.
    pub(crate) async fn commit(&mut self, mut jobs: Vec<Job>, unchanged: Vec<String>) -> R<Vec<Saved>> {
        // An extra goes with a film that is saved in the same go, so the films are saved first.
        jobs.sort_by_key(|j| j.attach.is_some());
        if jobs.is_empty() && unchanged.is_empty() {
            return Ok(Vec::new());
        }
        for f in jobs.iter_mut().flat_map(|j| &mut j.draft.files) {
            f.unread = self.unread.remove(&f.path);
        }
        let (library, run) = (self.library, self.run);
        let mut cache = std::mem::take(&mut self.cache);
        if cache.len() > 50_000 {
            cache.clear();
        }
        let (saved, cache) = self
            .write(move |tx| {
                let at = crate::now();
                store::touch(tx, &unchanged, run.token)?;
                let mut saved = Vec::with_capacity(jobs.len());
                for mut job in jobs {
                    // A file that moved is the same title: it keeps its item and what is known of it.
                    if let Some(f) = job.draft.files.first()
                        && job.draft.key == f.path
                        && let Some((item, old)) =
                            store::moved_from(tx, library, f.file_id.as_deref(), f.size as u64, f.modified)?
                    {
                        store::rebase(tx, item, &old, &f.path)?;
                    }
                    let led = crate::music_edit::overlay(tx, library, &mut job)?;
                    let mut parent = job.draft.parent;
                    for anc in &job.ancestors {
                        // The album a song was led to is remembered apart: its own songs still bring its cover up to date.
                        let kind = if led.away { format!("{} by hand", anc.kind) } else { anc.kind.clone() };
                        let key = (kind, anc.key.clone());
                        parent = Some(match cache.get(&key) {
                            Some(id) => *id,
                            None => {
                                let mut a = anc.clone();
                                a.parent = parent;
                                let id = store::save(tx, library, &a, &run, at)?.id;
                                cache.insert(key, id);
                                id
                            }
                        });
                    }
                    job.draft.parent = parent;
                    if let Some(at_) = &job.attach {
                        job.draft.parent = find_film(tx, library, at_)?.or(job.draft.parent);
                        if at_.only_if_alone && job.draft.parent.is_none() {
                            // A rule's extra with no one film to go with stays a film of its own.
                            job.draft.kind = "movie".into();
                            job.draft.extra.remove("extraType");
                        }
                    }
                    let one = store::save(tx, library, &job.draft, &run, at)?;
                    led.keep(tx, one.id)?;
                    if let Some(made) = &job.made {
                        super::creators::keep(tx, one.id, made, at)?;
                    }
                    saved.push(one);
                }
                Ok::<_, Error>((saved, cache))
            })
            .await?;
        self.cache = cache;
        self.took_in(saved.clone()).await;
        Ok(saved)
    }

    /// Counts what a save added and changed, and tells those listening in one go.
    pub(crate) async fn took_in(&mut self, saved: Vec<Saved>) {
        let second = self.second;
        self.found += saved.iter().filter(|s| !second || s.is_new).count() as u64;
        if self.listing {
            self.fresh.extend(saved.iter().filter(|s| s.is_new).map(|s| s.id));
        }
        // Counted whether anyone listens or not: people are told of new episodes by it.
        self.counted[0] += saved.iter().filter(|s| s.is_new).count() as u64;
        let fresh = &self.fresh;
        self.counted[1] += saved.iter().filter(|s| !s.is_new && s.changed && !fresh.contains(&s.id)).count() as u64;
        let library = self.library;
        if self.inner.library.listened_to() {
            let lib = self.inner.library.clone();
            let new: Vec<i64> = saved.iter().filter(|s| s.is_new).map(|s| s.id).collect();
            let changed: Vec<i64> = saved.iter().filter(|s| !s.is_new && s.changed).map(|s| s.id).collect();
            lib.emit_items(library, ItemChange::Added, new).await;
            lib.emit_items(library, ItemChange::Changed, changed).await;
        }
    }
}

/// The film in a folder an extra goes with: the one its file name names, or the only one there.
fn find_film(c: &wms_db::rusqlite::Connection, library: i64, a: &Attach) -> Result<Option<i64>, Error> {
    let dir = a.dir.to_string_lossy().into_owned();
    let mut q = c.prepare_cached(
        "SELECT i.id, i.title, m.path FROM items i JOIN media_files m ON m.item_id = i.id AND m.part = 0
         WHERE i.library_id = ?1 AND i.kind = 'movie' AND i.missing = 0 AND substr(m.path, 1, ?3) = ?2",
    )?;
    let rows = q.query_map(wms_db::rusqlite::params![library, dir, dir.len() as i64], |r| {
        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
    })?;
    let mut films = Vec::new();
    for row in rows {
        let (id, title, path) = row?;
        // Only the folder's own films, not those in folders inside it.
        if Path::new(&path).parent() == Some(a.dir.as_path()) {
            films.push((id, title, path));
        }
    }
    if let Some(owner) = &a.owner {
        let (want, _) = wms_scan::names::parse_name(owner);
        let want = want.to_lowercase();
        let owner = owner.to_lowercase();
        // The very file it is named after, then the film's title, then what the film's file says: a title may have
        // more to it, to tell it from another in the folder.
        let stem =
            |path: &str| Path::new(path).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
        let by_file = films.iter().find(|(_, _, p)| stem(p) == owner);
        let by_title = || films.iter().find(|(_, t, _)| t.to_lowercase() == want);
        let by_name = || films.iter().find(|(_, _, p)| wms_scan::names::parse_name(&stem(p)).0.to_lowercase() == want);
        if let Some((id, ..)) = by_file.or_else(by_title).or_else(by_name) {
            return Ok(Some(*id));
        }
    }
    Ok(wms_scan::names::extras::sole_parent(&films).map(|(id, ..)| *id))
}

fn sniff_audio(path: &Path) -> bool {
    use std::io::Read;
    let Ok(f) = std::fs::File::open(path) else { return false };
    let mut head = Vec::with_capacity(4096);
    f.take(4096).read_to_end(&mut head).is_ok() && wms_scan::music::extras::audio_ext(&head).is_some()
}

/// Reads files a few at a time: never more than `width` at once, whatever the number of files (LIB-013). Gives each
/// file's number, its path and what `read` made of it, in the order they were read.
pub(crate) async fn read_ahead<T, F, Fut>(
    paths: Vec<PathBuf>,
    width: usize,
    read: F,
) -> Vec<(usize, PathBuf, Result<T, String>)>
where
    T: Send + 'static,
    F: Fn(PathBuf) -> Fut,
    Fut: std::future::Future<Output = Result<T, String>> + Send + 'static,
{
    let slots = Arc::new(Semaphore::new(width.max(1)));
    let mut set = JoinSet::new();
    for (i, path) in paths.into_iter().enumerate() {
        let (slots, work) = (Arc::clone(&slots), read(path.clone()));
        set.spawn(async move {
            let _slot = slots.acquire_owned().await.ok();
            (i, path, work.await)
        });
    }
    let mut done = Vec::new();
    while let Some(one) = set.join_next().await {
        if let Ok(one) = one {
            done.push(one);
        }
    }
    done
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[tokio::test]
    async fn files_are_read_ahead_but_never_more_than_the_width_at_once() {
        let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let paths: Vec<PathBuf> = (0..12).map(|i| PathBuf::from(format!("{i}.mkv"))).collect();
        let (n, m) = (Arc::clone(&now), Arc::clone(&most));
        let done = read_ahead(paths, 3, move |_| {
            let (now, most) = (Arc::clone(&n), Arc::clone(&m));
            async move {
                let here = now.fetch_add(1, Ordering::SeqCst) + 1;
                most.fetch_max(here, Ordering::SeqCst);
                tokio::time::sleep(Duration::from_millis(20)).await;
                now.fetch_sub(1, Ordering::SeqCst);
                Ok::<u32, String>(1)
            }
        })
        .await;
        assert_eq!(done.len(), 12);
        assert_eq!(most.load(Ordering::SeqCst), 3, "three were read at once, no more");
    }

    #[tokio::test]
    async fn a_width_of_nothing_still_reads_one_at_a_time() {
        let paths = vec![PathBuf::from("a.mkv"), PathBuf::from("b.mkv")];
        let done = read_ahead(paths, 0, |p| async move { Ok::<_, String>(p.to_string_lossy().into_owned()) }).await;
        assert_eq!(done.len(), 2);
    }
}
