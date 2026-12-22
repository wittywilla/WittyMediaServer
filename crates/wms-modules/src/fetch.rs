// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Downloads from module stores.
//!
//! A store says which addresses its files are at, so an address is never trusted: it has to be `https`, and lead to
//! the public internet, wherever its name or a redirect points. Only a store an administrator said is at home may be
//! on the home network, and may use `http` there, and only one on this computer leads to this computer. Link-local
//! addresses, which cloud machines keep their secrets at, are never asked. What arrives is checked against the signed catalogue by whoever asked.

use std::{io::Write, net::IpAddr, path::Path};

use axum::http::{StatusCode, Uri};
use sha2::{Digest, Sha256};
use wms_net::{AddressFilter, Client, Options, ProxyConfig, ProxyMode, Redirects, Request, Response};

use crate::Error;

/// How many redirects are followed. Release files are one or two away.
const REDIRECTS: u32 = 5;

/// Whether an address is on the public internet.
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let [first, second, third, _] = a.octets();
            !(a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_broadcast()
                || a.is_documentation()
                || a.is_multicast()
                || first == 0
                || first >= 240
                // Shared by a provider's customers, and for testing networks.
                || (first == 100 && (64..128).contains(&second))
                || (first == 192 && second == 0 && third == 0)
                || (first == 198 && (18..20).contains(&second)))
        }
        IpAddr::V6(a) => {
            // An IPv4 address in one of the ways IPv6 writes them leads to that address.
            let s = a.segments();
            let inside = match s {
                [0, 0, 0, 0, 0, 0xffff | 0, _, _] | [0x64, 0xff9b, 0, 0, 0, 0, _, _] => Some((s[6], s[7])),
                [0x2002, high, low, ..] => Some((high, low)),
                _ => None,
            };
            if let Some((high, low)) = inside {
                let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
                return public(IpAddr::from([a, b, c, d]));
            }
            // Only 2000::/3 is given out, and part of it is for documentation and tunnels.
            s[0] & 0xe000 == 0x2000 && s[0] != 0x2001 || (s[0] == 0x2001 && s[1] >= 0x200 && s[1] != 0xdb8)
        }
    }
}

/// Whether an address is one a home network gives out.
fn home(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(a) => a.is_private(),
        // Amazon's machines answer with their secrets at fd00:ec2::254.
        IpAddr::V6(a) => a.is_unique_local() && a.segments()[..2] != [0xfd00, 0x0ec2],
    }
}

/// Where a store is, which says where it and its files may lead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reach {
    /// The public internet, by `https`.
    Internet,
    /// The home network too, where `http` will do.
    Home,
    /// This computer as well.
    Here,
}

impl Reach {
    /// Where the store at `url` is, given whether an administrator said it is at home.
    pub(crate) fn of(url: &str, private: bool) -> Reach {
        let uri = url.trim().parse::<Uri>().ok();
        let host = uri.as_ref().and_then(Uri::host).unwrap_or_default().trim_matches(['[', ']']);
        let here = host.eq_ignore_ascii_case("localhost")
            || host.parse::<IpAddr>().is_ok_and(|ip| ip.to_canonical().is_loopback());
        match private {
            false => Reach::Internet,
            true if here => Reach::Here,
            true => Reach::Home,
        }
    }

    fn private(self) -> bool {
        self != Reach::Internet
    }

    /// Whether an address may be connected to.
    fn leads_to(self, ip: IpAddr, https: bool) -> bool {
        let here = self == Reach::Here && ip.to_canonical().is_loopback();
        (https && public(ip)) || (self.private() && home(ip)) || here
    }
}

/// The environment's proxy, for `https` only: `http` stays on the home network, and through a proxy nobody could tell.
fn proxy_outside() -> ProxyConfig {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
    ProxyConfig::from_lookup(|name| match name {
        "HTTPS_PROXY" => ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"].into_iter().find_map(var),
        "NO_PROXY" | "no_proxy" => var(name),
        _ => None,
    })
}

