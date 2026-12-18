// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What the helper has reported, in plain words: one line for each thing a device away from home needs, in the order it
//! needs them, each with what to do when it isn't there, and a verdict in one line. Nothing here asks anyone outside;
//! it reads what the helper already knows.

use std::net::IpAddr;

use crate::{control::State, settings::Settings};

/// How a line of the check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Say {
    /// Fine.
    Ok,
    /// Works, but could be better, or not known yet.
    Warn,
    /// Doesn't work.
    Fail,
    /// Turned off by the owner.
    Off,
}

impl Say {
    /// The word the contract uses.
    pub fn word(self) -> &'static str {
        match self {
            Say::Ok => "ok",
            Say::Warn => "warn",
            Say::Fail => "fail",
            Say::Off => "off",
        }
    }
}

/// One line of the check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// A stable name, for programs.
    pub id: &'static str,
    /// What it is about.
    pub title: &'static str,
    /// How it came out.
    pub state: Say,
    /// What is the case, in words.
    pub detail: String,
    /// What to do about it, when there is something.
    pub next: String,
}

/// The answer in one line, for someone who doesn't want to read about routers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// `ok`, `warn`, `fail` or `wait`.
    pub state: &'static str,
    /// The line.
    pub title: String,
    /// What it means.
    pub detail: String,
    /// What the owner can do.
    pub todo: Vec<String>,
}

/// How long after starting the helper is given before a missing answer counts as a failure, in seconds.
const SETTLE: i64 = 3 * 60;

fn is_public(addr: &str) -> bool {
    let parts: Vec<&str> = addr.split('/').collect();
    if parts.len() < 3 || !matches!(parts[1], "ip4" | "ip6") || addr.contains("/p2p-circuit") {
        return false;
    }
    match parts[2].parse::<IpAddr>() {
        Ok(IpAddr::V4(a)) => {
            let [first, second, ..] = a.octets();
            !(a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_broadcast()
                || a.is_documentation()
                || (first == 100 && second & 0xc0 == 64))
        }
        Ok(IpAddr::V6(a)) => {
            let first = a.segments()[0];
            !(a.is_loopback() || a.is_unspecified() || first & 0xfe00 == 0xfc00 || first & 0xffc0 == 0xfe80)
                && first & 0xe000 == 0x2000
        }
        Err(_) => false,
    }
}

/// Which kinds of address a list holds, and on which port: not the addresses themselves. A page about this is shown
/// and shared, and a home's address is nobody else's business.
fn kinds(addrs: &[String]) -> String {
    let (mut four, mut six, mut port) = (false, false, "");
    for a in addrs {
        let p: Vec<&str> = a.split('/').collect();
        if p.len() < 5 {
            continue;
        }
        four |= p[1] == "ip4";
        six |= p[1] == "ip6";
        if port.is_empty() {
            port = p[4];
        }
    }
    let kind = match (four, six) {
        (true, true) => "public IPv4 and IPv6 addresses",
        (true, false) => "a public IPv4 address",
        (false, true) => "a public IPv6 address",
        _ => "a public address",
    };
    if port.is_empty() { kind.to_owned() } else { format!("{kind} (port {port})") }
}

