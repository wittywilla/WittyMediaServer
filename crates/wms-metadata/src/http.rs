// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The real [`Fetch`]: the program's one HTTP client (`wms-net`), made to reach the internet only.
//!
//! * Every connect resolves the name itself and refuses private, loopback, link-local and other
//!   non-internet addresses, so a service (or a picture address) cannot aim the server at the
//!   home network. Addresses written as numbers are checked before connecting.
//! * Redirects are off unless the request's [`crate::limits::Limits`] ask for them; then at most
//!   [`crate::limits::MAX_REDIRECTS`] are followed, `https` only, and each hop is checked again.
//! * Answers are read up to the request's cap and no further.
//! * The system's proxy settings and certificates are used, as everywhere else in the program.
//!   A name sent through a proxy is looked up by the proxy, so only addresses written as numbers
//!   are checked then. Nothing is logged with an address.
//!
//! A custom agent is the owner's own service, often on the home network: a request marked
//! `trusted_host` may reach a private address, and never follows a redirect.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use wms_net::{AddressFilter, Client, Options, Redirects};

use crate::fetch::{BoxFuture, Fetch, FetchError, Method, Request, Response};
use crate::limits::MAX_REDIRECTS;

/// Whether the owner's own service (a lyrics mirror) may be at this address: the internet or the home network, but
/// never link-local (where cloud metadata lives), multicast or unspecified, nor an IPv6 address that carries one.
pub fn is_home_or_public_ip(ip: IpAddr) -> bool {
    wms_net::is_owner_reachable(ip)
}

/// Whether an address is one on the public internet.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => public_v6(a),
    }
}

fn public_v4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_loopback()
        || a.is_private()
        || a.is_link_local()
        || a.is_unspecified()
        || a.is_broadcast()
        || a.is_multicast()
        || a.is_documentation()
        || o[0] == 0
        || (o[0] == 100 && (64..128).contains(&o[1])) // carrier-grade NAT
        || (o[0] == 192 && o[1] == 0 && o[2] == 0) // protocol assignments
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19)) // benchmarking
        || o[0] >= 240)
}

fn public_v6(a: Ipv6Addr) -> bool {
    if let Some(v4) = a.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = a.segments();
    !(a.is_loopback()
        || a.is_unspecified()
        || a.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 // unique local
        || (s[0] & 0xffc0) == 0xfe80 // link-local
        || (s[0] & 0xffc0) == 0xfec0 // site-local, as unique local once was
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        || s[..6] == [0; 6] // an IPv4 address in its old form
        || s[0] == 0x2002 || (s[0] == 0x2001 && s[1] == 0) // 6to4 and Teredo carry an IPv4 address
        || (s[0] == 0x64 && s[1] == 0xff9b)) // NAT64 can reach IPv4 private space
}

/// The server's [`Fetch`].
pub struct HttpFetch {
    strict: Client,
    trusted: Client,
}

/// Builds one client. `guarded` limits it to internet addresses.
fn client(guarded: bool, user_agent: &str) -> Result<Client, FetchError> {
    let mut options = Options::new(user_agent);
    options.connect_timeout = Duration::from_secs(15);
    if guarded {
        options.address_filter = Some(AddressFilter::new(is_public_ip));
    }
    Client::new(options).map_err(|e| FetchError::Network(e.to_string()))
}

/// Says why a request failed, in the words of [`FetchError`]. The text never holds the address.
fn map_err(e: wms_net::Error) -> FetchError {
    use wms_net::Error as E;
    match e {
        E::Timeout => FetchError::Timeout,
        E::TooLarge => FetchError::TooBig,
        E::RedirectRefused | E::AddressRefused | E::BadAddress(_) => FetchError::Refused,
        other => FetchError::Network(other.to_string()),
    }
}

impl HttpFetch {
    /// Builds the clients. `user_agent` is sent unless a request sets its own.
    pub fn new(user_agent: &str) -> Result<Self, FetchError> {
        Ok(HttpFetch { strict: client(true, user_agent)?, trusted: client(false, user_agent)? })
    }

    /// For an address the owner typed for a service of their own, often on the home network: it may reach private
    /// and loopback addresses, and nothing [`is_home_or_public_ip`] refuses.
    pub fn home_network(user_agent: &str) -> Result<Self, FetchError> {
        let build = || {
            let mut options = Options::new(user_agent);
            options.connect_timeout = Duration::from_secs(10);
            options.address_filter = Some(AddressFilter::new(is_home_or_public_ip));
            Client::new(options).map_err(|e| FetchError::Network(e.to_string()))
        };
        Ok(HttpFetch { strict: build()?, trusted: build()? })
    }

    /// Both clients may reach this machine, so tests can use a server on the loopback.
    #[cfg(test)]
    fn unguarded(user_agent: &str) -> Result<Self, FetchError> {
        Ok(HttpFetch { strict: client(false, user_agent)?, trusted: client(false, user_agent)? })
    }

    async fn run(&self, req: Request) -> Result<Response, FetchError> {
        let uri: http::Uri = req.url.parse().map_err(|_| FetchError::Refused)?;
        if !matches!(uri.scheme_str(), Some("http" | "https")) {
            return Err(FetchError::Refused);
        }
        let method = match req.method {
            Method::Get => http::Method::GET,
            Method::Post => http::Method::POST,
        };
        let mut out = wms_net::Request::new(method, uri);
        for (k, v) in &req.headers {
            out = out.header(k, v);
        }
        if let (Method::Post, Some(bytes)) = (req.method, &req.body) {
            out = out.body(bytes.clone());
        }
        if req.follow_redirects && !req.trusted_host {
            out = out.follow(Redirects::new(MAX_REDIRECTS, |next| next.scheme_str() == Some("https")));
        }
        let client = if req.trusted_host { &self.trusted } else { &self.strict };
        let res = client.send(out).await.map_err(map_err)?;
        let status = res.status().as_u16();
        let headers: Vec<(String, String)> = res
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_ascii_lowercase(), v.to_string())))
            .collect();
        let body = res.read_all(req.max_bytes as u64).await.map_err(map_err)?;
        Ok(Response { status, headers, body })
    }
}

