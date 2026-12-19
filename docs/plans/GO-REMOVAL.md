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

## Beyond Go

Each parity page ends with a **Beyond Go** section: what the Rust server offers that 0.9 never did, such as folder
watching, BD-J menus in the Rust engine or HTTP/2. These rows are counted beside the parity numbers in
[PARITY.md](PARITY.md).

## Where it stands

This part is made by `scripts/rust/go-removal.py`, and checked on every pull request that touches Go, the inventory or
the parity pages.

<!-- go-removal -->
**1390 .go files left** in 103 folders, and go.mod and go.sum.

### The inventory, matched against Rust

| Owner | Entries | Covered | Same in Rust | Planned in Rust | Dropped | Unmatched |
|---|---:|---:|---:|---:|---:|---:|
| core | 395 | 0 | 56 | 0 | 42 | 297 |
| library | 291 | 0 | 6 | 4 | 0 | 281 |
| system | 530 | 0 | 155 | 0 | 0 | 375 |
| wittytv | 92 | 0 | 0 | 0 | 0 | 92 |
| sdui | 84 | 0 | 0 | 0 | 0 | 84 |
| discs | 84 | 49 | 0 | 0 | 35 | 0 |
| wittyplay | 1 | 0 | 0 | 0 | 0 | 1 |
| wittyradio | 22 | 0 | 0 | 0 | 0 | 22 |
| **All** | **1499** | **49** | **217** | **4** | **77** | **1152** |

By kind: route 669 unmatched of 749, setting 226 unmatched of 245, flag 109 unmatched of 233, env 54 unmatched of 68, hostcall 31 unmatched of 134, job 15 unmatched of 16, event 48 unmatched of 48, capability 0 unmatched of 6.

### Folders

A folder is deleted by its owner in the pull request that finishes its last row, or right after. Rows counts are the parity rows whose Go source is in that folder.

