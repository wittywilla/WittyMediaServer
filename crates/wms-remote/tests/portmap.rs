// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Port mapping against fake routers on 127.0.0.1: NAT-PMP, PCP and UPnP, and the holder that
//! keeps ports open.

#![allow(clippy::unwrap_used, clippy::type_complexity, clippy::assertions_on_constants)]

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex},
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
};
use wms_remote::portmap::{
    Core, Holder, NatPmp, Options, Pcp, PortmapError, Probe, Proto, Router, Upnp, Want, gateway_guesses,
    parse_route_table, parse_route6, retry_after, shared_addr,
};

type Log = Arc<Mutex<Vec<Vec<u8>>>>;

/// A fake router on UDP: answers each packet with what `reply` says, and keeps what it was asked.
async fn udp_fake(
    bind: &str,
    reply: impl Fn(&[u8]) -> Vec<Vec<u8>> + Send + Sync + 'static,
) -> Option<(SocketAddr, Log)> {
    let sock = UdpSocket::bind(bind).await.ok()?;
    let addr = sock.local_addr().ok()?;
    let log: Log = Arc::default();
    let l = log.clone();
    tokio::spawn(async move {
        let mut buf = [0u8; 1100];
        while let Ok((n, from)) = sock.recv_from(&mut buf).await {
            l.lock().unwrap().push(buf[..n].to_vec());
            for r in reply(&buf[..n]) {
                let _ = sock.send_to(&r, from).await;
            }
        }
    });
    Some((addr, log))
}

const OUTSIDE: [u8; 4] = [203, 0, 113, 7];

#[derive(Clone)]
struct Behaviour {
    /// The outside port the router gives instead of the one asked for.
    give: Option<u16>,
    /// A refusal code.
    refuse: u16,
    lease: u32,
    outside: [u8; 4],
}

fn behaviour() -> Arc<Mutex<Behaviour>> {
    Arc::new(Mutex::new(Behaviour { give: None, refuse: 0, lease: 3600, outside: OUTSIDE }))
}

async fn natpmp_fake(b: Arc<Mutex<Behaviour>>) -> (SocketAddr, Log) {
    udp_fake("127.0.0.1:0", move |q| {
        let b = b.lock().unwrap().clone();
        match q {
            [0, 0] => {
                let mut r = vec![0, 128];
                r.extend_from_slice(&(b.refuse).to_be_bytes());
                r.extend_from_slice(&[0, 0, 0, 1]);
                r.extend_from_slice(&b.outside);
                vec![r]
            }
            q if q.len() == 12 && (q[1] == 1 || q[1] == 2) => {
                let mut r = vec![0, 128 + q[1]];
                r.extend_from_slice(&b.refuse.to_be_bytes());
                r.extend_from_slice(&[0, 0, 0, 1]);
                r.extend_from_slice(&q[4..6]); // internal
                let removed = q[8..12] == [0, 0, 0, 0];
                let ext = if removed { [0, 0] } else { b.give.map_or([q[6], q[7]], u16::to_be_bytes) };
                r.extend_from_slice(&ext);
                r.extend_from_slice(&if removed { 0 } else { b.lease }.to_be_bytes());
                vec![r]
            }
            // A request in a version it doesn't know: "unsupported version".
            q if q.len() >= 2 && q[0] == 2 => vec![vec![0, 128, 0, 1]],
            _ => vec![],
        }
    })
    .await
    .unwrap()
}

fn pcp_reply(q: &[u8], b: &Behaviour, nonce: Option<[u8; 12]>) -> Vec<u8> {
    let mut r = vec![0u8; 60];
    r[0] = 2;
    r[1] = 0x81;
    r[3] = b.refuse as u8;
    let removed = q[4..8] == [0, 0, 0, 0];
    r[4..8].copy_from_slice(&if removed { 0 } else { b.lease }.to_be_bytes());
    r[24..36].copy_from_slice(&nonce.unwrap_or_else(|| q[24..36].try_into().unwrap()));
    r[36] = q[36];
    r[40..42].copy_from_slice(&q[40..42]);
    let ext = b.give.map_or([q[42], q[43]], u16::to_be_bytes);
    r[42..44].copy_from_slice(&ext);
    r[44..60].copy_from_slice(&Ipv4Addr::from(b.outside).to_ipv6_mapped().octets());
    r
}

