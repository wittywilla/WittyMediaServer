// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Errors from the web app and the apps on the owner's devices (crashes, failed requests, player and stream errors),
//! recorded under the `clients` area. The route that receives them is a later wave; the rules are here: what is
//! accepted, how much of it is kept, and how many a minute one device may send so a broken app can't flood the log.

use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use serde::Deserialize;

/// The most one device may send in a minute.
pub const PER_DEVICE_PER_MINUTE: u32 = 30;
/// The most all devices together may send in a minute.
pub const PER_MINUTE: u32 = 300;
/// The most characters kept of a message.
pub const MAX_MESSAGE: usize = 2000;
/// The most characters kept of a stack.
pub const MAX_STACK: usize = 8000;
/// The most characters kept of a short field.
pub const MAX_FIELD: usize = 200;

/// What kind of error an app reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// The app crashed.
    Crash,
    /// A request failed.
    Request,
    /// The player gave up.
    Player,
    /// A game or live stream failed.
    Stream,
}

/// What an app sends.
#[derive(Debug, Clone, Deserialize)]
pub struct Report {
    /// What kind of error.
    pub kind: Kind,
    /// What went wrong.
    pub message: String,
    /// Where in the code, if the app knows.
    #[serde(default)]
    pub stack: String,
    /// Which app and version.
    #[serde(default)]
    pub app: String,
    /// The page or screen.
    #[serde(default)]
    pub page: String,
    /// The session it belongs to, if any.
    #[serde(default)]
    pub session: Option<String>,
}

/// Why a report wasn't recorded.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Refused {
    /// There was nothing in it.
    #[error("The report has no message.")]
    Empty,
    /// This device sent too many.
    #[error("This device has sent too many errors this minute. Try again soon.")]
    DeviceBusy,
    /// Everyone together sent too many.
    #[error("The server is receiving too many error reports this minute. Try again soon.")]
    Busy,
}

fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// Receives reports and records the ones that pass.
#[derive(Debug, Default)]
pub struct ClientErrors {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    minute_start: Option<Instant>,
    total: u32,
    devices: HashMap<String, u32>,
}

impl ClientErrors {
    /// A new receiver.
    pub fn new() -> ClientErrors {
        ClientErrors::default()
    }

    /// Counts one report from `device` against the limits, without recording anything.
    pub fn admit_now(&self, device: &str) -> Result<(), Refused> {
        self.admit(device, Instant::now())
    }

    fn admit(&self, device: &str, now: Instant) -> Result<(), Refused> {
        let mut s = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if s.minute_start.is_none_or(|t| now.duration_since(t) >= Duration::from_secs(60)) {
            *s = State { minute_start: Some(now), ..State::default() };
        }
        if s.total >= PER_MINUTE {
            return Err(Refused::Busy);
        }
        let n = s.devices.entry(cut(device, MAX_FIELD)).or_insert(0);
        if *n >= PER_DEVICE_PER_MINUTE {
            return Err(Refused::DeviceBusy);
        }
        *n += 1;
        s.total += 1;
        Ok(())
    }

    /// Records a report from `device` (an address or a device id) at the time `now`.
    pub fn record_at(&self, device: &str, report: &Report, now: Instant) -> Result<(), Refused> {
        if report.message.trim().is_empty() {
            return Err(Refused::Empty);
        }
        self.admit(device, now)?;
        let message = cut(report.message.trim(), MAX_MESSAGE);
        let stack = cut(&report.stack, MAX_STACK);
        let (app, page) = (cut(&report.app, MAX_FIELD), cut(&report.page, MAX_FIELD));
        let session = report.session.as_deref().map(|s| cut(s, MAX_FIELD)).unwrap_or_default();
        let kind = format!("{:?}", report.kind).to_lowercase();
        if report.kind == Kind::Crash {
            tracing::error!(target: "clients", kind = %kind, app = %app, page = %page, session = %session, stack = %stack, "{message}");
        } else {
            tracing::warn!(target: "clients", kind = %kind, app = %app, page = %page, session = %session, stack = %stack, "{message}");
        }
        Ok(())
    }

    /// Records a report now.
    pub fn record(&self, device: &str, report: &Report) -> Result<(), Refused> {
        self.record_at(device, report, Instant::now())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    fn report(msg: &str) -> Report {
        serde_json::from_str(&format!(r#"{{"kind":"player","message":"{msg}","app":"web 1.0"}}"#)).expect("report")
    }

    #[test]
    fn reports_are_recorded_under_clients_and_cleaned() {
        let dir = tempfile::tempdir().expect("dir");
        let (log, layer) = crate::build(dir.path(), "error", false).expect("start");
        let c = ClientErrors::new();
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            tracing::callsite::rebuild_interest_cache();
            c.record("phone", &report("MEDIA_ERR_DECODE at https://h/x?token=abc123")).expect("recorded");
        });
        let recent = log.logger().recent();
        assert_eq!(recent.len(), 1);
        assert_eq!(recent[0].cat, "clients");
        assert_eq!(recent[0].attr("kind"), Some("player"));
        assert!(!recent[0].msg.contains("abc123"));
    }

    #[test]
    fn a_noisy_device_is_slowed_and_the_minute_resets() {
        let c = ClientErrors::new();
        let t0 = Instant::now();
        let _ = tracing::subscriber::set_default(tracing_subscriber::registry());
        for _ in 0..PER_DEVICE_PER_MINUTE {
            c.record_at("a", &report("x"), t0).expect("ok");
        }
        assert_eq!(c.record_at("a", &report("x"), t0), Err(Refused::DeviceBusy));
        c.record_at("b", &report("x"), t0).expect("another device is fine");
        c.record_at("a", &report("x"), t0 + Duration::from_secs(61)).expect("next minute");
        assert_eq!(c.record_at("a", &report("  "), t0), Err(Refused::Empty));
    }

    #[test]
    fn everyone_together_is_limited_too() {
        let c = ClientErrors::new();
        let t0 = Instant::now();
        let _ = tracing::subscriber::set_default(tracing_subscriber::registry());
        for i in 0..PER_MINUTE {
            c.record_at(&format!("d{i}"), &report("x"), t0).expect("ok");
        }
        assert_eq!(c.record_at("late", &report("x"), t0), Err(Refused::Busy));
    }
}
