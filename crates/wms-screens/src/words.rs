// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Which texts of a page, a menu or an answer are the server's own words, so they can be said in the language of
//! whoever asks.
//!
//! It goes by what each field is for, never by what a text looks like: a film may well be called "Settings". A page's
//! texts are changed before it is rendered, while its placeholders (`{user}`, `{library}`) still stand for the names
//! that go there, and so are those of the rows its data sources answer. What the renderer writes itself ("See all",
//! "42 min left") is changed afterwards, and only where the renderer writes it.
//!
//! Values, ids, routes, commands and the phrase someone has to type are never touched.

use std::collections::BTreeMap;

use serde_json::Value;
use witty_screens::{self as ws, Action, Answer, Control, Document, Facet, Item, Menu, Node, Page, Props, Section};
use wms_words::isolate;

/// Something that changes one text, or only looks at it.
pub type Each<'f> = dyn FnMut(&mut String) + 'f;

/// The genres everybody’s media shares. They are the server’s words; one of anybody’s own is a name.
const GENRES: [&str; 32] = [
    "Action",
    "Adult",
    "Adventure",
    "Animation",
    "Biography",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "Film-Noir",
    "History",
    "Horror",
    "Kids",
    "Music",
    "Musical",
    "Mystery",
    "News",
    "Politics",
    "Reality",
    "Romance",
    "Romantic Comedy",
    "Science Fiction",
    "Short",
    "Soap",
    "Sport",
    "TV Movie",
    "Talk",
    "Thriller",
    "War",
    "Western",
];

/// Says a genre in the person’s language; any other name stays as it is.
fn genre(name: &mut String, f: &mut Each<'_>) {
    if GENRES.contains(&name.as_str()) {
        f(name);
    }
}

/// The filters whose choices come from the media itself: a genre, a studio or a series is a name, not a word.
const NAMED_FACETS: [&str; 7] = ["genre", "studio", "network", "tag", "series", "service", "platform"];

/// What the renderer calls a property the page left out, by component and property.
const USUAL: [(&str, &str, &[&str]); 6] = [
    ("Credits", "title", &["Cast and crew"]),
    ("Dock", "title", &["Options"]),
    ("Form", "submitLabel", &["Save"]),
    ("SeasonList", "title", &["Episodes"]),
    ("Widget", "title", &["Continue watching", "Most watched", "Server", "Clock"]),
    ("", "emptyText", &["Nothing here yet"]),
];

/// The buttons the renderer gives a title.
const BUTTONS: [&str; 22] = [
    "More info",
    "Watch later",
    "In Watch later",
    "Continue reading",
    "Read again",
    "Read",
    "Read from the start",
    "Resume",
    "Play",
    "Play from the start",
    "Shuffle",
    "Add to queue",
    "Go to artist",
    "Mark watched",
    "Mark unwatched",
    "Download",
    "Share",
    "Play on…",
    "Watch party",
    "View",
    "Filter",
    "Jump to a letter",
];

/// The rest of what the renderer writes: labels, keys, lengths of time and counts.
const OTHERS: [&str; 23] = [
    "See all",
    "Show all",
    "Season {number}",
    "Sort: {choice}",
    "Filter: {number}",
    "Born {date}",
    "Died {date}",
    "{h} hr {m} min",
    "{h} hr",
    "{m} min",
    "{n} sec",
    "{time} left",
    "Select",
    "Back",
    "Options",
    "Search",
    "Tabs",
    "Page",
    "Top",
    "Dock",
    "Keys",
    "Settings",
    "Pages",
];

/// The menu's own headings and views of a library.
const MENU: [&str; 18] = [
    "Movies",
    "Shows",
    "Anime",
    "Music",
    "Audiobooks",
    "Podcasts",
    "Books",
    "Photos",
    "Games",
    "Discs",
    "Libraries",
    "Recently added",
    "Albums",
    "Artists",
    "All",
    "Top rated",
    "Newest releases",
    "You",
];

/// The counts the renderer writes, for one and for many.
pub const COUNTS: [(&str, &str); 4] = [
    ("{count} episode", "{count} episodes"),
    ("{count} track", "{count} tracks"),
    ("{count} album", "{count} albums"),
    ("{count} title", "{count} titles"),
];

