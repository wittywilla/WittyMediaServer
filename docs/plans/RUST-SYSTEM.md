# The Rust server's system side

Part of [the Rust server](RUST-SERVER.md). The rows are in [parity/system.md](parity/system.md),
[parity/settings.md](parity/settings.md) and the system routes in `parity/routes-*.md`. This page says how they are
split, where the code goes, and every decision taken on the way, with its reason.

## Who does what

The rust-server session owns the architecture, PARITY.md, and the RS2 work (setup, sign-in, settings pages, the
coloured server name). This workstream takes the rest of the system and settings rows owned by `server`:

| Area | Crate | Rows |
|---|---|---|
| Config, flags, variables, commands | `wms-config`, `wms-server` | SET-001..076, SET-251..278 (server rows), SYS-175..180, 290..293, 298 |
| One server per folder, identity, starting and stopping | `wms-instance` | SYS-036..044, 178..187 |
| Backup, restore, reset, repair | `wms-backup` | SYS-045..072, SET-184, 185, 249, 261, 264 |
| Updates and uninstalling | `wms-update` | SYS-073..097, 260, 293, SET-131, 172, 269, 276, 279 |
| Home or away, HTTPS, router, discovery, peer to peer | `wms-remote` | SYS-098..122, 142..156, SET-018, 023, 138, 177 |
| Logs, diagnostics, doctor, hardware, metrics, pacing | `wms-log`, `wms-diag` | SYS-157..220 (server rows), 239..243, 282..287, 295..297 |
| The tray app and the uninstaller program | `wittymediaserver-tray` | SYS-226..238, 305, 306, SET-273..275 |
| Remote watching and watch parties | `wms-together` | SYS-123..141, SET-148, 149, 159 |
| Notifications and their channels | `wms-notify` | LIB2-126..134 |
| The data folder and moving it | `wms-instance` | LIB2-135..144 |
| Repair, snapshots and backups | `wms-backup` | LIB2-151..154 |

Agreed with the rust-server session on 2026-12-16. The account rules (SYS-001..034) stay with it. Left to others: the
module host and store (SYS-245..278, RS5), playback, transcoding, metadata and library settings (the library and
playback workstream), and rows owned by a module or the web app.

Rules from that agreement: each area crate has its own error type and gives `wms-http` one service, added to `App` in
the pull request that brings it; handlers go in files of their own under `crates/wms-http/src/api/`; the contract
gets `system.yaml`, `backup.yaml`, `remote.yaml`, `update.yaml` and `logs.yaml`, with operations marked planned until
built; commands live in `crates/wms-server/src/commands/` (this workstream's folder), and `main.rs` stays thin; an
area's tables are its own steps, run with `db.steps("<area>", STEPS)`; only the status and test cells of a parity row
are edited here, and owner changes go to the rust-server session.

## How the work is built

- Each area is a branch `rust-system/<area>` off `rust-server-0.10`, with its own pull request into it.
- Crates hold rules and never HTTP. Each crate's commands are a `clap` subcommand enum and a `run` function that the
  program (`wms-server`) calls, so that the program's `main.rs` changes in one place.
- HTTP routes and the contract (`api/client/*.yaml`) come in a second wave, one area at a time, because the generated
  code is one file that every area would otherwise change at once.
- A row is `done` only when its Rust test names a test that passes, and every option in the row is covered.

## Decisions

| # | Decision | Why |
|---|---|---|
| 1 | Variables are `WITTY_*`, not 0.9's `WMS_*`; the config file is `config.toml`, not `wms.json` and `settings.ini` | The owner's rule: no backwards compatibility. RS0 already uses `WITTY_*` and owner decision 5 chose one TOML file. Every 0.9 key keeps its meaning under its new name, so nothing is missing |
| 2 | Go-only tuning (`GOGC`, `GOMEMLIMIT`, `WMS_PPROF`) becomes the Rust equivalent: a memory ceiling setting and a developer profiling port in debug builds | The feature (tuning on a small machine, profiling) is kept; the Go knobs mean nothing to a Rust program |
| 3 | A backup is one ZIP file holding a copy of the database made with SQLite's online backup API, plus the chosen folders; a protected backup is encrypted as a whole with a key from the password | ZIP is what 0.9 wrote; the online backup lets the server keep running while it copies |
| 4 | Peer to peer uses iroh behind a trait and a Cargo feature, off by default in the build until the trial | RUST-SERVER.md's proposal; the budgets stay met when it's off |
| 5 | HTTPS certificates come from ACME with `instant-acme` on rustls | Small, async, rustls only |
| 6 | Port mapping speaks UPnP IGD, NAT-PMP and PCP with our own small code | The Go code did the same; the crates on offer pull in large trees |
| 7 | One outgoing HTTP(S) client for the program, `wms-net`: hyper's HTTP/1.1 client, tokio-rustls with ring, the system's certificates (platform verifier), the system proxy; no client-side HTTP/2. The updater, notifications, ACME, the module store, metadata fetchers and module egress all use it | Agreed with the core on 2026-12-17. hyper is already linked for the server, so this adds the least; reqwest cost 0.96 MB more. The binary budget is 16 MB with a line per area in RUST-SERVER.md (Budgets) |

## Windows handoff

Work on the owner's Windows machine the same way: clone `rust-server-0.10`, check out a `rust-system/<area>` branch,
`cargo test -p <crate>`. A Windows 11 machine is reachable as `ssh windows-pc` (Rust with MSVC; repos in `D:\WittyDev\Github`, build output in
`D:\WittyDev\cache\cargo-target`). Windows-only parts to verify there: the service mode (SYS-296), securing the service data
folder (SYS-096, 295), Smart App Control (SYS-239), console stop events (SYS-182), the tray icon, and the uninstaller.

<sub>Written 2026-12-16.</sub>
