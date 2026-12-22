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

/// A built-in page, by its ID.
pub(crate) fn stock_page(id: &str) -> Option<ws::Page> {
    ws::catalogue::stock_page(id).cloned().map(finished)
}

/// A built-in page with this server's additions.
pub(crate) fn finished(mut page: ws::Page) -> ws::Page {
    match page.id.as_str() {
        "home" => greets(&mut page),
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

    #[test]
    fn home_greets_once() {
        let page = finished(stock_page("home").expect("home"));
        assert_eq!(page.sections.iter().filter(|s| s.id == "greeting").count(), 1);
        assert_eq!(page.sections[0].id, "greeting");
    }

    #[test]
    fn the_pages_stay_ones_the_checker_takes() {
        for id in ["home", "detail-show", "search"] {
            let page = stock_page(id).expect("a built-in page");
            let wrong: Vec<_> = ws::validate_page(&page, &ws::ModuleSet::default())
                .into_iter()
                .filter(|i| i.severity == ws::Severity::Error)
                .collect();
            assert!(wrong.is_empty(), "{id}: {wrong:?}");
        }
    }
}
