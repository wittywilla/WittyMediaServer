// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Updates: what version this is, what the newest is, and installing it.

use serde_json::json;
use witty_client_api::types::{AfterUpdate, Settings, UpdateRelease, UpdateStatus};
use witty_screens::{Item, Page, Props};
use wms_screens::Ask;
use wms_update::version::shown;
use wms_words::isolate;

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
};

const ID: &str = "admin-update";
const TITLE: &str = "Updates";

/// The updates page.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let u: UpdateStatus = match get(backend, &ask.viewer, Read::Update).await {
        Ok(v) => v,
        Err(fault) => return fault_page(ID, TITLE, "download", &fault, "Updates aren't available on this server."),
    };
    let working = !matches!(word(&u.phase).as_str(), "idle" | "failed");
    let newer = u.latest.as_ref().is_some_and(|l| l.version != u.current);
    let mut s = Vec::new();
    s.push(match (&u.latest, newer) {
        (Some(l), true) => {
            notice("verdict", "info", &format!("Version {} is out", isolate(&shown(&l.version))), &isolate(&l.title))
        }
        _ => notice(
            "verdict",
            "success",
            "You have the newest version",
            &format!("This is version {}.", isolate(&shown(&u.current))),
        ),
    });
    if let Ok(after) = get::<AfterUpdate>(backend, &ask.viewer, Read::AfterUpdate).await
        && after.left > 0
    {
        let title = "Modules made for the older version";
        let words = "They don't run on this one. Choose what to do with each.";
        s.push(links("after", "", vec![go("finish", title, words, "admin/after-update", "download")]));
    }
    if let Some(w) = &u.withdrawn {
        s.push(notice("withdrawn", "warning", "A release was taken back", w));
    }
    if let Some(e) = &u.error {
        s.push(notice("error", "danger", "The update didn't work", e));
    }
    s.push(list("status", "", "server.updateStatus", json!({}), ""));
    let mut buttons = vec![button("check", "Look for updates", "admin.update.check", json!({}), "", "secondary")];
    if newer && u.can_apply && !working {
        buttons.push(button(
            "apply",
            "Install it now",
            "admin.update.apply",
            json!({}),
            "Install the new version? The server restarts and is away for a minute.",
            "primary",
        ));
    }
    if newer && !working && matches!(u.method.as_ref().map(word).as_deref(), Some("installer")) {
        buttons.push(button("installer", "Get the installer", "admin.update.installer", json!({}), "", "primary"));
    }
    s.push(row("actions", buttons));
    if newer && !u.can_apply {
        let why = u.reason.clone().unwrap_or_else(|| "This server can't update itself.".into());
        s.push(notice("cannot", "info", "This server can't install it by itself", &why));
    }
    for (n, (version, notes)) in u.latest.as_ref().filter(|_| newer).map(news).unwrap_or_default().iter().enumerate() {
        s.push(heading(&format!("notes-heading-{n}"), &format!("What is new in {}", isolate(&shown(version)))));
        s.push(markdown(&format!("notes-{n}"), notes));
    }
    s.push(heading("settings-heading", "Checking"));
    s.push(form(
        "settings",
        "",
        "settings.save",
        "updates",
        "Save",
        vec![list("settings-rows", "", "server.updateSettings", json!({}), "")],
    ));
    s.push(heading("channel-heading", "The server's channel"));
    // The same sentence for each channel as the web app and the website (design).
    let (tone, title, words) = match u.channel.as_str() {
        "stable" => ("info", "Stable", "Rock solid. Not open yet."),
        "beta" => ("info", "Beta", "Big, solid milestones with few surprises. Not open yet."),
        "alpha" => ("warning", "Alpha", "A steadier nightly, released at set milestones. Keep backups."),
        "nightly" => {
            ("warning", "Nightly", "The newest work that has been tested not to break the server. Expect rough edges.")
        }
        _ => ("warning", "Testing", "Major work still in progress. The newest and roughest; things will break."),
    };
    s.push(notice("channel-note", tone, title, words));
    s.push(form(
        "channel",
        "",
        "admin.update.channel",
        "channel",
        "Save",
        vec![list("channel-rows", "", "server.updateChannel", json!({}), "")],
    ));
    document(ID, TITLE, "download", s)
}

