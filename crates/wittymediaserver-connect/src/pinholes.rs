// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Opening the home router's IPv6 firewall, so devices outside can reach this computer.
//!
//! IPv6 needs no address translation, but a home router still refuses connections that come from outside. Routers
//! that speak UPnP can be asked to let one address and port through. That opening is called a pinhole. This file asks
//! for one pinhole per global IPv6 address of this computer, for both UDP and TCP, and asks again before each one
//! runs out. When the helper stops, `Pinholes::close` removes them again.

use std::{
    net::{Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper_util::client::legacy::Client;
use igd_next::{
    SearchOptions,
    aio::{Provider, tokio::Tokio},
};
use xmltree::Element;

/// How long an opening is asked to stay, in seconds. An hour means one left behind by a crash does not stay long.
const LEASE_SECONDS: u32 = 3600;
/// How often the openings are renewed, well before the lease ends.
const RENEW_EVERY: Duration = Duration::from_secs(50 * 60);
/// How long the search for the router may take.
const SEARCH_WAIT: Duration = Duration::from_secs(10);
/// How long the router has to answer one request.
const REQUEST_WAIT: Duration = Duration::from_secs(5);
/// How long to wait before looking for the router again, when it did not answer or there was nothing to open.
const RETRY_SOON: Duration = Duration::from_secs(10 * 60);
/// How long to wait before looking again, when the router has no IPv6 firewall control at all.
const RETRY_LATER: Duration = Duration::from_secs(60 * 60);
/// How long closing the openings may take in all.
const CLOSE_WAIT: Duration = Duration::from_secs(3);
/// The most of the router's description that is read.
const MAX_DESCRIPTION: usize = 64 << 10;
/// The most addresses of this computer that get an opening.
const MAX_ADDRESSES: usize = 4;
/// The number of UDP in an IPv6 header.
const UDP: u8 = 17;
/// The number of TCP in an IPv6 header.
const TCP: u8 = 6;

/// How the IPv6 openings stand, for the status the server shows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PinholeReport {
    /// How many openings the router has made for this computer now.
    pub open: u32,
    /// What went wrong, in words people can read. Empty when nothing did.
    pub error: String,
}

/// One opening the router made, with what is needed to close it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// The address the router takes requests at for this firewall.
    pub control: String,
    /// The kind of service it is, as the router named it.
    pub service: String,
    /// The number the router gave this opening.
    pub id: String,
}

/// The router's IPv6 firewall service: where to talk to it, and what to call it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Firewall {
    /// The full address requests go to.
    control: String,
    /// The service type, as the router wrote it.
    service: String,
}

/// Keeps IPv6 openings in the router and remembers them so they can be closed.
#[derive(Debug, Clone, Default)]
pub struct Pinholes {
    opened: Arc<Mutex<Vec<Opened>>>,
}

impl Pinholes {
    /// Starts with no openings.
    #[must_use]
    pub fn new() -> Pinholes {
        Pinholes::default()
    }

    /// Keeps the router's IPv6 firewall open for `port` (UDP and TCP) on each of this computer's global IPv6
    /// addresses. Renews before each lease ends. Never returns: stop it by dropping or aborting the task.
    /// `report` is called whenever the count or the error changes.
    pub async fn keep_open(&self, port: u16, report: impl Fn(PinholeReport) + Send + 'static) {
        let mut firewall: Option<Firewall> = None;
        let mut last: Option<PinholeReport> = None;
        loop {
            let (now, wait) = self.round(port, &mut firewall).await;
            if last.as_ref() != Some(&now) {
                report(now.clone());
                last = Some(now);
            }
            tokio::time::sleep(wait).await;
        }
    }

    /// Closes every opening made so far. Best effort, and over within three seconds.
    pub async fn close(&self) {
        let old = std::mem::take(&mut *self.list());
        let all = old.iter().map(delete);
        let _ = tokio::time::timeout(CLOSE_WAIT, futures::future::join_all(all)).await;
    }

    fn list(&self) -> MutexGuard<'_, Vec<Opened>> {
        self.opened.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One pass: finds the router if needed, opens what is wanted, and says how long to wait until the next pass.
    async fn round(&self, port: u16, firewall: &mut Option<Firewall>) -> (PinholeReport, Duration) {
        if firewall.is_none() {
            match find_firewall().await {
                Ok(found) => *firewall = Some(found),
                Err(failure) => return (failure.report(), failure.wait),
            }
        }
        let Some(fw) = firewall.as_ref() else {
            return (PinholeReport::default(), RETRY_SOON);
        };
        let addresses = global_addresses();
        if addresses.is_empty() {
            self.drop_all().await;
            let error = "This computer has no IPv6 address the internet can reach.".to_owned();
            return (PinholeReport { open: 0, error }, RETRY_SOON);
        }
        let report = self.renew(fw, &addresses, port).await;
        if report.open == 0 {
            // The router may have changed: look for it again next time.
            *firewall = None;
        }
        let wait = if report.error.is_empty() { RENEW_EVERY } else { RETRY_SOON };
        (report, wait)
    }