/// Every text a page or the menu can show that is written in WittyScreens and not in this server: the built-in pages,
/// the catalogue's names for things, and what the renderer writes. The scanner of the server's texts asks for it.
pub fn screens_texts() -> Vec<String> {
    let catalogue = ws::catalogue::catalogue();
    let mut all: Vec<String> = BUTTONS.iter().chain(&OTHERS).chain(&MENU).map(|s| (*s).to_owned()).collect();
    // What the menu calls a library that shares its name with a module's page.
    all.push("{name} (library)".to_owned());
    all.extend(GENRES.map(str::to_owned));
    all.extend(crate::builtin::WORDS.iter().chain(crate::look_fit::WORDS).map(|s| (*s).to_owned()));
    all.extend(USUAL.iter().flat_map(|(_, _, texts)| *texts).map(|s| (*s).to_owned()));
    for page in &catalogue.stock_pages {
        page_texts(&mut crate::builtin::finished(page.clone()), &mut |s| all.push(s.clone()));
    }
    let menu = catalogue.stock_navigation.items.iter().map(|i| &i.label);
    let screens = catalogue.native_screens.iter().filter(|s| s.menu).map(|s| &s.label);
    let sources = catalogue.sources.iter().map(|s| &s.title);
    let parts = catalogue.components.iter().filter(|c| c.authored).map(|c| &c.label);
    let credits = catalogue.lists.credit_groups.iter().map(|o| &o.label);
    let sorts = ws::catalogue::component("FilterBar").and_then(|c| c.prop("sorts")).map(|p| &p.options);
    all.extend(menu.chain(screens).chain(sources).chain(parts).chain(credits).cloned());
    all.extend(sorts.into_iter().flatten().map(|o| o.label.clone()));
    all.retain(|s| !s.is_empty());
    all.sort_unstable();
    all.dedup();
    all
}

/// The words of a page as it is written, its placeholders still in them.
pub fn page_texts(page: &mut Page, f: &mut Each<'_>) {
    f(&mut page.title);
    for s in page.sections.iter_mut().chain(page.variants.iter_mut().flat_map(|v| &mut v.sections)) {
        section_texts(s, f);
    }
    if let Some(regions) = &mut page.regions {
        regions.status_bar.iter_mut().for_each(|i| f(&mut i.text));
        regions.system_dock.iter_mut().for_each(|d| f(&mut d.label));
    }
}

fn section_texts(section: &mut Section, f: &mut Each<'_>) {
    if let Some(spec) = ws::catalogue::component(&section.component) {
        // The catalogue says which properties are words. What a QR code stands for is called one too, and isn't.
        for p in spec.props.iter().filter(|p| matches!(p.kind.as_str(), "text" | "markdown") && p.name != "value") {
            text(&mut section.props, &p.name, f);
        }
    }
    // A genre's shelf is headed by the genre.
    let shelved = section.source.get("genre").and_then(Value::as_str).filter(|g| GENRES.contains(g));
    if let Some(name) = shelved
        && section.props.get("title").and_then(Value::as_str) == Some("{genre}")
    {
        section.props.insert("title".into(), name.into());
        text(&mut section.props, "title", f);
    }
    if let Some(Value::Object(button)) = section.props.get_mut("emptyAction") {
        text(button, "label", f);
    }
    section.children.iter_mut().for_each(|s| section_texts(s, f));
}

/// The words of a row or a card a source answered. Only a source of the server's own rows (`own`) has words in the
/// titles: anywhere else those are what somebody's media is called.
pub fn item_texts(item: &mut Item, own: bool, f: &mut Each<'_>) {
    if own {
        for s in [&mut item.title, &mut item.subtitle, &mut item.overview, &mut item.tagline, &mut item.trailing] {
            f(s);
        }
    }
    // A genre's own card.
    if item.id.starts_with("genre-") {
        genre(&mut item.title, f);
    }
    item.genres.iter_mut().for_each(|g| genre(g, f));
    item.badges.iter_mut().for_each(&mut *f);
    for a in &mut item.actions {
        f(&mut a.label);
        action_texts(a.action.as_mut(), f);
    }
    action_texts(item.action.as_mut(), f);
    if let Some(c) = &mut item.control {
        control_texts(c, f);
    }
}

fn control_texts(c: &mut Control, f: &mut Each<'_>) {
    for s in [&mut c.unit, &mut c.placeholder, &mut c.pattern_hint, &mut c.error, &mut c.why] {
        f(s);
    }
    for o in &mut c.options {
        f(&mut o.label);
        f(&mut o.hint);
    }
    action_texts(c.browse.as_mut(), f);
    action_texts(c.save.as_mut(), f);
}

