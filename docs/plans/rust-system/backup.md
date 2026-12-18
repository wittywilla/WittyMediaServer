# Backup, restore, reset and repair (`wms-backup`)

Rows: SYS-045..072, SYS-286/287 (zip checks), SET-055, 184, 185, 249, 261, 264, LIB2-151..154.

## What was built

`crates/wms-backup`, rules only, no HTTP.

- `create`, `estimate`, `list`, `prune`, `delete`: a backup is one ZIP (manifest last, README, a hash for every file). The
  database is copied with SQLite's online backup on a read-only connection (the server keeps running), cut down to the
  chosen parts and with sign-ins, tasks and (without a password) secrets removed, then `VACUUM INTO`.
- `inspect`: checks every file's hash, size and kind, then builds a clean database from this program's own migrations and
  copies rows in as data (no triggers, views or virtual tables carried over), then cleans the rows (library folders,
  settings that name programs, markup in names, password hashes). `Inspection::stage` unpacks beside the data and writes a
  request; `apply` (called at the next start, before the database opens) swaps with a journal and rolls back on any failure;
  `ask_undo`, `cancel`, `interrupted`, three safety copies.
- Protected backups: the whole inner ZIP is sealed (ChaCha20-Poly1305 in 1 MiB chunks, key from Argon2id, 3 passes, 64 MiB,
  2 threads); the outer ZIP shows only a README, the sealed payload and a manifest with no file names.
- `zipsafe`: directory size limits read from the end record before anything is allocated, name limits, unsafe names, links,
  ZIP passwords, odd methods, duplicates, size and ratio limits. For reuse by the diagnostics area.
- `schedule`: settings logic, `next_due`, `run_once` (make then prune), `serve` (sleeps until due; no polling).
- `reset`, `repair`: requests, checks, copies, apply at start, `reset --list/--restore/--cancel`, delete a copy; a repair builds
  a new database from what the old one can still read, swaps at start and keeps the old files.
- `commands::Backup` and `commands::Reset` (clap), `start` to call at the server's start.

## Decisions

| Decision | Why |
|---|---|
| ZIP via the `zip` crate, feature `deflate-flate2` only (flate2's default backend) | No zopfli, no AES/bzip2/zstd, no default features. The HTTP layer already links flate2's backend for compressed answers; a second deflate (zlib-rs) cost size for nothing |
| `chacha20poly1305` + the existing `argon2` | Small RustCrypto set, fast without AES hardware (low-end machines); Argon2id costs match 0.9 |
| Whole-archive encryption by chunk, nonce = random prefix + chunk number + last flag | Chunks can't be reordered, dropped or cut off; same design as 0.9 with a different cipher |
| Inner archive streamed through the seal (`ZipWriter::new_stream`) | No plain copy of a protected backup is ever written to disk while making it |
| Restore opens an archive's database only as data | The 0.9 rule: an archive's SQL is never trusted |
| Archive database older than the program's: columns it lacks take their defaults | wms-db has no "build at step N"; rows are copied by column name into a database built at the newest step |
| Archives from 0.9 are refused with a reason | Decision 1: no 0.9 formats |
| Table classification in `TABLE_PARTS` / `NEVER_TABLES`, with a test that fails for an unclassified table | A new table is in no backup until someone chooses: the safe direction |
| Setting names compared with dashes and case removed | The Rust settings are kebab-case; one rule covers every spelling |
| Options are `--delete`, `--yes`, `--list`, `--restore`, `--cancel` (double dash) | clap's convention; the data folder is the program's own `--data` |
| `WITTY_BACKUP_PASSWORD` | Decision 1 |
| Local-time schedule takes the UTC offset as an argument | Reading the local offset is not safe in a multi-threaded program; the caller supplies it |
| A server is "running" when `server.lock` is held | The same lock wms-db takes |
| Repair builds the new database by copying rows into a fresh one (not `VACUUM INTO`) | It still works when the old one is damaged |

## Wiring

- `wittymediaserver backup create|list|inspect|restore|delete|prune|estimate` and `wittymediaserver reset` run before the
  database opens (they need no running server, and refuse when one holds the folder).
- At serve, `wms_backup::start` runs after the folder is claimed and before `Db::open`: an asked-for reset, restore, undo or
  repair is carried out there, and the result is logged.
- The schedule (`schedule::serve`) and the HTTP routes come with the routes wave.

## Partial / not done

- No free-disk-space check before making or restoring (no safe std way; a full disk fails with the OS error and the temporary
  files are removed).
- Theme files are checked as ZIPs (entries, ratio), not against the theme rules (wms-web owns them). Metadata JSON files are
  checked as JSON only, not by the title-fixing parser (it doesn't exist in Rust yet).
- Tables for libraries' items, history, channels and so on do not exist yet; they join `TABLE_PARTS` when they do.
- SET-184, 185, 249 and SYS-061 are logic only; the routes are the next wave.

## Windows handoff

Run `cargo test -p wms-backup` on Windows. Check in particular: replacing `server.db` while another handle was just closed
(the swap waits up to 30 s), the reserved-name and trailing-dot refusals on extraction, the `CrossesDevices` copy path for a
chosen backup folder on another drive, and `commands::server_running` (file lock on `server.lock`).
