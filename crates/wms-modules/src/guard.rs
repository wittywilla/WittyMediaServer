// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which parts of a module a person may use, by the parental switches the module declares. A part may name one of them:
//! a route, a page, a view, a menu entry, a command or a data source. While that switch is off for someone, the part
//! isn't there for them. The server looks before the module is asked, on every way in ([`Modules::may_use`]).
//!
//! What can't be told is off: a part nobody declares, and one that names a switch its module doesn't declare. A call
//! that is for nobody isn't looked at here.

use std::{collections::BTreeSet, path::Path, sync::PoisonError};

use serde_json::Value;
use witty_api::{
    Problem,
    module::{Person, PersonChannelsOff, PersonKindsOff},
};
use witty_doc::Doc;
/// What is off for someone, as far as a module's parts go: the modules' own switches, each with its module's id before it,
/// and the kinds of thing. The default has nothing off.
pub use witty_manifest::parental::Limits as PartsOff;
pub(crate) use witty_manifest::parental::screens;
use witty_manifest::{Manifest, parental, parental::Part};
use wms_core::{Channels, Feature, Limits};

use crate::{Error, Inner, Modules};

/// The category, and the kind of library, of games.
const GAMES: &str = "games";

/// What is off for a person.
pub fn parts_off(p: &Person) -> PartsOff {
    let kind = |k: &PersonKindsOff| match k {
        PersonKindsOff::Game => "game",
        PersonKindsOff::Video => "video",
        PersonKindsOff::Music => "music",
        PersonKindsOff::Read => "read",
    };
    PartsOff { switches: p.limits.clone(), kinds_off: p.kinds_off.iter().map(|k| kind(k).to_owned()).collect() }
}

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
    switched: parental::Guards,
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
        Guards { module: m.id.clone(), known, switched: parental::Guards::new(m, routes, screens) }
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

    /// Whether a part is there for someone with this off.
    pub(crate) fn allow(&self, off: &PartsOff, want: Want<'_>) -> bool {
        self.allow_kept(off, &self.kept(want))
    }

    /// The same, of one that was kept.
    pub(crate) fn allow_kept(&self, off: &PartsOff, part: &Kept) -> bool {
        // The SDK hides nothing it doesn't know. Here a part the module doesn't have is off.
        !self.hidden(part, Some(off)) && self.known.contains(&(part.0, part.1.clone()))
    }

    fn hidden(&self, part: &Kept, off: Option<&PartsOff>) -> bool {
        match part.0 {
            // A book's operations go with the readers of books too.
            Part::Route => self.switched.operation_hidden(&part.1, off),
            other => self.switched.hidden(other, &part.1, off),
        }
    }

    /// Whether a switch guards a part, so that an answer of it that goes on has to end when the switch goes off.
    pub(crate) fn guarded(&self, want: Want<'_>) -> bool {
        // For limits that aren't known, everything guarded is hidden.
        self.hidden(&self.kept(want), None)
    }

    /// The manifest as someone with this off gets it: what is off is in none of its lists.
    pub(crate) fn manifest_for(&self, m: &Manifest, off: &PartsOff) -> Manifest {
        self.switched.manifest_for(m, Some(off))
    }

    /// A screens file as someone with this off gets it: what is off isn't in it, nor what leads there.
    pub(crate) fn screens_for(&self, screens: &Value, off: &PartsOff) -> Value {
        let mut screens = self.switched.screens_for(screens, Some(off));
        // An entry of a world's menu names its switch itself. One the module doesn't declare is off.
        let on = |switch: &str| {
            self.switched.declared().iter().any(|d| d == switch)
                && !off.switches.iter().any(|s| s.split_once('.') == Some((self.module.as_str(), switch)))
        };
        // Asked with `get_mut`: indexing would put a null where a module has no worlds.
        for world in screens.get_mut("worlds").and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(menu) = world.get_mut("menu").and_then(Value::as_array_mut) {
                menu.retain(|entry| match entry.get(parental::FIELD) {
                    None => true,
                    Some(said) => said.as_str().is_some_and(|s| s.is_empty() || on(s)),
                });
            }
        }
        screens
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

/// What a module is about: its categories, and games when it scans them, whatever it says of itself.
pub(crate) fn about(m: &Manifest) -> Vec<String> {
    let mut about = m.categories.clone();
    let scans = m.extends.scan.as_ref().is_some_and(|s| s.library_kinds.iter().any(|k| k == GAMES));
    if scans && !about.iter().any(|c| c == GAMES) {
        about.push(GAMES.into());
    }
    about
}

/// Whether a module is about games.
pub(crate) fn about_games(m: &Manifest) -> bool {
    about(m).iter().any(|c| c == GAMES)
}

