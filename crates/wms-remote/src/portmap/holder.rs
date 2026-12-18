// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Keeps ports open on the home router while they are wanted: the same port for TCP or UDP, and,
//! where this machine has IPv6, an opening in the router's IPv6 firewall for that port. It renews
//! each lease at half its length, retries when the router has gone away, and removes what it made
//! when stopped.
//!
//! The work is one step at a time ([`Core::step`]) so tests can drive it without a clock. Between
//! steps the task sleeps until the next one is due.

use std::{
    collections::HashMap,
    future::Future,
    net::Ipv6Addr,
    pin::Pin,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use serde::Serialize;
use tokio::{sync::watch, task::JoinHandle};

use super::{PortmapError, Proto, Router, shared_addr};

/// One port to keep open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Want {
    /// TCP or UDP.
    pub proto: Proto,
    /// The port on this machine; the same port is asked for outside.
    pub port: u16,
}

/// One forwarded port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MappingStatus {
    /// TCP or UDP.
    pub proto: Proto,
    /// The port on this machine.
    pub internal_port: u16,
    /// The port outside.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub external_port: Option<u16>,
    /// The router is forwarding it.
    pub working: bool,
    /// Why not.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// One opening in the IPv6 firewall.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PinholeStatus {
    /// TCP or UDP.
    pub proto: Proto,
    /// The address opened for.
    pub addr: String,
    /// The port.
    pub port: u16,
    /// It is open.
    pub working: bool,
    /// Why not.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// Everything a holder holds, for Settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HolderStatus {
    /// Something is being held, or being tried.
    pub on: bool,
    /// How the router is spoken to.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub protocol: String,
    /// The router's outside address.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub external_ip: String,
    /// The router's outside address is not a public one (a second router, or an internet provider
    /// that shares addresses), so nothing forwarded here can be reached from the internet.
    pub shared: bool,
    /// What went wrong.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// The forwarded ports.
    pub mappings: Vec<MappingStatus>,
    /// The IPv6 firewall openings.
    pub pinholes: Vec<PinholeStatus>,
    /// When the last full pass worked, in seconds since 1970.
    #[serde(skip_serializing_if = "is_zero")]
    pub renewed: i64,
}

fn is_zero(n: &i64) -> bool {
    *n == 0
}

impl HolderStatus {
    /// The IPv4 mappings lead somewhere: every port is forwarded and the router's outside address
    /// is a public one.
    pub fn usable(&self) -> bool {
        self.on
            && !self.shared
            && !self.external_ip.is_empty()
            && !self.mappings.is_empty()
            && self.mappings.iter().all(|m| m.working)
    }
}

/// Waiting after a failure doubles from half a minute to ten: routers rarely change their mind
/// quickly, and this must not keep a small machine busy.
pub const FIRST_RETRY: Duration = Duration::from_secs(30);
/// The longest wait after failures.
pub const MAX_RETRY: Duration = Duration::from_secs(600);
/// How often a mapping that never runs out is looked at.
pub const CHECK: Duration = Duration::from_secs(20 * 60);

/// How long to wait after the `failures`th failure in a row.
pub fn retry_after(failures: u32) -> Duration {
    let mut d = FIRST_RETRY;
    for _ in 1..failures {
        if d >= MAX_RETRY {
            break;
        }
        d *= 2;
    }
    d.min(MAX_RETRY)
}

/// Finds a router.
pub type Find = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<Router, PortmapError>> + Send>> + Send + Sync>;
/// Finds a router only for its IPv6 firewall.
pub type FindPinhole = Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Option<Router>> + Send>> + Send + Sync>;
/// Lists this machine's global IPv6 addresses.
pub type Addrs6 = Arc<dyn Fn() -> Vec<Ipv6Addr> + Send + Sync>;

