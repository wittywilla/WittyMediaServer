// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! What devices, relays and this helper say to each other: the protocol names, the messages, the proofs.

use hmac::{Hmac, KeyInit, Mac};
use libp2p::PeerId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use wittyrelay::{
    protocol::{About, Standing},
    puzzle::Puzzle,
};
use wms_p2p::clean_name;

/// HTTP/1.1, one stream to a connection, to the server's own listener.
pub const PROTO_HTTP: &str = "/wittymedia/http/1.0.0";
/// How a device holding an invite gets its key onto the list.
pub const PROTO_ENROL: &str = "/wittymedia/enrol/1.0.0";
/// How a device showing a code gets its key onto the list.
pub const PROTO_JOIN: &str = "/wittymedia/join/1.0.0";
/// How a connected device asks the server where it can be found now.
pub const PROTO_WHERE: &str = "/wittymedia/where/1.0.0";
/// How a server registers with a WittyRelay.
pub const PROTO_REGISTER: &str = "/wittyrelay/register/1.0.0";
/// What a relay that passes on whole connections says it allows.
pub const PROTO_RELAY_INFO: &str = "/wittymedia/relay-info/1.0.0";
/// What other nodes are told this is.
pub const USER_AGENT: &str = "wittymedia/1";

/// The server's HTTP for a browser, with the reader setting the pace.
pub const PROTO_WEB: &str = "/wittymedia/web/1.0.0";
/// A browser that came through a relay looks for a straight way.
pub const PROTO_MEET: &str = "/wittymedia/meet/1.0.0";

/// Where a browser is seen from, so that the server lets it in at its own router.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meet {
    /// The version of this message: 1.
    pub v: u32,
    /// IP addresses with ports.
    pub seen: Vec<String>,
}

/// Where the server can be found, best first: straight addresses and those through its relays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Where {
    /// The version of this message: 1.
    pub v: u32,
    /// The addresses.
    pub addrs: Vec<String>,
}

/// What a device shows to put itself on the list with an invite.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EnrolRequest {
    /// The version of this message: 1.
    pub v: u32,
    /// What the invite's link held.
    pub secret: String,
    /// What to call the device in the list.
    pub name: String,
    /// `desktop`, `android`, `apple` and so on.
    pub platform: String,
    /// The device's own ID, when shown from the invite's own key through a relay.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub device: String,
    /// The device's signature over the server and the invite's key, base64.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub device_sig: String,
}

/// The server's answer to an invite or a code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct EnrolResponse {
    /// The device was put on the list.
    pub ok: bool,
    /// Why not, for apps: `waiting` (for a yes: the device shows it again by itself), `wrong`, `expired`, `used`,
    /// `refused`, `too-many-tries` or `off`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Why not, in words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// While it waits: what this device shows, for whoever says yes.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub number: String,
    /// A code that signs the device in as the profile the invite was for, once, within a few minutes.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// The server's name.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub server_name: String,
    /// Where the server can be found.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub addrs: Vec<String>,
    /// The server's own WittyRelays have been told this device may come through them (or it has none). False: a
    /// relay may refuse the device for a moment, until the next registration.
    #[serde(rename = "relayReady", skip_serializing_if = "std::ops::Not::not")]
    pub relay_ready: bool,
}

impl EnrolResponse {
    /// A no, with its reason and words.
    pub fn no(reason: &str, words: &str) -> EnrolResponse {
        EnrolResponse { reason: reason.into(), error: words.into(), ..EnrolResponse::default() }
    }
}

/// The first thing a device that shows a code says.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct JoinHello {
    /// The version of this message: 1.
    pub v: u32,
    /// The code's lookup key, hex.
    pub find: String,
    /// 16 random bytes, base64.
    pub nonce: String,
    /// What to call the device.
    pub name: String,
    /// What kind of device.
    pub platform: String,
    /// See [`EnrolRequest::device`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub device: String,
    /// See [`EnrolRequest::device_sig`].
    #[serde(skip_serializing_if = "String::is_empty")]
    pub device_sig: String,
}

/// The server's turn: its own proof first, so a device shows nothing to a server that doesn't know the code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct JoinChallenge {
    /// The server knows the code.
    pub ok: bool,
    /// Why not.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Why not, in words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// The server's 16 random bytes, base64.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub nonce: String,
    /// The server's proof, base64.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub proof: String,
}

/// The device's proof.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct JoinAnswer {
    /// The proof, base64.
    pub proof: String,
}

/// The length of both random numbers of a code's conversation.
pub const NONCE_LEN: usize = 16;

