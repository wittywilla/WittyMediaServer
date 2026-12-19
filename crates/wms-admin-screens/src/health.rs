// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Health and the system: whether the server and its drives are well, what it runs on and what it is doing now.

use serde_json::json;
use witty_client_api::types::{BackupView, CrashList, LogSummary, MetricsNow, RemoteView, SystemFacts, UpdateStatus};
use witty_screens::{Item, Page, Props};
use wms_screens::Ask;

use crate::{
    Fault, Listing,
    backend::{Backend, Read, get},
    fault_page,
    parts::*,
};

const ID: &str = "admin-health";
const TITLE: &str = "Health";

/// How a check stands.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Good,
    Look,
    Bad,
}

/// One check: what it is about, how it stands and a line saying why.
struct Check {
    id: &'static str,
    title: &'static str,
    state: State,
    detail: String,
}

impl Check {
    fn new(id: &'static str, title: &'static str, state: State, detail: impl Into<String>) -> Check {
        Check { id, title, state, detail: detail.into() }
    }

    fn row(&self) -> Item {
        let (word, icon) = match self.state {
            State::Good => ("Fine", "check"),
            State::Look => ("Take a look", "warning"),
            State::Bad => ("Needs attention", "warning"),
        };
        let mut it = item(self.id, self.title, &self.detail);
        it.trailing = word.into();
        it.icon = icon.into();
        it
    }
}

/// The health page.
pub(crate) async fn page(backend: &dyn Backend, ask: &Ask) -> Page {
    let checks = match checks(backend, ask).await {
        Ok(c) => c,
        Err(fault) => return fault_page(ID, TITLE, "chart", &fault, "Health checks aren't available on this server."),
    };
    let bad = checks.iter().filter(|c| c.state == State::Bad).count();
    let look = checks.iter().filter(|c| c.state == State::Look).count();
    let mut s = Vec::new();
    s.push(match (bad, look) {
        (0, 0) => notice("verdict", "success", "Everything looks fine", "Nothing needs your attention."),
        (0, n) => notice("verdict", "warning", "Worth a look", &format!("{n} thing(s) could use a look.")),
        (n, _) => notice("verdict", "danger", "Needs attention", &format!("{n} thing(s) need attention.")),
    });
    s.push(button("refresh", "Check again", "refresh", json!({}), "", "secondary"));
    s.push(list("checks", "Checks", "server.healthChecks", json!({}), ""));
    s.push(list("now", "Right now", "server.healthNow", json!({}), ""));
    s.push(list("drives", "Drives", "server.healthDrives", json!({}), "No drives were found."));
    s.push(list("system", "This computer", "server.healthSystem", json!({}), ""));
    s.push(list(
        "encoders",
        "Hardware encoders",
        "server.healthEncoders",
        json!({}),
        "No hardware encoders were found.",
    ));
    document(ID, TITLE, "chart", s)
}

/// Every check there is, from what each area says. An area the server runs without is left out.
async fn checks(backend: &dyn Backend, ask: &Ask) -> Result<Vec<Check>, Fault> {
    let v = &ask.viewer;
    let summary: LogSummary = get(backend, v, Read::LogSummary).await?;
    let mut out =
        vec![Check::new("server", "The server", State::Good, format!("Running for {}", span(summary.uptime_sec)))];
    out.push(match &summary.log.problem {
        Some(p) => Check::new("log", "The log", State::Bad, p.clone()),
        None => Check::new("log", "The log", State::Good, "Being written normally"),
    });
    for f in &summary.folders {
        let (state, detail) = match (f.free, f.total, &f.error) {
            (_, _, Some(e)) => (State::Bad, e.clone()),
            (Some(free), Some(total), None) if total > 0 => {
                let state = if free * 20 < total {
                    State::Bad
                } else if free * 10 < total {
                    State::Look
                } else {
                    State::Good
                };
                (state, format!("{} free of {}", bytes(free), bytes(total)))
            }
            _ => (State::Good, "Can't tell how much room there is".into()),
        };
        out.push(Check::new("drive", "Room on a drive", state, format!("{}: {detail}", f.role)));
    }
    if let Ok(crashes) = get::<CrashList>(backend, v, Read::Crashes).await {
        let new = crashes.crashes.iter().filter(|c| !c.seen).count();
        out.push(if new == 0 {
            Check::new("crashes", "Crashes", State::Good, "No new crash reports")
        } else {
            Check::new("crashes", "Crashes", State::Bad, format!("{new} new crash report(s)"))
        });
    }
    if let Ok(b) = get::<BackupView>(backend, v, Read::Backup).await {
        out.push(match (&b.last_error, b.files.first()) {
            (Some(e), _) => {
                Check::new("backup", "Backups", State::Bad, format!("The last scheduled backup failed: {e}"))
            }
            (None, None) => Check::new("backup", "Backups", State::Look, "There is no backup yet"),
            (None, Some(f)) => {
                Check::new("backup", "Backups", State::Good, format!("The newest is from {}", when(&f.created_at)))
            }
        });
    }
    if let Ok(u) = get::<UpdateStatus>(backend, v, Read::Update).await {
        out.push(match (&u.latest, &u.check_error) {
            (Some(l), _) if l.version != u.current => Check::new(
                "update",
                "Updates",
                State::Look,
                format!("Version {} is out; this is {}", l.version, u.current),
            ),
            (_, Some(e)) => Check::new("update", "Updates", State::Look, format!("Looking for updates failed: {e}")),
            _ => Check::new("update", "Updates", State::Good, format!("Version {} is the newest known", u.current)),
        });
    }
    if let Ok(r) = get::<RemoteView>(backend, v, Read::Remote).await {
        let state = match word(&r.standing.level).as_str() {
            "good" => State::Good,
            "waiting" => State::Look,
            _ => State::Bad,
        };
        out.push(Check::new("remote", "Remote access", state, r.standing.summary.clone()));
    }
    if let Ok(f) = get::<SystemFacts>(backend, v, Read::System).await
        && let Some(p) = &f.hw_problem
    {
        out.push(Check::new("encoders", "Hardware encoders", State::Look, p.clone()));
    }
    Ok(out)
}

