# wms-net: the one outgoing HTTP client

`crates/wms-net` is the only crate that makes outgoing HTTP or HTTPS requests. It serves the updater, the module
store, the metadata fetchers, module egress, notifications and ACME (certificate ordering). It is a small async
HTTP/1.1 client on `hyper` (already in the program for the server side), `tokio-rustls` (ring provider) and the
system's certificate store through `rustls-platform-verifier`.

API: `Client::new(Options)`, `client.send(Request).await -> Response`; `Request::get/post/header/body/follow(Redirects)`;
`Response::{status, header, content_length, read_all(limit).await, into_body()}`; `Body::chunk().await` streams, and
`Body::limit(n)` refuses more than `n` bytes. `ProxyConfig` holds the proxy rules as a pure type.

## Decisions

| Decision | Why |
| --- | --- |
| hyper 1 client conn, HTTP/1.1 only, one connection per request | hyper is already linked for the server; no h2 client, no pool, nothing idle. |
| `tokio-rustls` + rustls ring, no aws-lc | One crypto provider in the program; the provider is passed in, never installed globally. |
| System certificates via `rustls-platform-verifier`; webpki-roots never bundled | Same trust as the OS and the Go server; smaller binary. |
| `Options::extra_roots` replaces the system roots when set | Loopback TLS tests trust a test root; nothing else can use it by accident. |
| Redirects off; per request `Redirects { max, allow: Fn(&Uri) -> bool }` | The updater refuses redirects away from GitHub and follows five at most; a refused hop is an error. Credentials are dropped when the host changes. 303 (and 301/302 after POST) become GET. |
| `http::Uri`, no `url`/`idna` | Smaller build; host checks use `std::net`. |
| Own proxy code (`ProxyConfig`): `HTTPS_/HTTP_/ALL_PROXY`, `NO_PROXY` (names with subdomains, `.suffix`, `*`, addresses, CIDR, `:port`), `http://` proxies, CONNECT for https, Basic login | Same rules as Go's `ProxyFromEnvironment`; the choice is a pure function so tests need no environment. |
| Loopback and `localhost` never use a proxy | Matches Go; keeps local fakes working where a proxy is set. |
| Error statuses are answers, not errors | Callers need the status and headers (rate limits, 304, 404). |
| Size limit counted while reading; announced length checked first | Oversized answers are refused without buffering them. |
| Timeouts: connect (handshake and proxy included), and silence for the answer and between body pieces | A stalled peer cannot hold a task; no timers run when idle. |

## Adopting it

- wms-update: done. `Fetcher` holds a `Client`; downloads stream through `Download::next_chunk`.
- wms-notify: delete the hand-rolled hyper client, `tokio-rustls` and `webpki-roots` dependencies; build one `Client`
  and call `send`. Its tests trust their loopback TLS server through `Options::extra_roots`.
- wms-remote: stop using `instant-acme`'s `hyper-rustls` feature; implement its HTTP client trait over `Client::send`.
- Modules and metadata fetchers: take a `Client` clone; never add another HTTP client crate.

## Windows handoff

Check that a host whose certificate chains to a Windows store root works, and that `HTTPS_PROXY=http://host:port` is
honoured (CONNECT). The unit and loopback tests are platform neutral.
