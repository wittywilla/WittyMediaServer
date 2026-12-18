// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! UPnP IGD: finding the router with SSDP, reading its description, and calling its forwarding
//! and IPv6 firewall services with SOAP over a small HTTP/1.1 client of our own.

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
    sync::mpsc,
};

use super::{DESCRIPTION, LEASE_SECONDS, PortmapError, Proto};

/// A router's answers are small; anything else is not worth reading.
const MAX_BODY: usize = 256 << 10;

const SSDP_ADDR: &str = "239.255.255.250:1900";
const SSDP_TARGETS: [&str; 4] = [
    "urn:schemas-upnp-org:service:WANIPConnection:2",
    "urn:schemas-upnp-org:service:WANIPConnection:1",
    "urn:schemas-upnp-org:service:WANPPPConnection:1",
    "urn:schemas-upnp-org:device:InternetGatewayDevice:1",
];

/// A web address on the router: `http://host:port/path`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Url {
    host: String,
    port: u16,
    path: String,
}

impl Url {
    fn parse(s: &str) -> Option<Url> {
        let rest = s.strip_prefix("http://")?;
        let (auth, path) = match rest.find('/') {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        if auth.contains('@') || auth.is_empty() {
            return None;
        }
        let (host, port) = match auth.rsplit_once(':') {
            Some((h, p)) if !h.ends_with(':') || h.starts_with('[') => (h, p.parse().ok()?),
            _ => (auth, 80),
        };
        Some(Url { host: host.trim_start_matches('[').trim_end_matches(']').to_string(), port, path: path.to_string() })
    }

    fn same_host(&self, o: &Url) -> bool {
        self.host == o.host && self.port == o.port
    }

    /// Resolves a control address the router named against its description's address.
    fn join(&self, r: &str) -> Option<Url> {
        let r = r.trim();
        if r.starts_with("http://") {
            return Url::parse(r);
        }
        if r.contains("://") {
            return None;
        }
        let path = if r.starts_with('/') {
            r.to_string()
        } else {
            let dir = self.path.rsplit_once('/').map_or("", |(d, _)| d);
            format!("{dir}/{r}")
        };
        Some(Url { host: self.host.clone(), port: self.port, path })
    }
}

/// One HTTP exchange with a router; closes the connection afterwards.
async fn http(url: &Url, method: &str, headers: &[(&str, String)], body: &str) -> Result<(u16, Vec<u8>), PortmapError> {
    let work = async {
        let mut s = TcpStream::connect((url.host.as_str(), url.port)).await?;
        let host = if url.host.contains(':') {
            format!("[{}]:{}", url.host, url.port)
        } else {
            format!("{}:{}", url.host, url.port)
        };
        let mut req = format!(
            "{method} {} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nUser-Agent: {DESCRIPTION}\r\n",
            url.path
        );
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
        s.write_all(req.as_bytes()).await?;
        let mut raw = Vec::new();
        (&mut s).take((MAX_BODY + 8192) as u64).read_to_end(&mut raw).await?;
        Ok::<_, std::io::Error>(raw)
    };
    let raw = tokio::time::timeout(Duration::from_secs(4), work)
        .await
        .map_err(|_| PortmapError::new("the router did not answer in time"))??;
    parse_response(&raw).ok_or_else(|| PortmapError::new("the router's answer could not be read"))
}

/// Splits an HTTP response into its status and body, undoing chunked encoding.
fn parse_response(raw: &[u8]) -> Option<(u16, Vec<u8>)> {
    let end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..end]).ok()?;
    let mut lines = head.split("\r\n");
    let status: u16 = lines.next()?.split_whitespace().nth(1)?.parse().ok()?;
    let chunked = lines.any(|l| {
        l.split_once(':').is_some_and(|(k, v)| {
            k.eq_ignore_ascii_case("transfer-encoding") && v.to_ascii_lowercase().contains("chunked")
        })
    });
    let body = &raw[end + 4..];
    if !chunked {
        return Some((status, body.iter().copied().take(MAX_BODY).collect()));
    }
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        let nl = rest.windows(2).position(|w| w == b"\r\n")?;
        let size = usize::from_str_radix(std::str::from_utf8(&rest[..nl]).ok()?.split(';').next()?.trim(), 16).ok()?;
        rest = &rest[nl + 2..];
        if size == 0 {
            return Some((status, out));
        }
        if rest.len() < size || out.len() + size > MAX_BODY {
            return None;
        }
        out.extend_from_slice(&rest[..size]);
        rest = rest.get(size + 2..)?;
    }
}

