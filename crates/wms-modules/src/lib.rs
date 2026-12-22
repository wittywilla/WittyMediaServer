// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Installed modules: their processes, their routes and the Host API they call.
//!
//! Modules are installed into `<data>/modules/<id>/<version>` from signed packages, and run only once an
//! administrator turns them on and agrees to what they ask for. Each process is started, limited and restarted by
//! `witty-hostkit`, as WittyHost does for one module, and calls the Host API on a local socket with a token this
//! server signed. A person's request to `/api/v2/modules/<id>/…` is checked against the module's own routes and
//! passed on, acting for them.
//!
//! What a module keeps through the Host API (its settings, each person's own and its store) is in the database, and
//! goes when the module is removed. Events wait for each subscribing process in an outbox in
//! `<data>/module-events/<id>`, and are delivered at least once and in order.
//!
//! Modules transcode through the library's HLS engine once the server gives it ([`Modules::set_transcoding`]), and
//! read the library through what the server gives with [`Modules::set_library`]. What they ask about the server itself
//! comes from what is given with [`Modules::set_server`].

mod activities;
mod audit;
mod data;
mod events;
mod features;
mod folders;
mod host;
mod library_calls;
mod lifecycle;
mod native;
mod plays;
mod reader;
mod registry;
mod routes;
mod server_calls;
mod stats;
mod system_libraries;
mod scan;
mod scan_files;
mod transcode;
mod wakes;

pub use reader::{BookAnswer, BookReader};

use axum::{
    body::Body,
    http::{Method, Request, Response, request::Parts},
    middleware::Next,
    response::IntoResponse,
};
use jiff::Timestamp;
use serde_json::Value;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, PoisonError, RwLock},
    time::Duration,
};
use tokio::{sync::Notify, task::JoinHandle};
use witty_api::{Operation, Problem, host as api, module::RequestContext, socket};
use witty_hostkit::{
    egress::{Allowed, Egress},
    outbox::{Limits, Outbox},
    package,
    process::{Asked, Config, Policy, Process},
    routes::{self as calls, Routes},
    socket::{Limits as SocketLimits, Sockets},
    token::{self, Claims, Signer},
};
use witty_manifest::Manifest;
use wms_db::Db;

pub use activities::MOST_ACTIVITIES;
pub use data::{MOST_BYTES, MOST_KEY, MOST_KEYS, MOST_VALUE};
pub use library_calls::{Catalogue, ItemsAsked};
pub use plays::{MOST_PLAYS, NowPlaying, Play};
pub use server_calls::{Answer, Server};
pub use scan::{Claims as ScanClaims, ScannedBy, Unidentified};
pub use scan_files::Folders;
pub use transcode::{DISC_PLAYBACK, Found, Library, PLAYLIST, Place, Served, Transcoding, Watcher};
pub use wakes::MOST_WAKES;
pub use witty_api::Problem as ModuleProblem;
pub use witty_api::host as host_api;
pub use witty_api::module::{Described, Identified, Identify, JobResult, JobRunWhy, Person};
pub use witty_hostkit::process::State;

/// The area of the database this crate keeps its tables in.
pub const AREA: &str = "modules";
const STEPS: &[&str] = &[
    include_str!("../migrations/0001_modules.sql"),
    include_str!("../migrations/0002_module_data.sql"),
    include_str!("../migrations/0003_module_wakes.sql"),
    include_str!("../migrations/0004_module_audit.sql"),
    include_str!("../migrations/0005_module_libraries.sql"),
    include_str!("../migrations/0006_module_told.sql"),
];

/// The modules' area of the database.
pub fn area() -> wms_db::Area {
    wms_db::Area::new(AREA, STEPS)
}

/// The longest a route of a module may take to answer.
const ROUTE_TIME: Duration = Duration::from_secs(30);

/// The longest a job may run when its manifest says nothing.
const JOB_TIME: Duration = Duration::from_secs(3600);

/// What can go wrong with the modules.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The database.
    #[error(transparent)]
    Db(#[from] wms_db::Error),
    /// A package that can't be installed, in the SDK's words.
    #[error("{0}")]
    Package(String),
    /// No module has that id.
    #[error("there is no module {0}")]
    NotFound(String),
    /// A request that can't be done, and why.
    #[error("{0}")]
    Invalid(String),
    /// The modules' folders.
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Db(e.into())
    }
}

/// A capability a module asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// Its name, such as `library.read`.
    pub capability: String,
    /// Why the module says it needs it.
    pub why: String,
    /// Whether the module works without it.
    pub optional: bool,
}

