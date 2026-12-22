# Private connections away from home (`wms-p2p`)

Rows: SYS-142..156, SET-016, SET-051, SET-182, RT3-054..067.

## What was built

The server's half of peer-to-peer connections. The libp2p node is not in the server program (decision 8 in
[RUST-SYSTEM.md](../RUST-SYSTEM.md), which replaces the earlier iroh decision). A separate helper program,
`wittymediaserver-connect`, runs the node. It is built in a later task. The server starts it only while the owner has the
feature on, talks to it over JSON lines on its standard input and output, and the helper forwards each device's stream to the
server's loopback HTTP port.

`crates/wms-p2p` (rules, no HTTP, no network):

- `identity`: the server's key, an ed25519 seed made once and kept as text; IDs in the libp2p peer ID form (`12D3KooW…`, the
  identity multihash and base58), tested against the RFC 8032 key; invite keys derived from the invite secret; the signature
  that lets a relay-shown invite speak for a device.
- `service::Service`: owns the settings, the device list, the invites and join codes, the history and the counters, and the
  helper's life. Everything idles while it is off: no task, no helper, no timer.
- `settings`: the owner's choices, in their own table, with the limits of the Go server.
- `store`, `invites`, `codes`, `tries`, `history`, `describe`: the table access, the invite and code rules, the limiter, the
  per-device history (12 tries each, 100 devices, repeats within a minute merged), and the checklist and verdict in plain words.
- `control`: the command and event types the server and helper exchange (`Command`: settings, enrol, networkChanged, addrs,
  quit; `Event`: ready, state, addrs, enrol, error, attempt, counters), with round-trip tests.
- `helper`: the `Helper` and `Run` traits, `NoHelper` (the server's until the helper exists), and `FakeHelper` for tests.

`crates/wms-http`:

- `trust.rs`: the layer that decides whether a request came through the helper. See below.
- `api/p2p.rs` and `api/client/p2p.yaml` (tag `p2p`): the fourteen operations, `App::p2p(service)`. Without the service every
  operation answers 503 `unavailable` through the shared `unavailable(what)` helper.
- `wms-server`: starts the service after the core, gives it the HTTP port and the `p2pPort` override, resumes it if it was on,
  and shuts it down after the server stops.

## Header trust

A request that carries `x-witty-device` is served as that device only when all of these hold:

1. the connection is from a loopback address (including an IPv4-mapped one);
2. `x-witty-secret` is exactly one header equal to the secret made for this start of the helper, compared in constant time
   (both sides hashed with SHA-256 first, so the length does not leak);
3. there is exactly one device header and it is a valid ed25519 connection ID;
4. the owner's list lets the device in (or `devicesOnly` is off).

A request that fails 1 to 3 answers 401, not silence and not an ordinary request. An ordinary request from this computer
counts as being at home, which is what a forged header would be after. A device that is not on the list answers 403. The
three headers are removed from every request, so nothing later can mistake them for its own. A request through the helper is
given the documentation address 192.0.2.1 and `here = false, home = false`, whichever route the device took.

The secret is 32 random bytes in base64url, fresh at every start of the helper, held in memory only, and given to the helper
only on its standard input (never on a command line, in the environment or in a file). It is never logged (`Debug` hides it).

## Decisions

| Decision | Why |
|---|---|
| The helper is a separate program and the server talks to it through a `Helper` trait | Decision 8. The server stays small and idle, and a test needs no program or network |
| 401 for a device header without a valid secret | A dropped request would be treated as an ordinary one from this computer, which counts as home |
| Join codes ride in the settings command (`joins`), and the helper reports whether it checked the proof (`proved`) | One list to keep in step; the server counts the wrong tries and gives up on a code after three |
| `http_port` is part of the settings command | The helper has to know where to forward streams |
| Own relay keys are never returned (`hasKey` only), and an empty key keeps the one saved for the same address | As in the Go server |
| An invite keeps only the hash of its secret and the key derived from it; the code keeps only its two Argon2id keys | The secret exists only in the link the owner shows |
| Invites end when the sign-in that made them ends (the session is a foreign key with cascade) | As in Go |
| The checklist reads the saved choices and what the helper reported, and asks nobody | `POST /p2p/check` is instant and leaks nothing |
| The device list is cached in memory and `last_seen` is written at most once a minute | A busy device does not cause a write per request |
| Rotating the key deletes every open invite and code and restarts the helper | They name the old ID |
| Settings read from the owner's page are one row in `p2p_settings`, not the settings table | The area owns its table; the key is never in a settings export |

## Routes

| Operation | Rows | Decision |
|---|---|---|
| `getP2p` | RT3-054 | Any signed-in profile. `enabled: false` while off. `device` adds `enrolled` |
| `getP2pSettings`, `updateP2pSettings` | RT3-055, 056, SET-182 | Admin. `accept` is needed to turn it on and to let any device reach the sign-in page. A helper that cannot start is reported in `error` and the choices are kept. `thirdParties` lists who is contacted for each switch that is on |
| `getP2pStatus`, `checkP2p` | RT3-057, 058 | Admin. From saved choices and the helper's last report |
| `testP2p`, `checkP2pRelay` | RT3-059, 061 | Admin. The server sends the helper a `test` or `relayCheck` command with a number and waits for the answer with the same number (90 seconds for the test, 40 for the relay check). The helper makes a second node of its own for the test, and the test key is let in for the test only. The relay check asks from a node of its own and registers nothing with the relay. 409 `p2p_off` while off, 429 when a test is already running, 502 `helper_failed` when the helper doesn't answer in time or stops first |
| `rotateP2p` | RT3-062 | Admin, with the password and two-factor code through `Core::confirm` |
| `listP2pAttempts` | RT3-060 | Admin. In memory only |
| `listP2pDevices`, `addP2pDevice`, `removeP2pDevice` | RT3-063..065 | Own devices; `all` is admin only (403). Removing someone else's answers 404 |
| `createP2pInvite`, `joinP2p` | RT3-066, 067 | Adult or admin with the remote access feature; own profile or a kids' or guest profile they look after; an administrator's profile takes the password again; ten invites and codes per account in ten minutes (429); 409 while it is off |

Differences from the Go server: errors are the contract's problem documents (`p2p_off`, `accept_needed`, `not_the_helper`,
`device_not_listed`); `DELETE /p2p/devices/{id}` answers 204, not `{ok: true}`.

