// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages of wishes: where people ask for what isn't here, and where an administrator answers.

use std::sync::Arc;

use serde_json::json;
use witty_screens::catalogue::{CommandSpec, SourceSpec};
use witty_screens::{self as ws, PropsExt};
use wms_core::{Limits, Role};
use wms_library::Wish;
use wms_screens::{Ask, BoxFuture, Pages, SourceError, wish_address};
use wms_words::isolate;

use crate::sofa::{asks, page, row, section, select};
use crate::{Answer, LibrarySources, failed};

const PREFIX: &str = "wishes/";
/// The source types answered here.
pub(crate) const TYPES: &[&str] =
    &["server.wishAsk", "server.wishSuggest", "server.wishesMine", "server.wishesAll", "server.wishAnswer"];

const KINDS: [(&str, &str); 6] = [
    ("film", "A movie"),
    ("show", "A show"),
    ("album", "An album"),
    ("book", "A book"),
    ("game", "A game"),
    ("other", "Something else"),
];

/// Whether this person may ask: everyone but a guest, while the owner has it on.
pub(crate) async fn may_ask(sources: &LibrarySources, ask: &Ask) -> bool {
    ask.viewer.account.role != Role::Guest && sources.core.settings().await.is_ok_and(|s| s.wishes)
}

/// The most titles suggested; two more rows go under them.
const SUGGESTED: usize = 6;

/// Whether titles may be looked up for someone who may ask. Nothing is known of what a title found by name is rated, so
/// only a grown-up with no limit at all is shown any.
fn may_look_up(role: Role, limits: &Limits) -> bool {
    role.is_adult() && limits.is_none()
}

/// What the form starts with, from what follows `mine/` in the page's ID: `<kind>/<year>/<title>`.
#[derive(Debug, Default, PartialEq, Eq)]
struct Prefill {
    kind: String,
    year: String,
    title: String,
}

impl Prefill {
    fn read(rest: &str) -> Prefill {
        let mut parts = rest.splitn(3, '/');
        let kind = parts.next().unwrap_or_default();
        let year = parts.next().and_then(|y| y.parse::<i32>().ok()).filter(|y| (1800..3000).contains(y));
        let title = decoded(parts.next().unwrap_or_default());
        Prefill {
            kind: KINDS.iter().find(|(k, _)| *k == kind).map_or("film", |(k, _)| k).to_owned(),
            year: year.map(|y| y.to_string()).unwrap_or_default(),
            title: title.chars().filter(|c| !c.is_control()).take(200).collect::<String>().trim().to_owned(),
        }
    }
}

/// Text out of an address. What isn't text once decoded is nothing.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&b) = bytes.get(at) {
        let hex = bytes.get(at + 1..at + 3).filter(|h| b == b'%' && h.iter().all(u8::is_ascii_hexdigit));
        let byte = hex.and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match byte {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(b);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_default()
}

fn field(name: &str, input: &str, placeholder: &str, most: i64) -> ws::Control {
    ws::Control {
        kind: "field".into(),
        name: name.into(),
        value: Some("".into()),
        input: input.into(),
        placeholder: placeholder.into(),
        max_length: most,
        ..ws::Control::default()
    }
}

fn words(id: &str, role: &str, text: &str) -> ws::Section {
    section(id, "Text", json!({"text": text, "role": role, "format": "plain"}))
}

fn list(id: &str, title: &str, kind: &str, source: serde_json::Value, empty: &str) -> ws::Section {
    let props = json!({"title": title, "headingStyle": "plain", "empty": "message", "emptyText": empty});
    asks(section(id, "List", props), kind, source)
}

fn form(id: &str, op: &str, item: &str, submit: &str, kind: &str) -> ws::Section {
    let mut props = json!({"op": op, "submitLabel": submit});
    if !item.is_empty() {
        props["item"] = item.into();
    }
    let rows = section(&format!("{id}-rows"), "List", json!({"headingStyle": "plain"}));
    ws::Section { children: vec![asks(rows, kind, json!({"item": item}))], ..section(id, "Form", props) }
}

pub(crate) struct WishPages(pub(crate) Arc<LibrarySources>);

