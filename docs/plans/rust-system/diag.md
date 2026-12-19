# Diagnostics, logging, metrics and pacing (area `diag`)

Crates: `wms-log` (logging and everything about log files) and `wms-diag` (doctor, storage check, hardware, machine
readings, metrics, pacing, legal pages, `logs` commands). Rows are in [parity/system.md](../parity/system.md) and
[parity/settings.md](../parity/settings.md); how the area fits is in [RUST-SYSTEM.md](../RUST-SYSTEM.md).

## What was built

**wms-log**
- `Logger` and `HubLayer`: a `tracing` layer that turns each event into a `Record`, decides by area and module level
  whether it is written, removes secrets, and hands it to the file writer thread, the console and the viewer's memory.
  Areas are the tracing `target` (or a `cat` field); `audit = true` and `crash = true` fields are never silenced.
- Live settings: `set_level`, `set_levels`, `reset_levels`, `set_floor`, `set_modules`, `record_everything(duration)`
  (ends by itself), `set_flight`, `trace()`; `Settings::apply` for `logLevel`, `logLevels`, `logCategories`, `logFlight`,
  `logTrace`; `settings::resolve_dir` for `logDir` (a bad folder falls back with a warning).
- Flight recorder: last 10 minutes of everything at debug level, at most 16 MB and 131,072 entries, at most 2000
  extra lines a second. Trace recorder: spans entered and left for the last 15 seconds, plus `capture_trace(file, d)`.
- Files: `server-YYYY-MM-DD[.N].log`, one JSON object a line; 14 days, 200 MB total, 20 MB per file; a folder that can't be
  used keeps lines in memory (4096) and is tried again every 30 seconds; `Logger::health()`.
- `redact` (field names, patterns, known secret values), `sanitize::Sanitizer` (numbered placeholders), `explain`,
  `query::Query` (memory and files), `calls` (slow outgoing calls, in-flight list), `proc` (child tail and exit
  reasons), `crash` (panic hook, unclean-stop report), `bundle` (support ZIP, sanitized copy of any text log),
  `client_errors` (app error rules and rate limits).

**wms-diag**: `doctor` (all checks, fix safety, safety copies, remap, reinstall hook, command), `storage` (check job,
reports), `machine`, `metrics`, `gpu`, `drive_health`, `pace`, `appcontrol`, `hardware`, `licenses`, `legal`,
`logs_cmd`, `profiling`.

## Decisions

| Decision | Why |
|---|---|
| Our own `tracing` layer replaces `fmt` + `tracing-appender` | Records need redaction, categories, a viewer ring, a flight ring and audit rules; one pass does all and `tracing-appender` is no longer a dependency of `wms-log` |
| Area = event target; `audit`/`crash` marker fields | Works with plain `tracing` macros; the callsite's field list is visible to `enabled`, so audit events pass even when nothing else would |
| `--log` still takes `info` or `info,auth=debug` | Keeps `wms_log::start(folder, filter)` as `main.rs` calls it; a plain `debug` also raises every area (the Go `-log debug`) |
| Log files named by UTC date | `time`'s local offset isn't safe with threads; the viewer and the bundle only need days |
| Writer thread blocks with no timer until a retry or flush is due | Idle costs nothing |
| `regex-lite` for redaction, sanitizing and explanations | Same RE2 syntax as Go, no dependencies, small; hand patterns are prefiltered by characters and words as in Go |
| Sanitizer is simpler than Go's (no per-word "learn" of titles from every line, one pass for paths) | Same placeholders and same-value-same-number; names are learned from `user`/`title`-like attributes before writing; deep Go edge cases are not all ported |
| Trace recorder keeps `tracing` span enter/exit with thread and time | Rust has no goroutine trace; this shows where time went and what waited |
| Metrics sample only when asked (`WatchGuard`), history is a fixed ring saved to a JSON file | Owner decision 8; idle is 0 |
| Doctor reaches metadata, modules, features and Smart App Control through hooks (`MetadataSource`, `ModuleStore`, `ModuleHost`, `Features`, `AppControl`) | The tables and the module host are other areas'; the checks are real against the hooks and tested with fakes |
| `sysinfo` with default features off (system, disk, network, component) | Cross-platform readings in a small footprint; nothing is `unsafe` |
| `libraries.json` generated from `cargo metadata` and the web lock file, with a test that fails when Cargo.lock has an unlisted package | Same promise as Go's generated list |
| Developer profiling port: a debug-build text snapshot on loopback only (`WITTY_PROFILE`) | Release builds contain none of it |

## Wiring

The program (`crates/wms-server/src/commands/mod.rs`) now reaches both crates; `main.rs` is unchanged.

