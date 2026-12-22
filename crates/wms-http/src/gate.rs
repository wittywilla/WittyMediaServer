// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Where each request comes from, settled once, and who is kept out for it.
//!
//! Everything away from home is refused until the owner turned remote access on, whatever the router or a firewall lets
//! through. Once it is on, the internet is only welcome encrypted: a password must never cross it in the clear, unless
//! the owner accepted that. A VPN encrypts by itself.
//!
//! What a request's headers say counts only when a proxy the owner named sent them (`wms_remote::net::Policy`). One that
//! says it was passed on by anything else is from the internet, though its connection comes from this computer.

use std::sync::Arc;

use axum::{
    extract::{Request, State},
    middleware::Next,
    response::{IntoResponse, Response},
};
use http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use witty_client_api::BASE_PATH;
use wms_api::Problem;
use wms_core::Origin;
use wms_remote::{
    net::{Client, Input, Policy, Where, secure_hint},
    service::Service,
    settings::{NetState, RemoteConfig, RemoteSettings},
};

use crate::{Peer, Secure, is_here, is_home, our_name, trust::DeviceKey};

/// Put in every request's extensions: where it's from. Nothing else may be read for that.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sender(pub Origin);

/// Put in every request's extensions beside it: how it came, for the modules. Unlike [`Origin::home`] this lets nobody
/// in, so it doesn't look at the page that asked: a view's frame has no origin, and is at home all the same.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Road {
    /// From outside the home network, or from where that can't be told.
    pub away: bool,
    /// The name or address the device reached this server by, an IPv6 one without brackets, and the port. Only one this
    /// server is known by: a request can name anything.
    pub reached: Option<(String, u16)>,
}

impl Default for Road {
    fn default() -> Road {
        Road { away: true, reached: None }
    }
}

/// The name a request itself used for this server. Two of them are none.
fn named(uri: &Uri, headers: &HeaderMap) -> Option<String> {
    let mut all = headers.get_all(header::HOST).iter();
    match (all.next(), all.next()) {
        (Some(host), None) => host.to_str().ok().map(str::to_owned),
        // HTTP/2 has it in the address.
        (None, _) => uri.authority().map(|a| a.as_str().to_owned()),
        _ => None,
    }
}

/// A name or an address as `host`, and its port: what follows it, or the one the scheme stands for.
fn host_and_port(host: &str, secure: bool) -> Option<(String, u16)> {
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) if !port.contains(']') => {
            let digits = !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit());
            (name, port.parse().ok().filter(|p| digits && *p > 0)?)
        }
        _ => (host, if secure { 443 } else { 80 }),
    };
    let name = match name.strip_prefix('[') {
        Some(inside) => inside.strip_suffix(']')?.parse::<std::net::Ipv6Addr>().ok()?.to_string(),
        None => name.strip_suffix('.').unwrap_or(name).to_ascii_lowercase(),
    };
    let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_');
    let fits = !name.is_empty() && name.len() <= 253 && name.bytes().all(plain);
    (fits || name.parse::<std::net::Ipv6Addr>().is_ok()).then_some((name, port))
}

fn road(client: &Client, uri: &Uri, headers: &HeaderMap, state: &NetState) -> Road {
    let ours = |host: &String| our_name(host, &state.public_host);
    let named = named(uri, headers);
    // A page that made its own name lead here is not at home, though the browser it runs in is.
    let away = !client.place.at_home() || client.unverified || !named.as_ref().is_some_and(ours);
    let at = match () {
        () if client.unverified => None,
        // The proxy knows what the device asked for. One that doesn't say may have written a name of its own.
        () if client.proxied && client.forwarded_host.is_empty() => {
            named.filter(|h| !state.public_host.is_empty() && h.eq_ignore_ascii_case(&state.public_host))
        }
        () if client.proxied => Some(client.forwarded_host.clone()),
        () => named,
    };
    Road { away, reached: at.filter(ours).and_then(|h| host_and_port(&h, client.secure)) }
}

/// What the owner decided, now. A server without the remote access area is one with it off.
#[derive(Debug, Clone)]
pub(crate) enum Rules {
    Kept(Service),
    Off(Arc<NetState>),
}

impl Rules {
    pub(crate) fn new(service: Option<Service>) -> Rules {
        let off = || Rules::Off(Arc::new(NetState::build(RemoteSettings::default(), &RemoteConfig::default())));
        service.map_or_else(off, Rules::Kept)
    }

    fn now(&self) -> Arc<NetState> {
        match self {
            Rules::Kept(service) => service.state(),
            Rules::Off(state) => state.clone(),
        }
    }
}