/// A proof that its maker knows a code, bound to this one conversation: both random numbers and both ends' IDs (the raw
/// bytes of the ID, as the Go server wrote them), which libp2p has already proved. One heard on a connection is no use
/// on another. `role` is `server` or `device`.
pub fn join_proof(
    key: &[u8],
    role: &str,
    device_nonce: &[u8],
    server_nonce: &[u8],
    server: &PeerId,
    device: &PeerId,
) -> Vec<u8> {
    let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(key) else { return Vec::new() };
    let (server, device) = (server.to_bytes(), device.to_bytes());
    let parts: [&[u8]; 6] = [b"wittymedia join 1", role.as_bytes(), device_nonce, server_nonce, &server, &device];
    for part in parts {
        mac.update(&(part.len() as u16).to_be_bytes());
        mac.update(part);
    }
    mac.finalize().into_bytes().to_vec()
}

/// What a server tells a WittyRelay.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterRequest {
    /// The version: 1.
    pub v: u32,
    /// The access key its operator gave, when it needs one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    /// The server's name, for the operator to recognise it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The IDs that may reach this server through the relay.
    pub devices: Vec<String>,
    /// The keys of open invitations and waiting codes: the relay lets them through on tight limits, only to show one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invites: Vec<String>,
    /// The answer to the puzzle of a relay for everybody.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub proof: String,
}

/// A WittyRelay's answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RegisterResponse {
    /// It took the registration.
    pub ok: bool,
    /// `key`, `full`, `busy`, `bad`, `blocked`, `puzzle`, `closed` or `stopped`.
    pub reason: String,
    /// In words.
    pub error: String,
    /// How long the registration holds without being renewed.
    #[serde(rename = "ttlSec")]
    pub ttl_sec: u64,
    /// What it allows.
    pub offer: Offer,
    /// With `busy`: when it will take a registration from this server again.
    #[serde(rename = "retryAfterSec")]
    pub retry_after_sec: u64,
    /// With `puzzle`: what a relay for everybody wants solved first.
    pub puzzle: Option<Puzzle>,
    /// How this server stands with a relay for everybody.
    pub standing: Option<Standing>,
}

/// How full a relay is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    /// `ok`, `busy`, `full` or `starting`.
    pub state: String,
    /// The fullest of what it allows, in steps of 10.
    pub load: i64,
}

/// What a relay says it allows, before anyone uses it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Offer {
    /// The version: 1.
    pub v: i64,
    /// Which program.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub software: String,
    /// What the operator calls it.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// The operator's own words.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// `open` or `key`.
    pub access: String,
    /// The most one connection may use, each way, in kilobits a second. 0: no limit.
    pub kbps: i64,
    /// What everyone gets together. 0: no limit.
    #[serde(rename = "totalKbps")]
    pub total_kbps: i64,
    /// The picture height, in lines, streams through it should keep to. 0: any.
    #[serde(rename = "maxHeight")]
    pub max_height: i64,
    /// What ends one connection: mebibytes.
    #[serde(rename = "dataMiB")]
    pub data_mib: i64,
    /// What ends one connection: minutes.
    pub minutes: i64,
    /// How many servers may hold a place.
    pub servers: i64,
    /// How many connections each may have.
    pub circuits: i64,
    /// How it is doing now, when it says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub health: Option<Health>,
    /// The hash of the certificate browsers know the relay by.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub web: String,
    /// What a relay for everybody says of itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public: Option<About>,
}

impl Offer {
    /// Holds an offer read from someone else's relay to sane values: it is shown to people and decides limits.
    pub fn cleaned(mut self) -> Offer {
        let range = |v: i64, lo: i64, hi: i64| if v <= 0 { 0 } else { v.clamp(lo, hi) };
        self.v = 1;
        self.software = clean_name(&self.software, 60);
        self.name = clean_name(&self.name, 60);
        self.note = clean_name(&self.note, 280);
        if self.web.len() > 80 || !self.web.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)) {
            self.web = String::new();
        }
        if self.access != "key" {
            self.access = "open".into();
        }
        self.kbps = range(self.kbps, 100, 10_000_000);
        self.total_kbps = range(self.total_kbps, 100, 100_000_000);
        self.max_height = range(self.max_height, 144, 4320);
        self.minutes = range(self.minutes, 1, 7 * 24 * 60);
        self.servers = range(self.servers, 1, 1_000_000);
        self.circuits = range(self.circuits, 1, 1024);
        self.data_mib = self.data_mib.clamp(0, 1 << 30);
        self.health = match self.health {
            Some(h) if matches!(h.state.as_str(), "ok" | "busy" | "full" | "starting") => {
                Some(Health { state: h.state, load: ((h.load + 5) / 10 * 10).clamp(0, 100) })
            }
            _ => None,
        };
        if let Some(about) = &mut self.public {
            let page = |p: &str| if p.starts_with("https://") { clean_name(p, 200) } else { String::new() };
            *about = About {
                region: clean_name(&about.region, 60),
                contact: clean_name(&about.contact, 200),
                rules: page(&about.rules),
                privacy: page(&about.privacy),
                message: clean_name(&about.message, 280),
                ..about.clone()
            };
        }
        self
    }

    /// What it allows, in words for people.
    pub fn words(&self) -> String {
        let mut parts = Vec::new();
        if self.kbps > 0 {
            parts.push(format!("up to {} per connection", rate(self.kbps)));
        } else {
            parts.push("no speed limit per connection".to_owned());
        }
        if self.total_kbps > 0 {
            parts.push(format!("{} for everyone together", rate(self.total_kbps)));
        }
        if self.max_height > 0 {
            parts.push(format!("pictures up to {}p", self.max_height));
        }
        if self.data_mib > 0 || self.minutes > 0 {
            let mut each = Vec::new();
            if self.data_mib > 0 {
                each.push(size(self.data_mib));
            }
            if self.minutes > 0 {
                each.push(minutes(self.minutes));
            }
            parts.push(format!("{} per connection before it starts a new one", each.join(" and ")));
        }
        let text = parts.join(", ");
        let mut chars = text.chars();
        let first = chars.next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
        format!("{first}{}.", chars.as_str())
    }
}

