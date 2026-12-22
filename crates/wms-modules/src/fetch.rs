// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Downloads from module stores.
//!
//! A store says which addresses its files are at, so an address is never trusted: it has to be `https`, and lead to
//! the public internet, wherever its name or a redirect points. Only a store an administrator said is at home may be
//! on the home network, and may use `http`. What arrives is checked against the signed catalogue by whoever asked.

use std::{io::Write, net::IpAddr, path::Path};

use axum::http::{StatusCode, Uri};
use sha2::{Digest, Sha256};
use wms_net::{AddressFilter, Client, Options, Redirects, Request, Response};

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
    public: Client,
    private: Client,
}

impl Fetcher {
    pub(crate) fn new(version: &str) -> Result<Fetcher, Error> {
        let options = || Options::new(format!("WittyMediaServer/{version}"));
        let mut outside = options();
        outside.address_filter = Some(AddressFilter::new(public));
        let client = |o| Client::new(o).map_err(|e| Error::Network(e.to_string()));
        Ok(Fetcher { public: client(outside)?, private: client(options())? })
    }

    async fn get(&self, raw: &str, private: bool) -> Result<Response, Error> {
        let url = address(raw, private)?;
        let host = url.host().unwrap_or_default().to_owned();
        let request = Request::get(url).follow(Redirects::new(REDIRECTS, move |to| allowed(to, private)));
        let client = if private { &self.private } else { &self.public };
        let answer = client.send(request).await.map_err(|e| Error::Network(format!("{host}: {e}")))?;
        match answer.status() {
            StatusCode::OK => Ok(answer),
            StatusCode::NOT_FOUND => Err(Error::Network(format!("{host} has nothing at {raw}"))),
            other => Err(Error::Network(format!("{host} answered {other}"))),
        }
    }

    /// A small file, whole.
    pub(crate) async fn small(&self, raw: &str, private: bool, most: usize) -> Result<Vec<u8>, Error> {
        let answer = self.get(raw, private).await?;
        answer.read_all(most as u64).await.map_err(|e| Error::Network(e.to_string()))
    }

    /// A file into `to`, which has to be `size` bytes with that digest. `report` hears how much there is.
    pub(crate) async fn file(
        &self,
        raw: &str,
        private: bool,
        (size, sha256): (u64, &str),
        to: &Path,
        report: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<(), Error> {
        let mut body = self.get(raw, private).await?.into_body().limit(size);
        let mut file = std::fs::File::create(to)?;
        let (mut hash, mut done) = (Sha256::new(), 0u64);
        while let Some(piece) = body.chunk().await.map_err(|e| Error::Network(e.to_string()))? {
            hash.update(&piece);
            file.write_all(&piece)?;
            done += piece.len() as u64;
            report(done);
        }
        file.flush()?;
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if done != size || !got.eq_ignore_ascii_case(sha256) {
            return Err(Error::Package("what arrived isn't the file the store's catalogue describes".into()));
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
