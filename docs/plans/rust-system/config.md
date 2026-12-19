# Config, flags, variables and commands (`wms-config`, `wms-server/src/commands`)

Rows: SET-001..076 (server-owned), SET-251..254, 256, 272, SYS-175..180, 291, 298. Status is in
[parity/settings.md](../parity/settings.md) and [parity/system.md](../parity/system.md).

## What was built

- `wms-config`: `Options` (every flag and `WITTY_*` variable, global so they work before and after a command),
  `Config` (everything decided, including the values other areas read: programs, folders, limits, switches, memory
  limit, machine class, `Started` markers), `Environment` (the computer, read once so tests can play any),
  data-folder choice and pointer (`location.rs`), `TrustedProxy`, `init`/`starter` (`config init`), `prompt_password`,
  `puid_mismatch`, and the port helpers (`check_port`, `save_port`) unchanged.
- `wms-server/src/commands/`: every command lives here (`mod.rs` holds the `Command` enum that `help` lists, `config.rs`,
  `account.rs`, `gone.rs`). `main.rs` parses and calls `commands::run`, then serves.
- Precedence everywhere: flag, variable, file, default. Paths in the file are from the file's folder; on the command
  line from where the server started. A program name with no folder (`ffmpeg`) stays a name for the path.

## Decisions

| Decision | Why |
|---|---|
| Config file search: `--config`, then `config.toml` beside the program (portable), the user's, the system's, and last the data folder's | Go's order; the data folder's file is where Settings saved the port in RS2, and it can't name the data folder (refused) |
| The pointer is `data-location.toml` (`WITTY_POINTER_FILE`) | No 0.9 formats; one TOML dialect for everything |
| A switch is `Option<bool>` with `--flag` or `--flag=false`; variables take 1/true/yes/on and 0/false/no/off | A flag can turn a file's `true` off, which 0.9 could not; precedence stays real |
| `--open-browser` default on, `WITTY_NO_BROWSER=1` off, and only with a desktop, no service, tray, container or quiet copy | 0.9 opened it only on desktops |
| Empty value = unset, except an empty `--listen`, which is refused | 0.9 |
| `memory-limit` (`512M`, `2G`, bytes; 0 = none) replaces `GOMEMLIMIT`/`GOGC` | RUST-SYSTEM decision 2; parsed and exposed only |
| `PUID`/`PGID` identity read from `/proc/self` on Linux, `id` elsewhere | `unsafe` is forbidden, so no libc call |
| Hidden password: Unix runs `stty` in a shell whose exit trap puts the terminal back, even on interrupt; Windows uses `rpassword` | No unsafe, no new Unix dependency; `rpassword` only on Windows (tiny: libc/windows-sys already in the lock) |
| Disc commands exit 2 | As 0.9; a misspelt command also exits 2 (clap) |
| Package install detection = program under `/usr` and root | 0.9 asked its layout code, which isn't ported |

## Not wired, for their owners

`setup-from-home` (wms-http `create_first_account`), `remote-access`, `trusted-proxies`, `allow-network-paths`,
`max-connections`, `public-url`, `dev`, `p2p-port`, `memory-limit`, `machine`, programs and folders other than log are
on `Config` but nothing reads them yet. `Started::restarted` lock wait belongs to wms-instance.
Skipped rows: SET-055 (backup), 056 (profiling), 067, 071, 072, 074..076 (other owners or tools).

## Windows handoff

Verify: `cargo test -p wms-config -p wms-server`; `config init` and `config init --portable`; the hidden password prompt
(`rpassword`, `prompt_password`) in cmd and PowerShell, and Ctrl-C leaves the console echoing; `config path` shows
`%APPDATA%` and `%LOCALAPPDATA%` places; the Documents folder under OneDrive.