impl Pages for WishPages {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            let admin = ask.viewer.is_admin();
            let may = may_ask(&self.0, ask).await;
            Ok(match id.strip_prefix(PREFIX).unwrap_or_default() {
                mine if may && (mine == "mine" || mine.starts_with("mine/")) => {
                    // Named by the newest wish, so once one is on the list the form is a new one, with nothing in it.
                    let newest = self.0.library.my_wishes(&ask.viewer).await.ok();
                    let newest = newest.and_then(|w| w.into_iter().max_by_key(|w| w.id));
                    let mut start = mine.strip_prefix("mine/").unwrap_or_default();
                    // Once what was filled in is the newest wish it has been sent, and the form is empty again.
                    if newest.as_ref().is_some_and(|w| w.title == Prefill::read(start).title) {
                        start = "";
                    }
                    let newest = newest.map(|w| w.id).unwrap_or_default();
                    let mut s =
                        vec![words("about", "body", "Tell whoever runs this server what you would like to find here.")];
                    let account = &ask.viewer.account;
                    if may_look_up(account.role, &ask.viewer.limits)
                        && let Some(lookup) = &self.0.lookup
                        && lookup.on().await
                    {
                        let props = json!({"placeholder": "Type a name to find it", "target": "suggest",
                            "minLength": 2, "debounceMs": 250});
                        s.push(section("suggest-find", "SearchBox", props));
                        s.push(list(
                            "suggest",
                            "",
                            "server.wishSuggest",
                            json!({"filterable": true}),
                            "Type two letters of a name to see suggestions.",
                        ));
                    }
                    let mut asked = form(&format!("ask-{newest}"), "wish.ask", "", "Ask for it", "server.wishAsk");
                    if !start.is_empty() {
                        asked.children[0].source.insert("part".into(), start.into());
                    }
                    s.push(asked);
                    s.push(list("mine", "Your wishes", "server.wishesMine", json!({}), "Nothing asked for yet."));
                    let all = json!({"label": "Everyone's wishes", "to": "/page/wishes%2Fall", "variant": "secondary"});
                    let actions = if admin { vec![section("all", "Button", all)] } else { Vec::new() };
                    Some(ws::Page { actions, ..page(id, "Wishes", "star", s) })
                }
                "all" if admin => {
                    let allow = json!({"part": "allow"});
                    let mut switch = form("allow", "wish.allow", "", "Save", "server.wishAnswer");
                    switch.children[0].source.extend(allow.as_object().cloned().unwrap_or_default());
                    Some(page(
                        id,
                        "Everyone's wishes",
                        "star",
                        vec![list("all", "", "server.wishesAll", json!({}), "Nobody has asked for anything."), switch],
                    ))
                }
                rest if admin => match rest.strip_prefix("answer/").and_then(|n| n.parse::<i64>().ok()) {
                    Some(n) => self.answer(ask, id, n).await,
                    None => None,
                },
                _ => None,
            })
        })
    }
}

impl WishPages {
    async fn answer(&self, ask: &Ask, id: &str, number: i64) -> Option<ws::Page> {
        let all = self.0.library.all_wishes(&ask.viewer).await.ok()?;
        let wish = all.into_iter().find(|w| w.id == number)?;
        let mut s =
            vec![words("title", "heading", &isolate(&wish.title)), words("who", "caption", &about(&wish, true))];
        if !wish.note.is_empty() {
            s.push(words("note", "body", &isolate(&wish.note)));
        }
        if wish.state != "here" {
            s.push(form("answer", "wish.answer", &number.to_string(), "Answer", "server.wishAnswer"));
        }
        Some(page(id, "A wish", "star", s))
    }
}

/// What it is, and to an administrator who asked.
fn about(w: &Wish, who: bool) -> String {
    let kind = KINDS.iter().find(|(k, _)| *k == w.kind).map_or("Something else", |(_, l)| l);
    let year = w.year.map(|y| format!(" \u{b7} {y}")).unwrap_or_default();
    let who = if who { format!(" \u{b7} {}", isolate(&w.who)) } else { String::new() };
    format!("{kind}{year}{who}")
}

fn said(state: &str) -> &'static str {
    match state {
        "yes" => "Yes, it is coming",
        "no" => "No",
        "here" => "It is here",
        _ => "Waiting for an answer",
    }
}

fn action(id: &str, label: &str, does: ws::Action) -> ws::ItemAction {
    ws::ItemAction { id: id.into(), label: label.into(), action: Some(does), ..ws::ItemAction::default() }
}

