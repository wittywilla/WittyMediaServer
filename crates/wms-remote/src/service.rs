// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The running side of remote access: the owner's saved choices, the encrypted port, the router's forwarding, the
//! outside test, and how it all stands. The HTTP layer holds one [`Service`] and turns its answers into routes.
//!
//! Nothing runs until the owner turns something on: with remote access off, [`Service::start`] reads one row and opens
//! nothing, and nothing wakes up afterwards.

use std::{
    net::SocketAddr,
    path::Path,
    sync::{Arc, Mutex, PoisonError, RwLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use wms_db::{Db, rusqlite::OptionalExtension};

use crate::{
    certs::now_unix,
    connlimit::ConnLimit,
    https::{Accepted, Handler, Https, HttpsError, HttpsStatus},
    ifaces::{self, VpnAddr},
    portmap::{self, Holder, HolderStatus, Options, Probe, Proto, Want},
    settings::{NetState, RemoteConfig, RemoteSettings, SettingsError},
    words::{self, Facts, Standing, Way, WayState},
};

/// This crate's database area, for `Db::steps(AREA, STEPS)` as the server starts.
pub const AREA: &str = "remote";

/// This crate's database steps.
pub const STEPS: &[&str] = &[include_str!("../migrations/0001_start.sql")];

/// How long an outside test's address works.
pub const TEST_LASTS: Duration = Duration::from_secs(15 * 60);

/// How long a passed outside test still says the way in works.
const PROOF_LASTS: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// How long the router gets to answer a look.
const ROUTER_LOOK: Duration = Duration::from_secs(10);

/// How a router is looked for. Tests give their own, so that nothing leaves the machine.
pub type Finder = Arc<dyn Fn() -> std::pin::Pin<Box<dyn std::future::Future<Output = Probe> + Send>> + Send + Sync>;

/// How this machine's VPN addresses are found. Tests give their own, so that what they see doesn't depend on the
/// machine they run on.
pub type VpnFinder = Arc<dyn Fn() -> Vec<VpnAddr> + Send + Sync>;

const SETTINGS: &str = "settings";
const LAST_PROOF: &str = "last_proof";

/// Why something about remote access could not be done. The words say what to change.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The database refused something.
    #[error("the database: {0}")]
    Db(#[from] wms_db::Error),
    /// SQLite refused something.
    #[error("the database: {0}")]
    Sqlite(#[from] wms_db::rusqlite::Error),
    /// The choices can't be used as they are.
    #[error(transparent)]
    Settings(#[from] SettingsError),
    /// There is nothing to test yet.
    #[error("there's no outside address to test yet")]
    NoAddress,
    /// A certificate was asked for without Let's Encrypt being on.
    #[error("turn on HTTPS with Let's Encrypt first")]
    NotAcme,
    /// A random number could not be had.
    #[error("the system gave no random numbers: {0}")]
    Random(String),
    /// The encrypted port could not do what was asked.
    #[error("{0}")]
    Https(String),
}

/// One request that reached the outside test's address, or that it tried to prove.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hit {
    /// When, in Unix seconds.
    pub at: i64,
    /// `machine`, `home`, `vpn` or `internet`.
    pub place: String,
    /// `http` or `https`.
    pub via: String,
    /// The address it came from.
    pub ip: String,
    /// It really came from outside the house.
    pub proof: bool,
}

/// An outside test that is waiting for a visit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestView {
    /// The address to visit.
    pub url: String,
    /// When it stops working, in Unix seconds.
    pub expires_at: i64,
    /// The visit, if there has been one.
    pub hit: Option<Hit>,
}

/// What a visit to the outside test's address found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reached {
    /// No such test, or it ran out: the address looks like any other missing page.
    Unknown,
    /// The server asking itself, as the checklist does.
    SelfCheck,
    /// A visit from outside the house: it works.
    Away,
    /// A visit from the house: it answered, and proves nothing yet.
    Home,
}

/// One way in, as the status found it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteKind {
    /// The home network.
    Home,
    /// A VPN.
    Vpn,
    /// The internet, over HTTPS.
    Https,
    /// The internet, without encryption.
    Plain,
    /// The owner's reverse proxy.
    Proxy,
}

/// One way in and how it stands.
#[derive(Debug, Clone)]
pub struct Route {
    /// What sort of way.
    pub kind: RouteKind,
    /// In plain words.
    pub label: String,
    /// How it stands.
    pub state: WayState,
    /// Where to connect.
    pub urls: Vec<String>,
    /// What is wrong, or what to know.
    pub detail: String,
}