/// Whether an address may be asked at all, before its name is looked up.
fn allowed(url: &Uri, private: bool) -> bool {
    let plain = url.authority().is_some_and(|a| !a.as_str().contains('@'));
    let scheme = match url.scheme_str() {
        Some("https") => true,
        Some("http") => private,
        _ => false,
    };
    plain && scheme && url.host().is_some_and(|h| !h.is_empty())
}

/// An address of a store or one of its files, in the form it can be used.
pub(crate) fn address(raw: &str, private: bool) -> Result<Uri, Error> {
    let url = raw.trim().parse::<Uri>().ok().filter(|u| allowed(u, private));
    url.ok_or_else(|| {
        Error::Invalid(if private {
            format!("{raw} isn't an address: it should look like https://example.com/modules/catalog.json.")
        } else {
            format!("{raw} can't be used: a store's address starts with https:// and is on the internet.")
        })
    })
}

/// Fetches a store's files.
#[derive(Clone)]
pub(crate) struct Fetcher {
    internet: Client,
    home: Client,
    here: Client,
}

impl Fetcher {
    pub(crate) fn new(version: &str) -> Result<Fetcher, Error> {
        let client = |reach: Reach| {
            let mut o = Options::new(format!("WittyMediaServer/{version}"));
            o.address_filter = Some(AddressFilter::with_security(move |ip, https| reach.leads_to(ip, https)));
            if reach.private() {
                o.proxy = ProxyMode::Config(proxy_outside());
            }
            Client::new(o).map_err(|e| Error::Network(e.to_string()))
        };
        Ok(Fetcher { internet: client(Reach::Internet)?, home: client(Reach::Home)?, here: client(Reach::Here)? })
    }

    async fn get(&self, raw: &str, reach: Reach) -> Result<Response, Error> {
        let private = reach.private();
        let url = address(raw, private)?;
        let host = url.host().unwrap_or_default().to_owned();
        let request = Request::get(url).follow(Redirects::new(REDIRECTS, move |to| allowed(to, private)));
        let client = match reach {
            Reach::Internet => &self.internet,
            Reach::Home => &self.home,
            Reach::Here => &self.here,
        };
        let answer = client.send(request).await.map_err(|e| Error::Network(format!("{host}: {e}")))?;
        match answer.status() {
            StatusCode::OK => Ok(answer),
            StatusCode::NOT_FOUND => Err(Error::Network(format!("{host} has nothing at {raw}"))),
            other => Err(Error::Network(format!("{host} answered {other}"))),
        }
    }

    /// A small file, whole.
    pub(crate) async fn small(&self, raw: &str, reach: Reach, most: usize) -> Result<Vec<u8>, Error> {
        let answer = self.get(raw, reach).await?;
        answer.read_all(most as u64).await.map_err(|e| Error::Network(e.to_string()))
    }

