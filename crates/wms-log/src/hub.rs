// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The heart of logging: turns what the program says into [`Record`]s, decides which are written, keeps the recent
//! ones in memory (for the viewer and the flight recorder) and hands the rest to the file and the console.

use std::{
    collections::{BTreeMap, VecDeque},
    fmt::Write as _,
    io::Write as _,
    sync::{
        Arc, Mutex, OnceLock, PoisonError, RwLock,
        atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU64, Ordering},
    },
    time::Duration,
};

use jiff::Timestamp;
use tracing::{
    Event, Metadata, Subscriber,
    field::{Field, Visit},
};
use tracing_subscriber::{Layer, layer::Context, registry::LookupSpan};

use crate::{
    level::{DEFAULT_CATEGORY, Level, default_levels, is_category},
    limits::Limits,
    record::Record,
    redact::{HIDDEN, redact, secret_key},
    writer::{Health, Writer, day_of},
};

/// How many entries the viewer's memory holds.
pub const RING_ENTRIES: usize = 4096;
/// How many bytes the viewer's memory holds.
pub const RING_BYTES: usize = 6 << 20;
/// How long the flight recorder remembers.
pub const FLIGHT_AGE: Duration = Duration::from_secs(600);
/// The most bytes the flight recorder holds.
pub const FLIGHT_BYTES: usize = 16 << 20;
/// The most entries the flight recorder holds.
pub const FLIGHT_ENTRIES: usize = 131_072;
/// Lines a second the flight recorder takes that no file wants; a loop that logs every frame must not slow the server.
pub const FLIGHT_PER_SECOND: i64 = 2000;

/// A bounded run of recent records: the oldest go first, by count, size and age.
#[derive(Debug)]
pub(crate) struct Ring {
    items: VecDeque<Record>,
    bytes: usize,
    max_entries: usize,
    max_bytes: usize,
    max_age: Option<Duration>,
}

impl Ring {
    pub(crate) fn new(max_entries: usize, max_bytes: usize, max_age: Option<Duration>) -> Ring {
        Ring { items: VecDeque::new(), bytes: 0, max_entries, max_bytes, max_age }
    }

    pub(crate) fn push(&mut self, r: Record) {
        let size = r.size();
        let cutoff = self.max_age.and_then(|a| r.time.checked_sub(a).ok());
        while let Some(front) = self.items.front() {
            let old = cutoff.is_some_and(|c| front.time < c);
            if old || self.items.len() >= self.max_entries || self.bytes + size > self.max_bytes {
                self.bytes -= front.size();
                self.items.pop_front();
            } else {
                break;
            }
        }
        self.bytes += size;
        self.items.push_back(r);
    }

    pub(crate) fn clear(&mut self) {
        self.items.clear();
        self.bytes = 0;
    }

    pub(crate) fn snapshot(&self) -> Vec<Record> {
        let cutoff = self.max_age.and_then(|a| Timestamp::now().checked_sub(a).ok());
        self.items.iter().filter(|r| cutoff.is_none_or(|c| r.time >= c)).cloned().collect()
    }

    /// Entries held.
    pub(crate) fn len(&self) -> usize {
        self.items.len()
    }
}

/// How one module is logged, on top of its area's level.
#[derive(Debug, Clone, Default)]
pub struct ModuleLog {
    /// A level of its own; `None` follows the area.
    pub level: Option<Level>,
    /// Advanced options turned on: topics whose detailed lines are written.
    pub topics: Vec<String>,
}

#[derive(Debug, Clone)]
struct Table {
    by: BTreeMap<&'static str, Level>,
    modules: BTreeMap<String, ModuleLog>,
    min: Level,
}

impl Table {
    fn new(by: BTreeMap<&'static str, Level>, modules: BTreeMap<String, ModuleLog>) -> Table {
        let mut min = by.values().copied().min().unwrap_or(Level::Off);
        for m in modules.values() {
            if let Some(l) = m.level {
                min = min.min(l);
            }
            if !m.topics.is_empty() {
                min = Level::Debug;
            }
        }
        Table { by, modules, min }
    }
}

