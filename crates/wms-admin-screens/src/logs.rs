// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Logs and crash reports: what the server has been doing, how much of it is kept, and what went wrong.

use serde_json::json;
use witty_client_api::types::{CrashList, LogPage, LogSettings, LogSummary};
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
    s.push(list("summary", "Now", "admin.logSummary", json!({}), ""));
    s.push(tabs(
        "lines",
        vec![
            (
                "all",
                "Everything",
                vec![list(
                    "all-lines",
                    "",
                    "admin.logLines",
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
                    "admin.logLines",
                    json!({"level": "warn"}),
                    "No problems have been logged.",
                )],
            ),
            (
                "errors",
                "Errors",
                vec![list(
                    "error-lines",
                    "",
                    "admin.logLines",
                    json!({"level": "error"}),
                    "No errors have been logged.",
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
    s.push(list("crashes", "", "admin.logCrashes", json!({}), "No crashes. Good."));
    s.push(heading("settings-heading", "How the log is kept"));
    s.push(form(
        "settings",
        "",
        "admin.logs.saveSettings",
        "",
        "Save",
        vec![list("settings-rows", "", "admin.logSettings", json!({}), "")],
    ));
    // SDUI 9: a LogView with a live tail and a download action for the log bundle. Until they exist the tabs above are
    // the newest lines when the page was made, and the bundle is only the API's.
    s.push(text(
        "bundle-note",
        "caption",
        "A bundle of the log for a bug report is the log files in the folder named above.",
    ));
    document(ID, TITLE, "list", s)
}

/// The rows of one of the logs page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str, source: &Props) -> Result<Listing, Fault> {
    Ok(match kind {
        "admin.logSummary" => {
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
        "admin.logLines" => {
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
        "admin.logCrashes" => {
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
        "admin.logSettings" => {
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
