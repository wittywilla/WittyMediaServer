// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The feature checks: how the newer parts of a running server are doing. The server fills in a [`FeatureState`]
//! through the [`Features`] trait; from the command line there is no running server, and these checks say so once.

use serde::{Deserialize, Serialize};

use super::{Area, Check, DoctorEnv, Issue, Safety, Severity};

/// How the newer parts of a running server are doing. It holds no secrets: no keys, invites, codes, addresses of
/// devices or file contents.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FeatureState {
    /// Peer to peer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p2p: Option<P2pState>,
    /// Modules under a manual override.
    #[serde(default)]
    pub overrides: Vec<OverrideState>,
    /// Every installed module.
    #[serde(default)]
    pub modules: Vec<ModuleHealth>,
    /// The karaoke separator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separator: Option<SeparatorState>,
    /// The pages' configuration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sdui: Option<SduiState>,
}

/// What the running server says about its features.
pub trait Features: Send + Sync {
    /// How things are now.
    fn state(&self) -> FeatureState;
}

/// The peer-to-peer node, as Settings shows it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct P2pState {
    /// It's turned on.
    pub on: bool,
    /// It's running.
    pub running: bool,
    /// Why it isn't running.
    pub error: String,
    /// "public", "private" or "unknown".
    pub reachability: String,
    /// What the router does to UDP: "strict" or not.
    pub nat_udp: String,
    /// What the router does to TCP.
    pub nat_tcp: String,
    /// How many relays hold a place.
    pub relays: u32,
    /// Relays are turned on.
    pub relay_layer: bool,
    /// Port mapping is turned on.
    pub port_map_layer: bool,
    /// A port is mapped.
    pub port_mapped: bool,
    /// Why mapping failed.
    pub mapping_error: String,
    /// The router's outside address isn't public.
    pub shared_address: bool,
    /// How many devices are known.
    pub devices: u32,
    /// How many are connected.
    pub connected: u32,
}

/// One module running under a manual override.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OverrideState {
    /// The module.
    pub module: String,
    /// Its version.
    pub version: String,
    /// What checks were skipped.
    pub kinds: Vec<String>,
    /// Who did it.
    pub by: String,
    /// When, in Unix seconds.
    pub at: i64,
    /// Where it came from.
    pub source: String,
}

/// The program that separates vocals for karaoke.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SeparatorState {
    /// Karaoke may separate songs.
    pub wanted: bool,
    /// One was found.
    pub found: bool,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// How many folders were searched.
    pub looked: u32,
}

/// One installed module as the running server sees it, with what its own checks found.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModuleHealth {
    /// The module's id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// "installed", "builtin", "fallback" or "disabled".
    pub state: String,
    /// "helper" or "web".
    pub delivery: String,
    /// A helper's process is up.
    pub running: bool,
    /// Why the version wanted isn't in use.
    pub notice: String,
    /// Why the helper last stopped.
    pub last_failure: String,
    /// "id|title" from its manifest.
    pub checks: Vec<String>,
    /// What its checks found.
    pub findings: Vec<ModuleFinding>,
    /// Why its checks couldn't be asked.
    pub ask_error: String,
}

/// One thing a module's own check found.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ModuleFinding {
    /// The check.
    pub check: String,
    /// Its key.
    pub key: String,
    /// "info", "warn" or "problem".
    pub severity: String,
    /// A few words.
    pub title: String,
    /// What was found.
    pub what: String,
    /// What to do.
    pub steps: Vec<String>,
}

/// The pages' configuration.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SduiState {
    /// The revision in use.
    pub revision: i64,
    /// A draft is waiting.
    pub draft_pending: bool,
    /// Modules whose pages weren't loaded.
    pub refused: Vec<String>,
}