/// Whether the request crossed the internet unencrypted. The word of a proxy the owner hasn't named is good enough
/// here when that proxy is itself at home or on this computer: the way from it to this server isn't the internet. A
/// connection that comes from the internet is what it is, whatever its headers claim.
fn plain(client: &Client, headers: &HeaderMap) -> bool {
    let told = client.unverified && secure_hint(headers, false) && Policy::default().classify(client.peer).at_home();
    client.place == Where::Internet && !client.secure && !told
}

/// The origin the rest of the server goes by. `here` and `home` are stricter than the address alone: they let people in
/// without a password, so the name the browser asked for has to be one a page from elsewhere can't use.
fn origin(client: &Client, plain: bool, peer: Peer, headers: &HeaderMap, state: &NetState) -> Origin {
    let peer = peer.0.ip().to_canonical();
    let address = client.ip.unwrap_or(peer);
    let here = client.direct() && client.place == Where::Machine && is_here(peer, headers);
    let home = here || (client.place.at_home() && !client.unverified && is_home(headers, &state.public_host));
    // A proxy is taken to have encrypted what it passes on, except where it's known not to have.
    let proxied = !client.direct() && !plain;
    Origin { address, here, home, secure: client.secure || client.place == Where::Vpn, proxied }
}

/// Settles where a request is from, and refuses it when that isn't allowed.
pub(crate) async fn keep(State(rules): State<Rules>, mut request: Request, next: Next) -> Response {
    // The connection helper's: the device list has let it in, the connection encrypts itself, and it is always from
    // away, though it comes from this computer's own port.
    if request.extensions().get::<DeviceKey>().is_some() {
        let away = Origin { address: wms_p2p::AWAY_ADDRESS, here: false, home: false, secure: true, proxied: false };
        request.extensions_mut().insert(Sender(away));
        request.extensions_mut().insert(Road::default());
        return next.run(request).await;
    }
    let Some(peer) = request.extensions().get::<Peer>().copied() else {
        return Problem::internal(&"a request came without the address it's from").into_response();
    };
    let state = rules.now();
    let tls = request.extensions().get::<Secure>().is_some();
    let headers = request.headers();
    let client = state.policy.resolve(&Input { peer: Some(peer.0), headers, tls, p2p: None });
    let plain = plain(&client, headers);
    if !client.place.at_home() {
        if !state.on {
            return refuse(request.uri(), "home_only", "This server is only available on its home network.");
        }
        if plain {
            if let Some(to) = encrypted(&state.public_url, request.method(), request.uri()) {
                return (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, to)]).into_response();
            }
            if !state.cfg.allow_plain_away {
                let why = "This server only accepts encrypted connections from outside its home network.";
                return refuse(request.uri(), "encrypted_only", why);
            }
        }
    }
    let sender = Sender(origin(&client, plain, peer, headers, &state));
    let road = road(&client, request.uri(), headers, &state);
    request.extensions_mut().insert(sender);
    request.extensions_mut().insert(road);
    next.run(request).await
}

/// The same page at the server's encrypted address, for a request that only reads.
fn encrypted(public_url: &str, method: &Method, uri: &Uri) -> Option<HeaderValue> {
    let reads = matches!(*method, Method::GET | Method::HEAD);
    // Without a leading slash the path would become part of the host's name.
    if !reads || !public_url.starts_with("https://") || !uri.path().starts_with('/') {
        return None;
    }
    let path = uri.path_and_query().map_or("/", |p| p.as_str());
    HeaderValue::try_from(format!("{}{path}", public_url.trim_end_matches('/'))).ok()
}

