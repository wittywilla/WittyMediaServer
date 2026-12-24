// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Statistics for the statistics screen, costing nothing when nobody looks.
//!
//! There is no timer here. The server asks for a sample ([`Collector::sample`]) when it wants one: every two
//! seconds while somebody is watching ([`Collector::watch`] says whether anyone is), once a minute otherwise.
//! Samples go into a live ring (ten minutes at two seconds), a minute ring (a day) and, one row an hour, into a
//! history kept for 90 days that can be saved to and loaded from a file.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

pub use crate::machine::live::{CpuView, DiskView, MemoryView, NetView, ProcessView, Sample, Temp, VolumeView};
use crate::machine::live::{Reader, percent};

/// Samples in the live ring: ten minutes at one every two seconds.
pub const LIVE_LEN: usize = 300;
/// Samples in the minute ring: a day.
pub const LOW_LEN: usize = 24 * 60;
/// Hourly rows kept: 90 days.
pub const KEEP_HOURS: usize = 90 * 24;
/// Most points a chart is given.
pub const MAX_POINTS: usize = 240;
/// A spans up to this long is read from the live ring when it has samples.
pub const LIVE_SPAN_SECS: i64 = 600;

/// Every series a history can be asked for, in a steady order.
pub const SERIES_NAMES: [&str; SERIES_COUNT] = [
    "cpu",
    "memory",
    "swap",
    "netRx",
    "netTx",
    "diskRead",
    "diskWrite",
    "processCpu",
    "rss",
    "tasks",
    "streams",
    "transcodes",
    "games",
];

/// How many series there are.
pub const SERIES_COUNT: usize = 13;

// The 0.9 server also kept the Go heap size; a Rust program has no such figure, so `rss` stands for its memory
// and `tasks` (its asynchronous tasks, from the server) replaces the count of goroutines.

/// Says how many of the server's own things are going on. The server supplies it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// People watching or listening.
    pub streams: usize,
    /// Of those, being converted.
    pub transcodes: usize,
    /// Game sessions.
    pub games: usize,
    /// Asynchronous tasks the server is running.
    pub tasks: usize,
}

type CountsFn = Arc<dyn Fn() -> Counts + Send + Sync>;

/// One row of a ring: every series at one moment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Unix seconds.
    pub t: i64,
    /// The series, in [`SERIES_NAMES`] order.
    pub v: [f32; SERIES_COUNT],
}

impl Point {
    /// The row for a sample and the server's counts.
    pub fn of(s: &Sample, c: Counts) -> Self {
        let mut p = Point { t: s.time, v: [0.0; SERIES_COUNT] };
        if let Some(cpu) = &s.cpu {
            p.v[0] = cpu.percent as f32;
        }
        if let Some(m) = &s.memory {
            p.v[1] = percent(m.used, m.total) as f32;
            p.v[2] = percent(m.swap_used, m.swap_total) as f32;
        }
        p.v[3] = s.net.iter().map(|n| n.rx_rate).sum::<f64>() as f32;
        p.v[4] = s.net.iter().map(|n| n.tx_rate).sum::<f64>() as f32;
        p.v[5] = s.disks.iter().map(|d| d.read_rate).sum::<f64>() as f32;
        p.v[6] = s.disks.iter().map(|d| d.write_rate).sum::<f64>() as f32;
        if let Some(pr) = &s.process {
            p.v[7] = pr.cpu_percent as f32;
            p.v[8] = pr.rss as f32;
        }
        p.v[9] = c.tasks as f32;
        p.v[10] = c.streams as f32;
        p.v[11] = c.transcodes as f32;
        p.v[12] = c.games as f32;
        p
    }
}

/// Keeps the last `n` points.
#[derive(Debug, Clone)]
pub struct Ring {
    buf: VecDeque<Point>,
    cap: usize,
}

impl Ring {
    /// A ring that holds `n` points.
    pub fn new(n: usize) -> Self {
        Self { buf: VecDeque::with_capacity(n.min(LOW_LEN)), cap: n.max(1) }
    }

    /// Adds a point, forgetting the oldest when full.
    pub fn add(&mut self, p: Point) {
        if self.buf.len() == self.cap {
            self.buf.pop_front();
        }
        self.buf.push_back(p);
    }

