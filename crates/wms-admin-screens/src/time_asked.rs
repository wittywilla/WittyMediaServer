// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! A profile asks for more time today: the page its parents answer on.

use serde_json::json;
use witty_client_api::types::{ScreenTime, TimeAsked};
use witty_screens::{Page, Section};
use wms_screens::Ask;

use crate::{
    Fault,
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
    people::{looked_after, shown_name},
    profiles::allowance,
};

const TITLE: &str = "More screen time";

/// Buttons for a quarter, a half and a whole hour.
pub(crate) fn choices(id: &str, op: &str, account: Option<&str>) -> Section {
    let one = |m: &i32| {
        let mut params = json!({"minutes": m});
        if let Some(account) = account {
            params["account"] = json!(account);
        }
        button(&format!("{id}-{m}"), &allowance(*m), op, params, "", "secondary")
    };
    row(id, [15, 30, 60].iter().map(one).collect())
}

pub(crate) async fn page(backend: &dyn Backend, ask: &Ask, id: &str) -> Option<Page> {
    let account = match looked_after(backend, ask, id).await {
        Ok(a) => a,
        Err(Fault::Unavailable(_)) => return None,
        Err(fault) => return Some(fault_page("profile-time", TITLE, "user", &fault, "")),
    };
    let name = shown_name(&account);
    let asked: Option<TimeAsked> = get(backend, &ask.viewer, Read::TimeAsked(id.to_owned())).await.ok();
    let mut s = Vec::new();
    match asked {
        Some(TimeAsked { minutes, given: None, .. }) => {
            let mut words = vec![text("asked", "title", &format!("{name} asks for {} more today", allowance(minutes)))];
            if let Ok(now) = get::<ScreenTime>(backend, &ask.viewer, Read::ScreenTime(id.to_owned())).await {
                words.push(text("today", "body", &format!("Played today: {}", span(now.used_seconds))));
            }
            s.push(holding("ask", "Stack", json!({"gap": "xs"}), words));
            let mut answers = choices("extra", "profiles.extra", Some(id));
            answers.children.push(button("no", "Not now", "profiles.noTime", json!({"account": id}), "", "ghost"));
            let give = text("give", "body", "Give more time today:");
            s.push(holding("answer", "Stack", json!({"gap": "s"}), vec![give, answers]));
        }
        Some(TimeAsked { given: Some(0), .. }) => {
            s.push(notice("answered", "info", "The answer was no", &format!("{name} can ask again in half an hour.")));
        }
        Some(TimeAsked { given: Some(m), .. }) => {
            s.push(notice("answered", "success", "Answered", &format!("{name} got {} more today.", allowance(m))));
        }
        None => {
            s.push(notice("none", "info", "Nothing to answer", &format!("{name} hasn't asked for more time today.")))
        }
    }
    s.push(links(
        "more",
        "",
        vec![go(
            "profile",
            "Limits and screen time",
            "Everything this profile may do",
            &format!("profiles/{id}"),
            "user",
        )],
    ));
    Some(document("profile-time", TITLE, "user", s))
}