/// What the viewer and the settings page read about a module's recent activity.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct ModuleActivity {
    /// Lines written lately.
    pub lines: u64,
    /// Warnings among them.
    pub warnings: u64,
    /// Errors among them.
    pub errors: u64,
}

pub(crate) struct Shared {
    table: RwLock<Table>,
    /// No area is quieter than this (the `debug` flag, or recording for a while). `Off` = no floor.
    floor: AtomicU8,
    base_floor: AtomicU8,
    record_gen: AtomicU64,
    seq: AtomicU64,
    record_until: Mutex<Option<Timestamp>>,
    pub(crate) ring: Mutex<Ring>,
    flight_on: AtomicBool,
    flight: Mutex<Ring>,
    flight_sec: AtomicI64,
    flight_count: AtomicI64,
    flight_skipped: AtomicU64,
    activity: Mutex<BTreeMap<String, (Timestamp, ModuleActivity)>>,
    pub(crate) trace: crate::trace::Trace,
    writer: Option<Writer>,
    console: AtomicBool,
    /// Areas whose level was fixed by the `--log` flag: saved settings never change them.
    pinned: RwLock<BTreeMap<&'static str, Level>>,
}

fn idx(l: Level) -> u8 {
    l as u8
}

fn from_idx(i: u8) -> Level {
    [Level::Debug, Level::Info, Level::Warn, Level::Error, Level::Crash, Level::Off][usize::from(i).min(5)]
}

impl Shared {
    /// Puts the fixed areas back to the levels the `--log` flag gave them.
    fn enforce(&self, by: &mut BTreeMap<&'static str, Level>) {
        for (k, v) in self.pinned.read().unwrap_or_else(PoisonError::into_inner).iter() {
            by.insert(k, *v);
        }
    }

    fn floor(&self) -> Level {
        from_idx(self.floor.load(Ordering::Relaxed))
    }

    /// The level a record of this area and module must reach to be written.
    fn threshold(&self, cat: &str, module: Option<&str>, topic: Option<&str>) -> Level {
        let t = self.table.read().unwrap_or_else(PoisonError::into_inner);
        let mut level = t.by.get(cat).copied().unwrap_or(Level::Info);
        if let Some(m) = module.and_then(|m| t.modules.get(&m.to_ascii_lowercase())) {
            if let Some(l) = m.level {
                level = l;
            }
            if topic.is_some_and(|t| m.topics.iter().any(|on| on.eq_ignore_ascii_case(t))) {
                level = Level::Debug;
            }
        }
        level.min(self.floor())
    }

    fn wants(&self, meta: &Metadata<'_>) -> bool {
        if meta.fields().field("audit").is_some() || meta.fields().field("crash").is_some() {
            return true;
        }
        if self.flight_on.load(Ordering::Relaxed) {
            return true;
        }
        let level = Level::from_tracing(meta.level());
        let t = self.table.read().unwrap_or_else(PoisonError::into_inner);
        let floor = self.floor();
        // A target that isn't an area is judged later, by the record's own \`cat\` field.
        let own = t.by.get(meta.target()).map_or(t.min, |l| *l);
        level >= own.min(floor) || (level >= t.min.min(floor) && (!t.modules.is_empty() || !is_category(meta.target())))
    }

    fn handle(&self, mut rec: Record) {
        let always = rec.audit || rec.level == Level::Crash;
        let topic = rec.attrs.iter().find(|(k, _)| k == "topic").map(|(_, t)| t.as_str());
        let written = always || rec.level >= self.threshold(&rec.cat, rec.module.as_deref(), topic);
        let flight = self.flight_on.load(Ordering::Relaxed);
        if !(written || flight && self.flight_room()) {
            return;
        }
        // Only now, so a line nobody keeps costs nothing. One that names a request itself keeps that.
        if rec.request.is_none() {
            rec.request = crate::request::current().map(|id| id.as_str().to_owned());
        }
        rec.msg = redact(&rec.msg);
        if flight {
            self.flight.lock().unwrap_or_else(PoisonError::into_inner).push(rec.clone());
        }
        if !written {
            return;
        }
        if let Some(m) = &rec.module {
            self.count_module(m, rec.level, rec.time);
        }
        let line = rec.to_line();
        if self.console.load(Ordering::Relaxed) {
            let _ = writeln!(std::io::stderr().lock(), "{}", rec.to_console());
        }
        if let Some(w) = &self.writer {
            w.send(day_of(rec.time), line, always || rec.level >= Level::Warn);
        }
        rec.seq = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        self.ring.lock().unwrap_or_else(PoisonError::into_inner).push(rec);
    }

