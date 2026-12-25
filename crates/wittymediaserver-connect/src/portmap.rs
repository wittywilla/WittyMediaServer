// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Opening the port in the home router (UPnP), for UDP and TCP, so that devices reach this server without a relay.
//!
//! libp2p has this too, but asks for the router once: a server that is up before the router after a power cut would
//! never have its port opened. It also waits long after one question the router didn't answer, and keeps saying the
//! outside address it learnt first. This one goes on asking, soon after a failure and every few minutes otherwise,
//! which also finds a router that forgot and an outside address that changed.

use std::{
    net::{IpAddr, SocketAddr, UdpSocket},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use igd_next::{
    AddPortError, PortMappingProtocol, SearchOptions,
    aio::{Gateway, tokio::Tokio},
};
use libp2p::{Multiaddr, multiaddr::Protocol};
use wms_p2p::control::Mapping;

use crate::node::{Handle, public_ip};

/// How long the router is asked to keep it open, in seconds. One left behind by a crash doesn't stay long.
const LEASE_SECONDS: u32 = 3600;
/// How often it is asked again when all is well.
const AGAIN: Duration = Duration::from_secs(5 * 60);
/// The pauses after a failure, the last for all that follow. The first are short: a router that just didn't hear answers
/// the next time, and one that starts again takes a minute or two.
const AFTER_FAILURE: [u64; 7] = [2, 5, 15, 30, 60, 120, 300];
/// An outside address that others share doesn't become this home's own from one minute to the next.
const SHARED_AGAIN: Duration = Duration::from_secs(10 * 60);
/// This many failures in a row before what was open counts as closed.
const STILL_OPEN: usize = 3;
const SEARCH_WAIT: Duration = Duration::from_secs(3);
const REQUEST_WAIT: Duration = Duration::from_secs(5);
const CLOSE_WAIT: Duration = Duration::from_secs(3);
/// What a person sees in the router's list.
const NAME: &str = "WittyMediaServer";

type Router = Gateway<Tokio>;

#[derive(Clone)]
struct Made {
    router: Router,
    protocol: PortMappingProtocol,
    outside: u16,
}

/// Keeps the port open and remembers what was opened, so that it can be closed.
#[derive(Clone, Default)]
pub struct PortMap {
    made: Arc<Mutex<Vec<Made>>>,
}

/// What one round came to.
enum Round {
    /// These addresses lead here, and this is what is missing.
    Open(Vec<Multiaddr>, &'static str),
    Shared,
    Failed(&'static str),
}

impl PortMap {
    /// Keeps `port` open. Never returns: stop it by dropping or aborting the task.
    pub async fn keep_open(&self, handle: &Handle, port: u16) {
        let mut failures = 0;
        loop {
            let (addrs, error, wait) = match self.round(port).await {
                Round::Open(addrs, "") => {
                    failures = 0;
                    (Some(addrs), "", AGAIN)
                }
                Round::Open(addrs, missing) => (Some(addrs), missing, after(&mut failures)),
                Round::Shared => (
                    Some(Vec::new()),
                    "The router's outside address is shared, so the port can't be reached from outside.",
                    SHARED_AGAIN,
                ),
                Round::Failed(why) => {
                    let wait = after(&mut failures);
                    let closed = failures >= STILL_OPEN || self.list().is_empty();
                    (closed.then(Vec::new), why, wait)
                }
            };
            if let Some(addrs) = addrs {
                let mapping = Mapping {
                    on: !addrs.is_empty(),
                    shared: wait == SHARED_AGAIN,
                    protocol: "UPnP".into(),
                    error: error.into(),
                    pinholes: 0,
                };
                handle.mapped(addrs, mapping);
            }
            tokio::time::sleep(wait).await;
        }
    }

    /// Closes what was opened. Best effort, and over within three seconds.
    pub async fn close(&self) {
        let old = std::mem::take(&mut *self.list());
        let all = old.iter().map(|m| m.router.remove_port(m.protocol, m.outside));
        let _ = tokio::time::timeout(CLOSE_WAIT, futures::future::join_all(all)).await;
    }

    fn list(&self) -> MutexGuard<'_, Vec<Made>> {
        self.made.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn round(&self, port: u16) -> Round {
        const SILENT: Round = Round::Failed("The router didn't answer to UPnP.");
        let mut options = SearchOptions::default();
        options.timeout = Some(SEARCH_WAIT);
        let Ok(router) = igd_next::aio::tokio::search_gateway(options).await else { return SILENT };
        let Some(inside) = towards(router.addr) else { return SILENT };
        let Ok(Ok(outside)) = tokio::time::timeout(REQUEST_WAIT, router.get_external_ip()).await else {
            return SILENT;
        };
        if !public_ip(outside) {
            return Round::Shared;
        }
        let mut open = Vec::new();
        let mut why = "";
        // One after the other: some routers lose a question that comes while they answer another.
        for protocol in [PortMappingProtocol::UDP, PortMappingProtocol::TCP] {
            let before = self.list().iter().find(|m| m.protocol == protocol).map_or(port, |m| m.outside);
            match add(&router, protocol, before, SocketAddr::new(inside, port)).await {
                Ok(at) => {
                    let mut list = self.list();
                    list.retain(|m| m.protocol != protocol);
                    list.push(Made { router: router.clone(), protocol, outside: at });
                    open.push(address(outside, protocol, at));
                }
                Err(words) => why = words,
            }
        }
        match (open.len(), why) {
            (0, why) => Round::Failed(why),
            (1, _) => Round::Open(open, "The router opened only one of the port's two halves (UDP and TCP)."),
            _ => Round::Open(open, ""),
        }
    }
}

fn after(failures: &mut usize) -> Duration {
    let wait = AFTER_FAILURE[(*failures).min(AFTER_FAILURE.len() - 1)];
    *failures += 1;
    Duration::from_secs(wait)
}

/// This computer's address on the way to the router.
fn towards(router: SocketAddr) -> Option<IpAddr> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(router).ok()?;
    socket.local_addr().ok().map(|a| a.ip())
}

fn address(ip: IpAddr, protocol: PortMappingProtocol, port: u16) -> Multiaddr {
    let at = Multiaddr::from(ip);
    match protocol {
        PortMappingProtocol::UDP => at.with(Protocol::Udp(port)).with(Protocol::QuicV1),
        PortMappingProtocol::TCP => at.with(Protocol::Tcp(port)),
    }
}

/// Opens the port, asking twice, and says at which outside port it is.
async fn add(
    router: &Router,
    protocol: PortMappingProtocol,
    outside: u16,
    inside: SocketAddr,
) -> Result<u16, &'static str> {
    const NO: &str = "The router didn't open the port.";
    let ask = |lease| tokio::time::timeout(REQUEST_WAIT, router.add_port(protocol, outside, inside, lease, NAME));
    let mut lease = LEASE_SECONDS;
    for _ in 0..3 {
        match ask(lease).await {
            Ok(Ok(())) => return Ok(outside),
            Ok(Err(AddPortError::OnlyPermanentLeasesSupported)) => lease = 0,
            Ok(Err(AddPortError::ActionNotAuthorized)) => return Err("The router doesn't let programs open ports."),
            // Another computer at home has it, a second server perhaps: any other will do.
            Ok(Err(AddPortError::PortInUse)) => {
                let any = router.add_any_port(protocol, inside, lease, NAME);
                return match tokio::time::timeout(REQUEST_WAIT, any).await {
                    Ok(Ok(at)) => Ok(at),
                    _ => Err("Another computer at home has this port in the router."),
                };
            }
            Ok(Err(_)) | Err(_) => {}
        }
    }
    Err(NO)
}
