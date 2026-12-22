# Feature parity: everything 0.9 does, rebuilt in Rust

The owner's rule for 0.10.0: every feature of the Go WittyMediaServer and its modules is there in Rust, nothing broken
and nothing missing, including every layout option. It may look different; what counts is that it is there. No `.go`
file is left in any repository. Nothing is dropped unless the owner says so.

This page is the index. The rows are on one page per area, listed under "The areas".

## How the rows were made

- **What was read.** The Go server at 3e5efe65, which is in `alpha`: 0.9.5-alpha (62931dd1) differs from it only in a
  test helper and a CLI file. Each module is its repository's `main` branch, read on 2026-12-16.
- **Where to read the Go code.** `origin/alpha`, not the Go files on this branch: those come from `testing`'s older
  base (c4081cd5) and lack what 0.9.5 added, such as drawn channel logos (`internal/channels/madelogo`) and 29 changed
  files in `internal/server`. Read with `git show origin/alpha:<path>`, or a worktree of `origin/alpha`. The Module API 7
  Go work on `testing` (`internal/modules`) is newer than alpha; the Rust host replaces it, by RUST-SERVER.md.
- **Who read it.** Seventeen sweeps, one per area or set of repositories, each listed what a person or another program
  can notice, with every option.
- **The routes.** The four route pages cover the 735 route lines found in the Go code, checked by script.
- **The review.** I read every page's open points, set the owners, and checked every Go source and test against the
  code by script. About 280 references still point at nothing exact: a file name without its folder, a C++ test, a
  web test file. They are kept as the sweeps wrote them, and are fixed as each row is taken.