    fn flight_room(&self) -> bool {
        let now = Timestamp::now().as_second();
        if self.flight_sec.swap(now, Ordering::Relaxed) != now {
            self.flight_count.store(0, Ordering::Relaxed);
        }
        if self.flight_count.fetch_add(1, Ordering::Relaxed) >= FLIGHT_PER_SECOND {
            self.flight_skipped.fetch_add(1, Ordering::Relaxed);
            return false;
        }
        true
    }

    fn count_module(&self, module: &str, level: Level, at: Timestamp) {
        let mut a = self.activity.lock().unwrap_or_else(PoisonError::into_inner);
        let e = a.entry(module.to_ascii_lowercase()).or_insert_with(|| (at, ModuleActivity::default()));
        e.0 = at;
        e.1.lines += 1;
        match level {
            Level::Warn => e.1.warnings += 1,
            Level::Error | Level::Crash => e.1.errors += 1,
            _ => {}
        }
    }
}

/// Collects an event's fields into a [`Record`].
struct Collect {
    msg: String,
    attrs: Vec<(String, String)>,
    audit: bool,
    crash: bool,
}

impl Collect {
    fn put(&mut self, name: &str, value: String) {
        if name == "message" {
            self.msg = value;
        } else if name == "audit" {
            self.audit = value != "false";
        } else if name == "crash" {
            self.crash = value != "false";
        } else if secret_key(name) {
            self.attrs.push((name.into(), HIDDEN.into()));
        } else {
            self.attrs.push((name.into(), redact(&value)));
        }
    }
}

impl Visit for Collect {
    fn record_str(&mut self, f: &Field, v: &str) {
        self.put(f.name(), v.to_string());
    }
    fn record_debug(&mut self, f: &Field, v: &dyn std::fmt::Debug) {
        let mut s = String::new();
        let _ = write!(s, "{v:?}");
        self.put(f.name(), s);
    }
}

/// The part that listens to `tracing`.
#[derive(Clone)]
pub struct HubLayer {
    pub(crate) shared: Arc<Shared>,
}

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for HubLayer {
    fn enabled(&self, meta: &Metadata<'_>, _: Context<'_, S>) -> bool {
        self.shared.wants(meta) || self.shared.trace.on() && meta.is_span()
    }

    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let meta = event.metadata();
        let mut c = Collect { msg: String::new(), attrs: Vec::new(), audit: false, crash: false };
        event.record(&mut c);
        let level = if c.crash { Level::Crash } else { Level::from_tracing(meta.level()) };
        let mut take = |name: &str| c.attrs.iter().position(|(k, _)| k == name).map(|i| c.attrs.remove(i).1);
        let cat = take("cat").or_else(|| is_category(meta.target()).then(|| meta.target().to_string()));
        // An app report with no session or module still writes the field, empty.
        let session = take("session").filter(|v| !v.is_empty());
        let module = take("module").filter(|v| !v.is_empty());
        let request = take("request").filter(|v| !v.is_empty());
        let rec = Record {
            time: Timestamp::now(),
            level,
            cat: cat.filter(|c| is_category(c)).unwrap_or_else(|| DEFAULT_CATEGORY.into()),
            msg: c.msg,
            attrs: c.attrs,
            session,
            module,
            request,
            audit: c.audit,
            seq: 0,
        };
        self.shared.handle(rec);
    }

    fn on_enter(&self, id: &tracing::span::Id, ctx: Context<'_, S>) {
        if let Some(span) = self.shared.trace.on().then(|| ctx.span(id)).flatten() {
            self.shared.trace.add("enter", span.name(), span.metadata().target());
        }
    }

    fn on_exit(&self, id: &tracing::span::Id, ctx: Context<'_, S>) {
        if let Some(span) = self.shared.trace.on().then(|| ctx.span(id)).flatten() {
            self.shared.trace.add("exit", span.name(), span.metadata().target());
        }
    }
}

