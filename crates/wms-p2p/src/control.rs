// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

//! The control channel between the server and the connection helper: JSON lines, one message a line, over the helper's
//! standard input (commands) and standard output (events). The helper holds the libp2p node; the server decides who
//! may do what, and tells the helper what to do.
//!
//! Every field a reader may not know has a default, and fields it doesn't know are ignored, so either end can grow.
//! Nothing here is secret except what is marked, and that never reaches a log.

use serde::{Deserialize, Serialize};

use crate::settings::Layers;

/// The version of this channel. The helper says which it speaks in its `ready` event.
pub const PROTOCOL: u32 = 1;

/// What the server tells the helper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Command {
    /// What to be, and who may connect. Sent when the helper starts and again whenever any of it changes.
    Settings(Box<HelperSettings>),
    /// The answer to a device that showed an invite or a code (an [`Event::Enrol`]).
    Enrol(EnrolAnswer),
    /// The computer changed network: look again for routes.
    NetworkChanged,
    /// Report the addresses now, in an `addrs` event.
    Addrs,
    /// Run the connection test: a second node made for the purpose connects to this server the way an app away from home
    /// would. The answer is a `tested` event.
    Test(Ask),
    /// Ask one relay what it allows, from a node made for the purpose, before the owner adds it. The answer is a
    /// Stop. The helper also stops when its input closes.
    Quit,
}

/// What the helper tells the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Event {
    /// The helper is up and its node listens.
    Ready(Ready),
    /// How the node is doing.
    State(Box<State>),
    /// The addresses the server can be found at.
    Addrs(Addrs),
    /// A device showed an invite or a code.
    Enrol(EnrolEvent),
    /// Something went wrong that the owner should be able to read.
    Error(Failure),
    /// A device tried to connect, and how it went.
    Attempt(Attempt),
    /// What the node has done since it started.
    Counters(Counters),
    /// The answer to a `test` command.
    Tested(Tested),
    /// Another server came in with one of this relay's codes.
    RelayJoined(RelayJoined),
}

/// What the helper is to be. All of it is rebuilt from the database, so a helper that starts again gets it afresh.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperSettings {
    /// The server's key: its seed, base64. Secret. The ID is derived from it.
    pub key: String,
    /// The server's ID, which the helper checks against the key it was given.
    pub id: String,
    /// The server's name, told to relays and devices.
    pub name: String,
    /// The port, UDP and TCP.
    pub port: u16,
    /// The port of the server's own HTTP listener, on this computer's loopback address: where each device's stream is
    /// forwarded.
    pub http_port: u16,
    /// Which routes to use.
    pub layers: Layers,
    /// Whether only the devices below may open streams.
    pub devices_only: bool,
    /// The most to send through a relay, in kilobits a second. 0 means no limit.
    pub relay_kbps: u32,
    /// The relay this server is for others. `None` while it is turned off.
    pub relay: Option<RelaySettings>,
    /// Relays the owner chose.
    pub static_relays: Vec<String>,
    /// The codes of the owner's WittyRelays. Secret.
    pub own_relays: Vec<String>,
    /// The codes of the relays for everybody the nearest are chosen from. Empty while the owner uses none.
    #[serde(default)]
    pub public_relays: Vec<String>,
    /// The IDs of the devices that may connect.
    pub devices: Vec<String>,
    /// The enrol keys of the open invites, which the owner's relays are told to admit.
    pub enrol_ids: Vec<String>,
    /// The codes waiting for their devices.
    pub joins: Vec<Join>,
    /// The rules the helper keeps.
    pub limits: Limits,
}

/// The relay this server is for others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelaySettings {
    /// The most one connection through it is given, in kilobits a second (0: no limit).
    pub kbps: u32,
    /// The same for all of them together.
    pub total_kbps: u32,
    /// The picture size streams through it keep to, in lines (0: any).
    pub max_height: u32,
    /// How many servers it holds a place for.
    pub servers: u32,
    /// How many connections each of them may have through it.
    pub circuits: u32,
    /// Who is let in. With none, nobody is.
    pub codes: Vec<RelayCodeGiven>,
}

/// A code that lets other servers use the relay.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayCodeGiven {
    /// What it is called by between the server and the helper.
    pub id: String,
    /// What lets a server in, in hex. Secret.
    pub key: String,
    /// How many servers it lets in.
    pub most: u32,
    /// The IDs of those that came in with it.
    pub servers: Vec<String>,
}

/// Without its key.
impl std::fmt::Debug for RelayCodeGiven {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RelayCodeGiven")
            .field("id", &self.id)
            .field("most", &self.most)
            .field("servers", &self.servers)
            .finish_non_exhaustive()
    }
}