    /// Asks for fresh openings, then removes the old ones.
    async fn renew(&self, fw: &Firewall, addresses: &[Ipv6Addr], port: u16) -> PinholeReport {
        let old = self.list().clone();
        let mut open = 0;
        let mut error = String::new();
        for address in addresses {
            for protocol in [UDP, TCP] {
                match add(fw, *address, port, protocol).await {
                    Ok(made) => {
                        self.list().push(made);
                        open += 1;
                    }
                    Err(words) if error.is_empty() => error = words,
                    Err(_) => {}
                }
            }
        }
        for gone in &old {
            delete(gone).await;
        }
        self.list().retain(|o| !old.contains(o));
        PinholeReport { open, error }
    }

    async fn drop_all(&self) {
        let old = std::mem::take(&mut *self.list());
        for gone in &old {
            delete(gone).await;
        }
    }
}

/// Why the router could not be used, and when to try again.
struct Failure {
    words: &'static str,
    wait: Duration,
}

impl Failure {
    fn report(&self) -> PinholeReport {
        PinholeReport { open: 0, error: self.words.to_owned() }
    }
}

/// Looks for the router and its IPv6 firewall service.
async fn find_firewall() -> Result<Firewall, Failure> {
    let options = SearchOptions { timeout: Some(SEARCH_WAIT), ..SearchOptions::default() };
    let gateway = igd_next::aio::tokio::search_gateway(options)
        .await
        .map_err(|_| Failure { words: "The router didn't answer to UPnP.", wait: RETRY_SOON })?;
    let no_firewall = Failure { words: "The router has no IPv6 firewall control.", wait: RETRY_LATER };
    let Ok(description) = fetch_description(gateway.addr, &gateway.root_url).await else {
        return Err(no_firewall);
    };
    firewall_in(&description, gateway.addr).ok_or(no_firewall)
}

/// Reads the router's description, at most 64 KiB of it, within five seconds.
async fn fetch_description(addr: SocketAddr, path: &str) -> Result<Bytes, String> {
    let uri = format!("http://{addr}{path}").parse().map_err(|_| "bad address".to_owned())?;
    let client: Client<_, Empty<Bytes>> = Client::builder(hyper_util::rt::TokioExecutor::new()).build_http();
    let read = async {
        let answer = client.get(uri).await.map_err(|e| e.to_string())?;
        let body = Limited::new(answer.into_body(), MAX_DESCRIPTION);
        body.collect().await.map(http_body_util::Collected::to_bytes).map_err(|e| e.to_string())
    };
    tokio::time::timeout(REQUEST_WAIT, read).await.map_err(|_| "timed out".to_owned())?
}

/// Finds the IPv6 firewall service in a router's description. A relative control address is joined onto the router.
fn firewall_in(description: &[u8], gateway: SocketAddr) -> Option<Firewall> {
    let root = Element::parse(description).ok()?;
    let (service, control) = find_service(&root)?;
    let control = if control.starts_with("http://") || control.starts_with("https://") {
        control
    } else if control.starts_with('/') {
        format!("http://{gateway}{control}")
    } else {
        format!("http://{gateway}/{control}")
    };
    Some(Firewall { control, service })
}

/// Searches every level of the description for the IPv6 firewall service. Gives its type and control address.
fn find_service(element: &Element) -> Option<(String, String)> {
    if element.name == "service" {
        let kind = child_text(element, "serviceType");
        let control = child_text(element, "controlURL");
        if let (Some(kind), Some(control)) = (kind, control)
            && kind.contains(":WANIPv6FirewallControl:")
        {
            return Some((kind, control));
        }
    }
    element.children.iter().filter_map(|n| n.as_element()).find_map(find_service)
}

fn child_text(element: &Element, name: &str) -> Option<String> {
    let text = element.get_child(name)?.get_text()?;
    Some(text.trim().to_owned())
}

/// Wraps an action for the router's firewall service in a SOAP envelope.
fn envelope(service: &str, action: &str, arguments: &str) -> String {
    let service = escape(service);
    format!(
        "<?xml version=\"1.0\"?>\n<s:Envelope s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\" \
         xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body><u:{action} xmlns:u=\"{service}\">\
         {arguments}</u:{action}></s:Body></s:Envelope>"
    )
}

