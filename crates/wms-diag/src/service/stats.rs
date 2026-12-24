// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The statistics. A sample is taken every two seconds while a stream is open, once a minute for ten minutes after the
//! last ask, and every five minutes otherwise, so that a chart of a week has something to draw. That last kind reads
//! little: no drive is woken for it.

use std::{
    path::PathBuf,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use serde::Serialize;
use tokio::sync::Notify;

use super::{Diag, Error, Inner, STATS_KEEP};
use crate::{
    drive_health,
    gpu::{Gpu, GpuReader},
    machine::live::Sample,
    metrics::{Collector, Counts, History, SERIES_NAMES, WatchGuard},
};

/// Said of game sessions, which run in a module.
const GAMES: &str = "Games run in a module, which has its own statistics.";
/// How often a watched sample is taken.
const WATCHED: Duration = Duration::from_secs(2);
/// How often one is taken when nobody is watching but something asked lately.
const QUIET: Duration = Duration::from_secs(60);
/// How often one is taken when nobody has asked lately, for the charts of days and weeks.
const ALONE: Duration = Duration::from_secs(300);
/// How often the history is written to its file while nobody asks: it is also written when the server stops.
const SAVE_ALONE: Duration = Duration::from_secs(6 * 3600);
/// How long what the drives said is kept: asking can start a program and wake a disk.
const DRIVES_KEEP: Duration = Duration::from_secs(600);
/// How often the history is written to its file while sampling goes on.
const SAVE_EVERY: Duration = Duration::from_secs(1800);
/// The spans a chart can ask for, shortest first.
pub const RANGES: [(&str, i64); 7] = [
    ("15m", 900),
    ("1h", 3600),
    ("6h", 21_600),
    ("24h", 86_400),
    ("7d", 604_800),
    ("30d", 2_592_000),
    ("90d", 7_776_000),
];

type CountsFn = Box<dyn Fn() -> Counts + Send + Sync>;

pub(crate) struct Stats {
    counts: std::sync::Arc<std::sync::OnceLock<CountsFn>>,
    pub(crate) collector: Collector,
    gpu: GpuReader,
    wake: Notify,
    last_read: Mutex<Option<Instant>>,
    running: AtomicBool,
    loaded: AtomicBool,
    file: PathBuf,
    client: Mutex<(i64, usize)>,
    drives: Mutex<Option<(Instant, Vec<DriveReport>)>>,
    streams: Mutex<std::collections::HashMap<i64, usize>>,
}

impl std::fmt::Debug for Stats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stats").field("watchers", &self.collector.watchers()).finish_non_exhaustive()
    }
}

impl Stats {
    pub(crate) fn new(file: PathBuf) -> Stats {
        let counts = std::sync::Arc::new(std::sync::OnceLock::<CountsFn>::new());
        let asked = counts.clone();
        Stats {
            counts,
            collector: Collector::new(move || asked.get().map(|count| count()).unwrap_or_default()),
            gpu: GpuReader::new(),
            wake: Notify::new(),
            last_read: Mutex::new(None),
            running: AtomicBool::new(false),
            loaded: AtomicBool::new(false),
            file,
            client: Mutex::new((0, 0)),
            drives: Mutex::new(None),
            streams: Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// Takes `n` bytes from today's budget for apps' error reports, or says there isn't room.
    pub(crate) fn spend_client_bytes(&self, n: usize, daily: usize) -> bool {
        let day = jiff::Timestamp::now().as_second() / 86_400;
        let mut c = self.client.lock().unwrap_or_else(PoisonError::into_inner);
        if c.0 != day {
            *c = (day, 0);
        }
        if c.1 + n > daily {
            return false;
        }
        c.1 += n;
        true
    }

    fn recently_read(&self) -> bool {
        self.last_read.lock().unwrap_or_else(PoisonError::into_inner).is_some_and(|t| t.elapsed() < STATS_KEEP)
    }

    fn save(&self) {
        if let Err(e) = self.collector.save(&self.file) {
            tracing::warn!(target: "server", "the statistics history couldn't be saved: {e}");
        }
    }
}

/// One part of the statistics screen, and whether this server can fill it.
#[derive(Debug, Clone, Serialize)]
pub struct Section {
    /// Its name.
    pub id: &'static str,
    /// What the screen calls it.
    pub title: &'static str,
    /// Whether it has anything to show here.
    pub available: bool,
    /// Why not, in words to show.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// Whether only the whole machine's view has it.
    pub full: bool,
}

/// What can be shown here.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    /// The parts of the screen.
    pub sections: Vec<Section>,
    /// The series a chart can ask for.
    pub series: Vec<&'static str>,
    /// The spans a chart can ask for.
    pub ranges: Vec<&'static str>,
    /// Seconds between readings of a stream.
    pub every_sec: u32,
}

/// One series of a chart.
#[derive(Debug, Clone, Serialize)]
pub struct SeriesView {
    /// Its name.
    pub name: String,
    /// The average at each time.
    pub values: Vec<f64>,
    /// The highest within each point, when a point stands for several readings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub peak: Option<Vec<f64>>,
}

/// A chart's worth of past readings.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryView {
    /// The start of the span, in seconds since 1970.
    pub from: i64,
    /// The end of the span.
    pub to: i64,
    /// Seconds between points.
    pub step_sec: i64,
    /// When each point is.
    pub times: Vec<i64>,
    /// The series asked for.
    pub series: Vec<SeriesView>,
}

