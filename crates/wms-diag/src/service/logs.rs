// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Log settings, the viewer, crash reports, the support bundle and what apps report.

use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Cursor},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use wms_log::{
    Level, ModuleLog, Record, Settings, bundle, crashes, level, limits, query,
    sanitize::Known,
    writer::{self, Health},
};

use super::{Diag, Error, rfc3339};

/// One log file.
#[derive(Debug, Clone, Serialize)]
pub struct FileInfo {
    /// Its name.
    pub name: String,
    /// Its size in bytes.
    pub size: u64,
    /// When it was last written.
    pub modified: String,
}

/// Whether the log folder works.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HealthView {
    /// The folder.
    pub dir: String,
    /// Why it can't be used, when it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// Lines lost because the queue was full.
    pub dropped: u64,
    /// Lines kept in memory until the folder works.
    pub waiting: usize,
    /// Lines that couldn't be written.
    pub lost: u64,
    /// Lines left out while the disk was nearly full.
    pub quieted: u64,
    /// Whether the disk is nearly full.
    pub low_disk: bool,
    /// The most bytes of log files kept.
    pub max_size: u64,
    /// The most days of log files kept.
    pub keep_days: usize,
}

fn health(h: Health) -> HealthView {
    HealthView {
        dir: h.dir.display().to_string(),
        problem: h.problem,
        dropped: h.dropped,
        waiting: h.waiting,
        lost: h.lost,
        quieted: h.quieted,
        low_disk: h.low_disk,
        max_size: h.limits.max_size,
        keep_days: h.limits.keep_days,
    }
}

/// One area and its level.
#[derive(Debug, Clone, Serialize)]
pub struct LevelView {
    /// The area.
    pub area: String,
    /// Its level.
    pub level: String,
}

fn level_views(levels: &BTreeMap<String, String>) -> Vec<LevelView> {
    levels.iter().map(|(area, level)| LevelView { area: area.clone(), level: level.clone() }).collect()
}

/// One kind of place in a bundle that was changed, and how often.
#[derive(Debug, Clone, Serialize)]
pub struct Replaced {
    /// What was replaced: an address, a name, a path...
    pub kind: String,
    /// How many places.
    pub count: usize,
}

/// One file in a bundle.
#[derive(Debug, Clone, Serialize)]
pub struct PartView {
    /// Its name in the ZIP.
    pub name: String,
    /// What it is.
    pub description: String,
    /// Its size in bytes.
    pub size: u64,
}

/// What a bundle holds.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundlePreview {
    /// The files.
    pub parts: Vec<PartView>,
    /// Their size together.
    pub total: u64,
    /// Whether names, paths and addresses are hidden.
    pub sanitized: bool,
    /// How many places were changed, by kind.
    pub replaced: Vec<Replaced>,
    /// Log files left out because the size limit was reached.
    pub left_out: usize,
    /// A few lines, before and after.
    pub changed: Vec<bundle::ChangedLine>,
    /// A few lines as they will read.
    pub sample: Vec<String>,
    /// How many lines were looked at.
    pub scanned: usize,
}

fn preview_of(s: bundle::BundleSummary) -> BundlePreview {
    BundlePreview {
        parts: s
            .parts
            .into_iter()
            .map(|p| PartView { name: p.name, description: p.description, size: p.size })
            .collect(),
        total: s.total,
        sanitized: s.sanitized,
        replaced: s.replaced.into_iter().map(|(kind, count)| Replaced { kind, count }).collect(),
        left_out: s.left_out,
        changed: s.changed,
        sample: s.sample,
        scanned: s.scanned,
    }
}

/// One folder the server uses, and its space.
#[derive(Debug, Clone, Serialize)]
pub struct FolderSpace {
    /// What it's for.
    pub role: String,
    /// Where it is.
    pub path: String,
    /// Bytes free.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free: Option<u64>,
    /// Bytes in all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    /// Why it couldn't be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// How many libraries of one kind.
#[derive(Debug, Clone, Serialize)]
pub struct KindCount {
    /// The kind.
    pub kind: String,
    /// How many.
    pub count: usize,
}

/// What a support report starts with: what this server is and runs on. It holds no secrets.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    /// When it was made.
    pub time: String,
    /// The server's version.
    pub version: String,
    /// How long the server has been up.
    pub uptime_sec: u64,
    /// The machine.
    pub system: crate::machine::info::Info,
    /// The folders and their space.
    pub folders: Vec<FolderSpace>,
    /// How many libraries of each kind.
    pub libraries: Vec<KindCount>,
    /// Whether the log folder works.
    pub log: HealthView,
    /// Each area's level.
    pub log_levels: Vec<LevelView>,
}

/// How one module is logged now.
#[derive(Debug, Clone, Serialize)]
pub struct ModuleView {
    /// The module.
    pub id: String,
    /// Its own level; empty when it follows its area.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// The advanced options on.
    pub topics: Vec<String>,
    /// Lines it wrote lately.
    pub lines: u64,
    /// Warnings among them.
    pub warnings: u64,
    /// Errors among them.
    pub errors: u64,
    /// Its name.
    pub name: String,
    /// The version installed; empty for one that isn't.
    pub version: String,
    /// Appeared since an administrator last looked.
    pub new: bool,
    /// Was installed once and isn't now.
    pub missing: bool,
    /// The kinds of detail that can be turned on by themselves.
    pub offers: Vec<TopicView>,
}