/// An installed module, as an administrator sees it.
#[derive(Debug, Clone)]
pub struct Installed {
    /// Its id, such as `wittydvd`.
    pub id: String,
    /// The version installed.
    pub version: String,
    /// Its name.
    pub name: String,
    /// What it does, in a line.
    pub summary: String,
    /// Whether an administrator turned it on.
    pub enabled: bool,
    /// What it asks for.
    pub asks: Vec<Ask>,
    /// What an administrator agreed to.
    pub grants: Vec<String>,
    /// How its main process is, while it's on, and why.
    pub state: Option<(State, String)>,
}

/// The modules. Clones are the same ones.
#[derive(Clone)]
pub struct Modules(Arc<Inner>);

pub(crate) struct Inner {
    db: Db,
    /// Where packages are installed: `<id>/<version>`.
    root: PathBuf,
    /// Where each module keeps its own data: `<id>`.
    data: PathBuf,
    /// Where the native files each module may run are kept: `<id>`.
    native: PathBuf,
    /// Where the events waiting for each module's processes are kept: `<id>/<process>.jsonl`.
    events: PathBuf,
    /// Where what modules tell people goes.
    notes: wms_notify::Notifications,
    /// The job runs going on, by their id.
    runs: Mutex<HashMap<String, Run>>,
    /// The files scans asked modules about, which those may read.
    scan_files: scan_files::ScanFiles,
    /// The server's version, which packages say they run on.
    version: String,
    signer: Arc<Signer>,
    /// The modules that are on but held back, and why.
    held: std::sync::Mutex<BTreeMap<String, String>>,
    /// Held while modules are started and stopped.
    settling: tokio::sync::Mutex<()>,
    /// The Host API's socket.
    host: String,
    running: RwLock<BTreeMap<String, Arc<Running>>>,
    /// What answers the Host API, and what fires wakes.
    serving: std::sync::Mutex<Vec<JoinHandle<()>>>,
    /// Rings when a wake is set, or a module starts whose wakes may be due.
    bell: Arc<Notify>,
    /// What modules show on the Tasks page.
    activities: Mutex<activities::Shown>,
    /// What modules play for people.
    plays: Mutex<plays::Plays>,
    /// The folder the sockets are in, which goes with the modules.
    run: tempfile::TempDir,
    /// The program every process runs, in place of its package's, for tests.
    command: Option<Vec<String>>,
    /// FFmpeg and the HLS engine, once the server gives them.
    transcoding: OnceLock<Transcoding>,
    /// The library, once the server gives it.
    library: OnceLock<Arc<dyn Library>>,
    /// The library as modules list and change it, once the server gives it.
    catalogue: OnceLock<Arc<dyn Catalogue>>,
    /// The libraries being removed by the module that holds them, which isn't told of it.
    removing: Mutex<HashMap<String, String>>,
    /// The server, once it gives itself.
    server: tokio::sync::SetOnce<Arc<dyn Server>>,
    /// The modules' transcode sessions, by id.
    transcodes: Mutex<HashMap<String, transcode::Owned>>,
    /// The app session each token made for a person's request was made in, and when, so what a module starts for
    /// them is bound to that session.
    tokens: Mutex<HashMap<String, (i64, std::time::Instant)>>,
    /// The disc detail of items disc modules hold, by item, until the item changes.
    discs: Mutex<HashMap<String, witty_api::host::ItemDisc>>,
}

/// A module that is on.
struct Running {
    manifest: Manifest,
    /// The folder of the installed version.
    dir: PathBuf,
    routes: Option<Routes>,
    /// Its settings schema, when it has one.
    settings: Option<Arc<data::Schema>>,
    processes: BTreeMap<String, Process>,
    grants: Vec<String>,
    /// The events waiting for each process that subscribes to some, and what delivers them.
    outboxes: BTreeMap<String, Outbox>,
    /// The native files it may run, when it may run any.
    native: Option<Arc<native::Native>>,
    /// The sockets between its processes.
    sockets: Sockets,
    delivering: Vec<JoinHandle<()>>,
    _egress: Option<Egress>,
}

/// A job run going on: whose it is, and who hears how far it got.
struct Run {
    module: String,
    report: Arc<dyn Fn(Option<f64>, Option<String>) + Send + Sync>,
}

impl std::fmt::Debug for Modules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Modules").field("root", &self.0.root).finish_non_exhaustive()
    }
}

/// The platform packages name this computer by, as `linux-x64`.
pub fn platform() -> String {
    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" };
    let os = if cfg!(windows) { "windows" } else { std::env::consts::OS };
    format!("{os}-{arch}")
}

/// The row of a module.
struct Row {
    id: String,
    version: String,
    enabled: bool,
    grants: Vec<String>,
}

