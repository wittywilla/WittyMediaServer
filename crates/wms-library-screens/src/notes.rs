// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A title left for someone else here: the page that sends it, and the row on Home where it arrives.

use std::sync::Arc;

use serde_json::json;
use witty_screens::catalogue::{CommandSpec, SourceSpec};
use witty_screens::{self as ws, PropsExt};
use wms_library::{ItemKind, MAX_NOTE_LINE, TitleNote};
use wms_screens::{Ask, BoxFuture, Pages, SourceError};
use wms_words::isolate;

use crate::sofa::{asks, page, row, section, select};
use crate::{Answer, LibrarySources, failed};

const PREFIX: &str = "note/";
/// The source types answered here.
pub(crate) const TYPES: &[&str] = &["server.notesForMe", "server.noteAsk", "server.theTitle"];

/// The title a page is about, with its picture and what is known of it, at the top of that page.
pub(crate) fn the_title(item: i64) -> ws::Section {
    let row = section("the-title", "List", json!({"headingStyle": "plain"}));
    asks(row, "server.theTitle", json!({"item": item.to_string()}))
}

pub(crate) struct NotePages(pub(crate) Arc<LibrarySources>);

impl Pages for NotePages {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            let Some(item) = id.strip_prefix(PREFIX).and_then(|n| n.parse::<i64>().ok()) else { return Ok(None) };
            // Not there for a guest, for a title they can't open, or when there is nobody to choose.
            if self.0.library.note_people(&ask.viewer, item).await.map_or(true, |p| p.is_empty()) {
                return Ok(None);
            }
            let about = the_title(item);
            let item = item.to_string();
            let mut form = section("note", "Form", json!({"op": "note.send", "item": item, "submitLabel": "Send"}));
            let rows = section("note-rows", "List", json!({"headingStyle": "plain"}));
            form.children = vec![asks(rows, "server.noteAsk", json!({"item": item}))];
            Ok(Some(page(id, "Send to someone here", "users", vec![about, form])))
        })
    }
}

impl LibrarySources {
    pub(crate) fn notes_rows<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            let kind = req.source.text("type");
            let items = if kind == "server.theTitle" {
                let item = req.source.id("item").parse::<i64>().map_err(|_| SourceError::NotFound)?;
                let title = self.library.item(&ask.viewer, item).await.map_err(failed)?;
                self.shown(ask).items(vec![title]).await.map_err(failed)?
            } else if kind == "server.noteAsk" {
                let item = req.source.id("item").parse::<i64>().map_err(|_| SourceError::NotFound)?;
                let people = self.library.note_people(&ask.viewer, item).await.map_err(failed)?;
                let ids: Vec<(String, String)> = people.iter().map(|p| (p.id.to_string(), isolate(&p.name))).collect();
                let mut options = vec![("", "Choose someone")];
                options.extend(ids.iter().map(|(id, name)| (id.as_str(), name.as_str())));
                let line = ws::Control {
                    kind: "field".into(),
                    name: "line".into(),
                    value: Some("".into()),
                    input: "text".into(),
                    max_length: i64::try_from(MAX_NOTE_LINE).unwrap_or(200),
                    ..ws::Control::default()
                };
                vec![
                    row("to", "Who is it for?", "", select("to", "", &options)),
                    row("line", "A few words", "You can leave this empty.", line),
                ]
            } else {
                let notes = self.library.my_notes(&ask.viewer).await.map_err(failed)?;
                notes.iter().map(left).collect()
            };
            Ok(crate::sources::cut(items, &req))
        })
    }
}

/// One title someone left, with a button that takes it off the list.
fn left(n: &TitleNote) -> ws::Item {
    let route = format!("/{}/{}", if n.item.kind == ItemKind::Show { "show" } else { "item" }, n.item.id);
    let from = format!("From {}", isolate(&n.from));
    let subtitle = if n.line.is_empty() { from } else { format!("{from} \u{b7} {}", isolate(&n.line)) };
    ws::Item {
        id: format!("note-{}", n.id),
        kind: "view".into(),
        title: isolate(&n.item.title),
        subtitle,
        images: [("poster".to_owned(), format!("/api/v2/pictures/{}-poster", n.item.id))].into(),
        action: Some(ws::Action::navigate(route.clone())),
        route,
        actions: vec![ws::ItemAction {
            id: "dismiss".into(),
            label: "Dismiss".into(),
            action: Some(ws::Action::command("note.dismiss", n.id.to_string())),
            ..ws::ItemAction::default()
        }],
        ..ws::Item::default()
    }
}

/// The pages' data sources and commands. The Home row's source is declared with the built-in pages, which hold it.
pub(crate) fn declaration() -> ws::ModuleUi {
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
            SourceSpec {
                kind: "server.noteAsk".into(),
                label: "Who a title is for".into(),
                yields: vec!["view".into()],
                card_style: "tile".into(),
                params: crate::sofa::params(&["item"]),
                ..SourceSpec::default()
            },
            SourceSpec {
                kind: "server.theTitle".into(),
                label: "The title a page is about".into(),
                yields: vec!["movie".into(), "show".into()],
                card_style: "tile".into(),
                params: crate::sofa::params(&["item"]),
                ..SourceSpec::default()
            },
        ],
        commands: vec![
            command("note.send", "Send", "Leaves a title for someone here (item, to, line)."),
            command("note.dismiss", "Dismiss", "Takes a title left for you off your Home (item)."),
        ],
        ..ws::ModuleUi::default()
    }
}