// ----------------------------------------------------------------- a little XML

/// The content of every `<name>...</name>` in `xml`, in order.
fn blocks<'a>(xml: &'a str, name: &str) -> Vec<&'a str> {
    let (open, close) = (format!("<{name}>"), format!("</{name}>"));
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        rest = &rest[i + open.len()..];
        let Some(j) = rest.find(&close) else { break };
        out.push(&rest[..j]);
        rest = &rest[j + close.len()..];
    }
    out
}

fn text_of(xml: &str, name: &str) -> Option<String> {
    blocks(xml, name).first().map(|t| unescape(t.trim()))
}

fn unescape(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A service a router lists: its type and its control address.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Service {
    kind: String,
    control: String,
}

fn services(xml: &str) -> Vec<Service> {
    blocks(xml, "service")
        .into_iter()
        .filter_map(|s| Some(Service { kind: text_of(s, "serviceType")?, control: text_of(s, "controlURL")? }))
        .collect()
}

/// The service that can forward ports, preferring IP over PPP (a few routers list both, and only
/// the first really works).
fn wan_service(list: &[Service]) -> Option<&Service> {
    list.iter()
        .find(|s| s.kind.contains(":WANIPConnection:"))
        .or_else(|| list.iter().find(|s| s.kind.contains(":WANPPPConnection:")))
}

fn firewall_service(list: &[Service]) -> Option<&Service> {
    list.iter().find(|s| s.kind.contains(":WANIPv6FirewallControl:"))
}

/// The LOCATION of an SSDP answer.
pub fn ssdp_location(b: &[u8]) -> Option<String> {
    String::from_utf8_lossy(b).lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim().eq_ignore_ascii_case("location").then(|| v.trim().to_string())
    })
}

/// Anything on the network can answer a search, so the address it names must be the same private
/// machine that answered. Otherwise a device could send this server off to fetch addresses elsewhere.
fn check_location(location: &str, from: IpAddr) -> Option<Url> {
    let u = Url::parse(location)?;
    let host: IpAddr = u.host.parse().ok()?;
    let host = crate::net::clean(host);
    (host == crate::net::clean(from) && (crate::net::is_private(host) || host.is_loopback())).then_some(u)
}

/// A router's UPnP forwarding service, and its IPv6 firewall service if it has one.
#[derive(Debug)]
pub struct Upnp {
    control: Url,
    service: String,
    fw6: Option<(Url, String)>,
    local_ip: IpAddr,
}

/// A UPnP error number the router sent, in words.
fn upnp_error(code: u32) -> PortmapError {
    let msg = match code {
        718 => "another device on your network already uses that outside port".to_string(),
        725 => "the router only allows permanent mappings".to_string(),
        606 => "the router's settings don't allow this; look for a UPnP setting there".to_string(),
        c => format!("the router refused (UPnP error {c})"),
    };
    PortmapError { upnp_code: Some(code), ..PortmapError::new(msg) }
}

async fn soap(control: &Url, service: &str, action: &str, body: &str) -> Result<String, PortmapError> {
    let env = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{action} xmlns:u=\"{service}\">{body}</u:{action}></s:Body></s:Envelope>"
    );
    let (status, b) = http(
        control,
        "POST",
        &[
            ("Content-Type", "text/xml; charset=\"utf-8\"".to_string()),
            ("SOAPAction", format!("\"{service}#{action}\"")),
        ],
        &env,
    )
    .await?;
    let text = String::from_utf8_lossy(&b).into_owned();
    if status != 200 {
        if let Some(code) = text_of(&text, "errorCode").and_then(|c| c.parse().ok()) {
            return Err(upnp_error(code));
        }
        return Err(PortmapError::new(format!("the router answered {status}")));
    }
    Ok(text)
}

