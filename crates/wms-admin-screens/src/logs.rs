// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Logs and crash reports: what the server has been doing, how much of it is kept, and what went wrong.

use serde_json::json;
use witty_client_api::types::{BundlePreview, CrashList, LogEntry, LogPage, LogSettings, LogSummary};
use witty_screens::{Action, Item, Page, Props, PropsExt};
use wms_screens::Ask;
use wms_words::{counted, isolate};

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
    if !settings.kinds.is_empty() {
        let kinds = settings.kinds.iter().filter(|k| plain_name(&k.id));
        let rows =
            kinds.map(|k| go(&format!("follow-{}", k.id), &k.label, "", &format!("admin/logs/kind/{}", k.id), ""));
        s.push(links("follow", "Follow", rows.collect()));
    }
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

/// The field for how much is logged about a module.
pub fn module_level(module: &str) -> String {
    format!("module-{module}")
}

/// The field for one of the things a module can log in more detail.
pub fn module_topic(module: &str, topic: &str) -> String {
    format!("topic-{module}-{topic}")
}

/// Whether a name can be in a page's address: what the server's own session ids are made of.
fn plain_name(name: &str) -> bool {
    (1..=80).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

/// The page that follows one session (`session/<id>`), or every session of one kind of work (`kind/<id>`).
pub(crate) async fn follow(backend: &dyn Backend, ask: &Ask, rest: &str) -> Option<Page> {
    let (what, name) = rest.split_once('/').filter(|(_, name)| plain_name(name))?;
    let (title, about) = match what {
        "session" => (isolate(name), "Everything logged about this one piece of work, from its start, newest first."),
        "kind" => {
            let settings: LogSettings = match get(backend, &ask.viewer, Read::LogSettings).await {
                Ok(v) => v,
                Err(fault) => {
                    return Some(fault_page(ID, TITLE, "list", &fault, "Logs aren't available on this server."));
                }
            };
            let kind = settings.kinds.into_iter().find(|k| k.id == name)?;
            (kind.label, "The newest lines of this kind of work. Open a line to follow only what it belongs to.")
        }
        _ => return None,
    };
    let lines = json!({"level": "debug", what: name});
    let s = vec![
        text("about", "body", about),
        list("lines", "", "server.logLines", lines, "Nothing has been logged about this yet."),
    ];
    Some(document(ID, &title, "list", s))
}

/// One line of the log. With `follow`, a line that belongs to a session opens that session.
fn line(e: &LogEntry, follow: bool) -> Item {
    let mut it =
        item(&format!("line-{}", e.seq), &isolate(&e.msg), &format!("{} · {}", isolate(&e.cat), when(&e.time)));
    it.trailing = isolate(&e.level);
    if let Some(session) = e.session.as_deref().filter(|s| follow && plain_name(s)) {
        it.action = Some(Action::navigate(to_page(&format!("admin/logs/session/{session}"))));
    }
    it
}

/// The rows of one of the logs page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str, source: &Props) -> Result<Listing, Fault> {
    Ok(match kind {
        "server.logSummary" => {
            let v: LogSummary = get(backend, &ask.viewer, Read::LogSummary).await?;
            let mut rows = vec![
                fact("version", "Server version", &isolate(&v.version)),
                fact("uptime", "Running for", &span(v.uptime_sec)),
                fact("folder", "Log folder", &isolate(&v.log.dir)),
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
            let named = |name| Some(source.text_or(name, "").to_owned()).filter(|v| !v.is_empty());
            let (session, kind) = (named("session"), named("kind"));
            // A page about one piece of work keeps up with it.
            let refresh_sec = if session.is_some() || kind.is_some() { 3 } else { 0 };
            let alone = session.is_some();
            let page: LogPage =
                get(backend, &ask.viewer, Read::LogLines { level, session, kind, limit: LINES }).await?;
            // Newest first, so the latest line is the one in view.
            Listing { items: page.entries.iter().rev().map(|e| line(e, !alone)).collect(), refresh_sec }
        }
        "server.logCrashes" => {
            let v: CrashList = get(backend, &ask.viewer, Read::Crashes).await?;
            v.crashes
                .iter()
                .map(|c| {
                    let mut it = item(
                        &c.id,
                        &isolate(&c.summary),
                        &format!("{} · server {} · {}", when(&c.time), isolate(&c.version), bytes(c.size)),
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
            // Only what is installed: one that is gone, or only has lines in the log, has nothing to set.
            for m in v.modules.iter().filter(|m| !m.missing && !(m.version.is_empty() && m.offers.is_empty())) {
                let name = &m.name;
                let now = m.level.as_deref().unwrap_or("usual");
                let levels = [&[("usual", "As modules are")][..], &LEVELS].concat();
                let id = module_level(&m.id);
                rows.push(with_control(
                    item(&id, name, "How much is written down about this module"),
                    select(&id, now, &levels),
                ));
                for t in &m.offers {
                    let id = module_topic(&m.id, &t.id);
                    let label = format!("{name}: {}", t.label);
                    let on = m.topics.iter().any(|on| on.eq_ignore_ascii_case(&t.id));
                    rows.push(with_control(item(&id, &label, &t.description), switch(&id, on)));
                }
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
    let title = format!(
        "{} · {} before packing",
        counted("{count} file", "{count} files", v.parts.len() as u64),
        bytes(v.total)
    );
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
    rows.extend(
        v.changed
            .iter()
            .enumerate()
            .map(|(n, c)| item(&format!("changed-{n}"), &isolate(&c.after), &isolate(&c.before))),
    );
    rows.extend(v.parts.iter().enumerate().map(|(n, p)| {
        let mut it = item(&format!("part-{n}"), &isolate(&p.name), &p.description);
        it.trailing = bytes(p.size);
        it
    }));
    rows
}
