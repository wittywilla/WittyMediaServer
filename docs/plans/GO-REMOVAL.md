# Go removal

The owner's goal for 0.10.0: **no Go code is left in the server.** They also asked for full feature parity, and for
the server to offer more than the Go code ever could. This page is the ledger for both. It says who deletes each Go
folder, what must be done first, and what is still unmatched.

## The rules

1. **Each owner deletes its own Go.** The table below names the session for every folder. The mapping is in
   `scripts/rust/go-removal.json`, and a file's first matching rule wins.
   - **rust-library:** the library, ffmpeg, HLS and transcoding, and their server routes.
   - **Core:** modules, logging and the base server.
   - **WittyTV:** channels and live TV. `live.rs` stays in the host.
   - **rust-system:** `cmd`, p2p, diagnose, update, sysinfo and the system routes.
   - **SDUI:** `pkg/sdui`, looks and themes.
2. **Delete as rows land.** A folder goes in the same pull request that finishes its last parity row, or right after
   it.
   - That needs every row whose Go source is in the folder to be `done` or `dropped`.
   - It also needs no entry of the folder's inventory left unmatched.
   - No dead Go is kept "for reference". Git history has it.
3. **The count only goes down.** The `go-left` check, run on every pull request and push, does three things.
   - It counts Go files by folder and owner in the run's summary.
   - It fails a pull request that adds a `.go` file.
   - It fails any release or alpha tag of 0.10.0 or later while Go is left.
   - Lower the ceiling in `scripts/rust/go-left.json` whenever Go files are deleted.
4. **Last of all:** `go.mod`, `go.sum`, the Go CI jobs and the Go build scripts go after the last folder.
   - Any Go tooling still used, such as code generators and scripts under `scripts/`, gets a Rust or Python port
     first.

## The inventory

Parity must not depend on rows written by hand alone. `scripts/rust/go-inventory.py` pulls everything the Go server
exposes from its code:

- every HTTP route;
- every settings key;
- every database table and column;
- every command-line flag and environment variable;
- every module host API call;
- every background job;
- every live-event message.

It writes them to [GO-INVENTORY.json](GO-INVENTORY.json). That file is made from the last commit with Go in it and is
kept as it is from then on, so the entries stay after their Go is deleted.

`scripts/rust/go-removal.py` asks of each entry one question: **is the ability still there?** The owner's words: "you
can make things better than what Go did, just make sure the feature is there." Rust is a new chapter. The ledger never
asks anyone to rebuild a Go design to tick a box: a route, key, table or flow may be merged, renamed, redesigned or
replaced by a server-drawn page. Each entry ends up in one of five states:

- **Covered:** the owner names the Rust feature that gives the same ability or better, plus the test that proves it.
  A short note says how it differs, when it does.
- **Same:** Rust has the same route, key or name. Routes are compared without `/api` or `/api/v2`, with every
  parameter alike, and are checked against what Rust's contract and code expose.
- **Planned:** being built. Either Rust's contract has it but doesn't answer it yet (`x-witty-status: planned`), or
  its owner wrote a plan naming the parity row, todo or partial, that builds it. The Go that gave it may go, and it
  stays listed (`--planned OWNER`) until a covered-by line replaces the plan.
- **Dropped:** one of two cases.
  - A parity row marked `dropped`, with the owner's OK, names it.
  - It exists only for compatibility, which is set automatically. That covers importers of 0.9 data, database
    migrations, old API aliases, and old client and module support. 0.10.0 keeps no backwards compatibility, so these
    are never counted as gaps.
- **Unmatched:** nothing gives that ability yet, so it would be lost.

Owners write covered, planned and dropped entries in [go-inventory-map.json](go-inventory-map.json):

```json
{
  "route GET /api/sdui/pages/{}": {
    "covered-by": "renderScreen POST /api/v2/screens/{screenId} + crates/wms-http/tests/screens.rs",
    "differs": "one route draws every page for the device; the app asks for none of its parts"
  },
  "route GET /api/diagnose/browse": {"planned": "system: wms-diag's folder picker", "by": "SYS-123"},
  "setting dvdLegacyMenus": "dropped DSC-019",
  "table old_sessions": "compat"
}
```

Some entries are listed for reference only, and never counted as gaps:

- **Database tables and columns:** an owner can check that the data is kept somewhere. They are how Go stored things, not what a person can do.
- **Go's background goroutines and loops** (`bg:`, `loop:`, `periodic:`): what a person sees of them is a named task or a parity row.
- **The operating system's own variables,** such as HOME and PATH.

CI reports the unmatched count per owner in the run's summary. It fails a pull request that deletes Go from a folder that still has unmatched abilities, or rows todo or partial. No Go folder may be deleted while it has any:
`python3 scripts/rust/go-removal.py --unmatched library` lists them.

The end-to-end journeys follow the same chapter: none takes a 0.9.x database, settings file or backup as input. Their
media is made by ffmpeg at run time, and every account is made new.

## Checks that ran on the Go server

Tests of packages, networks and long runs aren't Go files, so nothing above counts them. Each one runs on the Rust
server, or waits for the module it needs. None is deleted without a line here.

| Check | Now |
|---|---|
| Windows installer: install, upgrade, remove, for one person and for everyone | `msi-upgrade.yml`, on GitHub's Windows machines. The copy that ran under Wine and the check of the MSI's tables went: the real install covers both |
| `.deb` and `.rpm` with systemd, and `install.sh` | `build.yml`, full builds: `scripts/test/installers-linux.sh` on Debian and Fedora |
| FreeBSD package | `scripts/test/installers-freebsd.sh`, by hand: it needs a FreeBSD virtual machine |
| Taking over from 0.5.2 | Gone: 0.10.0 upgrades from no Go version |
| Container image, and playing in it on one processor and 1 GB | `build.yml`: `docker-smoke.sh` and `nas-playback.sh` |
| Small NAS rig | `nas-rig.yml`, job `rig` |
| Pairing lab: every kind of home network | `pairing-lab.yml`. The phone is the apps' own connection program |
| Soak | `soak.yml`, by hand |
| Smoke, `remote` | The pairing lab has its networks. `scripts/smoke/remote.sh` goes with the Go server |
| Smoke, `web`: film, music, sign-in, settings | The end-to-end journeys, `e2e.yml` |
| Smoke, `web`: a game and a tuner channel; `docker-games.sh` | Waits for WittyPlay and WittyTuner in Rust |
| Smoke, `livewatch`, and job `live` of `nas-rig.yml` | Waits for WittyTV in Rust: a channel is made by the module |
| Smoke, `layout`, with every module installed | Waits for the modules' own pages in Rust |

## Beyond Go

Each parity page ends with a **Beyond Go** section: what the Rust server offers that 0.9 never did, such as folder
watching, BD-J menus in the Rust engine or HTTP/2. These rows are counted beside the parity numbers in
[PARITY.md](PARITY.md).

## Where it stands

`python3 scripts/rust/go-removal.py` prints the Go files left by folder and the inventory matched against Rust, by
owner. Every pull request shows the owners' table in its `go-left` run. The numbers aren't kept on this page, so
branches don't conflict over them.