/// A server came in with a code for the first time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayJoined {
    /// The code's ID.
    pub code: String,
    /// The server's ID.
    pub server: String,
}

/// How the relay this server is for others is used.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RelayUse {
    /// Connections through it now.
    pub circuits: u64,
    /// What it passed on since the helper started, in bytes.
    pub bytes: u64,
    /// What it passes on now, in bits a second.
    pub bps: u64,
    /// The servers it holds a place for.
    pub servers: Vec<RelayGuest>,
    /// Who came and who was turned away lately, the newest first.
    pub happened: Vec<RelayHappened>,
}

/// A server that uses the relay.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RelayGuest {
    /// Its ID.
    pub id: String,
    /// What it calls itself.
    pub name: String,
    /// Its connections now.
    pub circuits: u64,
    /// What passed for it since it registered, in bytes.
    pub bytes: u64,
}

/// A server that came to the relay.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RelayHappened {
    /// When, in Unix seconds.
    pub at: i64,
    /// Its ID.
    pub server: String,
    /// What it calls itself.
    pub name: String,
    /// Why it was turned away: `key`, `full`, `busy` or `bad`. Empty when it was let in.
    pub refused: String,
}

impl std::fmt::Debug for HelperSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HelperSettings")
            .field("id", &self.id)
            .field("port", &self.port)
            .field("layers", &self.layers)
            .field("devices", &self.devices.len())
            .field("joins", &self.joins.len())
            .finish_non_exhaustive()
    }
}

/// A code waiting for its device.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Join {
    /// The lookup key, hex: what the helper announces on the address book. The code itself is never here.
    pub find: String,
    /// The key that proves knowing the code, hex. Secret.
    pub proof: String,
    /// The key the owner's relays are told to admit while the code waits.
    pub enrol_id: String,
    /// When it stops waiting, in Unix seconds.
    pub expires_at: i64,
}

impl std::fmt::Debug for Join {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Join").field("find", &self.find).field("expires_at", &self.expires_at).finish_non_exhaustive()
    }
}

/// The rules the helper keeps for the server. The server keeps their values here, in one place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    /// The most an invite's conversation may take, however slowly the other end sends.
    pub enrol_secs: u64,
    /// The same for a code's.
    pub join_secs: u64,
    /// How many invites one key may show in a minute.
    pub enrol_tries_per_key: u32,
    /// How many invites may be shown in a minute altogether.
    pub enrol_tries_all: u32,
    /// How many invites one address may show in a minute.
    pub enrol_tries_per_address: u32,
    /// How many HTTP streams one device may hold open.
    pub streams_per_device: u32,
    /// How many devices a registration with a WittyRelay lists.
    pub relay_devices: u32,
}

impl Limits {
    /// The rules as the Go server had them.
    pub const STANDARD: Limits = Limits {
        enrol_secs: 24,
        join_secs: crate::codes::TALK_SECS,
        enrol_tries_per_key: 5,
        enrol_tries_all: 60,
        enrol_tries_per_address: 10,
        streams_per_device: 48,
        relay_devices: 1024,
    };
}

/// A question to the helper that has an answer of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    /// A number the answer repeats.
    #[serde(rename = "ref")]
    pub reference: u64,
}

/// One step of the connection test.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TestStep {
    /// What the step is, in words.
    pub name: String,
    /// `ok`, `warn` or `fail`.
    pub state: String,
    /// What happened, in words.
    pub detail: String,
}

/// How the connection test went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tested {
    /// The `ref` of the `test` command.
    #[serde(rename = "ref")]
    pub reference: u64,
    /// The steps, in order.
    pub steps: Vec<TestStep>,
}

/// How a device that showed an invite or a code is answered.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnrolAnswer {
    /// The `ref` of the event this answers.
    #[serde(rename = "ref")]
    pub reference: u64,
    /// The device was put on the list.
    pub ok: bool,
    /// Why not, for apps: `waiting` (for a yes), `wrong`, `expired`, `used`, `refused`, `too-many-tries` or `off`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Why not, in words.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    /// A code that signs the device in as the profile the invite was for, once, within a few minutes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub code: String,
    /// While it waits: what the device shows, for whoever says yes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub number: String,
    /// The server's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub server_name: String,
    /// Where the server can be found, for the device to remember.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addrs: Vec<String>,
}

impl EnrolAnswer {
    /// A no, with its reason and words.
    pub fn no(reference: u64, reason: &str, words: &str) -> EnrolAnswer {
        EnrolAnswer { reference, reason: reason.into(), error: words.into(), ..EnrolAnswer::default() }
    }
}

