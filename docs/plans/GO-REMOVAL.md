# Go removal

**No Go is left in the server as of this commit.** The Rust server replaces the Go one, with no compatibility. What
Rust still lacks of what Go did is in [GO-UNMATCHED.md](GO-UNMATCHED.md). This page keeps the rules, the inventory of
what the Go server gave, and the checks still [required before 0.10.0](#required-before-0100).

## The rules

1. **No Go comes back.** The `go-left` check (`scripts/rust/go-left.py`) fails a pull request that adds a `.go` file,
   and the ceiling in `scripts/rust/go-left.json` is 0.
2. **Nothing is released early.** It also fails any release or alpha tag of 0.10.0 or later while a row of
   [Required before 0.10.0](#required-before-0100) is open.
3. **What is missing is built in Rust**, from [GO-UNMATCHED.md](GO-UNMATCHED.md) and the parity pages. Git history has
   the Go.

## The inventory

Parity must not depend on rows written by hand alone. [GO-INVENTORY.json](GO-INVENTORY.json) lists everything the Go
server exposed, read from its code before it was removed:

- every HTTP route;
- every settings key;
- every database table and column;
- every command-line flag and environment variable;
- every module host API call;
- every background job;
- every live-event message.

It can't be made again, so it is kept as it is.

`scripts/rust/go-removal.py` asks of each entry one question: **is the ability still there?** The owner's words: "you
can make things better than what Go did, just make sure the feature is there." Rust is a new chapter. The ledger never
asks anyone to rebuild a Go design to tick a box: a route, key, table or flow may be merged, renamed, redesigned or
replaced by a server-drawn page. Each entry ends up in one of five states:

- **Covered:** the owner names the Rust feature that gives the same ability or better, plus the test that proves it.
  A short note says how it differs, when it does.
- **Same:** Rust has the same route, key or name. Routes are compared without `/api` or `/api/v2`, with every
  parameter alike, and are checked against what Rust's contract and code expose.
- **Planned:** being built. Either Rust's contract has it but doesn't answer it yet (`x-witty-status: planned`), or
  its owner wrote a plan naming the parity row, todo or partial, that builds it. It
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

`python3 scripts/rust/go-removal.py --unmatched library` lists an owner's.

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

Checks that ran against the Go server and left with it. A row stays `todo` until its check has run and passed; **Covered
by** says what is there to run. **No build of the Rust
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
| GATE-005 | A game started over its stream takes a button press and a keyframe request sent before the hello (`smoke.yml` web; `scripts/smoke/game-stream.mjs`) | library/playback | todo | Written, not run: `scripts/smoke/game-stream.mjs`, run by `scripts/test/docker-games.sh` (`build.yml` docker-games, by hand). Waits for WittyPlay in Rust to play games |
| GATE-006 | Picture and sound of live playback stay right and in step, heard muted (`liveav.yml`; `scripts/test/liveav/`) | library/playback | todo | Nothing yet: the picture and sound rig's broadcasts were a Go program and live TV is WittyTV's module, which CI can't fetch (no repository) |
| GATE-007 | Live TV plays for ten minutes and over a NAS-like link without falling behind (`smoke.yml` livewatch, `nas-rig.yml`; `scripts/smoke/livewatch.sh`, `scripts/test/nas-rig.sh`, `scripts/nasplay/`) | library/playback | todo | Nothing runs: `nas-rig.yml` live is off (TODO there) and `scripts/smoke/livewatch.sh` still asks for Go's channels. Waits for WittyTV |
| GATE-008 | A conversion plays at 2x on one processor and 1 GB inside the container (`build.yml` docker; `scripts/test/nas-playback.sh`) | library/playback | todo | `build.yml` docker: `scripts/test/nas-playback.sh` |
| GATE-009 | Scan speed and peak memory, how long a converted stream takes to start, and allocations and database statements per page (`ci.yml` perf-budget; `scripts/rust/budgets.py` covers start, idle, listening, busy, sign-ins and request time only) | library/playback | todo | `rust.yml` budgets: `scripts/rust/library-budgets.py` (scan speed and peak memory, a conversion's start, page times; first limits, not measured yet). Allocations and database statements per page aren't measured |
| GATE-010 | Programs build and run for Linux amd64 and arm64, Windows, macOS (Intel and Apple) and FreeBSD (`build.yml` linux, windows, macos, freebsd; `rust.yml` test covers only the runners it has) | system | todo | `build.yml` linux, windows, macos, freebsd (amd64 only: Rust ships no FreeBSD arm64 standard library) |
| GATE-011 | Release archives for every platform hold the programs they should, and no modules (`ci.yml` package) | system | todo | `ci.yml` package (Linux, Windows, FreeBSD) and macos |
| GATE-012 | The Linux packages build, and the AppImage, Flatpak and snap run (`build.yml` linux-packages) | system | todo | `build.yml` linux-packages |
| GATE-013 | The container image builds for amd64, arm64 and armv7 and runs (`build.yml` docker) | system | todo | `build.yml` docker |
| GATE-014 | Games play in the container, also on one processor and 1 GB (`build.yml` docker-games; `scripts/test/docker-games.sh`) | system | todo | Written, not run: `build.yml` docker-games (by hand), `scripts/test/docker-games.sh`. Waits for WittyPlay in Rust to play games |
| GATE-015 | The macOS app and .pkg install, the service answers, and uninstall removes it all (`ci.yml` macos) | system | todo | `ci.yml` macos |
| GATE-016 | A Windows installer upgrades a running program and service, keeping its port (`msi-upgrade.yml`; `packaging/windows/test-upgrade.ps1`) | system | todo | `msi-upgrade.yml` |
| GATE-017 | Remote access between two homes, through a relay, behind routers and from a container; a removed device is shut out (`smoke.yml` remote; `scripts/smoke/remote.sh`) | system | todo | `pairing-lab.yml`: relay, NAT and container cases, and the `removed` cases (a device taken off the list is shut out) |
| GATE-018 | Pairing and peer-to-peer connections across many network shapes (`pairing-lab.yml`; `scripts/pairing-lab/`) | system | todo | `pairing-lab.yml` |
| GATE-019 | Every address the server's code contacts is on the privacy list (`internal/legal` checks only Go code) | system | todo | `rust.yml` checks: `scripts/rust/privacy-hosts.py`; also the test `every_host_in_the_code_is_on_the_privacy_list` |
| GATE-020 | Downloads of bundled FFmpeg are pinned, and every installer brings the server and its helpers (`ci.yml` test, `internal/update` packaging test) | system | todo | `ci.yml` executable-bits: `scripts/rust/packaging-check.py` |
| GATE-021 | The remote access guide uses the words the server says (`ci.yml` test, `internal/remote` words test) | system | todo | `ci.yml` words and docs: `scripts/rust/guide-words.py`. It passes |
| GATE-022 | Hours of use with no leak or slowdown (`soak.yml`; `scripts/soak.py`) | integration | todo | `soak.yml`: `scripts/soak.py` |
| GATE-023 | Every first-party module builds and installs against this server, and the tests that use real modules run (`smoke.yml` catalog-all, `ci.yml` with-modules; `scripts/test/clone-modules.sh`) | integration | todo | `e2e.yml` (by hand): builds and installs the modules pinned in `scripts/e2e/modules.json`; `scripts/rust/catalogue-check.py` names any module with no pin, or with no manifest to list it from |
| GATE-024 | Every sentence the server sends people is marked for translation, and the web catalogues are checked against the list (`ci.yml` checks, `scripts/i18n-server`) | core | todo | `rust.yml` checks: `cargo run -p wms-words-scan` (checks unless given `--write`) |
| GATE-025 | The server's built-in list of modules is the published catalogue's (`ci.yml` checks, `scripts/knowncheck`) | core | todo | `ci.yml` catalogue: `scripts/rust/catalogue-check.py` (the list generated from each module's manifest on its `testing` branch); `release.yml` gate: the same with `--published`, which fails until the format 7 catalogue is published. The Rust server has no built-in list of modules, only the catalogue's address |

Replaced already, so not rows:

- Every route documented, and sign-in as documented: the contract is the documentation, and `rust.yml` checks the
  generated code against it (`wms-contract --check`); `crates/wms-http/tests/contract.rs` calls every operation.
- The documents name no other media server: `scripts/docs-check.py`.
- Known vulnerabilities in what the server is built with: `cargo deny` on every pull request (`rust.yml`) and weekly
  (`security.yml`).
- Nothing from a module's repository is built into the server: `deny.toml` allows only WittyModule as a git source.
- `go vet`, `gofmt` and `go mod verify`: `clippy`, `cargo fmt` and `--locked`.

## Where it stands

`python3 scripts/rust/go-removal.py` prints the inventory matched against Rust, by owner.