impl Upnp {
    /// Reads a router's description and finds its forwarding service. `from` is who answered the
    /// search, `local` this machine's address as that router sees it.
    pub async fn open_router(location: &str, from: IpAddr, local: IpAddr) -> Result<Upnp, PortmapError> {
        let bad = || PortmapError::new("not a router address");
        let u = check_location(location, from).ok_or_else(bad)?;
        let (status, body) = http(&u, "GET", &[], "").await?;
        if status != 200 {
            return Err(PortmapError::new(format!("the router answered {status}")));
        }
        let xml = String::from_utf8_lossy(&body).into_owned();
        let list = services(&xml);
        let svc = wan_service(&list).ok_or_else(|| PortmapError::new("this device doesn't forward ports"))?;
        let ctl = u
            .join(&svc.control)
            .filter(|c| c.same_host(&u))
            .ok_or_else(|| PortmapError::new("the router's description is not usable"))?;
        let mut me = Upnp { control: ctl, service: svc.kind.trim().to_string(), fw6: None, local_ip: local };
        if let Some(fw) = firewall_service(&list) {
            // Held to the same rule as the forwarding service: it stays on the router.
            if let Some(c) = u.join(&fw.control).filter(|c| c.same_host(&u)) {
                me.fw6 = Some((c, fw.kind.trim().to_string()));
            }
        }
        Ok(me)
    }

    /// The router has an IPv6 firewall service.
    pub fn has_firewall(&self) -> bool {
        self.fw6.is_some()
    }

    /// The router's outside address.
    pub async fn external_ip(&self) -> Result<IpAddr, PortmapError> {
        let b = soap(&self.control, &self.service, "GetExternalIPAddress", "").await?;
        let ip = text_of(&b, "NewExternalIPAddress")
            .ok_or_else(|| PortmapError::new("the router did not say its outside address"))?;
        ip.parse().map_err(|_| PortmapError::new("the router did not say its outside address"))
    }

    async fn add(&self, proto: Proto, external: u16, internal: u16, lease: u32) -> Result<(), PortmapError> {
        let body = format!(
            "<NewRemoteHost></NewRemoteHost><NewExternalPort>{external}</NewExternalPort><NewProtocol>{}</NewProtocol><NewInternalPort>{internal}</NewInternalPort><NewInternalClient>{}</NewInternalClient><NewEnabled>1</NewEnabled><NewPortMappingDescription>{DESCRIPTION}</NewPortMappingDescription><NewLeaseDuration>{lease}</NewLeaseDuration>",
            proto.upper(),
            escape(&self.local_ip.to_string())
        );
        soap(&self.control, &self.service, "AddPortMapping", &body).await.map(|_| ())
    }

    /// Forwards a port; some routers only allow permanent mappings, which then have no lease.
    pub async fn map(&self, proto: Proto, external: u16, internal: u16) -> Result<(u16, Duration), PortmapError> {
        match self.add(proto, external, internal, LEASE_SECONDS).await {
            Ok(()) => Ok((external, Duration::from_secs(u64::from(LEASE_SECONDS)))),
            Err(e) if e.upnp_code == Some(725) => {
                self.add(proto, external, internal, 0).await.map(|()| (external, Duration::ZERO))
            }
            Err(e) => Err(e),
        }
    }

    /// Removes a mapping.
    pub async fn unmap(&self, proto: Proto, external: u16) -> Result<(), PortmapError> {
        let body = format!(
            "<NewRemoteHost></NewRemoteHost><NewExternalPort>{external}</NewExternalPort><NewProtocol>{}</NewProtocol>",
            proto.upper()
        );
        soap(&self.control, &self.service, "DeletePortMapping", &body).await.map(|_| ())
    }

    /// Opens the router's IPv6 firewall for `addr:port`, from anywhere (a "pinhole"). The lease
    /// is an hour: one left behind by a crash doesn't stay long.
    pub async fn open(&self, proto: Proto, addr: Ipv6Addr, port: u16) -> Result<(String, Duration), PortmapError> {
        let (c, s) = self.fw6.as_ref().ok_or_else(|| PortmapError::new("the router has no IPv6 firewall control"))?;
        let body = format!(
            "<RemoteHost></RemoteHost><RemotePort>0</RemotePort><InternalClient>{addr}</InternalClient><InternalPort>{port}</InternalPort><Protocol>{}</Protocol><LeaseTime>{LEASE_SECONDS}</LeaseTime>",
            proto.number()
        );
        let b = soap(c, s, "AddPinhole", &body).await?;
        let id = text_of(&b, "UniqueID")
            .filter(|i| !i.is_empty() && i.bytes().all(|c| c.is_ascii_digit()))
            .ok_or_else(|| PortmapError::new("the router did not name the opening it made"))?;
        Ok((id, Duration::from_secs(u64::from(LEASE_SECONDS))))
    }

    /// Closes an opening made by [`Upnp::open`].
    pub async fn shut(&self, id: &str) -> Result<(), PortmapError> {
        let Some((c, s)) = self.fw6.as_ref() else { return Ok(()) };
        if id.is_empty() {
            return Ok(());
        }
        if id.parse::<u32>().is_err() {
            return Err(PortmapError::new("not an opening this router made"));
        }
        soap(c, s, "DeletePinhole", &format!("<UniqueID>{id}</UniqueID>")).await.map(|_| ())
    }
}

