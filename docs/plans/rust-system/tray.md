# Tray app (crate `wittymediaserver-tray`)

## What was built

`crates/wittymediaserver-tray`, with the binary `wittymediaserver-tray`. The window code is behind the `gui` feature, so
`cargo build --workspace` and the server's checks never pull in the tray libraries; everything that decides something is
plain data and is tested without a screen. It is not in `default-members`.

| Module | Holds |
|---|---|
| `menu` | The menu as data: given how the server stands, the rows, labels, enabled flags, tooltip and icon colour |
| `machine` | The state machine: events in, effects out (start, stop with a reason, restart, quit, crash back-off, give-up, outside server, update relaunch, poll cadence) |
| `driver` | Does the effects (threads that block, never loop), the command line (`--no-autostart` and the server's own flags), `Ui` trait |
| `launcher` | Starts the server, writes `stop <reason>` on its input, closes it, waits 8 s, then ends it by force |
| `output` | The server's console log with roll-over at 20 MiB (at most twice that kept), and the last log line for the status |
| `probe` | A tiny std-only HTTP client for `/api/health` and `/api/remote/status` on this computer |
| `instance` | Local reader of `instance.json` and `instance.lock` (see below) |
| `autostart` | Launch agent, desktop entry, Run key: contents, paths, `reg` arguments, and the writing |
| `desktop` | Open address, show folder, open file, headless check, question dialog, folder picker |
| `icon` | The icon drawn in code (colour, grey, macOS template) and a `.ico` writer |
| `stop` | The stop reasons and the line format, plus the server-side reader `read_stop_reason` |
| `app` (`gui`) | `tray-icon` and `winit`; decides nothing |

## Decisions

| Decision | Why |
|---|---|
| `gui` feature, default off | `tray-icon` and `winit` must not weigh on the server's workspace build or CI |
| `tray-icon` with `default-features = false`, `ksni` on Linux | The default Linux backend needs GTK 3 and libappindicator system packages. The `ksni` backend is pure Rust over D-Bus with its own thread: no system packages to build, and no GTK event loop |
| `winit` event loop on Windows and macOS only (accessory policy on macOS, `ControlFlow::Wait`) | `tray-icon` needs a loop on those two; this is the lightest one; it sleeps until an event |
| Linux main thread blocks on a channel | The ksni backend needs no loop; zero idle cost |
| No `rfd`; the system's own tools | Same as 0.9, no toolkit in the binary; `rfd` pulls GTK or an async D-Bus stack |
| Windows dialogs through PowerShell (WinForms form, folder dialog) | The workspace forbids `unsafe`, and the 0.9 task dialog and COM picker need it. Words travel in environment variables, never in the script |
| Windows Run key through `reg.exe` | Same reason; no registry crate |
| macOS launch agent is written, not loaded | 0.9 loaded it, which opened a second copy at once; launchd reads the folder at the next sign-in |
| Poll cadence 2 s starting, 10 s watching a server that stopped answering, 30 s answering, off when stopped; remote access asked at most every 30 s | Brief: no fast polling. The server's end is event-driven (a thread blocks on the child). The server has no event stream yet; when it has, replace the poller |
| Server started with env `WITTY_WATCH_STDIN=1` (and `WITTY_TRAY_RESTART=1` after a crash), not a flag | An unknown flag would stop the server; an unknown variable is harmless until the server reads it |
| `WITTY_NO_BROWSER=1` for "no desktop" | `WMS_*` names are gone |
| Windows headless is `SESSIONNAME=Services` | The 0.9 session-0 check needs a system call (unsafe) |
| Quit says "Quit" (not "(stops the server)") for a server started outside | It does not stop it |
| After 3 failures within 10 s of starting the app gives up and says why in a dialog; a failed spawn gets a dialog at once | SYS-238; 0.9 only showed the config error |
| Attaches when a server already answers or holds `instance.lock` | Same as 0.9 `claim`, without the question dialog |
| The icon is original art (rounded tile and a play mark) drawn at run time | No brand marks; no asset files |
| `gen` renamed `serial` | `gen` is reserved in edition 2024 |

## Local reader to swap

`instance.rs` is a small local reader (`read`, `held`, `first_url`, `Info`) of the 0.9 format (`instance.json`:
`pid`, `version`, `urls`, `instance`, `service`; `instance.lock`). The instance area (`wms-instance`) is being written in
parallel: swap the module for it when it lands. `held` uses `File::try_lock` from std.

## Partial

* SYS-224, SYS-225: the Windows dialogs are PowerShell forms (shape tested, not seen on screen); no Windows task dialog.
* SYS-236: the tray side is done and the server reader is `stop::read_stop_reason`, but the server must call it. The tray
  does not catch SIGTERM or a Windows end-session, so "closed by the desktop" is only said on a normal loop exit; an
  ended tray shows to the server as `tray-gone` (its input closes with no line).
* The update menu item relies on `/api/health` giving `update`, and Remote Access on `/api/remote/status`; the Rust
  server has neither yet. Both rows hide themselves until it answers.
* A server that answers only over TLS is shown as not answering (the probe is plain HTTP on this computer).

## Wiring the server needs

* Accept `WITTY_WATCH_STDIN=1`: read stdin with `wittymediaserver_tray::stop::read_stop_reason` (or a copy), log the
  reason, and stop when stdin closes. Exit code 3 when another server has the data folder, 75 to be started again after
  an update (the tray treats both as in 0.9).
* Write `instance.lock` / `instance.json` as 0.9 did (until `wms-instance` lands).

## CI

Linux needs no system packages (ksni). Add a job that runs `cargo clippy -p wittymediaserver-tray --features gui
--all-targets` on the three systems; the GUI is compile-only there.

## Windows handoff

On Windows: `cargo test -p wittymediaserver-tray` and `cargo build -p wittymediaserver-tray --features gui`. By hand: run
the app, see the icon, each menu row, Start at login (checks `HKCU\...\Run\WittyMediaServer`), the PowerShell question
and folder dialogs, Stop/Restart/Quit with the server stopping and the log showing `stop tray-quit`.
