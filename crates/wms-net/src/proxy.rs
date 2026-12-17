// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

use std::net::IpAddr;

use http::Uri;

/// Where to send requests that go through a proxy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProxyTarget {
    pub host: String,
    pub port: u16,
    /// The `Proxy-Authorization` value, when the proxy's address had a user and password.
    pub auth: Option<String>,
}

/// Which proxy a request uses: the usual `HTTPS_PROXY`, `HTTP_PROXY`, `ALL_PROXY` and `NO_PROXY` rules, in the way
/// Go's `ProxyFromEnvironment` reads them. Only `http://` proxies are supported; an `https://` request goes through
/// one with CONNECT. The choice is a pure function of the settings, so tests need no environment.
#[derive(Clone, Debug, Default)]
pub struct ProxyConfig {
    http: Option<String>,
    https: Option<String>,
    all: Option<String>,
    no_proxy: Vec<String>,
}

impl ProxyConfig {
    /// Reads the settings from the environment (upper or lower case names).
    pub fn from_environment() -> ProxyConfig {
        ProxyConfig::from_lookup(|name| std::env::var(name).ok())
    }

    /// Reads the settings from any source of variables.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> ProxyConfig {
        let either = |upper: &str, lower: &str| {
            get(upper).filter(|v| !v.trim().is_empty()).or_else(|| get(lower)).filter(|v| !v.trim().is_empty())
        };
        ProxyConfig {
            http: either("HTTP_PROXY", "http_proxy"),
            https: either("HTTPS_PROXY", "https_proxy"),
            all: either("ALL_PROXY", "all_proxy"),
            no_proxy: either("NO_PROXY", "no_proxy").map(|v| split_rules(&v)).unwrap_or_default(),
        }
    }

    /// One proxy for everything, except what the comma separated `no_proxy` list names.
    pub fn fixed(address: &str, no_proxy: &str) -> ProxyConfig {
        ProxyConfig { all: Some(address.to_owned()), no_proxy: split_rules(no_proxy), ..ProxyConfig::default() }
    }

    /// Whether any proxy is set at all.
    pub fn is_empty(&self) -> bool {
        self.http.is_none() && self.https.is_none() && self.all.is_none()
    }

    /// The proxy `uri` goes through, or `None` for a direct connection. Loopback addresses and `localhost` never use
    /// a proxy.
    pub(crate) fn proxy_for(&self, uri: &Uri) -> Option<ProxyTarget> {
        let host = bare_host(uri)?;
        if is_loopback(&host) || self.excluded(&host, uri) {
            return None;
        }
        let chosen = match uri.scheme_str() {
            Some("https") => self.https.as_ref(),
            Some("http") => self.http.as_ref(),
            _ => None,
        };
        parse_proxy(chosen.or(self.all.as_ref())?)
    }

    fn excluded(&self, host: &str, uri: &Uri) -> bool {
        let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("https") { 443 } else { 80 });
        self.no_proxy.iter().any(|rule| rule_matches(rule, host, port))
    }
}

fn split_rules(list: &str) -> Vec<String> {
    list.split(',').map(|r| r.trim().to_ascii_lowercase()).filter(|r| !r.is_empty()).collect()
}

/// The host without brackets, lower case.
pub(crate) fn bare_host(uri: &Uri) -> Option<String> {
    uri.host().map(|h| h.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase())
}

