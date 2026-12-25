// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The administrator's pages for making room: what could go, what is picked, and what is held for thirty days.

use std::sync::Arc;

use serde_json::json;
use witty_screens::catalogue::{CommandSpec, SourceSpec};
use witty_screens::{self as ws, PropsExt};
use wms_library::{RoomTitle, RoomView};
use wms_screens::{Ask, BoxFuture, Pages, SourceError};
use wms_words::{counted, isolate};

use crate::sofa::{asks, page, section};
use crate::sources::size_words;
use crate::{Answer, LibrarySources, compare, failed};

const PREFIX: &str = "room/";
/// The source types answered here.
pub(crate) const TYPES: &[&str] = &["server.roomTitles", "server.roomHeld", "server.roomCopy"];

/// The views: their name for a request, their tab, and what they say when there is nothing.
const VIEWS: [(&str, RoomView, &str, &str); 5] = [
    ("biggest", RoomView::Biggest, "Most room", "No movies, videos or shows here."),
    ("unwatched", RoomView::Unwatched, "Not watched for a year", "Everything here is new, or was watched this year."),
    ("twice", RoomView::Twice, "Here twice", "No movie is here more than once."),
    ("finished", RoomView::Finished, "Finished", "Nothing has been finished by everyone who began it."),
    ("picked", RoomView::Picked, "Picked", "Nothing is picked. Choose a title in one of the lists to pick it."),
];

fn words(id: &str, text: &str) -> ws::Section {
    section(id, "Text", json!({"text": text, "role": "body", "format": "plain"}))
}

fn list(id: &str, kind: &str, source: serde_json::Value, empty: &str) -> ws::Section {
    let props = json!({"headingStyle": "plain", "empty": "message", "emptyText": empty});
    asks(section(id, "List", props), kind, source)
}

fn size(bytes: i64) -> String {
    size_words(bytes).unwrap_or_else(|| "0 MB".into())
}

fn day(at: i64) -> String {
    let day = jiff::Timestamp::from_second(at).map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).date());
    day.map(|d| d.strftime("%-d %b %Y").to_string()).unwrap_or_default()
}

pub(crate) struct RoomPages(pub(crate) Arc<LibrarySources>);

impl Pages for RoomPages {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            if !ask.viewer.is_admin() {
                return Ok(None);
            }
            let rest = id.strip_prefix(PREFIX).unwrap_or_default();
            if let Some(copies) = rest.strip_prefix("compare/") {
                return Ok(self.0.compare(ask, id, copies).await);
            }
            Ok(match rest {
                "make" => self.make(ask, id).await,
                "held" => Some(page(
                    id,
                    "Holding folder",
                    "folder",
                    vec![
                        words(
                            "about",
                            "These titles are out of their libraries, but still on the drive. Each can be put back until \
                             its day; then its files are deleted.",
                        ),
                        list("held", "server.roomHeld", json!({}), "Nothing is held."),
                    ],
                )),
                _ => None,
            })
        })
    }
}

impl RoomPages {
    async fn make(&self, ask: &Ask, id: &str) -> Option<ws::Page> {
        let picked = self.0.library.room(&ask.viewer, RoomView::Picked).await.ok()?;
        let held = self.0.library.held_titles(&ask.viewer).await.ok()?;
        let mut s = vec![words(
            "about",
            "Pick what may go. Nothing is moved until you say so, and what you move can be put back for thirty days.",
        )];
        // What is picked, and what to do with it, in one bar. It stays in reach while the lists scroll.
        if !picked.is_empty() {
            let sum = size(picked.iter().map(|t| t.size).sum());
            let count = counted("{count} picked", "{count} picked", picked.len() as u64);
            let ask_first = "The picked titles leave their libraries. After thirty days in the holding folder their files \
                             are deleted. The room is free then, or when you delete them sooner. Move them?";
            let hold = json!({"label": "Move to the holding folder", "icon": "folder", "op": "room.hold", "confirm": ask_first, "reauth": "password"});
            let words = format!("{count}, {sum}");
            let bar = vec![
                section("sum", "Text", json!({"text": words, "role": "heading", "format": "plain"})),
                section("none", "Button", json!({"label": "Clear", "op": "room.none", "variant": "secondary"})),
                section("hold", "Button", hold),
            ];
            s.push(crate::sofa::side_by_side("room-bar", bar));
        }
        let mut actions = Vec::new();
        if !held.is_empty() {
            let sum = size(held.iter().map(|t| t.size).sum());
            let label = counted("{count} title is held", "{count} titles are held", held.len() as u64);
            let there = json!({"label": format!("{label} \u{b7} {sum}"), "icon": "folder", "to": "/page/room%2Fheld", "variant": "secondary"});
            actions.push(section("held", "Button", there));
        }
        let copies = !self.0.library.room(&ask.viewer, RoomView::Twice).await.ok()?.is_empty();
        let tabs = VIEWS
            .iter()
            .map(|(view, _, label, empty)| ws::Section {
                children: (*view == "twice" && copies)
                    .then(|| words("room-twice-about", "Open a copy to see it beside the other one."))
                    .into_iter()
                    .chain([list(&format!("room-{view}-list"), "server.roomTitles", json!({"view": view}), empty)])
                    .collect(),
                ..section(view, "Tab", json!({"label": label}))
            })
            .collect();
        s.push(ws::Section { children: tabs, ..section("views", "Tabs", json!({})) });
        Some(ws::Page { actions, ..page(id, "Make room", "folder", s) })
    }
}

