// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Before you update the server: which modules the new version would turn off until they are updated.
//!
//! The admin sees this before updating. It is the one place an admin learns of a missing module before it is too
//! late. The module host (a later crate) says which modules are affected; this crate words it.

use serde::Serialize;

use crate::version::{Version, valid};

/// One module the next server turns off until it is updated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateImpact {
    /// The module's id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The version in use now.
    pub from: String,
    /// The newest version made for the next server, when one is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    /// A version made for the next server is ready.
    pub ready: bool,
    /// For one line in a list: "WittyPlay 0.7.20 to 0.8.0", or "WittyTuner 0.5.1: not ready yet".
    pub line: String,
}

/// What the module host knows, without going online.
pub trait ModuleHost: Send + Sync {
    /// The modules in use that a server of version `next` would turn off. `to` is the newest known version made for
    /// that server that isn't withdrawn, when there is one. The host leaves `ready` and `line` to this crate.
    fn modules_turned_off_by(&self, next: &str) -> Vec<(String, String, String, Option<String>)>;
}

/// The "Before you update" list, in the words people see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BeforeUpdate {
    /// The version about to be installed.
    pub next: String,
    /// A heading.
    pub title: String,
    /// What it means.
    pub message: String,
    /// The modules, those with an update ready first.
    pub modules: Vec<UpdateImpact>,
    /// Every one has a version made for the next server.
    pub all_ready: bool,
    /// The main button's words.
    pub button: String,
    /// The other button's words.
    pub not_now: String,
}

/// The series of a version, such as `0.10.x`.
fn series(version: &str) -> String {
    Version::parse(version).map_or_else(|| version.to_owned(), |v| format!("{}.{}.x", v.minor().0, v.minor().1))
}

/// Lists the modules a server of version `next` would turn off. `None` when there are none, or `next` can't be read.
/// Each tuple the host gives is (id, name, version in use, newest version for `next`).
pub fn before_update(host: &dyn ModuleHost, next: &str) -> Option<BeforeUpdate> {
    if !valid(next) {
        return None;
    }
    let mut modules: Vec<UpdateImpact> = host
        .modules_turned_off_by(next)
        .into_iter()
        .map(|(id, name, from, to)| {
            let ready = to.is_some();
            let line = match &to {
                Some(to) => format!("{name} {from} \u{2192} {to}"),
                None => format!("{name} {from}: not ready yet"),
            };
            UpdateImpact { id, name, from, to, ready, line }
        })
        .collect();
    if modules.is_empty() {
        return None;
    }
    modules.sort_by_key(|m| !m.ready);
    let all_ready = modules.iter().all(|m| m.ready);
    let (message, button) = if all_ready {
        (
            "These modules will be turned off until they're updated. Updates for all of them are ready, and you'll be asked to install them as soon as the server has restarted:".to_owned(),
            "Update everything",
        )
    } else {
        (
            format!(
                "These modules will be turned off until they're updated. Some have no version for WittyMediaServer {} yet: they stay off, with nothing they saved lost, until there is one.",
                series(next)
            ),
            "Update anyway",
        )
    };
    Some(BeforeUpdate {
        next: next.to_owned(),
        title: "Before you update".into(),
        message,
        modules,
        all_ready,
        button: button.into(),
        not_now: "Not now".into(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Host(Vec<(String, String, String, Option<String>)>);
    impl ModuleHost for Host {
        fn modules_turned_off_by(&self, _next: &str) -> Vec<(String, String, String, Option<String>)> {
            self.0.clone()
        }
    }

    fn m(id: &str, to: Option<&str>) -> (String, String, String, Option<String>) {
        (id.into(), id.to_uppercase(), "0.7.20".into(), to.map(str::to_owned))
    }

    #[test]
    fn nothing_to_say_when_no_module_is_affected_or_the_version_is_unreadable() {
        assert!(before_update(&Host(vec![]), "0.10.0").is_none());
        assert!(before_update(&Host(vec![m("a", None)]), "dev").is_none());
    }

    #[test]
    fn ready_ones_come_first_and_a_missing_one_changes_the_words() {
        let host = Host(vec![m("late", None), m("ready", Some("0.8.0"))]);
        let b = before_update(&host, "0.10.0-alpha").expect("list");
        assert_eq!(b.modules[0].id, "ready");
        assert!(b.modules[0].line.ends_with("0.8.0") && b.modules[1].line.ends_with("not ready yet"));
        assert!(!b.all_ready && b.button == "Update anyway" && b.message.contains("0.10.x"));
        let all = before_update(&Host(vec![m("ready", Some("0.8.0"))]), "0.10.0").expect("list");
        assert!(all.all_ready && all.button == "Update everything");
    }
}
