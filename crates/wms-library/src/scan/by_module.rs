// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A library of a kind a module scans: the server walks the folders and keeps the items, the module says what the
//! files are (LIB-001).

use std::path::{Path, PathBuf};

use serde_json::json;
use wms_db::rusqlite::params;
use wms_scan::names::kinds::FileClass;

use super::index::Cand;
use super::job::{R, Runner};
use super::modules::{ModuleFile, ModuleInfo};
use super::store::{self, Draft};
use crate::Error;

const BATCH: usize = 256;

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
                out.push(ModuleFile { path: e.path(), size: md.len(), mtime });
            }
        }
    }
}

pub(crate) async fn scan(r: &mut Runner, m: &ModuleInfo) -> R<()> {
    let Some(modules) = r.inner.cfg.modules.clone() else { return Ok(()) };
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
    for batch in files.chunks(BATCH) {
        r.point().await?;
        Box::pin(r.raced(modules.identify(&m.id, library, batch.to_vec(), false))).await?.map_err(said)?;
        r.done += batch.len() as u64;
    }
    let items = Box::pin(r.raced(modules.identify(&m.id, library, Vec::new(), true))).await?.map_err(said)?;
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