/// A kind of detail a module can be asked for without making the rest of it detailed.
#[derive(Debug, Clone, Serialize)]
pub struct TopicView {
    /// Its id, as lines carry it in `topic`.
    pub id: String,
    /// What it is called.
    pub label: String,
    /// What it records.
    pub description: String,
}

/// What every installed module can be asked for. The server does these around the module.
fn offered() -> Vec<TopicView> {
    vec![TopicView {
        id: "calls".into(),
        label: "Every call".into(),
        description: "Each thing asked of this module and how long it took.".into(),
    }]
}

/// A module as it is installed now.
#[derive(Debug, Clone)]
pub struct InstalledModule {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The version installed.
    pub version: String,
}

/// What is remembered of a module seen, so a new one and a gone one can be pointed out.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Seen {
    name: String,
    version: String,
    #[serde(default)]
    new: bool,
    #[serde(default)]
    missing: bool,
}

/// Brings what was seen up to date with what is installed. The first time, everything is the starting point.
/// Says whether anything changed.
fn notice(seen: &mut BTreeMap<String, Seen>, first: bool, installed: &[InstalledModule]) -> bool {
    let mut changed = false;
    for m in installed {
        let id = m.id.to_ascii_lowercase();
        match seen.get_mut(&id) {
            None => {
                let new = !first;
                if new {
                    tracing::info!(target: "modules", module = %id, "a new module was found: its logging is ready in Settings, WittyLog");
                }
                seen.insert(id, Seen { name: m.name.clone(), version: m.version.clone(), new, missing: false });
                changed = true;
            }
            Some(s) if s.missing || s.name != m.name || s.version != m.version => {
                s.new |= s.missing;
                (s.missing, s.name, s.version) = (false, m.name.clone(), m.version.clone());
                changed = true;
            }
            Some(_) => {}
        }
    }
    for (id, s) in seen.iter_mut() {
        if !s.missing && !installed.iter().any(|m| m.id.eq_ignore_ascii_case(id)) {
            s.missing = true;
            changed = true;
        }
    }
    changed
}

/// What the log settings page shows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogView {
    /// The folder log files go in.
    pub dir: String,
    /// The general level.
    pub level: String,
    /// Every area, with what it records.
    pub categories: Vec<&'static level::Category>,
    /// Each area's level.
    pub levels: Vec<LevelView>,
    /// The areas at the most detailed level.
    pub on: Vec<String>,
    /// Areas the `--log` flag fixed: saved settings can't change them until the server starts again.
    pub fixed: Vec<String>,
    /// The log files.
    pub files: Vec<FileInfo>,
    /// Whether this request came from the server's own computer, where the folder can be opened.
    pub can_open: bool,
    /// Whether the folder works.
    pub health: HealthView,
    /// The crash reports.
    pub crashes: Vec<crashes::Crash>,
    /// Modules that have their own settings or have written to the log.
    pub modules: Vec<ModuleView>,
    /// When recording everything ends, if it's on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recording_until: Option<String>,
    /// Whether the last minutes are kept in memory for when something goes wrong.
    pub flight: bool,
    /// Whether the execution trace of the last seconds is kept.
    pub trace: bool,
    /// The most bytes of log files kept.
    pub max_size: u64,
    /// The most days of log files kept.
    pub keep_days: usize,
    /// The kinds of work the viewer can follow from start to end.
    pub kinds: &'static [query::SessionKind],
}

/// How a module is to be logged.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModuleChange {
    /// Its own level, or empty for the area's.
    pub level: Option<String>,
    /// The advanced options to turn on.
    pub topics: Option<Vec<String>>,
}

/// Changes to the log settings. What is `None` stays.
#[derive(Debug, Clone, Default)]
pub struct LogChange {
    /// The areas to record in full detail; the rest go back to their starting level.
    pub on: Option<Vec<String>>,
    /// The general level.
    pub level: Option<String>,
    /// The folder for log files; empty goes back to the default.
    pub dir: Option<String>,
    /// Levels by area.
    pub levels: Option<BTreeMap<String, String>>,
    /// Modules' settings by module.
    pub modules: Option<BTreeMap<String, ModuleChange>>,
    /// An administrator has seen the modules there are.
    pub modules_seen: bool,
    /// Record everything for this many minutes (0 stops).
    pub record_minutes: Option<u32>,
    /// Keep the last minutes in memory.
    pub flight: Option<bool>,
    /// Keep the execution trace.
    pub trace: Option<bool>,
    /// The most bytes of log files to keep.
    pub max_size: Option<u64>,
    /// The most days of log files to keep.
    pub keep_days: Option<usize>,
}

/// One line of the log, for the viewer.
#[derive(Debug, Clone, Serialize)]
pub struct Entry {
    /// A number that grows with each entry kept in memory; zero for one read from a file.
    pub seq: u64,
    /// When, RFC 3339.
    pub time: String,
    /// How serious.
    pub level: String,
    /// The area.
    pub cat: String,
    /// What was said.
    pub msg: String,
    /// The rest, in order.
    pub attrs: Vec<Attr>,
    /// The session it belongs to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The module that wrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub module: Option<String>,
    /// The request it was said in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<String>,
    /// Whether it's an audit record.
    pub audit: bool,
    /// A known failure in plain words, on warnings and errors.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub explain: Option<wms_log::explain::Explanation>,
}

