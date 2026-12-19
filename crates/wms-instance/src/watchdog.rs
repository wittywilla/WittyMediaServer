// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The crash and hang watch.
//!
//! A server that has stopped answering is, from inside, only a lot of tasks waiting. The watchdog asks the server, every
//! few seconds, whether it still answers, and when it hasn't for a while, says so through a hook, which the diagnostics
//! use to write the crash report (SYS-193). Checks run as tasks of their own: one that never returns can't stop the
//! others being asked.

use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use tokio::{sync::watch, time::MissedTickBehavior};

/// How a check answers: `Ok`, or in words what is wrong.
pub type CheckResult = Result<(), String>;

type CheckFuture = Pin<Box<dyn Future<Output = CheckResult> + Send>>;

/// One question the watchdog asks, such as whether the web address answers or the database is free.
pub struct Check {
    /// What is asked, for the report.
    pub name: String,
    /// How many times [`Timings::hang_after`] it may fail before that's a hang: a database busy with a long scan is slow,
    /// not stuck. 0 is once.
    pub patience: u32,
    run: Arc<dyn Fn() -> CheckFuture + Send + Sync>,
}

impl Check {
    /// A check. `run` is called every round and given the time limit by the watchdog.
    pub fn new<F, Fut>(name: &str, patience: u32, run: F) -> Check
    where
        F: Fn() -> Fut + Send + Sync + 'static,
        Fut: Future<Output = CheckResult> + Send + 'static,
    {
        Check { name: name.to_owned(), patience, run: Arc::new(move || Box::pin(run())) }
    }
}

/// The watchdog's timings.
#[derive(Debug, Clone, Copy)]
pub struct Timings {
    /// How often each check is asked.
    pub every: Duration,
    /// How long one may take.
    pub limit: Duration,
    /// Failing this long is a hang.
    pub hang_after: Duration,
    /// A second look, to tell stuck from slow.
    pub again: Duration,
    /// Between hangs written down.
    pub gap: Duration,
    /// The watchdog's own clock falling this far behind is a failure of the process itself.
    pub heartbeat_lag: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Timings {
            every: Duration::from_secs(2),
            limit: Duration::from_secs(2),
            hang_after: Duration::from_secs(10),
            again: Duration::from_secs(30),
            gap: Duration::from_secs(10 * 60),
            heartbeat_lag: Duration::from_secs(5),
        }
    }
}

/// A hang, for the crash report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hang {
    /// 1 for the first look, 2 for the second, to tell stuck from slow.
    pub look: u8,
    /// How long it has been failing.
    pub for_how_long: Duration,
    /// Which checks fail, and what each said.
    pub failing: String,
    /// One sentence for a person.
    pub summary: String,
    /// What was asked, and how it went.
    pub details: String,
}

/// What happens when a hang is found, or ends.
pub trait Hook: Send + Sync {
    /// A hang was found. The diagnostics write it down.
    fn hang(&self, hang: &Hang);
    /// The server answers again, after this long.
    fn recovered(&self, _after: Duration) {}
}

impl<F: Fn(&Hang) + Send + Sync> Hook for F {
    fn hang(&self, hang: &Hang) {
        self(hang)
    }
}

#[derive(Default)]
struct State {
    failing: BTreeMap<String, Instant>,
    last_error: BTreeMap<String, String>,
    episode: Option<Instant>,
    dumps: u8,
    last_dump: Option<Instant>,
}

/// What the judgment of a round was.
#[derive(Debug, PartialEq)]
enum Verdict {
    Nothing,
    Recovered(Duration),
    Dump(Hang),
}

struct Shared {
    checks: Vec<(String, u32)>,
    timings: Timings,
    state: Mutex<State>,
}

impl Shared {
    fn note(&self, name: &str, asked: Instant, result: CheckResult) {
        let Ok(mut state) = self.state.lock() else { return };
        match result {
            Ok(()) => {
                state.failing.remove(name);
                state.last_error.remove(name);
            }
            Err(why) => {
                state.failing.entry(name.to_owned()).or_insert(asked);
                state.last_error.insert(name.to_owned(), why);
            }
        }
    }

