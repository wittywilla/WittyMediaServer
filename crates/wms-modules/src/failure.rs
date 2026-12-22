// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What went wrong when the server asked a module something, told apart the same way wherever it asks. A problem's code
//! says it, as the SDK's list of codes has them; this turns that into the few things that make a difference to whoever
//! asked.

use std::time::{Duration, Instant};

use witty_api::Problem;
use witty_hostkit::process::{Process, State};

/// Why a module didn't do what it was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Failure {
    /// It isn't installed, is turned off, or is being stopped.
    Off,
    /// It needs a permission it wasn't given.
    NotAllowed,
    /// Its program didn't start, ended by itself, or was ended for using too much memory. It starts again by itself.
    Crashed,
    /// It crashed so often that it stays off until someone turns it on again.
    GaveUp,
    /// It runs, and gave no answer in time.
    Late,
    /// It has as much to do as it can take, and says so.
    Busy,
    /// That part of it is turned off, it says.
    TurnedOff,
    /// It isn't set up yet, it says.
    NotSetUp,
    /// Something it needs isn't there, it says.
    Lacks,
    /// It answered no: to what was asked, not for a fault of its own.
    Refused,
    /// It failed, or answered what can't be used.
    Failed,
}

impl Failure {
    /// What a problem means. The host's own codes start with WM; any other is the module's.
    pub fn of(p: &Problem) -> Failure {
        match p.code.as_str() {
            "WM5004" => Failure::Off,
            "WM2003" => Failure::NotAllowed,
            "WM5001" | "WM5002" | "WM5005" | "WM5012" => Failure::Crashed,
            "WM5003" => Failure::GaveUp,
            "WM3005" => Failure::Late,
            "WM5007" | "WM4053" => Failure::Busy,
            "WM4054" => Failure::TurnedOff,
            "WM4055" => Failure::NotSetUp,
            "WM4056" => Failure::Lacks,
            _ if p.status == 429 => Failure::Busy,
            code if p.status == 503 && !code.starts_with("WM") => Failure::Busy,
            _ if (400..500).contains(&p.status) => Failure::Refused,
            _ => Failure::Failed,
        }
    }

    /// Whether the same question may well be answered in a little while, with nobody doing anything about it.
    pub fn passes(self) -> bool {
        matches!(self, Failure::Crashed | Failure::Late | Failure::Busy)
    }
}

/// How long a module that says it is busy (WM4053) asks to be left alone. `None` for any other problem.
pub(crate) fn busy_for(p: &Problem) -> Option<Duration> {
    let said = p.retry_after.map(|s| Duration::from_secs(s.get().into()));
    (p.code == "WM4053").then(|| said.unwrap_or(AGAIN).min(MOST_BUSY))
}

/// How long to wait for a module that is busy and doesn't say until when, and the most it is believed.
const AGAIN: Duration = Duration::from_secs(60);
const MOST_BUSY: Duration = Duration::from_secs(24 * 60 * 60);

/// Waits a moment for the host to notice that a process whose connection broke has ended. Until it does, each call
/// goes to the dead process and fails at once, so one crash would look like many calls without an answer.
async fn noticed(p: &Process) {
    for _ in 0..50 {
        if p.state() != State::Running {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Tells a process that ended while it was asked from one that is only slow: to the caller, both are a call without an
/// answer. `began` is when it was asked, and `within` how long it had.
pub(crate) async fn explain(p: &Process, began: Instant, within: Duration, problem: Problem) -> Problem {
    if problem.code != "WM3005" {
        return problem;
    }
    // Before its time was up, no answer means that the connection broke.
    if began.elapsed() < within {
        noticed(p).await;
    }
    let why = || match p.why() {
        why if why.is_empty() => problem.detail.clone(),
        why => why,
    };
    match p.state() {
        State::Running => problem,
        State::Disabled => Problem::new(503, "WM5003", "The module is turned off after crashing", why()),
        _ => Problem::new(503, "WM5002", "The module stopped by itself", why()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_problem_says_what_kind_of_failure_it_is() {
        let of = |status, code: &str| Failure::of(&Problem::new(status, code, "T", ""));
        for (status, code, is, passes) in [
            (404, "WM5004", Failure::Off, false),
            (403, "WM2003", Failure::NotAllowed, false),
            (503, "WM5001", Failure::Crashed, true),
            (503, "WM5002", Failure::Crashed, true),
            (503, "WM5005", Failure::Crashed, true),
            (503, "WM5003", Failure::GaveUp, false),
            (503, "WM3005", Failure::Late, true),
            (429, "WM5007", Failure::Busy, true),
            (429, "ECHO1", Failure::Busy, true),
            (503, "WM4053", Failure::Busy, true),
            (403, "WM4054", Failure::TurnedOff, false),
            (409, "WM4055", Failure::NotSetUp, false),
            (424, "WM4056", Failure::Lacks, false),
            (503, "ECHO1", Failure::Busy, true),
            (409, "ECHO1", Failure::Refused, false),
            (422, "WM3002", Failure::Refused, false),
            (500, "ECHO1", Failure::Failed, false),
            (502, "WM3006", Failure::Failed, false),
            (500, "WM3000", Failure::Failed, false),
        ] {
            assert_eq!((of(status, code), of(status, code).passes()), (is, passes), "{status} {code}");
        }
    }

    #[test]
    fn a_busy_module_says_until_when() {
        let busy = |code: &str, after| {
            let mut p = Problem::new(503, code, "T", "");
            p.retry_after = std::num::NonZeroU32::new(after);
            busy_for(&p).map(|d| d.as_secs())
        };
        assert_eq!(busy("WM4053", 90), Some(90));
        assert_eq!(busy("WM4053", 0), Some(60), "it didn't say");
        assert_eq!(busy("WM4053", u32::MAX), Some(24 * 60 * 60), "nobody waits for ever");
        assert_eq!(busy("ECHO1", 90), None);
    }
}
