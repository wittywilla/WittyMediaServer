// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the modules that are on add to menus, titles, libraries and the player, as their manifests declare it.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, PoisonError},
};

use witty_manifest::Contribution;

use crate::{Modules, Running};

/// What picking an entry does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryRuns {
    /// Opens a view of the module.
    View(String),
    /// Opens a page.
    Page(String),
    /// Runs a command of the module's screens files.
    Command(String),
}

/// One entry a module adds.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The module.
    pub module: String,
    /// The entry's own id.
    pub id: String,
    /// What it says, in the language asked for when the module has it.
    pub label: String,
    /// Its icon, or "".
    pub icon: String,
    /// Only an administrator gets it.
    pub admin: bool,
    /// What it does.
    pub run: EntryRuns,
    /// The menu it is in (menus only).
    pub menu: String,
    /// item or library (actions only).
    pub on: String,
    /// bar or menu (player controls only).
    pub place: String,
    /// The kinds of title it is for; empty for any.
    pub media_kinds: Vec<String>,
    /// The kinds of library it is for; empty for any.
    pub library_kinds: Vec<String>,
    /// A question asked before it runs, or "".
    pub confirm: String,
}

/// Everything the modules add.
#[derive(Debug, Clone, Default)]
pub struct Entries {
    /// `extends.menus`.
    pub menus: Vec<Entry>,
    /// `extends.actions`.
    pub actions: Vec<Entry>,
    /// `extends.playerControls`.
    pub player_controls: Vec<Entry>,
}

/// A module's words in `language` (`<locales>/<language>.json`, English to the translation), or of the language
/// without its region; empty when it has neither.
fn words(dir: &Path, locales: &str, language: &str) -> BTreeMap<String, String> {
    if locales.is_empty() || !language.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return BTreeMap::new();
    }
    let base = language.split('-').next().unwrap_or_default();
    [language, base]
        .into_iter()
        .filter(|l| !l.is_empty())
        .find_map(|l| {
            let text = std::fs::read_to_string(dir.join(locales).join(format!("{l}.json"))).ok()?;
            serde_json::from_str::<BTreeMap<String, String>>(&text).ok()
        })
        .unwrap_or_default()
}

impl Modules {
    /// What every module that is on adds, in the order the modules were installed, with labels in `language`, for
    /// someone with these modules' parental switches off (none: all of it).
    pub async fn entries(&self, language: &str, off: &[String]) -> Result<Entries, crate::Error> {
        let order = self.0.db.read(|c| {
            let mut q = c.prepare_cached("SELECT id FROM modules WHERE enabled = 1 ORDER BY installed_at, id")?;
            let ids = q.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
            Ok::<_, crate::Error>(ids)
        });
        let order = order.await?;
        // The commands each module's screens files give its operations.
        let mut commands: BTreeMap<(String, String), String> = BTreeMap::new();
        for brought in self.brought(off) {
            for ui in &brought.screens {
                for c in ui.commands.iter().filter(|c| !c.call.is_empty()) {
                    commands.entry((brought.module.clone(), c.call.clone())).or_insert_with(|| c.op.clone());
                }
            }
        }
        let on: Vec<(String, Arc<Running>)> = {
            let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
            order.into_iter().filter_map(|id| running.get(&id).cloned().map(|m| (id, m))).collect()
        };
        let mut all = Entries::default();
        for (module, m) in on {
            let manifest = &m.guards.manifest_for(&m.manifest, off);
            let e = &manifest.extends;
            if e.menus.is_empty() && e.actions.is_empty() && e.player_controls.is_empty() {
                continue;
            }
            let words = words(&m.dir, &manifest.locales, language);
            let said = |text: &str| words.get(text).cloned().unwrap_or_else(|| text.to_owned());
            let entry = |c: &Contribution| {
                let run = if let Some(view) = c.run.view.as_ref().filter(|v| manifest.views.contains_key(*v)) {
                    EntryRuns::View(view.clone())
                } else if let Some(page) = &c.run.page {
                    EntryRuns::Page(page.clone())
                } else {
                    EntryRuns::Command(commands.get(&(module.clone(), c.run.call.clone()?))?.clone())
                };
                Some(Entry {
                    module: module.clone(),
                    id: c.id.clone(),
                    label: said(&c.label),
                    icon: c.icon.clone(),
                    admin: c.admin,
                    run,
                    menu: c.menu.clone(),
                    on: c.on.clone(),
                    place: c.place.clone(),
                    media_kinds: c.media_kinds.clone(),
                    library_kinds: c.library_kinds.clone(),
                    confirm: if c.confirm.is_empty() { String::new() } else { said(&c.confirm) },
                })
            };
            all.menus.extend(e.menus.iter().filter_map(&entry));
            all.actions.extend(e.actions.iter().filter_map(&entry));
            all.player_controls.extend(e.player_controls.iter().filter_map(&entry));
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn words_come_from_the_language_or_its_base() {
        let dir = tempfile::tempdir().expect("a folder");
        std::fs::create_dir(dir.path().join("lang")).expect("a folder");
        std::fs::write(dir.path().join("lang/de.json"), r#"{"Settings":"Einstellungen"}"#).expect("a file");
        assert_eq!(words(dir.path(), "lang", "de-AT").get("Settings").map(String::as_str), Some("Einstellungen"));
        assert!(words(dir.path(), "lang", "fr").is_empty());
        assert!(words(dir.path(), "lang", "../de").is_empty());
    }
}
