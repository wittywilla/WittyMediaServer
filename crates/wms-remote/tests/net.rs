// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! Who a request comes from: the classifier, forwarded headers and the owner's lists.

#![allow(clippy::unwrap_used)]

use std::{net::IpAddr, sync::Arc};

use http::HeaderMap;
use wms_remote::{
    ifaces::{Iface, find_vpns, home_subnets_of},
    net::{Client, Input, Net, Policy, Where, limit_key, local_name, parse_nets, secure_hint},
    p2p::P2pConn,
};

fn nets(s: &str) -> Vec<Net> {
    parse_nets(s).unwrap()
}

fn policy() -> Policy {
    Policy { local_v6: Some(Arc::new(Vec::new)), ..Policy::default() }
}

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

fn resolve(p: &Policy, peer: &str, headers: &[(&str, &str)], tls: bool) -> Client {
    let mut h = HeaderMap::new();
    for (k, v) in headers {
        h.append(http::HeaderName::from_bytes(k.as_bytes()).unwrap(), v.parse().unwrap());
    }
    p.resolve(&Input { peer: Some(peer.parse().unwrap()), headers: &h, tls, p2p: None })
}

#[test]
fn classify_table() {
    let cases = [
        ("127.0.0.1", Where::Machine),
        ("::1", Where::Machine),
        ("::ffff:127.0.0.1", Where::Machine),
        ("192.168.1.20", Where::Home),
        ("10.1.2.3", Where::Home),
        ("172.16.0.9", Where::Home),
        ("fe80::1", Where::Home),
        ("169.254.3.4", Where::Home),
        ("fd00::5", Where::Home),
        ("::ffff:192.168.1.20", Where::Home),
        ("100.64.0.1", Where::Vpn),
        ("100.101.102.103", Where::Vpn),
        ("100.127.255.255", Where::Vpn),
        ("fd7a:115c:a1e0::1", Where::Vpn),
        ("8.8.8.8", Where::Internet),
        ("2001:db8::1", Where::Internet),
        ("172.32.0.1", Where::Internet),
        ("100.128.0.1", Where::Internet),
        ("100.63.255.255", Where::Internet),
    ];
    let p = policy();
    for (a, want) in cases {
        assert_eq!(p.classify(Some(ip(a))), want, "{a}");
    }
    assert_eq!(p.classify(None), Where::Internet, "an unknown address counts as the internet");
    assert!(Where::Home.at_home() && Where::Machine.at_home() && !Where::Vpn.at_home() && !Where::Internet.at_home());
}

#[test]
fn owner_lists_win_and_away_wins_most() {
    let p = Policy { home: nets("203.0.113.0/24"), away: nets("10.8.0.0/24"), ..policy() };
    assert_eq!(p.classify(Some(ip("203.0.113.9"))), Where::Home);
    assert_eq!(p.classify(Some(ip("10.8.0.2"))), Where::Vpn, "a VPN of the owner's own counts as away");
    assert_eq!(p.classify(Some(ip("10.9.0.2"))), Where::Home);
}

#[test]
fn home_ipv6_subnets() {
    let p = Policy { local_v6: Some(Arc::new(|| parse_nets("2a02:1234:5678:1::/64").unwrap())), ..Policy::default() };
    assert_eq!(p.classify(Some(ip("2a02:1234:5678:1::abcd"))), Where::Home);
    assert_eq!(p.classify(Some(ip("2a02:1234:5678:2::abcd"))), Where::Internet);
    let home = [
        Iface::new("eth0", "192.168.1.5/24").unwrap(),
        Iface::new("eth0", "2a02:1234::5/64").unwrap(),
        Iface::new("eth0", "fe80::5/64").unwrap(),
    ];
    let got = home_subnets_of(&home);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].to_string(), "2a02:1234::/64");
    let rented = [Iface::new("eth0", "203.0.113.5/24").unwrap(), Iface::new("eth0", "2a02:1234::5/64").unwrap()];
    assert!(home_subnets_of(&rented).is_empty(), "a rented server's neighbours are not home");
}