fn action_texts(action: Option<&mut Action>, f: &mut Each<'_>) {
    if let Some(a) = action {
        f(&mut a.confirm);
    }
}

/// The words of a filter and of its choices.
pub fn facet_texts(facet: &mut Facet, f: &mut Each<'_>) {
    f(&mut facet.label);
    if facet.id == "genre" {
        facet.options.iter_mut().for_each(|o| genre(&mut o.label, f));
    } else if !NAMED_FACETS.contains(&facet.id.as_str()) {
        for o in &mut facet.options {
            f(&mut o.label);
            f(&mut o.hint);
        }
    }
}

/// The words a command answers with.
pub fn answer_texts(answer: &mut Answer, f: &mut Each<'_>) {
    f(&mut answer.message);
    answer.errors.values_mut().for_each(&mut *f);
    action_texts(answer.go.as_mut(), f);
    answer.replace.iter_mut().for_each(|n| node_texts(n, f));
}

/// The words of a node a command made itself. Its properties are named as a page's are.
fn node_texts(node: &mut Node, f: &mut Each<'_>) {
    let mut section =
        Section { component: node.component.clone(), props: std::mem::take(&mut node.props), ..Section::default() };
    section_texts(&mut section, f);
    node.props = section.props;
    node.children.iter_mut().for_each(|n| node_texts(n, f));
}

/// The menu's words. A library's entry and its drawer are called what somebody called the library.
pub fn menu_texts(menu: &mut Menu, f: &mut Each<'_>) {
    let mut names: Vec<String> = Vec::new();
    for e in &mut menu.items {
        f(&mut e.group);
        e.drawer.iter_mut().flat_map(|d| &mut d.views).for_each(|v| f(&mut v.label));
        if e.page == "library" {
            names.push(e.id.clone());
        } else {
            f(&mut e.label);
        }
    }
    for s in menu.personal.iter_mut().flat_map(|p| &mut p.sections) {
        // One that was hidden isn't among the entries, but a library's is always called `lib-` and its number.
        if !names.contains(&s.id) && !s.id.starts_with("lib-") {
            f(&mut s.title);
        }
    }
}

/// What the renderer wrote into a page itself.
pub fn rendered_texts(doc: &mut Document, page: &Page, f: &mut Each<'_>) {
    rendered_node(&mut doc.root, f);
    // The sections someone can arrange: one with no title of its own is called what its source or component is.
    let mut titled = BTreeMap::new();
    for s in page.sections.iter().chain(page.variants.iter().flat_map(|v| &v.sections)) {
        titled.insert(s.id.as_str(), !s.props.get("title").and_then(Value::as_str).unwrap_or_default().is_empty());
    }
    for s in doc.personal.iter_mut().flat_map(|p| &mut p.sections) {
        if titled.get(s.id.as_str()) == Some(&false) {
            f(&mut s.title);
        }
    }
}

fn rendered_node(node: &mut Node, f: &mut Each<'_>) {
    let props = &mut node.props;
    for (component, name, texts) in USUAL {
        if (component.is_empty() || component == node.component)
            && props.get(name).and_then(Value::as_str).is_some_and(|s| texts.contains(&s))
        {
            text(props, name, f);
        }
    }
    for name in ["seeAll", "more"] {
        if let Some(Value::Object(m)) = props.get_mut(name) {
            text(m, "label", f);
        }
    }
    match node.component.as_str() {
        "DetailHeader" => title_words(props, f),
        // The cards of a spotlight are drawn with the renderer's buttons and facts.
        "Hero" => node.children.iter_mut().for_each(|c| title_words(&mut c.props, f)),
        "Card" => {
            text(props, "remaining", f);
            // An episode's second line is how long it is, unless its source says something else.
            if props.get("style").and_then(Value::as_str) == Some("episode") {
                length(props, "subtitle", f);
            }
        }
        // So is the end of a song's row.
        "ListItem" if props.get("kind").and_then(Value::as_str) == Some("track") => length(props, "trailing", f),
        "FilterBar" => {
            text(props, "countText", f);
            if let Some(Value::Object(sort)) = props.get_mut("sort") {
                labels(sort, "options", f);
            }
        }
        "KeyLegend" => labels(props, "entries", f),
        "Credits" => labels(props, "groups", f),
        "SeasonList" => {
            for m in objects(props, "seasons") {
                let unnamed = format!("Season {}", m.get("number").unwrap_or(&Value::Null));
                if m.get("title").and_then(Value::as_str) == Some(&unnamed) {
                    text(m, "title", f);
                }
            }
        }
        // The controls of a dock, which the renderer makes from the filter bar.
        "Dock" => {
            for c in node.children.iter_mut().filter(|c| c.action.as_ref().is_some_and(|a| a.op == "control.open")) {
                // The order chosen now stands in its button, and is one of the server's words too.
                if let Some(Value::String(label)) = c.props.get_mut("label")
                    && let Some(mut order) = label.strip_prefix("Sort: ").map(str::to_owned)
                {
                    f(&mut order);
                    *label = format!("Sort: {}", isolate(&order));
                }
                text(&mut c.props, "label", f);
            }
        }
        _ => {}
    }
    node.children.iter_mut().for_each(|c| rendered_node(c, f));
}