async fn pcp_fake(b: Arc<Mutex<Behaviour>>, bind: &str, stray_first: bool) -> Option<(SocketAddr, Log)> {
    udp_fake(bind, move |q| {
        if q.len() < 60 || q[0] != 2 {
            // A NAT-PMP-only router: "I don't know version 2".
            return vec![vec![0, 128, 0, 1]];
        }
        let b = b.lock().unwrap().clone();
        let mut out = Vec::new();
        if stray_first {
            out.push(pcp_reply(q, &b, Some([9; 12]))); // the answer to another question
        }
        out.push(pcp_reply(q, &b, None));
        out
    })
    .await
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

#[tokio::test]
async fn natpmp_maps_renews_and_removes() {
    let b = behaviour();
    let (addr, log) = natpmp_fake(b.clone()).await;
    let c = NatPmp::new(addr, ms(200));
    assert_eq!(c.external_ip().await.unwrap(), IpAddr::from(OUTSIDE));
    let (port, lease) = c.map(Proto::Tcp, 9443, 9443).await.unwrap();
    assert_eq!((port, lease), (9443, Duration::from_secs(3600)));
    let (port, _) = c.map(Proto::Udp, 5000, 5000).await.unwrap();
    assert_eq!(port, 5000);
    c.unmap(Proto::Tcp, 9443).await.unwrap();
    let log = log.lock().unwrap();
    assert!(
        log.iter().any(|q| q.len() == 12
            && q[1] == 2
            && q[4..6] == 9443u16.to_be_bytes()
            && q[8..12] == 3600u32.to_be_bytes()),
        "TCP asked for with an hour's lease"
    );
    assert!(log.iter().any(|q| q.len() == 12 && q[1] == 1), "UDP is op 1");
    assert!(log.iter().any(|q| q.len() == 12 && q[1] == 2 && q[6..12] == [0; 6]), "removal is port 0 and lease 0");
}

#[tokio::test]
async fn natpmp_refusal_and_silence() {
    let b = behaviour();
    b.lock().unwrap().refuse = 2;
    let (addr, _) = natpmp_fake(b).await;
    let e = NatPmp::new(addr, ms(100)).map(Proto::Tcp, 1, 1).await.unwrap_err();
    assert!(e.to_string().contains("refused") && e.to_string().contains("2"), "{e}");
    // Nobody home: a socket nothing reads from.
    let quiet = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let e = NatPmp::new(quiet.local_addr().unwrap(), ms(50)).external_ip().await.unwrap_err();
    assert_eq!(e.to_string(), "no answer");
}

#[tokio::test]
async fn pcp_maps_both_protocols_and_removes() {
    let b = behaviour();
    let (addr, log) = pcp_fake(b.clone(), "127.0.0.1:0", false).await.unwrap();
    let c = Pcp::new(addr, ms(200));
    assert_eq!(c.external_ip().await.unwrap(), IpAddr::from(OUTSIDE));
    for proto in [Proto::Tcp, Proto::Udp] {
        let (port, lease) = c.map(proto, 9443, 9443).await.unwrap();
        assert_eq!((port, lease), (9443, Duration::from_secs(3600)));
    }
    c.unmap(Proto::Tcp, 9443).await.unwrap();
    c.unmap(Proto::Udp, 9443).await.unwrap();
    let log = log.lock().unwrap();
    let maps: Vec<(u8, u32)> = log
        .iter()
        .filter(|q| q.len() == 60 && q[40..42] == 9443u16.to_be_bytes())
        .map(|q| (q[36], u32::from_be_bytes(q[4..8].try_into().unwrap())))
        .collect();
    assert_eq!(maps, [(6, 3600), (17, 3600), (6, 0), (17, 0)]);
    // The same nonce renews and removes the mapping that it made.
    let nonce = |i: usize| -> Vec<u8> {
        log.iter().filter(|q| q[40..42] == 9443u16.to_be_bytes()).nth(i).unwrap()[24..36].to_vec()
    };
    assert_eq!(nonce(0), nonce(2));
    assert_ne!(nonce(0), nonce(1), "TCP and UDP are two mappings");
}

#[tokio::test]
async fn pcp_refusal_nat_pmp_only_and_strays() {
    let b = behaviour();
    b.lock().unwrap().refuse = 2;
    let (addr, _) = pcp_fake(b.clone(), "127.0.0.1:0", false).await.unwrap();
    let e = Pcp::new(addr, ms(100)).map(Proto::Tcp, 1, 1).await.unwrap_err();
    assert!(e.to_string().contains("not allowed by the router's settings"), "{e}");
    assert!(!e.not_pcp);
    // A router that only knows NAT-PMP answers a PCP request in NAT-PMP style.
    let (nat, _) = natpmp_fake(behaviour()).await;
    let e = Pcp::new(nat, ms(100)).map(Proto::Tcp, 1, 1).await.unwrap_err();
    assert!(e.not_pcp, "{e}");
    // An answer to somebody else's question is ignored.
    b.lock().unwrap().refuse = 0;
    let (addr, _) = pcp_fake(b, "127.0.0.1:0", true).await.unwrap();
    assert_eq!(Pcp::new(addr, ms(200)).map(Proto::Tcp, 7000, 7000).await.unwrap().0, 7000);
}

#[tokio::test]
async fn pcp_opens_the_ipv6_firewall_from_the_machines_own_address() {
    let b = behaviour();
    let Some((addr, log)) = pcp_fake(b.clone(), "[::1]:0", false).await else { return }; // no IPv6 here
    let c = Pcp::new(addr, ms(200));
    let me = Ipv6Addr::LOCALHOST;
    let (id, lease) = c.open(Proto::Tcp, me, 9443).await.unwrap();
    assert_eq!((id.as_str(), lease), ("pcp", Duration::from_secs(3600)));
    assert_eq!(log.lock().unwrap()[0][8..24], me.octets(), "the request names the address it leaves from");
    c.shut(Proto::Tcp, me, 9443).await.unwrap();
    // A firewall that opens another port has opened nothing anyone will try.
    b.lock().unwrap().give = Some(1234);
    assert!(c.open(Proto::Tcp, me, 9443).await.unwrap_err().to_string().contains("different port"));
}

// ---------------------------------------------------------------- UPnP

#[derive(Default)]
struct UpnpState {
    calls: Vec<String>,
    fail_with: Option<(String, u32)>, // action, error code
    permanent_only: bool,
    leases: Vec<String>,
}

fn soap_ok(action: &str, inner: &str) -> String {
    format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"x\"><s:Body><u:{action}Response>{inner}</u:{action}Response></s:Body></s:Envelope>"
    )
}

