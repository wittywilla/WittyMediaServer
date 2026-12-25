// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Home automation: a hub in the house hears when playing starts, pauses, goes on and stops.

use serde_json::json;
use witty_client_api::types::HomeAutomation;
use witty_screens::Page;
use wms_screens::Ask;

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
};

const ID: &str = "admin-home-automation";
const TITLE: &str = "Home automation";

pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let now: HomeAutomation = match get(backend, &ask.viewer, Read::HomeAutomation).await {
        Ok(v) => v,
        Err(fault) => return fault_page(ID, TITLE, "home", &fault, "Home automation isn't available on this server."),
    };
    let mut s = vec![text(
        "about",
        "body",
        "Lights down when the film starts, up when it stops: the server calls a hub in your house each time playing starts, pauses, goes on or stops.",
    )];
    if let (true, Some(at), Some(taken)) = (now.on, &now.last_at, now.last_taken) {
        let at = when(at);
        s.push(if taken {
            notice("last", "success", "Your hub took the last call", &at)
        } else {
            notice(
                "last",
                "warning",
                "Your hub didn't take the last call",
                &format!("{at}. Check that it is on, and send a test."),
            )
        });
    }
    s.push(form(
        "setup",
        "Your hub",
        "admin.home.save",
        "",
        "Save",
        vec![list("rows", "", "server.homeAutomation", json!({}), "")],
    ));
    if !now.url.is_empty() {
        let mut buttons = Vec::new();
        if now.secret_set {
            buttons.push(button("test", "Send a test", "admin.home.test", json!({}), "", "secondary"));
        }
        buttons.push(button(
            "forget",
            "Forget this hub",
            "admin.home.forget",
            json!({}),
            "Forget the address and the secret? Your hub gets no more calls.",
            "secondary",
        ));
        s.push(row("tools", buttons));
    }
    s.push(list("told", "What your hub is told", "server.homeAutomationTold", json!({}), ""));
    document(ID, TITLE, "home", s)
}

pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str) -> Result<Listing, Fault> {
    if kind == "server.homeAutomationTold" {
        return Ok(vec![
            item("event", "What happened", "event is started, paused, resumed, stopped or test"),
            item("device", "On which device", "device has its name, so that only the living room's lights change"),
            item("media", "Picture or sound", "media is video or audio"),
            item(
                "signature",
                "Who sent it",
                "The header X-WittyMediaServer-Signature has sha256= and the HMAC of the body under your secret; id and at are new each time",
            ),
            item("private", "Never what or who", "The title and the person aren't sent"),
        ]
        .into());
    }
    let now: HomeAutomation = get(backend, &ask.viewer, Read::HomeAutomation).await?;
    let secret = if now.secret_set {
        "A secret is set. Type a new one to change it."
    } else {
        "16 characters or more. Give your hub the same one."
    };
    Ok(vec![
        with_control(item("on", "Call your hub", "Off until you turn it on"), switch("on", now.on)),
        with_control(
            item("url", "Its address", "Another device on your home network, not this server"),
            field("url", &now.url, "url", "http://192.168.1.20:8123/api/webhook/lights"),
        ),
        with_control(item("secret", "Signing secret", secret), password("secret", now.secret_set, "")),
        with_control(
            item("music", "Music and audiobooks too", "Otherwise only films, shows, videos and channels count"),
            switch("music", now.music),
        ),
    ]
    .into())
}