/// A title's buttons, and those of its facts that are words: how long it is, how many it holds, when someone lived.
fn title_words(props: &mut Props, f: &mut Each<'_>) {
    labels(props, "actions", f);
    for m in objects(props, "facts") {
        if matches!(m.get("id").and_then(Value::as_str), Some("runtime" | "count" | "born" | "died" | "remaining")) {
            text(m, "value", f);
        }
    }
}

fn labels(props: &mut Props, name: &str, f: &mut Each<'_>) {
    objects(props, name).for_each(|m| text(m, "label", f));
}

fn objects<'p>(props: &'p mut Props, name: &str) -> impl Iterator<Item = &'p mut Props> {
    props.get_mut(name).and_then(Value::as_array_mut).into_iter().flatten().filter_map(Value::as_object_mut)
}

fn text(props: &mut Props, name: &str, f: &mut Each<'_>) {
    if let Some(Value::String(s)) = props.get_mut(name) {
        f(s);
    }
}

/// A property that is a length of time as the renderer writes it, and nothing else.
fn length(props: &mut Props, name: &str, f: &mut Each<'_>) {
    let is =
        |s: &str| s.starts_with(|c: char| c.is_ascii_digit()) && [" hr", " min", " sec"].iter().any(|e| s.ends_with(e));
    if props.get(name).and_then(Value::as_str).is_some_and(is) {
        text(props, name, f);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Marks each text it is given.
    fn mark(s: &mut String) {
        if !s.is_empty() {
            *s = format!("*{s}");
        }
    }

    #[test]
    fn an_answer_has_its_words_said_and_nothing_else() {
        let mut answer: Answer = serde_json::from_value(json!({
            "message": "Saved.",
            "tone": "success",
            "errors": {"password": "Type it twice."},
            "go": {"type": "copy", "params": {"text": "the link"}, "confirm": "Copy it?"},
            "replace": [{"type": "QR", "id": "q", "props": {"value": "secret", "label": "Scan it"}}],
        }))
        .expect("an answer");
        answer_texts(&mut answer, &mut mark);
        let said = serde_json::to_value(&answer).expect("JSON");
        assert_eq!((&said["message"], &said["errors"]["password"]), (&json!("*Saved."), &json!("*Type it twice.")));
        assert_eq!(said["replace"][0]["props"], json!({"value": "secret", "label": "*Scan it"}));
        assert_eq!((&said["go"]["params"]["text"], &said["tone"]), (&json!("the link"), &json!("success")));
    }

    #[test]
    fn a_film_keeps_its_title_and_a_genre_its_name() {
        let mut film = Item { title: "Settings".into(), badges: vec!["New".into()], ..Item::default() };
        item_texts(&mut film, false, &mut mark);
        assert_eq!((film.title.as_str(), film.badges[0].as_str()), ("Settings", "*New"));
        item_texts(&mut film, true, &mut mark);
        assert_eq!(film.title, "*Settings", "a row of the server's own");

        let facet = |id: &str| -> Facet {
            serde_json::from_value(json!({"id": id, "label": "Filter", "options": [{"value": "a", "label": "Action"}]}))
                .expect("a filter")
        };
        let (mut genre, mut watched) = (facet("genre"), facet("watched"));
        facet_texts(&mut genre, &mut mark);
        facet_texts(&mut watched, &mut mark);
        assert_eq!((genre.label.as_str(), genre.options[0].label.as_str()), ("*Filter", "*Action"));
        assert_eq!(watched.options[0].label, "*Action");
    }

    #[test]
    fn the_texts_of_witty_screens_are_known() {
        let all = screens_texts();
        assert!(all.iter().any(|s| s == "Settings") && all.iter().any(|s| s == "Continue watching"));
        assert!(all.iter().all(|s| !s.trim().is_empty()));
    }
}