    /// The points from a time on, oldest first.
    pub fn since(&self, t: i64) -> Vec<Point> {
        self.buf.iter().filter(|p| p.t >= t && p.t != 0).copied().collect()
    }

    /// How many points are held.
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// True when nothing is held.
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }
}

/// One hour's summary of every series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HourRow {
    /// Unix seconds at the start of the hour.
    pub hour: i64,
    /// Average of each series, in [`SERIES_NAMES`] order.
    pub avg: Vec<f64>,
    /// Highest value of each series.
    pub peak: Vec<f64>,
}

/// Adds up the current hour.
#[derive(Debug, Clone, Default)]
pub struct HourTally {
    hour: i64,
    n: usize,
    sum: [f64; SERIES_COUNT],
    peak: [f64; SERIES_COUNT],
}

impl HourTally {
    /// Counts a point, and returns the hour just finished when this one starts a new one.
    pub fn add(&mut self, p: &Point) -> Option<HourRow> {
        let hour = p.t - p.t.rem_euclid(3600);
        let mut done = None;
        if self.hour != 0 && hour != self.hour && self.n > 0 {
            done = Some(HourRow {
                hour: self.hour,
                avg: self.sum.iter().map(|s| s / self.n as f64).collect(),
                peak: self.peak.to_vec(),
            });
            *self = Self::default();
        }
        self.hour = hour;
        self.n += 1;
        for (i, v) in p.v.iter().enumerate() {
            self.sum[i] += f64::from(*v);
            self.peak[i] = self.peak[i].max(f64::from(*v));
        }
        done
    }
}

/// A set of series over a time range. Times are Unix seconds. `peak` is present when each point stands for
/// several readings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct History {
    /// Start of the span.
    pub from: i64,
    /// End of the span.
    pub to: i64,
    /// Seconds between points.
    #[serde(rename = "stepSec")]
    pub step: i64,
    /// When each point is.
    pub times: Vec<i64>,
    /// Average of each asked-for series.
    pub series: std::collections::BTreeMap<String, Vec<f64>>,
    /// Highest of each series within a point.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak: Option<std::collections::BTreeMap<String, Vec<f64>>>,
}

/// Why the history could not be saved or loaded.
#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    /// The file could not be read or written.
    #[error("the statistics file {0} could not be read or written: {1}")]
    File(String, std::io::Error),
    /// The file's contents were not a statistics history.
    #[error("the statistics file {0} is not a statistics history: {1}")]
    Format(String, serde_json::Error),
}

#[derive(Serialize, Deserialize)]
struct Saved {
    series: Vec<String>,
    hours: Vec<HourRow>,
}

struct State {
    reader: Reader,
    live: Ring,
    low: Ring,
    latest: Sample,
    hour: HourTally,
    hours: VecDeque<HourRow>,
    last_low: i64,
    beats: u64,
}

/// The sampler: takes readings when asked and keeps them.
pub struct Collector {
    counts: CountsFn,
    watchers: Arc<AtomicUsize>,
    changed: tokio::sync::watch::Sender<u64>,
    state: Mutex<State>,
}

/// Someone is looking at the statistics until this is dropped.
#[derive(Debug)]
pub struct WatchGuard {
    watchers: Arc<AtomicUsize>,
}