#[test]
fn forwarded_headers_table() {
    let proxy = Policy { trusted: nets("10.0.0.2, 127.0.0.1"), ..policy() };
    struct C(
        &'static str,
        bool,
        &'static str,
        &'static [(&'static str, &'static str)],
        &'static str,
        Where,
        bool,
        bool,
        bool,
    );
    let cases = [
        C("no proxy, no headers", false, "192.168.1.9:5", &[], "192.168.1.9", Where::Home, false, false, false),
        C(
            "spoofed home address, nobody trusted",
            false,
            "8.8.8.8:5",
            &[("x-forwarded-for", "192.168.1.9"), ("x-forwarded-proto", "https")],
            "8.8.8.8",
            Where::Internet,
            false,
            true,
            false,
        ),
        C(
            "loopback peer, nobody trusted",
            false,
            "127.0.0.1:5",
            &[("x-forwarded-for", "192.168.1.9")],
            "127.0.0.1",
            Where::Internet,
            false,
            true,
            false,
        ),
        C(
            "attacker not in the list",
            true,
            "8.8.4.4:5",
            &[("x-forwarded-for", "127.0.0.1")],
            "8.8.4.4",
            Where::Internet,
            false,
            true,
            false,
        ),
        C(
            "trusted proxy names the client",
            true,
            "10.0.0.2:5",
            &[("x-forwarded-for", "8.8.8.8"), ("x-forwarded-proto", "https")],
            "8.8.8.8",
            Where::Internet,
            true,
            false,
            true,
        ),
        C(
            "made-up entries on the left",
            true,
            "10.0.0.2:5",
            &[("x-forwarded-for", "192.168.1.9, 127.0.0.1, 8.8.8.8")],
            "8.8.8.8",
            Where::Internet,
            true,
            false,
            false,
        ),
        C(
            "two proxies in a row",
            true,
            "127.0.0.1:5",
            &[("x-forwarded-for", "8.8.8.8, 10.0.0.2")],
            "8.8.8.8",
            Where::Internet,
            true,
            false,
            false,
        ),
        C(
            "several lines read as one list",
            true,
            "10.0.0.2:5",
            &[("x-forwarded-for", "192.168.1.9"), ("x-forwarded-for", "8.8.8.8")],
            "8.8.8.8",
            Where::Internet,
            true,
            false,
            false,
        ),
        C(
            "a person at home through the proxy",
            true,
            "10.0.0.2:5",
            &[("x-forwarded-for", "192.168.1.9")],
            "192.168.1.9",
            Where::Home,
            true,
            false,
            false,
        ),
        C(
            "broken entry stops the walk",
            true,
            "10.0.0.2:5",
            &[("x-forwarded-for", "127.0.0.1, nonsense")],
            "10.0.0.2",
            Where::Internet,
            true,
            true,
            false,
        ),
        C(
            "a word for an address",
            true,
            "127.0.0.1:5",
            &[("x-forwarded-for", "unknown")],
            "127.0.0.1",
            Where::Internet,
            true,
            true,
            false,
        ),
        C(
            "an empty entry",
            true,
            "127.0.0.1:5",
            &[("x-forwarded-for", " ")],
            "127.0.0.1",
            Where::Internet,
            true,
            true,
            false,
        ),
        C(
            "with a port",
            true,
            "127.0.0.1:5",
            &[("x-forwarded-for", "8.8.8.8:51234")],
            "8.8.8.8",
            Where::Internet,
            true,
            false,
            false,
        ),
        C(
            "with brackets",
            true,
            "127.0.0.1:5",
            &[("x-forwarded-for", "[2001:4860:4860::8888]")],
            "2001:4860:4860::8888",
            Where::Internet,
            true,
            false,
            false,
        ),
        C(
            "with both",
            true,
            "127.0.0.1:5",
            &[("x-forwarded-for", "[2001:4860:4860::8888]:443")],
            "2001:4860:4860::8888",
            Where::Internet,
            true,
            false,
            false,
        ),
        C(
            "last proto wins",
            true,
            "10.0.0.2:5",
            &[("x-forwarded-for", "8.8.8.8"), ("x-forwarded-proto", "http, https")],
            "8.8.8.8",
            Where::Internet,
            true,
            false,
            true,
        ),
        C(
            "the proxy's own machine, no headers",
            true,
            "127.0.0.1:5",
            &[],
            "127.0.0.1",
            Where::Machine,
            false,
            false,
            false,
        ),
    ];
    for C(name, with, peer, hs, want_ip, place, proxied, unverified, secure) in cases {
        let p = if with { &proxy } else { &policy() };
        let got = resolve(p, peer, hs, false);
        assert_eq!(got.ip, Some(ip(want_ip)), "{name}");
        assert_eq!(
            (got.place, got.proxied, got.unverified, got.secure),
            (place, proxied, unverified, secure),
            "{name}"
        );
    }
}

