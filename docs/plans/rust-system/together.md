# together: remote control and watch parties (`wms-together`)

## What is built

`crates/wms-together` holds the rules of two features and nothing else: no HTTP, no database, no `wms-*` dependency.

| Module | What it is |
|---|---|
| `protocol` | Remote Protocol messages (serde, camelCase): `Command`, `DeviceState` (with `clean()`), `Capabilities` (with `negotiate()`), kinds, features, navigate keys, `clip()` |
| `hub` | `Hub`: announce, attach/detach a channel, report, `send` and `ack`, subscribe, limits, presence |
| `party` | `Engine` (pure state machine) and `PartyHub` (engine behind a lock with a driver and per-member rate limits) |
| `sync` | Clock agreement (`clock_offset`, `best_offset`) and keeping players in step (`correct`) |
| `settings` | `syncplay`, `syncplayCreate`, `remoteControl`: keys, defaults, checks, the rules they make |
| `time` | `Clock` trait, `SystemClock`, `ManualClock` |
| `rate` | Token buckets |

Time never comes from the real clock inside a rule: the hub and engine are given a `Clock`. Tests use `ManualClock`
(no sleeping at all) and, for the drivers, tokio's paused time.

## Idle cost

`Hub::run()` and `PartyHub::run()` are the only tasks. Each computes the next deadline (a device expiring, a member going
away, a seat given up, a wait timing out, a room closing) and sleeps until then; with no devices or rooms they wait on a
`Notify` and use nothing. Every state-changing call wakes them so they recompute. Rules are also applied lazily on every
call (the hub sweeps before it answers), so a missed wake-up can only delay a notification, never make a wrong answer.

## Wiring needed in the HTTP layer (later wave)

- Build one `Hub` and one `PartyHub` in `App`, `tokio::spawn(hub.clone().run())` and `tokio::spawn(party.clone().run())`.
- `PartyHub::with(|e| ...)` runs any `Engine` method under the lock. `command`, `report`, `ping` apply the Go server's
  per-member rate limits (12 and 12 at once then one per 250 ms; 10 at once then one per 500 ms) and return
  `PartyError::TooFast` (HTTP 429, `Retry-After: 1`).
- `PartyError::Stale(room)` carries the room as it is now: the route answers 409 with it.
- A `CanSee` implementation from the library (per account: libraries and ratings) is passed to `PartyHub::new`.
- Settings: wms-core's `Settings` struct is fixed-field, so the core registers the three keys itself using
  `wms_together::settings::{DEFAULTS, check}` and `TogetherSettings::from_lookup`, then asks
  `may_start_party(&Standing)` / `may_join_party(&Standing)`. The core also feeds `Engine::set_time_up`, `recheck`,
  `drop_seats` and `uninvite` and `Hub::remove_session` / `remove_user` from its sign-out, limits and screen-time events.

## Decisions

| Decision | Why |
|---|---|
| No dependency on wms-core or wms-db | Rules need nothing from them; the only outside question is visibility, which is a small trait (`CanSee`). wms-core's `Viewer` is a signed-in session, not a visibility check, so it can't stand in |
| `CanSee` is sync and called under the engine's lock | One lock keeps the engine a plain state machine. The Go engine released its lock around the check because it hit SQLite; the library's implementation should answer from memory or a read it already has. Documented on the trait |
| Millisecond integers for time | The wire carries server time in ms; one unit avoids float drift; every Go test's arithmetic is whole seconds or ms |
| Hub `send` is async with a tokio timeout; `send_until(..., gone)` also stops on a caller future | Dropping the future or a `gone` future replaces Go's context; a guard removes the waiting command either way, so nothing is left behind |
| `ack_timeout` uses tokio time, presence uses the injected `Clock` | Presence must be testable with `ManualClock`; the ack wait is a real wait. Tests pause tokio time |
| Channels are `tokio::sync::mpsc` (bounded 16) and a `watch` for "ended" | A full queue is `busy` at once (`try_send`); the reason a channel ended (`replaced`, `closed`, `idle`, `expired`, `removed`, `signed-out`) is kept |
| `Sub` is a `Notify` plus a dirty set | A slow controller misses steps, never the latest, and never blocks anyone (as in Go) |
| Party commands keep string kinds (`cmd::PLAY` ...), unknown ones are `BadCommand` | Mirrors the Go engine and the wire; the route has nothing to translate |
| Rate limits live in `Engine::allow` and are applied by `PartyHub`, not by the raw engine | The Go server limited in the HTTP handler, and the ported concurrency test sends hundreds of commands at one instant |
| Seats are never logged; logs carry `session = party-<room id>` and `cat = remotectl` | The owner's rule: codes and member ids never reach a log. A test captures the output and checks it |
| Stale command returns the room inside the error | Go returned a view and an error together; Rust has no pair like that, and 409 needs the room |
| `Hub::on_drop` runs under the lock | As in Go; it must not call the hub |
| Random ids use `getrandom`, falling back to the clock only if the system source fails | An id only has to be unique here; never panics |
| New deps: none beyond the workspace's (`getrandom`, `serde`, `thiserror`, `tokio`, `tracing`); dev: `serde_json`, `tracing-subscriber`, tokio `test-util` | The crate adds no new third-party crates to the binary |

## Partial

- SET-148, SET-149, SET-159: the crate declares the keys, defaults, value checks and rules; registering them in the core's
  settings table and screens is the core's (its `Settings` struct has fixed fields).

## Windows handoff

Nothing here is platform specific (no files, no sockets, no processes). On Windows run `cargo test -p wms-together`; the
only thing worth watching is timing in the two driver tests, which use tokio's paused clock and so don't depend on the
machine's timer resolution.