/// The request that opens `address`:`port` for one protocol, from anywhere.
fn add_pinhole_envelope(service: &str, address: Ipv6Addr, port: u16, protocol: u8) -> String {
    let arguments = format!(
        "<RemoteHost></RemoteHost><RemotePort>0</RemotePort><InternalClient>{}</InternalClient>\
         <InternalPort>{port}</InternalPort><Protocol>{protocol}</Protocol><LeaseTime>{LEASE_SECONDS}</LeaseTime>",
        escape(&address.to_string())
    );
    envelope(service, "AddPinhole", &arguments)
}

/// The request that closes an opening by its number.
fn delete_pinhole_envelope(service: &str, id: &str) -> String {
    envelope(service, "DeletePinhole", &format!("<UniqueID>{}</UniqueID>", escape(id)))
}

/// Makes text safe to put between XML tags or inside a quoted value.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            other => out.push(other),
        }
    }
    out
}

/// Finds the text of the first element with this name, at any depth.
fn text_of(element: &Element, name: &str) -> Option<String> {
    if element.name == name {
        return element.get_text().map(|t| t.trim().to_owned());
    }
    element.children.iter().filter_map(|n| n.as_element()).find_map(|c| text_of(c, name))
}

/// The number the router gave a new opening, when its answer has one made of digits.
fn parse_unique_id(answer: &str) -> Option<String> {
    let id = text_of(&Element::parse(answer.as_bytes()).ok()?, "UniqueID")?;
    (!id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// The router's own words about why it refused, when its answer has them.
fn parse_error_description(answer: &str) -> Option<String> {
    let words = text_of(&Element::parse(answer.as_bytes()).ok()?, "errorDescription")?;
    (!words.is_empty()).then_some(words)
}

/// Sends one request to the router, within five seconds. Gives the router's answer.
async fn send(fw: &Firewall, action: &str, body: &str) -> Result<String, String> {
    let header = format!("\"{}#{action}\"", fw.service);
    let sent = <Tokio as Provider>::send_async(&fw.control, &header, body);
    match tokio::time::timeout(REQUEST_WAIT, sent).await {
        Ok(Ok(answer)) => Ok(answer),
        Ok(Err(e)) => Err(format!("The router could not be reached: {e}")),
        Err(_) => Err("The router took too long to answer.".to_owned()),
    }
}

/// Opens one address, port and protocol.
async fn add(fw: &Firewall, address: Ipv6Addr, port: u16, protocol: u8) -> Result<Opened, String> {
    let body = add_pinhole_envelope(&fw.service, address, port, protocol);
    let answer = send(fw, "AddPinhole", &body).await?;
    match parse_unique_id(&answer) {
        Some(id) => Ok(Opened { control: fw.control.clone(), service: fw.service.clone(), id }),
        None => Err(parse_error_description(&answer)
            .unwrap_or_else(|| "The router did not name the opening it made.".to_owned())),
    }
}

/// Closes one opening. The router may already have forgotten it, so failure is not reported.
async fn delete(opened: &Opened) {
    let fw = Firewall { control: opened.control.clone(), service: opened.service.clone() };
    let body = delete_pinhole_envelope(&opened.service, &opened.id);
    let _ = send(&fw, "DeletePinhole", &body).await;
}

/// True when the internet can reach the address: an ordinary global one, not for this machine or this network only.
fn is_global(address: Ipv6Addr) -> bool {
    let first = address.segments()[0];
    let second = address.segments()[1];
    let global_unicast = first & 0xe000 == 0x2000;
    let documentation = first == 0x2001 && second == 0x0db8;
    global_unicast && !documentation && !address.is_multicast() && !address.is_loopback()
}

/// This computer's global IPv6 addresses, at most four.
fn global_addresses() -> Vec<Ipv6Addr> {
    let Ok(interfaces) = if_addrs::get_if_addrs() else {
        return Vec::new();
    };
    let found = interfaces.iter().filter_map(|i| match i.addr {
        if_addrs::IfAddr::V6(ref v6) if is_global(v6.ip) => Some(v6.ip),
        _ => None,
    });
    let mut list = Vec::new();
    for address in found {
        if !list.contains(&address) && list.len() < MAX_ADDRESSES {
            list.push(address);
        }
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESCRIPTION: &str = r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <device>
    <deviceType>urn:schemas-upnp-org:device:InternetGatewayDevice:1</deviceType>
    <deviceList>
      <device>
        <deviceType>urn:schemas-upnp-org:device:WANDevice:1</deviceType>
        <serviceList>
          <service>
            <serviceType>urn:schemas-upnp-org:service:WANCommonInterfaceConfig:1</serviceType>
            <controlURL>/ctl/common</controlURL>
          </service>
        </serviceList>
        <deviceList>
          <device>
            <serviceList>
              <service>
                <serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType>
                <controlURL>/ctl/ip</controlURL>
              </service>
              <service>
                <serviceType>urn:schemas-upnp-org:service:WANIPv6FirewallControl:1</serviceType>
                <controlURL>/ctl/fw6</controlURL>
              </service>
            </serviceList>
          </device>
        </deviceList>
      </device>
    </deviceList>
  </device>
</root>"#;

    const FW: &str = "urn:schemas-upnp-org:service:WANIPv6FirewallControl:1";

    fn gateway() -> SocketAddr {
        SocketAddr::from(([192, 168, 1, 1], 5000))
    }

    #[test]
    fn finds_the_firewall_service_deep_in_the_description() {
        let fw = firewall_in(DESCRIPTION.as_bytes(), gateway());
        assert_eq!(
            fw,
            Some(Firewall { control: "http://192.168.1.1:5000/ctl/fw6".to_owned(), service: FW.to_owned() })
        );
    }

    #[test]
    fn keeps_an_absolute_control_address() {
        let xml = DESCRIPTION.replace("/ctl/fw6", "http://192.168.1.1:49000/fw6");
        let fw = firewall_in(xml.as_bytes(), gateway());
        assert_eq!(fw.map(|f| f.control), Some("http://192.168.1.1:49000/fw6".to_owned()));
    }

    #[test]
    fn no_firewall_service_gives_nothing() {
        let xml = DESCRIPTION.replace("WANIPv6FirewallControl", "Other");
        assert_eq!(firewall_in(xml.as_bytes(), gateway()), None);
        assert_eq!(firewall_in(b"not xml", gateway()), None);
    }

    #[test]
    fn add_envelope_has_the_address_port_protocol_and_lease() {
        let address: Ipv6Addr = "2001:1234::5".parse().unwrap_or(Ipv6Addr::LOCALHOST);
        let body = add_pinhole_envelope(FW, address, 4242, 17);
        assert!(body.contains(&format!("<u:AddPinhole xmlns:u=\"{FW}\">")));
        assert!(body.contains("<InternalClient>2001:1234::5</InternalClient>"));
        assert!(body.contains("<InternalPort>4242</InternalPort>"));
        assert!(body.contains("<Protocol>17</Protocol>"));
        assert!(body.contains("<LeaseTime>3600</LeaseTime>"));
        assert!(body.contains("<RemotePort>0</RemotePort>"));
        assert!(Element::parse(body.as_bytes()).is_ok());
    }

    #[test]
    fn text_put_in_envelopes_is_escaped() {
        assert_eq!(escape("a<b>&\"'"), "a&lt;b&gt;&amp;&quot;&apos;");
        let body = delete_pinhole_envelope(FW, "1<2");
        assert!(body.contains("<UniqueID>1&lt;2</UniqueID>"));
    }

    #[test]
    fn reads_the_unique_id() {
        let answer = r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body>
            <u:AddPinholeResponse xmlns:u="urn:schemas-upnp-org:service:WANIPv6FirewallControl:1">
            <UniqueID> 17 </UniqueID></u:AddPinholeResponse></s:Body></s:Envelope>"#;
        assert_eq!(parse_unique_id(answer), Some("17".to_owned()));
        assert_eq!(parse_unique_id("<a><UniqueID>x1</UniqueID></a>"), None);
        assert_eq!(parse_unique_id("<a></a>"), None);
        assert_eq!(parse_unique_id("junk"), None);
    }

    #[test]
    fn reads_the_routers_words_from_a_fault() {
        let fault = r#"<s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body><s:Fault>
            <faultstring>UPnPError</faultstring><detail><UPnPError xmlns="urn:schemas-upnp-org:control-1-0">
            <errorCode>606</errorCode><errorDescription>Action not authorized</errorDescription>
            </UPnPError></detail></s:Fault></s:Body></s:Envelope>"#;
        assert_eq!(parse_error_description(fault), Some("Action not authorized".to_owned()));
        assert_eq!(parse_unique_id(fault), None);
        assert_eq!(parse_error_description("<a/>"), None);
    }

    #[test]
    fn only_global_addresses_pass() {
        let yes = |s: &str| s.parse::<Ipv6Addr>().is_ok_and(is_global);
        assert!(yes("2a02:1234:5678::1"));
        assert!(yes("2001:4860:4860::8888"));
        assert!(!yes("::1"));
        assert!(!yes("::"));
        assert!(!yes("fe80::1"));
        assert!(!yes("fd12:3456::1"));
        assert!(!yes("fc00::1"));
        assert!(!yes("2001:db8::1"));
        assert!(!yes("ff02::1"));
    }
}