    /// A file into `to`, which has to be `size` bytes with that digest. `report` hears how much there is.
    pub(crate) async fn file(
        &self,
        raw: &str,
        reach: Reach,
        (size, sha256): (u64, &str),
        to: &Path,
        report: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<(), Error> {
        let other = || Error::Package("what arrived isn't the file the store's catalogue describes".into());
        let mut body = self.get(raw, reach).await?.into_body().limit(size);
        let mut file = std::fs::File::create(to)?;
        let (mut hash, mut done) = (Sha256::new(), 0u64);
        while let Some(piece) = body.chunk().await.map_err(|e| match e {
            // More than the catalogue says: it's another file, not a fault of the connection.
            wms_net::Error::TooLarge => other(),
            e => Error::Network(e.to_string()),
        })? {
            hash.update(&piece);
            file.write_all(&piece)?;
            done += piece.len() as u64;
            report(done);
        }
        file.flush()?;
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if done != size || !got.eq_ignore_ascii_case(sha256) {
            return Err(other());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_public_internet_is_public() {
        for ip in ["1.1.1.1", "140.82.121.4", "2606:4700::1111", "64:ff9b::101:101", "2001:4860:4860::8888"] {
            assert!(public(ip.parse().expect("an address")), "{ip}");
        }
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.2",
            "172.16.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "0.0.0.0",
            "224.0.0.1",
            "198.18.0.1",
            "255.255.255.255",
            "::1",
            "::",
            "fe80::1",
            "fc00::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "64:ff9b::a00:1",
            "2002:7f00:1::",
            "2001:db8::1",
            "2001::1",
            "ff02::1",
        ] {
            assert!(!public(ip.parse().expect("an address")), "{ip}");
        }
    }

    #[test]
    fn a_store_leads_where_it_is_and_no_further() {
        use Reach::{Here, Home, Internet};
        assert_eq!(Reach::of("https://store.example/c.json", false), Internet);
        assert_eq!(Reach::of("http://127.0.0.1/c.json", false), Internet, "nobody said it's at home");
        assert_eq!(Reach::of("http://nas.lan/c.json", true), Home);
        for here in ["http://localhost:8000/c.json", "http://127.0.0.1/c.json", "http://[::1]:80/c.json"] {
            assert_eq!(Reach::of(here, true), Here, "{here}");
        }
        let may = |r: Reach, ip: &str, https| r.leads_to(ip.parse().expect("an address"), https);
        for reach in [Home, Here] {
            for ip in ["192.168.1.2", "10.0.0.5", "fd12:3456::1", "::ffff:192.168.1.2"] {
                assert!(may(reach, ip, false) && may(reach, ip, true), "{ip}");
            }
            assert!(may(reach, "1.1.1.1", true) && !may(reach, "1.1.1.1", false), "http stays at home");
            let never = ["169.254.169.254", "fe80::1", "fd00:ec2::254", "::ffff:169.254.169.254", "100.100.100.200"];
            for ip in never.into_iter().chain(["0.0.0.0", "::", "224.0.0.1", "64:ff9b::a9fe:a9fe"]) {
                assert!(!may(reach, ip, true) && !may(reach, ip, false), "{ip}");
            }
        }
        for ip in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
            assert!(may(Here, ip, false) && !may(Home, ip, false) && !may(Internet, ip, true), "{ip}");
        }
        assert!(!may(Internet, "192.168.1.2", true) && !may(Internet, "1.1.1.1", false));
    }

    #[tokio::test]
    async fn a_redirect_or_a_name_leads_no_further_than_the_store() {
        use axum::{Router, response::Redirect, routing::get};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = l.local_addr().expect("an address").port();
        let to = |to: &'static str| get(move || async move { Redirect::temporary(to) });
        let app = Router::new()
            .route("/file", get(|| async { "here" }))
            .route("/near", to("/file"))
            .route("/secrets", to("http://169.254.169.254/latest/meta-data/"))
            .route("/plain", to("http://1.1.1.1/"));
        tokio::spawn(async move { axum::serve(l, app).await });
        let f = Fetcher::new("test").expect("a fetcher");
        let ask = async |path: &str, reach| f.small(&format!("http://localhost:{port}{path}"), reach, 100).await;
        assert_eq!(ask("/near", Reach::Here).await.expect("it's here"), b"here");
        let refused = wms_net::Error::AddressRefused.to_string();
        for (path, reach) in [("/secrets", Reach::Here), ("/plain", Reach::Here), ("/file", Reach::Home)] {
            let why = ask(path, reach).await.expect_err(path).to_string();
            assert!(why.contains(&refused), "{path}: {why}");
        }
    }

    #[test]
    fn a_store_has_a_web_address() {
        for good in ["https://store.example/modules/catalog.json", "https://store.example:8443/c.json"] {
            assert!(address(good, false).is_ok(), "{good}");
        }
        for bad in [
            "http://store.example/c.json",
            "ftp://store.example/c",
            "file:///etc/passwd",
            "catalog.json",
            "",
            "https://me:secret@store.example/c.json",
        ] {
            assert!(address(bad, false).is_err(), "{bad}");
        }
        assert!(address("http://192.168.1.2:8000/catalog.json", true).is_ok(), "a store at home");
        assert!(address("file:///etc/passwd", true).is_err());
    }
}