#[test]
fn default_policy_trusts_nobody() {
    let p = Policy::default();
    let got = resolve(&p, "127.0.0.1:5", &[("x-forwarded-for", "192.168.1.9")], false);
    assert!(got.place == Where::Internet && got.unverified);
    let got = resolve(&p, "127.0.0.1:5", &[], false);
    assert!(got.place == Where::Machine && got.direct());
}

#[test]
fn the_forwarded_header_is_never_believed() {
    for p in [policy(), Policy { trusted: nets("127.0.0.1"), ..policy() }] {
        let got = resolve(&p, "127.0.0.1:5", &[("forwarded", "for=192.168.1.9;proto=https")], false);
        assert!(got.place == Where::Internet && got.unverified && !got.secure);
    }
}

#[test]
fn other_signs_of_a_proxy() {
    let p = policy();
    for h in [
        "x-real-ip",
        "cf-connecting-ip",
        "true-client-ip",
        "fly-client-ip",
        "x-client-ip",
        "x-original-forwarded-for",
        "x-forwarded-host",
        "x-forwarded-port",
        "via",
        "front-end-https",
    ] {
        for peer in ["127.0.0.1:5000", "192.168.1.9:5000", "[::1]:5000"] {
            let c = resolve(&p, peer, &[(h, "8.8.8.8")], false);
            assert!(c.place == Where::Internet && c.unverified && !c.secure, "{h} from {peer}");
        }
    }
    let tp = Policy { trusted: nets("127.0.0.1/32"), ..policy() };
    let c = resolve(
        &tp,
        "127.0.0.1:5000",
        &[
            ("x-forwarded-for", "192.168.1.20"),
            ("x-real-ip", "192.168.1.20"),
            ("x-forwarded-proto", "https"),
            ("via", "1.1 edge"),
        ],
        false,
    );
    assert!(c.place == Where::Home && !c.unverified && c.secure, "a trusted proxy that says who is believed");
    let c = resolve(&tp, "127.0.0.1:5000", &[("x-forwarded-proto", "https")], false);
    assert!(c.place == Where::Internet && c.unverified, "a trusted proxy that doesn't say who");
}

#[test]
fn secure_flag_and_hint() {
    let p = Policy::default();
    let c = resolve(&p, "8.8.8.8:5", &[("x-forwarded-proto", "https")], false);
    assert!(!c.secure, "an untrusted header is not encryption");
    let mut h = HeaderMap::new();
    assert!(!secure_hint(&h, false));
    h.insert("x-forwarded-proto", "https".parse().unwrap());
    assert!(secure_hint(&h, false), "the hint follows the header");
    assert!(secure_hint(&HeaderMap::new(), true));
    assert!(resolve(&p, "8.8.8.8:5", &[], true).secure, "direct TLS is encrypted");
}

