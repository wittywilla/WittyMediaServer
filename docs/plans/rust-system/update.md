# Updating and uninstalling (crate `wms-update`)

Rows: SYS-073..084, 086..088, 090..096, 260, 293 and SET-131, 172, 258, 269, 270, 276, 279 (the parity files say which are
`done` and which are `partial`). Not here: What's new (SYS-085, a client row), the uninstaller's dialogs, the tray.

## What was built

| Module | What it does |
|---|---|
| `version` | Versions, `compare`, and `Channel` (alpha sees all, beta sees beta and stable, stable sees stable) |
| `verify` | Ed25519 check of the checksum list (`verify_sums`), `parse_sums`, SHA-256 of files, `sign` for tooling and tests; the built-in release and module keys |
| `release` | GitHub's release list, `latest` (newest above the running one for this system), file names per platform and installer kind, `allowed_url` |
| `fetch` | `Fetcher`: reqwest on rustls, GitHub hosts only (redirects too), size limits, ETag, rate-limit answers |
| `withdrawn` | The signed list of taken-back versions: only forward, kept in a file |
| `extract` | Safe unpacking of `.tar.gz` and zip (also a zip after a program) |
| `apply` | `swap` (with rollback and `.old` files), `record_old`, `cleanup` |
| `layout` | `Kind` (how this copy was installed) and `Package::find` from `package-info.json` |
| `updater` | `Updater`: check (shared, reused, rate-limit respected), status, apply in the background, scheduler `run` |
| `installer` | The installer for kinds the server can't replace: background download, checked, kept; install commands |
| `before_update` | SYS-260: `ModuleHost` trait the module host implements, and the "Before you update" words |
| `post_update` | SET-172 setting names, `needs_post_update`, `setup --post-update` as `setup_command` over `PostUpdateHost` |
| `uninstall` | Plan, groups, steps, report; Unix, Mac and Windows rules; CLI; secure service data; worker |
| `bin/uninstall.rs` | The program `wittymediaserver-uninstall` (same options; terminal questions, no dialogs) |

## Decisions

| Decision | Why |
|---|---|
| reqwest 0.13 with `rustls-no-provider` + `stream`, ring provider installed once by us | The brief named reqwest. The default feature set pulls aws-lc (C build, larger); ring is smaller and already common. Built-in root store comes from the system's verifier, so no certificate bundle is shipped |
| ed25519-dalek 2 (std only) | Smallest way to verify what Go's `crypto/ed25519` signed; same key files, same `.sig` format (base64 of the signature). Brings a second `sha2` (0.10) |
| `tar`, `zip` (flate2 backend only) | Safe extraction needs entry-by-entry control; zip reads a zip that follows a program |
| Test and dev builds only may fetch from this machine (`Fetcher::for_development`, `with_extra_key`, behind `cfg(test)` or the `dev-feed` feature) | SYS-090: release builds never contain the loopback allowance or an extra key |
| Download is streamed to disk and hashed as it comes, not resumable | Go's wasn't resumable; a wrong or short file is deleted |
| Channel follows the running version's pre-release word (`alpha`, anything else pre-release is beta, none is stable); a release marked pre-release on GitHub counts as beta at least | RELEASE-CHANNELS.md; nobody is moved to a less steady channel, and the `nightly` tag is not a version so it is never offered |
| Scheduled check = one task that sleeps until due (2 min, then 12 h) | Idle costs nothing; `run_every` takes the times so tests can use small ones |
| `Updater` takes callbacks (`with_restart`, `with_reporter`) instead of the task registry | wms-core's tasks need a `Core`; the server wires a task from `Progress`. Restart should end the process with `EXIT_RESTART` (75) |
| `config.toml` replaces Go's `wms.json` in the skip list and the uninstaller's data list; `server.db` replaces `wms.db`; no data-location pointer file | RUST-SYSTEM.md decision 1 (no backwards compatibility). A 0.9 data folder (`wms.db`) is therefore not recognised and is reported as left in place |
| A program folder is recognised by `package-info.json` only | Go also accepted `wms.exe`/`wms`; those names are gone |
| Windows registry, services, ACLs and process stopping go through `reg.exe`, `sc.exe`, `icacls.exe`, `netsh.exe`, `msiexec.exe` and PowerShell | The workspace forbids `unsafe`; the Go code used the Win32 API directly. Same effect, but slower and dependent on those tools being present |
| The Windows worker copy is started with PowerShell `Start-Process -Verb RunAs` when administrator rights are needed | Replaces ShellExecute `runas` without unsafe code |
| `uninstall::intercept(args)` handles `uninstall`, `--uninstall`, `-uninstall`, `/uninstall` and `--secure-service-data` | The brief says not to edit `main.rs`; the server calls it first in `main` |
| `--unattended` makes the terminal uninstaller ask nothing (as `--yes`) | The Go flag only hid the final dialog; without dialogs this is its meaning here |
| `ModuleHost` returns plain tuples; this crate does the wording and ordering | The module host does not exist yet; the trait is the smallest thing it must implement |

