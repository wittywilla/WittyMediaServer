// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What a look draws differently that the catalogue's device profiles and looks don't say yet, put into what the server
//! sends so that every app draws the same: the sizes of its spotlight, headings, spotlight title and cards, and the
//! empty state of a page whose grid the look turns into a list.

use std::collections::HashSet;

use serde_json::{Value, json};
use witty_screens as ws;

/// A browser window at most this wide is drawn as a phone is.
const NARROW: i64 = 700;
/// And at most this wide, Compact's cards are a phone's.
const SMALL_CARDS: i64 = 520;

/// What an empty Collections page tells someone who may make one.
const MAKE_HINT: &str = "A smart playlist fills itself from a rule.";
const MAKE_LABEL: &str = "Make a smart playlist";

/// The words put on pages here, for the server's words.
pub(crate) const WORDS: &[&str] = &[MAKE_HINT, MAKE_LABEL];

/// Whether this device's window is at most `most` points wide, or is a phone.
fn narrow(layout: &ws::Layout, most: i64) -> bool {
    layout.form_factor == "phone"
        || (matches!(layout.form_factor.as_str(), "web" | "desktop") && (1..=most).contains(&layout.canvas.width))
}

/// Gives a device's profile the sizes of this look. A television's and a headset's text and spotlight are their own.
pub(crate) fn sizes(layout: &mut ws::Layout, look: &str) {
    if look == "compact" {
        small_cards(layout);
    }
    if matches!(layout.form_factor.as_str(), "tv" | "headset") {
        return;
    }
    let phone = narrow(layout, NARROW);
    let heading = match (look, phone) {
        ("lumen" | "stage", true) | ("marquee", _) => Some(17),
        ("lumen" | "stage", false) | ("bigpicture", true) => Some(20),
        ("bigpicture", false) => Some(24),
        ("compact", _) => Some(14),
        _ => None,
    };
    if let Some(size) = heading {
        layout.text.insert("title".into(), size);
    }
    if !matches!(look, "lumen" | "stage" | "bigpicture") {
        return;
    }
    // The spotlight's title grows with the window: 30 to 48.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let display = (21.6 + 0.022 * layout.window_width() as f64).round() as i64;
    layout.text.insert("display".into(), display.clamp(30, 48));
    let tablet = layout.form_factor == "tablet";
    let shape = match (look, phone, tablet) {
        ("lumen", true, _) => Some((5, 4)),
        ("stage", true, _) => Some((4, 5)),
        ("bigpicture", true, _) => Some((1, 1)),
        ("lumen" | "bigpicture", _, true) => Some((2, 1)),
        ("stage", _, true) => Some((3, 2)),
        ("stage", false, false) => Some((1600, 740)),
        _ => None,
    };
    if let Some((w, h)) = shape {
        layout.hero.height = ws::aspect_height(layout.hero.width, &format!("{w}/{h}"));
    }
}

/// Compact's posters and wide cards are small, and a grid of them has as many columns as fit.
fn small_cards(layout: &mut ws::Layout) {
    let (poster, wide) = match layout.form_factor.as_str() {
        "tv" => (168, 280),
        _ if narrow(layout, SMALL_CARDS) => (96, 168),
        _ => (124, 200),
    };
    for (style, width) in [("poster", poster), ("landscape", wide), ("tile", wide)] {
        if let Some(card) = layout.cards.get_mut(style) {
            card.width = [("s", width * 4 / 5), ("m", width), ("l", width * 5 / 4)]
                .into_iter()
                .map(|(size, w)| (size.to_owned(), w))
                .collect();
            card.columns = 0;
        }
    }
}

/// Keeps the empty states of a built-in page in a look that draws rows as lists (the renderer's change of a grid into a
/// list leaves them out), and tells someone who may make a collection how, where there is none.
pub(crate) fn page(page: &mut ws::Page, look: &ws::Experience, grown_up: bool) {
    if page.id == "collections" && grown_up {
        if let Some(all) = page.sections.iter_mut().find(|s| s.id == "all") {
            all.props.insert("emptyHint".into(), MAKE_HINT.into());
            all.props.insert("emptyAction".into(), json!({"label": MAKE_LABEL, "to": "/smart-list"}));
        }
    }
    if !look.pages.rows_as_lists {
        return;
    }
    let lists = std::iter::once(&mut page.sections).chain(page.variants.iter_mut().map(|v| &mut v.sections));
    for sections in lists {
        let keep = filtered(sections);
        saying_lists(sections, &keep);
    }
}

/// The grids filter bars drive, which stay grids.
fn filtered(sections: &[ws::Section]) -> HashSet<String> {
    let own = sections.iter().filter(|s| s.component == "FilterBar").filter_map(|s| s.props.get("target"));
    own.filter_map(Value::as_str)
        .map(str::to_owned)
        .chain(sections.iter().flat_map(|s| filtered(&s.children)))
        .collect()
}

/// Makes the lists of the rows and grids that say when they are empty, with what they say.
fn saying_lists(sections: &mut [ws::Section], keep: &HashSet<String>) {
    for s in sections {
        saying_lists(&mut s.children, keep);
        let says = s.props.get("empty").is_some_and(|e| e == "message");
        if !says || keep.contains(&s.id) || !matches!(s.component.as_str(), "Grid" | "Shelf") {
            continue;
        }
        s.component = "List".into();
        s.props.retain(|k, _| matches!(k.as_str(), "title" | "empty" | "emptyText" | "emptyHint" | "emptyAction"));
        s.props.insert("dense".into(), true.into());
    }
}

