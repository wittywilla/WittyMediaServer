// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! After an update: the modules made for the older version, and what to do about each.

use serde_json::json;
use witty_client_api::types::{AfterUpdate, UnfitModule, UnfitSituation};
use witty_screens::{Page, Section};
use wms_screens::Ask;
use wms_words::{counted, isolate};

use crate::{
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
};

const ID: &str = "admin-after-update";
const TITLE: &str = "Finish the update";
/// The most modules shown at once: a page holds only so much.
const MOST: usize = 12;

/// The page of what waits after an update.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let a: AfterUpdate = match get(backend, &ask.viewer, Read::AfterUpdate).await {
        Ok(v) => v,
        Err(fault) => return fault_page(ID, TITLE, "download", &fault, "Modules aren't available on this server."),
    };
    let mut s = vec![verdict(&a)];
    // Those that need a choice first: the others are settled.
    let (left, off): (Vec<_>, Vec<_>) = a.modules.iter().partition(|m| !m.kept_off);
    for (n, m) in left.iter().chain(&off).take(MOST).enumerate() {
        module(&mut s, n, m);
    }
    if a.modules.len() > MOST {
        s.push(text(
            "more",
            "body",
            &counted(
                "{count} more comes after these.",
                "{count} more come after these.",
                (a.modules.len() - MOST) as u64,
            ),
        ));
    }
    if !a.modules.is_empty() {
        let look = button("check", "Look for updates again", "admin.afterUpdate.check", json!({}), "", "secondary");
        s.push(row("actions", vec![look]));
    }
    document(ID, TITLE, "download", s)
}

fn verdict(a: &AfterUpdate) -> Section {
    if a.waiting {
        let left = u64::try_from(a.left).unwrap_or_default();
        let title = counted("{count} module needs your choice", "{count} modules need your choice", left);
        let from = a.from.as_deref().map_or_else(|| "an older version".into(), isolate);
        let words = format!(
            "The server was updated from {from} to {}. Only administrators can use it until these are settled.",
            isolate(&a.version)
        );
        return notice("verdict", "warning", &title, &words);
    }
    if a.left > 0 {
        let words = "They are on, and don't run on this version of the server. Everyone can use everything else.";
        return notice("verdict", "warning", "Some modules need your choice", words);
    }
    let words = format!("This is version {}, and everyone can use it.", isolate(&a.version));
    notice("verdict", "success", "Nothing is waiting", &words)
}

fn module(s: &mut Vec<Section>, n: usize, m: &UnfitModule) {
    let id = |what: &str| format!("module-{n}-{what}");
    s.push(heading(&id("heading"), &isolate(&format!("{} {}", m.name, m.version))));
    let words = match (&m.situation, &m.offer, &m.pending) {
        _ if m.kept_off => {
            "It's off for now, with everything it keeps. It asks again once there's a version for this server.".into()
        }
        (UnfitSituation::Withdrawn, offer, _) => {
            let why = format!("Its makers took this version back: {}", m.why.as_deref().unwrap_or_default());
            let next = offer.as_ref().map(|o| format!("{} replaces it.", isolate(o)));
            next.map_or(why.clone(), |next| format!("{why} · {next}"))
        }
        (_, _, Some(p)) => {
            format!(
                "{} is here, and asks for more than was agreed to. Look at what it asks for in Modules.",
                isolate(p)
            )
        }
        (_, Some(o), _) => {
            format!("It was made for an older version of the server. {} is ready for this one.", isolate(o))
        }
        (UnfitSituation::Offline, ..) => {
            let words = "Its store can't be reached right now, so there may be a newer version.";
            m.why.as_ref().map_or_else(|| words.into(), |why| format!("{words} · {why}"))
        }
        _ => "There's no version of it for this server yet.".into(),
    };
    s.push(text(&id("words"), "body", words.trim()));
    let args = json!({"module": m.id});
    let mut buttons = Vec::new();
    if let Some(offer) = m.offer.as_ref().filter(|_| m.pending.is_none()) {
        let label = format!("Update to {}", isolate(offer));
        buttons.push(button(&id("update"), &label, "admin.afterUpdate.update", args.clone(), "", "primary"));
    }
    if !m.kept_off && matches!(m.situation, UnfitSituation::NotReady | UnfitSituation::Offline) {
        buttons.push(button(
            &id("off"),
            "Keep it off for now",
            "admin.afterUpdate.keepOff",
            args.clone(),
            "",
            "primary",
        ));
    }
    let sure = format!("Remove {}? Its settings and what it saved are kept for when it comes back.", isolate(&m.name));
    buttons.push(button(&id("remove"), "Remove", "admin.afterUpdate.remove", args, &sure, "secondary"));
    s.push(row(&id("actions"), buttons));
}