/// What one drive said about itself.
#[derive(Debug, Clone, Serialize)]
pub struct DriveReport {
    /// Where it's mounted.
    pub mount: String,
    /// Whether the system answered.
    pub checked: bool,
    /// Whether what it said is a worry.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub bad: bool,
    /// What it said.
    pub lines: Vec<String>,
    /// Why it wasn't checked.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// The most streams one account may hold open.
const STREAMS_EACH: usize = 4;
/// The most streams the server holds open.
const STREAMS_ALL: usize = 32;

impl std::fmt::Debug for StreamSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamSlot").finish_non_exhaustive()
    }
}

/// One open statistics stream, counted until this is dropped.
pub struct StreamSlot {
    inner: std::sync::Arc<Inner>,
    account: i64,
}

impl Drop for StreamSlot {
    fn drop(&mut self) {
        let mut m = self.inner.stats.streams.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = m.get_mut(&self.account) {
            *n -= 1;
            if *n == 0 {
                m.remove(&self.account);
            }
        }
    }
}

/// Someone is watching the statistics until this is dropped.
#[derive(Debug)]
pub struct MetricsWatch {
    _guard: WatchGuard,
}

fn section(id: &'static str, title: &'static str, ok: bool, why: &str, full: bool) -> Section {
    Section { id, title, available: ok, why: (!ok).then(|| why.to_owned()), full }
}

impl Diag {
    /// Notes that someone is looking, and starts the sampler if it isn't running.
    fn touch(&self) {
        let st = &self.inner().stats;
        // Only the first to ask for a while wakes the sampler from its long sleep.
        let slept = !st.recently_read();
        *st.last_read.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        self.keep_history();
        if slept {
            st.wake.notify_one();
        }
    }

    /// Starts the sampler if it isn't running. Charts of days and weeks are drawn from what it keeps.
    pub fn keep_history(&self) {
        let st = &self.inner().stats;
        if !st.running.swap(true, Ordering::SeqCst) {
            tokio::spawn(sampler(self.arc()));
        }
    }

    /// Says what tells how many streams and conversions are going on. The first one given stays.
    pub fn count_with(&self, counts: impl Fn() -> Counts + Send + Sync + 'static) {
        let _ = self.inner().stats.counts.set(Box::new(counts));
    }

    /// Takes a place for one open stream, or says there are too many.
    pub fn take_stream(&self, account: i64) -> Result<StreamSlot, Error> {
        let mut m = self.inner().stats.streams.lock().unwrap_or_else(PoisonError::into_inner);
        if m.values().sum::<usize>() >= STREAMS_ALL || m.get(&account).is_some_and(|n| *n >= STREAMS_EACH) {
            return Err(Error::Limited("Too many statistics streams are open.".into()));
        }
        *m.entry(account).or_insert(0) += 1;
        Ok(StreamSlot { inner: self.arc(), account })
    }

    /// Keeps the fast sampler going until the guard is dropped.
    pub fn watch_metrics(&self) -> MetricsWatch {
        let guard = self.inner().stats.collector.watch();
        self.touch();
        self.inner().stats.wake.notify_one();
        MetricsWatch { _guard: guard }
    }

    /// Changes whenever a newer sample is there.
    pub fn metrics_changed(&self) -> tokio::sync::watch::Receiver<u64> {
        self.inner().stats.collector.subscribe()
    }

    /// The newest sample.
    pub fn latest_sample(&self) -> Sample {
        self.inner().stats.collector.latest()
    }

    /// How long the server has been up.
    pub fn uptime_secs(&self) -> u64 {
        self.inner().started.elapsed().as_secs()
    }