## Partial or missing

- SYS-085 (What's new card): a client row, not done. `Status` carries the release notes only.
- SET-276: the dialogs on Windows and Mac are a client row; the program works at the terminal.
- SYS-293 / SET-258 / SET-172: the command, its order of work and the setting names are done and tested with a fake host; the real host (modules, database) comes with the modules crate.
- SYS-260: the trait and the words are done and tested; the module host implements `ModuleHost` later.
- SET-131 / SET-279 / SYS-074: `Updater::run(enabled)` takes the setting as a closure and `check_now()` is the "check now" call. The setting itself, and the `POST /api/update/check` route, belong to the server wave.
- No Windows or Linux run of the platform tests yet; see below.

## Wiring

The server program (`crates/wms-server`) reaches the crate like this:

| Where | What |
|---|---|
| `main.rs`, first thing | `wms_update::uninstall::intercept(args)`: `uninstall`, `--uninstall`, `-uninstall`, `/uninstall` and `--secure-service-data` are done before clap reads anything |
| `commands/mod.rs`, `Command::Setup` | `wittymediaserver setup --post-update ...` runs `post_update::setup_command` over the host in `commands/update.rs`; the database is opened only when something needs it |
| `commands/update.rs`, `Updating::prepare` (at serve start) | builds the `Updater` (program folder, protected data, cache, log and config paths), runs `clean_up`, loads `withdrawn.json` from the cache folder |
| `main.rs`, `start` | spawns `Updater::run` (first check after 2 minutes, then every 12 hours); the updater's restart callback asks a `Restarter` with `StopReason::Update`; the server stops in order and the program ends through `wms_instance::restart::relaunch`, which gives exit code 75 under a supervisor and starts the program itself otherwise |

The crate offers no `check` or `apply` command line, so none was invented; those are for the server's routes.

Still open: the `updateCheck` setting is not read (the scheduler is always on) and there is no `POST /api/update/check`
route; the post-update host has no module host, so it never lists modules and `--update` or `--remove` say no such
module is installed; `postUpdateFrom` is read and cleared by `--finish`, but nothing sets it at start yet.
Reqwest's system proxy support is off (not enabled in the workspace features), so a computer that needs a proxy to
reach GitHub will not be able to check. zip is now version 9 (`ZipFile::name()` returns a `Result`).

## Windows handoff

Verify on Windows (`cargo test -p wms-update`):
- `uninstall::secure::tests::a_junction_in_the_folder_is_refused` creates a junction with `mklink /J`.
- Try `wittymediaserver-uninstall.exe --dry-run` on an MSI install: the plan should list the service, shortcuts, the Installed apps entry and firewall rule.
- Real run with `--yes --remove-data` on a throwaway VM: the worker copy in `%TEMP%` should do the removal and `--report` file should survive.
- `wittymediaserver --secure-service-data C:\ProgramData\WittyMediaServer` as administrator: check with `icacls` that only SYSTEM, Administrators and LOCAL SERVICE remain, and that a junction inside is refused.
- Updating: after `apply`, `reg query HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\WittyMediaServer /v DisplayVersion` shows the new version.