fn soap_error(code: u32) -> String {
    format!(
        "<s:Envelope><s:Body><s:Fault><detail><UPnPError><errorCode>{code}</errorCode></UPnPError></detail></s:Fault></s:Body></s:Envelope>"
    )
}

async fn upnp_fake(state: Arc<Mutex<UpnpState>>, control_in_description: Option<&'static str>) -> SocketAddr {
    let ln = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = ln.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = ln.accept().await {
            let state = state.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 2048];
                let (head_end, len) = loop {
                    let n = s.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..i]).to_lowercase();
                        let len = head
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length:"))
                            .and_then(|v| v.trim().parse::<usize>().ok())
                            .unwrap_or(0);
                        break (i + 4, len);
                    }
                };
                while buf.len() < head_end + len {
                    let n = s.read(&mut tmp).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                }
                let text = String::from_utf8_lossy(&buf).into_owned();
                let (status, body) = if text.starts_with("GET /desc.xml") {
                    let ctl = control_in_description.unwrap_or("/ctl/ip");
                    (
                        200,
                        format!(
                            "<root><device><deviceList><device><deviceList><device><serviceList><service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><controlURL>{ctl}</controlURL></service></serviceList></device></deviceList></device></deviceList><serviceList><service><serviceType>urn:schemas-upnp-org:service:WANIPv6FirewallControl:1</serviceType><controlURL>/ctl/fw</controlURL></service></serviceList></device></root>"
                        ),
                    )
                } else {
                    let action = text
                        .lines()
                        .find_map(|l| {
                            l.to_lowercase()
                                .starts_with("soapaction:")
                                .then(|| l.split('#').nth(1).unwrap_or("").trim_matches('"').to_string())
                        })
                        .unwrap_or_default();
                    let mut st = state.lock().unwrap();
                    st.calls.push(format!("{action} {}", &text[head_end..]));
                    if let Some((a, code)) = st.fail_with.clone().filter(|(a, _)| *a == action) {
                        let _ = a;
                        (500, soap_error(code))
                    } else if action == "AddPortMapping" && st.permanent_only && !text.contains("<NewLeaseDuration>0<")
                    {
                        (500, soap_error(725))
                    } else {
                        if action == "AddPortMapping" {
                            let lease = text
                                .split("<NewLeaseDuration>")
                                .nth(1)
                                .and_then(|r| r.split('<').next())
                                .unwrap_or("")
                                .to_string();
                            st.leases.push(lease);
                        }
                        let inner = match action.as_str() {
                            "GetExternalIPAddress" => "<NewExternalIPAddress>203.0.113.7</NewExternalIPAddress>",
                            "AddPinhole" => "<UniqueID>7</UniqueID>",
                            _ => "",
                        };
                        (200, soap_ok(&action, inner))
                    }
                };
                let resp = format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });
    addr
}