    /// One reading of the machine. Speeds need two samples, so when nothing recent is kept, two are taken a moment
    /// apart.
    pub async fn reading(&self) -> Sample {
        self.touch();
        let st = &self.inner().stats;
        let now = jiff::Timestamp::now().as_second();
        let last = st.collector.latest();
        if last.time > 0 && (st.collector.is_watched() || now - last.time <= 5) {
            return last;
        }
        let take = |inner: std::sync::Arc<Inner>| async move {
            tokio::task::spawn_blocking(move || inner.stats.collector.sample()).await.unwrap_or_default()
        };
        take(self.arc()).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        take(self.arc()).await
    }

    /// The graphics cards' readings.
    pub async fn gpus(&self) -> Vec<Gpu> {
        let inner = self.arc();
        tokio::task::spawn_blocking(move || inner.stats.gpu.read()).await.unwrap_or_default()
    }

    /// Whether someone may see statistics at all, by the owner's setting. An administrator always may, and is the only
    /// one who sees the whole machine.
    pub async fn may_see(&self, admin: bool, adult: bool) -> bool {
        admin
            || match self.stats_viewers().await.as_str() {
                "everyone" => true,
                "adults" => adult,
                _ => false,
            }
    }

    /// One reading of the sections in `asked` (all when it's empty), as the apps and the modules are given it: what
    /// isn't there is left out. Without `full` it's only what is no one's in particular. `name` is the server's, for
    /// whoever sees the whole machine.
    pub async fn now(&self, full: bool, asked: &[&str], name: Option<String>) -> serde_json::Value {
        use serde_json::{Value, json};
        let want = |id: &str| (full || id == "server") && (asked.is_empty() || asked.contains(&id));
        let mut out = serde_json::Map::new();
        let mut time = jiff::Timestamp::now().as_second();
        let mut put = |on: bool, key: &str, v: Value| {
            if on && !v.is_null() {
                out.insert(key.into(), v);
            }
        };
        put(
            want("server"),
            "server",
            json!({
                "name": name.filter(|n| full && !n.is_empty()),
                "version": env!("CARGO_PKG_VERSION"),
                "os": std::env::consts::OS,
                "arch": std::env::consts::ARCH,
                "uptimeSec": self.uptime_secs(),
            }),
        );
        if ["cpu", "temperature", "memory", "disks", "diskio", "network", "process"].iter().any(|s| want(s)) {
            let s = self.reading().await;
            time = s.time.max(time);
            put(want("cpu") || want("temperature"), "cpu", json!(s.cpu));
            put(want("memory"), "memory", json!(s.memory));
            put(want("disks") || want("diskio"), "disks", json!(s.disks));
            put(want("disks") || want("diskio"), "volumes", json!(s.volumes));
            put(want("network"), "net", json!(s.net));
            put(want("process"), "process", json!(s.process));
        }
        if want("gpu") {
            let gpus = self.gpus().await;
            put(!gpus.is_empty(), "gpu", json!(gpus));
        }
        out.insert("time".into(), json!(time));
        Value::Object(out)
    }

    /// What can be shown. `full` is whether the whole machine may be.
    pub async fn catalog(&self, full: bool) -> Catalog {
        let mut sections = vec![
            section("server", "Server", true, "", false),
            section("streams", "Streams", true, "", false),
            section("games", "Game sessions", false, GAMES, false),
            section("libraries", "Libraries", true, "", false),
        ];
        let mut series = Vec::new();
        if full {
            let s = self.reading().await;
            let gpus = self.gpus().await;
            let os = std::env::consts::OS;
            let temps = s.cpu.as_ref().is_some_and(|c| !c.temps.is_empty());
            sections = vec![
                section("server", "Server", true, "", false),
                section("cpu", "Processor", s.cpu.is_some(), &format!("Processor use isn't available on {os}."), true),
                section(
                    "temperature",
                    "Temperature",
                    temps,
                    "This system doesn't report temperatures to the server.",
                    true,
                ),
                section("memory", "Memory and swap", true, "", true),
                section(
                    "gpu",
                    "Graphics",
                    !gpus.is_empty(),
                    "No graphics card here reports its use. NVIDIA needs nvidia-smi, and AMD needs Linux.",
                    true,
                ),
                section("disks", "Disks", true, "", true),
                section(
                    "diskio",
                    "Disk speed",
                    !s.disks.is_empty(),
                    &format!("Disk speed isn't available on {os}."),
                    true,
                ),
                section(
                    "network",
                    "Network",
                    !s.net.is_empty(),
                    &format!("Network traffic isn't available on {os}."),
                    true,
                ),
                section("process", "This server", true, "", true),
                section("modules", "Modules", true, "", true),
                section("streams", "Streams", true, "", false),
                section("games", "Game sessions", false, GAMES, false),
                section("libraries", "Libraries", true, "", false),
                section("logs", "Log", true, "", true),
            ];
            series = SERIES_NAMES.to_vec();
        }
        Catalog { sections, series, ranges: RANGES.iter().map(|(n, _)| *n).collect(), every_sec: 2 }
    }