/// Each version after the running one with what it changed, newest first. When no release says what is new, the
/// newest one's notes stand for it.
fn news(l: &UpdateRelease) -> Vec<(&str, &str)> {
    if l.changes.is_empty() {
        return if l.notes.is_empty() { Vec::new() } else { vec![(l.version.as_str(), l.notes.as_str())] };
    }
    l.changes.iter().map(|c| (c.version.as_str(), c.notes.as_str())).collect()
}

/// The rows of one of the updates page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str, _source: &Props) -> Result<Listing, Fault> {
    Ok(match kind {
        "server.updateStatus" => {
            let u: UpdateStatus = get(backend, &ask.viewer, Read::Update).await?;
            let mut rows = vec![fact("current", "This server", &isolate(&shown(&u.current)))];
            if let Some(l) = &u.latest {
                let mut bits = Vec::new();
                if let Some(p) = &l.published_at {
                    bits.push(when(p));
                }
                if l.size > 0 {
                    bits.push(bytes(l.size));
                }
                bits.push(if l.signed { "signed".into() } else { "not signed".into() });
                if l.prerelease {
                    bits.push("a test release".into());
                }
                let mut it = item("latest", "The newest", &bits.join(" · "));
                it.trailing = isolate(&shown(&l.version));
                rows.push(it);
            }
            match (&u.checked_at, &u.check_error) {
                (_, Some(e)) => rows.push(item("checked", "Looking for updates failed", e)),
                (Some(at), None) => rows.push(fact("checked", "Last looked", &when(at))),
                (None, None) => rows.push(fact("checked", "Last looked", "Not yet")),
            }
            let phase = word(&u.phase);
            let working = !matches!(phase.as_str(), "idle" | "failed");
            if working {
                let words = match phase.as_str() {
                    "downloading" => "Downloading",
                    "verifying" => "Checking what was downloaded",
                    "installing" => "Installing",
                    "restarting" => "Starting the new version",
                    _ => "Working",
                };
                let mut it = item("phase", words, "");
                if u.total > 0 {
                    it.trailing = format!("{}%", (u.done * 100 / u.total).clamp(0, 100));
                }
                rows.push(it);
            }
            if let Some(i) = &u.installer {
                let mut it = item("installer", &isolate(&i.name), i.error.as_deref().unwrap_or(""));
                it.trailing = match word(&i.phase).as_str() {
                    "downloading" => "Downloading",
                    "verifying" => "Checking what was downloaded",
                    "ready" => "Ready",
                    "failed" => "Failed",
                    _ => "",
                }
                .into();
                rows.push(it);
                if let Some(c) = &i.command {
                    rows.push(item("installer-command", "Run this to install it", &isolate(c)));
                }
            }
            // While anything is going on the page asks again every couple of seconds.
            Listing { items: rows, refresh_sec: if working { 2 } else { 0 } }
        }
        "server.updateSettings" => {
            let s: Settings = get(backend, &ask.viewer, Read::Settings).await?;
            vec![with_control(
                item("updateCheck", "Look for new releases", "Check twice a day for a new version of the server"),
                switch("updateCheck", s.update_check),
            )]
            .into()
        }
        "server.updateChannel" => {
            let u: UpdateStatus = get(backend, &ask.viewer, Read::Update).await?;
            let options = [
                ("", "The channel of the version it has"),
                ("stable", "Stable"),
                ("beta", "Beta"),
                ("alpha", "Alpha"),
                ("testing", "Testing"),
                ("nightly", "Nightly"),
            ];
            let words = "Where new versions of the server come from. It is never taken back to an older version, so on a \
                         steadier channel the next update may take a while. Modules have channels of their own.";
            let now = if u.channel_chosen { word(&u.channel) } else { String::new() };
            vec![with_control(item("channel", "New versions from", words), select("channel", &now, &options))].into()
        }
        _ => Vec::<Item>::new().into(),
    })
}
