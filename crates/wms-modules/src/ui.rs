// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What modules bring to the apps' pages: their screens files, the data sources and commands they answer, and the
//! steps they add to setting the server up.

use std::collections::BTreeMap;
use std::sync::{Arc, PoisonError, atomic::Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;
use witty_api::{
    Problem,
    module::{CommandRequest, ModuleClient, Person, SourceRequest},
};
use witty_hostkit::routes::{self, Routes};
use witty_manifest::{Contribution, Manifest};
use witty_screens as ws;

use crate::{
    Came, Modules, ROUTE_TIME, Running, asked,
    failure::{Failure, explain},
    guard,
    guard::{PartsOff, Want},
};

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
    /// Its program stopped so often that it isn't started again.
    #[error("{0} kept stopping, so it was turned off. An administrator can turn it on again.")]
    GaveUp(String),
    /// It has more to do than it can take on now.
    #[error("{0} is busy. Try again in a moment.")]
    Busy(String),
    /// That part of it is turned off.
    #[error("This part of {0} is turned off.")]
    TurnedOff(String),
    /// It isn't set up yet.
    #[error("{0} isn't set up yet. An administrator can do that on its page.")]
    NotSetUp(String),
    /// Something it needs isn't there.
    #[error("{0} needs something that isn't there: {1}")]
    Lacks(String, String),
    /// What the module says about it: something for the person to do, such as signing in to a service.
    #[error("{0}")]
    Said(String),
    /// It answered what can't be used.
    #[error("{0} couldn't show this. An administrator can look at its log.")]
    Failed(String),
}

impl Unanswered {
    /// What a problem means to someone looking at a page of the module called `name`. The host's own problems have
    /// codes that start with WM; any other refusal is the module's, in its own words.
    pub(crate) fn of(name: &str, p: &Problem) -> Self {
        let words = if p.detail.is_empty() { &p.title } else { &p.detail };
        // Its own words say more than any of the host's.
        if !p.code.starts_with("WM") && (400..500).contains(&p.status) && !words.is_empty() {
            return Self::Said(words.clone());
        }
        match Failure::of(p) {
            Failure::Off => Self::Off,
            Failure::Crashed => Self::Stopped(name.into()),
            Failure::GaveUp => Self::GaveUp(name.into()),
            Failure::Late => Self::Slow(name.into()),
            Failure::Busy => Self::Busy(name.into()),
            Failure::TurnedOff => Self::TurnedOff(name.into()),
            Failure::NotSetUp => Self::NotSetUp(name.into()),
            Failure::Lacks => Self::Lacks(name.into(), words.clone()),
            Failure::NotAllowed | Failure::Refused | Failure::Failed => Self::Failed(name.into()),
        }
    }
}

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
    /// What it calls itself.
    pub name: String,
    /// Its screens files.
    pub screens: Vec<ws::ModuleUi>,
    /// The views its manifest declares: each one's name and title.
    pub views: Vec<(String, String)>,
    /// The kinds of library it looks after, the server's own among them.
    pub library_kinds: Vec<String>,
    /// The files its readers open: their endings, without the dot.
    pub reads: Vec<String>,
    /// What it is about, by its manifest: games, discs, music and so on.
    pub categories: Vec<String>,
    /// What it adds to titles' pages.
    pub actions: Vec<ItemOffer>,
    /// What it adds to libraries' pages (`extends.actions` with `on: library`).
    pub library_actions: Vec<ItemOffer>,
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
    /// What these show is changing now: ask again after this many seconds. 0: it isn't.
    pub refresh_sec: i64,
}

/// Who asks a module for something from a page, and in what language.
#[derive(Debug, Clone)]
pub struct Asker {
    /// The person.
    pub person: Person,
    /// How their request came, their app session above all.
    pub came: Came,
    /// Their app's language, a BCP 47 tag; "" when it didn't say.
    pub locale: String,
}

/// The kinds of library a module looks after: those it adds and those it scans.
fn library_kinds(m: &Manifest) -> Vec<String> {
    let added = m.declares.library_kinds.iter().map(|k| k.id.clone());
    let mut kinds: Vec<String> = added.chain(m.extends.scan.iter().flat_map(|s| s.library_kinds.clone())).collect();
    kinds.sort();
    kinds.dedup();
    kinds
}

/// What a module's manifest adds to titles' pages. `commands` gives the command that calls an operation.
fn item_offers(id: &str, m: &Manifest, commands: &BTreeMap<String, String>) -> Vec<ItemOffer> {
    offers(id, m, commands, "item")
}

/// What it adds `on` titles or libraries.
fn offers(id: &str, m: &Manifest, commands: &BTreeMap<String, String>, on: &str) -> Vec<ItemOffer> {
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
    m.extends.actions.iter().filter(|a| a.on == on).filter_map(offer).collect()
}

/// The names of a module's screens files.
fn documents(m: &Running) -> Vec<String> {
    let mut files = m.manifest.ui.documents.clone();
    if files.is_empty() && m.dir.join(ws::MODULE_FILE).is_file() {
        files.push(ws::MODULE_FILE.into());
    }
    files
}

