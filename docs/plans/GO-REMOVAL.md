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

Checks that ran against the Go server and left with it. None has a replacement for the Rust server yet. **The 0.10.0
release fails while any row here is open:** `scripts/rust/go-left.py --release` reads this table, on a release tag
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

This part is made by `scripts/rust/go-removal.py`, and checked on every pull request that touches Go, the inventory or
the parity pages.

<!-- go-removal -->
**1197 .go files left** in 90 folders, and go.mod and go.sum.

### The inventory, matched against Rust

| Owner | Entries | Covered | Same in Rust | Planned in Rust | Dropped | Unmatched |
|---|---:|---:|---:|---:|---:|---:|
| core | 395 | 19 | 63 | 3 | 45 | 265 |
| library | 291 | 3 | 8 | 9 | 1 | 270 |
| system | 530 | 10 | 159 | 1 | 0 | 360 |
| wittytv | 92 | 92 | 0 | 0 | 0 | 0 |
| sdui | 84 | 71 | 4 | 8 | 0 | 1 |
| discs | 84 | 49 | 0 | 0 | 35 | 0 |
| wittyplay | 1 | 0 | 0 | 0 | 0 | 1 |
| wittyradio | 22 | 22 | 0 | 0 | 0 | 0 |
| **All** | **1499** | **266** | **234** | **21** | **81** | **897** |

By kind: route 474 unmatched of 749, setting 186 unmatched of 245, flag 109 unmatched of 233, env 52 unmatched of 68, hostcall 15 unmatched of 134, job 13 unmatched of 16, event 48 unmatched of 48, capability 0 unmatched of 6.

### Folders

A folder is deleted by its owner in the pull request that finishes its last row, or right after. Rows counts are the parity rows whose Go source is in that folder.

