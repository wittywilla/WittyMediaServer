# Remote access (crate `wms-remote`)

Rows: SYS-098 to SYS-121 (SYS-117 and the rest of peer to peer stay with the next pass, apart from the trait), SET-018, SET-023, SET-138, SET-177.

## What is built

`crates/wms-remote` holds rules and sockets, never HTTP routes.

| Module | What it does |
|---|---|
| `net` | `Where` (internet, vpn, home, machine), `Policy::classify` and `Policy::resolve` (who sent a request; forwarded headers only from a trusted proxy), `parse_nets`, `limit_key`, `secure_hint`, `local_name` |
| `ifaces` | The machine's own cards (`if-addrs`), VPN finding by card name, home IPv6 subnets (looked up at most once a minute) |
| `connlimit` | `ConnLimit`: total, per address (an IPv6 /64 is one), a reserve of 64 for home, trusted proxies and this machine not counted as one address; `LimitedListener` |
| `throttle` | `Throttle` (token bucket: two seconds of head start, then the rate) and `ThrottledBody<B>`, an `http_body::Body` wrapper that cuts data into 64 KB pieces |
| `words` | `describe`: the four subjects, the plain-away warning, `ago` |
| `settings` | `RemoteSettings` (the `remoteAccess` JSON setting, `validate`), `RemoteConfig` (flag/variable `remote-access`, `trusted-proxies`), `NetState::build` (what a request reads), `lan_discovery_on`, `parse_rate` |
| `https` | `Https`: the encrypted port. Accepts, does the TLS handshake (rustls, ring), hands each connection to a `Handler`. Own certificate (re-read when its files change), Let's Encrypt behind the `Issuer` trait, status, `obtain` |
| `certs` | Loading and checking a certificate and key (they must match), `CertInfo` from a small DER reader |
| `acme` (feature `acme`) | `LetsEncrypt`: an `Issuer` using `instant-acme` over `NetHttp` (the program's one client, `wms-net`), TLS-ALPN-01 on the HTTPS port itself |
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
| ACME behind an `Issuer` trait; the `acme` feature is on by default | Every build gets certificates the same way (parity: no build without a feature). The state machine, cache, renewal and validation answer are tested with a fake issuer; the HTTP adapter is tested on loopback |
| `instant-acme` without `hyper-rustls`; its `HttpClient` implemented over `wms_net::Client` (`acme::NetHttp`) | One outgoing HTTP/TLS client in the program (decision 7): no second hyper/rustls stack, no `webpki-roots`; certificates come from the system store. Answers over 4 MiB are refused, no redirects are followed, timeouts are wms-net's (20 s connect, 30 s silence). |
| Account and certificates under `<data>/certs/acme`, private (0600/0700) where the system has it | Same place as 0.9 |
| Holder only, no separate "Keeper" | 0.9's Keeper (one TCP mapping, retry after 5 minutes) was superseded by the Holder (several mappings, IPv6, 30 s to 10 min). Everything the Keeper's rows asked for is in the Holder |
| UPnP XML read by a small tag finder, no XML crate | The router's answers are small and fixed; the control address is still held to the router's own host |
| Pinhole for IPv6 asks UPnP first, then PCP to the IPv6 gateway (Linux route table) | As 0.9 |
| `Policy::default()` is 0.9's nil policy: nobody trusted, built-in ranges only | Fails closed |
| A peer-to-peer address that the owner's lists call home or VPN is replaced by the documentation address | 0.9 only checked the built-in ranges; this is stricter |
| `ThrottledBody` is a body wrapper, not a response writer | In hyper the body is the thing that can be paced |
| `Policy::resolve` takes an `Input` (peer, headers, tls, p2p mark) | No HTTP server type in the signature; `Input::from_parts` reads the `ConnMeta` and `P2pConn` extensions |

## Partial

- SYS-104: the limit and pacing work on any body. 0.9 sent files with the system's `sendfile` in pieces; hyper bodies can't, so a file body must be read in 64 KB pieces (streamed, never whole in memory). The HTTP layer decides how to read the file.
- SYS-107: the Let's Encrypt client (`acme` feature) is written and compiles, but is not tested against a server (no internet in tests). Try it with `LetsEncrypt::staging()` before release.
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