/// One detail of an entry.
#[derive(Debug, Clone, Serialize)]
pub struct Attr {
    /// Its name.
    pub key: String,
    /// Its value.
    pub value: String,
}

/// A search of the log.
#[derive(Debug, Clone, Default)]
pub struct EntriesAsked {
    /// The least serious level wanted.
    pub level: Option<String>,
    /// Only these areas.
    pub cat: Vec<String>,
    /// Only this session.
    pub session: Option<String>,
    /// Only this module.
    pub module: Option<String>,
    /// Only this request.
    pub request: Option<String>,
    /// Only this kind of session.
    pub kind: Option<String>,
    /// Text anywhere in an entry.
    pub q: Option<String>,
    /// Only what came after this number.
    pub after: Option<u64>,
    /// Only what is older than this time.
    pub before: Option<String>,
    /// How many, the newest.
    pub limit: Option<u32>,
    /// Look in the files too.
    pub history: bool,
}

/// What a search found.
#[derive(Debug, Clone, Serialize)]
pub struct EntriesPage {
    /// The entries, oldest first.
    pub entries: Vec<Entry>,
    /// Whether the folder works.
    pub health: HealthView,
    /// The newest number in memory, to ask `after` with next time.
    pub newest: u64,
    /// Whether more lines matched than were returned.
    pub more: bool,
}

/// What a bundle is asked to hold.
#[derive(Debug, Clone)]
pub struct BundleAsked {
    /// How many days back.
    pub days: u32,
    /// Hide names, paths and addresses.
    pub sanitize: bool,
    /// What the server can name exactly, from the parts that know it.
    pub known: Known,
    /// More files, from the parts of the server that keep them.
    pub extra: Vec<bundle::BundleFile>,
}

/// One event an app reports.
#[derive(Debug, Clone, Default)]
pub struct ClientEvent {
    /// error, warn or info.
    pub level: String,
    /// What sort: js, request, player, game, crash...
    pub kind: String,
    /// What went wrong.
    pub message: String,
    /// Where in the code.
    pub stack: String,
    /// The page or screen.
    pub page: String,
    /// The session it happened in.
    pub session: String,
    /// The request that failed.
    pub request: String,
    /// The module it happened in.
    pub module: String,
    /// How many times, when the app grouped them.
    pub count: u32,
}

/// What an app sends.
#[derive(Debug, Clone, Default)]
pub struct ClientReport {
    /// The app.
    pub app: String,
    /// Its version.
    pub version: String,
    /// The device.
    pub device: String,
    /// What went wrong.
    pub events: Vec<ClientEvent>,
}

/// A part of a crash report, ready to send.
#[derive(Debug)]
pub struct CrashPart {
    /// Where it is.
    pub path: PathBuf,
}

const MAX_MESSAGE: usize = 1000;
const MAX_STACK: usize = 4000;
/// The most that apps' reports add to the log in a day, so none can push out the record of what it had been doing.
const DAILY_BYTES: usize = 8 << 20;

fn cut(text: &str, n: usize) -> String {
    match text.char_indices().nth(n) {
        Some((i, _)) => format!("{}…", &text[..i]),
        None => text.to_owned(),
    }
}

/// A name that can only be a session or module: no spaces, slashes or anything odd, and not long.
fn plain(field: &str, v: &str) -> Result<String, Error> {
    let ok = v.len() <= 100 && v.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b':'));
    if ok { Ok(v.to_owned()) } else { Err(Error::invalid(field, "That isn't a name a session or module has.")) }
}

fn parse_level(field: &str, v: &str) -> Result<Level, Error> {
    Level::parse(v)
        .filter(|_| !v.trim().is_empty())
        .ok_or_else(|| Error::invalid(field, "The level must be debug, info, warn, error or off."))
}

#[derive(Debug, Default)]
struct Saved {
    settings: Settings,
    modules: BTreeMap<String, ModuleChange>,
}

impl Diag {
    async fn load(&self) -> Result<Saved, Error> {
        let rows: Vec<(String, String)> = self
            .inner()
            .setup
            .db
            .read(|c| {
                let mut q = c.prepare("SELECT key, value FROM log_settings")?;
                let rows = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
                Ok::<_, Error>(rows)
            })
            .await?;
        let mut saved = Saved::default();
        for (k, v) in rows {
            let s = &mut saved.settings;
            match k.as_str() {
                "logLevel" => s.level = v,
                "logLevels" => s.levels = v,
                "logCategories" => s.categories = v,
                "logDir" => s.dir = v,
                "logFlight" => s.flight = wms_log::settings::parse_flag(&v),
                "logTrace" => s.trace = wms_log::settings::parse_flag(&v),
                "logMaxSize" => s.max_size = v.parse().ok(),
                "logKeepDays" => s.keep_days = v.parse().ok(),
                "logModules" => saved.modules = serde_json::from_str(&v).unwrap_or_default(),
                _ => {}
            }
        }
        Ok(saved)
    }