fn rows(c: &rusqlite::Connection, id: Option<&str>) -> Result<Vec<Row>, Error> {
    let mut q =
        c.prepare("SELECT id, version, enabled, grants FROM modules WHERE ?1 IS NULL OR id = ?1 ORDER BY id")?;
    let read = |r: &rusqlite::Row<'_>| {
        let grants: String = r.get(3)?;
        Ok(Row {
            id: r.get(0)?,
            version: r.get(1)?,
            enabled: r.get(2)?,
            grants: serde_json::from_str(&grants).unwrap_or_default(),
        })
    };
    Ok(q.query_map([id], read)?.collect::<Result<_, rusqlite::Error>>()?)
}

impl Modules {
    /// Opens the modules in the data folder, and starts those that are on. One that can't start is logged and left
    /// off, so the server still starts.
    pub async fn open(db: Db, folder: &Path, version: &str) -> Result<Modules, Error> {
        Self::open_running(db, folder, version, None).await
    }

    /// The same, with every process running `command` in place of its package's program: for tests, which run
    /// themselves as the module.
    #[doc(hidden)]
    pub async fn open_running(
        db: Db,
        folder: &Path,
        version: &str,
        command: Option<Vec<String>>,
    ) -> Result<Modules, Error> {
        db.area(wms_notify::area()).await?;
        db.area(area()).await?;
        let (root, data) = (folder.join("modules"), folder.join("module-data"));
        std::fs::create_dir_all(&root)?;
        std::fs::create_dir_all(&data)?;
        // Socket addresses must be short, and the system's folder for temporary files may not be.
        let base = if cfg!(unix) { PathBuf::from("/tmp") } else { std::env::temp_dir() };
        let run = tempfile::Builder::new().prefix("wms-").tempdir_in(base)?;
        let host = socket::address(run.path(), "host");
        let signer = Arc::new(Signer::default());
        let m = Modules(Arc::new(Inner {
            notes: wms_notify::Notifications::new(db.clone()),
            db,
            root,
            data,
            native: folder.join("module-native"),
            events: folder.join("module-events"),
            runs: Mutex::default(),
            scan_files: scan_files::ScanFiles::default(),
            version: version.into(),
            signer: signer.clone(),
            held: Default::default(),
            settling: Default::default(),
            host: host.clone(),
            running: RwLock::default(),
            serving: std::sync::Mutex::default(),
            bell: Arc::default(),
            activities: Mutex::default(),
            plays: Mutex::default(),
            run,
            command,
            transcoding: OnceLock::new(),
            library: OnceLock::new(),
            catalogue: OnceLock::new(),
            removing: Mutex::default(),
            server: tokio::sync::SetOnce::new(),
            transcodes: Mutex::default(),
            tokens: Mutex::default(),
            discs: Mutex::default(),
        }));
        let l = socket::Listener::bind(&host)?;
        let weak = Arc::downgrade(&m.0);
        let guard = move |op: &'static Operation, p: &Parts| {
            let claims = signer.guard(op, p)?;
            let token = p.headers.get(axum::http::header::AUTHORIZATION).and_then(|v| v.to_str().ok());
            let token = token.and_then(|v| v.strip_prefix("Bearer "));
            let session = token.zip(weak.upgrade()).and_then(|(t, i)| i.session_of(t));
            Ok(host::Call { claims, session, length: p.extensions.get::<Length>().map(|l| l.0) })
        };
        let router = api::router(Arc::new(host::Api(Arc::downgrade(&m.0))), guard)
            .layer(axum::middleware::from_fn(transcode_length));
        let serving = tokio::spawn(async move {
            if let Err(error) = axum::serve(l, router).await {
                tracing::error!(%error, "the Host API stopped");
            }
        });
        *m.0.serving.lock().unwrap_or_else(PoisonError::into_inner) = vec![serving];
        m.settle().await?;
        // Once the modules are on, so that wakes missed while the server was off find theirs.
        let timer = tokio::spawn(wakes::timer(Arc::downgrade(&m.0), m.0.bell.clone()));
        m.0.serving.lock().unwrap_or_else(PoisonError::into_inner).push(timer);
        Ok(m)
    }

    /// Stops every module and the Host API.
    pub async fn stop(&self) {
        let all = std::mem::take(&mut *self.0.running.write().unwrap_or_else(PoisonError::into_inner));
        for (id, r) in all {
            self.0.halt(&id, &r).await;
        }
        let serving = std::mem::take(&mut *self.0.serving.lock().unwrap_or_else(PoisonError::into_inner));
        serving.iter().for_each(JoinHandle::abort);
    }

    /// A folder on the same disk as the installed modules, for a package on its way in.
    pub fn incoming(&self) -> &Path {
        &self.0.root
    }

    /// Every installed module.
    pub async fn list(&self) -> Result<Vec<Installed>, Error> {
        let rows = self.0.db.read(|c| rows(c, None)).await?;
        Ok(rows.into_iter().filter_map(|r| self.installed(r)).collect())
    }

    /// One installed module.
    pub async fn get(&self, id: &str) -> Result<Installed, Error> {
        let asked = id.to_owned();
        let row = self.0.db.read(move |c| rows(c, Some(&asked))).await?.pop();
        row.and_then(|r| self.installed(r)).ok_or_else(|| Error::NotFound(id.into()))
    }

    fn installed(&self, r: Row) -> Option<Installed> {
        let manifest = match self.manifest(&r.id, &r.version) {
            Ok(m) => m,
            Err(error) => {
                tracing::warn!(module = r.id, %error, "an installed module's manifest can't be read");
                return None;
            }
        };
        let asks = manifest.permissions.iter().map(|p| Ask {
            capability: p.capability.clone(),
            why: p.why.clone(),
            optional: p.optional,
        });
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(&r.id).cloned();
        let state = running.and_then(|m| m.main().map(|p| (p.state(), p.why())));
        let state = state.or_else(|| self.held(&r.id).map(|why| (State::Stopped, why)));
        Some(Installed {
            id: r.id,
            version: r.version,
            name: manifest.name.clone(),
            summary: manifest.summary.clone(),
            enabled: r.enabled,
            asks: asks.collect(),
            grants: r.grants,
            state,
        })
    }

    fn manifest(&self, id: &str, version: &str) -> Result<Manifest, Error> {
        let file = self.0.root.join(id).join(version).join(witty_manifest::FILE);
        let text = std::fs::read_to_string(&file)?;
        witty_manifest::parse(&text).map_err(said)
    }

    /// Installs a package. It is installed off: an administrator turns it on, agreeing to what it asks for, and what
    /// ran before stops.
    pub async fn install(&self, file: &Path) -> Result<Installed, Error> {
        let (root, version, platform) = (self.0.root.clone(), self.0.version.clone(), platform());
        let file = file.to_owned();
        let done = tokio::task::spawn_blocking(move || {
            let host = package::Host { version: &version, api: witty_schemas::API, platform: &platform };
            package::install(&file, None, &host, &root, None)
        });
        let done = done.await.map_err(|e| Error::Invalid(format!("installing stopped: {e}")))?.map_err(said)?;
        let (id, version, by) = (done.manifest.id.clone(), done.manifest.version.clone(), done.by);
        self.turning_off(&id).await?;
        self.quiesce(&id).await;
        let now = Timestamp::now().as_second();
        let row = id.clone();
        self.0
            .db
            .write(move |tx| {
                tx.execute(
                    "INSERT INTO modules (id, version, signed_by, installed_at) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (id) DO UPDATE SET version = ?2, signed_by = ?3, installed_at = ?4, enabled = 0",
                    rusqlite::params![row, version, by, now],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        let before = self.0.running.write().unwrap_or_else(PoisonError::into_inner).remove(&id);
        if let Some(r) = before {
            self.0.halt(&id, &r).await;
        }
        self.settle().await?;
        self.get(&id).await
    }

    /// Turns a module on, agreeing to `grants`, or off. Every capability it can't do without has to be agreed to.
    pub async fn set(&self, id: &str, enabled: bool, grants: Vec<String>) -> Result<Installed, Error> {
        let was = self.get(id).await?;
        if let Some(g) = grants.iter().find(|g| !was.asks.iter().any(|a| &a.capability == *g)) {
            return Err(Error::Invalid(format!("{id} doesn't ask for {g}")));
        }
        if enabled && let Some(a) = was.asks.iter().find(|a| !a.optional && !grants.contains(&a.capability)) {
            return Err(Error::Invalid(format!("{id} can't run without {}", a.capability)));
        }
        if enabled {
            self.check_offers(&self.manifest(id, &was.version)?, &grants)?;
        } else {
            self.turning_off(id).await?;
        }
        let (row, saved) = (id.to_owned(), serde_json::to_string(&grants).unwrap_or_else(|_| "[]".into()));
        self.0
            .db
            .write(move |tx| {
                tx.execute(
                    "UPDATE modules SET enabled = ?2, grants = ?3 WHERE id = ?1",
                    rusqlite::params![row, enabled, saved],
                )?;
                Ok::<_, Error>(())
            })
            .await?;
        let before = self.0.running.write().unwrap_or_else(PoisonError::into_inner).remove(id);
        if let Some(r) = before {
            self.0.halt(id, &r).await;
        }
        // Tokens it had are no good now: what it may do changed.
        self.0.signer.revoke(id);
        // This one, and those that were waiting for what it offers or can't do without it.
        if let Some(e) = self.settle().await?.remove(id) {
            // One that can't start or set itself up stays off.
            let row = id.to_owned();
            let off = |tx: &rusqlite::Transaction<'_>| {
                tx.execute("UPDATE modules SET enabled = 0 WHERE id = ?1", [row])?;
                Ok::<_, Error>(())
            };
            self.0.db.write(off).await?;
            self.settle().await?;
            return Err(e);
        }
        self.get(id).await
    }

    /// Starts a module that is on.
    fn start(&self, row: &Row) -> Result<(), Error> {
        let dir = self.0.root.join(&row.id).join(&row.version);
        let manifest = self.manifest(&row.id, &row.version)?;
        let routes = match manifest.routes.as_str() {
            "" => None,
            file => {
                let text = std::fs::read_to_string(dir.join(file))?;
                let doc =
                    witty_doc::Doc::load(&text).map_err(|e| Error::Invalid(format!("{}'s routes: {e}", row.id)))?;
                Some(Routes::new(doc))
            }
        };
        let settings = schema(&dir, &manifest)?.map(Arc::new);
        let data = self.0.data.join(&row.id);
        let egress = match manifest.permission("network").filter(|_| row.grants.iter().any(|g| g == "network")) {
            Some(p) => {
                let allowed = if p.any { Allowed::Any } else { Allowed::Hosts(p.hosts.clone()) };
                let id = row.id.clone();
                let told = move |a: witty_hostkit::egress::Asked| {
                    if let Some(why) = a.refused {
                        tracing::info!(
                            module = id,
                            host = a.host,
                            port = a.port,
                            why,
                            "a module was refused the network"
                        );
                    }
                };
                Some(Egress::start(allowed, told)?)
            }
            None => None,
        };
        let mut outboxes = BTreeMap::new();
        for s in &manifest.events.subscribe {
            let name = events::subscriber(&manifest, s);
            if !outboxes.contains_key(name) {
                let folder = self.0.events.join(&row.id);
                std::fs::create_dir_all(&folder)?;
                let o = Outbox::open(Some(&folder.join(format!("{name}.jsonl"))), Limits::default())?;
                outboxes.insert(name.to_owned(), o);
            }
        }
        let native = native::Native::open(
            &manifest,
            &dir,
            self.0.native.join(&row.id),
            data.clone(),
            row.grants.iter().any(|g| g == "native.run"),
        )?;
        let native = native.map(Arc::new);
        let platform = platform();
        let mut processes = BTreeMap::new();
        for (name, p) in &manifest.processes {
            let capabilities = granted(&manifest, name, &row.grants);
            let mut env = vec![];
            if capabilities.iter().any(|c| c == "data") {
                std::fs::create_dir_all(&data)?;
                env.push((witty_api::wire::env::DATA.to_owned(), data.to_string_lossy().into_owned()));
            }
            if let Some(e) = egress.as_ref().filter(|_| capabilities.iter().any(|c| c == "network")) {
                env.extend(e.env());
            }
            if let Some(n) = native.as_ref().filter(|_| capabilities.iter().any(|c| c == "native.run")) {
                env.push((witty_api::wire::env::NATIVE.to_owned(), n.dir().to_string_lossy().into_owned()));
            }
            let mut program = dir.join("bin").join(&platform).join(p.program(name));
            if cfg!(windows) {
                program.set_extension("exe");
            }
            let claims = Claims { module: row.id.clone(), process: name.clone(), person: None, capabilities };
            let signer = self.0.signer.clone();
            let (module, process) = (row.id.clone(), name.clone());
            let (module2, process2) = (module.clone(), process.clone());
            let waiting = outboxes.get(name).cloned();
            let inner = Arc::downgrade(&self.0);
            let c = Config {
                module: row.id.clone(),
                name: name.clone(),
                command: self.0.command.clone().unwrap_or_else(|| vec![program.to_string_lossy().into_owned()]),
                dir: dir.clone(),
                env,
                socket: socket::address(self.0.run.path(), &format!("{}-{name}", row.id)),
                host: self.0.host.clone(),
                always: p.run == "always",
                // A process that runs only with an optional permission never starts while it isn't granted.
                unless: Some(p.opt_in.clone()).filter(|w| !w.is_empty() && !row.grants.iter().any(|g| g == w)),
                policy: Policy::of(p),
                token: Arc::new(move || signer.mint(claims.clone(), token::PROCESS)),
                log: Arc::new(move |line: String| tracing::info!(module, process, "{line}")),
                changed: Arc::new(move |(state, why): (State, String)| {
                    tracing::info!(module = module2, process = process2, ?state, why, "a module's process changed");
                    // What waited for it to run can go now.
                    if let Some(o) = waiting.as_ref().filter(|_| state == State::Running) {
                        o.nudge();
                    }
                    if !matches!(state, State::Starting | State::Running)
                        && let Some(inner) = inner.upgrade()
                    {
                        inner.end_plays(&module2, &process2);
                        let crashed = matches!(state, State::Waiting | State::Disabled).then_some(why.as_str());
                        inner.end_activities(&module2, &process2, crashed);
                    }
                }),
            };
            processes.insert(name.clone(), Process::new(c));
        }
        processes.values().for_each(Process::start);
        let delivering = outboxes
            .iter()
            .map(|(name, o)| {
                tokio::spawn(events::deliver(Arc::downgrade(&self.0), row.id.clone(), name.clone(), o.clone()))
            })
            .collect();
        let running = Running {
            manifest,
            dir,
            routes,
            settings,
            processes,
            grants: row.grants.clone(),
            outboxes,
            native,
            sockets: Sockets::new(SocketLimits::default()),
            delivering,
            _egress: egress,
        };
        self.0.running.write().unwrap_or_else(PoisonError::into_inner).insert(row.id.clone(), Arc::new(running));
        self.0.bell.notify_one();
        Ok(())
    }

    /// Removes a module: it stops, and its package, its settings, everyone's own settings of it, its store and the
    /// events waiting for it go. Its data folder and the libraries it holds go too, unless `keep_data`.
    pub async fn remove(&self, id: &str, keep_data: bool) -> Result<(), Error> {
        self.get(id).await?;
        self.being_removed(id, !keep_data).await?;
        let before = self.0.running.write().unwrap_or_else(PoisonError::into_inner).remove(id);
        if let Some(r) = before {
            self.0.halt(id, &r).await;
        }
        self.0.signer.revoke(id);
        if !keep_data {
            self.drop_libraries(id).await?;
        }
        let row = id.to_owned();
        // The module's other rows go with it (ON DELETE CASCADE).
        self.0
            .db
            .write(move |tx| {
                tx.execute("DELETE FROM modules WHERE id = ?1", [row])?;
                Ok::<_, Error>(())
            })
            .await?;
        let mut gone = vec![self.0.root.join(id), self.0.events.join(id), self.0.native.join(id)];
        if !keep_data {
            gone.push(self.0.data.join(id));
        }
        for folder in gone {
            match std::fs::remove_dir_all(&folder) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
                _ => {}
            }
        }
        // Those that needed what it offered are held back now.
        self.settle().await?;
        Ok(())
    }

    /// Changes a module's settings for the server, as an administrator does, secrets among them. A null takes a value
    /// away, so its default applies again. The module hears which changed (`settings.changed`).
    pub async fn set_settings(&self, id: &str, values: BTreeMap<String, Value>) -> Result<(), Error> {
        let row = self.get(id).await?;
        let s = schema(&self.0.root.join(id).join(&row.version), &self.manifest(id, &row.version)?)?;
        self.0.set_settings(id, s.map(Arc::new), values).await.map_err(|f| match f {
            data::Failed::Db(e) => e,
            data::Failed::Said(p) => Error::Invalid(p.detail),
        })
    }

    /// Runs one of a module's jobs and waits for it. `report` hears how far the run has got, from 0 to 1, and what it
    /// is doing, as the module says (`jobProgress`).
    pub async fn run_job(
        &self,
        id: &str,
        job: &str,
        why: JobRunWhy,
        report: impl Fn(Option<f64>, Option<String>) + Send + Sync + 'static,
    ) -> Result<JobResult, Problem> {
        let off =
            || Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"));
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned().ok_or_else(off)?;
        let none = || Problem::new(404, "WM3007", "There is no such operation", format!("the job {job}"));
        let j = m.manifest.extends.jobs.iter().find(|j| j.id == job).ok_or_else(none)?;
        let process = if j.process.is_empty() { m.manifest.main().unwrap_or("main") } else { &j.process };
        let p = m.processes.get(process).ok_or_else(off)?;
        let within = witty_manifest::duration(&j.timeout).unwrap_or(JOB_TIME);
        let run = witty_api::module::JobRun {
            run: format!("{job}-{}", &witty_hostkit::secret()[..8]),
            why,
            deadline: Some(Timestamp::now() + within),
        };
        let held = Held(&self.0, run.run.clone());
        let r = Run { module: id.into(), report: Arc::new(report) };
        self.0.runs.lock().unwrap_or_else(PoisonError::into_inner).insert(run.run.clone(), r);
        let l = p.acquire().await?;
        let asked = asked(&self.0, id, &m, None, None, process, within);
        let c = witty_api::module::ModuleClient(l.client(&asked)?.0.within(within));
        let answer = c.run_job(job, &run).await;
        drop(held);
        answer
    }

    /// A client of the Host API as one of a module's processes, acting for `person` when there is one: for tests,
    /// which call the Host API as the module would.
    #[doc(hidden)]
    pub fn host_client(&self, id: &str, person: Option<Person>) -> Result<api::HostClient, Error> {
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
        let m = m.ok_or_else(|| Error::NotFound(id.into()))?;
        let process = m.manifest.main().unwrap_or("main").to_owned();
        let mut capabilities = granted(&m.manifest, &process, &m.grants);
        let kind = match &person {
            Some(p) => {
                capabilities.retain(|c| p.admin || !["library.write", "users.read"].contains(&c.as_str()));
                token::DELEGATED
            }
            None => token::PROCESS,
        };
        let claims = Claims { module: id.into(), process, person, capabilities };
        let headers =
            witty_api::rt::bearer(&self.0.signer.mint(claims, kind).0).map_err(|p| Error::Invalid(p.detail))?;
        Ok(api::HostClient(witty_api::Caller::new(witty_api::rt::Http::new(&self.0.host), headers)))
    }

    /// The same, with the person's token made for a request in their app session `session`, as a module's route
    /// gets: for tests.
    #[doc(hidden)]
    pub fn host_client_in(&self, id: &str, person: Person, session: i64) -> Result<api::HostClient, Error> {
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned();
        let m = m.ok_or_else(|| Error::NotFound(id.into()))?;
        let process = m.manifest.main().unwrap_or("main").to_owned();
        let asked = asked(&self.0, id, &m, Some(person), Some(session), &process, ROUTE_TIME);
        let token = asked.token.unwrap_or_default();
        let headers = witty_api::rt::bearer(&token).map_err(|p| Error::Invalid(p.detail))?;
        Ok(api::HostClient(witty_api::Caller::new(witty_api::rt::Http::new(&self.0.host), headers)))
    }

    /// Answers a request to one of a module's own routes, acting for `person` (nobody when `None`) in their app session
    /// `session`, which streams the module starts for them are bound to. The path is the route's own, as `/discs/7`,
    /// without `/api/v2/modules/<id>`.
    pub async fn request(
        &self,
        id: &str,
        person: Option<Person>,
        session: Option<i64>,
        r: Request<Body>,
    ) -> Result<Response<Body>, Problem> {
        let off =
            || Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"));
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned().ok_or_else(off)?;
        let none = || Problem::new(404, "WM3007", "There is no such operation", format!("{id} has no routes"));
        let routes = m.routes.as_ref().ok_or_else(none)?;
        let ticket = r.uri().query().into_iter().flat_map(|q| q.split('&')).find_map(|p| p.strip_prefix("ticket="));
        let given = ticket.and_then(|t| self.0.ticket(id, t, r.uri().path()));
        let op = routes.allow(r.method().as_str(), r.uri().path(), person.as_ref(), |_| given.is_some())?;
        let r = calls::limit(op, r)?;
        // A ticket made for a person acts for them, as they are now, when nobody signed in.
        let person = match (person, given.flatten()) {
            (None, Some(p)) => Some(self.0.server().await?.person(p.id).await?),
            (person, _) => person,
        };
        let name = match calls::process(op) {
            "" => m.manifest.main().unwrap_or("main"),
            named => named,
        };
        let p = m.processes.get(name).ok_or_else(off)?;
        let asked = asked(&self.0, id, &m, person, session, name, ROUTE_TIME);
        calls::forward(p.acquire().await?, &asked, r).await
    }
}