/// The check, from the owner's choices, whether the helper runs, what it reported, and how many devices are listed.
pub fn checks(settings: &Settings, running: bool, state: &State, devices: usize, now: i64) -> Vec<Check> {
    let mut out = Vec::new();
    let mut add = |id, title, state: Say, detail: &str, next: &str| {
        out.push(Check { id, title, state, detail: detail.to_owned(), next: next.to_owned() });
    };
    if !settings.enabled {
        add(
            "on",
            "Private connections",
            Say::Fail,
            "They're off, so no device can reach this server away from home this way.",
            "Turn on private connections on this page.",
        );
        return out;
    }
    if !running {
        add(
            "on",
            "Private connections",
            Say::Fail,
            "They're on, but haven't started.",
            "Turn them off and on again. If they still don't start, look in the server's log under Private connections.",
        );
        return out;
    }
    let port = if state.port > 0 { state.port } else { settings.port };
    add("on", "Private connections", Say::Ok, &format!("On, on port {port} (UDP and TCP)."), "");
    if settings.devices_only {
        add(
            "devicesOnly",
            "Only paired devices",
            Say::Ok,
            "Only devices on this server's list can connect. A new device joins with an invite or a code.",
            "",
        );
    } else {
        add(
            "devicesOnly",
            "Only paired devices",
            Say::Warn,
            "Any device with this server's connection ID can reach its sign-in page.",
            "Turn on \u{201c}Only paired devices\u{201d} below: it is all the apps need.",
        );
    }
    if devices == 0 {
        add(
            "devices",
            "Paired devices",
            Say::Warn,
            "No device is paired yet.",
            "Use Connect a device to show the device an invite.",
        );
    } else {
        add("devices", "Paired devices", Say::Ok, &format!("{devices} paired."), "");
    }

    let young = now - state.started < SETTLE;
    let layers = settings.layers;
    if !layers.dht {
        add(
            "dht",
            "Address book",
            Say::Off,
            "Off. Devices find this server only at addresses they remember, and a TV can't join by a code.",
            "Turn on the public address book below, or connect devices with an invite link.",
        );
    } else if state.dht_peers > 0 {
        add(
            "dht",
            "Address book",
            Say::Ok,
            &format!(
                "This server is listed, so devices can find it by its ID ({} computers in touch).",
                state.dht_peers
            ),
            "",
        );
    } else if young {
        add(
            "dht",
            "Address book",
            Say::Warn,
            "Still joining. This takes a minute or two after starting.",
            "Check again in two minutes.",
        );
    } else {
        add(
            "dht",
            "Address book",
            Say::Fail,
            "No computer in the address book answered, so devices away can't find this server by its ID.",
            "Check that this computer's firewall lets WittyMediaServer connect out over UDP and TCP.",
        );
    }

    let own_ok = state.own_relays.iter().filter(|r| r.state == "ok").count();
    let own_bad = state.own_relays.iter().find(|r| r.state != "ok" && !r.error.is_empty()).map(|r| r.error.as_str());
    let held = state.relays.len();
    if !layers.relay {
        add(
            "relay",
            "Relay reservation",
            Say::Off,
            "Relays are off, so a device can only connect if this server can be reached straight from the internet.",
            "Turn relays on below unless a public address shows as reachable.",
        );
    } else if let Some(error) = own_bad {
        add(
            "relay",
            "Relay reservation",
            Say::Fail,
            &format!("Your WittyRelay didn't give this server a place: {error}"),
            "Check the relay's address and access key under \u{201c}Your own WittyRelay\u{201d}.",
        );
    } else if own_ok > 0 {
        add(
            "relay",
            "Relay reservation",
            Say::Ok,
            &format!("Your WittyRelay holds a place for this server ({} relays in all).", held.max(own_ok)),
            "",
        );
    } else if held > 0 {
        add(
            "relay",
            "Relay reservation",
            Say::Ok,
            &format!(
                "{held} relays hold a place for this server. Public relays only introduce a device; a relay of your own \
                 carries the connection when a direct one can't be made."
            ),
            "",
        );
    } else if young {
        add(
            "relay",
            "Relay reservation",
            Say::Warn,
            "Not held yet. This takes a minute or two after starting.",
            "Check again in two minutes.",
        );
    } else {
        add(
            "relay",
            "Relay reservation",
            Say::Fail,
            "No relay holds a place for this server, so a device can't reach it unless it can be reached straight from the internet.",
            "Add a relay of your own below (your own WittyRelay), or check this computer's firewall.",
        );
    }

    if !state.reachable.is_empty() {
        add(
            "public",
            "Public addresses",
            Say::Ok,
            &format!("Computers outside reached this server at {}.", kinds(&state.reachable)),
            "",
        );
    } else if state.reachability == "private" || !state.unreachable.is_empty() {
        add(
            "public",
            "Public addresses",
            Say::Warn,
            "Computers outside tried this server's addresses and couldn't get in, so devices connect through a relay or by hole punching.",
            "For direct connections, turn on UPnP or NAT-PMP in your router, or forward this port to this computer.",
        );
    } else {
        add(
            "public",
            "Public addresses",
            Say::Warn,
            "No public address is known yet: this server may be behind a router, so devices connect through a relay or by hole punching.",
            "Check again in a few minutes.",
        );
    }

    let map = &state.mapping;
    if !layers.port_map {
        add(
            "upnp",
            "Router port forwarding (UPnP)",
            Say::Off,
            "Off: this server doesn't ask the router to forward its port.",
            "",
        );
    } else if map.on && map.shared {
        add(
            "upnp",
            "Router port forwarding (UPnP)",
            Say::Warn,
            "The router forwarded the port, but its own outside address is shared (a second router, or the internet provider's), so it can't be reached from the internet.",
            "Use a relay of your own, or ask your internet provider for a public address.",
        );
    } else if map.on {
        let protocol = if map.protocol.is_empty() { "UPnP" } else { &map.protocol };
        add(
            "upnp",
            "Router port forwarding (UPnP)",
            Say::Ok,
            &format!("The router forwards the port ({protocol})."),
            "",
        );
    } else if !map.error.is_empty() {
        add(
            "upnp",
            "Router port forwarding (UPnP)",
            Say::Warn,
            &format!("The router didn't forward the port: {}", map.error),
            "Look for UPnP or NAT-PMP in your router's settings and turn it on. It isn't needed if a relay holds a place.",
        );
    } else {
        add(
            "upnp",
            "Router port forwarding (UPnP)",
            Say::Warn,
            "No router answered. It isn't needed if a relay holds a place.",
            "",
        );
    }

    let six =
        state.reachable.iter().chain(&state.unreachable).filter(|a| a.starts_with("/ip6/") && is_public(a)).count();
    if !layers.ipv6 {
        add("ipv6", "IPv6", Say::Off, "Off: this server doesn't ask the router to let IPv6 connections in.", "");
    } else if six > 0 && map.pinholes > 0 {
        add(
            "ipv6",
            "IPv6",
            Say::Ok,
            "This server has a public IPv6 address, and the router lets connections in to it.",
            "",
        );
    } else if six > 0 {
        add(
            "ipv6",
            "IPv6",
            Say::Ok,
            "This server has a public IPv6 address. Devices on IPv6 networks may connect straight to it if the router lets them in.",
            "",
        );
    } else {
        add("ipv6", "IPv6", Say::Warn, "No public IPv6 address. That's common, and nothing needs doing.", "");
    }
    out
}