pub(super) fn checks() -> Vec<Check> {
    vec![
        Check {
            id: "module-health",
            area: Area::Modules,
            title: "Is every installed module running, and do its own checks pass?",
            run: check_module_health,
            fix: None,
        },
        Check {
            id: "p2p-reach",
            area: Area::Features,
            title: "Can devices away from home reach this server over a private connection?",
            run: check_p2p,
            fix: None,
        },
        Check {
            id: "module-overrides",
            area: Area::Features,
            title: "Is any module running under a manual override?",
            run: check_overrides,
            fix: None,
        },
        Check {
            id: "separator",
            area: Area::Features,
            title: "Can karaoke separate vocals?",
            run: check_separator,
            fix: None,
        },
    ]
}

fn or_words<'a>(s: &'a str, alt: &'a str) -> &'a str {
    if s.trim().is_empty() { alt } else { s }
}

fn suffix(s: &str) -> String {
    if s.is_empty() { String::new() } else { format!(" ({s})") }
}

fn not_running(key: &str, what: &str) -> Vec<Issue> {
    let mut i = Issue::new(key, Severity::Info, Safety::Manual, format!("{what} wasn't checked"))
        .what("This is only known to a running server. Run Repair from Settings to check it.");
    i.not_checked = true;
    vec![i]
}

fn check_p2p(env: &DoctorEnv) -> Vec<Issue> {
    let Some(f) = env.feature_state() else {
        return not_running("features", "Private connections, module overrides, emulators, karaoke and channel health");
    };
    let Some(p) = f.p2p.filter(|p| p.on) else { return vec![] };
    let steps = vec![
        "Open Settings, Remote Access, Private connections, and press Test my connection.".to_string(),
        "Read Settings, WittyLog, with Follow set to A private connection, for what each layer said.".to_string(),
    ];
    if !p.running {
        return vec![
            Issue::new("p2p-reach", Severity::Problem, Safety::Manual, "Private connections are on, but not running")
                .what(format!(
                    "They couldn't start: {}. Devices away from home can't reach this server this way.",
                    or_words(&p.error, "the reason wasn't recorded")
                ))
                .steps(steps),
        ];
    }
    if p.reachability == "public" {
        return vec![];
    }
    let mut why: Vec<String> = vec![];
    if p.nat_udp == "strict" || p.nat_tcp == "strict" {
        why.push("the router changes the outside port for every connection (a strict NAT), so a direct path can't be punched".into());
    }
    if p.port_map_layer && !p.port_mapped {
        why.push(format!("the router didn't accept a port mapping{}", suffix(&p.mapping_error)));
    }
    if p.shared_address {
        why.push("the router's own outside address isn't a public one (a second router, or an internet provider that shares addresses)".into());
    }
    if p.relays > 0 {
        if why.is_empty() || p.reachability == "unknown" {
            return vec![];
        }
        return vec![
            Issue::new(
                "p2p-reach",
                Severity::Info,
                Safety::Manual,
                "Devices away from home reach this server only through a relay",
            )
            .what(format!("It works, but more slowly: {}. {} relay(s) hold a place for it.", why.join("; "), p.relays))
            .steps(steps),
        ];
    }
    if p.reachability != "private" {
        return vec![]; // still finding out
    }
    why.push(if p.relay_layer { "no relay holds a place for it".into() } else { "relays are turned off".into() });
    let mut all = steps;
    all.push("Turn on Relays, or let the router map a port (UPnP or NAT-PMP), or forward the private connection port by hand.".into());
    vec![
        Issue::new(
            "p2p-reach",
            Severity::Problem,
            Safety::Manual,
            "Devices away from home can't reach this server over a private connection",
        )
        .what(format!("Computers outside your network tried and couldn't connect: {}.", why.join("; ")))
        .steps(all),
    ]
}