/// Something the owner should know.
#[derive(Debug, Clone)]
pub struct Notice {
    /// A warning, or only worth knowing.
    pub warn: bool,
    /// The words.
    pub text: String,
}

/// How a step of the checklist went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    /// Fine.
    Ok,
    /// Possibly fine, or can't be told from here.
    Warn,
    /// Wrong.
    Fail,
}

/// One step of the checklist.
#[derive(Debug, Clone)]
pub struct Step {
    /// What was looked at.
    pub name: String,
    /// How it went.
    pub state: StepState,
    /// What was found, in words fit to show.
    pub detail: String,
}

/// The saved choices were put to use, or not.
#[derive(Debug, Clone)]
pub struct Saved {
    /// The choices before.
    pub before: RemoteSettings,
    /// Why they couldn't all be put to use, when they couldn't. They are saved all the same.
    pub error: String,
}

/// Everything about how remote access stands.
#[derive(Debug, Clone)]
pub struct Status {
    /// The saved choices.
    pub settings: RemoteSettings,
    /// A start-up key turns remote access on and outranks the choices.
    pub forced: bool,
    /// The words every surface shows.
    pub standing: Standing,
    /// Where the server is reached from outside, as far as known.
    pub public_url: String,
    /// The ways in.
    pub routes: Vec<Route>,
    /// What the owner should know.
    pub notices: Vec<Notice>,
    /// The VPNs found on this computer.
    pub vpns: Vec<VpnAddr>,
    /// The encrypted port.
    pub https: HttpsStatus,
    /// The router's forwarding.
    pub mapping: HolderStatus,
    /// The last look at the router.
    pub router: Option<Probe>,
    /// The outside test, while it lasts.
    pub test: Option<TestView>,
    /// The last outside test that passed.
    pub last_proof: Option<Hit>,
    /// What an outside test can try.
    pub addresses: Vec<String>,
    /// The port the server answers on at home.
    pub home_port: String,
}

#[derive(Default)]
struct Reach {
    nonce: String,
    url: String,
    created: Option<Instant>,
    created_at: i64,
    hit: Option<Hit>,
    /// The server asking itself (never counts as proof).
    own: String,
}

impl Reach {
    fn live(&self) -> bool {
        !self.nonce.is_empty() && self.created.is_some_and(|c| c.elapsed() <= TEST_LASTS)
    }

    fn view(&self) -> Option<TestView> {
        self.live().then(|| TestView {
            url: self.url.clone(),
            expires_at: self.created_at + i64::try_from(TEST_LASTS.as_secs()).unwrap_or(0),
            hit: self.hit.clone(),
        })
    }
}

struct Inner {
    db: Db,
    listen: SocketAddr,
    start: RemoteConfig,
    https: Https,
    /// The limits on open connections, shared by the home port and the encrypted one.
    conns: ConnLimit,
    holder: Holder,
    /// What the encrypted port hands its connections to; the HTTP layer sets it once its router exists.
    handler: Arc<RwLock<Option<Handler>>>,
    state: RwLock<Arc<NetState>>,
    held: Mutex<Vec<Want>>,
    applying: tokio::sync::Mutex<()>,
    router: Mutex<Option<Probe>>,
    finder: Mutex<Option<Finder>>,
    vpn_finder: Mutex<Option<VpnFinder>>,
    reach: Mutex<Reach>,
}

/// Remote access as the server runs it. Cloning it is cheap.
#[derive(Clone)]
pub struct Service {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Service {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Service").field("listen", &self.inner.listen).finish_non_exhaustive()
    }
}

