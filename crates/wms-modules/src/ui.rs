// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules bring to the apps' pages: their screens files, the data sources and commands they answer, and the
//! steps they add to setting the server up.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, atomic::Ordering};

use serde_json::{Value, json};
use witty_api::{
    Problem,
    host::events::SETTINGS_CHANGED,
    module::{CommandRequest, ModuleClient, Person, SourceRequest},
};
use witty_hostkit::routes::Routes;
use witty_manifest::{Contribution, Manifest};
use witty_screens as ws;

use crate::{Error, Modules, ROUTE_TIME, Running, asked, data};

/// The most items one call asks a module's data source for, as the Module API says.
const MOST_ITEMS: usize = 200;
/// The most calls one question to a data source may take.
const MOST_CALLS: usize = 50;

/// A button a module adds to the page of every title it is for (`extends.actions` with `on: item`).
#[derive(Debug, Clone, Default)]
pub struct ItemOffer {
    /// Its id, the module's and its own: `discs.settings`.
    pub id: String,
    /// What it says.
    pub label: String,
    /// Only an administrator gets it.
    pub admin: bool,
    /// The kinds of title it is for; empty for any.
    pub media_kinds: Vec<String>,
    /// The kinds of library it is for; empty for any.
    pub library_kinds: Vec<String>,
    /// What it does, before it is told which title.
    pub action: ws::Action,
}

/// What a module that is on brings to the pages.
#[derive(Debug, Clone, Default)]
pub struct Brought {
    /// The module's id.
    pub module: String,
    /// Its screens files.
    pub screens: Vec<ws::ModuleUi>,
    /// The views its manifest declares: each one's name and title.
    pub views: Vec<(String, String)>,
    /// What it adds to titles' pages.
    pub actions: Vec<ItemOffer>,
}

/// A page of what a module's data source answered.
#[derive(Debug, Clone, Default)]
pub struct Found {
    /// The items, as the module sent them.
    pub items: Vec<Value>,
    /// Whether there are more after these.
    pub more: bool,
    /// How many there are in all, when the module says.
    pub total: Option<i64>,
    /// How the person has chosen to see them, over the section's own props.
    pub options: BTreeMap<String, Value>,
}

/// Who asks a module for something from a page, and in what language.
#[derive(Debug, Clone)]
pub struct Asker {
    /// The person.
    pub person: Person,
    /// Their app session.
    pub session: i64,
    /// Their app's language, a BCP 47 tag; "" when it didn't say.
    pub locale: String,
}

/// What a module's manifest adds to titles' pages. `commands` gives the command that calls an operation.
fn item_offers(id: &str, m: &Manifest, commands: &BTreeMap<String, String>) -> Vec<ItemOffer> {
    let action = |a: &Contribution| {
        let run = &a.run;
        let view = run.view.as_ref().filter(|v| m.views.contains_key(*v));
        let mut action = if let Some(view) = view {
            ws::Action::navigate(format!("/views/{id}/{view}"))
        } else if let Some(page) = &run.page {
            ws::Action::navigate(format!("/page/{page}"))
        } else {
            ws::Action::command(commands.get(run.call.as_ref()?)?, "")
        };
        action.confirm.clone_from(&a.confirm);
        Some(action)
    };
    let offer = |a: &Contribution| {
        let Some(action) = action(a) else {
            tracing::warn!(module = id, action = a.id, "an item action runs a view or a command that isn't there");
            return None;
        };
        Some(ItemOffer {
            id: format!("{id}.{}", a.id),
            label: a.label.clone(),
            admin: a.admin,
            media_kinds: a.media_kinds.clone(),
            library_kinds: a.library_kinds.clone(),
            action,
        })
    };
    m.extends.actions.iter().filter(|a| a.on == "item").filter_map(offer).collect()
}