| Folder | Go files | Deleted by | Rows todo | partial | done | dropped | Unmatched entries | Ready |
|---|---:|---|---:|---:|---:|---:|---:|---|
| `internal/server` | 161 | core | 513 | 52 | 155 | 2 | 184 |  |
| `internal/library` | 152 | library | 117 | 6 | 9 | 0 | 13 |  |
| `internal/modules` | 83 | core | 45 | 3 | 2 | 0 | 17 |  |
| `internal/server` | 56 | system | 125 | 24 | 30 | 0 | 171 |  |
| `internal/server` | 54 | library | 225 | 3 | 9 | 1 | 234 |  |
| `cmd/wittymediaserver` | 40 | system | 33 | 17 | 64 | 1 | 94 |  |
| `internal/p2p` | 32 | system | 15 | 0 | 0 | 0 | 0 |  |
| `internal/channels` | 31 | wittytv | 123 | 0 | 0 | 0 | 0 |  |
| `internal/logging` | 31 | core | 2 | 2 | 20 | 0 | 1 |  |
| `internal/ffmpeg` | 29 | library | 32 | 2 | 1 | 0 | 0 |  |
| `internal/hls` | 28 | library | 38 | 0 | 0 | 0 | 0 |  |
| `internal/diagnose` | 26 | system | 0 | 4 | 11 | 0 | 1 |  |
| `internal/libtranscode` | 22 | library | 34 | 0 | 0 | 0 | 21 |  |
| `internal/livetv` | 22 | wittytv | 47 | 1 | 3 | 0 | 0 |  |
| `internal/update` | 19 | system | 3 | 2 | 16 | 0 | 5 |  |
| `internal/sysinfo` | 18 | system | 0 | 0 | 3 | 0 | 0 | **yes** |
| `internal/db` | 17 | core | 4 | 0 | 9 | 0 | 6 |  |
| `internal/server` | 17 | wittytv | 104 | 0 | 2 | 0 | 0 |  |
| `internal/backup` | 16 | system | 0 | 1 | 19 | 0 | 0 |  |
| `internal/uninstall` | 16 | system | 2 | 2 | 10 | 0 | 22 |  |
| `internal/config` | 14 | core | 6 | 0 | 52 | 2 | 46 |  |
| `internal/hostsandbox` | 14 | core | 1 | 0 | 0 | 0 | 0 |  |
| `internal/mediaextras` | 14 | library | 18 | 0 | 0 | 0 | 0 |  |
| `pkg/wittyinfo` | 14 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/remote` | 12 | system | 0 | 2 | 13 | 0 | 0 |  |
| `internal/auth` | 11 | core | 27 | 0 | 7 | 0 | 0 |  |
| `internal/tuner` | 11 | wittytv | 13 | 0 | 0 | 0 | 0 |  |
| `internal/desktop` | 10 | system | 2 | 3 | 4 | 0 | 2 |  |
| `internal/portmap` | 9 | system | 0 | 0 | 5 | 0 | 0 | **yes** |
| `internal/library` | 8 | wittyradio | 9 | 0 | 0 | 0 | 0 |  |
| `internal/separator` | 8 | library | 6 | 0 | 0 | 0 | 0 |  |
| `internal/server` | 8 | sdui | 16 | 2 | 11 | 0 | 1 |  |
| `pkg/wittyconnect` | 8 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/brandart` | 7 | sdui | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/lyrics` | 7 | library | 14 | 0 | 0 | 0 | 0 |  |
| `internal/metafolder` | 7 | library | 8 | 0 | 0 | 0 | 0 |  |
| `internal/playback` | 7 | library | 30 | 0 | 0 | 0 | 0 |  |
| `internal/archive` | 6 | library | 6 | 0 | 0 | 0 | 0 |  |
| `internal/ebook` | 6 | library | 14 | 0 | 0 | 0 | 0 |  |
| `internal/mediatypes` | 6 | library | 5 | 0 | 1 | 0 | 0 |  |
| `internal/appcontrol` | 5 | system | 0 | 0 | 2 | 0 | 0 | **yes** |
| `internal/datahome` | 5 | system | 0 | 0 | 8 | 0 | 0 | **yes** |
| `internal/instance` | 5 | system | 2 | 0 | 5 | 0 | 0 |  |
| `internal/reset` | 5 | system | 0 | 0 | 8 | 0 | 0 | **yes** |
| `internal/search` | 5 | library | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/subtitle` | 5 | library | 5 | 0 | 0 | 0 | 0 |  |
| `internal/syncplay` | 5 | core | 0 | 0 | 13 | 0 | 8 |  |
| `internal/tasks` | 5 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `cmd/wittymediaserver-tray` | 4 | system | 1 | 1 | 16 | 0 | 0 |  |
| `cmd/wittymediaserver-uninstall` | 4 | system | 3 | 1 | 0 | 0 | 0 |  |
| `internal/music` | 4 | library | 9 | 0 | 0 | 0 | 0 |  |
| `internal/notify` | 4 | system | 0 | 3 | 9 | 0 | 0 |  |
| `internal/parental` | 4 | core | 1 | 1 | 7 | 0 | 0 |  |
| `internal/watchxref` | 4 | library | 5 | 0 | 0 | 0 | 0 |  |
| `internal/brandname` | 3 | sdui | 0 | 0 | 6 | 0 | 0 | **yes** |
| `internal/discovery` | 3 | system | 0 | 0 | 5 | 0 | 0 | **yes** |
| `internal/introdetect` | 3 | library | 2 | 0 | 0 | 0 | 0 |  |
| `internal/licenses` | 3 | system | 0 | 0 | 1 | 0 | 0 | **yes** |
| `internal/metrics` | 3 | system | 0 | 0 | 5 | 0 | 0 | **yes** |
| `internal/wittyremote` | 3 | system | 0 | 0 | 6 | 0 | 14 |  |
| `scripts/pairing-lab` | 3 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `cmd/wittyconnect` | 2 | system | 2 | 0 | 0 | 0 | 13 |  |
| `cmd/wittyinfo` | 2 | system | 9 | 0 | 0 | 0 | 37 |  |
| `docs/whatsnew` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/boundaries` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/bufpool` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/docscheck` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/i18n` | 2 | core | 1 | 0 | 0 | 0 | 0 |  |
| `internal/identity` | 2 | core | 0 | 0 | 2 | 0 | 1 |  |
| `internal/layout` | 2 | sdui | 0 | 0 | 2 | 0 | 0 | **yes** |
| `internal/legal` | 2 | system | 0 | 0 | 2 | 0 | 0 | **yes** |
| `internal/midi` | 2 | library | 3 | 0 | 0 | 0 | 0 |  |
| `internal/pace` | 2 | core | 2 | 1 | 5 | 0 | 2 |  |
| `internal/seamcheck` | 2 | core | 0 | 1 | 0 | 0 | 0 |  |
| `internal/server` | 2 | wittyradio | 23 | 0 | 0 | 0 | 0 |  |
| `internal/totp` | 2 | core | 0 | 0 | 1 | 0 | 0 | **yes** |
| `internal/zipsafe` | 2 | core | 0 | 0 | 2 | 0 | 0 | **yes** |
| `pkg/connectsteps` | 2 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `pkg/langtag` | 2 | library | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/knowncheck` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/perf` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/sign` | 2 | system | 1 | 0 | 0 | 0 | 0 |  |
| `scripts/vulncheck` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `go.mod` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `go.sum` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `gomod.go` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/trayicon` | 1 | system | 0 | 0 | 1 | 0 | 0 | **yes** |
| `scripts/corebuilds` | 1 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/i18n-server` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/p2p-netsim` | 1 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/pack` | 1 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/settingsini` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/test` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/testshard` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `themes` | 1 | sdui | 0 | 0 | 0 | 0 | 0 | **yes** |
| `web` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
<!-- /go-removal -->