    fn describe(&self, state: &State) -> String {
        state
            .failing
            .keys()
            .map(|n| format!("{n} ({})", state.last_error.get(n).map(String::as_str).unwrap_or("")))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn details(&self, state: &State, now: Instant) -> String {
        let mut text = String::from("What was asked, and how it went:\n");
        for (name, _) in &self.checks {
            match state.failing.get(name) {
                Some(since) => text.push_str(&format!(
                    "  {name}: failing for {}s: {}\n",
                    now.saturating_duration_since(*since).as_secs(),
                    state.last_error.get(name).map(String::as_str).unwrap_or("")
                )),
                None => text.push_str(&format!("  {name}: fine\n")),
            }
        }
        text
    }

    /// Decides whether what's failing is a hang: once when it's been long enough, and once more a little later, to tell
    /// stuck from slow. A hang is written down at most once per `gap`.
    fn judge(&self, now: Instant) -> Verdict {
        let Ok(mut state) = self.state.lock() else { return Verdict::Nothing };
        if state.failing.is_empty() {
            return match state.episode.take() {
                Some(began) => {
                    state.dumps = 0;
                    Verdict::Recovered(now.saturating_duration_since(began))
                }
                None => Verdict::Nothing,
            };
        }
        let t = &self.timings;
        let mut failing_for = Duration::ZERO;
        let mut over = false;
        let mut since: Option<Instant> = None;
        for (name, patience) in &self.checks {
            let Some(began) = state.failing.get(name) else { continue };
            let d = now.saturating_duration_since(*began);
            failing_for = failing_for.max(d);
            since = Some(since.map_or(*began, |s| s.min(*began)));
            if d >= t.hang_after * (*patience).max(1) {
                over = true;
            }
        }
        let look = match state.episode {
            None if !over => 0,
            None => {
                state.episode = since;
                if state.last_dump.is_none_or(|last| now.saturating_duration_since(last) >= t.gap) { 1 } else { 0 }
            }
            Some(_)
                if state.dumps == 1
                    && state.last_dump.is_some_and(|last| now.saturating_duration_since(last) >= t.again) =>
            {
                2
            }
            Some(_) => 0,
        };
        if look == 0 {
            return Verdict::Nothing;
        }
        state.dumps = look;
        state.last_dump = Some(now);
        let what = self.describe(&state);
        let secs = failing_for.as_secs();
        let summary = if look == 2 {
            format!("The server was still not answering after {secs}s: {what}.")
        } else {
            format!("The server stopped answering for {secs}s: {what}.")
        };
        Verdict::Dump(Hang {
            look,
            for_how_long: failing_for,
            failing: what,
            summary,
            details: self.details(&state, now),
        })
    }
}

/// A running watchdog. Dropping it, or [`stop`](Self::stop), ends it.
pub struct Watchdog {
    shared: Arc<Shared>,
    hook: Arc<dyn Hook>,
    stop: watch::Sender<bool>,
}

impl Watchdog {
    /// Starts watching, until [`stop`](Self::stop) or the drop. A heartbeat of the watchdog's own is added to `checks`,
    /// for a process so busy that nothing gets to run. Must be called inside a tokio runtime.
    pub fn start(checks: Vec<Check>, timings: Timings, hook: impl Hook + 'static) -> Watchdog {
        let mut names: Vec<(String, u32)> = checks.iter().map(|c| (c.name.clone(), c.patience)).collect();
        names.push(("heartbeat".into(), 0));
        let shared = Arc::new(Shared { checks: names, timings, state: Mutex::new(State::default()) });
        let hook: Arc<dyn Hook> = Arc::new(hook);
        let (stop, stopped) = watch::channel(false);
        tokio::spawn(run(shared.clone(), hook.clone(), checks, stopped));
        Watchdog { shared, hook, stop }
    }

    /// Ends the watch.
    pub fn stop(&self) {
        let _ = self.stop.send(true);
    }