async fn open_upnp(addr: SocketAddr) -> Result<Upnp, PortmapError> {
    let lo: IpAddr = "127.0.0.1".parse().unwrap();
    Upnp::open_router(&format!("http://{addr}/desc.xml"), lo, lo).await
}

#[tokio::test]
async fn upnp_maps_and_removes() {
    let st = Arc::new(Mutex::new(UpnpState::default()));
    let u = open_upnp(upnp_fake(st.clone(), None).await).await.unwrap();
    assert!(u.has_firewall());
    assert_eq!(u.external_ip().await.unwrap(), IpAddr::from(OUTSIDE));
    assert_eq!(u.map(Proto::Tcp, 9443, 9443).await.unwrap(), (9443, Duration::from_secs(3600)));
    u.unmap(Proto::Tcp, 9443).await.unwrap();
    let st = st.lock().unwrap();
    assert!(
        st.calls[1].starts_with("AddPortMapping")
            && st.calls[1].contains("<NewExternalPort>9443</NewExternalPort><NewProtocol>TCP</NewProtocol>")
            && st.calls[1].contains("<NewInternalClient>127.0.0.1</NewInternalClient>"),
        "{}",
        st.calls[1]
    );
    assert!(st.calls[2].starts_with("DeletePortMapping") && st.calls[2].contains("9443"));
}