    async fn store(&self, rows: Vec<(&'static str, Option<String>)>) -> Result<(), Error> {
        self.inner()
            .setup
            .db
            .write(move |tx| {
                for (k, v) in rows {
                    match v {
                        Some(v) => tx.execute(
                            "INSERT INTO log_settings (key, value) VALUES (?1, ?2) ON CONFLICT (key) DO UPDATE SET value = ?2",
                            [k, &v],
                        )?,
                        None => tx.execute("DELETE FROM log_settings WHERE key = ?1", [k])?,
                    };
                }
                Ok::<_, Error>(())
            })
            .await
    }

    fn modules_of(saved: &Saved) -> BTreeMap<String, ModuleLog> {
        saved
            .modules
            .iter()
            .map(|(id, m)| {
                let level = m.level.as_deref().and_then(|l| Level::parse(l).filter(|_| !l.trim().is_empty()));
                (id.clone(), ModuleLog { level, topics: m.topics.clone().unwrap_or_default() })
            })
            .collect()
    }

    /// The log topics that are on, by module.
    pub async fn module_topics(&self) -> Result<BTreeMap<String, Vec<String>>, Error> {
        Ok(Self::modules_of(&self.load().await?).into_iter().map(|(id, m)| (id, m.topics)).collect())
    }

    /// Applies what was saved: levels, recorders, modules and the folder.
    pub(super) async fn apply_saved(&self) -> Result<(), Error> {
        let saved = self.load().await?;
        let setup = &self.inner().setup;
        for warning in saved.settings.apply(&setup.logger, setup.roomy) {
            tracing::warn!(target: "server", "{warning}");
        }
        setup.logger.set_modules(Self::modules_of(&saved));
        let (dir, warning) = wms_log::settings::resolve_dir(&saved.settings.dir, &setup.log_dir);
        if let Some(warning) = warning {
            tracing::warn!(target: "server", "{warning}");
        }
        if setup.logger.dir().as_deref() != Some(dir.as_path())
            && let Err(e) = setup.logger.set_dir(&dir)
        {
            tracing::warn!(target: "server", "The saved log folder can't be used: {e}");
        }
        Ok(())
    }

    /// The folder log files are in now.
    pub fn log_dir(&self) -> PathBuf {
        let setup = &self.inner().setup;
        setup.logger.dir().unwrap_or_else(|| setup.log_dir.clone())
    }

    /// What the log settings page shows. `can_open` says whether the request came from the server's own computer.
    pub async fn logs(&self, can_open: bool, installed: Option<&[InstalledModule]>) -> Result<LogView, Error> {
        let saved = self.load().await?;
        let setup = &self.inner().setup;
        let logger = &setup.logger;
        let levels = logger.levels();
        let mut files = self.files().await;
        files.sort_by(|a, b| b.name.cmp(&a.name));
        let activity = logger.module_activity();
        let seen = self.seen_modules(installed).await?;
        let blank = |id: &str| ModuleView {
            id: id.to_owned(),
            level: None,
            topics: Vec::new(),
            lines: 0,
            warnings: 0,
            errors: 0,
            name: id.to_owned(),
            version: String::new(),
            new: false,
            missing: false,
            offers: Vec::new(),
        };
        let mut modules: BTreeMap<String, ModuleView> = BTreeMap::new();
        for (id, m) in Self::modules_of(&saved) {
            let view = ModuleView { level: m.level.map(|l| l.name().to_owned()), topics: m.topics, ..blank(&id) };
            modules.insert(id, view);
        }
        for (id, a) in activity {
            let m = modules.entry(id.clone()).or_insert_with(|| blank(&id));
            (m.lines, m.warnings, m.errors) = (a.lines, a.warnings, a.errors);
        }
        for (id, s) in seen {
            let m = modules.entry(id.clone()).or_insert_with(|| blank(&id));
            (m.name, m.version, m.new, m.missing) = (s.name, s.version, s.new, s.missing);
            if !s.missing {
                m.offers = offered();
            }
        }
        Ok(LogView {
            dir: self.log_dir().display().to_string(),
            level: levels.get(level::DEFAULT_CATEGORY).cloned().unwrap_or_else(|| "info".into()),
            categories: level::CATEGORIES.iter().collect(),
            on: levels.iter().filter(|(_, l)| l.as_str() == "debug").map(|(k, _)| k.clone()).collect(),
            levels: level_views(&levels),
            fixed: logger.pinned(),
            files,
            can_open,
            health: health(logger.health()),
            crashes: crashes::list(&setup.crash_dir),
            modules: modules.into_values().collect(),
            recording_until: logger.recording_until().map(rfc3339),
            flight: logger.flight_on(),
            trace: logger.trace().on(),
            max_size: logger.limits().max_size,
            keep_days: logger.limits().keep_days,
            kinds: query::SESSION_KINDS,
        })
    }

    /// What was seen of modules, brought up to date with what is installed now and kept. `None`: modules aren't
    /// running, so nothing is said to have gone.
    async fn seen_modules(&self, installed: Option<&[InstalledModule]>) -> Result<BTreeMap<String, Seen>, Error> {
        let text: Option<String> = self
            .inner()
            .setup
            .db
            .read(|c| {
                let mut q = c.prepare("SELECT value FROM log_settings WHERE key = 'logModulesState'")?;
                let found = q.query_map([], |r| r.get(0))?.next().transpose()?;
                Ok::<_, Error>(found)
            })
            .await?;
        let first = text.is_none();
        let mut seen: BTreeMap<String, Seen> = text.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if let Some(installed) = installed
            && (notice(&mut seen, first, installed) || first)
        {
            self.keep_seen(&seen).await?;
        }
        Ok(seen)
    }

    async fn keep_seen(&self, seen: &BTreeMap<String, Seen>) -> Result<(), Error> {
        let text = serde_json::to_string(seen).map_err(|e| Error::System(e.to_string()))?;
        self.store(vec![("logModulesState", Some(text))]).await
    }

    async fn files(&self) -> Vec<FileInfo> {
        let dir = self.log_dir();
        tokio::task::spawn_blocking(move || {
            let read = std::fs::read_dir(dir).into_iter().flatten().flatten();
            read.filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let meta = e.metadata().ok()?;
                writer::is_log_file(&name).then(|| FileInfo {
                    name,
                    size: meta.len(),
                    modified: meta
                        .modified()
                        .ok()
                        .and_then(|t| jiff::Timestamp::try_from(t).ok())
                        .map(rfc3339)
                        .unwrap_or_default(),
                })
            })
            .collect()
        })
        .await
        .unwrap_or_default()
    }

    /// Changes the log settings: all of them or none. They take effect at once and are kept for the next start.
    pub async fn change(&self, c: LogChange) -> Result<(), Error> {
        let setup = &self.inner().setup;
        let mut saved = self.load().await?;
        let mut rows: Vec<(&'static str, Option<String>)> = Vec::new();
        // Everything is checked before anything changes.
        let dir = match c.dir.as_deref().map(str::trim) {
            None => None,
            Some("") => Some((setup.log_dir.clone(), None)),
            Some(d) => {
                let path = PathBuf::from(d);
                if !path.is_absolute() {
                    return Err(Error::invalid("/dir", "The log folder must be a full path."));
                }
                writer::check_dir(&path)
                    .map_err(|e| Error::invalid("/dir", format!("That folder can't be used: {e}")))?;
                Some((path, Some(d.to_owned())))
            }
        };
        if let Some(l) = &c.level {
            let level = parse_level("/level", l)?;
            if level == Level::Off {
                return Err(Error::invalid("/level", "The general level must be debug, info, warn or error."));
            }
            saved.settings.level = level.name().into();
            rows.push(("logLevel", Some(level.name().into())));
        }
        let mut levels: BTreeMap<String, String> = serde_json::from_str(&saved.settings.levels).unwrap_or_default();
        let mut levels_changed = false;
        if let Some(on) = &c.on {
            let mut set = BTreeMap::new();
            for a in on {
                if !level::is_category(a) {
                    return Err(Error::invalid("/on", format!("`{a}` isn't an area of the log.")));
                }
                set.insert(level::normalize_category(a).to_owned(), "debug".to_owned());
            }
            levels = set;
            levels_changed = true;
            saved.settings.categories.clear();
            rows.push(("logCategories", None));
        }
        if let Some(map) = &c.levels {
            for (area, l) in map {
                if !level::is_category(area) {
                    return Err(Error::invalid("/levels", format!("`{area}` isn't an area of the log.")));
                }
                let l = parse_level("/levels", l)?;
                levels.insert(level::normalize_category(area).to_owned(), l.name().to_owned());
            }
            levels_changed = true;
        }
        if levels_changed {
            let text = serde_json::to_string(&levels).map_err(|e| Error::System(e.to_string()))?;
            saved.settings.levels = text.clone();
            rows.push(("logLevels", Some(text)));
        }
        if let Some(on) = c.flight {
            saved.settings.flight = Some(on);
            rows.push(("logFlight", Some(if on { "1" } else { "0" }.into())));
        }
        if let Some(on) = c.trace {
            saved.settings.trace = Some(on);
            rows.push(("logTrace", Some(if on { "1" } else { "0" }.into())));
        }
        if let Some(size) = c.max_size {
            if !(limits::LEAST_SIZE..=limits::MOST_SIZE).contains(&size) {
                return Err(Error::invalid("/maxSize", "The log can take from 20 MB to 1 TB."));
            }
            saved.settings.max_size = Some(size);
            rows.push(("logMaxSize", Some(size.to_string())));
        }
        if let Some(days) = c.keep_days {
            if !(1..=limits::MOST_DAYS).contains(&days) {
                return Err(Error::invalid("/keepDays", "The log can be kept for 1 to 3650 days."));
            }
            saved.settings.keep_days = Some(days);
            rows.push(("logKeepDays", Some(days.to_string())));
        }
        if let Some(m) = c.record_minutes
            && m > 240
        {
            return Err(Error::invalid("/recordMinutes", "Recording can run for up to 240 minutes."));
        }
        if let Some(changes) = &c.modules {
            for (id, m) in changes {
                plain("/modules", id)?;
                if let Some(l) = m.level.as_deref().filter(|l| !l.trim().is_empty()) {
                    parse_level("/modules", l)?;
                }
                let kept = ModuleChange {
                    level: m.level.clone().filter(|l| !l.trim().is_empty()),
                    topics: m.topics.clone().filter(|t| !t.is_empty()),
                };
                if kept.level.is_none() && kept.topics.is_none() {
                    saved.modules.remove(&id.to_ascii_lowercase());
                } else {
                    saved.modules.insert(id.to_ascii_lowercase(), kept);
                }
            }
            let text = serde_json::to_string(&saved.modules).map_err(|e| Error::System(e.to_string()))?;
            rows.push(("logModules", Some(text)));
        }
        if c.modules_seen {
            let mut seen = self.seen_modules(None).await?;
            seen.values_mut().for_each(|s| s.new = false);
            let text = serde_json::to_string(&seen).map_err(|e| Error::System(e.to_string()))?;
            rows.push(("logModulesState", Some(text)));
        }
        if let Some((path, kept)) = dir {
            // Logs already in the new folder are judged by the new limits, never by stricter ones that end now.
            setup.logger.set_limits(setup.logger.limits().looser(saved.settings.limits()));
            setup
                .logger
                .set_dir(&path)
                .map_err(|e| Error::invalid("/dir", format!("That folder can't be used: {e}")))?;
            rows.push(("logDir", kept));
        }
        self.store(rows).await?;
        for warning in saved.settings.apply(&setup.logger, setup.roomy) {
            tracing::warn!(target: "server", "{warning}");
        }
        setup.logger.set_modules(Self::modules_of(&saved));
        if let Some(m) = c.record_minutes {
            setup.logger.record_everything(Duration::from_secs(u64::from(m) * 60));
            tracing::info!(target: "server", minutes = m, "recording everything");
        }
        tracing::info!(target: "server", dir = %self.log_dir().display(), "log settings changed");
        Ok(())
    }

    /// Searches the log: memory, or the files too.
    pub async fn entries(&self, a: EntriesAsked) -> Result<EntriesPage, Error> {
        let setup = &self.inner().setup;
        let kind = match &a.kind {
            Some(k) if !query::SESSION_KINDS.iter().any(|s| s.id == k) => {
                return Err(Error::invalid("/kind", "That isn't a kind of work the viewer can follow."));
            }
            other => other.clone(),
        };
        let min_level = match &a.level {
            Some(l) => Some(parse_level("/level", l)?),
            None => None,
        };
        let before = match &a.before {
            Some(t) => Some(t.parse::<jiff::Timestamp>().map_err(|_| Error::invalid("/before", "That isn't a time."))?),
            None => None,
        };
        let session = a.session.as_deref().map(|s| plain("/session", s)).transpose()?;
        let asked_limit = match a.limit {
            Some(n) if n > 0 => (n as usize).min(query::MAX_LIMIT - 1),
            _ => query::DEFAULT_LIMIT,
        };
        let request = a.request.as_deref().map(|r| plain("/request", r)).transpose()?;
        let q = query::Query {
            min_level,
            cats: a.cat.iter().map(|c| level::normalize_category(c).to_owned()).collect(),
            module: a.module.as_deref().map(|m| plain("/module", m).map(|m| m.to_ascii_lowercase())).transpose()?,
            kind,
            text: a.q.clone().filter(|t| !t.is_empty()),
            before,
            after_seq: a.after,
            // One more than asked for, to say whether there were more.
            limit: asked_limit + 1,
            session: session.clone(),
            request: request.clone(),
        };
        // What came after a number is in memory: lines read back from a file have none.
        let mut records = if a.after.is_none() && (a.history || session.is_some() || request.is_some()) {
            let _turn = self.inner().search.try_acquire().map_err(|_| Error::Busy)?;
            setup.logger.flush();
            let dir = self.log_dir();
            tokio::task::spawn_blocking(move || q.run_files(&dir)).await.map_err(|e| Error::System(e.to_string()))?
        } else {
            q.run(&setup.logger.recent())
        };
        let newest = setup.logger.recent().last().map_or(0, |r| r.seq);
        let more = records.len() > asked_limit;
        if more {
            records.remove(0);
        }
        let health = health(setup.logger.health());
        Ok(EntriesPage { entries: records.iter().map(entry).collect(), health, newest, more })
    }

    /// A log file's lines, with secrets taken out, for sending a piece at a time. `None` when there's no such file.
    pub async fn log_file(&self, name: &str) -> Result<tokio::sync::mpsc::Receiver<std::io::Result<Vec<u8>>>, Error> {
        let ok = writer::is_log_file(name) && !name.contains(['/', '\\']) && !name.contains("..");
        if !ok {
            return Err(Error::invalid("/name", "That isn't a log file."));
        }
        self.inner().setup.logger.flush();
        let path = self.log_dir().join(name);
        let file = std::fs::File::open(&path).map_err(|_| Error::NotFound)?;
        let (tx, rx) = tokio::sync::mpsc::channel(4);
        tokio::task::spawn_blocking(move || {
            let mut out = Vec::with_capacity(64 << 10);
            for line in BufReader::new(file).lines() {
                match line {
                    Ok(line) => {
                        out.extend_from_slice(wms_log::redact::redact(&line).as_bytes());
                        out.push(b'\n');
                    }
                    Err(e) => {
                        let _ = tx.blocking_send(Err(e));
                        return;
                    }
                }
                if out.len() >= 60 << 10 && tx.blocking_send(Ok(std::mem::take(&mut out))).is_err() {
                    return;
                }
            }
            if !out.is_empty() {
                let _ = tx.blocking_send(Ok(out));
            }
        });
        Ok(rx)
    }

    /// The crash reports, newest first.
    pub fn crashes(&self) -> Vec<crashes::Crash> {
        crashes::list(&self.inner().setup.crash_dir)
    }

    /// One crash report's text.
    pub fn crash(&self, id: &str) -> Result<String, Error> {
        crashes::read(&self.inner().setup.crash_dir, id).ok_or(Error::NotFound)
    }

    /// Marks a crash report as seen.
    pub fn crash_seen(&self, id: &str) -> Result<(), Error> {
        crashes::mark_seen(&self.inner().setup.crash_dir, id).then_some(()).ok_or(Error::NotFound)
    }

    /// Deletes a crash report.
    pub fn crash_delete(&self, id: &str) -> Result<(), Error> {
        crashes::delete(&self.inner().setup.crash_dir, id).then_some(()).ok_or(Error::NotFound)
    }

    /// Where a kept part of a crash report is.
    pub fn crash_part(&self, id: &str, part: &str) -> Result<CrashPart, Error> {
        crashes::part_path(&self.inner().setup.crash_dir, id, part)
            .map(|path| CrashPart { path })
            .ok_or(Error::NotFound)
    }

    /// "Something just went wrong": saves a report with the flight recorder and the trace beside it. Once in ten
    /// seconds is plenty, since it writes a good deal.
    pub async fn save(&self, who: &str, note: &str) -> Result<crashes::Crash, Error> {
        if note.chars().count() > 500 {
            return Err(Error::invalid("/note", "That note is too long."));
        }
        {
            let mut last = self.inner().saved_at.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if last.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
                return Err(Error::TooSoon("It was saved a moment ago: it's under crash reports."));
            }
            *last = Some(Instant::now());
        }
        let mut summary = format!("Saved from Settings by {who}.");
        let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
        if !note.is_empty() {
            summary = format!("{summary} {note}");
        }
        let (dir, logger) = (self.inner().setup.crash_dir.clone(), self.inner().setup.logger.clone());
        let made = tokio::task::spawn_blocking(move || crashes::save_evidence(&dir, &logger, &summary))
            .await
            .map_err(|e| Error::System(e.to_string()))?
            .map_err(|e| Error::System(format!("It couldn't be saved: {e}")))?;
        tracing::info!(target: "server", report = %made.id, "what just happened was saved");
        Ok(made)
    }

    /// What a bundle would hold.
    pub async fn bundle_preview(&self, a: BundleAsked) -> Result<BundlePreview, Error> {
        let (logs, crash, opts) = self.bundle_parts(a).await;
        tokio::task::spawn_blocking(move || bundle::preview(&logs, &crash, &opts))
            .await
            .map(preview_of)
            .map_err(|e| Error::System(e.to_string()))
    }

    /// The bundle: a ZIP of the logs and reports, made now. Its name goes with it.
    pub async fn bundle(&self, a: BundleAsked) -> Result<(String, Vec<u8>), Error> {
        let sanitized = a.sanitize;
        let days = a.days;
        let (logs, crash, opts) = self.bundle_parts(a).await;
        let zip = tokio::task::spawn_blocking(move || {
            let mut out = Cursor::new(Vec::new());
            bundle::write_bundle(&logs, &crash, &opts, &mut out).map(|_| out.into_inner())
        })
        .await
        .map_err(|e| Error::System(e.to_string()))?
        .map_err(|e| Error::System(format!("The bundle couldn't be made: {e}")))?;
        let stamp = jiff::Timestamp::now().strftime("%Y%m%d-%H%M%S").to_string();
        let name = format!("wittymediaserver-logs-{}{stamp}.zip", if sanitized { "sanitized-" } else { "" });
        tracing::info!(target: "server", days, sanitized, "support bundle made");
        Ok((name, zip))
    }

    async fn bundle_parts(&self, a: BundleAsked) -> (PathBuf, PathBuf, bundle::BundleOptions) {
        let setup = &self.inner().setup;
        setup.logger.flush();
        let mut known = a.known;
        if a.sanitize {
            known.folders.extend(setup.folders.iter().map(|p| p.display().to_string()));
            known.folders.extend([&setup.data_dir, &setup.log_dir, &setup.crash_dir].map(|p| p.display().to_string()));
            known.folders.push(self.log_dir().display().to_string());
            known.hosts.extend(sysinfo::System::host_name());
        }
        let summary = self.summary(BTreeMap::new()).await;
        let mut extra = vec![bundle::BundleFile {
            name: "summary.json".into(),
            description: "Version, system, disk space and settings that matter, with no secrets".into(),
            data: serde_json::to_vec_pretty(&summary).unwrap_or_default(),
            plain: Vec::new(),
        }];
        extra.extend(a.extra);
        let earlier = crate::logs_cmd::earlier_logs(&setup.data_dir, &self.log_dir());
        let opts =
            bundle::BundleOptions { days: a.days, sanitize: a.sanitize, known, extra, earlier, ..Default::default() };
        (self.log_dir(), setup.crash_dir.clone(), opts)
    }

    /// What a support report starts with. `libraries` counts the libraries by kind, which the server's rules know.
    pub async fn summary(&self, libraries: BTreeMap<String, usize>) -> Summary {
        let setup = self.inner().setup.clone();
        let uptime_sec = self.inner().started.elapsed().as_secs();
        let log_dir = self.log_dir();
        let log = health(setup.logger.health());
        let log_levels = level_views(&setup.logger.levels());
        let libraries = libraries.into_iter().map(|(kind, count)| KindCount { kind, count }).collect();
        let made = tokio::task::spawn_blocking(move || {
            let space = |role: &str, path: &Path| {
                let mut f = FolderSpace {
                    role: role.into(),
                    path: path.display().to_string(),
                    free: None,
                    total: None,
                    error: None,
                };
                // One of the server's own folders that isn't made yet, such as the one for crash reports, goes where its
                // data is. Any other that is missing is said to be.
                let own = path.starts_with(&setup.data_dir) && !path.exists();
                match crate::machine::info::disk_usage(if own { &setup.data_dir } else { path }) {
                    Ok(d) => (f.free, f.total) = (Some(d.free), Some(d.total)),
                    Err(e) => f.error = Some(e.to_string()),
                }
                f
            };
            let mut folders =
                vec![space("data", &setup.data_dir), space("logs", &log_dir), space("crash", &setup.crash_dir)];
            folders.extend(setup.folders.iter().map(|p| space("other", p)));
            (crate::machine::info::read_info(), folders)
        })
        .await
        .unwrap_or_default();
        Summary {
            time: rfc3339(jiff::Timestamp::now()),
            version: env!("CARGO_PKG_VERSION").into(),
            uptime_sec,
            system: made.0,
            folders: made.1,
            libraries,
            log,
            log_levels,
        }
    }

    /// Whether what apps report is written down at all, as the log settings say.
    pub fn keeps_client_reports(&self) -> bool {
        self.inner().setup.logger.accepts("clients", Level::Warn)
    }

    /// Records what an app reports, within the limits: 60 an account and 600 overall each minute, and 8 MB a day.
    pub fn client_report(&self, account: i64, who: &str, agent: &str, r: &ClientReport) -> Result<(), Error> {
        if !self.keeps_client_reports() {
            return Ok(());
        }
        let device = format!("account-{account}");
        for (i, e) in r.events.iter().enumerate() {
            self.inner().client.admit_now(&device).map_err(|e| Error::Limited(e.to_string()))?;
            let weight = e.message.len().min(MAX_MESSAGE) + e.stack.len().min(MAX_STACK) + 512;
            if !self.inner().stats.spend_client_bytes(weight, DAILY_BYTES) {
                tracing::warn!(target: "clients", left_out = r.events.len() - i, "client error reports were left out: too many today");
                return Ok(());
            }
            let msg = format!("client: {}", cut(&e.message, MAX_MESSAGE));
            let (app, version, device) = (cut(&r.app, 60), cut(&r.version, 40), cut(&r.device, 120));
            let (kind, page, stack) = (cut(&e.kind, 30), cut(&e.page, 200), cut(&e.stack, MAX_STACK));
            let agent = cut(agent, 160);
            let (session, module) = (plain_or_empty(&e.session), plain_or_empty(&e.module));
            let request = plain_or_empty(&e.request);
            // An app's error is always written at warn or above, even when other app logging is later switched off.
            macro_rules! emit {
                ($lv:ident) => {
                    tracing::$lv!(target: "clients", user = %who, app = %app, version = %version, device = %device,
                        kind = %kind, page = %page, agent = %agent, request = %request, count = e.count,
                        stack = %stack, session = %session, module = %module, "{msg}")
                };
            }
            match e.level.as_str() {
                "info" => emit!(debug),
                "warn" => emit!(info),
                _ => emit!(warn),
            }
        }
        Ok(())
    }
}