fn check_overrides(env: &DoctorEnv) -> Vec<Issue> {
    let Some(f) = env.feature_state() else { return vec![] }; // said once, by the check above
    f.overrides
        .iter()
        .map(|o| {
            let when = if o.at > 0 { format!(" on {}", date_words(o.at)) } else { String::new() };
            let who = if o.by.is_empty() { String::new() } else { format!(" by {}", o.by) };
            Issue::new(
                format!("module-override-{}", o.module),
                Severity::Warn,
                Safety::Manual,
                format!("{} {} runs under a manual override", o.module, o.version),
            )
            .what(format!(
                "Checks it would normally have to pass were skipped{who}{when}: {}. It isn't updated by itself while overridden.",
                o.kinds.join(", ")
            ))
            .steps([
                format!("Open Settings, Module store, {}, and remove the override when a version that passes the checks is out.", o.module),
                "Settings, WittyLog, Follow: Audit records lists every override and who made it.".to_string(),
            ])
        })
        .collect()
}

fn date_words(unix: i64) -> String {
    use time::{OffsetDateTime, macros::format_description};
    OffsetDateTime::from_unix_timestamp(unix)
        .ok()
        .and_then(|t| t.format(format_description!("[day padding:none] [month repr:short] [year]")).ok())
        .unwrap_or_else(|| "an earlier day".into())
}

fn check_separator(env: &DoctorEnv) -> Vec<Issue> {
    let Some(f) = env.feature_state() else { return vec![] }; // said once, by the first check
    let Some(s) = f.separator.filter(|s| s.wanted && !s.found) else { return vec![] };
    vec![
        Issue::new("separator", Severity::Warn, Safety::Manual, "Karaoke can't separate vocals: no separator was found")
            .what(format!(
                "None of Demucs, Spleeter or audio-separator was found in the {} places the server looks. Karaoke uses the quick version instead, which turns the singer down but can't remove them.",
                s.looked
            ))
            .steps([
                "In Settings, Metadata agents, Lyrics and music information, press Install Demucs: it says what it downloads before it starts.",
                "Or install Demucs (pip install demucs), Spleeter or audio-separator yourself for the account that runs the server, then press Look again on that page.",
            ]),
    ]
}

fn check_module_health(env: &DoctorEnv) -> Vec<Issue> {
    let Some(f) = env.feature_state() else { return vec![] }; // said once, by the first check
    let mut out = vec![];
    for m in &f.modules {
        let name = or_words(&m.name, &m.id);
        let steps = vec![
            format!("Open Settings, Module store, {name}, for its state and what it last said."),
            format!("Settings, WittyLog, Module: {name} shows its lines; turn on its options there for more."),
        ];
        let key = format!("module-health-{}", m.id);
        if m.state == "fallback" {
            out.push(
                Issue::new(
                    key,
                    Severity::Problem,
                    Safety::Manual,
                    format!("{name} isn't running the version it should"),
                )
                .what(format!("{}.", or_words(&m.notice, "A version was refused")))
                .steps(steps),
            );
            continue;
        }
        if m.state == "disabled" {
            continue;
        }
        if m.delivery == "helper" && !m.running && !m.last_failure.is_empty() {
            out.push(
                Issue::new(key, Severity::Problem, Safety::Manual, format!("{name} isn't running"))
                    .what(format!("Its helper stopped: {}.", m.last_failure))
                    .steps(steps),
            );
            continue;
        }
        if !m.checks.is_empty() && !m.ask_error.is_empty() {
            out.push(
                Issue::new(key, Severity::Warn, Safety::Manual, format!("{name}'s own checks couldn't run"))
                    .what(format!("It was asked and didn't answer: {}.", m.ask_error))
                    .steps(steps),
            );
        }
        for fd in &m.findings {
            let severity = match fd.severity.as_str() {
                "problem" => Severity::Problem,
                "warn" => Severity::Warn,
                _ => Severity::Info,
            };
            out.push(
                Issue::new(
                    format!("module-{}-{}", m.id, or_words(&fd.key, &fd.check)),
                    severity,
                    Safety::Manual,
                    fd.title.clone(),
                )
                .what(fd.what.clone())
                .steps(fd.steps.clone())
                .details(vec![format!("{name} {}, check {}", m.version, fd.check)]),
            );
        }
    }
    out
}