/// Big picture's tiles stand one to a row on a phone.
pub(crate) fn document(doc: &mut ws::Document, layout: &ws::Layout, look: &str) {
    if look == "bigpicture" && narrow(layout, NARROW) {
        one_column(&mut doc.root);
    }
}

fn one_column(node: &mut ws::Node) {
    if node.component == "Grid" && node.props.get("cardStyle").is_some_and(|s| s == "tile") {
        node.props.insert("columns".into(), 1.into());
    }
    node.children.iter_mut().for_each(one_column);
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn look(id: &str) -> &'static ws::Experience {
        ws::catalogue::experience(id).unwrap()
    }

    fn device(form_factor: &str, width: i64) -> ws::Layout {
        ws::profile_for(form_factor, "").with_viewport(&ws::Viewport { width, height: 800 })
    }

    fn fitted(look: &str, form_factor: &str, width: i64) -> ws::Layout {
        let mut layout = device(form_factor, width);
        sizes(&mut layout, look);
        layout
    }

    #[test]
    fn each_look_has_its_spotlight_and_headings() {
        for (id, shape, heading) in [("lumen", "5/4", 17), ("stage", "4/5", 17), ("bigpicture", "1/1", 20)] {
            for form_factor in ["phone", "web"] {
                let l = fitted(id, form_factor, 390);
                assert_eq!(l.hero.height, ws::aspect_height(l.hero.width, shape), "{id} {form_factor}");
                assert_eq!((l.text["title"], l.text["display"]), (heading, 30), "{id} {form_factor}");
            }
        }
        assert_eq!(fitted("classic", "phone", 390), device("phone", 390), "the others keep their sizes");
        for (id, heading, height) in [("lumen", 20, 620), ("stage", 20, 740), ("bigpicture", 24, 620)] {
            let l = fitted(id, "web", 1440);
            assert_eq!((l.text["title"], l.text["display"], l.hero.height), (heading, 48, height), "{id}");
            assert_eq!(fitted(id, "tv", 1920), device("tv", 1920), "{id} on a television");
        }
        assert_eq!(fitted("marquee", "web", 1440).text["title"], 17);
    }

    #[test]
    fn compacts_cards_are_small() {
        for (form_factor, width, poster) in [("web", 1440, 124), ("phone", 390, 96), ("tv", 1920, 168)] {
            let l = fitted("compact", form_factor, width);
            assert_eq!(l.cards["poster"].width["m"], poster, "{form_factor}");
            assert!(l.grid_columns("poster", "m") >= 3, "{form_factor}");
        }
    }

    /// A library that holds these.
    struct Holds(Vec<ws::Item>);

    impl ws::Resolver for Holds {
        fn items(&self, req: &ws::SourceRequest) -> Result<ws::SourceResult, ws::SourceError> {
            let all = req.source.get("type").is_some_and(|t| t == "collections" || t == "browse");
            let items = if all { self.0.clone() } else { Vec::new() };
            Ok(ws::SourceResult { total: items.len(), items, ..ws::SourceResult::default() })
        }

        fn each(&self, _: &str, _: &[String], _: usize) -> Result<Vec<ws::Each>, ws::SourceError> {
            Ok(Vec::new())
        }

        fn subject(&self) -> Result<ws::Item, ws::SourceError> {
            Err(ws::SourceError::NotFound)
        }

        fn seasons(&self, _: &str) -> Result<Vec<ws::Item>, ws::SourceError> {
            Ok(Vec::new())
        }

        fn facets(&self, _: &str, _: &[String]) -> Result<Vec<ws::Facet>, ws::SourceError> {
            Ok(Vec::new())
        }
    }

    fn rendered(id: &str, stock: &str, holds: Vec<ws::Item>, grown_up: bool) -> ws::Document {
        let mut shown = crate::builtin::stock_page(stock).unwrap();
        page(&mut shown, look(id), grown_up);
        let holds = Holds(holds);
        let ctx = ws::RenderContext {
            profile: fitted(id, "phone", 390),
            vars: [("library".to_owned(), "1".to_owned())].into(),
            experience: Some(look(id)),
            resolver: Some(&holds),
            profile_kind: "adult".into(),
            ..ws::RenderContext::default()
        };
        let mut doc = ws::render(&shown, &ctx).unwrap();
        document(&mut doc, &ctx.profile, id);
        doc
    }

    fn found<'a>(node: &'a ws::Node, test: &dyn Fn(&ws::Node) -> bool) -> Option<&'a ws::Node> {
        if test(node) { Some(node) } else { node.children.iter().find_map(|c| found(c, test)) }
    }

    #[test]
    fn every_looks_empty_collections_page_says_so() {
        for e in ws::catalogue::catalogue().experiences.iter() {
            let says = |n: &ws::Node| n.props.get("emptyText").is_some_and(|t| t == "No collections yet.");
            let doc = rendered(&e.id, "collections", Vec::new(), true);
            let empty = found(&doc.root, &says).unwrap_or_else(|| panic!("{} says nothing", e.id));
            assert!(empty.props.contains_key("emptyAction"), "{}", e.id);
            let doc = rendered(&e.id, "collections", Vec::new(), false);
            assert!(!found(&doc.root, &says).unwrap().props.contains_key("emptyAction"), "{}", e.id);
        }
    }

    #[test]
    fn big_pictures_tiles_are_one_to_a_row_on_a_phone() {
        let one = vec![ws::Item { id: "1".into(), kind: "movie".into(), title: "A".into(), ..ws::Item::default() }];
        let doc = rendered("bigpicture", "library-movies", one, true);
        let grid = found(&doc.root, &|n| n.component == "Grid").expect("a grid");
        assert_eq!(grid.props["columns"], 1);
    }
}