#[tokio::test]
async fn upnp_permanent_only_and_conflicts() {
    let st = Arc::new(Mutex::new(UpnpState { permanent_only: true, ..UpnpState::default() }));
    let u = open_upnp(upnp_fake(st.clone(), None).await).await.unwrap();
    assert_eq!(u.map(Proto::Tcp, 9443, 9443).await.unwrap(), (9443, Duration::ZERO), "a mapping with no end");
    assert_eq!(st.lock().unwrap().leases, ["0"]);
    assert_eq!(
        st.lock().unwrap().calls.iter().filter(|c| c.starts_with("AddPortMapping")).count(),
        2,
        "an hour first, then no end"
    );
    st.lock().unwrap().fail_with = Some(("AddPortMapping".into(), 718));
    let e = u.map(Proto::Tcp, 9443, 9443).await.unwrap_err();
    assert!(e.to_string().contains("another device on your network already uses that outside port"), "{e}");
    st.lock().unwrap().fail_with = Some(("AddPortMapping".into(), 606));
    assert!(u.map(Proto::Tcp, 1, 1).await.unwrap_err().to_string().contains("UPnP setting"));
}

#[tokio::test]
async fn upnp_ipv6_pinhole() {
    let st = Arc::new(Mutex::new(UpnpState::default()));
    let u = open_upnp(upnp_fake(st.clone(), None).await).await.unwrap();
    let a: Ipv6Addr = "2001:db8::5".parse().unwrap();
    let (id, lease) = u.open(Proto::Tcp, a, 9443).await.unwrap();
    assert_eq!((id.as_str(), lease), ("7", Duration::from_secs(3600)));
    {
        let st = st.lock().unwrap();
        assert!(
            st.calls[0].contains(
                "<InternalClient>2001:db8::5</InternalClient><InternalPort>9443</InternalPort><Protocol>6</Protocol>"
            ) && st.calls[0].contains("<RemoteHost></RemoteHost>"),
            "{}",
            st.calls[0]
        );
    }
    u.shut("7").await.unwrap();
    assert!(
        st.lock().unwrap().calls[1].starts_with("DeletePinhole")
            && st.lock().unwrap().calls[1].contains("<UniqueID>7</UniqueID>")
    );
    assert!(u.shut("not-a-number").await.is_err());
}

#[tokio::test]
async fn upnp_control_address_must_stay_on_the_router() {
    let st = Arc::new(Mutex::new(UpnpState::default()));
    let addr = upnp_fake(st, Some("http://10.9.9.9:80/steal")).await;
    let e = open_upnp(addr).await.unwrap_err();
    assert!(e.to_string().contains("not usable"), "{e}");
    // And a location that is not the machine that answered is refused before anything is fetched.
    let other: IpAddr = "192.168.1.9".parse().unwrap();
    let e = Upnp::open_router(&format!("http://{addr}/desc.xml"), other, other).await.unwrap_err();
    assert!(e.to_string().contains("not a router address"));
}

// ---------------------------------------------------------------- the holder

fn find_with(r: impl Fn() -> Router + Send + Sync + 'static) -> wms_remote::portmap::Options {
    Options {
        find: Some(Arc::new(move || {
            let r = r();
            Box::pin(async move { Ok(r) })
        })),
        ..Options::default()
    }
}

fn tcp(port: u16) -> Want {
    Want { proto: Proto::Tcp, port }
}

#[tokio::test]
async fn holder_maps_renews_at_half_the_lease() {
    let b = behaviour();
    let (addr, log) = natpmp_fake(b.clone()).await;
    let mut core = Core::new(vec![tcp(9443)], find_with(move || Router::NatPmp(NatPmp::new(addr, ms(200)))));
    let (st, wait) = core.step().await;
    assert!(st.on && st.usable(), "{st:?}");
    assert_eq!(
        (st.protocol.as_str(), st.external_ip.as_str(), st.mappings[0].external_port),
        ("NAT-PMP", "203.0.113.7", Some(9443))
    );
    assert_eq!(wait, Duration::from_secs(1800));
    assert!(st.renewed > 0);
    // Stopping removes it.
    core.release().await;
    assert!(
        log.lock().unwrap().iter().any(|q| q.len() == 12 && q[1] == 2 && q[8..12] == [0; 4]),
        "the mapping was removed"
    );
}