/// Without its code, which signs a device in.
impl std::fmt::Debug for EnrolAnswer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EnrolAnswer")
            .field("ref", &self.reference)
            .field("ok", &self.ok)
            .field("reason", &self.reason)
            .field("error", &self.error)
            .field("code", &(!self.code.is_empty()).then_some("***"))
            .field("server_name", &self.server_name)
            .field("addrs", &self.addrs)
            .finish()
    }
}

/// The helper is up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ready {
    /// The ID of the key the node runs with.
    pub id: String,
    /// Which version of this channel the helper speaks.
    #[serde(default)]
    pub protocol: u32,
    /// The helper's version, for the log.
    #[serde(default)]
    pub version: String,
}

/// The server's addresses, as multiaddresses without the `/p2p/` part.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Addrs {
    /// The addresses.
    #[serde(default)]
    pub addrs: Vec<String>,
    /// The same for browsers.
    #[serde(default)]
    pub web: Vec<String>,
}

/// How the node is doing. Every field may be missing while the helper doesn't know it yet.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct State {
    /// `unknown`, `public` (reached from outside) or `private`.
    pub reachability: String,
    /// What kind of router, for UDP and TCP: `open`, `strict` or `unknown`.
    pub nat_udp: String,
    /// See `nat_udp`.
    pub nat_tcp: String,
    /// The port in use.
    pub port: u16,
    /// When the node started, in Unix seconds.
    pub started: i64,
    /// How many computers of the address book are known.
    pub dht_peers: u32,
    /// Addresses other computers reached this server at.
    pub reachable: Vec<String>,
    /// Addresses they tried and couldn't.
    pub unreachable: Vec<String>,
    /// Relays that hold a place for this server.
    pub relays: Vec<RelayState>,
    /// The owner's WittyRelays.
    pub own_relays: Vec<OwnRelayState>,
    /// The router's port mapping.
    pub mapping: Mapping,
    /// The devices connected now.
    pub devices: Vec<Connected>,
    /// How the relay this server is for others is used.
    pub relay: RelayUse,
}

/// A relay holding a place.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RelayState {
    /// Its ID.
    pub id: String,
    /// It carries whole connections, not only introductions.
    pub whole: bool,
    /// What it allows, in words.
    pub allows: String,
}

/// One of the owner's WittyRelays.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OwnRelayState {
    /// Its ID. Empty when its code can't be read.
    pub id: String,
    /// `ok`, `wait` or `fail`.
    pub state: String,
    /// What went wrong.
    pub error: String,
    /// What a relay for everybody says of itself and of this server's use.
    pub public: Option<PublicUse>,
}

/// How this server stands with a relay for everybody.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PublicUse {
    /// It was chosen from the list, not given by the owner.
    pub chosen: bool,
    /// What it is called.
    pub name: String,
    /// Where it stands.
    pub region: String,
    /// Where to write to whoever runs it.
    pub contact: String,
    /// The page with its rules.
    pub rules: String,
    /// The page that says what happens with people's data.
    pub privacy: String,
    /// What whoever runs it wants everybody to know.
    pub message: String,
    /// What it passed on for this server this month, in megabytes.
    pub used_mb: i64,
    /// How much of that goes at full speed.
    pub most_mb: i64,
    /// How fast it goes now that this is used up, in kilobits a second. 0: at full speed.
    pub slow_kbps: i64,
    /// The relay's own month is used up: it introduces devices to this server and passes no films.
    pub introductions: bool,
    /// When a new month begins, in Unix seconds.
    pub until: i64,
}

/// What the router did with the port.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Mapping {
    /// The router was asked, and agreed.
    pub on: bool,
    /// The router's own outside address is shared (a second router, or the provider's), so it can't be reached.
    pub shared: bool,
    /// How it was asked. Private connections only ask with UPnP.
    pub protocol: String,
    /// Why it didn't.
    pub error: String,
    /// How many IPv6 pinholes the router opened.
    pub pinholes: u32,
}

/// A device connected now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Connected {
    /// The device's ID.
    pub id: String,
    /// `local`, `direct` or `relayed`.
    pub path: String,
    /// Its only way is a public relay, which carries an invite and nothing more.
    pub limited: bool,
}

