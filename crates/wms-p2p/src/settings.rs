// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The owner's choices, kept in the area's own table. Peer to peer is off until the owner turns it on.

use serde::{Deserialize, Serialize};
use wittyrelay_code::RelayCode;
use wms_db::rusqlite::{Connection, params};

use crate::{Error, identity};

/// Which routes a connection may take. All on by default. With all off only known addresses are tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Layers {
    /// Look the server up on the public address book; the server announces its ID and IP there.
    pub dht: bool,
    /// Public relays may pass connections.
    pub relay: bool,
    /// Turn a relayed connection into a direct one. Arranged through a relay, so it needs `relay`.
    pub hole_punch: bool,
    /// Ask the router to forward the port.
    pub port_map: bool,
    /// Ask the router to let IPv6 in.
    pub ipv6: bool,
}

impl Default for Layers {
    fn default() -> Self {
        Layers { dht: true, relay: true, hole_punch: true, port_map: true, ipv6: true }
    }
}

/// A WittyRelay of the owner's, from its code: what may be shown of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnRelay {
    /// Its ID.
    pub id: String,
    /// Its addresses or names, as a person writes them.
    pub places: Vec<String>,
    /// Its port.
    pub port: u16,
    /// It is a relay for everybody: its code holds no key.
    pub public: bool,
}

/// What a relay code says, without its key. Why it can't be read is said in words for the person.
pub fn own_relay(code: &str) -> Result<OwnRelay, Error> {
    let code = RelayCode::read(code).map_err(|e| Error::invalid("/code", e.to_string()))?;
    Ok(OwnRelay {
        public: code.key == [0; 16],
        id: code.id(),
        places: code.places.iter().map(ToString::to_string).collect(),
        port: code.port,
    })
}

/// Everything the owner chooses.
#[derive(Clone, PartialEq, Eq)]
pub struct Settings {
    /// Whether peer to peer is on. While off, no helper runs and nothing is listened on or contacted.
    pub enabled: bool,
    /// The port, UDP and TCP. 0 until it is chosen, once, when this is first turned on; then kept.
    pub port: u16,
    /// Which routes are used.
    pub layers: Layers,
    /// Only devices on the list may connect. Off, anyone who has the server's ID reaches the sign-in page.
    pub devices_only: bool,
    /// The most that is sent through a relay, in kilobits a second. 0 means no limit.
    pub relay_kbps: u32,
    /// This server is a relay for whoever has one of its codes. On until the owner turns it off.
    pub relay_on: bool,
    /// Relays the owner chose, each ending in `/p2p/` and the relay's ID. At most 8.
    pub static_relays: Vec<String>,
    /// What passes through this server as a relay, in kilobits a second, for everyone together. 0 means no limit.
    pub share_kbps: u32,
    /// The picture size streams through this server's relay keep to, in lines. 0 means any.
    pub share_max_height: u32,
    /// The codes of the owner's WittyRelays: registered with, and given a place before any other relay. At most 4.
    /// Secret.
    pub own_relays: Vec<String>,
    /// The nearest relays for everybody are used too. Off until the owner turns it on.
    pub public_relay: bool,
    /// People may make `.wittyrelay` files.
    pub invite_files: bool,
    /// Every device that comes with a file waits for an administrator.
    pub invite_asks: bool,
}

/// Without the relays' codes.
impl std::fmt::Debug for Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Settings")
            .field("enabled", &self.enabled)
            .field("port", &self.port)
            .field("layers", &self.layers)
            .field("devices_only", &self.devices_only)
            .field("own_relays", &self.own().iter().map(|r| r.id.clone()).collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            enabled: false,
            port: 0,
            layers: Layers::default(),
            devices_only: true,
            relay_kbps: 4000,
            relay_on: true,
            static_relays: Vec::new(),
            share_kbps: 8000,
            share_max_height: 720,
            own_relays: Vec::new(),
            public_relay: false,
            invite_files: true,
            invite_asks: false,
        }
    }
}

/// The most relays of the owner's own, and WittyRelays.
pub const MAX_STATIC_RELAYS: usize = 8;
/// See [`MAX_STATIC_RELAYS`].
pub const MAX_OWN_RELAYS: usize = 4;

/// Checks a relay's address as the owner pastes it: a multiaddress ending in `/p2p/<ID>`, with `wittyrelay://` before
/// it as a WittyRelay prints it. Gives it without that prefix and without spaces.
pub fn relay_addr(text: &str) -> Result<String, String> {
    let text = text.trim();
    let text = text.strip_prefix("wittyrelay://").unwrap_or(text);
    if text.len() > 300 {
        return Err("That is too long to be a relay's address.".into());
    }
    let looks = "That isn't a relay's address: it looks like /dns4/relay.example.com/udp/4001/quic-v1/p2p/12D3KooW…";
    let parts: Vec<&str> = text.strip_prefix('/').ok_or(looks)?.split('/').collect();
    let first = parts.first().copied().unwrap_or("");
    if !matches!(first, "ip4" | "ip6" | "dns" | "dns4" | "dns6" | "dnsaddr") || parts.iter().any(|p| p.is_empty()) {
        return Err(looks.into());
    }
    let ending = "That address doesn't end in /p2p/ and the relay's ID.";
    let [.., "p2p", id] = parts.as_slice() else { return Err(ending.into()) };
    if parts.len() < 4 {
        return Err(looks.into());
    }
    identity::check_id(id).map_err(|_| ending.to_owned())?;
    Ok(text.to_owned())
}