/// The length a `transcode` request asks for. The SDK's `TranscodeRequest` this server is built with has no `length`
/// yet, so it is read from the body on the way in and handed to the call with its token.
#[derive(Debug, Clone, Copy)]
struct Length(f64);

/// Reads `length` from the body of a `transcode` request.
async fn transcode_length(r: Request<Body>, next: Next) -> axum::response::Response {
    if r.method() != Method::POST || r.uri().path() != "/v1/transcode" {
        return next.run(r).await;
    }
    let (mut parts, body) = r.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, witty_api::rt::MAX_BODY).await else {
        return Problem::new(413, "WM3003", "The body is too large", "a JSON body is at most 8 MB").into_response();
    };
    let length = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v.get("length").and_then(Value::as_f64));
    if let Some(l) = length {
        parts.extensions.insert(Length(l));
    }
    next.run(Request::from_parts(parts, Body::from(bytes))).await
}

/// How long the host remembers which app session a person's token was made in: longer than such a token lasts.
const TOKEN_SESSION: Duration = Duration::from_secs(2 * 3600);

impl Inner {
    /// Remembers the app session a person's token was made in.
    fn issued(&self, token: &str, session: Option<i64>) {
        let Some(session) = session else { return };
        let mut all = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        all.retain(|_, (_, at)| at.elapsed() < TOKEN_SESSION);
        all.insert(token.to_owned(), (session, std::time::Instant::now()));
    }