impl Drop for WatchGuard {
    fn drop(&mut self) {
        self.watchers.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Collector {
    /// A collector. `counts` tells how many streams, conversions and games are going on.
    pub fn new(counts: impl Fn() -> Counts + Send + Sync + 'static) -> Self {
        Self {
            counts: Arc::new(counts),
            watchers: Arc::new(AtomicUsize::new(0)),
            changed: tokio::sync::watch::channel(0).0,
            state: Mutex::new(State {
                reader: Reader::new(),
                live: Ring::new(LIVE_LEN),
                low: Ring::new(LOW_LEN),
                latest: Sample::default(),
                hour: HourTally::default(),
                hours: VecDeque::new(),
                last_low: 0,
                beats: 0,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Says someone is looking until the guard is dropped. While [`Self::is_watched`] the server should ask for
    /// a sample every two seconds; otherwise once a minute is enough.
    pub fn watch(&self) -> WatchGuard {
        self.watchers.fetch_add(1, Ordering::SeqCst);
        WatchGuard { watchers: Arc::clone(&self.watchers) }
    }

    /// How many are looking.
    pub fn watchers(&self) -> usize {
        self.watchers.load(Ordering::SeqCst)
    }

    /// True when anyone is looking.
    pub fn is_watched(&self) -> bool {
        self.watchers() > 0
    }

    /// Takes a sample now and keeps it. Every fifteenth sample also reads temperatures and volumes, which change
    /// slowly and which a sleeping drive would wake for.
    pub fn sample(&self) -> Sample {
        self.sample_with(true)
    }

    /// Like [`Self::sample`]; with `slow` false, what could wake a sleeping drive is left for a later one.
    pub fn sample_with(&self, slow: bool) -> Sample {
        let counts = (self.counts)();
        let mut st = self.state();
        let full = slow && st.beats.is_multiple_of(15);
        st.beats += u64::from(slow);
        let mut s = st.reader.read(full);
        if !full {
            s.volumes = st.latest.volumes.clone();
            if let (Some(c), Some(old)) = (s.cpu.as_mut(), st.latest.cpu.as_ref()) {
                c.temps = old.temps.clone();
            }
        }
        let p = Point::of(&s, counts);
        st.keep(p);
        st.latest = s.clone();
        drop(st);
        self.changed.send_modify(|n| *n += 1);
        s
    }

    /// The most recent sample (empty before the first).
    pub fn latest(&self) -> Sample {
        self.state().latest.clone()
    }

    /// A receiver that changes whenever a newer sample is there, so a screen can wait for it without polling.
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changed.subscribe()
    }

    /// Adds a row directly, for tests and for loading.
    #[cfg(test)]
    fn push_low(&self, p: Point) {
        self.state().low.add(p);
    }

    /// Reads a history of `span_secs` seconds ending now. Up to ten minutes comes from the live samples if there
    /// are any, up to a day from the minute ones, and beyond that from the hourly rows. No more than
    /// [`MAX_POINTS`] points come back. Names that are not series are left out.
    pub fn read(&self, span_secs: i64, names: &[&str]) -> History {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0));
        self.read_at(now, span_secs, names)
    }

    /// Like [`Self::read`] for a chosen "now".
    pub fn read_at(&self, now: i64, span_secs: i64, names: &[&str]) -> History {
        let from = now - span_secs;
        let names: Vec<&str> = if names.is_empty() { SERIES_NAMES.to_vec() } else { names.to_vec() };
        let idx: Vec<Option<usize>> = names.iter().map(|n| SERIES_NAMES.iter().position(|x| x == n)).collect();
        let mut h = History { from, to: now, ..History::default() };
        if span_secs > 24 * 3600 {
            h.step = 3600;
            let st = self.state();
            let rows: Vec<&HourRow> = st.hours.iter().filter(|r| r.hour >= from && r.hour <= now).collect();
            h.times = rows.iter().map(|r| r.hour).collect();
            let mut peak = std::collections::BTreeMap::new();
            for (n, i) in names.iter().zip(&idx) {
                h.series.insert((*n).to_string(), rows.iter().map(|r| i.map_or(0.0, |i| r.avg[i])).collect());
                peak.insert((*n).to_string(), rows.iter().map(|r| i.map_or(0.0, |i| r.peak[i])).collect());
            }
            h.peak = Some(peak);
            return h;
        }
        let (pts, mut step) = {
            let st = self.state();
            let live = if span_secs <= LIVE_SPAN_SECS { st.live.since(from) } else { Vec::new() };
            if live.is_empty() { (st.low.since(from), 60) } else { (live, 2) }
        };
        let stride = pts.len().div_ceil(MAX_POINTS).max(1);
        step *= stride as i64;
        h.step = step;
        let mut peak = (stride > 1).then(std::collections::BTreeMap::new);
        for n in &names {
            h.series.insert((*n).to_string(), Vec::new());
            if let Some(p) = peak.as_mut() {
                p.insert((*n).to_string(), Vec::new());
            }
        }
        for chunk in pts.chunks(stride) {
            h.times.push(chunk[chunk.len() - 1].t);
            for (n, i) in names.iter().zip(&idx) {
                let Some(i) = *i else { continue };
                let sum: f64 = chunk.iter().map(|p| f64::from(p.v[i])).sum();
                let top = chunk.iter().map(|p| f64::from(p.v[i])).fold(0.0, f64::max);
                if let Some(s) = h.series.get_mut(*n) {
                    s.push(sum / chunk.len() as f64);
                }
                if let Some(p) = peak.as_mut().and_then(|p| p.get_mut(*n)) {
                    p.push(top);
                }
            }
        }
        h.peak = peak;
        h
    }

    /// Saves the hourly history to a file the caller names (written to a temporary file first, then moved in).
    pub fn save(&self, path: &Path) -> Result<(), HistoryError> {
        let saved = {
            let st = self.state();
            Saved {
                series: SERIES_NAMES.iter().map(|s| (*s).to_string()).collect(),
                hours: st.hours.iter().cloned().collect(),
            }
        };
        let name = path.display().to_string();
        let text = serde_json::to_vec(&saved).map_err(|e| HistoryError::Format(name.clone(), e))?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path)).map_err(|e| HistoryError::File(name, e))
    }

    /// Loads hourly history saved earlier. A file with another list of series is ignored (nothing is carried
    /// over from older versions); a missing file is not an error. Rows older than 90 days are dropped.
    pub fn load(&self, path: &Path) -> Result<usize, HistoryError> {
        let name = path.display().to_string();
        let text = match std::fs::read(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(e) => return Err(HistoryError::File(name, e)),
        };
        let saved: Saved = serde_json::from_slice(&text).map_err(|e| HistoryError::Format(name, e))?;
        if saved.series != SERIES_NAMES {
            return Ok(0);
        }
        let mut st = self.state();
        let keep_from = st.hours.back().map_or(0, |r| r.hour);
        for r in saved
            .hours
            .into_iter()
            .filter(|r| r.avg.len() == SERIES_COUNT && r.peak.len() == SERIES_COUNT && r.hour > keep_from)
        {
            st.push_hour(r);
        }
        Ok(st.hours.len())
    }

    /// The hourly rows kept, oldest first.
    pub fn hours(&self) -> Vec<HourRow> {
        self.state().hours.iter().cloned().collect()
    }
}

impl State {
    /// Keeps a sample: always in the live ring; once a minute in the minute ring and the hour's tally.
    fn keep(&mut self, p: Point) {
        self.live.add(p);
        if p.t - self.last_low >= 55 {
            self.last_low = p.t;
            self.low.add(p);
            if let Some(row) = self.hour.add(&p) {
                self.push_hour(row);
            }
        }
    }

