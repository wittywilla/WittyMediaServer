// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The status in words, and the owner's settings.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use wms_remote::{
    https::{HttpsMode, valid_domain},
    settings::{NetState, RemoteConfig, RemoteSettings, SettingsError, lan_discovery_on, other_machine, parse_rate},
    words::{Facts, Level, PLAIN_AWAY_WARNING, SUBJECTS, Way, WayState, ago, describe},
};

fn t(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

fn way(kind: &str, label: &str, url: &str, state: WayState) -> Way {
    Way { kind: kind.into(), label: label.into(), url: url.into(), state, ..Way::default() }
}

fn facts(on: bool) -> Facts {
    Facts { on, local_only: false, plain_away: false, ways: vec![], proof: None, now: t(1_800_000_000) }
}

#[test]
fn describe_names_what_it_is_about() {
    let now = t(1_800_000_000);
    let vpn = way("vpn", "Tailscale", "http://100.101.102.103:9797", WayState::Waiting);
    let https = way("https", "The internet, over HTTPS", "https://media.example.com", WayState::Waiting);
    let mut broken = https.clone();
    broken.state = WayState::Problem;
    broken.detail = "The HTTPS port isn't open.".into();
    let mut seen = vpn.clone();
    seen.state = WayState::Ok;
    seen.last_seen = Some(now - Duration::from_secs(180));
    let with = |ways: Vec<Way>, proof: Option<SystemTime>| Facts { ways, proof, ..facts(true) };
    let cases: Vec<(&str, Facts, Level, &str, Vec<&str>)> = vec![
        (
            "home only",
            facts(false),
            Level::Good,
            "Home network only",
            vec!["by your choice", "can connect", "mobile data"],
        ),
        (
            "no way in",
            with(vec![], None),
            Level::Waiting,
            "Reachable away from home: not yet",
            vec!["no way in", "mobile data can't connect"],
        ),
        (
            "set up, not seen",
            with(vec![https.clone()], None),
            Level::Waiting,
            "Reachable away from home: not yet",
            vec!["router may not be sending", "Run the check"],
        ),
        (
            "vpn set up",
            with(vec![vpn.clone()], None),
            Level::Waiting,
            "Reachable away from home: not yet",
            vec!["isn't known"],
        ),
        (
            "in the way",
            with(vec![broken.clone()], None),
            Level::Fault,
            "Reachable away from home: no",
            vec!["can't connect", "HTTPS port isn't open"],
        ),
        (
            "seen through vpn",
            with(vec![seen.clone()], None),
            Level::Good,
            "Reachable away from home: yes",
            vec!["through Tailscale at http://100.101.102.103:9797, with Tailscale switched on", "3 minutes ago"],
        ),
        (
            "proved",
            with(vec![https.clone()], Some(now - Duration::from_secs(120))),
            Level::Good,
            "Reachable away from home: yes",
            vec!["Checked from outside with your phone, 2 minutes ago"],
        ),
        (
            "one works, one doesn't",
            with(vec![seen, broken], None),
            Level::Waiting,
            "Reachable away from home: yes",
            vec!["Another way in has a problem"],
        ),
    ];
    for (name, f, level, subject, has) in cases {
        let s = describe(&f);
        assert_eq!((s.level, s.subject.as_str()), (level, subject), "{name}");
        let all = [&s.subject, &s.summary, &s.home, &s.away, &s.checked].map(String::as_str).join(" | ");
        for w in has {
            assert!(all.contains(w), "{name}: {all:?} lacks {w:?}");
        }
        for line in [&s.subject, &s.summary, &s.home, &s.away, &s.checked] {
            assert!(!line.is_empty(), "{name}");
            for bare in ["On", "Off", "on", "off"] {
                assert!(line != bare && !line.ends_with(&format!(": {bare}")), "{name}: {line}");
            }
        }
        assert!(s.home.starts_with("Devices at home: ") && s.away.starts_with("Devices away from home: "), "{name}");
    }
}

#[test]
fn an_address_is_said_once() {
    let a = Way { state: WayState::Ok, ..way("https", "", "https://media.example.com", WayState::Ok) };
    let b = way("proxy", "", "https://media.example.com", WayState::Ok);
    let s = describe(&Facts { ways: vec![a, b], ..facts(true) });
    assert_eq!(s.summary.matches("media.example.com").count(), 1, "{}", s.summary);
}

#[test]
fn ago_in_words() {
    let now = t(1_800_000_000);
    for (d, want) in [(30, "just now"), (120, "2 minutes ago"), (3 * 3600, "3 hours ago"), (50 * 3600, "2 days ago")] {
        assert_eq!(ago(now - Duration::from_secs(d), now), want);
    }
}

#[test]
fn plain_away_is_always_said() {
    let plain = way("plain", "", "http://203.0.113.7:9797", WayState::Ok);
    for f in [
        Facts { plain_away: true, ..facts(true) },
        Facts { plain_away: true, ways: vec![plain.clone()], ..facts(true) },
    ] {
        assert_eq!(describe(&f).warning, PLAIN_AWAY_WARNING);
    }
    assert!(describe(&Facts { plain_away: true, ..facts(false) }).warning.is_empty());
    assert!(describe(&Facts { plain_away: true, ways: vec![plain], ..facts(true) }).summary.contains("unencrypted"));
}

#[test]
fn the_guide_uses_the_same_words() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/REMOTE.md");
    let Ok(guide) = std::fs::read_to_string(path) else { return };
    for s in SUBJECTS {
        assert!(guide.contains(s), "docs/REMOTE.md doesn't mention {s:?}");
    }
}

