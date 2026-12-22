// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which parts of a module a person may use, by the parental switches the module declares. A part may name one of them:
//! a route, a page, a view, a menu entry, a command or a data source. While that switch is off for someone, the part
//! isn't there for them. The server looks before the module is asked, on every way in ([`Modules::may_use`]).
//!
//! What can't be told is off: a part nobody declares, and one that names a switch its module doesn't declare. A call
//! that is for nobody isn't looked at here.

use std::collections::{BTreeMap, BTreeSet};

use witty_api::{Problem, module::Person};
use witty_hostkit::routes::Routes;
use witty_manifest::{Contribution, Manifest};

use crate::{Modules, ui::Screens};

/// A part of a module, by the id the module gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Want<'a> {
    /// One of its routes, by its operation.
    Operation(&'a str),
    /// A page.
    Page(&'a str),
    /// A view.
    View(&'a str),
    /// An entry in the app's menu.
    Entry(&'a str),
    /// Something it adds to a title, a library or the player: a button, or an entry in their menus.
    Action(&'a str),
    /// A command, without the module's id before it.
    Command(&'a str),
    /// A data source, without the module's id before it.
    Source(&'a str),
}

/// The kinds of part, to keep them by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Sort {
    Operation,
    Page,
    View,
    Entry,
    Action,
    Command,
    Source,
}

/// A part, as it is kept.
type Part = (Sort, String);

impl Want<'_> {
    fn part(self) -> Part {
        let (sort, id) = match self {
            Want::Operation(id) => (Sort::Operation, id),
            Want::Page(id) => (Sort::Page, id),
            Want::View(id) => (Sort::View, id),
            Want::Entry(id) => (Sort::Entry, id),
            Want::Action(id) => (Sort::Action, id),
            Want::Command(id) => (Sort::Command, id),
            Want::Source(id) => (Sort::Source, id),
        };
        (sort, id.to_owned())
    }

    /// The same, kept for longer than what asked.
    pub(crate) fn kept(self) -> Kept {
        Kept(self.part())
    }
}

/// A [`Want`] of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Kept(Part);

/// What one part asks for.
#[derive(Debug, Default)]
struct Needs {
    /// The switches it names, without the module's id.
    switches: Vec<String>,
    /// The parts it opens or calls: without them it leads nowhere.
    parts: Vec<Part>,
}

/// Every part of a module, with the switches that are to be on for it.
#[derive(Debug, Default)]
pub(crate) struct Guards {
    module: String,
    declared: BTreeSet<String>,
    parts: BTreeMap<Part, Needs>,
}

impl Guards {
    /// Reads them from what the module says of itself.
    pub(crate) fn new(m: &Manifest, routes: Option<&Routes>, screens: &Screens) -> Self {
        let mut all = Guards {
            module: m.id.clone(),
            declared: m.declares.parental.iter().map(|s| s.id.clone()).collect(),
            parts: BTreeMap::new(),
        };
        for op in routes.iter().flat_map(|r| r.all()) {
            all.add(Want::Operation(&op.id), named::operation(op), []);
        }
        for (name, view) in &m.views {
            all.add(Want::View(name), named::view(view), []);
        }
        let pages: BTreeSet<&str> = screens.files.iter().flat_map(|ui| &ui.pages).map(|p| p.id.as_str()).collect();
        // A page that isn't the module's has rules of its own.
        let page = |id: &str| pages.contains(id).then(|| Want::Page(id).part());
        let own = |id: &str, mark: char| id.strip_prefix(&m.id).and_then(|r| r.strip_prefix(mark)).map(str::to_owned);
        for ui in &screens.files {
            for p in &ui.pages {
                all.add(Want::Page(&p.id), named::page(p), []);
            }
            for s in &ui.sources {
                if let Some(id) = own(&s.kind, '.') {
                    all.add(Want::Source(&id), named::source(s), []);
                }
            }
            for c in &ui.commands {
                if let Some(id) = own(&c.op, ':') {
                    let calls = screens.calls.get(&c.op).map(|op| Want::Operation(op).part());
                    all.add(Want::Command(&id), named::command(c), calls);
                }
            }
            for n in &ui.navigation {
                all.add(Want::Entry(&n.id), named::entry(n), page(&n.page));
            }
        }
        let e = &m.extends;
        for c in e.menus.iter().chain(&e.actions).chain(&e.player_controls) {
            let run = &c.run;
            let view = run.view.as_deref().map(|v| Want::View(v).part());
            let call = run.call.as_deref().map(|op| Want::Operation(op).part());
            let opens = view.into_iter().chain(call).chain(run.page.as_deref().and_then(page));
            all.add(Want::Action(&c.id), named::action(c), opens);
        }
        all
    }

    /// Two parts with one id both hold.
    fn add(&mut self, want: Want<'_>, switch: &str, parts: impl IntoIterator<Item = Part>) {
        let needs = self.parts.entry(want.part()).or_default();
        needs.switches.extend(Some(switch).filter(|s| !s.is_empty()).map(str::to_owned));
        needs.parts.extend(parts);
    }

    /// Whether a part is there for someone with these switches off, each said with its module's id before it.
    pub(crate) fn allow<S: AsRef<str>>(&self, off: &[S], want: Want<'_>) -> bool {
        self.allow_part(off, &want.part())
    }

    /// The same, of one that was kept.
    pub(crate) fn allow_kept<S: AsRef<str>>(&self, off: &[S], want: &Kept) -> bool {
        self.allow_part(off, &want.0)
    }

    fn allow_part<S: AsRef<str>>(&self, off: &[S], part: &Part) -> bool {
        let on = |s: &String| {
            let is =
                |o: &S| o.as_ref().strip_prefix(&self.module).and_then(|r| r.strip_prefix('.')) == Some(s.as_str());
            self.declared.contains(s) && !off.iter().any(is)
        };
        self.parts
            .get(part)
            .is_some_and(|n| n.switches.iter().all(on) && n.parts.iter().all(|p| self.allow_part(off, p)))
    }
}

/// The switch each part names, empty for none. The one place that reads it: the SDK this server is built with has no
/// word for it yet, so nothing names one.
mod named {
    use super::Contribution;
    use witty_manifest::View;
    use witty_screens::{
        NavItem, Page,
        catalogue::{CommandSpec, SourceSpec},
    };

    pub(super) fn operation(_: &witty_doc::Op) -> &str {
        ""
    }

    pub(super) fn view(_: &View) -> &str {
        ""
    }

    pub(super) fn page(_: &Page) -> &str {
        ""
    }

    pub(super) fn entry(_: &NavItem) -> &str {
        ""
    }

    pub(super) fn action(_: &Contribution) -> &str {
        ""
    }

    pub(super) fn command(_: &CommandSpec) -> &str {
        ""
    }

    pub(super) fn source(_: &SourceSpec) -> &str {
        ""
    }
}

/// What someone is told of a part that is off for them. A route says so; anything else isn't there.
pub(crate) fn refused(want: Want<'_>) -> Problem {
    match want {
        Want::Operation(id) => {
            let why = format!("{id} is turned off for this profile");
            Problem::new(403, "WM2007", "This account may not do that", why)
        }
        _ => Problem::new(404, "WM4001", "It isn't there", "the module has no such part"),
    }
}

impl Modules {
    /// Whether a person may use a part of a module that is on, by the switches a parent turned off. Asked before the
    /// module is, wherever something of its reaches a person.
    pub fn may_use(&self, id: &str, person: &Person, want: Want<'_>) -> Result<(), Problem> {
        let m = self.module_on(id)?;
        if m.guards.allow(&person.limits, want) { Ok(()) } else { Err(refused(want)) }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn guards() -> Guards {
        let m: Manifest = serde_json::from_value(json!({"id": "tv",
            "declares": {"parental": [{"id": "record", "label": "Recording"}]}}))
        .unwrap();
        let mut g = Guards::new(&m, None, &Screens::default());
        g.add(Want::Operation("record"), "record", []);
        g.add(Want::Operation("list"), "", []);
        g.add(Want::Page("typo"), "recrod", []);
        g.add(Want::Command("start"), "", [Want::Operation("record").part()]);
        g.add(Want::Action("gone"), "", [Want::View("gone").part()]);
        g
    }

    #[test]
    fn a_part_is_there_while_its_switch_is_on() {
        let g = guards();
        let none: [&str; 0] = [];
        assert!(g.allow(&none, Want::Operation("record")) && g.allow(&none, Want::Command("start")));
        assert!(!g.allow(&["tv.record"], Want::Operation("record")));
        assert!(!g.allow(&["tv.record"], Want::Command("start")), "a command that calls a route that is off");
        assert!(g.allow(&["tv.record"], Want::Operation("list")));
        assert!(g.allow(&["tv2.record", "record", "tv.rec"], Want::Operation("record")), "only its own switch counts");
    }

    #[test]
    fn what_nobody_declares_is_off() {
        let g = guards();
        let none: [&str; 0] = [];
        assert!(!g.allow(&none, Want::Operation("unheard")), "a part the module doesn't have");
        assert!(!g.allow(&none, Want::Page("record")), "the same id of another kind");
        assert!(!g.allow(&none, Want::Page("typo")), "a switch the module doesn't declare");
        assert!(!g.allow(&none, Want::Action("gone")), "a button for a view the module doesn't have");
    }

    #[test]
    fn a_route_says_it_is_off_and_the_rest_is_not_there() {
        assert_eq!(refused(Want::Operation("record")).status, 403);
        for want in [Want::Page("a"), Want::View("a"), Want::Entry("a"), Want::Action("a"), Want::Command("a")] {
            assert_eq!(refused(want).status, 404, "{want:?}");
        }
    }
}
