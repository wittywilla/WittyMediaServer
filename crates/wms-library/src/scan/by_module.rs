// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A library of a kind a module scans: the server walks the folders and keeps the items, the module says what the
//! files are (LIB-001).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde_json::json;
use wms_db::rusqlite::params;
use wms_scan::names::kinds::FileClass;

use super::index::Cand;
use super::job::{R, Runner};
use super::modules::{ModuleFile, ModuleInfo, ScanModules, ScanNotes};
use super::store::{self, Draft, Pic};
use crate::Error;

const BATCH: usize = 256;

/// The largest picture a module may name (2 MB).
const MAX_ART: u64 = 2 * 1024 * 1024;

/// Whether the first bytes are a PNG, JPEG or WebP picture.
fn is_picture(head: &[u8]) -> bool {
    head.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a])
        || head.starts_with(&[0xff, 0xd8, 0xff])
        || (head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP")
}

/// The pictures a module named beside an item's first file, as the server takes them in: each by the exact name, else
/// the one file whose name differs only in ASCII case, and only a PNG, JPEG or WebP picture of at most 2 MB that reads.
fn art_pics(first: &Path, art: &super::modules::ModuleArtwork) -> Vec<Pic> {
    let Some(dir) = first.parent() else { return Vec::new() };
    let mut listing: Option<Vec<String>> = None;
    let mut out = Vec::new();
    for (role, name) in
        [("poster", &art.poster), ("backdrop", &art.backdrop), ("logo", &art.logo), ("thumbnail", &art.thumbnail)]
    {
        let Some(name) =
            name.as_deref().filter(|n| !n.is_empty() && !n.contains(['/', '\\']) && *n != "." && *n != "..")
        else {
            continue;
        };
        let names = listing.get_or_insert_with(|| super::modules::plain_files(dir));
        let real = if names.iter().any(|n| n == name) {
            Some(name.to_owned())
        } else {
            let mut like = names.iter().filter(|n| n.eq_ignore_ascii_case(name));
            match (like.next(), like.next()) {
                (Some(one), None) => Some(one.clone()),
                _ => None,
            }
        };
        let Some(path) = real.map(|r| dir.join(r)) else { continue };
        let Ok(md) = std::fs::metadata(&path) else { continue };
        if md.len() == 0 || md.len() > MAX_ART {
            continue;
        }
        let mut head = [0u8; 12];
        let read = std::fs::File::open(&path).and_then(|mut f| std::io::Read::read(&mut f, &mut head));
        if read.is_ok_and(|n| is_picture(&head[..n])) {
            out.push(Pic { role, source: "module", location: path.to_string_lossy().into_owned() });
        }
    }
    out
}

/// The files of a batch grouped by folder, the folder as `/`-separated parts under the library's folder.
fn by_folder(files: Vec<ModuleFile>, roots: &[PathBuf]) -> Vec<(String, Vec<ModuleFile>)> {
    let mut groups: std::collections::BTreeMap<String, Vec<ModuleFile>> = std::collections::BTreeMap::new();
    for f in files {
        let rel = roots
            .iter()
            .find_map(|r| f.path.parent().and_then(|p| p.strip_prefix(r).ok()))
            .map(|p| p.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect::<Vec<_>>().join("/"))
            .unwrap_or_default();
        groups.entry(rel).or_default().push(f);
    }
    groups.into_iter().collect()
}

fn walk(root: &Path, out: &mut Vec<ModuleFile>, bad: &mut Vec<PathBuf>) {
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            bad.push(dir);
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.starts_with('$') {
                continue;
            }
            let Ok(t) = e.file_type() else { continue };
            if t.is_dir() {
                stack.push(e.path());
            } else if t.is_file()
                && let Ok(md) = e.metadata()
            {
                let mtime = md
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                out.push(ModuleFile { path: e.path(), size: md.len(), mtime, hashes: None });
            }
        }
    }
}

/// What the module says while it looks at the files: each answer moves the scan, and a file it has no answer for is a
/// problem of the scan.
struct Notes<'a> {
    r: &'a Runner,
    module: &'a str,
    left: &'a Mutex<Vec<PathBuf>>,
}

impl ScanNotes for Notes<'_> {
    fn answered(&self) {
        self.r.ctl().moved();
    }

    fn left(&self, file: &Path, why: &str) {
        let what = format!("{} couldn't say what this file is, so it was left as it was: {why}", self.module);
        self.r.problem(&file.to_string_lossy(), &what);
        self.left.lock().unwrap_or_else(PoisonError::into_inner).push(file.to_owned());
    }
}

/// Tells the modules that the scan ended, however it did.
struct Ends(Arc<dyn ScanModules>, i64);

impl Drop for Ends {
    fn drop(&mut self) {
        self.0.ended(self.1);
    }
}

