// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Logs and crash reports: what the server has been doing, how much of it is kept, and what went wrong.

use serde_json::json;
use witty_client_api::types::{BundlePreview, CrashList, LogPage, LogSettings, LogSummary};
use witty_screens::{Item, Page, Props, PropsExt};
use wms_screens::Ask;

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
};

const ID: &str = "admin-logs";
const TITLE: &str = "Logs";

/// The levels a log area can be set to.
const LEVELS: [(&str, &str); 5] = [
    ("debug", "Everything"),
    ("info", "Normal"),
    ("warn", "Problems only"),
    ("error", "Errors only"),
    ("off", "Nothing"),
];

/// How many lines a tab shows.
const LINES: i32 = 100;

/// The logs page.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let settings: LogSettings = match get(backend, &ask.viewer, Read::LogSettings).await {
        Ok(v) => v,
        Err(fault) => return fault_page(ID, TITLE, "list", &fault, "Logs aren't available on this server."),
    };
    let mut s =
        vec![text("about", "body", "What the server has been doing. Passwords and tokens never reach the log.")];
    if let Some(problem) = &settings.health.problem {
        s.push(notice("health", "danger", "The log can't be written properly", problem));
    }
    s.push(list("summary", "Now", "server.logSummary", json!({}), ""));
    s.push(tabs(
        "lines",
        vec![
            (
                "all",
                "Everything",
                vec![list(
                    "all-lines",
                    "",
                    "server.logLines",
                    json!({"level": "debug"}),
                    "Nothing has been logged yet.",
                )],
            ),
            (
                "problems",
                "Problems",
                vec![list(
                    "problem-lines",
                    "",
                    "server.logLines",
                    json!({"level": "warn"}),
                    "No problems have been logged.",
                )],
            ),
        ],
    ));
    s.push(row(
        "tools",
        vec![
            button("refresh", "Refresh", "refresh", json!({}), "", "secondary"),
            button("save", "Keep a copy of the log", "admin.logs.save", json!({}), "", "secondary"),
        ]
        .into_iter()
        .chain(
            settings
                .can_open
                .then(|| button("open", "Open the log folder", "admin.logs.openFolder", json!({}), "", "secondary")),
        )
        .collect(),
    ));
    s.push(heading("crash-heading", "Crash reports"));
    s.push(list("crashes", "", "server.logCrashes", json!({}), "No crashes. Good."));
    s.push(heading("bundle-heading", "A bundle for a bug report"));
    let holds = |id: &str, days: i32, sanitize: &str| {
        vec![list(id, "", "server.logBundle", json!({"days": days.to_string(), "sanitize": sanitize}), "")]
    };
    s.push(tabs(
        "bundle",
        vec![
            ("bundle-short", "Last 3 days", holds("bundle-short-parts", 3, "true")),
            ("bundle-long", "Last 14 days", holds("bundle-long-parts", 14, "true")),
            ("bundle-raw", "With names and addresses", holds("bundle-raw-parts", 3, "false")),
        ],
    ));
    s.push(heading("settings-heading", "How the log is kept"));
    s.push(form(
        "settings",
        "",
        "admin.logs.saveSettings",
        "",
        "Save",
        vec![list("settings-rows", "", "server.logSettings", json!({}), "")],
    ));
    document(ID, TITLE, "list", s)
}