impl Settings {
    /// The owner's WittyRelays, as they may be shown.
    pub fn own(&self) -> Vec<OwnRelay> {
        self.own_relays.iter().filter_map(|code| own_relay(code).ok()).collect()
    }

    /// Brings them to what can be kept: names and addresses trimmed, empty ones dropped, and what can't be right
    /// refused, with the field it is in.
    pub fn check(&mut self) -> Result<(), Error> {
        let bad = |field: &str, message: &str| Err(Error::invalid(field, message));
        if self.port != 0 && self.port < 1024 {
            return bad("/port", "The port should be a number from 1024 to 65535.");
        }
        if self.relay_kbps != 0 && !(250..=1_000_000).contains(&self.relay_kbps) {
            return bad(
                "/relayKbps",
                "The limit through relays should be between 250 and 1000000 kbit/s, or 0 for none.",
            );
        }
        if self.share_kbps != 0 && !(500..=1_000_000).contains(&self.share_kbps) {
            return bad(
                "/shareKbps",
                "What you share as a relay should be between 500 and 1000000 kbit/s, or 0 for no limit.",
            );
        }
        if self.share_max_height != 0 && !(144..=4320).contains(&self.share_max_height) {
            return bad(
                "/shareMaxHeight",
                "The picture size through your relay should be between 144 and 4320 lines, or 0 for any.",
            );
        }
        if self.static_relays.len() > MAX_STATIC_RELAYS {
            return bad("/staticRelays", "At most 8 relays of your own.");
        }
        let mut clean = Vec::new();
        for relay in self.static_relays.drain(..) {
            if relay.trim().is_empty() {
                continue;
            }
            // A relay's address is a plain multiaddress.
            let relay = relay_addr(&relay).map_err(|m| Error::invalid("/staticRelays", format!("{relay:?}: {m}")))?;
            clean.push(relay);
        }
        self.static_relays = clean;
        if self.own_relays.len() > MAX_OWN_RELAYS {
            return bad("/code", "There are four relays already. Take one away first.");
        }
        for code in &mut self.own_relays {
            own_relay(code)?;
            // Pasted from anywhere, it may have line breaks in it.
            code.retain(|c| !c.is_whitespace());
        }
        // A hole punch is arranged through a relay.
        if !self.layers.relay {
            self.layers.hole_punch = false;
        }
        Ok(())
    }

    pub(crate) fn read(c: &Connection) -> Result<Settings, Error> {
        let sql = "SELECT enabled, port, dht, relay, hole_punch, port_map, ipv6, devices_only, relay_kbps, \
                   relay_on, share_kbps, share_max_height, static_relays, own_relays, invite_files, invite_asks, \
                   public_relay FROM p2p_settings WHERE id = 1";
        let (mut settings, static_relays, own_relays) = c.query_row(sql, [], |r| {
            let on = |i: usize| r.get::<_, i64>(i).map(|v| v != 0);
            let settings = Settings {
                enabled: on(0)?,
                port: u16::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                layers: Layers { dht: on(2)?, relay: on(3)?, hole_punch: on(4)?, port_map: on(5)?, ipv6: on(6)? },
                devices_only: on(7)?,
                relay_kbps: u32::try_from(r.get::<_, i64>(8)?).unwrap_or(0),
                relay_on: on(9)?,
                share_kbps: u32::try_from(r.get::<_, i64>(10)?).unwrap_or(0),
                share_max_height: u32::try_from(r.get::<_, i64>(11)?).unwrap_or(0),
                static_relays: Vec::new(),
                own_relays: Vec::new(),
                invite_files: on(14)?,
                invite_asks: on(15)?,
                public_relay: on(16)?,
            };
            Ok((settings, r.get::<_, String>(12)?, r.get::<_, String>(13)?))
        })?;
        // Unreadable lists are treated as empty: peer to peer then has fewer relays, and nothing else changes.
        settings.static_relays = serde_json::from_str(&static_relays).unwrap_or_default();
        settings.own_relays = serde_json::from_str(&own_relays).unwrap_or_default();
        Ok(settings)
    }