/// A device showed an invite or a code. The helper has proved which key the device holds.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EnrolEvent {
    /// A number the answer repeats.
    #[serde(rename = "ref")]
    pub reference: u64,
    /// `invite` or `code`.
    pub kind: String,
    /// The ID of the key the device connected with.
    pub id: String,
    /// What the invite's link held. Never kept, and never logged.
    pub secret: String,
    /// For a code: the lookup key it was shown under.
    pub find: String,
    /// For a code: whether the device proved it knows the code.
    pub proved: bool,
    /// What the device calls itself.
    pub name: String,
    /// `desktop`, `android`, `apple` and so on.
    pub platform: String,
    /// The device's own ID, when the invite or code was shown from its enrol key through a relay.
    pub device: String,
    /// The device's signature (base64) over the server and the enrol key.
    pub device_sig: String,
    /// The address it came from.
    pub from: String,
    /// Whether it came through a relay, so that `from` is the relay's address and not the device's.
    pub relayed: bool,
}

/// Something went wrong.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Failure {
    /// What, in words.
    pub message: String,
    /// The helper can't go on.
    pub fatal: bool,
}

/// One device's try at reaching this server from away.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Attempt {
    /// When, in Unix seconds. The latest when `count` is above 1.
    pub at: i64,
    /// The device's ID.
    pub device: String,
    /// The name the device gave.
    pub name: String,
    /// `invite`, `code` or `connect`.
    pub kind: String,
    /// It got through.
    pub ok: bool,
    /// The step that failed.
    pub step: String,
    /// A stable name for why.
    pub code: String,
    /// Why, in words.
    pub reason: String,
    /// `local`, `direct` or `relayed`, when it got through.
    pub path: String,
    /// The same try, repeated within a minute.
    pub count: u32,
}

/// What the node has done since it started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Counters {
    /// HTTP streams over a direct path.
    pub streams_direct: u64,
    /// HTTP streams through a relay.
    pub streams_relayed: u64,
    /// Streams refused because the key isn't on the list. The server counts these too, and its count wins.
    pub refused_not_listed: u64,
    /// Streams refused because the device had too many open.
    pub refused_too_many: u64,
    /// Invites shown. The server's count wins.
    pub enrols: u64,
    /// Invites refused. The server's count wins.
    pub enrols_refused: u64,
    /// A device moving between direct and relayed.
    pub path_changes: u64,
    /// Bytes sent through relays.
    pub relayed_bytes_sent: u64,
    /// Registrations with the owner's WittyRelays.
    pub registrations: u64,
    /// Registrations refused or unanswered.
    pub registrations_failed: u64,
}

/// Reads one line the helper wrote.
pub fn read_event(line: &str) -> Result<Event, serde_json::Error> {
    serde_json::from_str(line.trim())
}