#[test]
fn parse_nets_reads_and_refuses() {
    let got = parse_nets(" 10.0.0.2, 192.168.1.0/24\n2001:db8::/48;::ffff:172.16.0.1 ").unwrap();
    let want = ["10.0.0.2/32", "192.168.1.0/24", "2001:db8::/48", "172.16.0.1/32"];
    assert_eq!(got.iter().map(ToString::to_string).collect::<Vec<_>>(), want);
    for bad in ["0.0.0.0/0", "::/0", "1.0.0.0/7", "2000::/16", "example.com", "10.0.0.1/99", "::ffff:0.0.0.0/96"] {
        assert!(parse_nets(bad).is_err(), "{bad}");
    }
    assert!(parse_nets("").unwrap().is_empty());
    assert!(parse_nets(&"10.0.0.1,".repeat(65)).is_err());
}

#[test]
fn limit_key_groups_ipv6_networks() {
    let k = |s| limit_key(Some(ip(s)));
    assert_eq!(k("2001:db8:1:2:aaaa::1"), k("2001:db8:1:2:bbbb::9"));
    assert_ne!(k("2001:db8:1:3::1"), k("2001:db8:1:2:aaaa::1"));
    assert_ne!(k("192.0.2.1"), k("192.0.2.2"));
    assert_eq!(k("::ffff:192.0.2.1"), "192.0.2.1");
}

#[test]
fn vpns_are_found_by_card_name() {
    let got = find_vpns(&[
        Iface::new("Tailscale", "100.100.1.2/32").unwrap(),
        Iface::new("wt0", "100.90.1.2/16").unwrap(),
        Iface::new("utun4", "100.70.1.2/32").unwrap(),
        Iface::new("Ethernet", "100.64.8.8/24").unwrap(),
        Iface::new("Wi-Fi", "192.168.1.5/24").unwrap(),
    ]);
    let kinds: Vec<&str> = got.iter().map(|v| v.kind.as_str()).collect();
    assert_eq!(kinds, ["Tailscale", "NetBird", "VPN"]);
}

#[test]
fn local_names() {
    assert!(local_name("localhost") && local_name("mybox") && local_name("tv.local") && local_name("x.home.arpa."));
    assert!(!local_name("example.com") && !local_name(""));
}

#[test]
fn p2p_is_never_at_home() {
    let mut h = HeaderMap::new();
    h.insert("x-forwarded-for", "192.168.1.9".parse().unwrap());
    // A p2p connection whose underneath address is this very machine, a home address, or nothing.
    let p = Policy { home: nets("203.0.113.0/24"), ..policy() };
    for addr in [Some(ip("127.0.0.1")), Some(ip("192.168.1.9")), Some(ip("203.0.113.5")), None, Some(ip("::1"))] {
        let conn =
            P2pConn { addr, device: "dev".into(), relayed: false, relay: String::new(), known: true, local: true };
        let c =
            p.resolve(&Input { peer: Some("127.0.0.1:5".parse().unwrap()), headers: &h, tls: false, p2p: Some(&conn) });
        assert_eq!(c.place, Where::Internet, "{addr:?}");
        assert!(c.p2p && c.secure && !c.unverified && c.p2p_device == "dev");
        let a = c.ip.unwrap();
        assert!(
            Policy::default().classify(Some(a)) == Where::Internet && !p.classify(Some(a)).at_home(),
            "counted under {a}"
        );
    }
    // The public address of a direct connection is kept; the local hint is only a hint.
    let conn = P2pConn {
        addr: Some(ip("8.8.8.8")),
        device: "d".into(),
        relayed: false,
        relay: String::new(),
        known: false,
        local: true,
    };
    let c = conn.client();
    assert_eq!((c.ip, c.place, c.p2p_local), (Some(ip("8.8.8.8")), Where::Internet, true));
    let relayed = P2pConn { relayed: true, relay: "r1".into(), ..conn };
    let c = relayed.client();
    assert!(!c.p2p_local && c.p2p_relayed && c.p2p_relay == "r1" && c.place == Where::Internet);
}
