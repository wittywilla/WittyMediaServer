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
//! Modules come from stores (`stores.rs`) or a file, and the manager (`manage.rs`) installs, updates and removes them.

mod fetch;
mod host;
mod manage;
mod stores;

use axum::{
    body::Body,
    http::{Request, Response, request::Parts},
};
use jiff::Timestamp;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, PoisonError, RwLock},
    time::{Duration, Instant},
};
use tokio::task::JoinHandle;
use witty_api::{Operation, Problem, host as api, module::RequestContext, socket};
use witty_hostkit::{
    egress::{Allowed, Egress},
    process::{Asked, Config, Policy, Process},
    routes::{self, Routes},
    token::{self, Claims, Signer},
};
use witty_manifest::Manifest;
use wms_db::Db;

pub use witty_api::Problem as ModuleProblem;
pub use witty_api::module::Person;
pub use witty_hostkit::process::State;

pub use manage::{
    Actor, Kind, Line, Managed, Offer, Offered, Pending, Plan, Refusal, Report, Risk, Run, Step, StepState, Upload,
    Wanted, Warning,
};
pub use stores::{NewStore, OFFICIAL, Preview, Store, fingerprint};

/// The area of the database this crate keeps its tables in.
pub const AREA: &str = "modules";
const STEPS: &[&str] =
    &[include_str!("../migrations/0001_modules.sql"), include_str!("../migrations/0002_manager.sql")];

/// The modules' area of the database.
pub fn area() -> wms_db::Area {
    wms_db::Area::new(AREA, STEPS)
}

/// The longest a route of a module may take to answer.
const ROUTE_TIME: Duration = Duration::from_secs(30);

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
    /// A store that can't be reached, or doesn't have what it lists.
    #[error("{0}")]
    Network(String),
    /// A version an administrator has to accept something about first.
    #[error("{}", .0.iter().map(|w| w.words.as_str()).collect::<Vec<_>>().join(" "))]
    Risky(Vec<Warning>),
    /// A module that needs others, which aren't here.
    #[error("{module} needs other modules: {needs}.")]
    Needs {
        /// The module.
        module: String,
        /// The others, and which versions.
        needs: String,
    },
    /// Libraries or other modules can't do without it.
    #[error("{0}")]
    Needed(String),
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
    /// The server's version, which packages say they run on.
    version: String,
    signer: Arc<Signer>,
    /// The Host API's socket.
    host: String,
    running: RwLock<BTreeMap<String, Arc<Running>>>,
    serving: std::sync::Mutex<Option<JoinHandle<()>>>,
    /// The folder the sockets are in, which goes with the modules.
    run: tempfile::TempDir,
    /// The program every process runs, in place of its package's, for tests.
    command: Option<Vec<String>>,
    /// Where each store's catalogue is kept: `<id>`.
    stores: PathBuf,
    /// Data kept for the versions before, when a newer one keeps it another way: `<id>/<version>`.
    before: PathBuf,
    fetcher: fetch::Fetcher,
    /// Held while what's installed is changed, so that it's one change at a time.
    changing: tokio::sync::Mutex<()>,
    /// When every store was last looked at.
    looked: tokio::sync::Mutex<Option<Instant>>,
    /// Packages sent, waiting for their sender to decide.
    held: std::sync::Mutex<Vec<manage::Held>>,
    /// When browsers said each module's page failed, administrators' apart.
    reports: std::sync::Mutex<HashMap<(String, bool), Vec<Instant>>>,
    /// Whether nothing waits before it's done again, for tests.
    eager: bool,
}