    /// The app session a token was made in.
    fn session_of(&self, token: &str) -> Option<i64> {
        let all = self.tokens.lock().unwrap_or_else(PoisonError::into_inner);
        all.get(token).filter(|(_, at)| at.elapsed() < TOKEN_SESSION).map(|(s, _)| *s)
    }

    /// Stops a module that is going: its processes, and its transcode sessions.
    async fn halt(&self, id: &str, r: &Running) {
        r.stop().await;
        self.end_transcodes(id).await;
        self.forget_discs();
    }
}

impl Modules {
    /// Lets modules transcode, with FFmpeg and the HLS engine the library plays with. Given once.
    pub fn set_transcoding(&self, t: Transcoding) -> Result<(), Error> {
        self.0.transcoding.set(t).map_err(|_| Error::Invalid("transcoding was given already".into()))
    }

    /// Lets modules read the library, for `getItem` and for transcoding its items. Given once.
    pub fn set_library(&self, l: Arc<dyn Library>) -> Result<(), Error> {
        self.0.library.set(l).map_err(|_| Error::Invalid("the library was given already".into()))
    }

    /// Answers what modules ask about the server: its libraries, its people, and what and where it is. Given once.
    pub fn set_server(&self, s: Arc<dyn Server>) -> Result<(), Error> {
        self.0.server.set(s).map_err(|_| Error::Invalid("the server was given already".into()))
    }