impl LibrarySources {
    pub(crate) fn wishes<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            let kind = req.source.text("type");
            if !(ask.viewer.is_admin()
                || matches!(kind, "server.wishAsk" | "server.wishSuggest" | "server.wishesMine")
                    && may_ask(self, ask).await)
            {
                return Err(SourceError::NotFound);
            }
            let items = match kind {
                "server.wishAsk" => {
                    let part = req.source.text("part");
                    let start = if part.is_empty() { Prefill::default() } else { Prefill::read(part) };
                    let filled = |name: &str, placeholder: &str, most: i64, value: &str| {
                        let mut control = field(name, "text", placeholder, most);
                        control.value = Some(value.into());
                        control
                    };
                    let kind = if start.kind.is_empty() { "film" } else { &start.kind };
                    vec![
                        row("kind", "What is it?", "", select("kind", kind, &KINDS)),
                        row("title", "What is it called?", "", filled("title", "", 200, &start.title)),
                        row("year", "Which year is it from?", "If you know it.", filled("year", "", 4, &start.year)),
                        row(
                            "note",
                            "Anything else?",
                            "Which version, or why you'd like it.",
                            field("note", "text", "", 500),
                        ),
                    ]
                }
                "server.wishSuggest" => {
                    let all = crate::sources::merged(&req.source, &req.filter);
                    self.suggestions(ask, all.text("search")).await
                }
                "server.wishesMine" => {
                    let mine = self.library.my_wishes(&ask.viewer).await.map_err(failed)?;
                    mine.iter().map(own).collect()
                }
                "server.wishesAll" => {
                    let all = self.library.all_wishes(&ask.viewer).await.map_err(failed)?;
                    all.iter().map(everyones).collect()
                }
                _ if req.source.text("part") == "allow" => {
                    let on = self.core.settings().await.is_ok_and(|s| s.wishes);
                    let switch = ws::Control {
                        kind: "switch".into(),
                        name: "on".into(),
                        value: Some(on.into()),
                        ..ws::Control::default()
                    };
                    vec![row("on", "People may ask for titles", "Everyone but guests.", switch)]
                }
                _ => {
                    let id = req.source.id("item").parse::<i64>().map_err(|_| SourceError::NotFound)?;
                    let all = self.library.all_wishes(&ask.viewer).await.map_err(failed)?;
                    let wish = all.into_iter().find(|w| w.id == id).ok_or(SourceError::NotFound)?;
                    let answer = if wish.state == "no" { "no" } else { "yes" };
                    let mut why = field("reply", "text", "", 500);
                    why.value = Some(wish.reply.into());
                    vec![
                        row(
                            "answer",
                            "Your answer",
                            "",
                            select("answer", answer, &[("yes", "Yes, it is coming"), ("no", "No")]),
                        ),
                        row("reply", "A word with it", "They read it beside your answer.", why),
                    ]
                }
            };
            Ok(crate::sources::cut(items, &req))
        })
    }
}

impl LibrarySources {
    /// The rows under the search box: what the words may mean, then the words as they are, then the empty form.
    async fn suggestions(&self, ask: &Ask, typed: &str) -> Vec<ws::Item> {
        let typed: String = typed.trim().chars().take(100).collect();
        let account = &ask.viewer.account;
        let Some(lookup) = &self.lookup else { return Vec::new() };
        if typed.chars().count() < 2 || !may_look_up(account.role, &ask.viewer.limits) {
            return Vec::new();
        }
        let choice = |id: String, title: String, subtitle: String, route: String| ws::Item {
            id,
            kind: "view".into(),
            title,
            subtitle,
            route,
            ..ws::Item::default()
        };
        let found = lookup.suggest(account.id, typed.clone()).await;
        let mut rows: Vec<ws::Item> = found
            .into_iter()
            .take(SUGGESTED)
            .enumerate()
            .map(|(n, f)| {
                let (kind, label) = if f.show { ("show", "A show") } else { ("film", "A movie") };
                let year = f.year.map(|y| format!("{y} \u{b7} ")).unwrap_or_default();
                let route = wish_address(kind, f.year.unwrap_or_default(), &f.title);
                let mut row = choice(format!("found-{n}"), isolate(&f.title), format!("{year}{label}"), route);
                if !f.picture.is_empty() {
                    row.images.insert("poster".into(), f.picture);
                }
                row
            })
            .collect();
        rows.push(choice(
            "typed".into(),
            isolate(&typed),
            "Ask for it as you typed it".into(),
            wish_address("any", 0, &typed),
        ));
        rows.push(choice("else".into(), "Wish for something else".into(), String::new(), "/page/wishes%2Fmine".into()));
        rows
    }
}

