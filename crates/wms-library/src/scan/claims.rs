// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Files a module takes inside a library the server scans itself, such as a disc module's images among films.
//!
//! Before the server's own walk, the files with the endings a module's manifest lists are offered to it. What it
//! claims becomes its items, and the walk leaves those files out. Everything else is the server's own: a file the
//! module doesn't claim, one it fails on, and all of them when the module goes away. Trouble with a module never ends
//! the scan.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use wms_scan::names::rules::root_for;
use wms_scan::names::{FileClass, LibraryKind, ParseOptions, ScanProfile, classify, parse_path_with};
use wms_scan::sidecars::pictures::FolderPictures;
use wms_scan::walk::FileEntry;

use super::by_module::{self, Ends, Ready};
use super::disc::DiscKind;
use super::job::{R, Runner};
use super::modules::{Claimer, ModuleFile, ModuleItem, ScanModules, ScanNotes, apply_claims};
use super::store::{self, Draft};
use crate::Error;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a module says while it looks at the files it is offered.
struct Notes<'a> {
    r: &'a Runner,
    module: &'a str,
    left: &'a Mutex<Vec<PathBuf>>,
    heard: &'a Mutex<Instant>,
}

impl ScanNotes for Notes<'_> {
    fn answered(&self) {
        *lock(self.heard) = Instant::now();
        self.r.ctl().moved();
    }

    fn left(&self, file: &Path, why: &str) {
        let what = format!("{} couldn't say what this file is, so the server scanned it itself: {why}", self.module);
        self.r.problem(&file.to_string_lossy(), &what);
        lock(self.left).push(file.to_owned());
    }
}

/// Waits for a module's answer for as long as it keeps answering: nothing heard for `most` is no answer.
async fn patiently<T>(
    work: impl Future<Output = Result<T, String>>,
    heard: &Mutex<Instant>,
    most: Duration,
) -> Result<T, String> {
    tokio::pin!(work);
    loop {
        let until = *lock(heard) + most;
        tokio::select! {
            answer = &mut work => return answer,
            () = tokio::time::sleep_until(until.into()) => {
                if lock(heard).elapsed() >= most {
                    return Err(format!("it said nothing for {} seconds", most.as_secs()));
                }
            }
        }
    }
}

/// How the server's own scan calls a disc or a file of a library of this kind. A claimed file's item is called the
/// same, so that it stays the same item, with all that is known of it, when its module comes or goes.
fn item_kind(kind: LibraryKind, first: &Path) -> &'static str {
    match kind.info().profile {
        _ if kind.is_episodic() => "video",
        ScanProfile::Video | ScanProfile::Clips | ScanProfile::Creator => "movie",
        ScanProfile::Audio => "track",
        ScanProfile::Books => super::books::kind_of(first),
        ScanProfile::Photos if classify(&first.to_string_lossy()) == FileClass::Video => "video",
        ScanProfile::Photos => "photo",
        ScanProfile::None => "video",
    }
}

fn ends_in(path: &Path, endings: &[String]) -> bool {
    path.file_name().is_some_and(|n| wms_scan::walk::has_ending(&n.to_string_lossy(), endings))
}

