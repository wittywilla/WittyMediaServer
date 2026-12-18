// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! How remote access stands, in words. This is the only place they are written: the settings
//! page, the setup wizard, the tray icon's menu, the apps and the help all show what
//! [`describe`] says, so they can't drift apart. Never a bare "on" or "off": every line names
//! what it is about and what it means for the person.

use std::time::{Duration, SystemTime};

use serde::Serialize;

/// The colour of a standing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Working as chosen (green).
    Good,
    /// Asked for, not working yet (amber).
    Waiting,
    /// Something is broken (red).
    Fault,
}

/// How remote access stands right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Standing {
    /// The colour.
    pub level: Level,
    /// What it's about, with the short answer.
    pub subject: String,
    /// The whole answer, in a sentence or two.
    pub summary: String,
    /// Devices at home.
    pub home: String,
    /// Devices away from home.
    pub away: String,
    /// How that is known.
    pub checked: String,
    /// Stays while the owner lets the internet in unencrypted.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub warning: String,
}

/// Home network only.
pub const SUBJECT_HOME_ONLY: &str = "Home network only";
/// Reachable away from home: yes.
pub const SUBJECT_YES: &str = "Reachable away from home: yes";
/// Reachable away from home: not yet.
pub const SUBJECT_NOT_YET: &str = "Reachable away from home: not yet";
/// Reachable away from home: no.
pub const SUBJECT_NO: &str = "Reachable away from home: no";

/// Every subject, for the docs test.
pub const SUBJECTS: [&str; 4] = [SUBJECT_HOME_ONLY, SUBJECT_YES, SUBJECT_NOT_YET, SUBJECT_NO];

/// Said wherever it matters while unencrypted connections from away are allowed: the status card,
/// the dashboard and the apps.
pub const PLAIN_AWAY_WARNING: &str = "Unencrypted connections away from home are allowed. Anyone between a device and this server can read or change passwords, sign-ins and what you watch. Use this only on networks you trust, or behind your own VPN or tunnel.";

/// What a way in looks like at the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WayState {
    /// It works.
    Ok,
    /// Set up, not seen working yet.
    #[default]
    Waiting,
    /// Something is wrong.
    Problem,
}

/// One way in from away, as the status found it.
#[derive(Debug, Clone, Default)]
pub struct Way {
    /// vpn, https, proxy or plain.
    pub kind: String,
    /// Tailscale, NetBird, VPN, "the internet, over HTTPS", "your reverse proxy".
    pub label: String,
    /// Where to connect, if known.
    pub url: String,
    /// How it stands.
    pub state: WayState,
    /// What is wrong, for a problem.
    pub detail: String,
    /// The last connection that came this way.
    pub last_seen: Option<SystemTime>,
}

impl Way {
    fn how(&self) -> String {
        let at = if self.url.is_empty() { String::new() } else { format!(" at {}", self.url) };
        match self.kind.as_str() {
            "vpn" => format!("through {}{at}, with {} switched on", self.label, self.label),
            "proxy" => format!("through your reverse proxy{at}"),
            "plain" => format!("over the internet unencrypted{at}"),
            _ => format!("over the internet{at}"),
        }
    }
}

/// What [`describe`] needs to know.
#[derive(Debug, Clone)]
pub struct Facts {
    /// Connections from away are allowed.
    pub on: bool,
    /// The server listens on this computer only.
    pub local_only: bool,
    /// The owner lets the internet in without encryption.
    pub plain_away: bool,
    /// The ways in.
    pub ways: Vec<Way>,
    /// When the outside test last passed (`None`: never, or too long ago).
    pub proof: Option<SystemTime>,
    /// The time now.
    pub now: SystemTime,
}