#[tokio::test]
async fn holder_shared_address_is_not_usable() {
    let b = behaviour();
    b.lock().unwrap().outside = [100, 64, 3, 4];
    let (addr, _) = natpmp_fake(b).await;
    let mut core = Core::new(vec![tcp(9443)], find_with(move || Router::NatPmp(NatPmp::new(addr, ms(200)))));
    let (st, _) = core.step().await;
    assert!(st.shared && !st.usable() && st.mappings[0].working);
    for (a, shared) in [
        ("192.168.0.1", true),
        ("10.1.1.1", true),
        ("100.64.0.1", true),
        ("169.254.1.1", true),
        ("203.0.113.7", false),
        ("fd00::1", true),
        ("2001:db8::1", false),
    ] {
        assert_eq!(shared_addr(a.parse().unwrap()), shared, "{a}");
    }
}

#[tokio::test]
async fn holder_gives_back_another_port() {
    let b = behaviour();
    b.lock().unwrap().give = Some(40000);
    let (addr, log) = natpmp_fake(b).await;
    let mut core = Core::new(vec![tcp(9443)], find_with(move || Router::NatPmp(NatPmp::new(addr, ms(200)))));
    let (st, wait) = core.step().await;
    assert!(
        !st.mappings[0].working && st.mappings[0].error.contains("40000") && st.mappings[0].error.contains("9443"),
        "{st:?}"
    );
    assert_eq!(wait, Duration::from_secs(30));
    let removals = log.lock().unwrap().iter().filter(|q| q.len() == 12 && q[1] == 2 && q[8..12] == [0; 4]).count();
    assert_eq!(removals, 1, "the odd mapping was given back");
}

#[tokio::test]
async fn holder_backs_off_and_recovers() {
    let finds = Arc::new(Mutex::new(0u32));
    let f = finds.clone();
    let opts = Options {
        find: Some(Arc::new(move || {
            *f.lock().unwrap() += 1;
            Box::pin(async { Err(PortmapError::default_no_router()) })
        })),
        ..Options::default()
    };
    let mut core = Core::new(vec![tcp(9443)], opts);
    let mut waits = Vec::new();
    for _ in 0..7 {
        let (st, w) = core.step().await;
        assert!(!st.error.is_empty() && st.mappings.is_empty() && st.renewed == 0);
        waits.push(w.as_secs());
    }
    assert_eq!(waits, [30, 60, 120, 240, 480, 600, 600]);
    assert_eq!((retry_after(1), retry_after(100)), (Duration::from_secs(30), Duration::from_secs(600)));
    // The router comes back: the next step maps and the failures are forgotten.
    let (addr, _) = natpmp_fake(behaviour()).await;
    let mut core = Core::new(vec![tcp(9443)], find_with(move || Router::NatPmp(NatPmp::new(addr, ms(200)))));
    assert!(core.step().await.0.usable());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn holder_pinholes_and_stale_addresses() {
    let st = Arc::new(Mutex::new(UpnpState::default()));
    let addr = upnp_fake(st.clone(), None).await;
    let addrs: Arc<Mutex<Vec<Ipv6Addr>>> = Arc::new(Mutex::new(vec!["2001:db8::5".parse().unwrap()]));
    let a = addrs.clone();
    let mut opts = find_with(move || {
        // A router that is a UPnP fake, built from its description.
        let u = futures_block(open_upnp(addr));
        Router::Upnp(u)
    });
    opts.ipv6 = true;
    opts.addrs6 = Some(Arc::new(move || a.lock().unwrap().clone()));
    let mut core = Core::new(vec![tcp(9443)], opts);
    let (s, _) = core.step().await;
    assert_eq!(s.pinholes.len(), 1);
    assert!(s.pinholes[0].working && s.pinholes[0].addr == "2001:db8::5", "{s:?}");
    assert!(s.usable());
    // The address goes away: what was opened for it is closed.
    *addrs.lock().unwrap() = vec![];
    let (s, _) = core.step().await;
    assert!(s.pinholes.is_empty());
    let calls = st.lock().unwrap().calls.clone();
    assert!(calls.iter().any(|c| c.starts_with("DeletePinhole")), "{calls:?}");
    core.release().await;
    assert!(st.lock().unwrap().calls.iter().any(|c| c.starts_with("DeletePortMapping")));
}

/// Opens the fake UPnP router from inside a sync closure, on a thread of its own.
fn futures_block<T: Send + 'static>(
    f: impl std::future::Future<Output = Result<T, PortmapError>> + Send + 'static,
) -> T {
    std::thread::spawn(move || {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f).unwrap()
    })
    .join()
    .unwrap()
}

