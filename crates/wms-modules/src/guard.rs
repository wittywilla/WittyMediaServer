// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which parts of a module a person may use, by the parental switches the module declares. A part may name one of them:
//! a route, a page, a view, a menu entry, a command or a data source. While that switch is off for someone, the part
//! isn't there for them. The server looks before the module is asked, on every way in ([`Modules::may_use`]).
//!
//! What can't be told is off: a part nobody declares, and one that names a switch its module doesn't declare. A call
//! that is for nobody isn't looked at here.

use std::{collections::BTreeSet, path::Path};

use serde_json::Value;
use switched::Part;
use witty_api::{
    Problem,
    module::{Person, PersonKindsOff},
};
use witty_doc::Doc;
use witty_manifest::Manifest;

use crate::{Error, Modules};

/// The category, and the kind of library, of games.
const GAMES: &str = "games";

/// A part of a module, by the id the module gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Want<'a> {
    /// One of its routes, by its operation.
    Operation(&'a str),
    /// A page.
    Page(&'a str),
    /// A view.
    View(&'a str),
    /// An entry in the app's menu.
    Entry(&'a str),
    /// A command, without the module's id before it.
    Command(&'a str),
    /// A data source, without the module's id before it.
    Source(&'a str),
}

/// A [`Want`] that is kept for longer than what asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Kept(Part, String);

/// Every part of a module, and the switches that are to be on for each.
#[derive(Debug, Default)]
pub(crate) struct Guards {
    module: String,
    /// The parts it has: what isn't here is off for everyone.
    known: BTreeSet<(Part, String)>,
    switched: switched::Guards,
}

impl Guards {
    /// Reads them from what the module says of itself: its manifest, its routes and its screens files.
    pub(crate) fn new(m: &Manifest, routes: Option<&Doc>, screens: &[(String, Value)]) -> Self {
        let mut known: BTreeSet<(Part, String)> = BTreeSet::new();
        known.extend(routes.iter().flat_map(|d| &d.ops).map(|op| (Part::Route, op.id.clone())));
        known.extend(m.views.keys().map(|name| (Part::View, name.clone())));
        for (part, list, id) in [
            (Part::Page, "pages", "id"),
            (Part::Source, "sources", "type"),
            (Part::Command, "commands", "op"),
            (Part::Navigation, "navigation", "id"),
        ] {
            let all = screens.iter().filter_map(|(_, s)| s[list].as_array()).flatten();
            known.extend(all.filter_map(|x| x[id].as_str()).map(|id| (part, id.to_owned())));
        }
        Guards { module: m.id.clone(), known, switched: switched::Guards::new(m, routes, screens) }
    }

    /// A part, to look at again later: the module's id with it.
    pub(crate) fn keep(&self, want: Want<'_>) -> crate::Part {
        (self.module.clone(), self.kept(want))
    }

    /// A part by the name it has in the module's files.
    fn kept(&self, want: Want<'_>) -> Kept {
        match want {
            Want::Operation(id) => Kept(Part::Route, id.to_owned()),
            Want::Page(id) => Kept(Part::Page, id.to_owned()),
            Want::View(id) => Kept(Part::View, id.to_owned()),
            Want::Entry(id) => Kept(Part::Navigation, id.to_owned()),
            Want::Command(id) => Kept(Part::Command, format!("{}:{id}", self.module)),
            Want::Source(id) => Kept(Part::Source, format!("{}.{id}", self.module)),
        }
    }

    /// Whether a part is there for someone with these switches off, each said with its module's id before it.
    pub(crate) fn allow(&self, off: &[String], want: Want<'_>) -> bool {
        self.allow_kept(off, &self.kept(want))
    }

    /// The same, of one that was kept.
    pub(crate) fn allow_kept(&self, off: &[String], part: &Kept) -> bool {
        self.known.contains(&(part.0, part.1.clone())) && !self.switched.hidden(part.0, &part.1, Some(off))
    }

    /// The manifest as someone with these switches off gets it: what is off is in none of its lists.
    pub(crate) fn manifest_for(&self, m: &Manifest, off: &[String]) -> Manifest {
        self.switched.manifest_for(m, Some(off))
    }

    /// A screens file as someone with these switches off gets it: what is off isn't in it, nor what leads there.
    pub(crate) fn screens_for(&self, screens: &Value, off: &[String]) -> Value {
        self.switched.screens_for(screens, Some(off))
    }
}

/// What the switches guard. The SDK this server is built with has no word for it yet, so none guards anything.
mod switched {
    use super::{Doc, Manifest, Value};

    /// The kinds of part.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
    pub(super) enum Part {
        View,
        Page,
        Source,
        Command,
        Route,
        Navigation,
    }

    #[derive(Debug, Default)]
    pub(super) struct Guards;

    impl Guards {
        pub(super) fn new(_: &Manifest, _: Option<&Doc>, _: &[(String, Value)]) -> Self {
            Guards
        }

        pub(super) fn hidden(&self, _: Part, _: &str, _: Option<&[String]>) -> bool {
            false
        }

        pub(super) fn manifest_for(&self, m: &Manifest, _: Option<&[String]>) -> Manifest {
            m.clone()
        }

        pub(super) fn screens_for(&self, screens: &Value, _: Option<&[String]>) -> Value {
            screens.clone()
        }
    }
}

/// The routes document of a module in `dir`, when it has one.
pub(crate) fn routes(dir: &Path, m: &Manifest) -> Result<Option<Doc>, Error> {
    if m.routes.is_empty() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(dir.join(&m.routes))?;
    Doc::load(&text).map(Some).map_err(|e| Error::Invalid(format!("{}'s routes: {e}", m.id)))
}

/// The screens files of a module in `dir`. One that can't be read is left out: what it would bring isn't there.
pub(crate) fn screens(dir: &Path, m: &Manifest) -> Vec<(String, Value)> {
    let mut files = m.ui.documents.clone();
    if files.is_empty() && dir.join(witty_screens::MODULE_FILE).is_file() {
        files.push(witty_screens::MODULE_FILE.into());
    }
    let read = |file: String| {
        let text = std::fs::read_to_string(dir.join(&file)).map_err(|e| e.to_string());
        match text.and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string())) {
            Ok(screens) => Some((file, screens)),
            Err(error) => {
                tracing::warn!(module = m.id, file, error, "a module's screens can't be used");
                None
            }
        }
    };
    files.into_iter().filter_map(read).collect()
}

/// What someone is told of a part that is off for them. A route says so; anything else answers as one that isn't there.
pub(crate) fn refused(want: Want<'_>) -> Problem {
    match want {
        Want::Operation(id) => {
            let why = format!("a parental switch turns {id} off for this person");
            Problem::new(403, "WM2012", "Turned off for this profile", why)
        }
        _ => Problem::new(404, "WM4001", "It isn't there", "the module has no such part"),
    }
}

/// Whether a module is about games.
pub(crate) fn about_games(m: &Manifest) -> bool {
    m.categories.iter().any(|c| c == GAMES)
        || m.extends.scan.as_ref().is_some_and(|s| s.library_kinds.iter().any(|k| k == GAMES))
}

/// Whether a module isn't there at all for someone: one about games, while games are off for them.
pub(crate) fn kept_out(m: &Manifest, person: &Person) -> bool {
    about_games(m) && person.kinds_off.contains(&PersonKindsOff::Game)
}

impl Modules {
    /// Whether a person may use a part of a module that is on, by the switches a parent turned off. Asked before the
    /// module is, wherever something of its reaches a person.
    pub fn may_use(&self, id: &str, person: &Person, want: Want<'_>) -> Result<(), Problem> {
        let m = self.module_on(id)?;
        if kept_out(&m.manifest, person) {
            return Err(crate::views::off(id));
        }
        if m.guards.allow(&person.limits, want) { Ok(()) } else { Err(refused(want)) }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::json;

    fn guards() -> Guards {
        let m: Manifest = serde_json::from_value(json!({"id": "tv", "views": {"watch": {"root": "w"}}})).unwrap();
        let screens = json!({"pages": [{"id": "guide"}], "sources": [{"type": "tv.channels"}],
            "commands": [{"op": "tv:tune"}], "navigation": [{"id": "live"}]});
        Guards::new(&m, None, &[("screens.json".into(), screens)])
    }

    #[test]
    fn what_a_module_does_not_declare_is_off() {
        let g = guards();
        for there in [
            Want::View("watch"),
            Want::Page("guide"),
            Want::Source("channels"),
            Want::Command("tune"),
            Want::Entry("live"),
        ] {
            assert!(g.allow(&[], there), "{there:?}");
        }
        for not in [
            Want::View("guide"),
            Want::Page("watch"),
            Want::Source("tv.channels"),
            Want::Command("record"),
            Want::Entry("guide"),
            Want::Operation("tune"),
        ] {
            assert!(!g.allow(&[], not), "{not:?}");
        }
    }

    #[test]
    fn a_route_says_it_is_off_and_the_rest_is_not_there() {
        let route = refused(Want::Operation("record"));
        assert_eq!((route.status, route.code.as_str()), (403, "WM2012"));
        for want in [Want::Page("a"), Want::View("a"), Want::Entry("a"), Want::Command("a"), Want::Source("a")] {
            assert_eq!(refused(want).status, 404, "{want:?}");
        }
    }
}
