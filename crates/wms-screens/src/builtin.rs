// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The built-in pages as this server shows them: WittyScreens' own, with what this server can do and they don't ask for
//! yet. A page an administrator saved is left as they made it.

use serde_json::{Value, json};
use witty_screens as ws;

/// What a search that found nothing says.
const NOTHING_FOUND: &str = "Nothing here matches that.";
/// What to try then.
const NOTHING_HINT: &str = "Check the spelling, or search for fewer words.";

/// Home's greeting. The renderer says `{greeting}` by the time of day, and `{user}` is the profile's name.
const GREETING: &str = "{greeting}, {user}";

/// The row of what the live-TV modules say is on.
const ON_TV_NOW: &str = "On TV now";

/// The orders of a games library that are the server's own.
const LAST_PLAYED: &str = "Last played";
const PLATFORM: &str = "Platform";

/// The server's words this file puts on pages that a page's own texts don't show the words' scanner.
pub(crate) const WORDS: &[&str] = &[ON_TV_NOW, LAST_PLAYED, PLATFORM];

/// Whether a page or one of its sections already shows this source.
fn shows(sections: &[ws::Section], kind: &str) -> bool {
    sections.iter().any(|s| s.source.get("type").is_some_and(|t| t == kind) || shows(&s.children, kind))
}

/// Puts what is on TV on a built-in Home: a row for every module source offered for home screens (`topShelf`) that
/// gives channels, after what the person was in the middle of. No module is named; with none there is no row. Whoever
/// is kept from a module has none of its sources in `ui`, and each row is answered within the profile's limits.
pub(crate) fn on_tv_now(page: &mut ws::Page, ui: &ws::ModuleSet) {
    if page.id != "home" {
        return;
    }
    let live: Vec<_> = ui.top_shelf().filter(|s| s.yields.iter().any(|y| y == "channel")).collect();
    let lists = std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections));
    for sections in lists {
        let found = |id: &str| sections.iter().position(|s| s.id == id);
        let mut at = found("jump").map(|n| n + 1).or_else(|| found("recent")).unwrap_or(sections.len());
        for (n, source) in live.iter().enumerate() {
            if shows(sections, &source.kind) {
                continue;
            }
            // Only the first is called "On TV now"; a second module's row has its own name.
            let title = if n == 0 { ON_TV_NOW } else { &source.label };
            let id = format!("tv-now-{}", source.kind.replace('.', "-"));
            let mut row = section(&id, "Shelf", json!({"title": title}), json!({"type": source.kind}));
            row.scope = source.kind.split_once('.').map(|(module, _)| module.to_owned()).unwrap_or_default();
            sections.insert(at, row);
            at += 1;
        }
    }
}

/// A section made here: a component with its properties and, when it has one, what it shows.
fn section(id: &str, component: &str, props: Value, source: Value) -> ws::Section {
    let object = |v: Value| match v {
        Value::Object(o) => o,
        _ => ws::Props::default(),
    };
    ws::Section {
        id: id.into(),
        component: component.into(),
        props: object(props),
        source: object(source),
        ..ws::Section::default()
    }
}

/// Whether a page already has a section with this ID, at its top level.
fn has(page: &ws::Page, id: &str) -> bool {
    page.sections.iter().any(|s| s.id == id)
}

/// Puts the greeting at the top of Home, and of each of its variants.
fn greets(page: &mut ws::Page) {
    if has(page, "greeting") {
        return;
    }
    let hello = section("greeting", "Text", json!({"text": GREETING, "role": "pageTitle"}), Value::Null);
    for variant in &mut page.variants {
        variant.sections.insert(0, hello.clone());
    }
    page.sections.insert(0, hello);
}

/// Gives a games library its orders: its grid follows a bar that sorts by name, year, when added, when last played
/// and platform.
fn games_in_order(page: &mut ws::Page) {
    let Some(at) = page.sections.iter().position(|s| s.id == "all" && s.component == "Grid") else { return };
    if has(page, "filters") {
        return;
    }
    let source = &mut page.sections[at].source;
    for (name, value) in [("type", json!("browse")), ("filterable", json!(true)), ("sort", json!("title"))] {
        source.insert(name.into(), value);
    }
    let orders = json!({
        "fields": [],
        "sorts": ["title", "year", "added"],
        "ownSorts": [
            {"value": "played", "label": LAST_PLAYED, "descFirst": true},
            {"value": "platform", "label": PLATFORM},
        ],
        "target": "all",
    });
    page.sections.insert(at, section("filters", "FilterBar", orders, Value::Null));
}