/// Says how remote access stands.
pub fn describe(f: &Facts) -> Standing {
    let mut s = Standing {
        level: Level::Good,
        subject: String::new(),
        summary: String::new(),
        home: if f.local_only {
            "Devices at home: only this computer, because the server listens on this computer only".into()
        } else {
            "Devices at home: can connect".into()
        },
        away: String::new(),
        checked: String::new(),
        warning: String::new(),
    };
    if f.on && f.plain_away {
        s.warning = PLAIN_AWAY_WARNING.into();
    }
    if !f.on {
        s.subject = SUBJECT_HOME_ONLY.into();
        s.away = "Devices away from home: not allowed, by your choice".into();
        s.summary = if f.local_only {
            "Only this computer can connect, because the server listens on this computer only. Devices away from home can't: you chose home network only.".into()
        } else {
            "Devices at home can connect. Devices away from home, such as a phone on mobile data, can't: you chose home network only.".into()
        };
        s.checked = "The server itself refuses every connection from outside your home network, whatever your router lets through.".into();
        return s;
    }
    let ok: Vec<&Way> = f.ways.iter().filter(|w| w.state == WayState::Ok).collect();
    let problems: Vec<&Way> = f.ways.iter().filter(|w| w.state == WayState::Problem).collect();
    let waiting = f.ways.iter().filter(|w| w.state == WayState::Waiting).count();
    let last = f.ways.iter().filter_map(|w| w.last_seen).max();
    if !ok.is_empty() || f.proof.is_some() {
        s.subject = SUBJECT_YES.into();
        s.away = "Devices away from home: can connect".into();
        let mut said: Vec<&str> = Vec::new();
        let mut where_: Vec<String> = Vec::new();
        for w in &ok {
            if !w.url.is_empty() && said.contains(&w.url.as_str()) {
                continue; // a proxy in front of the HTTPS address is one way in, not two
            }
            said.push(&w.url);
            where_.push(w.how());
        }
        s.summary = if where_.is_empty() {
            "Devices away from home can connect.".into()
        } else {
            format!("Devices away from home can connect {}.", where_.join(", or "))
        };
        if let Some(p) = problems.first() {
            s.level = Level::Waiting;
            s.summary.push_str(&format!(" Another way in has a problem: {}", p.detail));
        }
    } else if let Some(p) = problems.first() {
        s.level = Level::Fault;
        s.subject = SUBJECT_NO.into();
        s.away = "Devices away from home: can't connect, something is in the way".into();
        s.summary = format!("A phone on mobile data can't connect. {}", p.detail);
    } else if waiting == 0 {
        s.level = Level::Waiting;
        s.subject = SUBJECT_NOT_YET.into();
        s.away = "Devices away from home: can't connect yet, there's no way in".into();
        s.summary = "You chose to let devices away from home in, but there's no way in yet, so a phone on mobile data can't connect. Finish the steps for your choice below.".into();
    } else {
        s.level = Level::Waiting;
        s.subject = SUBJECT_NOT_YET.into();
        s.away = "Devices away from home: not confirmed yet".into();
        s.summary = "Everything is set up here, but nothing from outside has reached this server yet, so it isn't known whether a phone on mobile data can connect.".into();
        if f.ways.iter().any(|w| w.kind == "https") {
            s.summary.push_str(" If you forwarded a port, your router may not be sending connections here yet.");
        }
        s.summary.push_str(" Run the check below.");
    }
    s.checked = match (f.proof, last) {
        (Some(p), last) => {
            let mut c = format!("Checked from outside with your phone, {}.", ago(p, f.now));
            if let Some(l) = last
                && l > p
            {
                c.push_str(&format!(" Last connection from a device away from home: {}.", ago(l, f.now)));
            }
            c
        }
        (None, Some(l)) => {
            format!("Last connection from a device away from home: {}. Not checked with your phone yet.", ago(l, f.now))
        }
        (None, None) => "Not checked from outside yet.".into(),
    };
    s
}

/// Says how long ago something was, the way the settings page does.
pub fn ago(t: SystemTime, now: SystemTime) -> String {
    let s = now.duration_since(t).unwrap_or(Duration::ZERO).as_secs();
    match s {
        0..90 => "just now".into(),
        90..5400 => format!("{} minutes ago", (s + 30) / 60),
        5400..129_600 => format!("{} hours ago", (s + 1800) / 3600),
        _ => format!("{} days ago", (s + 43_200) / 86_400),
    }
}
