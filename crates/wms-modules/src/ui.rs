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

use std::time::Duration;

use crate::{Error, Modules, ROUTE_TIME, Running, asked, data};

/// The most items one call asks a module's data source for, as the Module API says.
const MOST_ITEMS: usize = 200;
/// The most calls one question to a data source may take.
const MOST_CALLS: usize = 50;

/// The longest a page waits for one section of a module's: people see the rest of the page only once it is over.
const SOURCE_TIME: Duration = Duration::from_secs(10);

/// Why a module's part of a page isn't there, in words for whoever looks at the page. The module is called by its name.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unanswered {
    /// It isn't installed, or an administrator turned it off.
    #[error("This module is turned off.")]
    Off,
    /// It didn't answer in time.
    #[error("{0} is taking too long to answer. Try again in a moment.")]
    Slow(String),
    /// Its program didn't start, or stopped.
    #[error("{0} stopped working. It is started again by itself; if this stays, an administrator can look at its log.")]
    Stopped(String),
    /// What the module says about it: something for the person to do, such as signing in to a service.
    #[error("{0}")]
    Said(String),
    /// It answered what can't be used.
    #[error("{0} couldn't show this. An administrator can look at its log.")]
    Failed(String),
}

impl Unanswered {
    /// What a problem means to someone looking at a page of the module called `name`. The host's own problems have codes
    /// that start with WM; any other refusal is the module's, in its own words.
    fn of(name: &str, p: &Problem) -> Self {
        let words = if p.detail.is_empty() { &p.title } else { &p.detail };
        match p.code.as_str() {
            "WM5004" => Self::Off,
            "WM5001" | "WM5002" | "WM5003" | "WM5005" => Self::Stopped(name.into()),
            code if !code.starts_with("WM") && (400..500).contains(&p.status) && !words.is_empty() => {
                Self::Said(words.clone())
            }
            _ => Self::Failed(name.into()),
        }
    }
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
    /// What it is about, by its manifest: games, discs, music and so on.
    pub categories: Vec<String>,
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
                categories: m.manifest.categories.clone(),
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
    ) -> Result<Found, Unanswered> {
        let m = self.on(id).map_err(|_| Unanswered::Off)?;
        let name = m.manifest.name.clone();
        match tokio::time::timeout(SOURCE_TIME, self.read_source(id, &m, source, who, params, (offset, limit))).await {
            Ok(found) => found.map_err(|p| {
                tracing::warn!(module = id, source, error = %p, "a module's data source failed");
                Unanswered::of(&name, &p)
            }),
            Err(_) => {
                tracing::warn!(module = id, source, seconds = SOURCE_TIME.as_secs(), "a module's data source is slow");
                Err(Unanswered::Slow(name))
            }
        }
    }

    async fn read_source(
        &self,
        id: &str,
        m: &Arc<Running>,
        source: &str,
        who: &Asker,
        params: BTreeMap<String, Value>,
        (offset, limit): (usize, usize),
    ) -> Result<Found, Problem> {
        let main = m.manifest.main().unwrap_or("main").to_owned();
        let p = m.processes.get(&main).ok_or_else(|| off(id))?;
        let l = p.acquire().await?;
        let mut asked = asked(&self.0, id, m, Some(who.person.clone()), Some(who.session), &main, SOURCE_TIME);
        if !who.locale.is_empty() {
            asked.context.locale = Some(who.locale.clone());
        }
        let client = ModuleClient(l.client(&asked)?.0.within(SOURCE_TIME));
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
mod tests {
    use super::{Problem, Unanswered};

    #[test]
    fn a_failure_is_said_in_words_for_the_person() {
        let of = |status, code: &str| Unanswered::of("Echo", &Problem::new(status, code, "T", "secret detail"));
        assert_eq!(of(404, "WM5004"), Unanswered::Off);
        assert_eq!(of(503, "WM5001"), Unanswered::Stopped("Echo".into()));
        assert_eq!(of(502, "WM3006"), Unanswered::Failed("Echo".into()));
        assert_eq!(of(500, "ECHO1"), Unanswered::Failed("Echo".into()), "a fault of the module's isn't for people");
        assert_eq!(of(409, "ECHO2").to_string(), "secret detail", "what the module says to the person");
        assert!(of(502, "WM3006").to_string().starts_with("Echo couldn't show this."));
    }
}
