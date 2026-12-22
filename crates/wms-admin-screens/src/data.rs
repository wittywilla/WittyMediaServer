// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The data folder: where it is, moving it, and the copy a move kept.

use serde_json::json;
use witty_client_api::types::DataLocation;
use witty_screens::{Item, Page};
use wms_screens::Ask;
use wms_words::isolate;

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    confirm_form, fault_page,
    parts::*,
};

const ID: &str = "admin-data";
const TITLE: &str = "Data folder";

const MOVES: &str =
    "The server restarts, copies everything, checks the copy and then uses it. It's away while it does.";

/// The data folder's page.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let d: DataLocation = match get(backend, &ask.viewer, Read::DataLocation).await {
        Ok(v) => v,
        Err(fault) => {
            return fault_page(ID, TITLE, "folder", &fault, "Moving the data isn't available on this server.");
        }
    };
    let mut s = vec![list("now", "", "server.dataNow", json!({}), "")];
    if let Some(by) = d.synced_by.as_deref().map(isolate) {
        let words = format!(
            "{by} looks after this folder. It copies the database while the server writes to it, which can damage it: \
             keep the data somewhere else, or tell {by} to leave the folder alone."
        );
        s.push(notice("synced", "warning", "This folder is synced", &words));
    }
    if let Some(last) = d.last.as_ref().filter(|l| !l.ok) {
        let still = "Everything is still where it was.";
        let words = last.error.as_ref().map_or_else(|| still.to_owned(), |e| format!("{e} · {still}"));
        s.push(notice("failed", "danger", "The last move didn't work", &words));
    }
    if let Some(to) = &d.waiting {
        let words = format!("The data moves to {} at the next start.", isolate(to));
        s.push(notice("waiting", "info", "A move is waiting", &words));
        s.push(button("cancel", "Take it back", "admin.data.cancel", json!({}), "", "secondary"));
    }
    if let Some(why) = d.why.as_ref().filter(|_| !d.movable) {
        s.push(notice("fixed", "info", "It can't be moved from here", why));
    } else {
        s.push(heading("move-heading", "Move it"));
        s.push(text("move-about", "body", MOVES));
        s.push(list("places", "", "server.dataPlaces", json!({}), ""));
        s.push(form(
            "custom",
            "A folder of your own",
            "admin.data.move",
            "custom",
            "Move the data here",
            vec![list("custom-rows", "", "server.dataCustom", json!({}), "")],
        ));
    }
    if let Some(old) = &d.old {
        s.push(heading("old-heading", "The old copy"));
        let words = format!(
            "The last move kept a copy in {}. Nothing reads it any more. Delete it once you're happy.",
            isolate(old)
        );
        s.push(text("old-about", "body", &words));
        let confirm = confirm_form(ask, "Deleting the old copy can't be undone, so type your password first.");
        if confirm.is_empty() {
            let sure = "Delete the old copy for good?";
            s.push(button("delete-old", "Delete the old copy", "admin.data.deleteOld", json!({}), sure, "secondary"));
        }
        s.extend(confirm);
    }
    document(ID, TITLE, "folder", s)
}

/// The rows of one of the page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str) -> Result<Listing, Fault> {
    let d: DataLocation = get(backend, &ask.viewer, Read::DataLocation).await?;
    let rows: Vec<Item> = match kind {
        "server.dataNow" => {
            let mut rows = vec![
                item("path", "Where it is", &isolate(&d.path)),
                fact("size", "Size", &format!("{} in {} files", bytes(d.bytes), d.files)),
            ];
            if !d.apart.is_empty() {
                rows.push(item("apart", "Kept apart, and not moved", &isolate(&d.apart.join(", "))));
            }
            rows
        }
        "server.dataPlaces" => d
            .options
            .iter()
            .map(|o| {
                let choice = word(&o.choice);
                let title = if choice == "documents" { "Your Documents folder" } else { "Beside the program" };
                let mut about = vec![o.why.clone().unwrap_or_else(|| isolate(&o.path))];
                if let Some(by) = o.synced_by.as_ref().filter(|_| o.available) {
                    about.push(format!("{} syncs it, which can damage the database", isolate(by)));
                }
                let mut it = item(&choice, title, &about.join(" · "));
                if o.current {
                    it.trailing = "The data is here".into();
                } else if o.available {
                    it.trailing = o.free_bytes.map(|n| format!("{} free", bytes(n))).unwrap_or_default();
                    let sure = format!("Move the data to {}? The server restarts to do it.", isolate(&o.path));
                    let run = command("admin.data.move", json!({"choice": choice}), &sure);
                    it = with_actions(it, vec![("move", "Move the data here", run)]);
                }
                it
            })
            .collect(),
        "server.dataCustom" => vec![with_control(
            item("path", "The folder's whole path", "An empty folder, or one that isn't there yet"),
            field("path", "", "text", ""),
        )],
        _ => Vec::new(),
    };
    Ok(rows.into())
}