/// What a holder does and how it finds things; the defaults are what the server uses.
#[derive(Clone, Default)]
pub struct Options {
    /// Also open the router's IPv6 firewall for the same ports.
    pub ipv6: bool,
    /// How to find the router; `None` uses [`super::discover_any`].
    pub find: Option<Find>,
    /// How to find an IPv6 firewall when the router has none; `None` asks the IPv6 gateway by PCP (Linux).
    pub find6: Option<FindPinhole>,
    /// This machine's IPv6 addresses; `None` looks at the network cards.
    pub addrs6: Option<Addrs6>,
}

/// The state of a holder between steps.
pub struct Core {
    opts: Options,
    wants: Vec<Want>,
    router: Option<Router>,
    pinholer: Option<Router>,
    held: HashMap<Want, u16>,
    holes: HashMap<(Proto, Ipv6Addr, u16), String>,
    failures: u32,
    renewed: i64,
}

impl Core {
    /// A holder of `wants`, which has done nothing yet.
    pub fn new(wants: Vec<Want>, opts: Options) -> Core {
        Core {
            opts,
            wants,
            router: None,
            pinholer: None,
            held: HashMap::new(),
            holes: HashMap::new(),
            failures: 0,
            renewed: 0,
        }
    }

    /// Asks for (or renews) everything once, and says what it found and how long to wait before the next step.
    pub async fn step(&mut self) -> (HolderStatus, Duration) {
        let mut st = HolderStatus { on: true, ..HolderStatus::default() };
        let mut next = Duration::ZERO;
        let mut sooner = |lease: Duration| {
            let d = if lease.is_zero() { CHECK } else { lease / 2 };
            if next.is_zero() || d < next {
                next = d;
            }
        };
        let mut failed = false;

        // IPv4: forwarded ports.
        if self.router.is_none() {
            let found = tokio::time::timeout(
                Duration::from_secs(6),
                match &self.opts.find {
                    Some(f) => f(),
                    None => Box::pin(super::discover_any()),
                },
            )
            .await;
            match found {
                Ok(Ok(r)) => self.router = Some(r),
                Ok(Err(e)) => {
                    st.error = e.to_string();
                    failed = true;
                }
                Err(_) => {
                    st.error = PortmapError::no_router().to_string();
                    failed = true;
                }
            }
        }
        if let Some(r) = &self.router {
            st.protocol = r.protocol().to_string();
            let work = async {
                for w in self.wants.clone() {
                    let mut ms = MappingStatus {
                        proto: w.proto,
                        internal_port: w.port,
                        external_port: None,
                        working: false,
                        error: String::new(),
                    };
                    match r.map(w.proto, w.port, w.port).await {
                        Err(e) => {
                            ms.error = e.to_string();
                            failed = true;
                        }
                        Ok((port, _)) if port != w.port => {
                            // Apps are told one port. A different one outside would be a mapping
                            // nobody ever tries, so it is given back.
                            let _ = r.unmap(w.proto, port, w.port).await;
                            ms.error = format!(
                                "the router offered port {port} instead; another device may be using {}",
                                w.port
                            );
                            failed = true;
                        }
                        Ok((port, lease)) => {
                            ms.working = true;
                            ms.external_port = Some(port);
                            self.held.insert(w, port);
                            sooner(lease);
                        }
                    }
                    st.mappings.push(ms);
                }
                if let Ok(ip) = r.external_ip().await {
                    st.external_ip = ip.to_string();
                    st.shared = shared_addr(ip);
                }
            };
            let _ = tokio::time::timeout(Duration::from_secs(8 * self.wants.len().max(1) as u64), work).await;
            if failed {
                self.router = None; // look for the router again next time
            }
        }

        // IPv6: openings in the router's firewall.
        if self.opts.ipv6 {
            let list = match &self.opts.addrs6 {
                Some(f) => f(),
                None => crate::ifaces::global_ipv6s(),
            };
            if !list.is_empty() && self.pinholer.is_none() && !self.router.as_ref().is_some_and(Router::can_pinhole) {
                self.pinholer = match &self.opts.find6 {
                    Some(f) => tokio::time::timeout(Duration::from_secs(3), f()).await.ok().flatten(),
                    None => tokio::time::timeout(Duration::from_secs(3), discover_pinholer()).await.ok().flatten(),
                };
            }
            let mut wanted = Vec::new();
            for a in &list {
                for w in &self.wants {
                    let k = (w.proto, *a, w.port);
                    wanted.push(k);
                    let mut ps = PinholeStatus {
                        proto: w.proto,
                        addr: a.to_string(),
                        port: w.port,
                        working: false,
                        error: String::new(),
                    };
                    let p = self.router.as_ref().filter(|r| r.can_pinhole()).or(self.pinholer.as_ref());
                    match p {
                        None => ps.error = "the router offers no way to open its IPv6 firewall".into(),
                        Some(p) => {
                            if let Some(old) = self.holes.get(&k).filter(|o| o.as_str() != "pcp") {
                                // UPnP: a fresh one rather than guessing what is left of the old.
                                let _ = tokio::time::timeout(Duration::from_secs(4), p.shut(k.0, k.1, k.2, old)).await;
                            }
                            match tokio::time::timeout(Duration::from_secs(4), p.open(w.proto, *a, w.port)).await {
                                Ok(Ok((id, lease))) => {
                                    ps.working = true;
                                    self.holes.insert(k, id);
                                    sooner(lease);
                                }
                                Ok(Err(e)) => {
                                    ps.error = e.to_string();
                                    self.holes.remove(&k);
                                }
                                Err(_) => {
                                    ps.error = "the router did not answer in time".into();
                                    self.holes.remove(&k);
                                }
                            }
                        }
                    }
                    st.pinholes.push(ps);
                }
            }
            // An address this machine no longer has: close what was opened for it.
            let stale: Vec<_> = self.holes.keys().filter(|k| !wanted.contains(k)).copied().collect();
            for k in stale {
                if let (Some(id), Some(p)) =
                    (self.holes.remove(&k), self.router.as_ref().filter(|r| r.can_pinhole()).or(self.pinholer.as_ref()))
                {
                    let _ = tokio::time::timeout(Duration::from_secs(2), p.shut(k.0, k.1, k.2, &id)).await;
                }
            }
        }

        if failed {
            self.failures += 1;
            let d = retry_after(self.failures);
            if next.is_zero() || d < next {
                next = d;
            }
            if self.failures == 1 {
                tracing::warn!(target: "remote", err = %st.error, "automatic port mapping did not work; trying again later");
            }
        } else {
            if self.failures > 0 || self.renewed == 0 {
                tracing::info!(target: "remote", protocol = %st.protocol, "ports mapped on the router");
            }
            self.failures = 0;
            self.renewed = crate::certs::now_unix();
            st.renewed = self.renewed;
        }
        if next.is_zero() {
            next = CHECK;
        }
        (st, next)
    }

