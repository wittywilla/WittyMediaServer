// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Writing the metadata folder from what the library stores (LIB-066): one file per title, in a folder per library, with a
//! show's episodes in the show's folder. An export never writes over a file someone has edited and not applied: that
//! file is kept, and counted.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use super::doc::{self, Target};
use super::folder::{self, README, State};
use super::plan::TitleState;
use crate::sidecars::{Problem, clean};

/// One title to write.
#[derive(Debug, Clone)]
pub struct ExportTitle {
    /// The title as the library holds it.
    pub state: TitleState,
    /// The folder of its library is named after the library.
    pub library_name: String,
    /// A show's name and number, for an episode (or the show itself): its files go in the show's folder.
    pub show: Option<(String, i64)>,
    /// What goes in front of an episode's name, such as "S01E02 ".
    pub prefix: String,
}

/// What an export did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExportResult {
    /// Titles in the library.
    pub total: usize,
    /// Files written, new or brought up to date.
    pub written: usize,
    /// Files someone edited and hasn't applied, so left as they are.
    pub kept: usize,
    /// Files already as they should be.
    pub unchanged: usize,
    /// What went wrong.
    pub problems: Vec<Problem>,
}

/// Where a title's file goes, from the folder.
pub fn rel_path(t: &ExportTitle) -> String {
    let lib = clean::safe_name(&t.library_name);
    let st = &t.state;
    let target = st.target.unwrap_or(Target::Item);
    match (&t.show, target) {
        (Some((name, id)), Target::Show) => format!("{lib}/{}/show.json", folder::folder_name_for(name, *id)),
        (Some((name, id)), Target::Item) => format!(
            "{lib}/{}/{}",
            folder::folder_name_for(name, *id),
            folder::file_name_for(&format!("{}{}", t.prefix, st.name), Target::Item, st.id)
        ),
        (None, _) => format!("{lib}/{}", folder::file_name_for(&format!("{}{}", t.prefix, st.name), target, st.id)),
    }
}

/// What a file of the folder says for a title: its controls first, then its fields in the order of [`doc::field_names`],
/// then the locks and the match. A field the title lacks isn't there; a picture of the server's own isn't either, since a
/// file can only name one from the internet or beside it.
pub fn content(t: &TitleState) -> String {
    let mut out: Vec<(String, Value)> = vec![
        ("wittyMetadata".into(), Value::from(doc::FORMAT)),
        ("target".into(), Value::from(t.target.unwrap_or(Target::Item).as_str())),
        ("id".into(), Value::from(t.id)),
        ("path".into(), Value::from(t.path.replace('\\', "/").rsplit('/').next().unwrap_or("").to_owned())),
    ];
    for f in doc::field_names() {
        let Some(stored) = t.fields.get(f) else { continue };
        if let Some(v) = doc::value_for(f, stored) {
            out.push((f.into(), v));
        }
    }
    let mut locked: Vec<&String> = t.locks.iter().filter(|f| t.fields.contains_key(*f)).collect();
    locked.sort();
    out.push(("locked".into(), Value::from(locked.into_iter().cloned().collect::<Vec<_>>())));
    out.push(("provider".into(), Value::from(t.provider.clone())));
    out.push(("providerId".into(), Value::from(t.provider_id.clone())));
    folder::encode(&out)
}

/// Writes the folder. Files someone has edited and not applied (they don't match what was last written or applied) are
/// kept. The README is written once. The record is brought up to date.
pub fn export(dir: &Path, titles: &[ExportTitle], should_stop: &dyn Fn() -> bool) -> std::io::Result<ExportResult> {
    let mut res = ExportResult { total: titles.len(), ..ExportResult::default() };
    let mut state: State = folder::load_state(dir);
    if !dir.join("README.txt").exists() {
        folder::write_atomic(dir, "README.txt", README.as_bytes())?;
    }
    let mut used = BTreeSet::new();
    for t in titles {
        if should_stop() {
            break;
        }
        let rel = rel_path(t);
        if !used.insert(rel.clone()) {
            res.problems.push(Problem::error(&rel, 0, "", "Two titles would have the same file"));
            continue;
        }
        let body = content(&t.state);
        let want = folder::hash_of(body.as_bytes());
        match folder::read_plain(&dir.join(&rel), doc::MAX_JSON.max(doc::MAX_NFO)) {
            Ok(have) => {
                let h = folder::hash_of(&have);
                if h == want {
                    state.insert(rel, h);
                    res.unchanged += 1;
                    continue;
                }
                if state.get(&rel) != Some(&h) {
                    res.kept += 1; // someone's edit, not applied yet
                    continue;
                }
            }
            Err(_) if !dir.join(&rel).exists() => {}
            Err(msg) => {
                res.problems.push(Problem::error(&rel, 0, "", format!("This file can't be replaced: {msg}")));
                continue;
            }
        }
        match folder::write_atomic(dir, &rel, body.as_bytes()) {
            Ok(()) => {
                state.insert(rel, want);
                res.written += 1;
            }
            Err(e) => res.problems.push(Problem::error(&rel, 0, "", format!("This file can't be written: {e}"))),
        }
    }
    folder::save_state(dir, &state)?;
    Ok(res)
}