pub(crate) async fn scan(r: &mut Runner, m: &ModuleInfo) -> R<()> {
    let Some(modules) = r.inner.cfg.modules.clone() else { return Ok(()) };
    let _ends = Ends(Arc::clone(&modules), r.library);
    let left = Mutex::new(Vec::new());
    let mut files = Vec::new();
    for root in r.roots.clone() {
        r.point().await?;
        let p = root.clone();
        let (found, bad) = r
            .blocking(move || {
                let mut out = Vec::new();
                let mut bad = Vec::new();
                let empty = std::fs::read_dir(&p).map(|mut d| d.next().is_none()).unwrap_or(true);
                if !empty {
                    walk(&p, &mut out, &mut bad);
                }
                ((!empty).then_some(out), bad)
            })
            .await?;
        match found {
            None => {
                r.problem(
                    &root.to_string_lossy(),
                    "This folder is empty or can't be reached, so what it held is being kept for now. If it's on a drive or a share, check that it's connected.",
                );
                r.offline.push(root);
            }
            Some(f) => {
                files.extend(f);
                r.offline.extend(bad);
            }
        }
    }
    let library = r.library;
    let said = |e: String| Error::invalid("module", format!("{} couldn't say what the files are: {e}", m.name));
    // The module's own call for each folder when it takes folders, else the files in batches as they were found.
    let calls: Vec<(String, Vec<ModuleFile>)> = if m.batch {
        by_folder(files, &r.roots)
            .into_iter()
            .flat_map(|(folder, fs)| {
                fs.chunks(super::modules::MAX_FOLDER_BATCH).map(|c| (folder.clone(), c.to_vec())).collect::<Vec<_>>()
            })
            .collect()
    } else {
        files.chunks(BATCH).map(|c| (String::new(), c.to_vec())).collect()
    };
    for (folder, mut batch) in calls {
        r.point().await?;
        // Only what is sent is read: and only for what the manifest asks.
        if !m.hashes.is_empty() {
            for f in &mut batch {
                r.point().await?;
                f.hashes = r.inner.library.file_hashes(&f.path, f.size, f.mtime, &m.hashes).await?;
            }
        }
        let n = batch.len() as u64;
        let notes = Notes { r, module: &m.name, left: &left };
        Box::pin(r.raced(modules.identify(&m.id, library, &folder, batch, false, &notes))).await?.map_err(said)?;
        r.done += n;
        r.progress(|_| {});
    }
    let notes = Notes { r, module: &m.name, left: &left };
    let items = Box::pin(r.raced(modules.identify(&m.id, library, "", Vec::new(), true, &notes))).await?;
    let items = items.map_err(said)?;
    let left = left.into_inner().unwrap_or_else(PoisonError::into_inner);
    r.found += items.len() as u64;
    let items = {
        let roots = r.roots.clone();
        Box::pin(r.blocking(move || super::modules::apply_claims(items, &roots))).await?
    };
    let (roots, run, module) = (r.roots.clone(), r.run, m.id.clone());
    let refused = r
        .write(move |tx| {
            let at = crate::now();
            let mut refused = 0u64;
            let mut by_path = std::collections::HashMap::new();
            let mut versions = Vec::new();
            for it in items {
                let ok = !it.files.is_empty()
                    && it.files.len() <= 64
                    && !it.kind.is_empty()
                    && it.files.iter().all(|f| f.is_absolute() && roots.iter().any(|r| f.starts_with(r) && f != r));
                if !ok {
                    refused += 1;
                    continue;
                }
                let first = &it.files[0];
                let title = if it.title.trim().is_empty() {
                    first.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
                } else {
                    it.title.clone()
                };
                let mut d = Draft::new("video", first.to_string_lossy(), title);
                if !it.sort_title.is_empty() {
                    d.sort_title = it.sort_title.clone();
                }
                d.year = it.year.filter(|y| *y > 0 && *y < 3000).map(i64::from);
                d.describe = true;
                let art = art_pics(first, &it.artwork);
                d.pictures = Some(art);
                d.extra.insert("moduleKind".into(), json!(it.kind));
                d.extra.insert("container".into(), json!(it.container.to_lowercase()));
                d.extra.insert("facets".into(), json!(it.facets));
                d.files = it
                    .files
                    .iter()
                    .enumerate()
                    .map(|(n, p)| {
                        let size = if n == 0 { it.size } else { std::fs::metadata(p).map_or(0, |m| m.len()) };
                        let mtime_ns = if n == 0 { it.mtime * 1_000_000_000 } else { 0 };
                        Cand { path: p.clone(), size, mtime_ns, file_id: None, class: FileClass::Other, folder: None }
                            .file_row(None)
                    })
                    .collect();
                let saved = store::save(tx, library, &d, &run, at)?;
                tx.execute("UPDATE items SET identified_by = ?2 WHERE id = ?1", params![saved.id, module])?;
                by_path.insert(first.clone(), saved.id);
                if let Some(of) = &it.version_of {
                    versions.push((saved.id, of.clone(), it.version_label.clone()));
                }
            }
            // A file the module had no answer for is still there, and so is the item it belongs to, as it was.
            for path in left {
                tx.execute(
                    "UPDATE media_files SET seen = ?1 WHERE missing = 0 AND item_id IN (
                       SELECT m.item_id FROM media_files m JOIN items i ON i.id = m.item_id
                       WHERE m.path = ?2 AND i.library_id = ?3)",
                    params![run.token, path.to_string_lossy(), library],
                )?;
            }
            // Versions: what the module says now replaces what it said before.
            tx.execute(
                "DELETE FROM item_links WHERE link = 'version' AND item_id IN (SELECT id FROM items WHERE library_id = ?1)",
                [library],
            )?;
            for (id, of, label) in versions {
                let Some(main) = by_path.get(&of).copied().filter(|main| *main != id) else { continue };
                let label: String = label.trim().chars().take(80).collect();
                tx.execute(
                    "INSERT INTO item_links (item_id, link, main_id, label, created_at) VALUES (?1, 'version', ?2, ?3, ?4)
                     ON CONFLICT (item_id) DO UPDATE SET link = 'version', main_id = excluded.main_id, extra_type = '', label = excluded.label",
                    params![id, main, label, at],
                )?;
            }
            Ok::<_, Error>(refused)
        })
        .await?;
    if refused > 0 {
        r.problem(
            "",
            &format!("{} named items that aren't files in this library's folders, so they were left out.", m.name),
        );
    }
    Ok(())
}