/// The rows of one of the health page's lists.
pub(crate) async fn items(backend: &dyn Backend, ask: &Ask, kind: &str, _source: &Props) -> Result<Listing, Fault> {
    let v = &ask.viewer;
    Ok(match kind {
        "server.healthChecks" => checks(backend, ask).await?.iter().map(Check::row).collect::<Vec<_>>().into(),
        "server.healthNow" => {
            let now: MetricsNow = get(backend, v, Read::MetricsNow).await?;
            let mut rows = Vec::new();
            if let Some(c) = &now.cpu {
                rows.push(fact("cpu", "Processor in use", &format!("{:.0}%", c.percent)));
            }
            if let Some(m) = &now.memory {
                rows.push(fact("memory", "Memory in use", &format!("{} of {}", bytes(m.used), bytes(m.total))));
            }
            if let Some(p) = &now.process {
                rows.push(fact(
                    "process",
                    "Used by the server",
                    &format!("{} of memory, {:.0}% of the processor", bytes(p.rss), p.cpu_percent),
                ));
            }
            Listing { items: rows, refresh_sec: 5 }
        }
        "server.healthDrives" => {
            let s: LogSummary = get(backend, v, Read::LogSummary).await?;
            s.folders
                .iter()
                .map(|f| {
                    let detail = match (f.free, f.total) {
                        (Some(free), Some(total)) => format!("{} free of {}", bytes(free), bytes(total)),
                        _ => f.error.clone().unwrap_or_else(|| "Can't tell how much room there is".into()),
                    };
                    item(&format!("drive-{}", f.role), &f.role, &format!("{} · {detail}", f.path))
                })
                .collect::<Vec<_>>()
                .into()
        }
        "server.healthSystem" => {
            let s: LogSummary = get(backend, v, Read::LogSummary).await?;
            let f: SystemFacts = get(backend, v, Read::System).await?;
            let mut rows = vec![
                fact("os", "System", &format!("{} {} ({})", s.system.os, s.system.release, s.system.arch)),
                fact("host", "Computer", &f.hostname),
                fact("version", "Server version", &f.version),
                fact("data", "Data folder", &f.data_dir),
                fact("ffmpeg", "Video tools", &f.ffmpeg),
                fact("cores", "Processor cores", &s.system.cores.to_string()),
            ];
            if let Some(cpu) = &s.system.cpu {
                rows.push(fact("cpu", "Processor", cpu));
            }
            if let (Some(total), Some(free)) = (s.system.memory_m_b, s.system.free_memory_m_b) {
                rows.push(fact("ram", "Memory", &format!("{} MB, {} MB free", total, free)));
            }
            if !f.graphics.is_empty() {
                rows.push(fact("graphics", "Graphics", &f.graphics));
            }
            if f.container {
                rows.push(fact("container", "Runs in a container", "Yes"));
            }
            for (n, url) in f.lan_urls.iter().enumerate() {
                rows.push(fact(&format!("lan-{n}"), "Reachable at", url));
            }
            rows.into()
        }
        "server.healthEncoders" => {
            let f: SystemFacts = get(backend, v, Read::System).await?;
            f.hardware
                .iter()
                .map(|h| {
                    let (state, detail) = match (h.working, &h.error, &h.reason) {
                        (true, _, _) => ("Works", String::new()),
                        (false, Some(e), _) => ("Doesn't work", e.clone()),
                        (false, None, Some(r)) => ("Doesn't work", r.clone()),
                        (false, None, None) if !h.tested => ("Not tried", String::new()),
                        _ => ("Doesn't work", String::new()),
                    };
                    let mut it = item(&format!("enc-{}", h.name), &h.label, &format!("{} {detail}", h.vendor));
                    it.trailing = state.into();
                    it
                })
                .collect::<Vec<_>>()
                .into()
        }
        _ => Vec::<Item>::new().into(),
    })
}
