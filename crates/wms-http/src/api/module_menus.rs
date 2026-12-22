// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules add to the app's menus, to titles and libraries, and to the player, for whoever asks.

use witty_client_api::types::*;
use wms_api::{Outcome, Problem, server::ModuleMenusApi};
use wms_modules::{Entries, Entry, EntryRuns};
use wms_screens::{kept_from_channels, kept_from_module, kept_from_views};

use super::modules::trouble;
use crate::{App, Caller};

/// Whether an entry goes to this person: `administrators` is one only they get, `kept` that their limits keep them
/// from its module.
fn goes_to(administrator: bool, administrators: bool, kept: bool) -> bool {
    !kept && (administrator || !administrators)
}

fn run(runs: EntryRuns) -> ModuleEntryRun {
    let (view, page, command) = match runs {
        EntryRuns::View(v) => (Some(v), None, None),
        EntryRuns::Page(p) => (None, Some(p), None),
        EntryRuns::Command(c) => (None, None, Some(c)),
    };
    ModuleEntryRun { view, page, command }
}

fn some(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

/// One of the contract's words, from the manifest's.
fn word<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(text.into())).ok()
}

impl App {
    /// What modules add, as this person gets it. Nothing when modules aren't running.
    async fn module_entries(&self, caller: &Caller) -> Result<Entries, Problem> {
        let viewer = caller.viewer()?.clone();
        let Some(modules) = self.modules.as_ref() else { return Ok(Entries::default()) };
        let language = wms_words::chosen(self.core.ui_language(), caller.languages.as_deref().unwrap_or_default());
        let off: Vec<String> = viewer.limits.modules_off.iter().cloned().collect();
        let mut all = modules.entries(language, &off).await.map_err(trouble)?;
        let admin = viewer.is_admin();
        let may = |e: &Entry, administrators: bool| {
            let of_module = |c: Vec<String>| match e.run {
                EntryRuns::View(_) => kept_from_views(&viewer, &c),
                _ => kept_from_module(&viewer, &c),
            };
            let kept = kept_from_channels(&viewer, &e.module) || modules.categories(&e.module).is_some_and(of_module);
            goes_to(admin, administrators, kept)
        };
        all.menus.retain(|e| may(e, e.admin || e.menu == "admin"));
        all.actions.retain(|e| may(e, e.admin));
        all.player_controls.retain(|e| may(e, e.admin));
        Ok(all)
    }
}

impl ModuleMenusApi for App {
    async fn list_module_menus(&self, caller: Caller) -> Outcome<ModuleMenuList> {
        let all = self.module_entries(&caller).await?;
        let menus = all
            .menus
            .into_iter()
            .filter_map(|e| {
                Some(ModuleMenu {
                    menu: word(&e.menu)?,
                    admin: e.admin || e.menu == "admin",
                    module: e.module,
                    id: e.id,
                    label: e.label,
                    icon: some(e.icon),
                    run: run(e.run),
                })
            })
            .collect();
        Ok(ModuleMenuList { menus }.into())
    }

    async fn list_module_actions(&self, caller: Caller) -> Outcome<ModuleActionList> {
        let all = self.module_entries(&caller).await?;
        let actions = all
            .actions
            .into_iter()
            .filter_map(|e| {
                Some(ModuleAction {
                    on: word(&e.on)?,
                    module: e.module,
                    id: e.id,
                    label: e.label,
                    icon: some(e.icon),
                    admin: e.admin,
                    media_kinds: e.media_kinds,
                    library_kinds: e.library_kinds,
                    confirm: some(e.confirm),
                    run: run(e.run),
                })
            })
            .collect();
        let player_controls = all
            .player_controls
            .into_iter()
            .filter_map(|e| {
                Some(ModulePlayerControl {
                    place: word(&e.place)?,
                    module: e.module,
                    id: e.id,
                    label: e.label,
                    icon: some(e.icon),
                    admin: e.admin,
                    media_kinds: e.media_kinds,
                    run: run(e.run),
                })
            })
            .collect();
        Ok(ModuleActionList { actions, player_controls }.into())
    }
}

#[cfg(test)]
mod tests {
    use super::goes_to;

    #[test]
    fn an_admin_entry_is_for_administrators_alone() {
        assert!(goes_to(true, true, false));
        assert!(!goes_to(false, true, false));
        assert!(goes_to(false, false, false));
    }

    #[test]
    fn a_module_the_limits_hide_gives_nothing() {
        assert!(!goes_to(false, false, true));
        assert!(!goes_to(true, true, true));
    }
}