    /// A file of a module's transcode session, `name` being the last part of the address `transcode` answered with
    /// ([`PLAYLIST`]) or what the playlist names, for `who`. A stream is served only to the app session of the person
    /// whose request made the module start it, or, when nobody's did, only to the host itself: anyone else is told it
    /// isn't there (404), so its id alone gives nothing away and lets nobody in.
    pub async fn transcode_file(&self, session: &str, name: &str, who: Watcher) -> Result<Served, Problem> {
        self.0.served(session, name, who).await
    }

    /// An app session ended (its person signed out, or it was revoked): the streams modules started for it end, and
    /// their addresses stop working, and what modules play for it ends too.
    pub async fn session_ended(&self, session: i64) {
        self.0.tokens.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, (s, _)| *s != session);
        self.0.end_plays_of(session);
        self.0.end_bound(session).await;
    }

    /// What a module's transcode session plays: for tests.
    #[doc(hidden)]
    pub fn transcode_spec(&self, session: &str) -> Option<wms_play::hls::Spec> {
        self.0.spec(session)
    }
}

/// What a call for someone, or for nobody, says to the module, with a token to act for them.
fn asked(
    inner: &Inner,
    id: &str,
    m: &Running,
    person: Option<Person>,
    session: Option<i64>,
    process: &str,
    within: Duration,
) -> Asked {
    let context = RequestContext {
        request: witty_hostkit::secret()[..12].to_owned(),
        person: person.clone(),
        deadline: Some(Timestamp::now() + within),
        locale: Some("en".into()),
        // The app's device comes with the app session's client info (RS5b).
        device: None,
    };
    let token = person.map(|p| {
        let mut capabilities = granted(&m.manifest, process, &m.grants);
        // What both the module and the person may do.
        capabilities.retain(|c| p.admin || !["library.write", "users.read"].contains(&c.as_str()));
        let claims = Claims { module: id.into(), process: process.into(), person: Some(p), capabilities };
        let token = inner.signer.mint(claims, token::DELEGATED).0;
        inner.issued(&token, session);
        token
    });
    Asked { context, token }
}