impl Fetch for HttpFetch {
    fn fetch(&self, req: Request) -> BoxFuture<'_, Result<Response, FetchError>> {
        Box::pin(async move {
            let limit = req.timeout;
            match tokio::time::timeout(limit, self.run(req)).await {
                Ok(r) => r,
                Err(_) => Err(FetchError::Timeout),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A loopback server that answers its first connection with `answer`, then closes.
    async fn serve_once(answer: Vec<u8>) -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = l.accept().await {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(&answer).await;
            }
        });
        port
    }

    #[test]
    fn only_internet_addresses_pass() {
        for bad in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.0.9",
            "172.16.5.5",
            "169.254.1.1",
            "0.0.0.0",
            "100.64.0.1",
            "::1",
            "fe80::1",
            "fd12::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "ff02::1",
        ] {
            assert!(!is_public_ip(bad.parse().unwrap()), "{bad} must be refused");
        }
        for good in ["8.8.8.8", "93.184.216.34", "2606:4700::1111"] {
            assert!(is_public_ip(good.parse().unwrap()), "{good} must pass");
        }
    }

    #[tokio::test]
    async fn numeric_private_addresses_are_refused_before_connecting() {
        let f = HttpFetch::new("test").unwrap();
        for u in
            ["http://127.0.0.1:1/x", "http://[::1]/x", "http://10.0.0.5/x", "ftp://example.com/x", "file:///etc/passwd"]
        {
            assert!(matches!(f.fetch(Request::get(u)).await, Err(FetchError::Refused)), "{u}");
        }
    }

    #[tokio::test]
    async fn names_that_resolve_to_this_machine_are_refused() {
        let f = HttpFetch::new("test").unwrap();
        let r = f.fetch(Request::get("http://localhost:9/x")).await;
        assert!(matches!(r, Err(FetchError::Refused)), "{r:?}");
    }

    #[tokio::test]
    async fn an_owner_agent_may_be_on_this_machine() {
        let port = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_vec()).await;
        let f = HttpFetch::new("test").unwrap();
        let mut r = Request::get(format!("http://localhost:{port}/agent"));
        assert!(matches!(f.fetch(r.clone()).await, Err(FetchError::Refused)));
        r.trusted_host = true;
        let ok = f.fetch(r).await.unwrap();
        assert_eq!(ok.status, 200);
        assert_eq!(ok.body, b"{}");
    }

    #[tokio::test]
    async fn the_home_network_fetch_reaches_home_but_not_link_local() {
        let port = serve_once(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}".to_vec()).await;
        let f = HttpFetch::home_network("test").unwrap();
        assert_eq!(f.fetch(Request::get(format!("http://localhost:{port}/"))).await.unwrap().body, b"{}");
        for u in ["http://169.254.169.254/x", "http://[::ffff:169.254.169.254]/x", "http://[64:ff9b::a9fe:a9fe]/x"] {
            assert!(matches!(f.fetch(Request::get(u)).await, Err(FetchError::Refused)), "{u}");
        }
    }

    #[tokio::test]
    async fn an_announced_length_over_the_cap_is_refused() {
        let mut answer = b"HTTP/1.1 200 OK\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n".to_vec();
        answer.extend_from_slice(&[b'x'; 5000]);
        let port = serve_once(answer).await;
        let f = HttpFetch::unguarded("test").unwrap();
        let r = Request::get(format!("http://localhost:{port}/big")).max_bytes(100);
        assert!(matches!(f.fetch(r).await, Err(FetchError::TooBig)));
    }

    #[tokio::test]
    async fn a_body_that_outgrows_the_cap_while_streaming_is_refused() {
        // No announced length: the cap is counted as the pieces arrive.
        let mut answer = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
        answer.extend_from_slice(&[b'x'; 5000]);
        let port = serve_once(answer).await;
        let f = HttpFetch::unguarded("test").unwrap();
        let r = Request::get(format!("http://localhost:{port}/big")).max_bytes(100);
        assert!(matches!(f.fetch(r).await, Err(FetchError::TooBig)));
    }

    #[tokio::test]
    async fn a_redirect_is_just_an_answer_unless_followed() {
        let port = serve_once(
            b"HTTP/1.1 302 Found\r\nLocation: https://example.test/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_vec(),
        )
        .await;
        let f = HttpFetch::unguarded("test").unwrap();
        let r = f.fetch(Request::get(format!("http://localhost:{port}/a"))).await.unwrap();
        assert_eq!(r.status, 302);
        assert_eq!(r.header("location"), Some("https://example.test/"));
    }

    #[tokio::test]
    async fn a_redirect_to_a_plain_http_address_is_refused() {
        let port = serve_once(
            b"HTTP/1.1 302 Found\r\nLocation: http://example.test/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_vec(),
        )
        .await;
        let f = HttpFetch::unguarded("test").unwrap();
        let r = Request::get(format!("http://localhost:{port}/a")).limits(crate::limits::PICTURE);
        assert!(matches!(f.fetch(r).await, Err(FetchError::Refused)));
    }
}