    /// Charts' worth of past readings. `range` is one of [`RANGES`]; `series` is empty for all.
    pub async fn history(&self, range: &str, series: &[String]) -> Result<HistoryView, Error> {
        let span = RANGES
            .iter()
            .find(|(n, _)| *n == range)
            .map(|(_, s)| *s)
            .ok_or_else(|| Error::invalid("/range", "The range must be 15m, 1h, 6h, 24h, 7d, 30d or 90d."))?;
        if let Some(bad) = series.iter().find(|n| !SERIES_NAMES.contains(&n.as_str())) {
            return Err(Error::invalid("/series", format!("`{bad}` isn't a series. getMetricsCatalog lists them.")));
        }
        self.touch();
        let names: Vec<&str> = series.iter().map(String::as_str).collect();
        let h: History = self.inner().stats.collector.read(span, &names);
        let mut peaks = h.peak.unwrap_or_default();
        let series =
            h.series.into_iter().map(|(name, values)| SeriesView { peak: peaks.remove(&name), name, values }).collect();
        Ok(HistoryView { from: h.from, to: h.to, step_sec: h.step, times: h.times, series })
    }

    /// What each disk says about itself, kept for ten minutes.
    pub async fn drives(&self) -> Vec<DriveReport> {
        {
            let kept = self.inner().stats.drives.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((at, list)) = kept.as_ref()
                && at.elapsed() < DRIVES_KEEP
            {
                return list.clone();
            }
        }
        let mounts: Vec<String> = self.reading().await.volumes.into_iter().map(|v| v.mount).collect();
        let list = tokio::task::spawn_blocking(move || {
            mounts
                .into_iter()
                .map(|mount| {
                    let h = drive_health::read_drive_health(std::path::Path::new(&mount));
                    DriveReport { mount, checked: h.checked, bad: h.bad, lines: h.lines, note: h.note }
                })
                .collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        *self.inner().stats.drives.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((Instant::now(), list.clone()));
        list
    }

    /// Who besides administrators may see the statistics: `admins`, `adults` or `everyone`.
    pub async fn stats_viewers(&self) -> String {
        let read = self
            .inner()
            .setup
            .db
            .read(|c| {
                let mut q = c.prepare_cached("SELECT value FROM settings WHERE key = 'statsViewers'")?;
                let found: Option<String> =
                    wms_db::rusqlite::OptionalExtension::optional(q.query_row([], |r| r.get(0)))?;
                Ok::<_, Error>(found)
            })
            .await;
        match read {
            Ok(Some(v)) if matches!(v.as_str(), "adults" | "everyone") => v,
            _ => "admins".into(),
        }
    }

    /// Writes the statistics history to its file.
    pub async fn save_stats(&self) {
        let inner = self.arc();
        let _ = tokio::task::spawn_blocking(move || inner.stats.save()).await;
    }
}

async fn sampler(inner: std::sync::Arc<Inner>) {
    let st = &inner.stats;
    if !st.loaded.swap(true, Ordering::SeqCst) {
        let i = inner.clone();
        let loaded = tokio::task::spawn_blocking(move || i.stats.collector.load(&i.stats.file)).await;
        if let Ok(Err(e)) = loaded {
            tracing::warn!(target: "server", "the statistics history couldn't be read: {e}");
        }
    }
    let mut saved = Instant::now();
    loop {
        let asked = st.collector.is_watched() || st.recently_read();
        let i = inner.clone();
        let _ = tokio::task::spawn_blocking(move || i.stats.collector.sample_with(asked)).await;
        let (every, keep) = match (st.collector.is_watched(), asked) {
            (true, _) => (WATCHED, SAVE_EVERY),
            (false, true) => (QUIET, SAVE_EVERY),
            (false, false) => (ALONE, SAVE_ALONE),
        };
        if saved.elapsed() >= keep {
            let i = inner.clone();
            let _ = tokio::task::spawn_blocking(move || i.stats.save()).await;
            saved = Instant::now();
        }
        tokio::select! {
            () = tokio::time::sleep(every) => {}
            () = st.wake.notified() => {}
        }
    }
}