/// A handle for changing and reading logging while the server runs.
#[derive(Clone)]
pub struct Logger {
    pub(crate) shared: Arc<Shared>,
}

static ACTIVE: OnceLock<Logger> = OnceLock::new();

/// The logger started with [`crate::start`], if any.
pub fn logger() -> Option<Logger> {
    ACTIVE.get().cloned()
}

pub(crate) fn set_active(l: &Logger) {
    let _ = ACTIVE.set(l.clone());
}

impl Logger {
    /// Makes one. `dir` is where files go (`None` = memory and console only); `console` says whether a line is also
    /// printed on standard error.
    pub(crate) fn new(dir: Option<&std::path::Path>, console: bool) -> (Logger, HubLayer) {
        let shared = Arc::new(Shared {
            table: RwLock::new(Table::new(default_levels(), BTreeMap::new())),
            floor: AtomicU8::new(idx(Level::Off)),
            base_floor: AtomicU8::new(idx(Level::Off)),
            record_gen: AtomicU64::new(0),
            seq: AtomicU64::new(0),
            record_until: Mutex::new(None),
            ring: Mutex::new(Ring::new(RING_ENTRIES, RING_BYTES, None)),
            flight_on: AtomicBool::new(false),
            flight: Mutex::new(Ring::new(FLIGHT_ENTRIES, FLIGHT_BYTES, Some(FLIGHT_AGE))),
            flight_sec: AtomicI64::new(0),
            flight_count: AtomicI64::new(0),
            flight_skipped: AtomicU64::new(0),
            activity: Mutex::new(BTreeMap::new()),
            trace: crate::trace::Trace::default(),
            writer: dir.map(|d| Writer::start(d, 4096)),
            console: AtomicBool::new(console),
            pinned: RwLock::new(BTreeMap::new()),
        });
        (Logger { shared: shared.clone() }, HubLayer { shared })
    }

    /// Sets one area's level, live.
    pub fn set_level(&self, cat: &str, level: Level) {
        let mut t = self.shared.table.write().unwrap_or_else(PoisonError::into_inner);
        let mut by = t.by.clone();
        if let Some(c) = crate::level::CATEGORIES.iter().find(|c| c.id == cat) {
            by.insert(c.id, level);
        }
        self.shared.enforce(&mut by);
        *t = Table::new(by, t.modules.clone());
    }

    /// Sets several areas' levels at once; unknown names are ignored.
    pub fn set_levels(&self, want: &BTreeMap<&'static str, Level>) {
        let mut t = self.shared.table.write().unwrap_or_else(PoisonError::into_inner);
        let mut by = t.by.clone();
        for (k, v) in want {
            if by.contains_key(k) {
                by.insert(k, *v);
            }
        }
        self.shared.enforce(&mut by);
        *t = Table::new(by, t.modules.clone());
    }

    /// Puts every area back to its starting level, then applies `want`.
    pub fn reset_levels(&self, want: &BTreeMap<&'static str, Level>) {
        let mut by = default_levels();
        for (k, v) in want {
            by.insert(k, *v);
        }
        self.shared.enforce(&mut by);
        let mut t = self.shared.table.write().unwrap_or_else(PoisonError::into_inner);
        *t = Table::new(by, t.modules.clone());
    }

    /// Fixes an area's level for as long as the server runs: the `--log` flag outranks saved settings, so nothing that
    /// sets levels later (`set_level`, `set_levels`, `reset_levels`) changes it.
    pub fn pin(&self, cat: &str, level: Level) {
        if let Some(c) = crate::level::CATEGORIES.iter().find(|c| c.id == cat) {
            self.shared.pinned.write().unwrap_or_else(PoisonError::into_inner).insert(c.id, level);
            self.set_level(c.id, level);
        }
    }