/// Offers the library's files to the modules that want some, and saves what they claim. The files taken are left out
/// of the server's own walk.
pub(crate) async fn scan(r: &mut Runner) -> R<()> {
    let Some(modules) = r.inner.cfg.modules.clone() else { return Ok(()) };
    let word = r.word;
    let claimers = match Box::pin(r.raced(modules.claimers(word))).await? {
        Ok(found) => found,
        Err(e) => {
            r.problem("", &format!("The modules couldn't be asked about this library's files, so the server scanned them all itself: {e}"));
            return Ok(());
        }
    };
    let endings: Vec<String> = claimers.iter().flat_map(|c| c.endings.iter().cloned()).collect();
    if endings.is_empty() {
        return Ok(());
    }
    let mut waiting: BTreeMap<PathBuf, FileEntry> =
        Box::pin(r.offered(endings)).await?.into_iter().map(|f| (f.path.clone(), f)).collect();
    for c in claimers {
        // The first module that claims a file has it.
        let files: Vec<ModuleFile> = waiting
            .values()
            .filter(|f| ends_in(&f.path, &c.endings))
            .map(|f| ModuleFile {
                path: f.path.clone(),
                size: f.stamp.size,
                mtime: f.stamp.mtime_ns.div_euclid(1_000_000_000),
                hashes: None,
            })
            .collect();
        if files.is_empty() {
            continue;
        }
        let module = c.module.id.as_str();
        let offered: Vec<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
        for file in &offered {
            tracing::debug!(module, file = %file.display(), outcome = "asked", "a file was offered to a module");
        }
        let (items, left) = Box::pin(ask(r, &modules, &c, files)).await?;
        for file in &left {
            tracing::debug!(module, file = %file.display(), outcome = "refused", "a module answered about a file");
            waiting.remove(file);
        }
        for file in Box::pin(save(r, &c, items)).await? {
            tracing::debug!(module, file = %file.display(), outcome = "claimed", "a module answered about a file");
            waiting.remove(&file);
            r.taken.insert(file);
        }
        // What it was offered and neither took nor failed on goes to the next module, and then to the server.
        for file in offered.iter().filter(|f| waiting.contains_key(*f)) {
            let outcome = "left to the server";
            tracing::debug!(module, file = %file.display(), outcome, "a module answered about a file");
        }
    }
    Ok(())
}

/// Asks a module about the files it is offered: what it claimed, and the files it failed on. When it goes away
/// half way, what it had claimed stands.
async fn ask(
    r: &mut Runner,
    modules: &Arc<dyn ScanModules>,
    c: &Claimer,
    files: Vec<ModuleFile>,
) -> R<(Vec<ModuleItem>, Vec<PathBuf>)> {
    let (m, library, most) = (&c.module, r.library, r.inner.cfg.module_patience);
    let _ends = Ends(Arc::clone(modules), library);
    let (left, heard) = (Mutex::new(Vec::new()), Mutex::new(Instant::now()));
    for (folder, mut batch) in by_module::calls(files, m.batch, &r.roots) {
        r.point().await?;
        by_module::hash(r, m, &mut batch).await?;
        *lock(&heard) = Instant::now();
        let notes = Notes { r, module: &m.name, left: &left, heard: &heard };
        let asked = modules.identify(&m.id, library, &folder, batch, false, &notes);
        if let Err(e) = Box::pin(r.raced(patiently(asked, &heard, most))).await? {
            r.problem(
                "",
                &format!("{} stopped saying what files are, so the server scanned the rest itself: {e}", m.name),
            );
            break;
        }
    }
    *lock(&heard) = Instant::now();
    let notes = Notes { r, module: &m.name, left: &left, heard: &heard };
    let asked = modules.identify(&m.id, library, "", Vec::new(), true, &notes);
    let items = match Box::pin(r.raced(patiently(asked, &heard, most))).await? {
        Ok(items) => items,
        Err(e) => {
            r.problem("", &format!("{} didn't say what it found, so the server scanned the files itself: {e}", m.name));
            Vec::new()
        }
    };
    Ok((items, left.into_inner().unwrap_or_else(PoisonError::into_inner)))
}

