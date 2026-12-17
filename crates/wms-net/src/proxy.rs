// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::net::IpAddr;

use http::Uri;

use crate::error::Error;

/// Builds a proxy from an address like `http://127.0.0.1:3128` and a `NO_PROXY` style list (comma separated; `host`,
/// `.suffix`, `*.suffix` or `*`). Pure: nothing is read from the environment.
pub fn proxy_from_parts(address: &str, no_proxy: &str) -> Result<ureq::Proxy, Error> {
    let mut builder = ureq::Proxy::builder(ureq::ProxyProtocol::Http);
    // Parse the address once with ureq's own rules, then rebuild with the bypass list added.
    let parsed = ureq::Proxy::new(address).map_err(|e| Error::BadAddress(e.to_string()))?;
    builder = builder.host(parsed.host()).port(parsed.port());
    if let (Some(user), Some(pass)) = (parsed.username(), parsed.password()) {
        builder = builder.username(user).password(pass);
    }
    for entry in no_proxy.split(',').map(str::trim).filter(|e| !e.is_empty()) {
        builder = builder.no_proxy(entry);
    }
    builder.build().map_err(|e| Error::BadAddress(e.to_string()))
}

/// Whether a request goes straight out and not through `proxy`: loopback and `localhost` never use one (like
/// Go's `ProxyFromEnvironment`), and neither does anything the proxy's `NO_PROXY` list names.
pub fn bypasses_proxy(proxy: &ureq::Proxy, uri: &Uri) -> bool {
    let Some(host) = uri.host() else { return true };
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if bare.eq_ignore_ascii_case("localhost") || bare.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()) {
        return true;
    }
    proxy.is_no_proxy(uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goes_direct(no_proxy: &str, uri: &str) -> bool {
        let proxy = proxy_from_parts("http://proxy.test:3128", no_proxy).expect("proxy");
        bypasses_proxy(&proxy, &uri.parse().expect("uri"))
    }

    #[test]
    fn loopback_is_never_proxied() {
        for uri in ["http://localhost/", "http://127.0.0.1:9/", "https://[::1]/", "http://LocalHost/x"] {
            assert!(goes_direct("", uri), "{uri}");
        }
        assert!(!goes_direct("", "https://api.example.test/"));
    }

    #[test]
    fn no_proxy_rules() {
        assert!(goes_direct("example.test", "https://example.test/"));
        assert!(!goes_direct("example.test", "https://sub.example.test/"));
        assert!(goes_direct(".example.test", "https://sub.example.test/"));
        assert!(goes_direct("*.example.test", "https://a.b.example.test/"));
        assert!(!goes_direct(".example.test", "https://example.test/"));
        assert!(goes_direct("*", "https://anything.test/"));
        assert!(goes_direct("other.test, example.test ,", "https://example.test/"));
    }

    #[test]
    fn the_proxy_address_is_kept() {
        let proxy = proxy_from_parts("http://user:secret@proxy.test:3128", "").expect("proxy");
        assert_eq!((proxy.host(), proxy.port()), ("proxy.test", 3128));
        assert_eq!(proxy.username(), Some("user"));
    }
}