/// The verdict, from what the helper reported.
pub fn verdict(settings: &Settings, state: &State, now: i64) -> Verdict {
    let layers = settings.layers;
    let own_ok = state.own_relays.iter().filter(|r| r.state == "ok").count();
    let own_bad = state.own_relays.iter().find(|r| r.state != "ok" && !r.error.is_empty()).map(|r| r.error.clone());
    let community = state.relays.iter().find(|r| r.community);
    let have_relay = community.is_some() || own_ok > 0;
    let direct =
        !state.reachable.is_empty() || (state.mapping.on && !state.mapping.shared && state.unreachable.is_empty());
    let punch = state.nat_udp == "open" || state.nat_tcp == "open";
    let strict = (state.nat_udp == "strict" && state.nat_tcp != "open") || (state.mapping.shared && !punch);
    let add_relay = "For those, run your own WittyRelay and add it under \u{201c}Your own WittyRelay\u{201d} below.";
    let allows =
        community.filter(|r| !r.allows.is_empty()).map(|r| format!(" It allows: {}", r.allows)).unwrap_or_default();
    let say = |state, title: &str, detail: &str, todo: &[&str]| Verdict {
        state,
        title: title.to_owned(),
        detail: detail.to_owned(),
        todo: todo.iter().map(|t| (*t).to_owned()).collect(),
    };
    let mut v = if !layers.relay && !direct {
        say(
            "warn",
            "Only direct connections are allowed, and none has worked yet",
            "Relays are turned off, so hole punching is too. Devices away from home can only connect if your router forwards a port or lets IPv6 in.",
            &[
                "Turn Relays on under Private connection options. Public relays carry only the introduction; a relay of your own carries more.",
            ],
        )
    } else if direct {
        say(
            "ok",
            "Direct connection works",
            "Other computers on the internet connected straight to this server. Your devices will too, from any network.",
            &[],
        )
    } else if punch {
        let mut v = say(
            "ok",
            "Direct connection works",
            "Your router lets a device and this server connect straight to each other (hole punching). That works from most home and mobile networks. A strict network on the device's side (some offices, schools and hotels) can still stop it.",
            &[],
        );
        if have_relay {
            v.detail.push_str(&format!(" On those, your devices go through your relay.{allows}"));
        } else {
            v.todo.push(add_relay.to_owned());
        }
        v
    } else if strict && have_relay {
        say(
            "ok",
            "Connections will go through your relay",
            &format!(
                "Your network blocks direct connections from outside, so devices away from home connect through your relay. It can't see what it carries: that's encrypted between the device and this server.{allows}"
            ),
            &["For direct connections as well, turn on UPnP or NAT-PMP in your router's settings, then test again."],
        )
    } else if strict {
        say(
            "warn",
            "Your network blocks direct connections; away from home, devices need your own WittyRelay",
            "Your router (or your internet provider, if it shares one address between customers) stops devices outside from connecting straight in, and hole punching can't get through it. The public relays only introduce devices; they don't carry films.",
            &[
                "Look for UPnP or NAT-PMP in your router's settings and turn it on, then test again.",
                "Or run your own WittyRelay and add it under \u{201c}Your own WittyRelay\u{201d} below.",
            ],
        )
    } else if !layers.dht && state.relays.is_empty() && own_ok == 0 {
        say(
            "warn",
            "Devices can only use addresses they already know",
            "The public address book is off and no relay is held, so a device that is away finds this server only at an address it remembers.",
            &["Turn the Public address book on under Private connection options."],
        )
    } else if state.dht_peers == 0 && state.relays.is_empty() && own_ok == 0 && now - state.started > SETTLE {
        say(
            "fail",
            "This server can't reach the internet for private connections",
            "Nothing outside answered: not the public address book, not a relay. A firewall on this computer or the network may block outgoing UDP and TCP.",
            &[
                "Check that this computer's firewall lets WittyMediaServer connect out.",
                "On an office or school network this may not be allowed: use a private network instead.",
            ],
        )
    } else {
        say(
            "wait",
            "Still finding out",
            "It takes a few minutes after turning this on for other computers to try connecting to this server. Test again in five minutes.",
            &[],
        )
    };
    if let Some(error) = own_bad {
        v.todo.push(format!("Your WittyRelay isn't working: {error}"));
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::{Mapping, OwnRelayState, RelayState};

    fn on() -> Settings {
        Settings { enabled: true, port: 24000, ..Settings::default() }
    }

    fn find<'a>(list: &'a [Check], id: &str) -> &'a Check {
        list.iter().find(|c| c.id == id).unwrap_or_else(|| panic!("no {id} in {list:?}"))
    }

    #[test]
    fn off_and_not_started_say_so_and_stop() {
        let list = checks(&Settings::default(), false, &State::default(), 0, 0);
        assert_eq!((list.len(), list[0].state), (1, Say::Fail));
        assert!(list[0].detail.contains("off"));
        let list = checks(&on(), false, &State::default(), 0, 0);
        assert_eq!((list.len(), list[0].state), (1, Say::Fail));
        assert!(list[0].detail.contains("haven't started"));
    }

    #[test]
    fn a_young_node_is_given_time_and_an_old_one_is_not() {
        let state = State { port: 24000, started: 1000, ..State::default() };
        let list = checks(&on(), true, &state, 2, 1060);
        assert_eq!(find(&list, "dht").state, Say::Warn);
        assert_eq!(find(&list, "relay").state, Say::Warn);
        assert_eq!(find(&list, "devices").detail, "2 paired.");
        assert!(find(&list, "on").detail.contains("24000"));
        let list = checks(&on(), true, &state, 0, 1000 + SETTLE + 1);
        assert_eq!(find(&list, "dht").state, Say::Fail);
        assert_eq!(find(&list, "relay").state, Say::Fail);
        assert_eq!(find(&list, "devices").state, Say::Warn);
    }

    #[test]
    fn what_the_owner_turned_off_is_off_not_failed() {
        let mut s = on();
        s.layers =
            crate::settings::Layers { dht: false, relay: false, hole_punch: false, port_map: false, ipv6: false };
        s.devices_only = false;
        let list = checks(&s, true, &State::default(), 1, 9999);
        for id in ["dht", "relay", "upnp", "ipv6"] {
            assert_eq!(find(&list, id).state, Say::Off, "{id}");
        }
        assert_eq!(find(&list, "devicesOnly").state, Say::Warn);
    }

    #[test]
    fn a_working_node_shows_kinds_of_address_and_never_the_address() {
        let state = State {
            reachable: vec!["/ip4/203.0.113.77/tcp/24000".into()],
            dht_peers: 9,
            relays: vec![RelayState { id: "r".into(), ..RelayState::default() }],
            mapping: Mapping { on: true, protocol: "NAT-PMP".into(), ..Mapping::default() },
            ..State::default()
        };
        let list = checks(&on(), true, &state, 1, 0);
        // 203.0.113.0/24 is documentation space, so it isn't a public address, but a reported one is still shown by kind.
        let public = find(&list, "public");
        assert_eq!(public.state, Say::Ok);
        assert!(
            public.detail.contains("a public IPv4 address (port 24000)") && !public.detail.contains("203.0.113.77")
        );
        assert!(find(&list, "upnp").detail.contains("NAT-PMP"));
        assert_eq!(find(&list, "dht").state, Say::Ok);
    }

    #[test]
    fn public_addresses_are_told_from_private_ones() {
        assert!(is_public("/ip4/8.8.8.8/tcp/1"));
        assert!(is_public("/ip6/2a00:1450::1/tcp/1"));
        for no in [
            "/ip4/192.168.1.5/tcp/1",
            "/ip4/10.0.0.1/tcp/1",
            "/ip4/127.0.0.1/tcp/1",
            "/ip4/100.64.1.1/tcp/1",
            "/ip4/169.254.1.1/tcp/1",
            "/ip6/::1/tcp/1",
            "/ip6/fe80::1/tcp/1",
            "/ip6/fd00::1/tcp/1",
            "/ip4/8.8.8.8/tcp/1/p2p-circuit",
            "/dns4/x.example/tcp/1",
            "garbage",
        ] {
            assert!(!is_public(no), "{no}");
        }
    }

    #[test]
    fn the_verdict_tells_what_will_happen() {
        let direct = State { reachable: vec!["/ip4/8.8.8.8/tcp/1".into()], ..State::default() };
        assert_eq!(verdict(&on(), &direct, 0).state, "ok");
        let punch = State { nat_udp: "open".into(), ..State::default() };
        let v = verdict(&on(), &punch, 0);
        assert_eq!((v.state, v.todo.len()), ("ok", 1), "no relay of your own: say so");
        let strict = State { nat_udp: "strict".into(), ..State::default() };
        assert_eq!(verdict(&on(), &strict, 0).state, "warn");
        let relayed = State {
            nat_udp: "strict".into(),
            relays: vec![RelayState {
                community: true,
                allows: "A film at 720 lines.".into(),
                ..RelayState::default()
            }],
            ..State::default()
        };
        let v = verdict(&on(), &relayed, 0);
        assert!(v.state == "ok" && v.detail.contains("It allows: A film"), "{v:?}");
        assert_eq!(verdict(&on(), &State { started: 0, ..State::default() }, 10).state, "wait");
        assert_eq!(verdict(&on(), &State { started: 0, ..State::default() }, SETTLE + 1).state, "fail");
        let bad = State {
            own_relays: vec![OwnRelayState { addr: "a".into(), state: "fail".into(), error: "refused".into() }],
            ..State::default()
        };
        assert!(verdict(&on(), &bad, 10).todo.iter().any(|t| t.contains("refused")));
        let mut s = on();
        s.layers.relay = false;
        assert_eq!(verdict(&s, &State::default(), 0).state, "warn");
    }
}