    /// The areas the `--log` flag fixed.
    pub fn pinned(&self) -> Vec<String> {
        self.shared.pinned.read().unwrap_or_else(PoisonError::into_inner).keys().map(|k| (*k).to_string()).collect()
    }

    /// The level of each area, by name.
    pub fn levels(&self) -> BTreeMap<String, String> {
        let t = self.shared.table.read().unwrap_or_else(PoisonError::into_inner);
        t.by.iter().map(|(k, v)| ((*k).to_string(), v.name().to_string())).collect()
    }

    /// Replaces how modules are logged, live. Modules not named follow their area and cost nothing extra.
    pub fn set_modules(&self, modules: BTreeMap<String, ModuleLog>) {
        let modules = modules
            .into_iter()
            .filter(|(_, m)| m.level.is_some() || !m.topics.is_empty())
            .map(|(k, v)| (k.to_ascii_lowercase(), v))
            .collect();
        let mut t = self.shared.table.write().unwrap_or_else(PoisonError::into_inner);
        *t = Table::new(t.by.clone(), modules);
    }

    /// Makes every area at least this detailed (the `debug` flag). `Level::Off` removes it.
    pub fn set_floor(&self, level: Level) {
        self.shared.base_floor.store(idx(level), Ordering::Relaxed);
        if self.recording_until().is_none() {
            self.shared.floor.store(idx(level), Ordering::Relaxed);
        }
    }

    /// Makes every area and module as detailed as it goes for a while (up to 240 minutes), to catch a problem as it
    /// happens. It ends by itself and changes none of the owner's settings. A duration of zero stops it. Returns when
    /// it will end.
    pub fn record_everything(&self, d: Duration) -> Option<Timestamp> {
        let s = &self.shared;
        let generation = s.record_gen.fetch_add(1, Ordering::SeqCst) + 1;
        if d.is_zero() {
            *s.record_until.lock().unwrap_or_else(PoisonError::into_inner) = None;
            s.floor.store(s.base_floor.load(Ordering::Relaxed), Ordering::Relaxed);
            return None;
        }
        let d = d.min(Duration::from_secs(240 * 60));
        let until = Timestamp::now().checked_add(d).ok()?;
        *s.record_until.lock().unwrap_or_else(PoisonError::into_inner) = Some(until);
        s.floor.store(idx(Level::Debug), Ordering::Relaxed);
        let me = self.clone();
        // One sleeping thread that wakes when it is time: nothing polls.
        let _ = std::thread::Builder::new().name("log-record".into()).spawn(move || {
            std::thread::sleep(d);
            if me.shared.record_gen.load(Ordering::SeqCst) == generation {
                me.record_everything(Duration::ZERO);
                let mut r = Record::new(
                    Level::Info,
                    DEFAULT_CATEGORY,
                    "recording everything has finished: logging is back to its usual settings",
                );
                r.audit = false;
                me.shared.handle(r);
            }
        });
        Some(until)
    }