- **What is not here.** The Rust apps' own parity list is in WittyMediaClient,
  [docs/PARITY.md on rust-rebuild](https://github.com/wittywilla/WittyMediaClient/blob/rust-rebuild/docs/PARITY.md),
  1,085 rows. Its "Desktop (server page)" rows are the web rows here.
- **Layouts.** Everything the Go `pkg/sdui` could describe is checked, entry by entry, in
  [SDUI-SDK-0.10.md, "Layout parity with 0.9"](https://github.com/wittywilla/WittyMediaServer/blob/sdui-sdk-0.10/docs/plans/SDUI-SDK-0.10.md#layout-parity-with-09)
  on the SDUI SDK's branch. The [layouts page](parity/layouts.md) lists what a person sees; that section says how
  witty-screens describes it.

## The columns

| Column | What it holds |
|---|---|
| ID | Kept for good: other plans, issues and commits name a row by it. |
| Feature | What a person or a program notices. |
| Options and variants | Every choice, value, limit and layout it has. |
| Go source | Where 0.9 does it: a path from the server's root, or from a module's repository (named first). |
| Go test | The 0.9 test that proves it, or `none`. |
| Rust owner | `server`, `web` (the server's web app), `client` (the apps), `sdk`, `module <Name>` or `service WittyRelay`. |
| Status | One of the words below. |
| Rust test | The Rust test that proves it. A row is done only when this names a test that passes. |

| Status | Means |
|---|---|
| `todo` | Not in Rust yet. |
| `partial` | Works in Rust and is tested; not every 0.9 option is checked yet. |
| `done` | Every option in the row works in Rust, and the Rust test proves it. |
| `dropped` | Left out with the owner's OK, written in the row with the date. |

## The areas

<!-- parity-counts -->
| Area | Rows | done | partial | todo | dropped | Beyond Go |
|---|---:|---:|---:|---:|---:|---:|
| [HTTP routes, part 1](parity/routes-1.md) | 186 | 65 | 8 | 113 | 0 | 0 |
| [HTTP routes, part 2](parity/routes-2.md) | 184 | 19 | 9 | 156 | 0 | 0 |
| [HTTP routes, part 3](parity/routes-3.md) | 204 | 10 | 2 | 192 | 0 | 0 |
| [HTTP routes, part 4](parity/routes-4.md) | 278 | 46 | 26 | 206 | 0 | 0 |
| [Settings, preferences, flags and environment](parity/settings.md) | 280 | 111 | 30 | 136 | 3 | 0 |
| [Library, background jobs and playing](parity/library.md) | 152 | 13 | 6 | 133 | 0 | 1 (0 done) |
| [Playing, transcoding, notifications and storage](parity/playing.md) | 154 | 26 | 1 | 127 | 0 | 0 |
| [Web app pages](parity/web.md) | 668 | 7 | 31 | 630 | 0 | 0 |
| [TV mode, remote, audio and canvas](parity/tv-mode.md) | 175 | 1 | 0 | 174 | 0 | 0 |
| [Layouts, views and appearance](parity/layouts.md) | 229 | 11 | 39 | 179 | 0 | 0 |
| [System](parity/system.md) | 306 | 181 | 20 | 105 | 0 | 1 (0 done) |
| [Module features built into the server](parity/built-in-modules.md) | 385 | 273 | 28 | 83 | 1 | 0 |
| [WittyPlay](parity/wittyplay.md) | 671 | 265 | 140 | 266 | 0 | 0 |
| [WittyTuner, WittyCouch, WittyCouchHost and WittyRelay](parity/tuner-couch-relay.md) | 240 | 212 | 25 | 3 | 0 | 0 |
| [WittyBluray, WittyDVD, WittyCD, WittyDisc and WittyMediaPlayer](parity/discs-player.md) | 348 | 322 | 25 | 0 | 1 | 1 (0 done) |
| [TypeScript modules and the module SDK](parity/modules-sdk.md) | 584 | 243 | 108 | 233 | 0 | 0 |
| [client-wittytv](parity/client-wittytv.md) | 61 | 41 | 15 | 5 | 0 | 0 |
| **All** | **5,105** | **1,846** | **513** | **2,741** | **5** | **3 (0 done)** |
<!-- /parity-counts -->

The counts above are made by `scripts/rust/parity-counts.py` from the rows themselves, and checked on every pull request
(`.github/workflows/parity-counts.yml`), so they are never written by hand.

## Who takes which rows

| Rust owner | Rows | Taken by |
|---|---|---|
| server | 1,701 | this branch (the Rust server) |
| web | 882 | this branch (the new web app) |
| module WittyPlay | 694 | the module SDK session, then each module's own work |
| module WittyTV | 353 | the same; WittyTV is the TV guide and recordings, built into the server in 0.9, moving to its own module |
| module WittyTuner | 148 | the same |
| client | 130 | the Rust client session (these rows are WittyMediaPlayer's, which the apps replace) |
| module WittyDVD, WittyBluray, WittyCD, WittyDisc | 346 | the module SDK session (WittyDisc's rows keep their DSC IDs) |
| sdk | 103 | the module SDK session |
| the other modules, and WittyRelay | 744 | the module SDK session, then each module's own work |

Each owner fills in Status and Rust test in its own rows, on its own branch, and merges into this page's branch. The
two rows owned by two places say which half is whose.

## Decisions made in the review

These were made overnight under the owner's "decide and keep going"; each can be changed.

- **D1. One owner for each row.** A settings key in both the route and the settings pages belongs to the settings
  page; the route row is about the route.
- **D2. No new modules for music, radio, short videos, karaoke or audio.** The sweeps named WittyMusic and others
  that have no repository. The server keeps them, as in 0.9. Moving one into a module is a later choice and does not
  change parity.
- **D3. WittyTV is a module.** It is the first module to leave the server (the modules plan), so its 357 rows are its
  own.
- **D4. WittyMediaPlayer's rows belong to the apps.** It is the desktop player; the Rust apps replace it, so each of
  its features must be in the apps.
- **D5. Names of products a module works with stay.** Rows name game consoles, a game streaming host and its player,
  and a network tuner make, because the modules work with them and their own READMEs name them. No row names a film,
  show, game title or another media server; a playlist tag named after one was reworded.
- **D6. Placeholders fixed.** "module Discs" became WittyDisc; "WittyBluRay" became WittyBluray; "module
  WittyModule" became `sdk`; WittyRelay is a service, not a module.

## Rows added in review

| ID | Feature | Options and variants | Go source | Go test | Rust owner | Status | Rust test |
|---|---|---|---|---|---|---|---|
| UPG-001 | Upgrading a 0.9 server: the owner's episode view becomes the show page's season list style | `/prefs` `episodeView` default carried into the stock show page's SeasonList `style` | internal/server/api_shows.go:452 | none | server | todo | |
| UPG-002 | Upgrading a 0.9 server: each account's home order and hidden rows become its personal changes to the home page | `/me/ui` `home` `{order, hidden}` carried into the home page's personal changes | internal/server/server.go:293; internal/server/api_auth.go | none | server | todo | |
| UPG-003 | Upgrading a 0.9 server: each account's player and music settings in `/me/ui` become its `witty_screens::Settings` (LAY-229) | Carried over under the same key names, then checked with `validate` and `clamp` | internal/server/api_auth.go:409; web/src/ui/userPrefs.ts | none | server | todo |  |
| UPG-004 | Upgrading a 0.9 server: its name, colours and badge (`brandName` or `serverName`, `brandColouring`, `brandSpans`, `brandMark`) become `serverName`, `nameColouring`, `nameSpans` and `nameMark` | Spans and the badge carried as JSON, then checked; what fails the check falls back to auto and the app's picture | internal/server/api_admin.go:227 | internal/brandname/brandname_test.go | server | todo |  |
| UPG-005 | Upgrading a 0.9 server: the port in `settings.ini` (the data folder's, then the one beside the program) goes in `config.toml` | Only when no config.toml sets `listen`; the old file is left as it was | internal/config | none | server | todo |  |

## No Go left

`scripts/rust/go-left.py` counts the `.go` files in this repository and fails if the count goes up past the ceiling in
`scripts/rust/go-left.json`. It runs on every pull request (`.github/workflows/go-left.yml`). With `--all` it counts
every repository in the list; with `--release` it needs zero. On 2026-12-16 the repositories held 2,335 `.go` files.
The ceiling comes down as Go is deleted, and 0.10.0 ships only at zero.