/// Writes a command as one line, without the line break.
pub fn write_command(command: &Command) -> Result<String, serde_json::Error> {
    serde_json::to_string(command)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> HelperSettings {
        HelperSettings {
            key: "c2VjcmV0".into(),
            id: "12D3KooWQK1wnefoLrcVHbbnf5tLzbopUd3K3bFAoJpA7YJgL5pV".into(),
            name: "Home".into(),
            port: 24000,
            http_port: 9797,
            layers: Layers::default(),
            devices_only: true,
            relay_kbps: 4000,
            relay: None,
            static_relays: vec!["/ip4/203.0.113.7/tcp/4001/p2p/x".into()],
            own_relays: vec!["wittyrelay:relay-secret".into()],
            public_relays: Vec::new(),
            devices: vec!["a".into(), "b".into()],
            enrol_ids: vec!["e".into()],
            joins: vec![Join { find: "f1".into(), proof: "proof-secret".into(), enrol_id: "j".into(), expires_at: 99 }],
            limits: Limits::STANDARD,
        }
    }

    fn round<T: Serialize + for<'a> Deserialize<'a> + PartialEq + std::fmt::Debug>(value: T) -> String {
        let line = serde_json::to_string(&value).expect("write");
        assert!(!line.contains('\n'), "one message, one line");
        assert_eq!(serde_json::from_str::<T>(&line).expect("read"), value, "{line}");
        line
    }

    #[test]
    fn every_command_makes_the_round() {
        let line = round(Command::Settings(Box::new(settings())));
        assert!(line.starts_with(r#"{"type":"settings","key":"#), "{line}");
        assert!(line.contains(r#""devicesOnly":true"#) && line.contains(r#""enrolIds":["e"]"#), "{line}");
        round(Command::Enrol(EnrolAnswer {
            number: String::new(),
            reference: 7,
            ok: false,
            reason: "expired".into(),
            error: "That invite has expired.".into(),
            code: "ABCDEFGH".into(),
            server_name: "Home".into(),
            addrs: vec!["/ip4/203.0.113.7/tcp/4001".into()],
        }));
        assert_eq!(round(Command::NetworkChanged), r#"{"type":"networkChanged"}"#);
        assert_eq!(round(Command::Addrs), r#"{"type":"addrs"}"#);
        assert_eq!(round(Command::Quit), r#"{"type":"quit"}"#);
        assert_eq!(round(Command::Test(Ask { reference: 4 })), r#"{"type":"test","ref":4}"#);
    }

    #[test]
    fn every_event_makes_the_round() {
        round(Event::Ready(Ready { id: "id".into(), protocol: PROTOCOL, version: "0.10.0".into() }));
        round(Event::State(Box::new(State {
            reachability: "public".into(),
            nat_udp: "open".into(),
            port: 24000,
            started: 5,
            dht_peers: 12,
            reachable: vec!["/ip4/203.0.113.1/tcp/24000".into()],
            relays: vec![RelayState { id: "r".into(), whole: true, allows: "A film at 720 lines.".into() }],
            own_relays: vec![OwnRelayState { id: "a".into(), state: "ok".into(), error: String::new(), public: None }],
            mapping: Mapping { on: true, protocol: "UPnP".into(), pinholes: 1, ..Mapping::default() },
            devices: vec![Connected { id: "d".into(), path: "direct".into(), limited: false }],
            relay: RelayUse { circuits: 1, ..RelayUse::default() },
            ..State::default()
        })));
        round(Event::Addrs(Addrs { addrs: vec!["/ip6/2001:db8::1/udp/24000/quic-v1".into()], ..Addrs::default() }));
        round(Event::Enrol(EnrolEvent {
            reference: 3,
            kind: "invite".into(),
            id: "k".into(),
            secret: "s".into(),
            name: "Phone".into(),
            platform: "android".into(),
            from: "203.0.113.9".into(),
            ..EnrolEvent::default()
        }));
        round(Event::Error(Failure { message: "The port is in use.".into(), fatal: true }));
        round(Event::Attempt(Attempt {
            at: 9,
            device: "d".into(),
            kind: "connect".into(),
            count: 2,
            ..Attempt::default()
        }));
        round(Event::Counters(Counters { streams_direct: 4, relayed_bytes_sent: 1 << 40, ..Counters::default() }));
        round(Event::Tested(Tested {
            reference: 4,
            steps: vec![TestStep { name: "Finding this server".into(), state: "ok".into(), detail: "Found.".into() }],
        }));
    }

    #[test]
    fn a_line_with_less_or_more_than_we_know_still_reads() {
        let less = read_event(r#"{"type":"state","reachability":"private"}"#).expect("less");
        assert_eq!(less, Event::State(Box::new(State { reachability: "private".into(), ..State::default() })));
        let more = read_event(r#"{"type":"addrs","addrs":["a"],"somethingNew":1}"#).expect("more");
        assert_eq!(more, Event::Addrs(Addrs { addrs: vec!["a".into()], ..Addrs::default() }));
        let ready = read_event("{\"type\":\"ready\",\"id\":\"x\"}\n").expect("ready");
        assert_eq!(ready, Event::Ready(Ready { id: "x".into(), protocol: 0, version: String::new() }));
    }

    #[test]
    fn what_is_not_an_event_is_an_error() {
        for line in ["", "{}", "[]", "not json", r#"{"type":"nonsense"}"#, r#"{"type":"enrol","ref":"x"}"#] {
            assert!(read_event(line).is_err(), "{line:?}");
        }
    }

    #[test]
    fn an_answer_names_the_event_it_answers() {
        let line = write_command(&Command::Enrol(EnrolAnswer {
            number: String::new(),
            reference: 41,
            ok: true,
            reason: String::new(),
            error: String::new(),
            code: String::new(),
            server_name: String::new(),
            addrs: Vec::new(),
        }))
        .expect("write");
        assert_eq!(line, r#"{"type":"enrol","ref":41,"ok":true}"#);
    }

    #[test]
    fn secrets_stay_out_of_a_log() {
        let text = format!("{:?}", Command::Settings(Box::new(settings())));
        for secret in ["c2VjcmV0", "relay-secret", "proof-secret"] {
            assert!(!text.contains(secret), "{text}");
        }
        let answer = EnrolAnswer {
            number: String::new(),
            reference: 1,
            ok: true,
            reason: String::new(),
            error: String::new(),
            code: "ABCDEFGH".into(),
            server_name: String::new(),
            addrs: Vec::new(),
        };
        assert!(!format!("{:?}", Command::Enrol(answer)).contains("ABCDEFGH"));
    }
}