/// Whether a command of a module's runs only with the person's password: its `reauth` in one of these screens files.
/// When one of them can't be read, every command does.
fn needs_password<'a>(id: &str, command: &str, files: impl IntoIterator<Item = Option<&'a [u8]>>) -> bool {
    let op = format!("{id}:{command}");
    files.into_iter().any(|file| {
        let Some(doc) = file.and_then(|text| serde_json::from_slice::<Value>(text).ok()) else { return true };
        let asks = |c: &Value| c["op"] == *op && c.get("reauth").is_some_and(|r| *r != false);
        match doc.get("commands") {
            None => !doc.is_object(),
            Some(Value::Array(all)) => all.iter().any(asks),
            Some(_) => true,
        }
    })
}

/// A module's screens files as someone with this off gets them, with each command that names one of
/// its operations given that operation's address, and the commands by the operation they call.
pub(crate) fn screens(id: &str, m: &Running, off: &PartsOff) -> (Vec<ws::ModuleUi>, BTreeMap<String, String>) {
    let operation = |name: &str| {
        let op = m.routes.as_ref().map(Routes::all)?.iter().find(|o| o.id == name)?;
        Some((op.method.clone(), op.path.clone()))
    };
    let mut commands = BTreeMap::new();
    let mut read = |file: &str, screens: &Value| -> Result<ws::ModuleUi, String> {
        let mut ui: ws::ModuleUi =
            serde_json::from_value(m.guards.screens_for(screens, off)).map_err(|e| e.to_string())?;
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
    let uis = guard::screens(&m.dir, &m.manifest)
        .iter()
        .filter_map(|(file, screens)| {
            read(file, screens)
                .inspect_err(|error| tracing::warn!(module = id, file, error, "a module's screens can't be used"))
                .ok()
        })
        .collect();
    (uis, commands)
}

/// The parameter of a command that holds the person's password, `{password, code?}`. No module gets it.
pub const CONFIRM: &str = "confirm";

fn asks_password(id: &str, m: &Running, command: &str) -> bool {
    let read: Vec<_> = documents(m).iter().map(|file| std::fs::read(m.dir.join(file)).ok()).collect();
    needs_password(id, command, read.iter().map(Option::as_deref))
}

fn off(id: &str) -> Problem {
    Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"))
}

fn wrong(what: &str, e: &impl std::fmt::Display) -> Problem {
    Problem::new(502, "WM3006", "The module's answer is wrong", format!("{what}: {e}"))
}

impl Modules {
    /// A number that changes whenever a module starts or stops, so what was made from what they bring can be kept
    /// until then.
    pub fn generation(&self) -> u64 {
        self.0.generation.load(Ordering::Acquire)
    }

    /// What every module that is on brings to the pages, for someone with this off. It reads their packages, so it belongs on a blocking thread.
    pub fn brought(&self, off: &PartsOff) -> Vec<Brought> {
        let on: Vec<(String, Arc<Running>)> = {
            let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
            running.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        };
        on.into_iter()
            .map(|(id, m)| {
                let (screens, commands) = screens(&id, &m, off);
                let manifest = m.guards.manifest_for(&m.manifest, off);
                Brought {
                    screens,
                    views: manifest.views.iter().map(|(name, v)| (name.clone(), v.title.clone())).collect(),
                    actions: item_offers(&id, &manifest, &commands),
                    library_actions: offers(&id, &manifest, &commands, "library"),
                    library_kinds: library_kinds(&manifest),
                    reads: manifest.extends.readers.iter().flat_map(|r| &r.formats).map(|f| f.to_lowercase()).collect(),
                    categories: crate::guard::about(&m.manifest),
                    name: m.manifest.name.clone(),
                    module: id,
                }
            })
            .collect()
    }

    pub(crate) fn on(&self, id: &str) -> Result<Arc<Running>, Problem> {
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
        // A source that is off for this person answers as one with nothing in it, wherever its section is.
        if !m.guards.allow(&guard::parts_off(&who.person), Want::Source(source)) {
            return Ok(Found::default());
        }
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
        let mut asked = asked(&self.0, id, m, Some(who.person.clone()), who.came.clone(), &main, SOURCE_TIME);
        self.0.made_for(&asked, &m.guards, Want::Source(source));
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
            let began = Instant::now();
            let answer = match client.ui_source(source, &body).await {
                Ok(answer) => answer,
                Err(e) => return Err(explain(p, began, SOURCE_TIME, e).await),
            };
            found.total = answer.total.or(found.total);
            found.options.extend(answer.options);
            // The soonest any of them asks for.
            let again = answer.refresh_sec.filter(|s| *s > 0);
            found.refresh_sec = again.map_or(found.refresh_sec, |s| match found.refresh_sec {
                0 => s,
                before => before.min(s),
            });
            for item in answer.items {
                if (offset..end).contains(&seen) {
                    let mut item = Value::Object(item.into_iter().collect());
                    if let Some(session) = who.came.session {
                        self.sign_pictures(id, session, &mut item);
                    }
                    found.items.push(item);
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

    /// A module's picture of an item that is no library item's is a route of its own, which an `<img>` can't sign in
    /// to: each gets an address signed for this person's app session.
    fn sign_pictures(&self, id: &str, session: i64, item: &mut Value) {
        let Some(images) = item.get_mut("images").and_then(Value::as_object_mut) else { return };
        for src in images.values_mut() {
            let route = src.as_str().filter(|s| s.starts_with('/') && !s.starts_with("/api/"));
            if let Some(signed) = route.and_then(|r| self.sign_picture(id, session, r)) {
                *src = Value::String(format!("/api/v2/modules/{id}{signed}"));
            }
        }
    }
    /// Whether a command of a module's, without its `<module>:`, runs only with the person's password. The server
    /// checks it, and says so in [`Came::confirmed`]: without that, the command isn't run.
    pub fn command_asks_password(&self, id: &str, command: &str) -> Result<bool, Problem> {
        Ok(asks_password(id, &*self.on(id)?, command))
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
        self.may_use(id, &who.person, Want::Command(command))?;
        let needs = asks_password(id, &m, command);
        let confirmed = routes::confirmed(needs, who.came.confirmed.then_some(true))?;
        // The password goes no further than the server.
        let mut body = body.clone();
        body.params.remove(CONFIRM);
        let main = m.manifest.main().unwrap_or("main").to_owned();
        let p = m.processes.get(&main).ok_or_else(|| off(id))?;
        let l = p.acquire().await?;
        let came = Came { confirmed, ..who.came.clone() };
        let mut asked = asked(&self.0, id, &m, Some(who.person.clone()), came, &main, ROUTE_TIME);
        self.0.made_for(&asked, &m.guards, Want::Command(command));
        if !who.locale.is_empty() {
            asked.context.locale = Some(who.locale.clone());
        }
        let (client, began) = (ModuleClient(l.client(&asked)?.0.within(ROUTE_TIME)), Instant::now());
        let answer = match client.ui_command(command, &body).await {
            Ok(answer) => answer,
            Err(e) => return Err(explain(p, began, ROUTE_TIME, e).await),
        };
        serde_json::from_value(Value::Object(answer.into_iter().collect()))
            .map_err(|e| wrong(&format!("the command {command:?}"), &e))
    }

    /// The modules that are on: each one's id, name and what it is about ([`Modules::categories`]).
    pub fn named(&self) -> Vec<(String, String, Vec<String>)> {
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
        running.iter().map(|(id, m)| (id.clone(), m.manifest.name.clone(), crate::guard::about(&m.manifest))).collect()
    }

    /// What a module that is on is about: its categories, and `games` when it scans games.
    pub fn categories(&self, id: &str) -> Option<Vec<String>> {
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner);
        running.get(id).map(|m| crate::guard::about(&m.manifest))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_command_asks_for_the_password_when_its_file_says_so_or_cannot_be_read() {
        let file = json!({"commands": [{"op": "echo:wipe", "reauth": true}, {"op": "echo:add"},
            {"op": "echo:odd", "reauth": "yes"}, {"op": "echo:no", "reauth": false}]})
        .to_string();
        let asks = |name: &str, files: &[Option<&[u8]>]| needs_password("echo", name, files.iter().copied());
        let good = [Some(file.as_bytes())];
        assert!(asks("wipe", &good) && asks("odd", &good));
        assert!(!asks("add", &good) && !asks("no", &good) && !asks("wipe", &[]));
        for bad in [None, Some(&b"{nope"[..]), Some(&b"[]"[..]), Some(&br#"{"commands": 1}"#[..])] {
            assert!(asks("add", &[good[0], bad]), "{bad:?}");
        }
        assert!(!asks("add", &[good[0], Some(b"{}")]), "one with no commands asks for nothing");
    }

    #[test]
    fn a_failure_is_said_in_words_for_the_person() {
        let of = |status, code: &str| Unanswered::of("Echo", &Problem::new(status, code, "T", "secret detail"));
        assert_eq!(of(404, "WM5004"), Unanswered::Off);
        assert_eq!(of(503, "WM5001"), Unanswered::Stopped("Echo".into()));
        assert_eq!(of(503, "WM5003"), Unanswered::GaveUp("Echo".into()));
        assert_eq!(of(503, "WM3005"), Unanswered::Slow("Echo".into()));
        assert_eq!(of(503, "ECHO3"), Unanswered::Busy("Echo".into()));
        assert_eq!(of(502, "WM3006"), Unanswered::Failed("Echo".into()));
        assert_eq!(of(500, "ECHO1"), Unanswered::Failed("Echo".into()), "a fault of the module's isn't for people");
        assert_eq!(of(409, "ECHO2").to_string(), "secret detail", "what the module says to the person");
        assert!(of(502, "WM3006").to_string().starts_with("Echo couldn't show this."));
    }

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