    fn push_hour(&mut self, row: HourRow) {
        self.hours.push_back(row);
        while self.hours.len() > KEEP_HOURS {
            self.hours.pop_front();
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::unwrap_in_result)]
mod tests {
    use super::*;

    fn point(t: i64, first: f32) -> Point {
        let mut p = Point { t, v: [0.0; SERIES_COUNT] };
        p.v[0] = first;
        p
    }

    #[test]
    fn series_count_matches() {
        assert_eq!(SERIES_NAMES.len(), SERIES_COUNT);
        let mut sorted = SERIES_NAMES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), SERIES_COUNT, "a series name is used twice");
    }

    #[test]
    fn watch_starts_and_stops() {
        let c = Collector::new(|| Counts { streams: 2, ..Counts::default() });
        assert!(!c.is_watched());
        let a = c.watch();
        let b = c.watch();
        assert_eq!(c.watchers(), 2);
        let mut rx = c.subscribe();
        let s = c.sample();
        assert!(rx.has_changed().unwrap());
        rx.mark_unchanged();
        let latest = c.latest();
        assert!(latest.time != 0 && latest.process.is_some());
        assert_eq!(latest, s);
        drop(a);
        assert_eq!(c.watchers(), 1);
        drop(b);
        assert!(!c.is_watched());
        // Nothing runs on its own: no sample appears without being asked for.
        assert!(!rx.has_changed().unwrap());
    }

    #[test]
    fn ring_keeps_the_last() {
        let mut r = Ring::new(3);
        for t in 1..=5 {
            r.add(point(t, 0.0));
        }
        let got = r.since(0);
        assert_eq!((got.len(), got[0].t, got[2].t), (3, 3, 5));
        assert_eq!(r.since(5).len(), 1);
        assert_eq!(r.len(), 3);
    }