/// A module that is on.
struct Running {
    manifest: Manifest,
    routes: Option<Routes>,
    processes: BTreeMap<String, Process>,
    grants: Vec<String>,
    _egress: Option<Egress>,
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
        db.area(area()).await?;
        let (root, data) = (folder.join("modules"), folder.join("module-data"));
        std::fs::create_dir_all(&root)?;
        std::fs::create_dir_all(&data)?;
        // What an install that was cut off left behind.
        for entry in std::fs::read_dir(&root)?.flatten() {
            if entry.file_name().to_string_lossy().starts_with(".in-") {
                stores::gone(&entry.path())?;
            }
        }
        // Socket addresses must be short, and the system's folder for temporary files may not be.
        let base = if cfg!(unix) { PathBuf::from("/tmp") } else { std::env::temp_dir() };
        let run = tempfile::Builder::new().prefix("wms-").tempdir_in(base)?;
        let host = socket::address(run.path(), "host");
        let signer = Arc::new(Signer::default());
        let m = Modules(Arc::new(Inner {
            db,
            root,
            data,
            version: version.into(),
            signer: signer.clone(),
            host: host.clone(),
            running: RwLock::default(),
            serving: std::sync::Mutex::default(),
            run,
            eager: command.is_some(),
            command,
            stores: folder.join("module-stores"),
            before: folder.join("module-data-before"),
            fetcher: fetch::Fetcher::new(version)?,
            changing: tokio::sync::Mutex::default(),
            looked: tokio::sync::Mutex::default(),
            held: std::sync::Mutex::default(),
            reports: std::sync::Mutex::default(),
        }));
        m.keep_official_store().await?;
        let l = socket::Listener::bind(&host)?;
        let guard = move |op: &'static Operation, p: &Parts| signer.guard(op, p);
        let router = api::router(Arc::new(host::Api(Arc::downgrade(&m.0))), guard);
        let serving = tokio::spawn(async move {
            if let Err(error) = axum::serve(l, router).await {
                tracing::error!(%error, "the Host API stopped");
            }
        });
        *m.0.serving.lock().unwrap_or_else(PoisonError::into_inner) = Some(serving);
        for row in m.0.db.read(|c| rows(c, None)).await?.into_iter().filter(|r| r.enabled) {
            if m.has_to_move(&row).await {
                // A move that was cut off can take a while, and the server doesn't wait for it.
                let later = m.clone();
                tokio::spawn(async move {
                    let _one = later.0.changing.lock().await;
                    later.launch_or_say(&row).await;
                });
            } else {
                m.launch_or_say(&row).await;
            }
        }
        Ok(m)
    }

    /// Runs a module that is on when the server starts. One that can't run stays on, and says why in the log.
    async fn launch_or_say(&self, row: &Row) {
        let start = async {
            let now = self.manifest(&row.id, &row.version)?;
            if !self.runs_here(&now, &self.accepted(&row.id).await?) {
                return Err(Error::Invalid(format!("version {} isn't made for this server", row.version)));
            }
            self.launch(row).await
        };
        if let Err(error) = start.await {
            tracing::warn!(module = row.id, %error, "a module that is on couldn't start");
        }
    }

    /// Stops every module and the Host API.
    pub async fn stop(&self) {
        let all = std::mem::take(&mut *self.0.running.write().unwrap_or_else(PoisonError::into_inner));
        for r in all.into_values() {
            r.stop().await;
        }
        let serving = self.0.serving.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(s) = serving {
            s.abort();
        }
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
        let running = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(&r.id).cloned();
        let state = running.and_then(|m| m.main().map(|p| (p.state(), p.why())));
        Some(Installed {
            id: r.id,
            version: r.version,
            name: manifest.name.clone(),
            summary: manifest.summary.clone(),
            enabled: r.enabled,
            asks: asks(&manifest),
            grants: r.grants,
            state,
        })
    }

    fn manifest(&self, id: &str, version: &str) -> Result<Manifest, Error> {
        let file = self.0.root.join(id).join(version).join(witty_manifest::FILE);
        let text = std::fs::read_to_string(&file)?;
        witty_manifest::parse(&text).map_err(said)
    }

    /// Installs a package from a file. A new module is installed off: an administrator turns it on, agreeing to what
    /// it asks for. A newer version of one that is on runs at once, unless it asks for more than was agreed to.
    pub async fn install(&self, file: &Path, by: &Actor) -> Result<Installed, Error> {
        self.install_file(file, BTreeSet::new(), by).await
    }

    /// Turns a module on, agreeing to `grants`, or off. Every capability it can't do without has to be agreed to.
    pub async fn set(&self, id: &str, enabled: bool, grants: Vec<String>, by: &Actor) -> Result<Installed, Error> {
        let _one = self.0.changing.lock().await;
        self.set_now(id, enabled, grants, by).await
    }

    /// The same, once nothing else is being changed.
    async fn set_now(&self, id: &str, enabled: bool, grants: Vec<String>, by: &Actor) -> Result<Installed, Error> {
        let was = self.get(id).await?;
        let manifest = self.manifest(id, &was.version)?;
        if enabled {
            may_run(id, &was.asks, &grants)?;
            if !self.runs_here(&manifest, &self.accepted(id).await?) {
                let words = format!("{} {} isn't made for this server. Update it first.", was.name, was.version);
                return Err(Error::Invalid(words));
            }
        } else {
            only_asked(id, &was.asks, &grants)?;
            if was.enabled {
                self.not_needed(id).await?;
            }
        }
        let (row, saved) = (id.to_owned(), serde_json::to_string(&grants).unwrap_or_else(|_| "[]".into()));
        let (by, what, agreed) = (by.clone(), if enabled { "turned-on" } else { "turned-off" }, grants.join(", "));
        self.0
            .db
            .write(move |tx| {
                tx.execute(
                    "UPDATE modules SET enabled = ?2, grants = ?3 WHERE id = ?1",
                    rusqlite::params![row, enabled, saved],
                )?;
                manage::note(tx, &row, what, None, &by, Some(&agreed).filter(|a| !a.is_empty()).map(String::as_str))
            })
            .await?;
        // Tokens it had are no good now: what it may do changed.
        self.halt(id).await;
        if enabled {
            self.launch(&Row { id: id.into(), version: was.version, enabled, grants }).await?;
        }
        self.get(id).await
    }

    /// Makes everything a module that is on runs with, without starting it.
    fn build(&self, row: &Row) -> Result<Running, Error> {
        let dir = self.0.root.join(&row.id).join(&row.version);
        let manifest = self.manifest(&row.id, &row.version)?;
        if self.0.running.read().unwrap_or_else(PoisonError::into_inner).contains_key(&row.id) {
            return Err(Error::Invalid(format!("{} runs already", row.id)));
        }
        let routes = match manifest.routes.as_str() {
            "" => None,
            file => {
                let text = std::fs::read_to_string(dir.join(file))?;
                let doc =
                    witty_doc::Doc::load(&text).map_err(|e| Error::Invalid(format!("{}'s routes: {e}", row.id)))?;
                Some(Routes::new(doc))
            }
        };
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
            let mut program = dir.join("bin").join(&platform).join(p.program(name));
            if cfg!(windows) {
                program.set_extension("exe");
            }
            let claims = Claims { module: row.id.clone(), process: name.clone(), person: None, capabilities };
            let signer = self.0.signer.clone();
            let (module, process) = (row.id.clone(), name.clone());
            let (module2, process2, version) = (module.clone(), process.clone(), row.version.clone());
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
                    if state == State::Disabled {
                        Modules::gave_up(&inner, module2.clone(), version.clone(), why);
                    }
                }),
            };
            processes.insert(name.clone(), Process::new(c));
        }
        Ok(Running { manifest, routes, processes, grants: row.grants.clone(), _egress: egress })
    }

    /// Starts what was built, and lets others reach it.
    fn go(&self, row: &Row, now: Running) {
        now.processes.values().for_each(Process::start);
        self.0.running.write().unwrap_or_else(PoisonError::into_inner).insert(row.id.clone(), Arc::new(now));
    }

    /// Answers a request to one of a module's own routes, acting for `person` (nobody when `None`). The path is the
    /// route's own, as `/discs/7`, without `/api/v2/modules/<id>`.
    pub async fn request(&self, id: &str, person: Option<Person>, r: Request<Body>) -> Result<Response<Body>, Problem> {
        let off =
            || Problem::new(404, "WM5004", "The module is off", format!("{id} isn't installed, or is turned off"));
        let m = self.0.running.read().unwrap_or_else(PoisonError::into_inner).get(id).cloned().ok_or_else(off)?;
        let none = || Problem::new(404, "WM3007", "There is no such operation", format!("{id} has no routes"));
        let routes = m.routes.as_ref().ok_or_else(none)?;
        let ticket = r.uri().query().into_iter().flat_map(|q| q.split('&')).find_map(|p| p.strip_prefix("ticket="));
        let good = |op: &witty_doc::Op| {
            let claims = ticket.and_then(|t| self.0.signer.verify(t).ok());
            claims.is_some_and(|c| c.module == id && c.capabilities == [format!("ticket:{}", op.id)])
        };
        routes.allow(r.method().as_str(), r.uri().path(), person.as_ref(), good)?;
        let main = m.manifest.main().unwrap_or("main").to_owned();
        let p = m.processes.get(&main).ok_or_else(off)?;
        let asked = self.asked(id, &m, person, &main);
        routes::forward(p.acquire().await?, &asked, r).await
    }

    /// What a call for someone says to the module, with a token to act for them.
    fn asked(&self, id: &str, m: &Running, person: Option<Person>, process: &str) -> Asked {
        let context = RequestContext {
            request: witty_hostkit::secret()[..12].to_owned(),
            person: person.clone(),
            deadline: Some(Timestamp::now() + ROUTE_TIME),
            locale: Some("en".into()),
            // The app's device comes with the app session's client info (RS5b).
            device: None,
        };
        let token = person.map(|p| {
            let mut capabilities = granted(&m.manifest, process, &m.grants);
            // What both the module and the person may do.
            capabilities.retain(|c| p.admin || !["library.write", "users.read"].contains(&c.as_str()));
            let claims = Claims { module: id.into(), process: process.into(), person: Some(p), capabilities };
            self.0.signer.mint(claims, token::DELEGATED).0
        });
        Asked { context, token }
    }
}