    pub(crate) fn write(&self, c: &Connection) -> Result<(), Error> {
        let sql = "UPDATE p2p_settings SET enabled = ?1, port = ?2, dht = ?3, relay = ?4, hole_punch = ?5, port_map = ?6, \
                   ipv6 = ?7, devices_only = ?8, relay_kbps = ?9, relay_on = ?10, share_kbps = ?11, \
                   share_max_height = ?12, static_relays = ?13, own_relays = ?14, invite_files = ?15, invite_asks = ?16, \
                   public_relay = ?17 WHERE id = 1";
        let l = self.layers;
        c.execute(
            sql,
            params![
                self.enabled,
                self.port,
                l.dht,
                l.relay,
                l.hole_punch,
                l.port_map,
                l.ipv6,
                self.devices_only,
                self.relay_kbps,
                self.relay_on,
                self.share_kbps,
                self.share_max_height,
                serde_json::to_string(&self.static_relays).map_err(|e| Error::Kept(e.to_string()))?,
                serde_json::to_string(&self.own_relays).map_err(|e| Error::Kept(e.to_string()))?,
                self.invite_files,
                self.invite_asks,
                self.public_relay,
            ],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "12D3KooWQK1wnefoLrcVHbbnf5tLzbopUd3K3bFAoJpA7YJgL5pV";

    #[test]
    fn the_defaults_are_the_safe_ones() {
        let s = Settings::default();
        assert!(!s.enabled && s.devices_only && s.relay_on);
        assert_eq!(s.layers, Layers { dht: true, relay: true, hole_punch: true, port_map: true, ipv6: true });
        assert_eq!((s.relay_kbps, s.share_kbps, s.share_max_height, s.port), (4000, 8000, 720, 0));
    }

    #[test]
    fn a_relay_address_ends_in_an_id() {
        let ok = format!("/dns4/relay.example.com/udp/4001/quic-v1/p2p/{ID}");
        assert_eq!(relay_addr(&format!("  wittyrelay://{ok} ")), Ok(ok.clone()));
        assert!(relay_addr(&format!("/ip4/203.0.113.7/tcp/4001/p2p/{ID}")).is_ok());
        for bad in [
            "",
            "relay.example.com",
            "/dns4/relay.example.com/udp/4001",
            &format!("/dns4/relay.example.com/udp/4001/p2p/{}", &ID[..30]),
            &format!("/p2p/{ID}"),
            &format!("/foo/bar/p2p/{ID}"),
            &format!("//dns4//p2p/{ID}"),
            &format!("/dns4/{}/p2p/{ID}", "a".repeat(300)),
        ] {
            assert!(relay_addr(bad).is_err(), "{bad:?}");
        }
    }

    fn code(relay: u8) -> String {
        let place = wittyrelay_code::Place::read("203.0.113.7").expect("an address");
        RelayCode { relay: [relay; 32], key: [9; 16], port: 443, places: vec![place] }.text()
    }

    fn invalid(mut s: Settings) -> String {
        match s.check() {
            Err(Error::Invalid { field, .. }) => field,
            other => panic!("expected a refusal, not {other:?}"),
        }
    }

    #[test]
    fn what_can_be_wrong_is_refused_with_its_field() {
        let base = Settings::default;
        assert_eq!(invalid(Settings { port: 80, ..base() }), "/port");
        assert_eq!(invalid(Settings { relay_kbps: 100, ..base() }), "/relayKbps");
        assert_eq!(invalid(Settings { relay_kbps: 1_000_001, ..base() }), "/relayKbps");
        assert_eq!(invalid(Settings { share_kbps: 499, ..base() }), "/shareKbps");
        assert_eq!(invalid(Settings { share_max_height: 100, ..base() }), "/shareMaxHeight");
        assert_eq!(invalid(Settings { static_relays: vec!["nowhere".into()], ..base() }), "/staticRelays");
        assert_eq!(invalid(Settings { static_relays: vec!["x".into(); 9], ..base() }), "/staticRelays");
        assert_eq!(invalid(Settings { own_relays: vec!["wittyrelay:nothing".into()], ..base() }), "/code");
        assert_eq!(invalid(Settings { own_relays: vec![code(1); 5], ..base() }), "/code");
    }

    #[test]
    fn zero_means_no_limit_and_the_edges_are_in() {
        let mut s =
            Settings { port: 1024, relay_kbps: 250, share_kbps: 500, share_max_height: 144, ..Settings::default() };
        assert!(s.check().is_ok());
        let mut s = Settings { port: 65535, relay_kbps: 0, share_kbps: 0, share_max_height: 0, ..Settings::default() };
        assert!(s.check().is_ok());
        let mut s =
            Settings { relay_kbps: 1_000_000, share_kbps: 1_000_000, share_max_height: 4320, ..Settings::default() };
        assert!(s.check().is_ok());
    }

    #[test]
    fn empty_entries_go_and_a_hole_punch_needs_relays() {
        let addr = format!("/ip4/203.0.113.7/tcp/4001/p2p/{ID}");
        let mut s = Settings {
            static_relays: vec!["  ".into(), format!(" {addr} ")],
            own_relays: vec![format!("  {}\n", code(1))],
            layers: Layers { relay: false, ..Layers::default() },
            ..Settings::default()
        };
        s.check().expect("fine");
        assert_eq!(s.static_relays, vec![addr.clone()]);
        assert_eq!(s.own_relays, vec![code(1)]);
        assert_eq!(s.own()[0].places, ["203.0.113.7"]);
        assert!(!s.layers.hole_punch, "arranged through a relay, so off with them");
    }

    #[test]
    fn a_relay_code_stays_out_of_a_log() {
        let s = Settings { own_relays: vec![code(1)], ..Settings::default() };
        assert!(!format!("{s:?}").contains("wittyrelay:"));
    }
}