/// Saves what a module claimed as its items, and gives their files.
async fn save(r: &mut Runner, c: &Claimer, mut items: Vec<ModuleItem>) -> R<Vec<PathBuf>> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let (library, run, module) = (r.library, r.run, c.module.id.clone());
    if let Some(scope) = r.scope.clone() {
        // The rest of a group may lie outside the part of the library being scanned.
        let id = module.clone();
        items = Box::pin(r.read(move |c| {
            for it in &mut items {
                let Some(group) = &it.group else { continue };
                let mut files = store::group_files(c, library, &id, group)?;
                files.retain(|f| it.files.contains(f) || !scope.iter().any(|s| s.holds(f)));
                files.extend(it.files.iter().filter(|f| !files.contains(f)).cloned().collect::<Vec<_>>());
                it.files = files;
            }
            Ok(items)
        }))
        .await?;
    }
    let (roots, taken) = (r.roots.clone(), r.taken.clone());
    let (ready, refused) = Box::pin(r.blocking(move || {
        let mut items = apply_claims(items, &roots);
        items.retain_mut(|it| {
            // A file another module has, or one that went since it was listed.
            let had = it.files.len();
            it.files.retain(|f| !taken.contains(f) && f.is_file());
            !it.files.is_empty() || had == 0
        });
        let (ready, refused) = by_module::ready(items, &roots);
        let mut folders: HashMap<PathBuf, FolderPictures> = HashMap::new();
        let ready: Vec<(Ready, Option<FolderPictures>)> = ready
            .into_iter()
            .map(|it| {
                let dir = it.item.files.first().and_then(|f| f.parent()).map(Path::to_path_buf);
                let pictures =
                    dir.map(|d| folders.entry(d.clone()).or_insert_with(|| FolderPictures::read(&d)).clone());
                (it, pictures)
            })
            .collect();
        (ready, refused)
    }))
    .await?;
    by_module::say_refused(r, &c.module.name, refused);
    let files: HashSet<PathBuf> = ready.iter().flat_map(|(it, _)| it.item.files.iter().cloned()).collect();
    let drafts: Vec<(Draft, ModuleItem)> = ready
        .into_iter()
        .map(|(it, pictures)| {
            let d = draft(r, &it, pictures.as_ref());
            (d, it.item)
        })
        .collect();
    let saved = Box::pin(r.write(move |tx| {
        let mut drafts = drafts;
        for (d, _) in &mut drafts {
            d.describe = !store::hand_over(tx, library, d, &module)?;
        }
        Ok::<_, Error>((by_module::save(tx, library, &run, &module, &drafts)?, drafts))
    }))
    .await?;
    let (saved, drafts) = saved;
    r.done += files.len() as u64;
    // An item that is as it was is saved again all the same, and is no news.
    let news = saved.into_iter().zip(&drafts).map(|(s, (d, _))| store::Saved { changed: d.describe, ..s }).collect();
    r.took_in(news).await;
    r.progress(|_| {});
    Ok(files.into_iter().collect())
}

/// The item of a claim: the module's word and title for it, and what the server's own scan would read from its name
/// and find beside it.
fn draft(r: &Runner, it: &Ready, pictures: Option<&FolderPictures>) -> Draft {
    let disc = DiscKind::of_word(it.item.word.as_deref().unwrap_or(&it.item.kind));
    // An audio CD is music wherever it lies: as a film it would be looked up as one.
    let kind = if disc == Some(DiscKind::Cd) { "track" } else { item_kind(r.kind, &it.item.files[0]) };
    let mut d = by_module::draft(it, kind);
    let first = &it.item.files[0];
    let opts = ParseOptions { rules: Some(&r.rules), roots: &r.roots, ..ParseOptions::default() };
    let name = parse_path_with(r.kind, &root_for(&r.roots, first), first, &opts);
    if it.item.title.trim().is_empty() && !name.title.trim().is_empty() {
        d.sort_title =
            if name.sort_title.is_empty() { wms_scan::names::sort_title(&name.title) } else { name.sort_title };
        d.title = name.title;
    }
    d.year = d.year.or(name.year.map(i64::from));
    d.hidden = r.kind == LibraryKind::Commercials && !r.opts.show_main;
    if let Some(id) = &name.id {
        d.extra.insert("nameId".into(), json!({"source": id.source, "id": id.id}));
    }
    // What the server's own scan said of the file when no module had it.
    for key in ["disc", "discSource", "parts", "extraType", "episodeDisc"] {
        d.extra.insert(key.into(), Value::Null);
    }
    // A disc's image is one whoever says so, written as the server's own scan writes it.
    if let Some(disc) = disc {
        d.extra.insert("disc".into(), json!({"format": disc.word(), "source": "image"}));
    }
    if let (Some(pictures), Some(own)) = (pictures, &mut d.pictures) {
        let base = first.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let beside = r.pictures_beside(pictures, &base, r.kind == LibraryKind::Movies);
        let more: Vec<_> = beside.into_iter().filter(|p| own.iter().all(|o| o.role != p.role)).collect();
        own.extend(more);
    }
    d
}
