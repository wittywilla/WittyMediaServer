// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Limits on open connections. Each costs a descriptor and some memory, so a stranger holding open
//! as many as they can is a way to stop the server for everyone.

use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    sync::{
        Arc, Mutex, PoisonError, RwLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use socket2::SockRef;
use tokio::net::{TcpListener, TcpStream};

use crate::net::{Net, Policy, Where, clean};

/// The total when the server doesn't say: the default of its Max connections setting.
pub const DEFAULT_TOTAL: usize = 2048;

/// How many connections one address can hold (an IPv6 /64 counts as one address).
pub const DEFAULT_PER_ADDRESS: usize = 128;

/// Room kept for the home network once the rest is full, so nobody on the internet can fill the
/// place up and lock the owner out at home.
pub const HOME_RESERVE: usize = 64;

/// Counts open connections. One `ConnLimit` covers every listener it is used with.
#[derive(Debug, Clone)]
pub struct ConnLimit {
    inner: Arc<Inner>,
}

struct State {
    total: usize,
    /// Open connections by address; an IPv6 address stands for its /64. No text is made per connection.
    per_addr: HashMap<Net, usize>,
    last_note: Option<Instant>,
    refused: usize,
}

struct Inner {
    total: AtomicUsize,
    per_address: usize,
    policy: RwLock<Arc<Policy>>,
    state: Mutex<State>,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnLimit")
            .field("total", &self.total.load(Ordering::Relaxed))
            .field("per_address", &self.per_address)
            .finish_non_exhaustive()
    }
}

/// A place taken by one connection; the place is given back when this is dropped.
#[derive(Debug)]
pub struct ConnGuard {
    limit: Arc<Inner>,
    key: Net,
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        let mut st = self.limit.state.lock().unwrap_or_else(PoisonError::into_inner);
        st.total = st.total.saturating_sub(1);
        match st.per_addr.get_mut(&self.key) {
            Some(n) if *n > 1 => *n -= 1,
            _ => {
                st.per_addr.remove(&self.key);
            }
        }
    }
}

impl ConnLimit {
    /// Allows `total` connections in all and `per_address` for one address. The per-address limit
    /// never goes above the total.
    pub fn new(total: usize, per_address: usize) -> ConnLimit {
        ConnLimit {
            inner: Arc::new(Inner {
                total: AtomicUsize::new(total),
                per_address,
                policy: RwLock::new(Arc::new(Policy::default())),
                state: Mutex::new(State { total: 0, per_addr: HashMap::new(), last_note: None, refused: 0 }),
            }),
        }
    }

    /// The limits as the server uses them: the setting for the total, 128 for one address.
    pub fn with_total(total: usize) -> ConnLimit {
        ConnLimit::new(total, DEFAULT_PER_ADDRESS)
    }

    /// Changes the total, as the server's Max connections setting says. Connections already open
    /// stay open.
    pub fn set_total(&self, total: usize) {
        self.inner.total.store(total, Ordering::Relaxed);
    }

    /// The most connections in all, before the room kept for the home network.
    pub fn total(&self) -> usize {
        self.inner.total.load(Ordering::Relaxed)
    }

    /// Gives the owner's current choices: a trusted reverse proxy is many visitors, so it isn't
    /// limited as one address.
    pub fn set_policy(&self, policy: Arc<Policy>) {
        *self.inner.policy.write().unwrap_or_else(PoisonError::into_inner) = policy;
    }

    /// How many connections are open now.
    pub fn open(&self) -> usize {
        self.inner.state.lock().unwrap_or_else(PoisonError::into_inner).total
    }

    /// Counts a connection from `addr`, unless it is over a limit.
    pub fn enter(&self, addr: IpAddr) -> Option<ConnGuard> {
        let addr = clean(addr);
        let policy = self.inner.policy.read().unwrap_or_else(PoisonError::into_inner).clone();
        let place = policy.classify(Some(addr));
        let mut limit = self.inner.total.load(Ordering::Relaxed);
        let per_address = self.inner.per_address.min(limit);
        if place.at_home() {
            limit += HOME_RESERVE;
        }
        let one = place != Where::Machine && !policy.trusted.iter().any(|n| n.contains(addr));
        let key = limit_net(addr);
        let mut st = self.inner.state.lock().unwrap_or_else(PoisonError::into_inner);
        if st.total >= limit || (one && st.per_addr.get(&key).copied().unwrap_or(0) >= per_address) {
            st.refused += 1;
            // Logged at most once a minute: someone flooding the port shouldn't fill the log as well.
            if st.last_note.is_none_or(|t| t.elapsed() >= Duration::from_secs(60)) {
                tracing::warn!(target: "remote", from = %addr, refused = st.refused, open = st.total, "refused connections: too many open at once");
                st.last_note = Some(Instant::now());
                st.refused = 0;
            }
            return None;
        }
        st.total += 1;
        *st.per_addr.entry(key).or_insert(0) += 1;
        Some(ConnGuard { limit: self.inner.clone(), key })
    }

    /// Counts the connections a listener accepts, and closes those over the limits.
    pub fn wrap(&self, listener: TcpListener) -> LimitedListener {
        LimitedListener { listener, limit: self.clone() }
    }
}

/// The address a connection is counted under: itself, or for IPv6 its /64, which one household or
/// one machine usually has whole.
fn limit_net(addr: IpAddr) -> Net {
    match addr {
        IpAddr::V6(_) => Net::new(addr, 64).map_or(Net::single(addr), |n| n.masked()),
        IpAddr::V4(_) => Net::single(addr),
    }
}

/// A listener that hands out only the connections within the limits.
#[derive(Debug)]
pub struct LimitedListener {
    listener: TcpListener,
    limit: ConnLimit,
}

impl LimitedListener {
    /// The address the listener is on.
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Waits for the next connection within the limits. Hold the guard as long as the connection
    /// is open.
    pub async fn accept(&self) -> io::Result<(TcpStream, SocketAddr, ConnGuard)> {
        loop {
            let (stream, peer) = self.listener.accept().await?;
            if let Some(guard) = self.limit.enter(peer.ip()) {
                return Ok((stream, peer, guard));
            }
            // A reset, not a goodbye: refusing someone shouldn't leave anything waiting here.
            let _ = SockRef::from(&stream).set_linger(Some(Duration::ZERO));
            drop(stream);
        }
    }
}
