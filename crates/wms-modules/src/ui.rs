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
use witty_screens as ws;

use crate::{Error, Modules, ROUTE_TIME, Running, asked, data};

/// The most items one call asks a module's data source for, as the Module API says.
const MOST_ITEMS: usize = 200;
/// The most calls one question to a data source may take.
const MOST_CALLS: usize = 50;

/// What a module that is on brings to the pages.
#[derive(Debug, Clone, Default)]
pub struct Brought {
    /// The module's id.
    pub module: String,
    /// Its screens files.
    pub screens: Vec<ws::ModuleUi>,
    /// The views its manifest declares: each one's name and title.
    pub views: Vec<(String, String)>,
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

/// A step a module that is on adds to setting the server up, opened on its own page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepToShow {
    /// The module's id.
    pub module: String,
    /// The module's name.
    pub name: String,
    /// The step's id.
    pub id: String,
    /// What it is called.
    pub label: String,
    /// The module's page that takes an administrator through it.
    pub page: String,
    /// Its version: a new one is to be gone through again.
    pub version: u32,
    /// What the module says to someone who puts it off.
    pub later: String,
}

/// A module's screens files, with each command that names one of its operations given that operation's address.
fn screens(id: &str, m: &Running) -> Vec<ws::ModuleUi> {
    let mut files = m.manifest.ui.documents.clone();
    if files.is_empty() && m.dir.join(ws::MODULE_FILE).is_file() {
        files.push(ws::MODULE_FILE.into());
    }
    let operation = |name: &str| {
        let op = m.routes.as_ref().map(Routes::all)?.iter().find(|o| o.id == name)?;
        Some((op.method.clone(), op.path.clone()))
    };
    let read = |file: &String| -> Result<ws::ModuleUi, String> {
        let text = std::fs::read_to_string(m.dir.join(file)).map_err(|e| e.to_string())?;
        let mut ui: ws::ModuleUi = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if ui.module != id {
            return Err(format!("it is for the module {:?}", ui.module));
        }
        if ui.sdui != ws::VERSION {
            return Err(format!("it is written for SDUI {}, and this server has {}", ui.sdui, ws::VERSION));
        }
        for at in ui.resolve(operation) {
            tracing::warn!(module = id, file, command = ui.commands[at].op, "a command names an operation that isn't");
        }
        Ok(ui)
    };
    files
        .iter()
        .filter_map(|file| {
            read(file)
                .inspect_err(|error| tracing::warn!(module = id, file, error, "a module's screens can't be used"))
                .ok()
        })
        .collect()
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
            .map(|(id, m)| Brought {
                screens: screens(&id, &m),
                views: m.manifest.views.iter().map(|(name, v)| (name.clone(), v.title.clone())).collect(),
                module: id,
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

    /// The setup steps the modules that are on declare and open on a page of theirs. A step comes after the one it says
    /// it does.
    pub fn steps_to_show(&self) -> Vec<StepToShow> {
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
        let mut declared = Vec::new();
        for (id, m) in running.iter() {
            let steps = &m.manifest.extends.setup;
            for at in in_order(&steps.iter().map(|s| (s.id.as_str(), s.after.as_str())).collect::<Vec<_>>()) {
                let s = &steps[at];
                let Some(page) = s.run.page.clone() else { continue };
                declared.push(StepToShow {
                    module: id.clone(),
                    name: m.manifest.name.clone(),
                    id: s.id.clone(),
                    label: s.label.clone(),
                    page,
                    version: s.version.max(1),
                    later: s.later.clone(),
                });
            }
        }
        declared
    }
}

/// The places of these steps, `(id, after)`, each after the one it names. The rest stay as they were listed, and one
/// that can't be placed goes last.
fn in_order(steps: &[(&str, &str)]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    while out.len() < steps.len() {
        let ready = |i: &usize| {
            let (_, after) = steps[*i];
            after.is_empty() || out.iter().any(|o| steps[*o].0 == after)
        };
        let waiting: Vec<usize> = (0..steps.len()).filter(|i| !out.contains(i)).collect();
        out.push(waiting.iter().copied().find(ready).unwrap_or(waiting[0]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::in_order;

    #[test]
    fn setup_steps_come_after_the_ones_they_name() {
        assert_eq!(in_order(&[("c", "b"), ("a", ""), ("b", "a")]), [1, 2, 0]);
        assert_eq!(in_order(&[("a", ""), ("b", "")]), [0, 1]);
        // Two that wait for each other are still shown.
        assert_eq!(in_order(&[("a", "b"), ("b", "a")]), [0, 1]);
    }
}