## Partial

- SYS-147, 148, 151: see the helper's own Partial list below.
- RT3-064: a stream-token sign-in is not refused, because Rust sessions have no such kind yet.
- RT3-066, 067: the Go answer carried a sign-in code for the device. wms-core has no invite sign-in yet, so the device is put
  on the list and the profile is chosen, but the device cannot yet sign in with it. Ending a device's sign-ins when it is
  removed (Go `EndP2PDevice`) waits for the same.
- SYS-152 is the client's.

## The helper program (`crates/wittymediaserver-connect`)

A binary (`wittymediaserver-connect`) and a small library (`wms_connect`) that holds the libp2p node (rust-libp2p 0.57: TCP and QUIC,
Noise, Yamux, identify, ping, relay client, DCUtR, Kademlia in client mode, UPnP, DNS for relays given by name, and
`libp2p-stream` for the application protocols). The server never links it: `cargo tree -p wms-server -i libp2p` says "did not match".
`default-members` still holds only the server. The helper runs on one thread (`current_thread`), keeps no timer while idle (reports are
woken by changes and debounced) and logs nothing itself. Measured on the PC (Linux, release build, 2026-12-18): 8.2 MB, 8.3 MB of memory idle in server mode, no processor time while idle (scripts/rust/budgets.py).

Modes:

- `server`: started by `wms_p2p::ProcessHelper`. The first line on its standard input is the per-start secret (never an argument, never an
  environment variable, never a file); then JSON lines (`wms_p2p::control`). Each `settings` is the whole truth. A change to the key, the
  port, the layers or the relay lists makes the node again; everything else (devices, invite keys, codes, limits, name, `devicesOnly`)
  is taken in while it runs. `quit` or a closed input ends it.
- No command: client mode, the desktop app's connection (SYS-156). The first line is a JSON hello (device key, server ID,
  addresses, relays, layers, and the local port used last time). Commands `enrol`, `networkChanged` (also spelled
  `network-changed`), `addrs`, `quit`; events `ready` (the loopback port that carries HTTP to the server and a secret new for
  each start), `state`, `addrs`, `enrol` (with `relayReady`), `error`. Every request to the loopback port must carry the
  secret, as the `X-Witty-Connect` header or the `wittyconnect` cookie, and a `Host` of `127.0.0.1`, `localhost` or a name
  under `.localhost` on that port; the secret is taken out before the request goes on, anything else gets 403 (as Go's
  connector). It reaches the server in stages: the addresses it was given and its relays, then the address book, then the
  relays again. An invite goes with the device's own key first; when a relay is known it is shown with the invite's own key
  as well after 3 seconds (20 when none is), and the first answer that takes is kept, as Go's `EnrolEitherWay`.
- `keygen` prints `{"key","deviceId"}`; `version` prints `wittymediaserver-connect 2 <version>`; `join` reads a JSON request
  (`key`, `name`, `platform`, `relays`, `layers`) on standard input, prints the code and waits: it asks a server found under
  the code with the device's key, and when that can't reach it, with the code's own key through the server's own relay (Go's
  `viaRelay`). It exits 0 when a server answered or the input closed, 1 when the code expired or something failed, 2 when
  the request can't be read. Any other command exits 2 (SET-277).

