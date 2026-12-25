// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where the discs in the house are: the page of one title's disc, and the list of all of them.

use std::sync::Arc;

use serde_json::json;
use witty_screens::catalogue::{CommandSpec, SourceSpec};
use witty_screens::{self as ws, PropsExt};
use wms_library::{DiscPlace, Item, ItemKind, MAX_DISC_WORDS};
use wms_screens::{Ask, BoxFuture, Pages, SourceError};
use wms_words::isolate;

use crate::sofa::{asks, page, row, section};
use crate::{Answer, LibrarySources, failed};

const PREFIX: &str = "discs/";
/// The source types answered here.
pub(crate) const TYPES: &[&str] = &["server.discs", "server.discAsk"];

pub(crate) struct DiscPages(pub(crate) Arc<LibrarySources>);

/// Where it is, in one line.
fn told(d: &DiscPlace) -> String {
    let since = jiff::Timestamp::from_second(d.lent_at).ok().filter(|_| d.lent_at > 0);
    let since = since.map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%-d %b %Y").to_string());
    let lent = match (d.lent_to.is_empty(), since) {
        (false, Some(day)) => format!("With {} since {day}", isolate(&d.lent_to)),
        (true, Some(day)) => format!("Lent out since {day}"),
        _ => String::new(),
    };
    let place = if d.place.is_empty() { String::new() } else { isolate(&d.place) };
    [lent, place].into_iter().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" \u{b7} ")
}

impl Pages for DiscPages {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            if !ask.viewer.account.role.is_adult() {
                return Ok(None);
            }
            let admin = ask.viewer.is_admin();
            let rest = id.strip_prefix(PREFIX).unwrap_or_default();
            if rest == "all" {
                let empty = if admin {
                    "Nothing is written down yet. Open a movie, a show or an album, and choose \"Where the disc is\"."
                } else {
                    "Nobody has written down where a disc is."
                };
                let find = json!({"placeholder": "Find a title, a shelf or a name", "target": "discs",
                    "minLength": 1, "debounceMs": 250});
                let list = json!({"headingStyle": "plain", "empty": "message", "emptyText": empty});
                return Ok(Some(page(
                    id,
                    "Your discs",
                    "disc",
                    vec![
                        section("find", "SearchBox", find),
                        asks(section("discs", "List", list), "server.discs", json!({"filterable": true})),
                    ],
                )));
            }
            let Ok(item) = rest.parse::<i64>() else { return Ok(None) };
            let Ok(kept) = self.0.library.disc_place(&ask.viewer, item).await else { return Ok(None) };
            let mut s = vec![crate::notes::the_title(item)];
            let item = item.to_string();
            if admin {
                let mut form = section("disc", "Form", json!({"op": "disc.keep", "item": item, "submitLabel": "Save"}));
                let rows = section("disc-rows", "List", json!({"headingStyle": "plain"}));
                form.children = vec![asks(rows, "server.discAsk", json!({"item": item}))];
                s.push(form);
            } else {
                let Some(kept) = kept else { return Ok(None) };
                s.push(section("place", "Text", json!({"text": told(&kept), "role": "body", "format": "plain"})));
            }
            let all = json!({"label": "All discs", "to": "/page/discs%2Fall", "variant": "secondary"});
            s.push(section("all", "Button", all));
            Ok(Some(page(id, "Where the disc is", "disc", s)))
        })
    }
}

impl LibrarySources {
    pub(crate) fn disc_rows<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            let items = if req.source.text("type") == "server.discs" {
                let all = crate::sources::merged(&req.source, &req.filter);
                let found = self.library.disc_places(&ask.viewer, all.text("search")).await.map_err(failed)?;
                found.iter().map(|(item, disc)| one(item, disc, ask.viewer.is_admin())).collect()
            } else if ask.viewer.is_admin() {
                let item = req.source.id("item").parse::<i64>().map_err(|_| SourceError::NotFound)?;
                let kept = self.library.disc_place(&ask.viewer, item).await.map_err(failed)?.unwrap_or_default();
                let field = |name: &str, value: &str, example: &str| ws::Control {
                    kind: "field".into(),
                    name: name.into(),
                    value: Some(value.into()),
                    input: "text".into(),
                    placeholder: example.into(),
                    max_length: i64::try_from(MAX_DISC_WORDS).unwrap_or(120),
                    ..ws::Control::default()
                };
                vec![
                    row("place", "Shelf, box or room", "", field("place", &kept.place, "Living room, second shelf")),
                    row(
                        "lentTo",
                        "Lent to",
                        "Leave it empty while the disc is at home. Only administrators see the name.",
                        field("lentTo", &kept.lent_to, ""),
                    ),
                ]
            } else {
                return Err(SourceError::NotFound);
            };
            Ok(crate::sources::cut(items, &req))
        })
    }
}

/// One disc of the list. It opens its own page for an administrator, and its title for anyone else.
fn one(item: &Item, disc: &DiscPlace, admin: bool) -> ws::Item {
    let route = match (admin, item.kind) {
        (true, _) => format!("/page/discs%2F{}", item.id),
        (_, ItemKind::Show) => format!("/show/{}", item.id),
        _ => format!("/item/{}", item.id),
    };
    ws::Item {
        id: format!("disc-{}", item.id),
        kind: "view".into(),
        title: isolate(&item.title),
        subtitle: told(disc),
        images: [("poster".to_owned(), format!("/api/v2/pictures/{}-poster", item.id))].into(),
        action: Some(ws::Action::navigate(route.clone())),
        route,
        ..ws::Item::default()
    }
}

/// The pages' data sources and command.
pub(crate) fn declaration() -> ws::ModuleUi {
    let source = |kind: &str, label: &str| SourceSpec {
        kind: kind.into(),
        label: label.into(),
        yields: vec!["view".into()],
        card_style: "tile".into(),
        params: crate::sofa::params(&["item", "search"]),
        ..SourceSpec::default()
    };
    ws::ModuleUi {
        sdui: ws::VERSION,
        module: wms_screens::SERVER.into(),
        sources: vec![source("server.discs", "Your discs"), source("server.discAsk", "Where a disc is")],
        commands: vec![CommandSpec {
            op: "disc.keep".into(),
            label: "Save".into(),
            description: "Writes down where a title's disc is and who has it (item, place, lentTo).".into(),
            ..CommandSpec::default()
        }],
        ..ws::ModuleUi::default()
    }
}