/// The rows of one of the logs page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str, source: &Props) -> Result<Listing, Fault> {
    Ok(match kind {
        "server.logSummary" => {
            let v: LogSummary = get(backend, &ask.viewer, Read::LogSummary).await?;
            let mut rows = vec![
                fact("version", "Server version", &v.version),
                fact("uptime", "Running for", &span(v.uptime_sec)),
                fact("folder", "Log folder", &v.log.dir),
            ];
            if v.log.dropped > 0 {
                rows.push(fact("dropped", "Lines lost when it got busy", &v.log.dropped.to_string()));
            }
            rows.into()
        }
        "server.logBundle" => {
            let days = source.text_or("days", "3").parse().unwrap_or(3).clamp(1, 14);
            let sanitize = source.text_or("sanitize", "true") != "false";
            let v: BundlePreview = get(backend, &ask.viewer, Read::LogBundle { days, sanitize }).await?;
            bundle_rows(&v, days).into()
        }
        "server.logLines" => {
            let level = source.text_or("level", "info").to_owned();
            let page: LogPage = get(backend, &ask.viewer, Read::LogLines { level, limit: LINES }).await?;
            // Newest first, so the latest line is the one in view.
            page.entries
                .iter()
                .rev()
                .map(|e| {
                    let mut it = item(&format!("line-{}", e.seq), &e.msg, &format!("{} · {}", e.cat, when(&e.time)));
                    it.trailing = e.level.clone();
                    it
                })
                .collect::<Vec<_>>()
                .into()
        }
        "server.logCrashes" => {
            let v: CrashList = get(backend, &ask.viewer, Read::Crashes).await?;
            v.crashes
                .iter()
                .map(|c| {
                    let mut it = item(
                        &c.id,
                        &c.summary,
                        &format!("{} · server {} · {}", when(&c.time), c.version, bytes(c.size)),
                    );
                    it.trailing = if c.seen { String::new() } else { "New".into() };
                    let mut actions = Vec::new();
                    if !c.seen {
                        actions.push((
                            "seen",
                            "Mark as seen",
                            command("admin.logs.crashSeen", json!({"id": c.id}), ""),
                        ));
                    }
                    actions.push((
                        "delete",
                        "Delete",
                        command(
                            "admin.logs.crashDelete",
                            json!({"id": c.id}),
                            "Delete this crash report? This can't be undone.",
                        ),
                    ));
                    with_actions(it, actions)
                })
                .collect::<Vec<_>>()
                .into()
        }
        "server.logSettings" => {
            let v: LogSettings = get(backend, &ask.viewer, Read::LogSettings).await?;
            let mut rows = vec![
                with_control(
                    item("level", "Detail", "How much the server writes down by default"),
                    select("level", &v.level, &LEVELS),
                ),
                with_control(
                    item(
                        "flight",
                        "Keep a short memory of what just happened",
                        "Lets a crash report say what led up to it",
                    ),
                    switch("flight", v.flight),
                ),
                with_control(
                    item("trace", "Trace every request", "Very detailed. Only for finding a problem, then turn it off"),
                    switch("trace", v.trace),
                ),
                with_control(
                    item(
                        "recordMinutes",
                        "Record everything for a while",
                        "Minutes, up to 240. Leave at 0 to change nothing",
                    ),
                    number("recordMinutes", 0, 0, 240, "minutes"),
                ),
            ];
            for c in &v.categories {
                let now = v.levels.iter().find(|l| l.area == c.id).map_or(c.default.as_str(), |l| l.level.as_str());
                rows.push(with_control(
                    item(&format!("area-{}", c.id), &c.label, &c.description),
                    select(&format!("area-{}", c.id), now, &LEVELS),
                ));
            }
            if let Some(until) = &v.recording_until {
                rows.push(fact("recording", "Recording until", &when(until)));
            }
            rows.into()
        }
        _ => Vec::<Item>::new().into(),
    })
}

/// What a bundle holds, and what is hidden in it, with the button that makes it.
fn bundle_rows(v: &BundlePreview, days: i32) -> Vec<Item> {
    let about = if v.sanitized {
        "Paths, addresses and names are hidden. Nothing is sent anywhere: you choose who gets it."
    } else {
        "Names, addresses and folders stay in it, but never passwords or tokens. Only for someone you trust."
    };
    let url = format!("{}/logs/bundle?days={days}&sanitize={}", witty_client_api::BASE_PATH, v.sanitized);
    let title = format!("{} files, {} before packing", v.parts.len(), bytes(v.total));
    let mut rows = vec![with_actions(
        item("make", &title, about),
        vec![("download", "Download", download(&url, "wittymediaserver-logs.zip"))],
    )];
    if v.left_out > 0 {
        rows.push(fact("left-out", "Older log files left out, as it would get too large", &v.left_out.to_string()));
    }
    if !v.replaced.is_empty() {
        let kinds: Vec<String> = v.replaced.iter().map(|r| format!("{} {}", r.count, r.kind)).collect();
        rows.push(fact("replaced", "Hidden in the newest lines", &kinds.join(", ")));
    }
    rows.extend(v.changed.iter().enumerate().map(|(n, c)| item(&format!("changed-{n}"), &c.after, &c.before)));
    rows.extend(v.parts.iter().enumerate().map(|(n, p)| {
        let mut it = item(&format!("part-{n}"), &p.name, &p.description);
        it.trailing = bytes(p.size);
        it
    }));
    rows
}
