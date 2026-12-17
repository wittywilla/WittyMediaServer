// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The real [`Fetch`]: `reqwest` with rustls, made to reach the internet only.
//!
//! * Every connect resolves the name itself and refuses private, loopback, link-local and other
//!   non-internet addresses, so a service (or a picture address) cannot aim the server at the
//!   home network. Addresses written as numbers are checked before connecting.
//! * Redirects are followed by hand, at most four, and each hop is checked again.
//! * Answers are read up to a cap (20 MiB by default) and no further.
//! * No proxy is used and nothing is logged with an address.
//!
//! A custom agent is the owner's own service, often on the home network: a request marked
//! `trusted_host` may reach a private address on its first hop only.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Once};
use std::time::Duration;

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

use crate::fetch::{BoxFuture, Fetch, FetchError, Method, Request, Response};

const MAX_REDIRECTS: usize = 4;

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
        || (s[0] == 0x2001 && s[1] == 0x0db8) // documentation
        || (s[0] == 0x64 && s[1] == 0xff9b)) // NAT64 can reach IPv4 private space
}

#[derive(Debug)]
struct RefusedAddress;
impl std::fmt::Display for RefusedAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("refusing to connect: not an address on the internet")
    }
}
impl std::error::Error for RefusedAddress {}

/// Looks names up and drops every address that isn't on the internet. Checking where the
/// connection is made, not before, means a name cannot change its answer between check and use.
struct GuardResolver {
    allow_private: bool,
}

impl Resolve for GuardResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let allow_private = self.allow_private;
        let host = name.as_str().to_string();
        Box::pin(async move {
            let found = tokio::net::lookup_host((host.as_str(), 0)).await?;
            let list: Vec<SocketAddr> = found.filter(|a| allow_private || is_public_ip(a.ip())).collect();
            if list.is_empty() {
                return Err(Box::new(RefusedAddress) as Box<dyn std::error::Error + Send + Sync>);
            }
            Ok(Box::new(list.into_iter()) as Addrs)
        })
    }
}

/// The server's [`Fetch`].
pub struct HttpFetch {
    strict: reqwest::Client,
    trusted: reqwest::Client,
}

static PROVIDER: Once = Once::new();

fn client(allow_private: bool, user_agent: &str) -> Result<reqwest::Client, FetchError> {
    PROVIDER.call_once(|| {
        // The plain ring provider is all that is wanted: the post-quantum key exchange the newer one
        // adds costs memory and start-up time on a low-end machine.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(user_agent)
        .connect_timeout(Duration::from_secs(15))
        .pool_max_idle_per_host(2)
        .pool_idle_timeout(Duration::from_secs(30))
        .dns_resolver(Arc::new(GuardResolver { allow_private }))
        .build()
        .map_err(|e| FetchError::Network(e.without_url().to_string()))
}

impl HttpFetch {
    /// Builds the clients. `user_agent` is sent unless a request sets its own.
    pub fn new(user_agent: &str) -> Result<Self, FetchError> {
        Ok(HttpFetch { strict: client(false, user_agent)?, trusted: client(true, user_agent)? })
    }

    async fn run(&self, req: Request) -> Result<Response, FetchError> {
        let mut url = url::Url::parse(&req.url).map_err(|_| FetchError::Refused)?;
        let mut method = req.method;
        let mut body = req.body.clone();
        let mut headers = req.headers.clone();
        let first_host = url.host_str().unwrap_or_default().to_ascii_lowercase();
        for hop in 0..=MAX_REDIRECTS {
            let trusted = req.trusted_host && hop == 0;
            if !matches!(url.scheme(), "http" | "https") {
                return Err(FetchError::Refused);
            }
            match url.host() {
                Some(url::Host::Ipv4(a)) if !trusted && !public_v4(a) => return Err(FetchError::Refused),
                Some(url::Host::Ipv6(a)) if !trusted && !public_v6(a) => return Err(FetchError::Refused),
                Some(_) => {}
                None => return Err(FetchError::Refused),
            }
            let c = if trusted { &self.trusted } else { &self.strict };
            let mut b = match method {
                Method::Get => c.get(url.clone()),
                Method::Post => c.post(url.clone()),
            };
            for (k, v) in &headers {
                b = b.header(k.as_str(), v.as_str());
            }
            if let (Method::Post, Some(bytes)) = (method, &body) {
                b = b.body(bytes.clone());
            }
            let mut res = b.send().await.map_err(map_err)?;
            let status = res.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                let Some(loc) = res.headers().get("location").and_then(|v| v.to_str().ok()) else {
                    return Err(FetchError::Network("a redirect with nowhere to go".into()));
                };
                url = url.join(loc).map_err(|_| FetchError::Refused)?;
                if status == 303 || ((status == 301 || status == 302) && method == Method::Post) {
                    method = Method::Get;
                    body = None;
                    headers.retain(|(k, _)| !k.eq_ignore_ascii_case("content-type"));
                }
                // A key sent to one host is for that host: another one never sees it.
                if url.host_str().unwrap_or_default().to_ascii_lowercase() != first_host {
                    headers.retain(|(k, _)| k.eq_ignore_ascii_case("accept") || k.eq_ignore_ascii_case("user-agent"));
                }
                continue;
            }
            let hs: Vec<(String, String)> = res
                .headers()
                .iter()
                .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_ascii_lowercase(), v.to_string())))
                .collect();
            let mut out = Vec::new();
            while let Some(chunk) = res.chunk().await.map_err(map_err)? {
                if out.len() + chunk.len() > req.max_bytes {
                    return Err(FetchError::TooBig);
                }
                out.extend_from_slice(&chunk);
            }
            return Ok(Response { status, headers: hs, body: out });
        }
        Err(FetchError::TooManyRedirects)
    }
}

fn map_err(e: reqwest::Error) -> FetchError {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(&e);
    while let Some(err) = cur {
        if err.downcast_ref::<RefusedAddress>().is_some() {
            return FetchError::Refused;
        }
        cur = err.source();
    }
    if e.is_timeout() {
        return FetchError::Timeout;
    }
    // Without the address: it can hold a key.
    FetchError::Network(e.without_url().to_string())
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
    async fn an_owner_agent_may_be_on_this_machine_for_the_first_hop() {
        // A tiny local server: the trusted client reaches it, the strict one does not.
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            if let Ok((mut s, _)) = l.accept().await {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}").await;
            }
        });
        let f = HttpFetch::new("test").unwrap();
        let mut r = Request::get(format!("http://localhost:{port}/agent"));
        assert!(matches!(f.fetch(r.clone()).await, Err(FetchError::Refused)));
        r.trusted_host = true;
        let ok = f.fetch(r).await.unwrap();
        assert_eq!(ok.status, 200);
        assert_eq!(ok.body, b"{}");
    }

    #[tokio::test]
    async fn answers_are_capped() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            if let Ok((mut s, _)) = l.accept().await {
                let mut buf = [0u8; 1024];
                let _ = s.read(&mut buf).await;
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n").await;
                let _ = s.write_all(&[b'x'; 5000]).await;
            }
        });
        let f = HttpFetch::new("test").unwrap();
        let mut r = Request::get(format!("http://localhost:{port}/big")).max_bytes(100);
        r.trusted_host = true;
        assert!(matches!(f.fetch(r).await, Err(FetchError::TooBig)));
    }
}
