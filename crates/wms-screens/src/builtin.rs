// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The built-in pages as this server shows them: WittyScreens' own, with what this server can do and they don't ask for
//! yet. A page an administrator saved is left as they made it.

use serde_json::Value;
use witty_screens as ws;

/// What a search that found nothing says.
const NOTHING_FOUND: &str = "Nothing here matches that.";
/// What to try then.
const NOTHING_HINT: &str = "Check the spelling, or search for fewer words.";

/// A built-in page, by its ID.
pub(crate) fn stock_page(id: &str) -> Option<ws::Page> {
    ws::catalogue::stock_page(id).cloned().map(finished)
}

/// A built-in page with this server's additions.
pub(crate) fn finished(mut page: ws::Page) -> ws::Page {
    match page.id.as_str() {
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
    fn the_pages_stay_ones_the_checker_takes() {
        for id in ["detail-show", "search"] {
            let page = stock_page(id).expect("a built-in page");
            let wrong: Vec<_> = ws::validate_page(&page, &ws::ModuleSet::default())
                .into_iter()
                .filter(|i| i.severity == ws::Severity::Error)
                .collect();
            assert!(wrong.is_empty(), "{id}: {wrong:?}");
        }
    }
}
