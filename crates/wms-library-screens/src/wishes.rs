// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The pages of wishes: where people ask for what isn't here, and where an administrator answers.

use std::sync::Arc;

use serde_json::json;
use witty_screens::catalogue::{CommandSpec, SourceSpec};
use witty_screens::{self as ws, PropsExt};
use wms_core::Role;
use wms_library::Wish;
use wms_screens::{Ask, BoxFuture, Pages, SourceError};
use wms_words::isolate;

use crate::sofa::{asks, page, row, section, select};
use crate::{Answer, LibrarySources, failed};

const PREFIX: &str = "wishes/";
/// The source types answered here.
pub(crate) const TYPES: &[&str] = &["server.wishAsk", "server.wishesMine", "server.wishesAll", "server.wishAnswer"];

const KINDS: [(&str, &str); 6] = [
    ("film", "A film"),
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
                "mine" if may => {
                    // Named by the newest wish, so once one is on the list the form is a new one, with nothing in it.
                    let newest = self.0.library.my_wishes(&ask.viewer).await.ok();
                    let newest = newest.and_then(|w| w.iter().map(|w| w.id).max()).unwrap_or_default();
                    let mut s = vec![
                        words("about", "body", "Tell whoever runs this server what you would like to find here."),
                        form(&format!("ask-{newest}"), "wish.ask", "", "Ask for it", "server.wishAsk"),
                        list("mine", "Your wishes", "server.wishesMine", json!({}), "Nothing asked for yet."),
                    ];
                    if admin {
                        s.push(section(
                            "all",
                            "Button",
                            json!({"label": "Everyone's wishes", "to": "/page/wishes%2Fall"}),
                        ));
                    }
                    Some(page(id, "Wishes", "star", s))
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
                || matches!(kind, "server.wishAsk" | "server.wishesMine") && may_ask(self, ask).await)
            {
                return Err(SourceError::NotFound);
            }
            let items = match kind {
                "server.wishAsk" => vec![
                    row("kind", "What is it?", "", select("kind", "film", &KINDS)),
                    row("title", "What is it called?", "", field("title", "text", "", 200)),
                    row("year", "Which year is it from?", "If you know it.", field("year", "text", "", 4)),
                    row(
                        "note",
                        "Anything else?",
                        "Which version, or why you'd like it.",
                        field("note", "text", "", 500),
                    ),
                ],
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
        params: crate::sofa::params(&["item", "part"]),
        ..SourceSpec::default()
    };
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