fn locked<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Service {
    /// Prepares remote access for a server that answers on `listen`, keeping certificates under `data_dir`. Nothing
    /// is read or opened until [`Service::start`].
    pub fn new(db: Db, data_dir: &Path, listen: SocketAddr, start: RemoteConfig) -> Service {
        let handler: Arc<RwLock<Option<Handler>>> = Arc::new(RwLock::new(None));
        let given = handler.clone();
        let hand_on: Handler = Arc::new(move |accepted: Accepted| {
            let current = given.read().unwrap_or_else(PoisonError::into_inner).clone();
            if let Some(handler) = current {
                handler(accepted);
            }
        });
        let options = Options { ipv6: true, ..Options::default() };
        let state = Arc::new(NetState::build(RemoteSettings::default(), &start));
        let conns = ConnLimit::with_total(crate::connlimit::DEFAULT_TOTAL);
        conns.set_policy(Arc::new(state.policy.clone()));
        Service {
            inner: Arc::new(Inner {
                db,
                listen,
                start,
                https: Https::new(hand_on, data_dir).with_connections(conns.clone()),
                conns,
                holder: Holder::new(options),
                handler,
                state: RwLock::new(state),
                held: Mutex::new(Vec::new()),
                applying: tokio::sync::Mutex::new(()),
                router: Mutex::new(None),
                finder: Mutex::new(None),
                vpn_finder: Mutex::new(None),
                reach: Mutex::new(Reach::default()),
            }),
        }
    }

    /// Says what to do with a connection the encrypted port has accepted. The HTTP layer calls this once.
    pub fn set_handler(&self, handler: Handler) {
        *self.inner.handler.write().unwrap_or_else(PoisonError::into_inner) = Some(handler);
    }

    /// The limits on open connections. The home port counts its connections here too, and the server sets the total
    /// from its Max connections setting; the owner's trusted proxies and home networks come from the saved choices.
    pub fn connections(&self) -> &ConnLimit {
        &self.inner.conns
    }

    /// Looks for the router in another way than the usual one: asking the network. For tests.
    pub fn set_router_finder(&self, finder: Finder) {
        *locked(&self.inner.finder) = Some(finder);
    }

    /// Finds VPN addresses in another way than the usual one: looking at the network cards. For tests.
    pub fn set_vpn_finder(&self, finder: VpnFinder) {
        *locked(&self.inner.vpn_finder) = Some(finder);
    }

    /// Reads the saved choices and puts them to use. With remote access off this opens nothing.
    pub async fn start(&self) -> Result<(), Error> {
        self.inner.db.steps(AREA, STEPS).await?;
        let _applying = self.inner.applying.lock().await;
        let saved = self.get(SETTINGS).await?;
        let settings = RemoteSettings::load(saved.as_deref());
        let error = self.apply(settings).await;
        if !error.is_empty() {
            tracing::warn!(target: "remote", %error, "could not set up remote access");
        }
        Ok(())
    }

    /// Closes the encrypted port and takes back what the router was asked for.
    pub async fn stop(&self) {
        self.inner.holder.stop().await;
        locked(&self.inner.held).clear();
        self.inner.https.shutdown().await;
    }

    /// What requests read: who is trusted, what counts as home, and the limits from away.
    pub fn state(&self) -> Arc<NetState> {
        self.inner.state.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The owner's saved choices.
    pub fn settings(&self) -> RemoteSettings {
        self.state().cfg.clone()
    }

    async fn get(&self, key: &'static str) -> Result<Option<String>, Error> {
        self.inner
            .db
            .read(move |c| -> Result<Option<String>, Error> {
                Ok(c.query_row("SELECT value FROM remote_state WHERE key = ?1", [key], |r| r.get(0)).optional()?)
            })
            .await
    }

    async fn put(&self, key: &'static str, value: String) -> Result<(), Error> {
        self.inner
            .db
            .write(move |tx| -> Result<(), Error> {
                if value.is_empty() {
                    tx.execute("DELETE FROM remote_state WHERE key = ?1", [key])?;
                } else {
                    tx.execute(
                        "INSERT INTO remote_state (key, value) VALUES (?1, ?2) \
                         ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                        wms_db::rusqlite::params![key, value],
                    )?;
                }
                Ok(())
            })
            .await
    }

    /// Checks `settings`, keeps them, and puts them to use. Choices that can't be put to use (a certificate that
    /// doesn't fit its key, a port that is taken) are kept all the same, and [`Saved::error`] says why.
    pub async fn save(&self, mut settings: RemoteSettings) -> Result<Saved, Error> {
        settings.validate(&self.inner.listen.to_string())?;
        let _applying = self.inner.applying.lock().await;
        let before = self.settings();
        self.put(SETTINGS, settings.to_json()).await?;
        // The outside test proved the old way in, not this one.
        if settings.method != before.method || (before.enabled && !settings.enabled) {
            self.put(LAST_PROOF, String::new()).await?;
        }
        let error = self.apply(settings).await;
        Ok(Saved { before, error })
    }

    /// Makes what is running match `settings`. What could not start is reported; the rest is still applied.
    async fn apply(&self, settings: RemoteSettings) -> String {
        let state = Arc::new(NetState::build(settings, &self.inner.start));
        *self.inner.state.write().unwrap_or_else(PoisonError::into_inner) = state.clone();
        self.inner.conns.set_policy(Arc::new(state.policy.clone()));
        let host =
            if self.inner.listen.ip().is_unspecified() { String::new() } else { self.inner.listen.ip().to_string() };
        let error = match self.inner.https.apply(state.https_config(&host)).await {
            Ok(()) => String::new(),
            Err(e) => e.to_string(),
        };
        let running = self.inner.https.running().await;
        let wants: Vec<Want> = match state.wants_port_mapping() {
            // The holder asks for the same port outside as inside.
            Some((_, internal)) if running => vec![Want { proto: Proto::Tcp, port: internal }],
            _ => Vec::new(),
        };
        let changed = {
            let mut held = locked(&self.inner.held);
            let changed = *held != wants;
            if changed {
                held.clone_from(&wants);
            }
            changed
        };
        if changed {
            self.inner.holder.start(wants).await;
        }
        error
    }

    /// Asks Let's Encrypt for the certificate now. It goes on in the background; the status follows it.
    pub async fn obtain(&self) -> Result<(), Error> {
        if self.state().cfg.https_mode != "acme" || !self.inner.https.running().await {
            return Err(Error::NotAcme);
        }
        self.inner.https.obtain().await.map_err(|e| match e {
            HttpsError::NotAcme => Error::NotAcme,
            other => Error::Https(other.to_string()),
        })
    }

    /// Looks for a router that can forward the port, and keeps what it found for the status. Takes ten seconds at
    /// most; nothing on the router changes.
    pub async fn look_for_router(&self) -> Probe {
        let finder = locked(&self.inner.finder).clone();
        let look = async move {
            match finder {
                Some(find) => find().await,
                None => portmap::look().await,
            }
        };
        let found = match tokio::time::timeout(ROUTER_LOOK, look).await {
            Ok(found) => found,
            Err(_) => Probe { error: "the router didn't answer in time".into(), at: now_unix(), ..Probe::default() },
        };
        *locked(&self.inner.router) = Some(found.clone());
        found
    }

    /// The last outside test that passed.
    pub async fn last_proof(&self) -> Option<Hit> {
        let raw = self.get(LAST_PROOF).await.ok().flatten()?;
        serde_json::from_str(&raw).ok()
    }

    /// The router's outside address, when it has told us.
    fn known_outside_ip(&self) -> String {
        let held = self.inner.holder.status().external_ip;
        if !held.is_empty() {
            return held;
        }
        locked(&self.inner.router).as_ref().map(|p| p.external_ip.clone()).unwrap_or_default()
    }

    fn local_only(&self) -> bool {
        self.inner.listen.ip().is_loopback()
    }

    /// The server's addresses on the home network.
    fn home_urls(&self) -> Vec<String> {
        if self.local_only() {
            return Vec::new();
        }
        let port = self.inner.listen.port();
        ifaces::private_ipv4s().into_iter().map(|a| format!("http://{a}:{port}")).collect()
    }

    /// How remote access stands, with everything the settings page shows.
    pub async fn status(&self) -> Status {
        let state = self.state();
        let cfg = state.cfg.clone();
        let https = self.inner.https.status().await;
        let mapping = self.inner.holder.status();
        let router = locked(&self.inner.router).clone();
        let test = locked(&self.inner.reach).view();
        let last_proof = self.last_proof().await;
        let finder = locked(&self.inner.vpn_finder).clone();
        let vpns = finder.map_or_else(|| ifaces::find_vpns(&ifaces::interfaces()), |find| find());
        let local_only = self.local_only();
        let port = self.inner.listen.port();
        let proven = |place: &str| last_proof.as_ref().is_some_and(|p| p.place == place);
        let mut addresses = Vec::new();
        let mut routes = vec![Route {
            kind: RouteKind::Home,
            label: "Home network".into(),
            state: WayState::Ok,
            urls: self.home_urls(),
            detail: String::new(),
        }];
        if state.on {
            for vpn in &vpns {
                let url = format!("http://{}", socket(&vpn.ip, port));
                let mut route = Route {
                    kind: RouteKind::Vpn,
                    label: vpn.kind.clone(),
                    state: if proven("vpn") { WayState::Ok } else { WayState::Waiting },
                    urls: vec![url.clone()],
                    detail: format!("Encrypted by {}. Only your own signed-in devices can use this address.", vpn.kind),
                };
                if local_only {
                    route.state = WayState::Problem;
                    route.detail = "The server only listens on this computer, so devices on your VPN can't reach it. Start it without a listen limit.".into();
                } else {
                    // An address nothing can connect to isn't offered.
                    addresses.push(url);
                }
                routes.push(route);
            }
            if !state.public_url.is_empty() || cfg.https_mode != "off" {
                let mut route = Route {
                    kind: RouteKind::Https,
                    label: "The internet, over HTTPS".into(),
                    state: WayState::Waiting,
                    urls: Vec::new(),
                    detail: String::new(),
                };
                if !state.public_url.is_empty() {
                    route.urls.push(state.public_url.clone());
                    addresses.push(state.public_url.clone());
                }
                let (problem, detail) = if cfg.https_mode != "off" && !https.running {
                    let mut d = "The HTTPS port isn't open.".to_string();
                    if !https.error.is_empty() {
                        d.push(' ');
                        d.push_str(&https.error);
                    }
                    (true, d)
                } else if mapping.on && mapping.shared {
                    (true, "Your router's outside address is shared with others, so nothing from the internet can reach it. Use a VPN instead, or ask your internet provider for a public address.".to_string())
                } else if mapping.on && !mapping.usable() && !mapping.error.is_empty() {
                    (true, format!("The router didn't open the port: {}", mapping.error))
                } else if https.running && !https.error.is_empty() {
                    (true, format!("The certificate isn't ready: {}", https.error))
                } else {
                    (false, String::new())
                };
                if problem {
                    route.state = WayState::Problem;
                    route.detail = detail;
                } else if proven("internet") {
                    route.state = WayState::Ok;
                }
                routes.push(route);
            }
            if cfg.allow_plain_away {
                let mut route = Route {
                    kind: RouteKind::Plain,
                    label: "The internet, unencrypted".into(),
                    state: WayState::Waiting,
                    urls: Vec::new(),
                    detail: "Not encrypted: anyone between a device and this server can read or change passwords, sign-ins and what you watch.".into(),
                };
                let outside = self.known_outside_ip();
                if !outside.is_empty() && !local_only {
                    let url = format!("http://{}", socket(&outside, port));
                    route.urls.push(url.clone());
                    addresses.push(url);
                }
                if last_proof.as_ref().is_some_and(|p| p.place == "internet" && p.via == "http") {
                    route.state = WayState::Ok;
                }
                if local_only && state.policy.trusted.is_empty() {
                    route.state = WayState::Problem;
                    route.detail = "The server only listens on this computer, so nothing from the internet can reach it. Start it without a listen limit.".into();
                }
                routes.push(route);
            }
            if !state.policy.trusted.is_empty() {
                routes.push(Route {
                    kind: RouteKind::Proxy,
                    label: "Your reverse proxy".into(),
                    state: WayState::Waiting,
                    urls: Vec::new(),
                    detail: "Forwarded addresses are believed only from the proxies you listed.".into(),
                });
            }
        }
        let now = SystemTime::now();
        let proof = last_proof.as_ref().and_then(|p| {
            let at = UNIX_EPOCH + Duration::from_secs(u64::try_from(p.at).ok()?);
            now.duration_since(at).ok().filter(|age| *age < PROOF_LASTS).map(|_| at)
        });
        let ways = routes
            .iter()
            .skip(1)
            .map(|r| Way {
                kind: match r.kind {
                    RouteKind::Home => "home",
                    RouteKind::Vpn => "vpn",
                    RouteKind::Https => "https",
                    RouteKind::Plain => "plain",
                    RouteKind::Proxy => "proxy",
                }
                .into(),
                label: r.label.clone(),
                url: r.urls.first().cloned().unwrap_or_else(|| {
                    if r.kind == RouteKind::Proxy { state.public_url.clone() } else { String::new() }
                }),
                state: r.state,
                detail: r.detail.clone(),
                last_seen: None,
            })
            .collect();
        let standing =
            words::describe(&Facts { on: state.on, local_only, plain_away: cfg.allow_plain_away, ways, proof, now });
        let mut notices = Vec::new();
        if local_only && state.on && state.policy.trusted.is_empty() {
            notices.push(Notice {
                warn: true,
                text: "The server is set to listen on this computer only (the listen setting), so nothing from outside can reach it.".into(),
            });
        }
        if state.on
            && https.running
            && let Some(cert) = &https.cert
        {
            if cfg.https_mode == "cert" && cert.days_left < 14 {
                notices.push(Notice {
                    warn: true,
                    text: format!("Your HTTPS certificate ends in {} days. Renew it, and the server picks up the new files by itself.", cert.days_left),
                });
            } else if cfg.https_mode == "acme" && cert.days_left < 7 {
                notices.push(Notice {
                    warn: true,
                    text: format!("The Let's Encrypt certificate ends in {} days and has not been renewed. Check that port {} still reaches this computer.", cert.days_left, cfg.external_port),
                });
            }
            if cert.self_signed {
                notices.push(Notice {
                    warn: false,
                    text: "Your certificate is self-signed, so browsers will warn everyone who visits.".into(),
                });
            }
        }
        Status {
            forced: state.forced,
            settings: cfg,
            standing,
            public_url: state.public_url.clone(),
            routes,
            notices,
            vpns,
            https,
            mapping,
            router,
            test,
            last_proof,
            addresses,
            home_port: port.to_string(),
        }
    }

    /// Starts an outside test of one of the status's addresses. A test already going is replaced.
    pub async fn start_test(&self, address: &str) -> Result<TestView, Error> {
        let address = address.trim();
        if !self.status().await.addresses.iter().any(|a| a == address) {
            return Err(Error::NoAddress);
        }
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|e| Error::Random(e.to_string()))?;
        let nonce = hex(&bytes);
        let mut reach = locked(&self.inner.reach);
        reach.url = format!("{}/api/v2/reach/{nonce}", address.trim_end_matches('/'));
        reach.nonce = nonce;
        reach.created = Some(Instant::now());
        reach.created_at = now_unix();
        reach.hit = None;
        Ok(reach.view().unwrap_or(TestView { url: String::new(), expires_at: 0, hit: None }))
    }

    /// Notes a visit to the outside test's address, and says what it found. `place` is where the request came from
    /// (`machine`, `home`, `vpn` or `internet`).
    pub async fn reached(&self, nonce: &str, place: &str, via: &str, ip: &str) -> Reached {
        if nonce.is_empty() {
            return Reached::Unknown;
        }
        let hit = {
            let mut reach = locked(&self.inner.reach);
            if nonce == reach.own {
                return Reached::SelfCheck;
            }
            if !(reach.live() && nonce == reach.nonce) {
                return Reached::Unknown;
            }
            let hit = Hit {
                at: now_unix(),
                place: place.into(),
                via: via.into(),
                ip: ip.into(),
                proof: !matches!(place, "machine" | "home"),
            };
            // A later test from home doesn't undo one from outside.
            if reach.hit.as_ref().is_none_or(|h| !h.proof || hit.proof) {
                reach.hit = Some(hit.clone());
            }
            hit
        };
        if !hit.proof {
            return Reached::Home;
        }
        match serde_json::to_string(&hit) {
            Ok(raw) => {
                if let Err(error) = self.put(LAST_PROOF, raw).await {
                    tracing::warn!(target: "remote", %error, "could not save the outside test");
                }
            }
            Err(error) => tracing::warn!(target: "remote", %error, "could not save the outside test"),
        }
        Reached::Away
    }

    /// The checklist, from inside the house: does the name lead to this home, is the port open on this computer, and
    /// does the address answer when the server asks it itself. Only the name server the computer already uses is
    /// asked. A router that won't loop this back to its own network proves nothing, so that is never a failure.
    pub async fn check(&self) -> Vec<Step> {
        let state = self.state();
        let mut steps = Vec::new();
        let mut add = |name: &str, state: StepState, detail: String| {
            steps.push(Step { name: name.into(), state, detail });
        };
        let base = state.public_url.clone();
        if base.is_empty() {
            add(
                "Outside address",
                StepState::Fail,
                "There is no outside address yet. Enter your domain name above first.".into(),
            );
            return steps;
        }
        let Some(host) =
            base.parse::<http::Uri>().ok().and_then(|u| u.host().map(|h| h.trim_matches(['[', ']']).to_string()))
        else {
            add("Outside address", StepState::Fail, "The outside address can't be read.".into());
            return steps;
        };
        let ips: Vec<std::net::IpAddr> = match host.parse::<std::net::IpAddr>() {
            Ok(ip) => vec![ip],
            Err(_) => {
                match tokio::time::timeout(Duration::from_secs(15), tokio::net::lookup_host((host.as_str(), 0))).await {
                    Ok(Ok(found)) => {
                        let mut list: Vec<std::net::IpAddr> = found.map(|a| crate::net::clean(a.ip())).collect();
                        list.dedup();
                        list
                    }
                    _ => Vec::new(),
                }
            }
        };
        if ips.is_empty() {
            add(
                "Domain name",
                StepState::Fail,
                format!(
                    "“{host}” doesn't lead anywhere yet. Check the name at your domain or dynamic DNS provider; changes can take a while to spread."
                ),
            );
        } else {
            let router = self.known_outside_ip();
            let list: Vec<String> = ips.iter().map(ToString::to_string).collect();
            let joined = list.join(", ");
            let private = ips.iter().any(|a| crate::net::is_private(*a) || a.is_loopback());
            let matches = !router.is_empty() && list.contains(&router);
            if private {
                add(
                    "Domain name",
                    StepState::Fail,
                    format!(
                        "{host} points to an address inside a home network ({joined}). It should point to your router's outside address."
                    ),
                );
            } else if !router.is_empty() && !matches {
                add(
                    "Domain name",
                    StepState::Warn,
                    format!(
                        "{host} points to {joined}, but your router says its outside address is {router}. If you use a reverse proxy elsewhere that's fine; otherwise update the name."
                    ),
                );
            } else if !router.is_empty() {
                add("Domain name", StepState::Ok, format!("{host} points to your router's outside address, {router}."));
            } else {
                add("Domain name", StepState::Ok, format!("{host} points to {joined}."));
            }
        }
        if state.cfg.https_mode != "off" {
            match self.inner.https.addr().await {
                Some(a) => add("HTTPS port", StepState::Ok, format!("Port {} is open on this computer.", a.port())),
                None => {
                    let error = self.inner.https.status().await.error;
                    add(
                        "HTTPS port",
                        StepState::Fail,
                        format!("The HTTPS port isn't open. {error}").trim_end().to_string(),
                    );
                }
            }
        }
        let mut bytes = [0u8; 16];
        if getrandom::fill(&mut bytes).is_err() {
            add("Answer", StepState::Warn, "The check could not make its own address.".into());
            return steps;
        }
        let nonce = hex(&bytes);
        locked(&self.inner.reach).own.clone_from(&nonce);
        let asked = self.ask_itself(&base, &nonce).await;
        locked(&self.inner.reach).own.clear();
        match asked {
            Ok(200) => add(
                "Answer",
                StepState::Ok,
                format!("Asking {base} from this computer reached this very server, with a valid certificate."),
            ),
            Ok(code) => add(
                "Answer",
                StepState::Warn,
                format!("Something answers at {base}, but it isn't this server (status {code})."),
            ),
            Err(words) if words.contains("certificate") => {
                add(
                    "Answer",
                    StepState::Warn,
                    format!("The address answers, but its certificate isn't accepted: {words}"),
                );
            }
            Err(_) => add(
                "Answer",
                StepState::Warn,
                format!(
                    "This computer couldn't reach {base}. Many routers don't allow that from inside the house, so this doesn't mean it fails from outside: run the test with your phone."
                ),
            ),
        }
        steps
    }

    /// Asks the outside address for the checklist's own page. The answer's status, or why there was none.
    async fn ask_itself(&self, base: &str, nonce: &str) -> Result<u16, String> {
        let mut options = wms_net::Options::new(concat!("WittyMediaServer/", env!("CARGO_PKG_VERSION")));
        options.connect_timeout = Duration::from_secs(5);
        options.read_timeout = Duration::from_secs(6);
        let client = wms_net::Client::new(options).map_err(|e| e.to_string())?;
        let uri: http::Uri = format!("{}/api/v2/reach/{nonce}", base.trim_end_matches('/'))
            .parse()
            .map_err(|e: http::uri::InvalidUri| e.to_string())?;
        let answer = tokio::time::timeout(Duration::from_secs(6), client.send(wms_net::Request::get(uri)))
            .await
            .map_err(|_| "no answer in time".to_string())?
            .map_err(|e| e.to_string())?;
        Ok(answer.status().as_u16())
    }
}

/// `host:port`, with brackets around an IPv6 address.
fn socket(host: &str, port: u16) -> String {
    if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") }
}
