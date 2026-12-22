# Go removal

The owner's goal for 0.10.0: **no Go code is left in the server.** They also asked for full feature parity, and for
the server to offer more than the Go code ever could. This page is the ledger for both. It says who deletes each Go
folder, what must be done first, and what is still unmatched.

## The rules

1. **Each owner deletes its own Go.** The table below names the session for every folder. The mapping is in
   `scripts/rust/go-removal.json`, and a file's first matching rule wins.
   - **rust-library:** the library, ffmpeg, HLS and transcoding, and their server routes.
   - **Core:** modules, logging and the base server.
   - **WittyTV:** channels and live TV. `wms-live` stays in the host.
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
   - It fails any release or alpha tag of 0.10.0 or later while Go is left, or a row of
     [Required before 0.10.0](#required-before-0100) is open.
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

## Required before 0.10.0

Checks that ran against the Go server and left with it. None has a replacement for the Rust server yet. **No build of the Rust
server is published while any row here is open, the dated testing and nightly builds that come before 0.10.0-alpha
included:** `scripts/rust/go-left.py --release` reads this table, on a release tag
(`go-left.yml`) and before anything is published (`release.yml`). It doesn't fail pull requests.

A row is closed by setting its status to `done` and naming the job that does the check in **Covered by**, or to
`dropped` with the owner's OK noted there. Rows are not deleted. The test scripts and fixtures the old workflows ran
are still in `scripts/`, `web/scripts/` and `packaging/`, for their owners to point at the Rust server. #1246 points
the packages at the Rust server but adds no job that builds or installs them.

| ID | Check, and what it protected | Owner | Status | Covered by |
|---|---|---|---|---|
| GATE-001 | The web app in a right-to-left language: every page mirrors and nothing overlaps (`ci.yml` rtl; `web/scripts/test-rtl.mjs`) | web | todo |  |
| GATE-002 | The main journeys in a browser against a real server: sign in, play a film and music, watch a demo channel, start a game, settings; connect a device by QR code; karaoke (`smoke.yml` web; `web/scripts/test-connect.mjs`, `test-karaoke.mjs`, `scripts/smoke/`) | web | todo |  |
| GATE-003 | Layout with every first-party module installed, at computer, tablet, phone and TV sizes: nothing under the top bar, no sideways scroll, TV targets large enough (`smoke.yml` layout; `web/scripts/test-layout*.mjs`) | web | todo |  |
| GATE-004 | The module store used in a browser, with a withdrawn and a malformed module (`smoke.yml` store; `scripts/store-e2e/`) | web | todo |  |
| GATE-005 | A game started over its stream takes a button press and a keyframe request sent before the hello (`smoke.yml` web; `scripts/smoke/game-stream.mjs`) | library/playback | todo |  |
| GATE-006 | Picture and sound of live playback stay right and in step, heard muted (`liveav.yml`; `scripts/test/liveav/`) | library/playback | todo |  |
| GATE-007 | Live TV plays for ten minutes and over a NAS-like link without falling behind (`smoke.yml` livewatch, `nas-rig.yml`; `scripts/smoke/livewatch.sh`, `scripts/test/nas-rig.sh`, `scripts/nasplay/`) | library/playback | todo |  |
| GATE-008 | A conversion plays at 2x on one processor and 1 GB inside the container (`build.yml` docker; `scripts/test/nas-playback.sh`) | library/playback | todo |  |
| GATE-009 | Scan speed and peak memory, how long a converted stream takes to start, and allocations and database statements per page (`ci.yml` perf-budget; `scripts/rust/budgets.py` covers start, idle, listening, busy, sign-ins and request time only) | library/playback | todo |  |
| GATE-010 | Programs build and run for Linux amd64 and arm64, Windows, macOS (Intel and Apple) and FreeBSD (`build.yml` linux, windows, macos, freebsd; `rust.yml` test covers only the runners it has) | system | todo |  |
| GATE-011 | Release archives for every platform hold the programs they should, and no modules (`ci.yml` package) | system | todo |  |
| GATE-012 | The Linux packages build, and the AppImage, Flatpak and snap run (`build.yml` linux-packages) | system | todo |  |
| GATE-013 | The container image builds for amd64, arm64 and armv7 and runs (`build.yml` docker) | system | todo |  |
| GATE-014 | Games play in the container, also on one processor and 1 GB (`build.yml` docker-games; `scripts/test/docker-games.sh`) | system | todo |  |
| GATE-015 | The macOS app and .pkg install, the service answers, and uninstall removes it all (`ci.yml` macos) | system | todo |  |
| GATE-016 | A Windows installer upgrades a running program and service, keeping its port (`msi-upgrade.yml`; `packaging/windows/test-upgrade.ps1`) | system | todo |  |
| GATE-017 | Remote access between two homes, through a relay, behind routers and from a container; a removed device is shut out (`smoke.yml` remote; `scripts/smoke/remote.sh`) | system | todo |  |
| GATE-018 | Pairing and peer-to-peer connections across many network shapes (`pairing-lab.yml`; `scripts/pairing-lab/`) | system | todo |  |
| GATE-019 | Every address the server's code contacts is on the privacy list (`internal/legal` checks only Go code) | system | todo |  |
| GATE-020 | Downloads of bundled FFmpeg are pinned, and every installer brings the server and its helpers (`ci.yml` test, `internal/update` packaging test) | system | todo |  |
| GATE-021 | The remote access guide uses the words the server says (`ci.yml` test, `internal/remote` words test) | system | todo |  |
| GATE-022 | Hours of use with no leak or slowdown (`soak.yml`; `scripts/soak.py`) | integration | todo |  |
| GATE-023 | Every first-party module builds and installs against this server, and the tests that use real modules run (`smoke.yml` catalog-all, `ci.yml` with-modules; `scripts/test/clone-modules.sh`) | integration | todo |  |
| GATE-024 | Every sentence the server sends people is marked for translation, and the web catalogues are checked against the list (`ci.yml` checks, `scripts/i18n-server`) | core | todo |  |
| GATE-025 | The server's built-in list of modules is the published catalogue's (`ci.yml` checks, `scripts/knowncheck`) | core | todo |  |

Replaced already, so not rows:

- Every route documented, and sign-in as documented: the contract is the documentation, and `rust.yml` checks the
  generated code against it (`wms-contract --check`); `crates/wms-http/tests/contract.rs` calls every operation.
- The documents name no other media server: `scripts/docs-check.py`.
- Known vulnerabilities in what the server is built with: `cargo deny` on every pull request (`rust.yml`) and weekly
  (`security.yml`).
- Nothing from a module's repository is built into the server: `deny.toml` allows only WittyModule as a git source.
- `go vet`, `gofmt` and `go mod verify`: `clippy`, `cargo fmt` and `--locked`.

## Where it stands

`python3 scripts/rust/go-removal.py` prints the Go files left by folder and the inventory matched against Rust, by
owner. Every pull request shows the owners' table in its `go-left` run. The numbers aren't kept on this page, so
branches don't conflict over them.
