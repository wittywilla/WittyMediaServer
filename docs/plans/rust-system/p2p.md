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

- SYS-142 and SYS-156: the helper program itself.
- SYS-147, 148, 151: the values and state types are here; the behaviour is the helper's.
- RT3-064: a stream-token sign-in is not refused, because Rust sessions have no such kind yet.
- RT3-066, 067: the Go answer carried a sign-in code for the device. wms-core has no invite sign-in yet, so the device is put
  on the list and the profile is chosen, but the device cannot yet sign in with it. Ending a device's sign-ins when it is
  removed (Go `EndP2PDevice`) waits for the same.
- SYS-152 is the client's.

## What the helper task needs

- Read the per-start secret from standard input first; send it back as `x-witty-secret` on every forwarded request, with
  `x-witty-device` (the device's verified ID) and `x-witty-path` (`local`, `direct` or `relayed`).
- A JSON-lines loop: feed each line to `wms_p2p::control::read_event` and write `write_command` lines. Handle `settings`
  (the whole truth each time: key, ID, port, `httpPort`, layers, devices, enrol IDs, joins, relays, limits), `enrol`,
  `networkChanged`, `addrs`, `quit`.
- Enforce `Limits::STANDARD` (15 and 20 second conversations, tries per key, address and in all; 48 streams per device).
- Verify invite and code proofs and say so in `proved`; report `ready`, `state`, `addrs`, `counters` and `attempt` events.
- `Helper::port_free` is how the server picks a port; the real helper checks the port can be bound.
- Add `test` and `relayCheck` commands, then build the two planned operations.
