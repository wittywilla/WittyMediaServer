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
| Webhooks go through `wms_net::Client`, not `reqwest` | The program's one outgoing HTTP(S) client (RUST-SYSTEM.md decision 7): HTTP/1.1, the system's certificates and the system proxy, as Go did |
| TLS from `wms_net::tls::connector`: rustls with ring and the system's certificates | One TLS setup for the whole program, nothing bundled. A server with a private authority is trusted when the system trusts it, or through `Sender::trusting(db, roots)` |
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

Not measured in a release build yet. The crate adds no HTTP or TLS code of its own: it uses `wms-net`. hmac, sha2 and time
were already shipped. `lettre`, `reqwest` and `webpki-roots` are not used. Re-measure when the server depends on this crate.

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

## Routes

Contract `api/client/notifications.yaml` (tag `notifications`), handlers in `crates/wms-http/src/api/notifications.rs`, rows RT2-088 to RT2-094 and RT3-051 to RT3-053. `Service` (in this crate) joins `Notifications` and `Sender`, wiring `set_out` to `Sender::enqueue`; the server builds it in `commands/areas.rs`, hands it to `App::notify` and runs `Service::run` on a task that sleeps on the queue. Without it every operation answers 503 `unavailable`.

| Decision | Why |
|---|---|
| Ids are strings in the contract (`id`, `latest`, `before`, `ids`, `notificationId`) | As every other id in the contract. `latest` is `"0"` when there are none |
| `before` or an id that isn't a number is 400 `invalid`, with the field | Go ignored a `before` it couldn't read and read the whole list; the contract says what is wrong |
| An empty or missing `ids` marks all as read | As Go. More than 200 ids is refused by the contract |
| Deleting an id that isn't the caller's does nothing and answers the caller's count | As Go: another profile's notification is never touched or said to exist |
| Setting a kind for administrators as a plain account is 403 `not_allowed` for the whole change | As Go: nothing is saved |
| Choices are a list of `{kind, on}`; kinds not named stay | As Go. Unknown kinds are refused by the contract's enum |
| A secret or password is `format: password` on the way in and only `passwordSet` / `secretSet` on the way out | Never read back |
| `PUT /notifications/channels` takes the mail server as `smtp` only when it is to change; the channel replaces the administrator's whole channel | As Go. 400 says what to change, with the field `/smtp` or `/channel` |
| The test route answers 204, not `{ok: true}` | Nothing to say. 400 `nothing_saved` without an address, 502 `delivery_failed` when sending fails |
| The test's title is `A test from <server name>`, from the core's setting | As Go |
| The request body limit is the contract's field limits, not one 16 KB cap | The router checks each field before the handler runs |
