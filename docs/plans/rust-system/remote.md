# Remote access (crate `wms-remote`)

Rows: SYS-098 to SYS-121 (SYS-117 and the rest of peer to peer stay with the next pass, apart from the trait), SET-018, SET-023, SET-138, SET-177.

## What is built

`crates/wms-remote` holds rules and sockets, never HTTP routes.

| Module | What it does |
|---|---|
| `net` | `Where` (internet, vpn, home, machine), `Policy::classify` and `Policy::resolve` (who sent a request; forwarded headers only from a trusted proxy), `parse_nets`, `limit_key`, `secure_hint`, `local_name` |
| `ifaces` | The machine's own cards (`if-addrs`), VPN finding by card name, home IPv6 subnets (looked up at most once a minute) |
| `connlimit` | `ConnLimit`: total (changeable: the server's Max connections), per address (an IPv6 /64 is one, counted by address with no text made per connection), a reserve of 64 for home, trusted proxies and this machine not counted as one address; `LimitedListener`. One `ConnLimit`, owned by `service::Service`, covers the home port (`wms_http::serve`) and the encrypted port |
| `throttle` | `Throttle` (token bucket: two seconds of head start, then the rate), `ThrottledBody<B>` (an `http_body::Body` wrapper that cuts data into 64 KB pieces) and `FileBody` (a file part read in 64 KB pieces only when each is due, into a few reused buffers) |
| `words` | `describe`: the four subjects, the plain-away warning, `ago` |
| `settings` | `RemoteSettings` (the `remoteAccess` JSON setting, `validate`), `RemoteConfig` (flag/variable `remote-access`, `trusted-proxies`), `NetState::build` (what a request reads), `lan_discovery_on`, `parse_rate` |
| `https` | `Https`: the encrypted port. Accepts, does the TLS handshake (rustls, ring), hands each connection to a `Handler`. Own certificate (re-read when its files change), Let's Encrypt behind the `Issuer` trait, status, `obtain` |
| `certs` | Loading and checking a certificate and key (they must match), `CertInfo` from a small DER reader |
| `acme` | `LetsEncrypt`: an `Issuer` using `instant-acme` over `NetHttp` (the program's one client, `wms-net`), TLS-ALPN-01 on the HTTPS port itself |
| `portmap` | `NatPmp`, `Pcp`, `Upnp` (our own code over UDP and a small HTTP client), `Router`, `look` ("check my router"), `Holder`/`Core` (keeps TCP/UDP mappings and IPv6 firewall openings; renews at half the lease; backs off 30 s to 10 min; removes at stop) |
| `discovery` | mDNS responder of our own (`dns`), the UDP question on 9797, `ask_local`, the `Service` (setting, refresh, announce, goodbye, deaf-socket reopen) |
| `p2p` | `P2pConn` (marks a request as peer to peer; always the internet) and the `P2pTransport` trait (dial a key, accept a stream). No implementation |

## Decisions

| Decision | Why |
|---|---|
| Our own mDNS responder (about 300 lines), not `mdns-sd` | `mdns-sd` runs threads and timers of its own; ours is idle until a packet arrives. The only timers are two announcements at start and a once-a-minute look at the network cards |
| Network changes found by a look every 60 seconds | Portable change notices need threads or unsafe code (`if-addrs`' notifier is not on macOS). One wake a minute costs nothing |
| TLS with rustls and the `ring` provider | Smaller than `aws-lc-rs`, and no C compiler is needed |
| Certificate details read by a 100-line DER reader, no x509 crate | Only names, issuer, end date and "self-signed" are needed. Self-signed is "issuer equals subject", not a signature check |
| HTTPS accepts and handshakes, the HTTP layer serves | The crate stays free of HTTP. `Accepted` carries the TLS stream, the peer, the connection-limit guard and a `closing` signal |
| Own certificate files re-read on a handshake if the last look was over a minute ago and the files' times changed | Idle cost zero. A half-written pair keeps the old certificate (as in 0.9) |
| Let's Encrypt wakes only when needed: a visitor finds no certificate, the owner asks, or the renewal date (30 days before the end) arrives | No polling. After a failure visitors can't start another try for 5 minutes; asking outright always does |
| ACME behind an `Issuer` trait, in every build (no feature) | Every build gets certificates the same way. The state machine, cache, renewal and validation answer are tested with a fake issuer; the real client gets a real certificate from Pebble, the Let's Encrypt project's test server, in `tests/pebble.rs` (runs when `WMS_PEBBLE` names a Pebble checkout with `bin/pebble` and `bin/pebble-challtestsrv`; says it skipped otherwise) |
| `instant-acme` without `hyper-rustls`; its `HttpClient` implemented over `wms_net::Client` (`acme::NetHttp`) | One outgoing HTTP/TLS client in the program (decision 7): no second hyper/rustls stack, no `webpki-roots`; certificates come from the system store. Answers over 4 MiB are refused, no redirects are followed, timeouts are wms-net's (20 s connect, 30 s silence). |
| Account and certificates under `<data>/certs/acme`, private (0600/0700) where the system has it | Same place as 0.9 |
| Holder only, no separate "Keeper" | 0.9's Keeper (one TCP mapping, retry after 5 minutes) was superseded by the Holder (several mappings, IPv6, 30 s to 10 min). Everything the Keeper's rows asked for is in the Holder |
| UPnP XML read by a small tag finder, no XML crate | The router's answers are small and fixed; the control address is still held to the router's own host |
| Pinhole for IPv6 asks UPnP first, then PCP to the IPv6 gateway (Linux route table) | As 0.9 |
| `Policy::default()` is 0.9's nil policy: nobody trusted, built-in ranges only | Fails closed |
| A peer-to-peer address that the owner's lists call home or VPN is replaced by the documentation address | 0.9 only checked the built-in ranges; this is stricter |
| `ThrottledBody` is a body wrapper, not a response writer | In hyper the body is the thing that can be paced |
| Files are sent by `FileBody`: wait for the piece's turn, then read it on the blocking pool straight into a reused `BytesMut`, then hand the front of it on frozen | A paced response holds at most a piece or two. A piece's buffer is reclaimed (`try_reclaim`) once the connection lets it go, so a long file makes one or two buffers, not one per piece, and its bytes are never copied from one buffer to another (`tokio::fs::File` would copy out of its own buffer). 0.9's `sendfile` can't be used under TLS or HTTP/2 framing anyway |
| HTTP/2 on the encrypted port only (ALPN `h2`, then `http/1.1`), served by hyper-util's auto builder | Browsers speak HTTP/2 only over TLS, as 0.9's net/http offered. 100 streams, a 32 KiB header list, a 128 KiB send buffer per response, a ping every 30 s (20 s to answer). A connection starts as HTTP/1.1 and turns into HTTP/2 on its greeting, so the 15 s header-read timeout also closes one that says nothing. Upgrades (websockets) stay on HTTP/1.1 |
| `NetState::send_rate(where)`: the limit plus a quarter away from home, nothing at home | As 0.9's `capWriter`; the routes that send media pass it to `files::send` |
| `Policy::resolve` takes an `Input` (peer, headers, tls, p2p mark) | No HTTP server type in the signature; `Input::from_parts` reads the `ConnMeta` and `P2pConn` extensions |

## Partial

- SET-018, SET-023: `RemoteConfig` (clap args, the same meaning) is here; `wms-config` has to add the two keys to its file struct and pass them in.
- SET-138, SET-177: the stored forms, validation and what they turn on are here; the `PUT /api/remote` route, the plain-away confirmation with the owner's password, and the admin check belong to the HTTP wave.
- Real multicast (SSDP search, mDNS on a real card) is only tried by hand; tests use loopback.

## Windows handoff

Verify on Windows:

1. `cargo test -p wms-remote` passes (all tests use 127.0.0.1; the IPv6 pinhole test skips if `[::1]` can't be bound).
2. mDNS: with the server running and `lanDiscovery` on, `dns-sd -B _wittymedia._tcp` (or an app) finds it. `SO_REUSEADDR` is what lets the responder share port 5353 with Windows' own; `set_reuse_port` is skipped there. Windows firewall may ask the first time.
3. `ask_local`: `ask_local(2s)` finds a running server on 127.0.0.1:9797.
4. HTTPS: own certificate files rewritten by a renewal tool are picked up within a minute. Windows file times have 100 ns resolution, which is enough.
5. Port mapping: "check my router" on a home router with UPnP finds it. The gateway guess has no Windows route table, so only .1 and .254 of the private networks are tried for PCP and NAT-PMP; UPnP uses SSDP.

## Routes

Contract `api/client/remote.yaml` (tag `remote`), handlers in `crates/wms-http/src/api/remote.rs`, the page for the outside test in `crates/wms-http/src/reach.rs`, rows RT3-121 to RT3-129 (and RT3-113). The rules are in `wms-remote`'s `service` module: `Service` (cheap to clone) holds the saved choices, the encrypted port (`Https`), the router's forwarding (`Holder`), the outside test and the last proof. The server builds it in `commands/areas.rs` and hands it to `App::remote`. It stays idle until the owner turns something on: with remote access off, start reads one row and opens nothing. Without it every operation that needs it answers 503 `unavailable`.

| Decision | Why |
|---|---|
| The choices live in `remote_state` (a table of this crate, keys `settings` and `last_proof`), not in the core's `settings` table | The brief: remote access owns its own table. No import of 0.9's `remoteAccess` setting (early alpha, no backwards compatibility) |
| `PATCH /remote` replaces Go's `PUT /api/remote` that changed only what was given | It is a partial change, and `PATCH /settings` is the same shape. Saved choices that can't be put to use (a missing certificate, a taken port) are kept and said in the answer's `error`, as in Go |
| Paths: `/remote/check` for Go's `selfcheck`, `/remote/certificate` for `obtain`, `POST /remote/test` answers 201 | Nouns, and the contract's own status codes |
| Turning plain-away on needs `acceptPlainAway` and a session confirmed with the password a little while ago (`confirmMe`), not the password in this request | The Rust core confirms a session once for everything that can't be undone; a password isn't sent twice. Core's `Viewer::confirmed` is public for it |
| The standing's words come from `words::describe` and nothing else | One place for the words (as `remote.md` already says) |
| `getRemoteStatus` is `public` in the contract, and the handler asks for a sign-in or the server's own computer (401 `signed_out` otherwise) | The tray has no account. The summary of a fault is shortened for non-administrators, as in Go |
| `Service::status` builds the routes, notices and addresses; handlers only convert them | Rules stay in the area crate |
| The outside test's page is a plain route, `GET /api/v2/reach/{nonce}`, outside the contract | It's a page for a phone, not an API for apps. It answers 404 for any address that is not the live test's or the checklist's own |
| The checklist's last step asks the server's own address through `wms-net` (one outgoing client) with the system's certificates | Same client as everything else; a certificate the system doesn't trust is said, as in Go |
| `Service::set_router_finder` lets tests replace the network look | Tests never ask a router or the network |
| The encrypted port is served by `wms-http` (`serve::https_handler`): the same router, with the peer's address and a `Secure` mark on each request | `wms-remote` has no HTTP. `Service::set_handler` is called by `App::router` |
| `DELETE /remote/lockouts` calls `Core::forget_guessing` (new, tiny) | The tries are the core's |

### Partial

- RT3-121: the view lacks the sign-in lockout list, the failure count, the weak-password list, the administrators without two-factor, and the "seen from outside" marks Go kept in memory for each way in. A way in is `ok` only after a passed outside test. The core keeps none of these yet; they're added to the view when it does.
- RT3-122 and RT3-128: sessions don't record whether they were made without encryption, and the server doesn't serve unencrypted connections from away. So `endPlainSessions` and turning plain-away off always end 0. The setting itself is saved and warned about.
- The router forwarding asks for the same port outside as inside (the holder has one port in a `Want`). `externalPort` is kept, and used for the address a Let's Encrypt domain gives, but a different outside port isn't asked for yet.
- The connection limits (`ConnLimit`) aren't shared with the encrypted port, and `Policy::resolve` isn't yet what decides a request's place (`you.place` is machine, home or internet from the HTTP layer's own rules; `vpn` isn't found). Both belong to the request pipeline.
- The start-up keys are read from the environment only (`WITTY_REMOTE_ACCESS`, `WITTY_TRUSTED_PROXIES`); the flags and the config file keys need `wms-config`.
- The mDNS and UDP service is started by `wms-server` (`commands/areas.rs`, `Discovery`) after the port is bound, follows `lanDiscovery` and the server's name, and says goodbye at shutdown. The API toggle for `lanDiscovery` is still the HTTP wave; until then the setting is read from the database row.