/// A program gets a problem it can read, a person a line of text. Neither says anything about the server.
fn refuse(uri: &Uri, code: &'static str, why: &'static str) -> Response {
    if uri.path().starts_with(BASE_PATH) {
        return Problem::new(StatusCode::FORBIDDEN, code, why).into_response();
    }
    let headers = [(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "no-store")];
    (StatusCode::FORBIDDEN, headers, format!("{why}\n")).into_response()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use axum::{Router, body::Body, middleware, routing::any};
    use tower::ServiceExt;

    use super::*;

    fn settings() -> RemoteSettings {
        RemoteSettings { enabled: true, ..RemoteSettings::default() }
    }

    /// What a request from `peer` gets: the status, where it's sent, and what the handler behind is told.
    async fn ask(
        settings: RemoteSettings,
        method: &str,
        peer: &str,
        tls: bool,
        headers: &[(&str, &str)],
    ) -> (u16, String, Option<Origin>) {
        let rules = Rules::Off(Arc::new(NetState::build(settings, &RemoteConfig::default())));
        let seen = Arc::new(std::sync::Mutex::new(None));
        let told = seen.clone();
        let router = Router::new()
            .fallback(any(move |request: Request| {
                *told.lock().unwrap() = request.extensions().get::<Sender>().map(|s| s.0);
                async { "in" }
            }))
            .layer(middleware::from_fn_with_state(rules, keep));
        let mut request = Request::builder().method(method).uri("/watch?a=1").header("host", "192.168.1.2:9797");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(Body::empty()).unwrap();
        request.extensions_mut().insert(Peer(format!("{peer}:5000").parse().unwrap()));
        if tls {
            request.extensions_mut().insert(Secure);
        }
        let answer = router.oneshot(request).await.unwrap();
        let to = answer.headers().get("location").map(|v| v.to_str().unwrap().to_owned()).unwrap_or_default();
        let origin = *seen.lock().unwrap();
        (answer.status().as_u16(), to, origin)
    }

    #[tokio::test]
    async fn away_is_refused_until_remote_access_is_on_and_then_only_unencrypted() {
        let off = RemoteSettings::default;
        for (peer, tls) in [("203.0.113.9", false), ("203.0.113.9", true), ("100.64.0.7", false)] {
            let (status, _, seen) = ask(off(), "GET", peer, tls, &[]).await;
            assert!(status == 403 && seen.is_none(), "{peer} {tls}");
        }
        for peer in ["127.0.0.1", "192.168.1.9", "10.0.0.4"] {
            assert_eq!(ask(off(), "GET", peer, false, &[]).await.0, 200, "{peer}");
        }
        assert_eq!(ask(settings(), "GET", "203.0.113.9", false, &[]).await.0, 403, "in the clear");
        let (status, _, seen) = ask(settings(), "GET", "203.0.113.9", true, &[]).await;
        let seen = seen.unwrap();
        assert!(status == 200 && !seen.home && !seen.here && seen.secure && !seen.plain_away());
        // A VPN encrypts by itself, and is away from home.
        let (status, _, seen) = ask(settings(), "GET", "100.64.0.7", false, &[]).await;
        let seen = seen.unwrap();
        assert!(status == 200 && seen.place() == "vpn" && !seen.plain_away());
    }

    #[tokio::test]
    async fn unencrypted_is_sent_to_the_encrypted_address_or_let_in_where_the_owner_said_so() {
        let public = || RemoteSettings { public_url: "https://media.example.com".into(), ..settings() };
        let (status, to, seen) = ask(public(), "GET", "203.0.113.9", false, &[]).await;
        assert_eq!((status, to.as_str()), (308, "https://media.example.com/watch?a=1"));
        assert!(seen.is_none());
        assert_eq!(ask(public(), "POST", "203.0.113.9", false, &[]).await.0, 403, "a password has crossed already");
        let allowed = RemoteSettings { allow_plain_away: true, ..settings() };
        let (status, _, seen) = ask(allowed, "POST", "203.0.113.9", false, &[]).await;
        assert!(status == 200 && seen.unwrap().plain_away(), "and the sign-in is marked for it");
    }

    #[tokio::test]
    async fn only_a_proxy_the_owner_named_says_who_is_asking() {
        let from = [("x-forwarded-for", "192.168.1.9"), ("x-forwarded-proto", "https")];
        // One nobody named: the request is from the internet, whoever it says it's for.
        assert_eq!(ask(RemoteSettings::default(), "GET", "127.0.0.1", false, &from).await.0, 403);
        let seen = ask(settings(), "GET", "127.0.0.1", false, &from).await.2.unwrap();
        assert!(!seen.here && !seen.home && seen.proxied && !seen.plain_away());
        assert_eq!(ask(settings(), "GET", "203.0.113.9", false, &from).await.0, 403, "claimed from the internet");
        // One that was: believed about the address and about the encryption.
        let named = || RemoteSettings { trusted_proxies: "127.0.0.1".into(), ..settings() };
        let seen = ask(named(), "GET", "127.0.0.1", false, &from).await.2.unwrap();
        assert!(seen.home && !seen.here && seen.secure);
        assert_eq!(seen.address.to_string(), "192.168.1.9");
        let away = [("x-forwarded-for", "203.0.113.9"), ("x-forwarded-proto", "https")];
        let seen = ask(named(), "GET", "127.0.0.1", false, &away).await.2.unwrap();
        assert!(!seen.home && seen.secure && seen.address.to_string() == "203.0.113.9");
        let clear = [("x-forwarded-for", "203.0.113.9"), ("x-forwarded-proto", "http")];
        assert_eq!(ask(named(), "GET", "127.0.0.1", false, &clear).await.0, 403);
    }

    /// How a request from `peer` came, as the modules are told.
    async fn came(settings: RemoteSettings, peer: &str, tls: bool, headers: &[(&str, &str)]) -> Road {
        let rules = Rules::Off(Arc::new(NetState::build(settings, &RemoteConfig::default())));
        let seen = Arc::new(std::sync::Mutex::new(None));
        let told = seen.clone();
        let router = Router::new()
            .fallback(any(move |request: Request| {
                *told.lock().unwrap() = request.extensions().get::<Road>().cloned();
                async { "in" }
            }))
            .layer(middleware::from_fn_with_state(rules, keep));
        let mut request = Request::builder().uri("/");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(Body::empty()).unwrap();
        request.extensions_mut().insert(Peer(format!("{peer}:5000").parse().unwrap()));
        if tls {
            request.extensions_mut().insert(Secure);
        }
        router.oneshot(request).await.unwrap();
        let seen = seen.lock().unwrap().clone();
        seen.unwrap()
    }

    #[tokio::test]
    async fn modules_hear_where_a_device_reached_the_server_and_whether_it_is_away() {
        let at = |host: &str, port: u16| Some((host.to_owned(), port));
        let home = async |headers: &[(&str, &str)]| came(settings(), "192.168.1.9", false, headers).await;
        assert_eq!(home(&[("host", "192.168.1.2:9797")]).await, Road { away: false, reached: at("192.168.1.2", 9797) });
        assert_eq!(home(&[("host", "[fd00::2]:9797")]).await.reached, at("fd00::2", 9797), "without brackets");
        assert_eq!(home(&[("host", "[fd00::2]")]).await.reached, at("fd00::2", 80));
        assert_eq!(home(&[("host", "Media.LAN")]).await.reached, at("media.lan", 80));
        // The frame of a view has no origin, and is at home all the same.
        let framed = home(&[("host", "192.168.1.2:9797"), ("origin", "null")]).await;
        assert_eq!(framed, Road { away: false, reached: at("192.168.1.2", 9797) });
        // Never what a request makes up.
        let nowhere = Road { away: true, reached: None };
        for host in ["evil.example", "evil.example:9797", "a@192.168.1.2", "nas/x"] {
            assert_eq!(home(&[("host", host)]).await.reached, None, "{host}");
        }
        assert_eq!(home(&[("host", "evil.example")]).await, nowhere);
        assert_eq!(home(&[("host", "nas"), ("host", "evil.example")]).await, nowhere, "two names");
        assert_eq!(home(&[]).await, nowhere, "none");
        for port in ["nas:0", "nas:", "nas:70000", "nas:+80"] {
            assert_eq!(home(&[("host", port)]).await.reached, None, "{port}");
        }

        let public = || RemoteSettings {
            public_url: "https://media.example.com".into(),
            trusted_proxies: "127.0.0.1".into(),
            ..settings()
        };
        let away = came(public(), "203.0.113.9", true, &[("host", "media.example.com")]).await;
        assert_eq!(away, Road { away: true, reached: at("media.example.com", 443) });
        // Through a proxy: what a trusted one says, when that is a name of this server's.
        let through = async |settings: RemoteSettings, forwarded: Option<&str>, host: &str| {
            let mut headers = vec![("host", host), ("x-forwarded-for", "192.168.1.9"), ("x-forwarded-proto", "https")];
            headers.extend(forwarded.map(|h| ("x-forwarded-host", h)));
            came(settings, "127.0.0.1", false, &headers).await
        };
        let told = through(public(), Some("media.example.com"), "127.0.0.1:9797").await;
        assert_eq!(told, Road { away: false, reached: at("media.example.com", 443) });
        assert_eq!(through(public(), Some("evil.example"), "127.0.0.1:9797").await.reached, None);
        assert_eq!(through(public(), None, "127.0.0.1:9797").await.reached, None, "the proxy's own name for it");
        assert_eq!(through(public(), None, "media.example.com").await.reached, at("media.example.com", 443));
        assert_eq!(through(settings(), Some("media.lan"), "nas").await, nowhere, "a proxy nobody named");
    }

    #[tokio::test]
    async fn the_owners_networks_win_over_the_built_in_ones() {
        let nets = || RemoteSettings {
            enabled: false,
            home_nets: "203.0.113.0/24".into(),
            away_nets: "10.8.0.0/24".into(),
            ..settings()
        };
        let (status, _, seen) = ask(nets(), "GET", "203.0.113.9", false, &[]).await;
        assert!(status == 200 && seen.unwrap().home);
        assert_eq!(ask(nets(), "GET", "10.8.0.4", false, &[]).await.0, 403);
    }
}