/// A built-in page, by its ID.
pub(crate) fn stock_page(id: &str) -> Option<ws::Page> {
    ws::catalogue::stock_page(id).cloned().map(finished)
}

/// A built-in page with this server's additions.
pub(crate) fn finished(mut page: ws::Page) -> ws::Page {
    match page.id.as_str() {
        "home" => greets(&mut page),
        "library-games" => games_in_order(&mut page),
        // A show can be sent to another device, as a film and an episode can: its next episode plays there.
        "detail-show" => {
            for header in page.sections.iter_mut().filter(|s| s.component == "DetailHeader") {
                if let Some(Value::Array(actions)) = header.props.get_mut("actions")
                    && !actions.iter().any(|a| a == "playOn")
                {
                    actions.push("playOn".into());
                }
            }
        }
        "search" => page.sections.iter_mut().for_each(says_nothing_found),
        _ => {}
    }
    page
}

/// Has the rows of what was found say so when there is nothing in them.
fn says_nothing_found(section: &mut ws::Section) {
    let searches = section.source.get("type").is_some_and(|t| t == "search");
    if searches && !section.props.contains_key("empty") {
        for (name, value) in [("empty", "message"), ("emptyText", NOTHING_FOUND), ("emptyHint", NOTHING_HINT)] {
            section.props.insert(name.into(), value.into());
        }
    }
    section.children.iter_mut().for_each(says_nothing_found);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shows_page_offers_another_device_once() {
        let page = finished(stock_page("detail-show").expect("a show has a page"));
        let header = page.sections.iter().find(|s| s.component == "DetailHeader").expect("a header");
        let actions = header.props["actions"].as_array().expect("actions");
        assert_eq!(actions.iter().filter(|a| *a == "playOn").count(), 1);
    }

    /// Modules that offer these sources, as (module, name, what it gives, whether for home screens).
    fn modules(sources: &[(&str, &str, &str, bool)]) -> ws::ModuleSet {
        ws::ModuleSet::new(
            sources
                .iter()
                .map(|(module, name, gives, offered)| {
                    serde_json::from_value(json!({"sdui": ws::VERSION, "module": module, "sources": [{
                        "type": format!("{module}.{name}"), "label": name, "yields": [gives], "cardStyle": "channel",
                        "topShelf": offered}]}))
                    .expect("a module's screens")
                })
                .collect(),
        )
    }

    #[test]
    fn home_has_what_is_on_tv_only_when_a_module_offers_it() {
        let home = || finished(stock_page("home").expect("home"));
        let none = modules(&[("shelf", "new", "movie", true), ("quiet", "channels", "channel", false)]);
        let mut page = home();
        on_tv_now(&mut page, &none);
        assert_eq!(page.sections, home().sections);
        on_tv_now(&mut page, &modules(&[("aerial", "now", "channel", true)]));
        let at = page.sections.iter().position(|s| s.id == "tv-now-aerial-now").expect("a row");
        assert_eq!(page.sections[at - 1].id, "jump");
        assert_eq!(page.sections[at].props["title"], ON_TV_NOW);
        on_tv_now(&mut page, &modules(&[("aerial", "now", "channel", true)]));
        assert_eq!(page.sections.iter().filter(|s| s.id.starts_with("tv-now-")).count(), 1);
    }

    #[test]
    fn home_greets_once() {
        let page = finished(stock_page("home").expect("home"));
        assert_eq!(page.sections.iter().filter(|s| s.id == "greeting").count(), 1);
        assert_eq!(page.sections[0].id, "greeting");
    }

    #[test]
    fn the_pages_stay_ones_the_checker_takes() {
        for id in ["home", "library-games", "detail-show", "search"] {
            let page = stock_page(id).expect("a built-in page");
            let wrong: Vec<_> = ws::validate_page(&page, &ws::ModuleSet::default())
                .into_iter()
                .filter(|i| i.severity == ws::Severity::Error)
                .collect();
            assert!(wrong.is_empty(), "{id}: {wrong:?}");
        }
    }
}
