# wms-net: the one outgoing HTTP client

`crates/wms-net` is the only crate that makes outgoing HTTP or HTTPS requests. It serves the updater, the module
store, the metadata fetchers and anything modules fetch (module egress). It is built on `ureq` 3 (HTTP/1.1, blocking),
rustls with the ring provider, and the system's certificate store. Async callers wrap each call in
`tokio::task::spawn_blocking`.

API: `Client::new(Options)`, `Client::send(Request) -> Response`; `Request::get/post/header/body/follow(Redirects)`;
`Response::{status, header, content_length, read_all(limit), into_body()}`; `Body` is `std::io::Read` with `.limit(n)`.

## Decisions

| Decision | Why |
| --- | --- |
| ureq, no default features, `rustls-no-provider` + `platform-verifier` | Small, no async runtime, no h2 client, no `url`/`idna` (only its cookie feature pulls `url`). |
| ring provider handed to ureq explicitly | No global install, so it cannot clash with another crate's choice. |
| System certificates (`rustls-platform-verifier`); webpki-roots never bundled | Same trust as the OS and as the Go server; smaller binary. |
| `Options::extra_roots` replaces the system roots when set | Loopback TLS tests can trust a test root; nothing else can use it by accident. |
| Redirects off; per request `Redirects { max, allow }` done by us | ureq has no callback. Each hop is checked against the caller's rule, so a refused hop is an error. Credentials are dropped on a change of host. |
| `http::Uri` for addresses | No `url` crate; host checks use `std::net`. |
| Proxy from the environment through ureq (`ALL_/HTTPS_/HTTP_PROXY`, `NO_PROXY`), plus `ProxyMode::{Off, Fixed}` | No proxy code of our own; `Fixed` lets tests avoid touching the environment. |
| Loopback and `localhost` never use a proxy (`bypasses_proxy`) | Matches Go's `ProxyFromEnvironment`; keeps local fakes working on machines with a proxy set. |
| Error statuses are answers, not errors | Callers (rate limits, 304, 404) need the status and headers. |
| Body limit is checked while reading; one byte past it fails | Refuses oversized answers without buffering them. |

## Adopting it

- wms-update: done. `Fetcher` uses `Client`; downloads stream through `Download::next_chunk` on worker threads.
- wms-notify: delete the hand-rolled hyper client, `tokio-rustls` and `webpki-roots`; build one `Client`, send requests
  inside `spawn_blocking`. Keep its tests, using `extra_roots` for a loopback TLS server.
- wms-remote: replace `instant-acme`'s `hyper-rustls` HTTP client with an implementation of its HTTP client trait
  that calls `Client::send` (via `spawn_blocking`), so the program has one TLS client stack.
- Modules and metadata fetchers: take a `Client` clone; never add another HTTP crate.

## Windows handoff

Verify the system store is used: an HTTPS request to a host with a certificate from the Windows store succeeds, and
`HTTPS_PROXY=http://host:port` is honoured. Unit and loopback tests are platform neutral.
