// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The execution trace recorder: what every task was doing, kept for the last 15 seconds (setting `logTrace`), or
//! captured in detail to a file for a set time.
//!
//! Go's execution trace shows what each goroutine did and waited for. The Rust equivalent is the entering and leaving
//! of `tracing` spans, with the thread and the moment, which shows the same: where time went and what was waiting.

use std::{
    collections::VecDeque,
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::hub::Logger;

/// How much of the trace is kept, at least.
pub const WINDOW: Duration = Duration::from_secs(15);
/// The most entries kept, whatever their age.
pub const MAX_ENTRIES: usize = 200_000;

#[derive(Debug)]
struct Entry {
    at: Instant,
    thread: String,
    kind: &'static str,
    name: String,
    target: String,
}

impl Entry {
    fn line(&self, start: Instant) -> String {
        serde_json::json!({
            "ms": self.at.saturating_duration_since(start).as_secs_f64() * 1000.0,
            "thread": self.thread,
            "kind": self.kind,
            "span": self.name,
            "target": self.target,
        })
        .to_string()
    }
}

/// The trace recorder.
#[derive(Debug)]
pub struct Trace {
    on: AtomicBool,
    start: Instant,
    ring: Mutex<VecDeque<Entry>>,
    sink: Mutex<Option<(BufWriter<File>, Instant)>>,
}

impl Default for Trace {
    fn default() -> Self {
        Trace {
            on: AtomicBool::new(false),
            start: Instant::now(),
            ring: Mutex::new(VecDeque::new()),
            sink: Mutex::new(None),
        }
    }
}

impl Trace {
    /// Whether it is keeping the trace.
    pub fn on(&self) -> bool {
        self.on.load(Ordering::Relaxed)
    }

    /// Turns the recorder on or off. Off forgets what it held.
    pub fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::Relaxed);
        if !on && self.sink.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
            self.ring.lock().unwrap_or_else(PoisonError::into_inner).clear();
        }
    }

    pub(crate) fn add(&self, kind: &'static str, name: &str, target: &str) {
        let e = Entry {
            at: Instant::now(),
            thread: std::thread::current()
                .name()
                .map_or_else(|| format!("{:?}", std::thread::current().id()), str::to_string),
            kind,
            name: name.into(),
            target: target.into(),
        };
        if let Some((w, until)) = self.sink.lock().unwrap_or_else(PoisonError::into_inner).as_mut()
            && e.at <= *until
        {
            let _ = writeln!(w, "{}", e.line(self.start));
        }
        let mut ring = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
        while ring.front().is_some_and(|f| e.at.duration_since(f.at) > WINDOW) || ring.len() >= MAX_ENTRIES {
            ring.pop_front();
        }
        ring.push_back(e);
    }

    /// Writes the last seconds as lines of JSON; returns how many. Fails when the recorder is off.
    pub fn write(&self, out: &mut impl Write) -> std::io::Result<usize> {
        if !self.on() {
            return Err(std::io::Error::other("the execution trace isn't being kept"));
        }
        let ring = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
        for e in ring.iter() {
            writeln!(out, "{}", e.line(self.start))?;
        }
        Ok(ring.len())
    }

    /// How many entries are held.
    pub fn len(&self) -> usize {
        self.ring.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// Whether nothing is held.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn finish(&self) {
        if let Some((mut w, _)) = self.sink.lock().unwrap_or_else(PoisonError::into_inner).take() {
            let _ = w.flush();
        }
    }
}

impl Logger {
    /// A time-limited detailed capture: every area is recorded at its most detailed level and every span entered or
    /// left is written to `file`, for `duration`. Then everything goes back as it was.
    pub fn capture_trace(&self, file: &Path, duration: Duration) -> std::io::Result<()> {
        let f = File::create(file)?;
        let t = self.trace();
        let was_on = t.on();
        t.on.store(true, Ordering::Relaxed);
        *t.sink.lock().unwrap_or_else(PoisonError::into_inner) = Some((BufWriter::new(f), Instant::now() + duration));
        self.record_everything(duration);
        let me = self.clone();
        std::thread::Builder::new().name("log-capture".into()).spawn(move || {
            std::thread::sleep(duration);
            me.trace().finish();
            if !was_on {
                me.trace().set_on(false);
            }
        })?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn spans_are_kept_for_a_short_while_and_captured_to_a_file() {
        let dir = tempfile::tempdir().expect("dir");
        let (log, layer) = crate::build(dir.path(), "info", false).expect("start");
        let logger = log.logger();
        let file = dir.path().join("trace.jsonl");
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), || {
            tracing::callsite::rebuild_interest_cache();
            assert!(logger.trace().write(&mut Vec::new()).is_err(), "off by default");
            logger.trace().set_on(true);
            logger.capture_trace(&file, std::time::Duration::from_millis(400)).expect("capture");
            {
                let span = tracing::info_span!("scan");
                let _in = span.enter();
            }
            let mut out = Vec::new();
            let n = logger.trace().write(&mut out).expect("write");
            assert!(n >= 2, "enter and exit: {n}");
            assert!(String::from_utf8_lossy(&out).contains("\"span\":\"scan\""));
            std::thread::sleep(std::time::Duration::from_millis(900));
        });
        let text = std::fs::read_to_string(&file).expect("capture file");
        assert!(text.contains("\"kind\":\"enter\"") && text.contains("\"kind\":\"exit\""), "{text}");
        assert!(logger.recording_until().is_none(), "the detailed level went back");
    }
}