What the server side does for each stream (`streams.rs`, `forward.rs`):

| Stream | What happens |
|---|---|
| HTTP | Refused (and an `attempt` reported) when the device isn't listed and `devicesOnly` is on, unless it was let in for two minutes by the connection test; refused over 48 open streams for one device. Otherwise the head of the request is read (15 s, 64 KiB), every `x-witty-*` header the device sent is removed, `x-witty-secret`, `x-witty-device` (the connection's verified ID) and `x-witty-path` (`local`, `direct`, `relayed`) are added, and the rest passes through to 127.0.0.1:`httpPort`. |
| Invite | Counted per address (an IPv6 /64 as one), per key and in all (`Limits`); a conversation lasts at most `enrolSecs`; the helper sends an `enrol` event and waits ten seconds for the server's answer |
| Code | The same counts; the server proves first (HMAC over both random numbers and both IDs), the device second; the helper reports `proved` and the server decides |

Registration with the owner's WittyRelays (`registrar.rs`) follows the Go server: every five minutes and a moment after the list of devices changes, with the Go
back-offs (`busy` asks when to come back, unreachable doubles from ten seconds, refusals that only a change can fix wait for the
renewal); the list is the devices, the open invites' keys and the waiting codes' keys; a place is asked for on the relay after each
registration. Other relays come after: the ones the owner chose, then community relays found on the address book.

### Decisions

| Decision | Why |
|---|---|
| One request to a stream, `Connection: close` forced (unless the device upgrades) | A second request pipelined behind the first would reach the server with no helper headers, as an ordinary request from this computer, which counts as being at home. A head that two HTTP programs could read differently (a bare line feed, a folded header, a zero byte) is refused |
| `dns` is a feature of libp2p here | Relays are given by name (`/dns4/relay.example.com/...`), and the public address book's starting points are `/dnsaddr/` names |
| No `time` crate, and `jiff` without time zone data | The helper needs seconds since 1970 only. (libp2p's TLS pulls `time` in below it; nothing here calls it) |
| The registration test double is in `tests/loopback.rs`, not the WittyRelay crate | Taking its crate as a development dependency would bring a second `argon2`, `sha2`, a template engine and the `time` crate into this workspace for one framing test. The double speaks the same framing and uses libp2p's own relay server for circuits |
| AutoNAT version 2 only (`libp2p-autonat` with `v2`, as a crate of its own) | Version 1 would bring `request-response` with it. The server mode answers others' checks and asks its own; `reachable` and `unreachable` come from it, and a NAT type from the ports other computers saw this one's outgoing connections come from (one port: `open`; several: `strict`) |
| Lending as a relay: Go's limits, as far as rust-libp2p's relay server has them | 2 hours and 2 GiB a connection, 16 servers, 4 circuits each (64 in all), 2 places per IP every half hour. The relay server in rust-libp2p can't pace what it passes on, so `shareKbps` and `shareMaxHeight` are told to its users in the offer (as Go's did too) and not enforced in the helper. The server announces itself under the relay key on the address book a minute after it starts lending |
| IPv6 pinholes through the router's own UPnP IPv6 firewall service (`igd-next`, the same library libp2p's port mapping uses) | libp2p's port mapping asks only for IPv4 forwards. One opening per global address and protocol, an hour's lease renewed every 50 minutes, closed when the helper stops |
| `relayReady` | The server sends the new device list before its answer (wms-p2p service), and the helper registers with the owner's relays at once and waits for them (at most 7 seconds, inside the conversation's limit) before it answers |
| Join proofs use the raw bytes of both IDs | As the Go server did, so Go and Rust devices and servers prove each other |

### Partial (what is not done)

- Pacing what this server passes on for others to `shareKbps` is not possible with rust-libp2p's relay server (see Decisions);
  pacing a relay's streams to `relayKbps` or the relay's own offer is not done either; the relay itself paces what it passes on.
- NAT-PMP and PCP: UPnP only, for IPv4 forwards and IPv6 pinholes. The pinholes are tested only as far as the router's
  description and the SOAP requests and answers (pinholes::tests); no router is asked in a test.
- AutoNAT and the NAT type are not tested: on loopback every address is this computer's.
- The address book's starting points and finding community relays or a code's server on the real public network are not tested (tests never reach the internet); the
  code path is the same as the loopback one, where a local address book in server mode stands in for the public one.
- `join`'s way through the server's own relay with the code's own key is built and not tested; the device's own way through the address book is.