fn is_loopback(host: &str) -> bool {
    host == "localhost" || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// One `NO_PROXY` entry against a host and port: `*`, a name (also matching its subdomains), `.suffix` or
/// `*.suffix` (subdomains only), an address, or a network like `10.0.0.0/8`, each with an optional `:port`.
fn rule_matches(rule: &str, host: &str, port: u16) -> bool {
    if rule == "*" {
        return true;
    }
    let (pattern, want_port) = split_port(rule);
    if want_port.is_some_and(|p| p != port) {
        return false;
    }
    if let Some((net, bits)) = pattern.split_once('/') {
        return match (net.parse::<IpAddr>(), bits.parse::<u32>(), host.parse::<IpAddr>()) {
            (Ok(net), Ok(bits), Ok(ip)) => in_network(net, bits, ip),
            _ => false,
        };
    }
    let pattern = pattern.trim_start_matches('[').trim_end_matches(']');
    if let (Ok(a), Ok(b)) = (pattern.parse::<IpAddr>(), host.parse::<IpAddr>()) {
        return a == b;
    }
    if let Some(suffix) = pattern.strip_prefix("*.").or_else(|| pattern.strip_prefix('.')) {
        return host.ends_with(&format!(".{suffix}"));
    }
    host == pattern || host.ends_with(&format!(".{pattern}"))
}

fn split_port(rule: &str) -> (&str, Option<u16>) {
    // A bare IPv6 address has colons of its own; only `[::1]:80` or `name:80` carry a port.
    if let Some((head, tail)) = rule.rsplit_once(':')
        && (rule.matches(':').count() == 1 || head.ends_with(']'))
        && let Ok(p) = tail.parse()
    {
        return (head, Some(p));
    }
    (rule, None)
}

fn in_network(net: IpAddr, bits: u32, ip: IpAddr) -> bool {
    match (net, ip) {
        (IpAddr::V4(n), IpAddr::V4(i)) if bits <= 32 => {
            let mask = u32::MAX.checked_shl(32 - bits).unwrap_or(0);
            u32::from(n) & mask == u32::from(i) & mask
        }
        (IpAddr::V6(n), IpAddr::V6(i)) if bits <= 128 => {
            let mask = u128::MAX.checked_shl(128 - bits).unwrap_or(0);
            u128::from(n) & mask == u128::from(i) & mask
        }
        _ => false,
    }
}

/// `host:port`, `http://host:port` or `http://user:pass@host:port`.
fn parse_proxy(value: &str) -> Option<ProxyTarget> {
    let value = value.trim();
    let full = if value.contains("://") { value.to_owned() } else { format!("http://{value}") };
    let uri: Uri = full.parse().ok()?;
    if uri.scheme_str() != Some("http") {
        return None;
    }
    let authority = uri.authority()?;
    let auth = authority.as_str().rsplit_once('@').map(|(user, _)| format!("Basic {}", base64(user.as_bytes())));
    Some(ProxyTarget { host: bare_host(&uri)?, port: uri.port_u16().unwrap_or(80), auth })
}

/// Standard base64, for the proxy's Basic login.
fn base64(data: &[u8]) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    STANDARD.encode(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(pairs: &[(&str, &str)]) -> ProxyConfig {
        let owned: Vec<(String, String)> = pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect();
        ProxyConfig::from_lookup(move |name| owned.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone()))
    }

    fn pick(config: &ProxyConfig, uri: &str) -> Option<(String, u16)> {
        config.proxy_for(&uri.parse().expect("uri")).map(|t| (t.host, t.port))
    }

    #[test]
    fn the_variable_matches_the_scheme() {
        let c = lookup(&[("HTTPS_PROXY", "http://secure-proxy:3129"), ("http_proxy", "plain-proxy:3128")]);
        assert_eq!(pick(&c, "https://a.test/"), Some(("secure-proxy".into(), 3129)));
        assert_eq!(pick(&c, "http://a.test/"), Some(("plain-proxy".into(), 3128)));
    }

    #[test]
    fn all_proxy_is_the_fallback_and_upper_case_wins() {
        let c =
            lookup(&[("ALL_PROXY", "http://all:1"), ("HTTPS_PROXY", "http://up:2"), ("https_proxy", "http://low:3")]);
        assert_eq!(pick(&c, "https://a.test/"), Some(("up".into(), 2)));
        assert_eq!(pick(&c, "http://a.test/"), Some(("all".into(), 1)));
    }

    #[test]
    fn nothing_set_means_direct_and_empty_counts_as_unset() {
        assert_eq!(pick(&lookup(&[]), "https://a.test/"), None);
        assert!(lookup(&[("HTTPS_PROXY", "  ")]).is_empty());
    }

    #[test]
    fn loopback_never_uses_a_proxy() {
        let c = lookup(&[("ALL_PROXY", "http://p:1")]);
        for uri in ["http://localhost/", "https://127.0.0.1:9/", "http://[::1]/", "http://LOCALHOST/"] {
            assert_eq!(pick(&c, uri), None, "{uri}");
        }
    }

    #[test]
    fn no_proxy_rules() {
        let c = lookup(&[
            ("ALL_PROXY", "http://p:1"),
            ("NO_PROXY", "example.test, .corp.test ,*.lan.test,10.0.0.0/8,192.168.1.5,svc.test:8443"),
        ]);
        assert_eq!(pick(&c, "https://example.test/"), None);
        assert_eq!(pick(&c, "https://sub.example.test/"), None, "a name also covers its subdomains");
        assert_eq!(pick(&c, "https://x.corp.test/"), None);
        assert!(pick(&c, "https://corp.test/").is_some(), "a leading dot is subdomains only");
        assert_eq!(pick(&c, "https://a.lan.test/"), None);
        assert!(pick(&c, "https://lan.test/").is_some());
        assert_eq!(pick(&c, "http://10.9.8.7/"), None);
        assert!(pick(&c, "http://11.0.0.1/").is_some());
        assert_eq!(pick(&c, "http://192.168.1.5/"), None);
        assert_eq!(pick(&c, "https://svc.test:8443/"), None);
        assert!(pick(&c, "https://svc.test/").is_some(), "another port");
        assert!(pick(&c, "https://other.test/").is_some());
        let star = lookup(&[("ALL_PROXY", "http://p:1"), ("no_proxy", "*")]);
        assert_eq!(pick(&star, "https://anything.test/"), None);
    }

    #[test]
    fn login_and_unsupported_schemes() {
        let c = lookup(&[("ALL_PROXY", "http://aladdin:opensesame@p:8080")]);
        let target = c.proxy_for(&"https://a.test/".parse().expect("uri")).expect("proxy");
        assert_eq!(target.auth.as_deref(), Some("Basic YWxhZGRpbjpvcGVuc2VzYW1l"));
        assert_eq!(pick(&lookup(&[("ALL_PROXY", "socks5://p:1")]), "https://a.test/"), None);
    }
}