/// What is off for a person that can keep them from a module: the features that `limits` names beside the modules'
/// switches (as the server tells of them), games, and channels.
fn limits(p: &Person) -> Limits {
    let games = p.kinds_off.contains(&PersonKindsOff::Game);
    let is_off = |f: &Feature| (*f == Feature::Games && games) || p.limits.iter().any(|l| l == f.word());
    let channels = Channels {
        library: !p.channels_off.contains(&PersonChannelsOff::Library),
        tuner: !p.channels_off.contains(&PersonChannelsOff::Tuner),
    };
    Limits { off: Feature::ALL.into_iter().filter(is_off).collect(), channels: Some(channels), ..Limits::default() }
}

/// Whether a module isn't there at all for someone. The rule is [`Limits::keeps_from`].
pub(crate) fn kept_out(m: &Manifest, person: &Person) -> bool {
    limits(person).keeps_from(&m.id, &about(m))
}

impl Modules {
    /// Whether a person may use a part of a module that is on, by the switches a parent turned off. Asked before the
    /// module is, wherever something of its reaches a person.
    pub fn may_use(&self, id: &str, person: &Person, want: Want<'_>) -> Result<(), Problem> {
        let m = self.module_on(id)?;
        if kept_out(&m.manifest, person) {
            return Err(crate::views::off(id));
        }
        if m.guards.allow(&parts_off(person), want) { Ok(()) } else { Err(refused(want)) }
    }

    /// The modules a person may be told of by name: those that are on and that they aren't kept from. None: every module,
    /// also one that isn't on, as nothing a module could be about is off for them. Otherwise one that isn't on is one
    /// nobody can tell about, and it isn't told of.
    pub fn told(&self, person: &Person) -> Option<Vec<String>> {
        self.0.told(person)
    }
}

impl Inner {
    /// See [`Modules::told`].
    pub(crate) fn told(&self, person: &Person) -> Option<Vec<String>> {
        if !limits(person).keeps_from_some() {
            return None;
        }
        let running = self.running.read().unwrap_or_else(PoisonError::into_inner);
        Some(running.iter().filter(|(_, m)| !kept_out(&m.manifest, person)).map(|(id, _)| id.clone()).collect())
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
            assert!(g.allow(&PartsOff::default(), there), "{there:?}");
        }
        for not in [
            Want::View("guide"),
            Want::Page("watch"),
            Want::Source("tv.channels"),
            Want::Command("record"),
            Want::Entry("guide"),
            Want::Operation("tune"),
        ] {
            assert!(!g.allow(&PartsOff::default(), not), "{not:?}");
        }
    }

    #[test]
    fn what_is_only_for_a_kind_that_is_off_is_off_with_it() {
        let m: Manifest = serde_json::from_value(json!({"id": "tv", "views": {"pad": {"root": "p"}, "watch": {"root": "w"}},
            "extends": {"menus": [{"id": "pads", "label": "Pads", "menu": "add", "kinds": ["games"], "run": {"view": "pad"}}]}}))
        .unwrap();
        let g = Guards::new(&m, None, &[]);
        let child = parts_off(&Person { kinds_off: vec![PersonKindsOff::Game], ..Person::default() });
        assert!(!g.allow(&child, Want::View("pad")) && g.allow(&child, Want::View("watch")));
        assert!(g.manifest_for(&m, &child).extends.menus.is_empty());
        assert!(g.allow(&PartsOff::default(), Want::View("pad")));
    }

    #[test]
    fn what_a_module_is_about_and_its_channels_keep_someone_from_it() {
        let m = |v: Value| -> Manifest { serde_json::from_value(v).unwrap() };
        let fetch = m(json!({"id": "fetch", "categories": ["downloads"]}));
        let roms = m(json!({"id": "roms", "extends": {"scan": {"libraryKinds": ["games"]}}}));
        let tuner = m(json!({"id": "wittytuner", "categories": ["tv"]}));
        let shelf = m(json!({"id": "shelf", "categories": ["books"]}));
        let kept = |p: &Person| [&fetch, &roms, &tuner, &shelf].map(|m| kept_out(m, p));
        assert_eq!(kept(&Person::default()), [false; 4]);
        assert_eq!(
            kept(&Person { limits: vec!["downloads".into()], ..Person::default() }),
            [true, false, false, false]
        );
        let games = Person { kinds_off: vec![PersonKindsOff::Game], ..Person::default() };
        assert_eq!(kept(&games), [false, true, false, false], "it scans games, whatever it says");
        let channels = Person { channels_off: vec![PersonChannelsOff::Tuner], ..Person::default() };
        assert_eq!(kept(&channels), [false, false, true, false]);
    }

    #[test]
    fn a_module_without_worlds_keeps_its_screens_as_they_are() {
        let m: Manifest = serde_json::from_value(json!({"id": "tv"})).unwrap();
        let screens = json!({"sdui": "1", "module": "tv", "pages": []});
        assert_eq!(Guards::new(&m, None, &[]).screens_for(&screens, &PartsOff::default()), screens);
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
