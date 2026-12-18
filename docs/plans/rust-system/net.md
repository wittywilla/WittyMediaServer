# wms-net: the one outgoing HTTP client

`crates/wms-net` is the only crate that makes outgoing HTTP or HTTPS requests. It serves the updater, the module
store, the metadata fetchers, module egress, notifications and ACME (certificate ordering). It is a small async
HTTP/1.1 client on `hyper` (already in the program for the server side), `tokio-rustls` (ring provider) and the
system's certificate store through `rustls-platform-verifier`.

API: `Client::new(Options)`, `client.send(Request).await -> Response`; `Request::get/post/header/body/follow(Redirects)`;
`Response::{status, header, content_length, read_all(limit).await, into_body()}`; `Body::chunk().await` streams, and
`Body::limit(n)` refuses more than `n` bytes. `ProxyConfig` holds the proxy rules as a pure type. `Options::address_filter` (an `AddressFilter`) limits connections to addresses a rule accepts, checked on every resolved address at connect time (through a proxy only numeric hosts are checked); a refusal is `Error::AddressRefused`.

For protocols that run their own TLS over a plain socket (mail), `wms_net::tls` gives the same setup the client uses:
`tls::connector(extra_roots: &[Vec<u8>]) -> Result<TlsConnector, Error>` (ring provider passed in, the system's
certificates through the platform verifier, or only the given DER roots when any are passed, for loopback tests) and
`tls::server_name(host)` (a host name or an address, brackets allowed). `TlsConnector`, `TlsStream` and `ServerName` are
re-exported there so callers need no `tokio-rustls` dependency. The client builds its connector with the same function.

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
- wms-notify: done. Webhooks use one `Client`; mail uses `tls::connector`. Its tests trust their loopback TLS server
  through `extra_roots`.
- wms-remote: done. `instant-acme` runs without its `hyper-rustls` feature; `acme::NetHttp` implements its `HttpClient` over `Client::send` (4 MiB answer limit, no redirects).
- wms-metadata: done. `HttpFetch` holds two `Client`s (one with `Options::address_filter` for internet addresses only, one for the owner's own agents). Each source's body cap and redirect rule sit in `limits.rs`: redirects off, except Wikimedia pictures (five at most, https only). A request's own `User-Agent` replaces the default one.
- Modules and metadata fetchers: take a `Client` clone; never add another HTTP client crate.

## Windows handoff

Checked on Windows 11 on 2026-12-17 with `cargo run -p wms-net --example fetch -- <address>`. A site that chains to the Windows store loads. Certificates for the wrong name, and expired ones, are refused. `HTTPS_PROXY` pointing at a closed port makes the request fail, which shows the proxy is used. `NO_PROXY` naming the host skips it. The loopback tests, including CONNECT through a local proxy, pass on Windows too. Run the same example on any computer where updates or notifications fail to connect.

## Size

Moving wms-metadata off reqwest changed nothing in the server binary yet, because wms-server doesn't link wms-metadata
(it went from 10,735,536 to 10,752,096 bytes: the address filter in wms-net). Once the library is linked in, the move
saves the second HTTPS stack, about 0.96 MB on macOS.