impl LibrarySources {
    pub(crate) fn room_rows<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            if req.source.text("type") == "server.roomHeld" {
                let held = self.library.held_titles(&ask.viewer).await.map_err(failed)?;
                let rows = held.iter().map(|h| {
                    let action = |id: &str, label: &str, op: &str, confirm: &str| {
                        let mut does = ws::Action::command(op, h.id.to_string());
                        does.confirm = confirm.into();
                        does.reauth = if confirm.is_empty() { String::new() } else { "password".into() };
                        ws::ItemAction {
                            id: id.into(),
                            label: label.into(),
                            action: Some(does),
                            ..ws::ItemAction::default()
                        }
                    };
                    let never = "Its files are deleted and can't be brought back. Delete it?";
                    ws::Item {
                        id: format!("held-{}", h.id),
                        kind: "view".into(),
                        title: isolate(&h.title),
                        subtitle: format!("Deleted on {}", day(h.goes_at)),
                        trailing: size(h.size),
                        actions: vec![
                            action("back", "Put back", "room.back", ""),
                            action("delete", "Delete now", "room.delete", never),
                        ],
                        ..ws::Item::default()
                    }
                });
                return Ok(crate::sources::cut(rows.collect(), &req));
            }
            if req.source.text("type") == "server.roomCopy" {
                if !ask.viewer.is_admin() {
                    return Err(SourceError::NotFound);
                }
                return Ok(crate::sources::cut(self.copy_rows(ask, &req.source).await?, &req));
            }
            let wanted = req.source.text("view");
            let Some((_, view, ..)) = VIEWS.iter().find(|v| v.0 == wanted) else { return Err(SourceError::NotFound) };
            let found = self.library.room(&ask.viewer, *view).await.map_err(failed)?;
            let mut rows: Vec<ws::Item> = found.iter().map(|t| title_row(t, *view == RoomView::Twice)).collect();
            if *view == RoomView::Twice {
                for ((row, copy), other) in rows.iter_mut().zip(&found).zip(compare::partners(&found)) {
                    let Some(other) = other else { continue };
                    // The row opens the copies side by side; the title's own page is a button there.
                    row.action = Some(ws::Action::navigate(compare::link(copy.id, other)));
                }
            }
            Ok(crate::sources::cut(rows, &req))
        })
    }
}

fn title_row(t: &RoomTitle, by_file: bool) -> ws::Item {
    let mut said = Vec::new();
    if by_file {
        said.push(isolate(&t.file));
    }
    said.push(match t.last_watched {
        Some(at) => format!("Last watched {}", day(at)),
        None => "Never watched".into(),
    });
    if t.wanted {
        said.push("Someone still wants it".into());
    }
    let (op, label) = if t.picked { ("room.leave", "Picked") } else { ("room.pick", "Pick") };
    let name = isolate(&t.title);
    ws::Item {
        id: format!("room-{}", t.id),
        // A film's or a show's own kind keeps its poster upright.
        kind: if t.kind == "show" { "show".into() } else { "movie".into() },
        title: t.year.map_or_else(|| name.clone(), |y| format!("{name} ({y})")),
        subtitle: said.join(" \u{b7} "),
        trailing: size(t.size),
        images: [("poster".to_owned(), format!("/api/v2/pictures/{}-poster", t.id))].into(),
        // The row opens the title; the button beside it picks.
        action: Some(ws::Action::navigate(format!("/{}/{}", if t.kind == "show" { "show" } else { "item" }, t.id))),
        actions: vec![ws::ItemAction {
            id: "pick".into(),
            label: label.into(),
            icon: if t.picked { "check".into() } else { String::new() },
            action: Some(ws::Action::command(op, t.id.to_string())),
            ..ws::ItemAction::default()
        }],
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
        params: crate::sofa::params(&["view", "item"]),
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
            source("server.roomTitles", "Titles that could go"),
            source("server.roomHeld", "Titles held"),
            source("server.roomCopy", "What is in a copy"),
        ],
        commands: vec![
            command("room.pick", "Pick it", "Picks a title to make room with (item)."),
            command("room.leave", "Don't pick it", "Leaves a picked title (item)."),
            command("room.none", "Pick nothing", "Leaves every picked title."),
            command("room.hold", "Move to the holding folder", "Moves the picked titles out of their libraries."),
            command("room.back", "Put back", "Puts a held title back where it was (item)."),
            command("room.delete", "Delete now", "Deletes a held title's files (item)."),
        ],
        ..ws::ModuleUi::default()
    }
}
