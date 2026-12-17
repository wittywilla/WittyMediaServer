# Notifications (wms-notify)

Rows: LIB2-126 to 134 (done), SET-233, SET-234, SET-235 (partial: the rules are here, the routes come with the HTTP wave).

## What it is

`crates/wms-notify` holds the rules for notifications and for an administrator's channels. It has no HTTP.

- `Notifications` is the stored side. `send(to, note, dedupe)`, `list`, `count`, `mark_read`, `clear`, `wants`, `choices`,
  `set_choices`, and `set_out`, which is told of each note as it is kept (give it `Sender::enqueue`).
- `Sender` is the channel side. It keeps each administrator's channels (`channel`, `set_channel`) and the server's mail settings
  (`smtp`, `set_smtp`), delivers (`deliver`, also used for the test delivery with `test = true`), and runs the queue (`run`).
- `check_channel` and `check_smtp` check settings before they are saved. Secrets are `witty_client_api::Secret`: they print as
  `[hidden]`, and `Channel::secret_set()` / `Smtp::password_set()` are what a read may say.
- `STEPS` and `AREA` ("notify") are this crate's database steps: `db.steps(wms_notify::AREA, wms_notify::STEPS).await`.

Tables: `notifications` (unique index on `(account_id, dedupe)` where dedupe is not empty), `notify_muted`, `notify_channels`.
Mail settings live in the core `settings` table under `notify-smtp-host`, `-port`, `-security`, `-user`, `-from`, `-password`.
The server's name is read from the core's `server-name` setting.

## Decisions

| Decision | Why |
|---|---|
| SMTP is hand-written over tokio + `wms_net::tls`, no `lettre` | A notification is one message per connection: EHLO, STARTTLS, AUTH PLAIN, MAIL, RCPT, DATA, QUIT is about 200 lines. `lettre` brings its own address, MIME and pool code and several more crates for a feature we use a tenth of. |
| Webhook uses hyper's client (http1) over the same rustls connector, not `reqwest` | `reqwest` is not in the workspace and would add a second HTTP stack. hyper and hyper-util are already shipped; only hyper's `client` feature is new. |
| rustls with the `ring` provider and `webpki-roots` | One TLS stack for both channels, no system library, same on every platform. The roots are built in, so a server with a private authority needs `Sender::trusting(db, certs)`. The ring provider's `default_provider` is deprecated for lacking post-quantum key exchange; a notification does not need it, so the warning is allowed in one place. |
| TLS 1.2 or newer, certificate always checked | As Go (MinVersion 1.2). No option to skip checking. |
| No encryption only to `localhost` or a loopback address; login only after the line is secure or to this machine | As Go; a password never crosses a network in the clear. A server that does not offer STARTTLS is refused rather than used in the clear. |
| Login is AUTH PLAIN only, and only when the server offers it | Go's client does the same; LOGIN-only servers are rare. |
| Header injection: addresses are parsed strictly (no control characters, no angle brackets inside a name), every header value is put on one line, and a title that is not plain ASCII is sent as an encoded word | Go used `net/mail`; this keeps the same refusals (`a@b.c\r\nBcc:` and `x\r\n@y` are refused) without a full RFC 5322 parser. Quoted local parts (`"a b"@x`) are refused: no one needs them here. |
| Queue is a bounded tokio channel of 64, `enqueue` uses `try_send` and returns whether it was queued; a full queue logs one warning and drops | Never blocks the caller, as Go. Nothing polls: `run` sleeps on the channel and on the stop future. |
| `run(stop)` takes the receiver once; a second call returns at once | One sender at a time keeps deliveries in order and the load small. |
| Webhook: no redirects followed (a 3xx is a failure), 15 s limit for the whole delivery, errors never carry the address | The address may hold a token in its path. As Go. |
| Webhook address check uses `http::Uri`; any `@` in the authority is refused | Covers `user:pw@` and `user@`. |
| Settings keys are kebab-case (`notify-smtp-host`) | The core's settings table uses kebab-case; the camelCase names in the rows are the route's fields. |
| Tables are STRICT, keyed on `account_id` referencing `accounts`, with AUTOINCREMENT ids | The Rust core's style; the 0.9 `users` table does not exist. No import of 0.9 notifications (not a row). |
| `send` skips profiles that don't exist instead of failing | One deleted account must not stop the others getting it. |
| Title, body and link limits count characters, not bytes | The rows say characters. |
| A cleared notice with a dedupe key is kept blank with `read_at = -1` | So it is not said again; as Go. A notice without a key is deleted. |

## Binary size

Not measured in a release build (the machine was overloaded). New dependencies are rustls (ring provider, the same features the
update and remote areas use, so they unify), tokio-rustls, webpki-roots (about 200 KB of roots) and hyper's `client` feature;
hyper, hyper-util, http, http-body-util, hmac, sha2 and time were already shipped. `lettre` and `reqwest` are not used. Re-measure
when the server depends on this crate.

## Partial

- SET-233, SET-234, SET-235 need their routes (`GET`/`PUT /api/me/notifications/choices`, `GET`/`PUT /api/notifications/channels`,
  `POST /api/notifications/channels/test`). The logic they call is complete; the routes are the HTTP wave's. They take the
  administrator check and the "never read back" views from `secret_set()` / `password_set()`.
- Who hears of what (episodes for profiles that can open a show, recordings, failed scans, update checks every 30 minutes
  after 3) is the code that calls `Notifications::send`; it belongs with the areas that know those events.

## Wiring needed (core / wms-server)

```rust
db.steps(wms_notify::AREA, wms_notify::STEPS).await?;
let notes = wms_notify::Notifications::new(db.clone());
let sender = wms_notify::Sender::new(db.clone());
{ let s = sender.clone(); notes.set_out(move |uid, n| { s.enqueue(uid, n); }); }
tokio::spawn({ let s = sender.clone(); async move { s.run(shutdown_signal()).await } });
```

## Moved onto wms-net

The crate no longer has an HTTP or TLS stack of its own (the decisions above about hyper's client, `webpki-roots` and
`src/tls.rs` are replaced by this).

- Webhooks send through `wms_net::Client`: redirects off (a redirect is a failure), 15 seconds in all and for connecting and
  silence, at most 64 KiB of the answer read, the same signature header. The system's proxy settings now apply, as in the Go
  server.
- Mail gets its TLS from `wms_net::tls::connector` (implicit TLS and STARTTLS) and the host name from `tls::server_name`.
  Trust is the system's certificate store; `webpki-roots` is gone from the program.
- `Sender::trusting(db, roots)` now takes DER bytes (`Vec<Vec<u8>>`) and hands them to wms-net's `extra_roots` option, which
  tests use for their loopback servers.
- Dependencies removed: `webpki-roots`, `hyper`, `hyper-util`, `http-body-util`, `rustls` and `tokio-rustls` (the last two stay
  as dev dependencies for the test servers), `bytes`. Added: `wms-net`.

## Windows handoff

Nothing here is platform specific. On Windows run `cargo test -p wms-notify`: the fake mail and web servers bind
`127.0.0.1:0`, and the TLS tests make a certificate in memory with rcgen. Check that the Windows firewall prompt does not
appear for the test binary (it should not: only loopback is used).