// ---------------------------------------------------------------- settings

#[test]
fn defaults_and_unreadable_settings() {
    let d = RemoteSettings::default();
    assert_eq!((d.https_mode.as_str(), d.https_port, d.external_port, d.enabled), ("off", 9443, 443, false));
    assert_eq!(RemoteSettings::load(None), d);
    assert_eq!(RemoteSettings::load(Some("{not json")), d, "unreadable counts as off");
    let s = RemoteSettings::load(Some(r#"{"enabled":true,"method":"proxy","httpsPort":9444}"#));
    assert!(s.enabled && s.method == "proxy" && s.https_port == 9444 && s.external_port == 443);
    let back = RemoteSettings::load(Some(&s.to_json()));
    assert_eq!(back, s);
    assert!(s.to_json().contains("\"publicUrl\""), "the stored names are the 0.9 names");
}

fn valid(f: impl FnOnce(&mut RemoteSettings)) -> Result<RemoteSettings, SettingsError> {
    let mut s = RemoteSettings::default();
    f(&mut s);
    s.validate("[::]:9797").map(|()| s)
}

#[test]
fn validate_every_choice() {
    assert_eq!(valid(|s| s.method = "carrier-pigeon".into()).unwrap_err(), SettingsError::Method);
    for m in ["", "tailscale", "netbird", "router", "proxy", "vps"] {
        assert!(valid(|s| s.method = m.into()).is_ok());
    }
    assert_eq!(valid(|s| s.public_url = "http://media.example.com".into()).unwrap_err(), SettingsError::PublicUrlPlain);
    for bad in
        ["https://media.example.com/path", "https://u@media.example.com", "media.example.com", "https://x.com?q=1"]
    {
        assert_eq!(valid(|s| s.public_url = bad.into()).unwrap_err(), SettingsError::PublicUrlShape, "{bad}");
    }
    assert_eq!(
        valid(|s| s.public_url = " https://media.example.com:8443/ ".into()).unwrap().public_url,
        "https://media.example.com:8443"
    );
    assert!(matches!(
        valid(|s| s.trusted_proxies = "nonsense".into()),
        Err(SettingsError::Nets { label: "Trusted proxies", .. })
    ));
    assert!(matches!(
        valid(|s| s.home_nets = "0.0.0.0/0".into()),
        Err(SettingsError::Nets { label: "Home networks", .. })
    ));
    assert!(matches!(valid(|s| s.away_nets = "x".into()), Err(SettingsError::Nets { label: "Away networks", .. })));
    for h in [0, 360, 480, 720, 1080, 1440, 2160] {
        assert!(valid(|s| s.max_height = h).is_ok());
    }
    assert_eq!(valid(|s| s.max_height = 500).unwrap_err(), SettingsError::Height);
    assert!(
        valid(|s| s.max_bitrate = "4M".into()).is_ok()
            && valid(|s| s.max_bitrate = "250k".into()).is_ok()
            && valid(|s| s.max_bitrate = "1000M".into()).is_ok()
    );
    for b in ["100k", "2000M", "fast"] {
        assert_eq!(valid(|s| s.max_bitrate = b.into()).unwrap_err(), SettingsError::Bitrate, "{b}");
    }
    assert_eq!(valid(|s| s.https_port = 0).unwrap().https_port, 9443);
    assert_eq!(valid(|s| s.https_port = 70000).unwrap_err(), SettingsError::HttpsPort);
    assert_eq!(valid(|s| s.https_port = 9797).unwrap_err(), SettingsError::HttpsPortTaken);
    assert_eq!(valid(|s| s.external_port = 0).unwrap().external_port, 443);
    assert_eq!(valid(|s| s.external_port = 70000).unwrap_err(), SettingsError::ExternalPort);
    assert_eq!(valid(|s| s.email = "nobody".into()).unwrap_err(), SettingsError::Email);
    assert!(valid(|s| s.email = "me@example.com".into()).is_ok());
    assert_eq!(valid(|s| s.https_mode = "magic".into()).unwrap_err(), SettingsError::HttpsMode);
}

#[test]
fn validate_https_modes() {
    let acme = |s: &mut RemoteSettings| {
        s.https_mode = "acme".into();
        s.domain = " Media.Example.COM ".into();
        s.accept_terms = true;
    };
    assert_eq!(valid(acme).unwrap().domain, "media.example.com");
    assert_eq!(
        valid(|s| {
            acme(s);
            s.domain = "localhost".into()
        })
        .unwrap_err(),
        SettingsError::Domain
    );
    assert_eq!(
        valid(|s| {
            acme(s);
            s.accept_terms = false
        })
        .unwrap_err(),
        SettingsError::Terms
    );
    let cert = |s: &mut RemoteSettings| {
        s.https_mode = "cert".into();
        s.cert_file = if cfg!(windows) { "C:\\c.pem".into() } else { "/etc/c.pem".into() };
        s.key_file = if cfg!(windows) { "C:\\k.pem".into() } else { "/etc/k.pem".into() };
    };
    assert!(valid(cert).is_ok());
    assert_eq!(
        valid(|s| {
            cert(s);
            s.key_file = "k.pem".into()
        })
        .unwrap_err(),
        SettingsError::FullPath
    );
    assert_eq!(
        valid(|s| {
            cert(s);
            s.cert_file = "\\\\nas\\share\\c.pem".into()
        })
        .unwrap_err(),
        SettingsError::OtherMachine
    );
    assert_eq!(valid(|s| s.port_mapping = true).unwrap_err(), SettingsError::MappingNeedsHttps);
    assert!(
        valid(|s| {
            acme(s);
            s.port_mapping = true
        })
        .is_ok()
    );
    assert!(other_machine("//host/share") && other_machine("\\??\\UNC\\h\\s") && !other_machine("/home/me"));
}

#[test]
fn domains_and_rates() {
    for ok in ["media.example.com", "a-b.example.org", "x1.y2.example.net"] {
        assert!(valid_domain(ok), "{ok}");
    }
    for bad in [
        "",
        "localhost",
        "192.168.1.5",
        "-a.example.com",
        "a-.example.com",
        "Media.example.com",
        "a b.example.com",
        "a..example.com",
        "ex_ample.com",
        "::1",
    ] {
        assert!(!valid_domain(bad), "{bad}");
    }
    assert!(!valid_domain(&format!("{}.com", "a".repeat(64))));
    assert_eq!(
        (
            parse_rate("4M"),
            parse_rate("250k"),
            parse_rate("1.5M"),
            parse_rate("900000"),
            parse_rate("-1"),
            parse_rate("x")
        ),
        (4_000_000, 250_000, 1_500_000, 900_000, 0, 0)
    );
}

#[test]
fn start_up_keys_outrank_the_setting() {
    let mut cfg = RemoteSettings { trusted_proxies: "10.0.0.2".into(), ..RemoteSettings::default() };
    let off = NetState::build(cfg.clone(), &RemoteConfig::default());
    assert!(!off.on && !off.forced);
    let forced = NetState::build(
        cfg.clone(),
        &RemoteConfig {
            remote_access: Some(true),
            trusted_proxies: Some("10.0.0.3, 192.168.0.0/24".into()),
            public_url: None,
        },
    );
    assert!(forced.on && forced.forced);
    assert_eq!(forced.policy.trusted.len(), 3, "the key is added to the list in Settings");
    let by_url = NetState::build(
        cfg.clone(),
        &RemoteConfig { public_url: Some("https://tv.example.org/".into()), ..RemoteConfig::default() },
    );
    assert!(by_url.forced && by_url.public_url == "https://tv.example.org" && by_url.public_host == "tv.example.org");
    // A list that can't be read counts as empty: less trust, never more.
    cfg.trusted_proxies = "garbage".into();
    assert!(NetState::build(cfg.clone(), &RemoteConfig::default()).policy.trusted.is_empty());
    // The address follows the domain for Let's Encrypt, and the outside port when it isn't 443.
    cfg = RemoteSettings {
        enabled: true,
        https_mode: "acme".into(),
        domain: "media.example.com".into(),
        external_port: 8443,
        max_height: 720,
        max_bitrate: "4M".into(),
        ..RemoteSettings::default()
    };
    let n = NetState::build(cfg, &RemoteConfig::default());
    assert_eq!(
        (n.public_url.as_str(), n.public_host.as_str(), n.cap_bits, n.cap_tag.as_str()),
        ("https://media.example.com:8443", "media.example.com:8443", 4_000_000, "-cap720-4000")
    );
    // Files and streams to someone away are held to the limit and a quarter; at home, and on this computer, nothing.
    assert_eq!(n.send_rate(wms_remote::net::Where::Internet), 5_000_000);
    assert_eq!(n.send_rate(wms_remote::net::Where::Vpn), 5_000_000);
    assert_eq!(n.send_rate(wms_remote::net::Where::Home), 0);
    assert_eq!(n.send_rate(wms_remote::net::Where::Machine), 0);
    assert_eq!(
        NetState::build(RemoteSettings::default(), &RemoteConfig::default())
            .send_rate(wms_remote::net::Where::Internet),
        0
    );
    let h = n.https_config("");
    assert!(h.mode == HttpsMode::Acme && h.port == 9443 && h.domain == "media.example.com");
    assert_eq!(
        NetState::build(RemoteSettings::default(), &RemoteConfig::default()).https_config("").mode,
        HttpsMode::Off
    );
}

#[test]
fn port_mapping_only_when_everything_is_on() {
    let on =
        RemoteSettings { enabled: true, https_mode: "cert".into(), port_mapping: true, ..RemoteSettings::default() };
    assert_eq!(NetState::build(on.clone(), &RemoteConfig::default()).wants_port_mapping(), Some((443, 9443)));
    assert_eq!(
        NetState::build(RemoteSettings { enabled: false, ..on.clone() }, &RemoteConfig::default()).wants_port_mapping(),
        None
    );
    assert_eq!(
        NetState::build(RemoteSettings { port_mapping: false, ..on }, &RemoteConfig::default()).wants_port_mapping(),
        None
    );
}

#[test]
fn lan_discovery_setting() {
    assert!(lan_discovery_on(None) && lan_discovery_on(Some("1")) && lan_discovery_on(Some("")));
    assert!(!lan_discovery_on(Some("0")) && !lan_discovery_on(Some(" 0 ")));
}