#[tokio::test]
async fn holder_runs_and_stops() {
    let (addr, log) = natpmp_fake(behaviour()).await;
    let holder = Holder::new(find_with(move || Router::NatPmp(NatPmp::new(addr, ms(200)))));
    holder.start(vec![tcp(9443)]).await;
    for _ in 0..200 {
        if holder.status().usable() {
            break;
        }
        tokio::time::sleep(ms(20)).await;
    }
    assert!(holder.status().usable());
    holder.stop().await;
    assert_eq!(holder.status(), Default::default());
    assert!(log.lock().unwrap().iter().any(|q| q.len() == 12 && q[8..12] == [0; 4]), "removed at stop");
    holder.start(vec![]).await;
    assert!(!holder.status().on, "nothing wanted, nothing held");
}

#[tokio::test]
async fn holder_asks_for_udp_too() {
    let (addr, log) = natpmp_fake(behaviour()).await;
    let mut core = Core::new(
        vec![tcp(9443), Want { proto: Proto::Udp, port: 9443 }],
        find_with(move || Router::NatPmp(NatPmp::new(addr, ms(200)))),
    );
    let (st, _) = core.step().await;
    assert_eq!(st.mappings.len(), 2);
    assert!(st.usable());
    assert!(log.lock().unwrap().iter().any(|q| q.len() == 12 && q[1] == 1 && q[4..6] == 9443u16.to_be_bytes()));
}

#[tokio::test]
async fn check_my_router_changes_nothing() {
    let (addr, log) = natpmp_fake(behaviour()).await;
    let p: Probe = wms_remote::portmap::look_for_test(Router::NatPmp(NatPmp::new(addr, ms(200)))).await;
    assert!(
        p.found
            && p.protocol == "NAT-PMP"
            && p.external_ip == "203.0.113.7"
            && !p.shared
            && p.error.is_empty()
            && p.at > 0
    );
    assert!(log.lock().unwrap().iter().all(|q| q == &[0, 0]), "only asked for the outside address");
    let b = behaviour();
    b.lock().unwrap().outside = [10, 0, 0, 2];
    let (addr, _) = natpmp_fake(b).await;
    assert!(wms_remote::portmap::look_for_test(Router::NatPmp(NatPmp::new(addr, ms(200)))).await.shared);
}

#[test]
fn route_tables() {
    let t = "Iface\tDestination\tGateway\tFlags\nwlan0\t00000000\t0101A8C0\t0003\nwlan0\t0001A8C0\t00000000\t0001\neth9\t00000000\t0100000A\t0003\neth1\t00000000\t01010101\t0003\n";
    assert_eq!(
        parse_route_table(t),
        ["192.168.1.1".parse::<Ipv4Addr>().unwrap(), "10.0.0.1".parse().unwrap()],
        "the default routes, private gateways only"
    );
    let z = "0".repeat(32);
    let gw = "fe800000000000000000000000000001";
    let t6 = format!(
        "{z} 00 {z} 00 {gw} 00000064 00000001 00000000 00000003 eth0\n{z} 00 {z} 00 {z} ffffffff 00000001 00000000 00200200 lo\n2001:db8:: 20 {z} 00 {gw} 1 1 0 1 eth1\n"
    );
    assert_eq!(parse_route6(&t6), [("fe80::1".parse::<Ipv6Addr>().unwrap(), "eth0".to_string())]);
    let _ = gateway_guesses();
}