fn plain_or_empty(v: &str) -> String {
    plain("", v).unwrap_or_default()
}

fn entry(r: &Record) -> Entry {
    Entry {
        seq: r.seq,
        time: rfc3339(r.time),
        level: r.level.name().into(),
        cat: r.cat.clone(),
        msg: r.msg.clone(),
        attrs: r.attrs.iter().map(|(k, v)| Attr { key: k.clone(), value: v.clone() }).collect(),
        session: r.session.clone(),
        module: r.module.clone(),
        request: r.request.clone(),
        audit: r.audit,
        explain: (r.level >= Level::Warn).then(|| wms_log::explain::explain(r)).flatten(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn installed(id: &str, version: &str) -> InstalledModule {
        InstalledModule { id: id.into(), name: id.into(), version: version.into() }
    }

    #[test]
    fn new_gone_and_returned_modules_are_noticed() {
        let mut seen = BTreeMap::new();
        notice(&mut seen, true, &[installed("one", "1")]);
        assert!(!seen["one"].new, "the first time is the starting point");
        assert!(notice(&mut seen, false, &[installed("one", "1"), installed("two", "1")]));
        assert!(seen["two"].new && !seen["one"].new);
        assert!(notice(&mut seen, false, &[installed("one", "2")]));
        assert!(seen["two"].missing && seen["one"].version == "2");
        seen.values_mut().for_each(|s| s.new = false);
        assert!(notice(&mut seen, false, &[installed("one", "2"), installed("two", "1")]));
        assert!(seen["two"].new && !seen["two"].missing);
        assert!(!notice(&mut seen, false, &[installed("one", "2"), installed("two", "1")]));
    }
}