impl Running {
    fn main(&self) -> Option<&Process> {
        self.processes.get(self.manifest.main().unwrap_or("main"))
    }

    async fn stop(&self) {
        for p in self.processes.values() {
            p.stop().await;
        }
    }
}

/// What a capability lets a module do, in plain words.
pub fn means(capability: &str) -> String {
    let known = witty_schemas::capabilities().iter().find(|c| c.name == capability);
    known.map(|c| c.summary.clone()).unwrap_or_default()
}

/// What a manifest asks for.
fn asks(m: &Manifest) -> Vec<Ask> {
    let ask = |p: &witty_manifest::Permission| Ask {
        capability: p.capability.clone(),
        why: p.why.clone(),
        optional: p.optional,
    };
    m.permissions.iter().map(ask).collect()
}

/// Fails when something was agreed to that a module doesn't ask for.
fn only_asked(id: &str, asks: &[Ask], grants: &[String]) -> Result<(), Error> {
    match grants.iter().find(|g| !asks.iter().any(|a| &a.capability == *g)) {
        Some(g) => Err(Error::Invalid(format!("{id} doesn't ask for {g}"))),
        None => Ok(()),
    }
}

/// Fails unless everything a module can't do without was agreed to, and nothing else than it asks for.
fn may_run(id: &str, asks: &[Ask], grants: &[String]) -> Result<(), Error> {
    only_asked(id, asks, grants)?;
    match asks.iter().find(|a| !a.optional && !grants.contains(&a.capability)) {
        Some(a) => Err(Error::Invalid(format!("{id} can't run without {}", a.capability))),
        None => Ok(()),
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