    #[test]
    fn hour_summary() {
        let mut h = HourTally::default();
        let base = 3600 * 1000;
        assert!(h.add(&point(base + 60, 10.0)).is_none() && h.add(&point(base + 120, 30.0)).is_none());
        let done = h.add(&point(base + 3600, 5.0)).expect("the hour is over");
        assert_eq!((done.hour, done.avg[0], done.peak[0], done.avg.len()), (base, 20.0, 30.0, SERIES_COUNT));
    }

    #[test]
    fn read_chooses_the_right_source() {
        let c = Collector::new(Counts::default);
        let now = 1_000_000;
        for i in 0..1000 {
            c.push_low(point(now - 1000 + i, (i % 10) as f32));
        }
        {
            let mut st = c.state();
            for (hour, v) in [(7200, 12.0), (10800, 14.0)] {
                let mut avg = vec![0.0; SERIES_COUNT];
                avg[0] = v;
                let mut peak = vec![0.0; SERIES_COUNT];
                peak[0] = v * 3.0;
                st.push_hour(HourRow { hour, avg, peak });
            }
        }
        // Thirty days: the hourly rows (those within the span are 7200 and 10800 only if now is near them).
        let h = c.read_at(11_000, 30 * 24 * 3600, &["cpu"]);
        assert_eq!((h.step, h.times.len()), (3600, 2));
        assert_eq!(h.series["cpu"][1], 14.0);
        assert_eq!(h.peak.as_ref().unwrap()["cpu"][1], 42.0);
        // A day: the minute ring, thinned to a chart's worth with peaks kept.
        let h = c.read_at(now, 24 * 3600, &["cpu"]);
        assert!(h.times.len() <= MAX_POINTS && h.times.len() >= 100, "{}", h.times.len());
        assert!(h.peak.as_ref().unwrap()["cpu"][0] >= 4.0);
        // Ten minutes with nobody having watched falls back to the minute samples.
        let h = c.read_at(now, 600, &["cpu", "nonsense"]);
        assert!(h.step % 60 == 0 && !h.times.is_empty());
        assert_eq!(h.series["nonsense"].len(), 0, "a name that is no series has no values");
        // With live samples, ten minutes is read from them at two seconds.
        {
            let mut st = c.state();
            for i in 0..100 {
                st.live.add(point(now - 200 + 2 * i, 1.0));
            }
        }
        let h = c.read_at(now, 600, &["cpu"]);
        assert_eq!((h.step, h.times.len()), (2, 100));
        // A longer span never reads the live ring.
        assert!(c.read_at(now, 601, &["cpu"]).step >= 60);
    }

    #[test]
    fn history_is_bounded_saved_and_loaded() {
        let c = Collector::new(Counts::default);
        {
            let mut st = c.state();
            for h in 0..(KEEP_HOURS as i64 + 50) {
                st.push_hour(HourRow {
                    hour: 3600 * (h + 1),
                    avg: vec![1.0; SERIES_COUNT],
                    peak: vec![2.0; SERIES_COUNT],
                });
            }
        }
        assert_eq!(c.hours().len(), KEEP_HOURS);
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("stats.json");
        assert_eq!(c.load(&file).unwrap(), 0, "no file yet is fine");
        c.save(&file).unwrap();
        let d = Collector::new(Counts::default);
        assert_eq!(d.load(&file).unwrap(), KEEP_HOURS);
        assert_eq!(d.hours(), c.hours());
        std::fs::write(&file, "not json").unwrap();
        assert!(d.load(&file).unwrap_err().to_string().contains("not a statistics history"));
        std::fs::write(&file, r#"{"series":["cpu"],"hours":[]}"#).unwrap();
        assert_eq!(
            Collector::new(Counts::default).load(&file).unwrap(),
            0,
            "another list of series is not carried over"
        );
    }

    #[test]
    fn samples_feed_the_rings_by_their_pace() {
        let c = Collector::new(Counts::default);
        c.sample();
        c.sample();
        let st = c.state();
        assert_eq!(st.live.len(), 2);
        assert_eq!(st.low.len(), 1, "the minute ring takes one a minute");
    }
}