    /// Removes everything that was made, working to a short deadline of its own.
    pub async fn release(&mut self) {
        let work = async {
            if let Some(p) = self.router.as_ref().filter(|r| r.can_pinhole()).or(self.pinholer.as_ref()) {
                for (k, id) in self.holes.drain() {
                    let _ = p.shut(k.0, k.1, k.2, &id).await;
                }
            }
            if let Some(r) = &self.router {
                for (w, port) in self.held.drain() {
                    if let Err(e) = r.unmap(w.proto, port, w.port).await {
                        tracing::info!(target: "remote", port = w.port, err = %e, "a port mapping could not be removed; it ends by itself within the hour");
                    }
                }
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(4), work).await;
        self.held.clear();
        self.holes.clear();
        self.router = None;
        self.pinholer = None;
    }
}

/// PCP to the IPv6 router, where the system says which that is (Linux): a way to open the IPv6
/// firewall when the IPv4 router offers none.
async fn discover_pinholer() -> Option<Router> {
    #[cfg(target_os = "linux")]
    {
        let text = std::fs::read_to_string("/proc/net/ipv6_route").ok()?;
        for (gw, iface) in parse_route6(&text) {
            let scope = if (gw.segments()[0] & 0xffc0) == 0xfe80 { if_index(&iface) } else { 0 };
            let addr = std::net::SocketAddr::V6(std::net::SocketAddrV6::new(gw, 5351, 0, scope));
            let p = super::Pcp::new(addr, Duration::from_millis(300));
            if p.external_ip().await.is_ok() {
                return Some(Router::Pcp(p));
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn if_index(name: &str) -> u32 {
    if_addrs::get_if_addrs()
        .ok()
        .and_then(|l| l.into_iter().find(|i| i.name == name).and_then(|i| i.index))
        .unwrap_or(0)
}

/// Reads the default routes of Linux's `/proc/net/ipv6_route` and returns their gateways with the card name.
pub fn parse_route6(text: &str) -> Vec<(Ipv6Addr, String)> {
    let zeros = "0".repeat(32);
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split_whitespace().collect();
            // destination, its prefix length, source, its length, next hop, ..., interface
            if f.len() < 10 || f[0] != zeros || f[1] != "00" || f[4].len() != 32 || f[4] == zeros {
                return None;
            }
            let v = u128::from_str_radix(f[4], 16).ok()?;
            let a = Ipv6Addr::from(v);
            let link = (a.segments()[0] & 0xffc0) == 0xfe80;
            (link || crate::net::is_global_unicast(a.into())).then(|| (a, f[f.len() - 1].to_string()))
        })
        .collect()
}

/// Keeps wants open until stopped.
pub struct Holder {
    opts: Options,
    status: Arc<Mutex<HolderStatus>>,
    on_change: Option<Arc<dyn Fn() + Send + Sync>>,
    task: tokio::sync::Mutex<Option<(watch::Sender<bool>, JoinHandle<()>)>>,
}

impl Holder {
    /// A holder that does nothing until started.
    pub fn new(opts: Options) -> Holder {
        Holder {
            opts,
            status: Arc::new(Mutex::new(HolderStatus::default())),
            on_change: None,
            task: tokio::sync::Mutex::new(None),
        }
    }

    /// Calls `f` when the status changed.
    pub fn on_change(mut self, f: Arc<dyn Fn() + Send + Sync>) -> Holder {
        self.on_change = Some(f);
        self
    }

    /// Begins holding `wants`. A holder already running is stopped first (and what it held removed).
    pub async fn start(&self, wants: Vec<Want>) {
        self.stop().await;
        if wants.is_empty() {
            return;
        }
        let (tx, mut rx) = watch::channel(false);
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) =
            HolderStatus { on: true, ..HolderStatus::default() };
        let (status, notify, opts) = (self.status.clone(), self.on_change.clone(), self.opts.clone());
        let h = tokio::spawn(async move {
            let mut core = Core::new(wants, opts);
            loop {
                let (st, wait) = tokio::select! {
                    r = core.step() => r,
                    _ = rx.changed() => break,
                };
                let changed = {
                    let mut cur = status.lock().unwrap_or_else(PoisonError::into_inner);
                    let changed = *cur != st;
                    *cur = st;
                    changed
                };
                if changed && let Some(f) = &notify {
                    f();
                }
                tokio::select! {
                    () = tokio::time::sleep(wait) => {}
                    _ = rx.changed() => break,
                }
            }
            core.release().await;
        });
        *self.task.lock().await = Some((tx, h));
    }

    /// Removes everything and waits until that has been tried.
    pub async fn stop(&self) {
        if let Some((tx, h)) = self.task.lock().await.take() {
            let _ = tx.send(true);
            let _ = h.await;
        }
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = HolderStatus::default();
    }

    /// Reports what is held.
    pub fn status(&self) -> HolderStatus {
        self.status.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}