/// Asks the local network for a router (SSDP) from each private network this machine is on, and
/// reads the description of the ones that answer.
pub(crate) async fn discover() -> Result<Upnp, PortmapError> {
    let ips = crate::ifaces::private_ipv4s();
    if ips.is_empty() {
        return Err(PortmapError::no_router());
    }
    let (tx, mut rx) = mpsc::channel::<(String, IpAddr, IpAddr)>(16);
    let mut tasks = Vec::new();
    for ip in ips {
        let tx = tx.clone();
        tasks.push(tokio::spawn(async move { ssdp_search(ip, tx).await }));
    }
    drop(tx);
    let mut seen: Vec<String> = Vec::new();
    let found = tokio::time::timeout(Duration::from_millis(2500), async {
        while let Some((loc, from, local)) = rx.recv().await {
            if seen.contains(&loc) {
                continue;
            }
            seen.push(loc.clone());
            if let Ok(u) = Upnp::open_router(&loc, from, local).await {
                return Some(u);
            }
        }
        None
    })
    .await
    .ok()
    .flatten();
    for t in tasks {
        t.abort();
    }
    found.ok_or_else(PortmapError::no_router)
}

async fn ssdp_search(local: Ipv4Addr, out: mpsc::Sender<(String, IpAddr, IpAddr)>) {
    let Ok(sock) = UdpSocket::bind(SocketAddr::new(IpAddr::V4(local), 0)).await else { return };
    let Ok(dest) = SSDP_ADDR.parse::<SocketAddr>() else { return };
    for t in SSDP_TARGETS {
        let msg =
            format!("M-SEARCH * HTTP/1.1\r\nHOST: {SSDP_ADDR}\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {t}\r\n\r\n");
        let _ = sock.send_to(msg.as_bytes(), dest).await;
    }
    let mut buf = vec![0u8; 2048];
    while let Ok((n, from)) = sock.recv_from(&mut buf).await {
        if let Some(loc) = ssdp_location(&buf[..n])
            && out.send((loc, from.ip(), IpAddr::V4(local))).await.is_err()
        {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_must_be_the_router_itself() {
        let from: IpAddr = "192.168.1.1".parse().unwrap();
        assert!(check_location("http://192.168.1.1:5000/desc.xml", from).is_some());
        assert!(check_location("http://192.168.1.2:5000/desc.xml", from).is_none(), "another machine");
        assert!(check_location("http://8.8.8.8/desc.xml", "8.8.8.8".parse().unwrap()).is_none(), "not private");
        assert!(check_location("https://192.168.1.1/desc.xml", from).is_none(), "not http");
        assert!(check_location("http://router.lan/desc.xml", from).is_none(), "a name");
    }

    #[test]
    fn control_address_stays_on_the_router() {
        let u = Url::parse("http://192.168.1.1:5000/rootDesc.xml").unwrap();
        assert!(u.join("/ctl/IPConn").is_some_and(|c| c.same_host(&u)));
        assert!(u.join("http://192.168.1.1:5000/x").is_some_and(|c| c.same_host(&u)));
        assert!(!u.join("http://10.0.0.9:5000/x").is_some_and(|c| c.same_host(&u)));
        assert!(u.join("ftp://x/y").is_none());
        assert_eq!(u.join("ctl").unwrap().path, "/ctl");
    }

    #[test]
    fn ssdp_answer_location() {
        let a = b"HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=120\r\nLocation: http://192.168.1.1:5000/rootDesc.xml\r\nST: x\r\n\r\n";
        assert_eq!(ssdp_location(a).as_deref(), Some("http://192.168.1.1:5000/rootDesc.xml"));
        assert_eq!(ssdp_location(b"nothing"), None);
    }

    #[test]
    fn chunked_answers_are_read() {
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        assert_eq!(parse_response(raw), Some((200, b"hello world".to_vec())));
    }

    #[test]
    fn prefers_ip_over_ppp() {
        let xml = "<service><serviceType>urn:x:service:WANPPPConnection:1</serviceType><controlURL>/ppp</controlURL></service><service><serviceType>urn:x:service:WANIPConnection:1</serviceType><controlURL>/ip</controlURL></service>";
        let l = services(xml);
        assert_eq!(wan_service(&l).unwrap().control, "/ip");
    }
}