fn own(w: &Wish) -> ws::Item {
    let state = match w.reply.is_empty() {
        true => said(&w.state).to_owned(),
        false => format!("{} \u{b7} {}", said(&w.state), isolate(&w.reply)),
    };
    ws::Item {
        id: format!("wish-{}", w.id),
        kind: "view".into(),
        title: isolate(&w.title),
        subtitle: format!("{} \u{b7} {state}", about(w, false)),
        route: w.item.map(|i| format!("/item/{i}")).unwrap_or_default(),
        actions: vec![action("drop", "Take it off the list", ws::Action::command("wish.drop", w.id.to_string()))],
        ..ws::Item::default()
    }
}

fn everyones(w: &Wish) -> ws::Item {
    let state = match (w.state.as_str(), w.item) {
        ("asked" | "yes" | "no", Some(_)) => "It is here, but not open to this person",
        (state, _) => said(state),
    };
    let id = w.id.to_string();
    let mut actions = Vec::new();
    if w.state == "asked" {
        actions.push(action(
            "yes",
            "Yes, it is coming",
            ws::Action::command("wish.answer", id.clone()).with("answer", "yes"),
        ));
    }
    if let Some(item) = w.item {
        actions.push(action("open", "Go to the title", ws::Action::navigate(format!("/item/{item}"))));
    }
    actions.push(action("drop", "Take it off the list", ws::Action::command("wish.drop", id)));
    ws::Item {
        id: format!("wish-{}", w.id),
        kind: "view".into(),
        title: isolate(&w.title),
        subtitle: format!("{} \u{b7} {state}", about(w, true)),
        route: format!("/page/wishes%2Fanswer%2F{}", w.id),
        actions,
        ..ws::Item::default()
    }
}

/// The pages' data sources and commands.
pub(crate) fn declaration() -> ws::ModuleUi {
    let source = |kind: &str, label: &str| SourceSpec {
        kind: kind.into(),
        label: label.into(),
        yields: vec!["view".into()],
        card_style: "tile".into(),
        params: crate::sofa::params(&["item", "part", "search"]),
        ..SourceSpec::default()
    };
    let mut suggest = source("server.wishSuggest", "Titles to wish for");
    suggest.params.push(ws::catalogue::PropSpec {
        name: "filterable".into(),
        kind: "bool".into(),
        label: "filterable".into(),
        ..Default::default()
    });
    let command = |op: &str, label: &str, what: &str| CommandSpec {
        op: op.into(),
        label: label.into(),
        description: what.into(),
        ..CommandSpec::default()
    };
    ws::ModuleUi {
        sdui: ws::VERSION,
        module: wms_screens::SERVER.into(),
        sources: vec![
            source("server.wishAsk", "What someone asks for"),
            suggest,
            source("server.wishesMine", "Your wishes"),
            source("server.wishesAll", "Everyone's wishes"),
            source("server.wishAnswer", "The answer to a wish"),
        ],
        commands: vec![
            command("wish.ask", "Ask for it", "Puts a title on the list of wishes (kind, title, year, note)."),
            command("wish.drop", "Take it off the list", "Takes a wish back (item)."),
            command("wish.answer", "Answer", "Answers a wish (item, answer: yes or no, reply)."),
            command("wish.allow", "Save", "Says whether people may ask for titles (on)."),
        ],
        ..ws::ModuleUi::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_grown_ups_with_no_limit_look_titles_up() {
        let open = Limits::default();
        assert!(may_look_up(Role::Adult, &open));
        assert!(may_look_up(Role::Admin, &open));
        assert!(!may_look_up(Role::Kids, &open));
        assert!(!may_look_up(Role::Guest, &open));
        let limited = Limits { libraries: Some(Default::default()), ..Limits::default() };
        assert!(!may_look_up(Role::Adult, &limited));
    }

    #[test]
    fn the_form_is_filled_from_the_address_safely() {
        let read = Prefill::read("show/2019/A%20%2F%20B%3F");
        assert_eq!((read.kind.as_str(), read.year.as_str(), read.title.as_str()), ("show", "2019", "A / B?"));
        let odd = Prefill::read("nothing/0/%FF");
        assert_eq!((odd.kind.as_str(), odd.year.as_str(), odd.title.as_str()), ("film", "", ""));
        assert_eq!(decoded("100% %+1"), "100% %+1");
        assert_eq!(Prefill::read(&format!("any/0/{}", "a".repeat(400))).title.len(), 200);
    }
}
