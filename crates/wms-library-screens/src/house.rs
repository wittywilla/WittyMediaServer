// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The page of the house's list: what people here want to watch, the most voted first. Each person is shown only what
//! their limits allow. A guest reads it and has no buttons.

use std::sync::Arc;

use serde_json::json;
use witty_screens::catalogue::{CommandSpec, SourceSpec};
use witty_screens::{self as ws, PropsExt};
use wms_core::Role;
use wms_library::HouseEntry;
use wms_screens::{Ask, BoxFuture, Pages};
use wms_words::{counted, isolate};

use crate::sofa::{asks, page, section};
use crate::{Answer, LibrarySources, failed};

const PREFIX: &str = "house/";
/// The source types answered here.
pub(crate) const TYPES: &[&str] = &["server.houseList"];

pub(crate) struct HousePages(pub(crate) Arc<LibrarySources>);

impl Pages for HousePages {
    fn prefix(&self) -> &str {
        PREFIX
    }

    fn page<'a>(&'a self, ask: &'a Ask, id: &'a str) -> BoxFuture<'a, Result<Option<ws::Page>, wms_screens::Error>> {
        Box::pin(async move {
            if id.strip_prefix(PREFIX) != Some("list") {
                return Ok(None);
            }
            let guest = ask.viewer.account.role == Role::Guest;
            let about = if guest {
                "Films and shows the people here want to watch."
            } else {
                "Films and shows the people here want to watch. Open one and choose Add to the house's list, then vote \
                 for the ones you want most. One vote each for each title, and you can take it back."
            };
            let words = section("about", "Text", json!({"text": about, "role": "body", "format": "plain"}));
            let props = json!({"headingStyle": "plain", "empty": "message",
                "emptyText": "Nothing on the list yet."});
            let list = asks(section("list", "List", props), "server.houseList", json!({}));
            // Only when there is something for this person to clear.
            let found = self.0.library.house_list(&ask.viewer).await.unwrap_or_default();
            let mut actions = Vec::new();
            if found.iter().any(|e| e.watched && e.may_remove) {
                let clear = json!({"label": "Clear the watched ones", "op": "house.clearWatched",
                    "variant": "secondary"});
                actions.push(section("clear", "Button", clear));
            }
            Ok(Some(ws::Page { actions, ..page(id, "The house's list", "users", vec![words, list]) }))
        })
    }
}

fn action(id: &str, label: &str, icon: &str, op: &str, item: i64) -> ws::ItemAction {
    ws::ItemAction {
        id: id.into(),
        label: label.into(),
        icon: icon.into(),
        action: Some(ws::Action::command(op, item.to_string())),
        ..ws::ItemAction::default()
    }
}

/// What a row says under its title: the votes, who added it, and whether it was watched.
fn about(e: &HouseEntry) -> String {
    let votes = counted("{count} vote", "{count} votes", u64::try_from(e.votes).unwrap_or(0));
    let by = match &e.added_by {
        Some(name) => format!("Added by {}", isolate(name)),
        None => "Added by someone who has left".to_owned(),
    };
    let watched = if e.watched { " \u{b7} Watched" } else { "" };
    format!("{votes} \u{b7} {by}{watched}")
}

/// A row's buttons: the vote first, then taking it off for whoever may.
fn buttons(e: &HouseEntry, guest: bool) -> Vec<ws::ItemAction> {
    let mut out = Vec::new();
    if guest {
        return out;
    }
    let id = e.item.id;
    out.push(if e.voted {
        action("unvote", "Take my vote back", "check", "house.unvote", id)
    } else {
        action("vote", "Vote for it", "plus", "house.vote", id)
    });
    if e.may_remove {
        out.push(action("remove", "Take it off the list", "close", "house.remove", id));
    }
    out
}

impl LibrarySources {
    pub(crate) fn house_rows<'a>(&'a self, ask: &'a Ask, req: ws::SourceRequest) -> Answer<'a> {
        Box::pin(async move {
            let found = self.library.house_list(&ask.viewer).await.map_err(failed)?;
            let guest = ask.viewer.account.role == Role::Guest;
            let titles = found.iter().map(|e| e.item.clone()).collect();
            let shown = self.shown(ask).items(titles).await.map_err(failed)?;
            let rows = found
                .iter()
                .zip(shown)
                .map(|(e, mut row)| {
                    row.subtitle = about(e);
                    row.action = Some(ws::Action::navigate(row.route.clone()));
                    row.actions = buttons(e, guest);
                    // The row's own buttons are all it offers.
                    row.can = Vec::new();
                    row
                })
                .collect();
            Ok(crate::sources::cut(rows, &req))
        })
    }
}

/// The page's data source and commands.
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
        sources: vec![SourceSpec {
            kind: "server.houseList".into(),
            label: "The house's list".into(),
            yields: vec!["movie".into(), "show".into()],
            card_style: "tile".into(),
            params: crate::sofa::params(&[]),
            ..SourceSpec::default()
        }],
        commands: vec![
            command("house.add", "Add to the house's list", "Puts a film or a show on the house's list (item)."),
            command("house.remove", "Take it off the list", "Takes a title off the house's list (item)."),
            command("house.vote", "Vote for it", "Votes for a title on the house's list (item)."),
            command("house.unvote", "Take my vote back", "Takes a vote back (item)."),
            command("house.clearWatched", "Clear the watched ones", "Takes off what you have watched."),
        ],
        ..ws::ModuleUi::default()
    }
}