/// Takes a job run off the list when it ends, however it ends.
struct Held<'a>(&'a Inner, String);

impl Drop for Held<'_> {
    fn drop(&mut self) {
        self.0.runs.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.1);
    }
}

/// Reads a module's settings schema, when it has one.
fn schema(dir: &Path, m: &Manifest) -> Result<Option<data::Schema>, Error> {
    match m.settings.as_str() {
        "" => Ok(None),
        file => {
            let text = std::fs::read_to_string(dir.join(file))?;
            let v = serde_json::from_str(&text).map_err(|e| Error::Invalid(format!("{}'s settings: {e}", m.id)))?;
            Ok(Some(data::Schema(v)))
        }
    }
}

impl Running {
    fn main(&self) -> Option<&Process> {
        self.processes.get(self.manifest.main().unwrap_or("main"))
    }

    async fn stop(&self) {
        self.delivering.iter().for_each(JoinHandle::abort);
        for p in self.processes.values() {
            p.stop().await;
        }
    }
}

/// What the SDK found wrong, as one message.
fn said(found: Vec<witty_diag::Diagnostic>) -> Error {
    Error::Package(found.iter().map(ToString::to_string).collect::<Vec<_>>().join("; "))
}

/// What a process may do: what it asks for and was agreed to.
fn granted(m: &Manifest, process: &str, grants: &[String]) -> Vec<String> {
    m.capabilities(process).into_iter().filter(|c| grants.contains(c)).collect()
}