    /// When recording everything will end, if it is on.
    pub fn recording_until(&self) -> Option<Timestamp> {
        *self.shared.record_until.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Turns the flight recorder on or off. Off forgets what it held.
    pub fn set_flight(&self, on: bool) {
        self.shared.flight_on.store(on, Ordering::Relaxed);
        if !on {
            self.shared.flight.lock().unwrap_or_else(PoisonError::into_inner).clear();
        }
    }

    /// Whether the flight recorder is keeping the last minutes.
    pub fn flight_on(&self) -> bool {
        self.shared.flight_on.load(Ordering::Relaxed)
    }

    /// What the flight recorder holds, oldest first.
    pub fn flight_records(&self) -> Vec<Record> {
        self.shared.flight.lock().unwrap_or_else(PoisonError::into_inner).snapshot()
    }

    /// Writes what the flight recorder holds as lines of a log file; says how many.
    pub fn write_flight(&self, out: &mut impl std::io::Write) -> std::io::Result<usize> {
        let recs = self.flight_records();
        for r in &recs {
            writeln!(out, "{}", r.to_line())?;
        }
        let skipped = self.shared.flight_skipped.load(Ordering::Relaxed);
        if skipped > 0 {
            let mut r =
                Record::new(Level::Info, DEFAULT_CATEGORY, "the flight recorder left lines out for coming too fast");
            r.attrs.push(("skipped".into(), skipped.to_string()));
            writeln!(out, "{}", r.to_line())?;
        }
        Ok(recs.len())
    }

    /// The execution trace recorder (see [`crate::trace::Trace`]).
    pub fn trace(&self) -> &crate::trace::Trace {
        &self.shared.trace
    }

    /// The records kept in memory, oldest first.
    pub fn recent(&self) -> Vec<Record> {
        self.shared.ring.lock().unwrap_or_else(PoisonError::into_inner).snapshot()
    }

    /// How many records the memory holds.
    pub fn recent_len(&self) -> usize {
        self.shared.ring.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    /// What each module has logged lately.
    pub fn module_activity(&self) -> BTreeMap<String, ModuleActivity> {
        self.shared
            .activity
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(k, v)| (k.clone(), v.1.clone()))
            .collect()
    }

    /// Whether a record of this area and level would be written, by the levels as they are now.
    pub fn accepts(&self, cat: &str, level: Level) -> bool {
        level >= self.shared.threshold(cat, None, None)
    }

    /// Moves the log files to another folder, live. The folder must be usable; if it isn't, nothing changes.
    pub fn set_dir(&self, dir: &std::path::Path) -> Result<(), String> {
        match &self.shared.writer {
            Some(w) => w.set_dir(dir),
            None => Err("this server isn't keeping log files".into()),
        }
    }

    /// The folder log files go in now.
    pub fn dir(&self) -> Option<std::path::PathBuf> {
        self.shared.writer.as_ref().map(|w| w.health.lock().unwrap_or_else(PoisonError::into_inner).dir.clone())
    }

    /// Changes how much of the log is kept, live. What is beyond it is deleted at once. Until this is called nothing is.
    pub fn set_limits(&self, limits: Limits) {
        if let Some(w) = &self.shared.writer {
            w.set_limits(limits);
        }
    }

    /// How much of the log is kept.
    pub fn limits(&self) -> Limits {
        self.health().limits
    }

    /// How to ask for the room on a drive. With it, a nearly full one gets only warnings and errors.
    pub fn watch_room(&self, free: crate::writer::FreeBytes) {
        if let Some(w) = &self.shared.writer {
            let _ = w.free.set(free);
        }
    }

    /// Whether the log folder can be used.
    pub fn health(&self) -> Health {
        self.shared
            .writer
            .as_ref()
            .map(|w| w.health.lock().unwrap_or_else(PoisonError::into_inner).clone())
            .unwrap_or_default()
    }

    /// Writes a record straight in, whatever the levels say about its area (it still honours audit and crash).
    pub fn emit(&self, rec: Record) {
        self.shared.handle(rec);
    }

    /// Writes an audit record, which no level silences. Use it for what an owner may later need to prove happened and
    /// who did it.
    pub fn audit(&self, msg: &str, attrs: &[(&str, &str)]) {
        let mut r = Record::new(Level::Info, DEFAULT_CATEGORY, msg);
        r.audit = true;
        r.attrs = attrs.iter().map(|(k, v)| ((*k).into(), (*v).into())).collect();
        self.shared.handle(r);
    }

    /// Waits until everything said so far is in the file.
    pub fn flush(&self) {
        if let Some(w) = &self.shared.writer {
            w.flush();
        }
    }

    /// Stops printing on the console.
    pub fn set_console(&self, on: bool) {
        self.shared.console.store(on, Ordering::Relaxed);
    }

    pub(crate) fn stop(&self) {
        if let Some(w) = &self.shared.writer {
            w.stop();
        }
    }
}
