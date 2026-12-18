# wms-instance

One server per data folder, identity, starting and stopping, moving the data folder. Rows: SYS-036..041, 044, 122, 174, 182..187, 192 and LIB2-135..144.

## What is built

| Module | What |
|---|---|
| `identity` | Server ID and Ed25519 key behind a `Store` trait (database settings, or `FileStore` = `identity.json`, mode 0600), fingerprint, challenge `sign`/`verify`/`check_nonce` |
| `lock` | `Instance::acquire(dir, &AcquireOptions) -> Result<Guard, AcquireError>` (`AlreadyRunning{running,dir}` carries the address), `held`, `holder`, `held_by`, `Guard::publish`, `instance.json` |
| `probe` | tiny HTTP/1.1 GET over `TcpStream`, `health_id`, `find`, `line`, `ask_local` (UDP question to 127.0.0.1:9797) |
| `commands` | `Command::Health(HealthArgs)` and `run`, `run_health(listen)` |
| `runlog` | `StopReason` (16), `RunRecorder::start/note_stop/finish/previous/last_run`, `StartedBy::detect`, `LastRun` |
| `signals` | `StopSignals` (SIGINT, SIGTERM, SIGHUP; Windows Ctrl-C, Break, close, logoff, shutdown), `classify`, tray stdin reader |
| `restart` | `Restarter`, `Supervision`, `relaunch` |
| `watchdog` | `Watchdog::start(checks, Timings, Hook)`; the `Hook` is where the diag area writes crash reports (SYS-193) |
| `movedata` | request file, copy, verify, free-space check, answer on the port while copying |
| `datahome` | allowed places, movable sources, README. The default folders and the folders beside the data are `wms-config`'s, which the start uses |
| `start` | `begin(&Options) -> Begin::{Go(Started), Exit(code)}` |

## Decisions

| Decision | Why |
|---|---|
| Lock with `std::fs::File::try_lock`, no extra crate | std has it since 1.89; the system drops it when the process ends |
| Process number in `instance.pid`, not in the lock file | Windows won't let another process read a locked file |
| `ed25519-dalek` (default features off) | the one new dependency; ring is not in the tree |
| `identity.json` file store with a `Store` trait | the brief asks for a 0600 file; the trait lets the server keep it in the database so backups carry it |
| Blocking probes, std only | no reqwest; run them from `spawn_blocking` in async code |
| Run record in `<data>/run/` (marker per pid, `last-run.json`, `runs.json`) | independent of the crash area; the lock proves any other marker is from a dead run; `attach_report` lets diag add its report |
| Times in the run summary are UTC | the local offset needs unsafe or a platform call |
| Env names `WITTY_RESTARTED`, `WITTY_TRAY_RESTART`, `WITTY_SUPERVISED`, `WITTY_DOCKER` | no `WMS_*` aliases |
| Health path `/api/v2/health` with `{ok, instance}` | the contract's path; the program must put `Guard::id()` in the answer's `instance` |
| Verification: size for every file, SHA-256 for the database, its WAL, `identity.json`, `config.toml`; a mismatch is copied once more | same as Go, with the Rust file names |
| Move skips symbolic links | LIB2-141 |
| Free space is a callback | no system-info crate is in the tree; `None` skips the check |
| Interactive "open / start another" dialogs (SYS-042, 043) not done | not my rows; they need a desktop dialog crate |

## Partial

* SYS-182: Windows console events use tokio's `ctrl_*` streams, built but never run on Windows.
* SYS-185: the crate side is complete; `main.rs` wiring is described in the report.
* SYS-187: lock, move, run record and publish are here; reset/repair/restore, time zone, module store and the log folder belong to other areas and slot into `start.rs`'s documented order.

## Windows handoff

On Windows run `cargo test -p wms-instance`, then check by hand: (1) start the server in a console and press Ctrl-C, close the window, and sign out; the next start's first log line must give `signal`, `console-closed`, `os-logoff`. (2) `tests/killed.rs` kills a lock holder and expects the lock to be free. (3) Start a second copy on the same folder and expect one line and exit code 3. (4) `restart::relaunch` spawns with DETACHED_PROCESS; confirm the new process outlives the old one.