/// A module's screens files, with each command that names one of its operations given that operation's address, and the
/// commands by the operation they call.
fn screens(id: &str, m: &Running) -> (Vec<ws::ModuleUi>, BTreeMap<String, String>) {
    let mut files = m.manifest.ui.documents.clone();
    if files.is_empty() && m.dir.join(ws::MODULE_FILE).is_file() {
        files.push(ws::MODULE_FILE.into());
    }
    let operation = |name: &str| {
        let op = m.routes.as_ref().map(Routes::all)?.iter().find(|o| o.id == name)?;
        Some((op.method.clone(), op.path.clone()))
    };
    let mut commands = BTreeMap::new();
    let mut read = |file: &String| -> Result<ws::ModuleUi, String> {
        let text = std::fs::read_to_string(m.dir.join(file)).map_err(|e| e.to_string())?;
        let mut ui: ws::ModuleUi = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if ui.module != id {
            return Err(format!("it is for the module {:?}", ui.module));
        }
        if ui.sdui != ws::VERSION {
            return Err(format!("it is written for SDUI {}, and this server has {}", ui.sdui, ws::VERSION));
        }
        for c in ui.commands.iter().filter(|c| !c.call.is_empty()) {
            commands.entry(c.call.clone()).or_insert_with(|| c.op.clone());
        }
        for at in ui.resolve(operation) {
            tracing::warn!(module = id, file, command = ui.commands[at].op, "a command names an operation that isn't");
        }
        Ok(ui)
    };
    let uis = files
        .iter()
        .filter_map(|file| {
            read(file)
                .inspect_err(|error| tracing::warn!(module = id, file, error, "a module's screens can't be used"))
                .ok()
        })
        .collect();
    (uis, commands)
}

fn off(id: &str) -> Problem {
    Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"))
}

fn wrong(what: &str, e: &impl std::fmt::Display) -> Problem {
    Problem::new(502, "WM3005", "The module's answer is wrong", format!("{what}: {e}"))
}

impl Modules {
    /// A number that changes whenever a module starts or stops, so what was made from what they bring can be kept
    /// until then.
    pub fn generation(&self) -> u64 {
        self.0.generation.load(Ordering::Acquire)
    }

    /// What every module that is on brings to the pages. It reads their packages, so it belongs on a blocking thread.
    pub fn brought(&self) -> Vec<Brought> {
        let on: Vec<(String, Arc<Running>)> = {
            let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
            running.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        };
        on.into_iter()
            .map(|(id, m)| {
                let (screens, commands) = screens(&id, &m);
                Brought {
                    screens,
                    views: m.manifest.views.iter().map(|(name, v)| (name.clone(), v.title.clone())).collect(),
                    actions: item_offers(&id, &m.manifest, &commands),
                    module: id,
                }
            })
            .collect()
    }

    fn on(&self, id: &str) -> Result<Arc<Running>, Problem> {
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
        running.get(id).cloned().ok_or_else(|| off(id))
    }

    /// `limit` items of a module's data source after the first `offset`, for the person asking.
    ///
    /// A module's cursors are its own, so what lies before `offset` is asked for and passed over.
    pub async fn source(
        &self,
        id: &str,
        source: &str,
        who: &Asker,
        params: BTreeMap<String, Value>,
        (offset, limit): (usize, usize),
    ) -> Result<Found, Problem> {
        let m = self.on(id)?;
        let main = m.manifest.main().unwrap_or("main").to_owned();
        let p = m.processes.get(&main).ok_or_else(|| off(id))?;
        let l = p.acquire().await?;
        let mut asked = asked(&self.0, id, &m, Some(who.person.clone()), Some(who.session), &main, ROUTE_TIME);
        if !who.locale.is_empty() {
            asked.context.locale = Some(who.locale.clone());
        }
        let client = ModuleClient(l.client(&asked)?.0.within(ROUTE_TIME));
        let (mut found, mut seen, mut cursor) = (Found::default(), 0, None);
        let end = offset.saturating_add(limit);
        for _ in 0..MOST_CALLS {
            let most = (end - seen).clamp(1, MOST_ITEMS);
            let body = SourceRequest {
                params: params.clone(),
                cursor: cursor.take(),
                limit: Some(i64::try_from(most).unwrap_or(i64::MAX)),
            };
            let answer = client.ui_source(source, &body).await?;
            found.total = answer.total.or(found.total);
            found.options.extend(answer.options);
            for item in answer.items {
                if (offset..end).contains(&seen) {
                    found.items.push(Value::Object(item.into_iter().collect()));
                }
                seen += 1;
            }
            cursor = answer.next.filter(|n| !n.is_empty());
            if cursor.is_none() || seen >= end {
                break;
            }
        }
        found.more = cursor.is_some() || seen > end;
        Ok(found)
    }