    /// Called as the server begins to stop. A stop while it isn't answering, or soon after, is very likely someone giving
    /// up on it: what it was doing is reported, as the watchdog may not have had the chance.
    pub fn stopping(&self) -> Option<Hang> {
        let now = Instant::now();
        let state = self.shared.state.lock().ok()?;
        let t = &self.shared.timings;
        let what = self.shared.describe(&state);
        let summary = match (state.episode, state.failing.is_empty(), state.last_dump) {
            (Some(began), _, _) => format!(
                "The server was asked to stop while it wasn't answering, for {}s: {what}.",
                now.saturating_duration_since(began).as_secs()
            ),
            (None, false, _) => format!("The server was asked to stop while it was slow to answer: {what}."),
            (None, true, Some(last)) if now.saturating_duration_since(last) < t.gap => {
                format!(
                    "The server was asked to stop {}s after it had stopped answering.",
                    now.saturating_duration_since(last).as_secs()
                )
            }
            _ => return None,
        };
        if state.last_dump.is_some_and(|last| now.saturating_duration_since(last) < t.again) {
            return None; // just written down
        }
        let hang = Hang {
            look: 1,
            for_how_long: state.episode.map(|b| now.saturating_duration_since(b)).unwrap_or_default(),
            failing: what,
            summary,
            details: self.shared.details(&state, now),
        };
        drop(state);
        self.hook.hang(&hang);
        Some(hang)
    }
}

impl Drop for Watchdog {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn run(shared: Arc<Shared>, hook: Arc<dyn Hook>, checks: Vec<Check>, mut stopped: watch::Receiver<bool>) {
    let t = shared.timings;
    let mut tick = tokio::time::interval(t.every);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    tick.tick().await; // the first tick is at once
    let busy: Arc<Mutex<BTreeMap<String, bool>>> = Arc::default();
    let mut last_beat = Instant::now();
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = stopped.changed() => return,
        }
        let now = Instant::now();
        // The watchdog's own clock: late by more than allowed means the process was too busy, or was paused.
        let lag = now.saturating_duration_since(last_beat).saturating_sub(t.every);
        last_beat = now;
        shared.note(
            "heartbeat",
            now,
            if lag > t.heartbeat_lag {
                Err(format!("the watchdog itself ran {}s late: the process is too busy, or was paused", lag.as_secs()))
            } else {
                Ok(())
            },
        );
        for check in &checks {
            let already = {
                let Ok(mut busy) = busy.lock() else { continue };
                let was = busy.get(&check.name).copied().unwrap_or(false);
                busy.insert(check.name.clone(), true);
                was
            };
            if already {
                shared.note(&check.name, now, Err("still waiting for the last check to answer".into()));
                continue;
            }
            // Its own task: one that never answers must not stop the others being asked, and isn't asked again until it does.
            let (shared, busy, name, future) = (shared.clone(), busy.clone(), check.name.clone(), (check.run)());
            tokio::spawn(async move {
                let asked = Instant::now();
                // The check runs on a task of its own: one that overruns keeps running, and isn't asked again until it ends.
                let mut task = tokio::spawn(future);
                match tokio::time::timeout(t.limit, &mut task).await {
                    Ok(Ok(result)) => shared.note(&name, asked, result),
                    Ok(Err(_)) => shared.note(&name, asked, Err("the check crashed".into())),
                    Err(_) => {
                        shared.note(&name, asked, Err(format!("no answer in {}ms", t.limit.as_millis())));
                        // Late answers still count once it ends.
                        if let Ok(result) = task.await {
                            shared.note(&name, asked, result);
                        }
                    }
                }
                if let Ok(mut busy) = busy.lock() {
                    busy.insert(name, false);
                }
            });
        }
        // Give the checks of this round their time before judging.
        tokio::select! {
            _ = tokio::time::sleep(t.limit.min(t.every) / 2) => {}
            _ = stopped.changed() => return,
        }
        match shared.judge(Instant::now()) {
            Verdict::Nothing => {}
            Verdict::Recovered(after) => {
                tracing::warn!(cat = "server", after = ?after, "the server is answering again");
                hook.recovered(after);
            }
            Verdict::Dump(hang) => {
                tracing::error!(cat = "server", for_how_long = ?hang.for_how_long, failing = %hang.failing, look = hang.look, "the server stopped answering");
                hook.hang(&hang);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::*;

    fn shared(timings: Timings, checks: &[(&str, u32)]) -> Shared {
        Shared {
            checks: checks.iter().map(|(n, p)| (n.to_string(), *p)).collect(),
            timings,
            state: Mutex::new(State::default()),
        }
    }

    #[test]
    fn judging_follows_the_spec_timings() {
        let s = shared(Timings::default(), &[("web", 0), ("database", 3)]);
        let t0 = Instant::now();
        let at = |secs: u64| t0 + Duration::from_secs(secs);
        s.note("web", t0, Err("no answer".into()));
        assert_eq!(s.judge(at(9)), Verdict::Nothing, "9 seconds is slow, not a hang");
        let Verdict::Dump(first) = s.judge(at(10)) else { panic!("10 seconds is a hang") };
        assert_eq!((first.look, first.for_how_long), (1, Duration::from_secs(10)));
        assert!(first.summary.contains("web (no answer)"));
        assert!(first.details.contains("database: fine"));
        assert_eq!(s.judge(at(25)), Verdict::Nothing, "looks again at 30 seconds");
        let Verdict::Dump(second) = s.judge(at(40)) else { panic!("a second look") };
        assert_eq!(second.look, 2);
        assert!(second.summary.contains("still not answering"));
        assert_eq!(s.judge(at(100)), Verdict::Nothing, "only two looks in an episode");
        s.note("web", at(101), Ok(()));
        assert!(matches!(s.judge(at(102)), Verdict::Recovered(d) if d == Duration::from_secs(102)));
        // A new hang soon after is not written down again: at most every 10 minutes.
        s.note("web", at(110), Err("again".into()));
        assert_eq!(s.judge(at(125)), Verdict::Nothing);
        s.note("web", at(110), Ok(()));
        s.judge(at(126));
        s.note("web", at(700), Err("later".into()));
        assert!(matches!(s.judge(at(711)), Verdict::Dump(_)), "ten minutes on, it's written down again");
    }

    #[test]
    fn patience_lets_a_busy_check_be_slow() {
        let s = shared(Timings::default(), &[("database", 3)]);
        let t0 = Instant::now();
        s.note("database", t0, Err("busy".into()));
        assert_eq!(s.judge(t0 + Duration::from_secs(29)), Verdict::Nothing);
        assert!(matches!(s.judge(t0 + Duration::from_secs(30)), Verdict::Dump(_)));
    }

    fn quick() -> Timings {
        Timings {
            every: Duration::from_millis(20),
            limit: Duration::from_millis(30),
            hang_after: Duration::from_millis(120),
            again: Duration::from_millis(250),
            gap: Duration::from_secs(60),
            heartbeat_lag: Duration::from_secs(5),
        }
    }

    #[tokio::test]
    async fn a_stuck_check_is_a_hang_and_it_ends_when_it_answers() {
        let stuck = Arc::new(AtomicBool::new(true));
        let calls = Arc::new(AtomicUsize::new(0));
        let check = {
            let (stuck, calls) = (stuck.clone(), calls.clone());
            Check::new("web address", 0, move || {
                let (stuck, calls) = (stuck.clone(), calls.clone());
                async move {
                    calls.fetch_add(1, Ordering::SeqCst);
                    if stuck.load(Ordering::SeqCst) {
                        std::future::pending::<()>().await;
                    }
                    Ok(())
                }
            })
        };
        let looks = Arc::new(Mutex::new(Vec::new()));
        let recovered = Arc::new(AtomicBool::new(false));
        struct H(Arc<Mutex<Vec<Hang>>>, Arc<AtomicBool>);
        impl Hook for H {
            fn hang(&self, hang: &Hang) {
                self.0.lock().unwrap().push(hang.clone());
            }
            fn recovered(&self, _: Duration) {
                self.1.store(true, Ordering::SeqCst);
            }
        }
        let dog = Watchdog::start(vec![check], quick(), H(looks.clone(), recovered.clone()));
        for _ in 0..200 {
            if looks.lock().unwrap().len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        {
            let looks = looks.lock().unwrap();
            assert_eq!(looks.iter().map(|h| h.look).collect::<Vec<_>>(), [1, 2], "two looks");
            assert!(looks[0].failing.contains("web address"));
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1, "a check that never answers isn't asked again");
        // Stopping while it's hung reports what it was doing at once (the second look was just written).
        stuck.store(false, Ordering::SeqCst);
        dog.stop();
    }

    #[tokio::test]
    async fn a_healthy_server_is_never_reported() {
        let looks = Arc::new(AtomicUsize::new(0));
        let counted = looks.clone();
        let dog = Watchdog::start(vec![Check::new("fine", 0, || async { Ok(()) })], quick(), move |_: &Hang| {
            counted.fetch_add(1, Ordering::SeqCst);
        });
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(looks.load(Ordering::SeqCst), 0);
        assert!(dog.stopping().is_none());
    }

    #[tokio::test]
    async fn a_failing_check_is_reported_when_the_stop_begins() {
        let reported = Arc::new(Mutex::new(Vec::<Hang>::new()));
        let sink = reported.clone();
        let dog = Watchdog::start(
            vec![Check::new("database", 100, || async { Err("busy".to_owned()) })],
            quick(),
            move |h: &Hang| {
                sink.lock().unwrap().push(h.clone());
            },
        );
        tokio::time::sleep(Duration::from_millis(150)).await;
        let hang = dog.stopping().expect("it was slow when the stop began");
        assert!(
            hang.summary.contains("slow to answer") && hang.summary.contains("database (busy)"),
            "{}",
            hang.summary
        );
        assert_eq!(reported.lock().unwrap().len(), 1);
    }
}