| What | Where | How |
|---|---|---|
| `doctor`, `doctor list`, `doctor remap`, `doctor reinstall` | `Command::Doctor(Box<DoctorArgs>)` | Runs before the config is loaded and takes no claim on the data folder, so it works with the server stopped. Exit codes are the doctor's own (0, 1, 2). The hooks are empty (`Hooks::default()`) until the metadata area and module host exist |
| `hardware [--json] [--test]` | `Command::Hardware(HardwareArgs)` | Loads the config for the ffmpeg path (`--ffmpeg`, `WITTY_FFMPEG`, the config file) and calls `hardware::run_code` |
| `logs zip`, `logs sanitize` | `Command::Logs(Box<LogsCommand>)` | Runs `logs_cmd::run_code` before the config is loaded, as the command reads it itself |
| Panic reports | `keep()` at serve start | `crash::install_panic_hook(<data>/crash, logger)` |
| Unclean-stop report | `keep()` at serve start | `RunMarker::start(data, <data>/crash, log_dir)`; the marker is held in `Prepared::_log` (type `Kept`) and removed on a clean stop |
| Flight recorder and trace | `keep()` at serve start | On, with the trace default from the machine class |
| Pace | `keep()` at serve start | `Pace::new(config.machine)`, held in `Kept::pace` for the parts that hold background work back |

`Kept` replaces the bare log in `Prepared::_log`, so the `let Prepared { .. }` in `main.rs` still compiles. The new `run_code`
functions (and `doctor::run_with`) give a plain number, which `Error::Exit` carries to the program's exit code.

Not wired yet: the doctor hooks, and using `Pace` in the scanners and module host. The saved log settings are applied at
start by `Diag::start` (see Routes), and `--log` levels stay fixed.

The zip crate is version 9 (`deflate-flate2` only); `libraries.json` was regenerated from `Cargo.lock` and `cargo metadata`
(keeping the existing entries and the web list) after the dependency changes.

## Partial, and why

- SYS-160, 162, 163, 165: the commands and checks exist and are tested, but run against hooks the metadata area and the
  module host must implement.
- SYS-193: a panic writes its report at once; the next start reports an unclean stop. Capturing a crashed process's
  standard error to a file is left to the service wrapper (Rust has no safe way to redirect it).
- SET-179: done by the Routes below, except the log folder is not checked against allowed paths yet.
- Not mine: SYS-174 (instance area); SET-067 was in the task text but is about module forks (module area).

## Routes

The routes are in `api/client/diag.yaml` (tags `logs` and `system`), the handlers in `crates/wms-http/src/api/diag.rs`, and the
rules in `wms_diag::service` (`Diag`), so the handlers only translate. `Diag::start` makes the area's table (`log_settings`),
loads the saved settings and applies them, which closes the old gap that saved settings were not applied at start. The server
builds it in `crates/wms-server/src/commands/diag.rs`; without it every operation answers 503 `unavailable`.

Built: RT2-057 to RT2-071 and RT4-071 to RT4-077. Not built: RT3-141 to RT3-145 (`/api/repair*`, the doctor), which belong to
the repair area and need hooks that do not exist yet.

| Decision | Why |
|---|---|
| Saved settings use their own table, not the shared settings store | The area owns its data. |
| `--log` levels are pinned: a change from the API or a saved value never undoes them, and `fixed` lists them | A flag is the owner's stronger word, and `Settings::apply` used to wipe it. |
| The statistics sampler runs only while a stream is open or a history or reading request came in lately, and then stops | Nothing wakes when nobody looks (Go ticked every minute all day). History is kept in `statistics.json` when the sampler stops and every 30 minutes. |
| `GET /api/system/metrics/stream` is built, as server-sent events (Go's plan was to drop it) | Same as the other streams; 4 per account, 32 in all, 429 beyond. |
| Crash parts are `flight` and `trace` as text | There are no goroutines in Rust; the trace is what the server was doing. |
| Maps are arrays in the contract (`levels` is a list of area and level; modules a list with id) | Open maps do not fit the contract's closed objects. |
| Too many events in a client report get 400 at 25 (Go cut them); long messages are cut, not refused | Cutting a message loses little; silently dropping events does too much. |
| Client reports have a daily byte budget per server (8 MB) | Keeps a broken app from filling the log. |
| Changing the log folder moves new lines at once | No restart. |
| `GET /api/logs/entries` answers 429 `busy` if a search is running | Keeps one slow search from piling up. |
| The bundle is built in memory and holds no `doctor.json` or `features.json` | The hooks for them do not exist yet. |
| Statistics access reads the shared `stats-viewers` setting (admins by default, adults, everyone) | The settings area (SET-147) owns the key. |
| `streams` and `games` sections say they are unavailable, and library item statistics (codecs, duplicates, savings, scans, most watched, bandwidth, peak) are absent | Playback and the libraries do not exist in Rust yet. |
| The encoders list holds only the hardware encoders this build can use | The Go list named ones the server could not run. |
| `POST /api/logs/open` only runs from the server's own screen, 501 `not_here` otherwise; tests never open a folder | It starts a program on the owner's machine. |
| Module topics are not listed yet | Waits for the module host. |

Partial: RT2-058 (folder not checked against allowed paths), RT2-059 (no `doctor.json`, `features.json`), RT4-071 (encoders),
RT4-072 and RT4-075 (no streams or games sections), RT4-076 (no library item statistics).

## Windows handoff

Verify on Windows: `cargo test -p wms-log -p wms-diag`; then by hand: `wittymediaserver hardware`, `doctor` (the
`smart-app-control` check, `leftover-processes`, `firewall`), `logs zip` (opens, sanitized names, paths with drive letters
become `[folder-N]/[path-N]`), the registry and PowerShell parsing in `appcontrol.rs` and `machine/info.rs`, drive health
and file system type of a mapped network drive, and the disk and network readings of `machine::live`.