| Folder | Go files | Deleted by | Rows todo | partial | done | dropped | Unmatched entries | Ready |
|---|---:|---|---:|---:|---:|---:|---:|---|
| `internal/server` | 168 | core | 530 | 48 | 63 | 0 | 204 |  |
| `internal/library` | 160 | library | 119 | 7 | 6 | 0 | 14 |  |
| `internal/modules` | 87 | core | 45 | 3 | 2 | 0 | 26 |  |
| `internal/server` | 56 | library | 231 | 3 | 4 | 0 | 244 |  |
| `internal/server` | 56 | system | 125 | 24 | 30 | 0 | 177 |  |
| `pkg/sdui` | 52 | sdui | 86 | 15 | 0 | 0 | 0 |  |
| `internal/server` | 43 | sdui | 114 | 5 | 3 | 0 | 84 |  |
| `cmd/wittymediaserver` | 40 | system | 34 | 17 | 64 | 0 | 95 |  |
| `internal/p2p` | 32 | system | 15 | 0 | 0 | 0 | 0 |  |
| `internal/channels` | 31 | wittytv | 123 | 0 | 0 | 0 | 1 |  |
| `internal/logging` | 31 | core | 2 | 2 | 20 | 0 | 1 |  |
| `internal/ffmpeg` | 30 | library | 32 | 2 | 1 | 0 | 0 |  |
| `internal/diagnose` | 29 | system | 0 | 4 | 11 | 0 | 9 |  |
| `internal/hls` | 28 | library | 38 | 0 | 0 | 0 | 0 |  |
| `internal/libtranscode` | 22 | library | 34 | 0 | 0 | 0 | 21 |  |
| `internal/livetv` | 22 | wittytv | 47 | 1 | 3 | 0 | 3 |  |
| `internal/server` | 19 | wittytv | 106 | 0 | 0 | 0 | 87 |  |
| `internal/update` | 19 | system | 3 | 2 | 16 | 0 | 5 |  |
| `internal/sysinfo` | 18 | system | 0 | 0 | 3 | 0 | 0 | **yes** |
| `internal/db` | 17 | core | 4 | 0 | 9 | 0 | 6 |  |
| `internal/backup` | 16 | system | 0 | 1 | 19 | 0 | 0 |  |
| `internal/brandart` | 16 | sdui | 5 | 0 | 0 | 0 | 0 |  |
| `internal/uninstall` | 16 | system | 2 | 2 | 10 | 0 | 22 |  |
| `internal/themes` | 15 | sdui | 20 | 0 | 0 | 0 | 0 |  |
| `internal/config` | 14 | core | 6 | 0 | 54 | 0 | 48 |  |
| `internal/hostsandbox` | 14 | core | 1 | 0 | 0 | 0 | 1 |  |
| `internal/mediaextras` | 14 | library | 18 | 0 | 0 | 0 | 0 |  |
| `pkg/wittyinfo` | 14 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/remote` | 12 | system | 0 | 2 | 13 | 0 | 0 |  |
| `internal/auth` | 11 | core | 27 | 0 | 7 | 0 | 0 |  |
| `internal/modules` | 11 | discs | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/tuner` | 11 | wittytv | 13 | 0 | 0 | 0 | 0 |  |
| `internal/bdsession` | 10 | discs | 0 | 0 | 12 | 0 | 0 | **yes** |
| `internal/desktop` | 10 | system | 2 | 3 | 4 | 0 | 2 |  |
| `internal/portmap` | 9 | system | 0 | 0 | 5 | 0 | 0 | **yes** |
| `internal/library` | 8 | wittyradio | 9 | 0 | 0 | 0 | 2 |  |
| `internal/separator` | 8 | library | 6 | 0 | 0 | 0 | 0 |  |
| `pkg/wittyconnect` | 8 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/dvdsession` | 7 | discs | 0 | 0 | 16 | 0 | 0 | **yes** |
| `internal/lyrics` | 7 | library | 14 | 0 | 0 | 0 | 0 |  |
| `internal/metafolder` | 7 | library | 8 | 0 | 0 | 0 | 0 |  |
| `internal/playback` | 7 | library | 30 | 0 | 0 | 0 | 0 |  |
| `internal/archive` | 6 | library | 6 | 0 | 0 | 0 | 0 |  |
| `internal/ebook` | 6 | library | 14 | 0 | 0 | 0 | 0 |  |
| `internal/mediatypes` | 6 | library | 5 | 1 | 0 | 0 | 0 |  |
| `internal/server` | 6 | discs | 9 | 0 | 19 | 0 | 0 |  |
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
| `internal/bluray` | 4 | discs | 0 | 0 | 8 | 0 | 0 | **yes** |
| `internal/music` | 4 | library | 9 | 0 | 0 | 0 | 0 |  |
| `internal/notify` | 4 | system | 0 | 3 | 9 | 0 | 0 |  |
| `internal/parental` | 4 | core | 1 | 1 | 7 | 0 | 0 |  |
| `internal/watchxref` | 4 | library | 5 | 0 | 0 | 0 | 0 |  |
| `internal/brandname` | 3 | sdui | 0 | 1 | 5 | 0 | 0 |  |
| `internal/discovery` | 3 | system | 0 | 0 | 5 | 0 | 0 | **yes** |
| `internal/dvd` | 3 | discs | 0 | 0 | 7 | 1 | 0 | **yes** |
| `internal/introdetect` | 3 | library | 2 | 0 | 0 | 0 | 0 |  |
| `internal/licenses` | 3 | system | 0 | 0 | 1 | 0 | 0 | **yes** |
| `internal/metrics` | 3 | system | 0 | 0 | 5 | 0 | 0 | **yes** |
| `internal/sduistore` | 3 | sdui | 11 | 0 | 0 | 0 | 0 |  |
| `internal/seamcheck` | 3 | core | 0 | 1 | 0 | 0 | 0 |  |
| `internal/wittyremote` | 3 | system | 0 | 0 | 6 | 0 | 14 |  |
| `scripts/pairing-lab` | 3 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `cmd/wittyconnect` | 2 | system | 2 | 0 | 0 | 0 | 13 |  |
| `cmd/wittyinfo` | 2 | system | 9 | 0 | 0 | 0 | 37 |  |
| `docs/whatsnew` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/boundaries` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/bufpool` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/cd` | 2 | discs | 0 | 0 | 7 | 0 | 0 | **yes** |
| `internal/disckey` | 2 | discs | 0 | 0 | 1 | 0 | 0 | **yes** |
| `internal/docscheck` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/i18n` | 2 | core | 1 | 0 | 0 | 0 | 0 |  |
| `internal/identity` | 2 | core | 0 | 0 | 2 | 0 | 1 |  |
| `internal/layout` | 2 | sdui | 2 | 0 | 0 | 0 | 0 |  |
| `internal/legal` | 2 | system | 0 | 0 | 2 | 0 | 0 | **yes** |
| `internal/midi` | 2 | library | 3 | 0 | 0 | 0 | 0 |  |
| `internal/pace` | 2 | core | 2 | 1 | 5 | 0 | 2 |  |
| `internal/server` | 2 | wittyradio | 23 | 0 | 0 | 0 | 20 |  |
| `internal/totp` | 2 | core | 0 | 0 | 1 | 0 | 0 | **yes** |
| `internal/zipsafe` | 2 | core | 0 | 0 | 2 | 0 | 0 | **yes** |
| `pkg/connectsteps` | 2 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `pkg/langtag` | 2 | library | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/knowncheck` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/perf` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/sdui-catalog` | 2 | sdui | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/sign` | 2 | system | 1 | 0 | 0 | 0 | 0 |  |
| `scripts/vulncheck` | 2 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `themes` | 2 | sdui | 0 | 0 | 0 | 0 | 0 | **yes** |
| `go.mod` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `go.sum` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `gomod.go` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `internal/cdlookup` | 1 | discs | 0 | 0 | 5 | 0 | 0 | **yes** |
| `internal/trayicon` | 1 | system | 0 | 0 | 1 | 0 | 0 | **yes** |
| `scripts/biosdat` | 1 | wittyplay | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/corebuilds` | 1 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/genicon` | 1 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/i18n-server` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/p2p-netsim` | 1 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/pack` | 1 | system | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/settingsini` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/test` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `scripts/testshard` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
| `web` | 1 | core | 0 | 0 | 0 | 0 | 0 | **yes** |
<!-- /go-removal -->