fn rate(kbps: i64) -> String {
    match kbps {
        k if k >= 1000 && k % 1000 == 0 => format!("{} Mbit/s", k / 1000),
        k if k >= 1000 => format!("{:.1} Mbit/s", k as f64 / 1000.0),
        k => format!("{k} kbit/s"),
    }
}

fn size(mib: i64) -> String {
    if mib >= 1024 && mib % 1024 == 0 { format!("{} GiB", mib / 1024) } else { format!("{mib} MiB") }
}

fn minutes(m: i64) -> String {
    match m {
        60 => "an hour".to_owned(),
        m if m >= 120 && m % 60 == 0 => format!("{} hours", m / 60),
        m => format!("{m} minutes"),
    }
}

/// The key a waiting code is found under: the multihash of its label and lookup key.
pub fn join_key(find: &[u8]) -> Vec<u8> {
    let mut input = b"wittymedia-join-v1\n".to_vec();
    input.extend_from_slice(find);
    multihash(&input)
}

fn multihash(input: &[u8]) -> Vec<u8> {
    let mut out = vec![0x12, 0x20];
    out.extend_from_slice(&Sha256::digest(input));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use libp2p::identity::Keypair;

    fn id(b: u8) -> PeerId {
        Keypair::ed25519_from_bytes([b; 32]).expect("a key").public().to_peer_id()
    }

    #[test]
    fn a_proof_is_bound_to_who_and_what() {
        let (s, d) = (id(1), id(2));
        let p = join_proof(b"key", "server", b"aaaa", b"bbbb", &s, &d);
        assert_eq!(p.len(), 32);
        assert_eq!(p, join_proof(b"key", "server", b"aaaa", b"bbbb", &s, &d));
        for other in [
            join_proof(b"kez", "server", b"aaaa", b"bbbb", &s, &d),
            join_proof(b"key", "device", b"aaaa", b"bbbb", &s, &d),
            join_proof(b"key", "server", b"aaab", b"bbbb", &s, &d),
            join_proof(b"key", "server", b"aaaa", b"bbbc", &s, &d),
            join_proof(b"key", "server", b"aaaa", b"bbbb", &d, &s),
        ] {
            assert_ne!(p, other);
        }
    }

    #[test]
    fn an_offer_is_held_to_sane_values_and_put_in_words() {
        let offer = Offer {
            kbps: 4000,
            total_kbps: 8000,
            max_height: 720,
            data_mib: 2048,
            minutes: 120,
            access: "x".into(),
            ..Offer::default()
        }
        .cleaned();
        assert_eq!(offer.access, "open");
        assert_eq!(
            offer.words(),
            "Up to 4 Mbit/s per connection, 8 Mbit/s for everyone together, pictures up to 720p, 2 GiB and 2 hours per connection before it starts a new one."
        );
        let wild = Offer {
            kbps: 5,
            max_height: 99_999,
            health: Some(Health { state: "weird".into(), load: 3 }),
            ..Offer::default()
        }
        .cleaned();
        assert_eq!((wild.kbps, wild.max_height, wild.health), (100, 4320, None));
        assert_eq!(Offer::default().cleaned().words(), "No speed limit per connection.");
    }

    #[test]
    fn address_book_keys_are_multihashes() {
        assert_eq!(&join_key(b"a")[..2], &[0x12, 0x20]);
        assert_eq!(join_key(b"a").len(), 34);
        assert_ne!(join_key(b"a"), join_key(b"b"));
    }
}