    /// Runs a command of a module's, without its `<module>:`, for the person who pressed the button.
    pub async fn command(
        &self,
        id: &str,
        command: &str,
        who: &Asker,
        body: &CommandRequest,
    ) -> Result<ws::Answer, Problem> {
        let m = self.on(id)?;
        let main = m.manifest.main().unwrap_or("main").to_owned();
        let p = m.processes.get(&main).ok_or_else(|| off(id))?;
        let l = p.acquire().await?;
        let mut asked = asked(&self.0, id, &m, Some(who.person.clone()), Some(who.session), &main, ROUTE_TIME);
        if !who.locale.is_empty() {
            asked.context.locale = Some(who.locale.clone());
        }
        let answer = ModuleClient(l.client(&asked)?.0.within(ROUTE_TIME)).ui_command(command, body).await?;
        serde_json::from_value(Value::Object(answer.into_iter().collect()))
            .map_err(|e| wrong(&format!("the command {command:?}"), &e))
    }

    /// Changes what a person set for themselves in a module. A null takes a value away, so its default applies again.
    /// The module hears which changed.
    pub async fn set_person_settings(
        &self,
        id: &str,
        account: i64,
        values: BTreeMap<String, Value>,
    ) -> Result<(), Error> {
        let m = self.on(id).map_err(|_| Error::NotFound(id.into()))?;
        let keys: Vec<String> = values.keys().cloned().collect();
        let (module, schema) = (id.to_owned(), m.settings.clone());
        let write = move |tx: &rusqlite::Transaction<'_>| {
            data::set_person_settings(tx, &module, schema.as_deref(), account, &values)
        };
        self.0.db.write(write).await.map_err(|f| match f {
            data::Failed::Db(e) => e,
            data::Failed::Said(p) => Error::Invalid(p.detail),
        })?;
        if !keys.is_empty() {
            self.0.tell(id, SETTINGS_CHANGED, json!({ "keys": keys }));
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_module_adds_what_its_manifest_says_to_titles_pages() {
        let m: Manifest = serde_json::from_value(json!({
            "id": "discs",
            "views": {"names": {"root": "views/names", "title": "Names", "display": "dialog"}},
            "extends": {"actions": [
                {"id": "names", "on": "item", "label": "Name the scenes", "admin": true, "mediaKinds": ["dvd-iso"],
                    "run": {"view": "names"}},
                {"id": "gone", "on": "item", "label": "Gone", "run": {"view": "not-there"}},
                {"id": "forget", "on": "item", "label": "Forget", "confirm": "Forget it?", "run": {"call": "forgetDisc"}},
                {"id": "nothing", "on": "item", "label": "Nothing", "run": {"call": "noCommandCallsIt"}},
                {"id": "about", "on": "item", "label": "About", "libraryKinds": ["discs"], "run": {"page": "discs-about"}},
                {"id": "all", "on": "library", "label": "All of them", "run": {"page": "discs-all"}}]}
        }))
        .unwrap();
        let commands = BTreeMap::from([("forgetDisc".to_owned(), "discs:forget".to_owned())]);
        let offers = item_offers("discs", &m, &commands);
        let said: Vec<_> = offers.iter().map(|o| (o.id.as_str(), o.action.to.as_str(), o.action.op.as_str())).collect();
        assert_eq!(
            said,
            [
                ("discs.names", "/views/discs/names", ""),
                ("discs.forget", "", "discs:forget"),
                ("discs.about", "/page/discs-about", "")
            ]
        );
        assert!(offers[0].admin && offers[0].media_kinds == ["dvd-iso"] && offers[2].library_kinds == ["discs"]);
        assert_eq!(offers[1].action.confirm, "Forget it?");
    }
}
