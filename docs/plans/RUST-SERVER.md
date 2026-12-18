# The Rust server

The design of WittyMediaServer for 0.10.0-alpha: a new server in Rust that replaces the Go one. For the owner, and for every session working on the server, the module SDK, the SDUI SDK or the client.

**The brief (owner, 2026-12-15):** "Everything needs to be rewritten in rust for the 0.10.x releases. Nothing left in GO even modules." And: "Change things DRASTICALLY if you need to… rebuild stuff to be better."

**The rules it follows:** no backwards compatibility, no code in the server that only one module uses, encrypted media is always refused, and everything runs smoothly on low-end hardware ([roadmap](ROADMAP.md#standing-rules-for-010x)).

**Status:** a design, with its first step (RS0) built on the branch `rust-server-0.10`. Budgets and speeds for later steps are aims, not measurements. Library versions were checked on 2026-12-15.

- [In short](#in-short)
- [What the server is, and isn't](#what-the-server-is-and-isnt)
- [Where the code lives](#where-the-code-lives)
- [The stack](#the-stack)
- [The API](#the-api)
- [Data](#data)
- [Media: scanning, probing and playing](#media-scanning-probing-and-playing)
- [The module host](#the-module-host)
- [Security](#security)
- [Away from home](#away-from-home)
- [Low-end hardware: the budgets](#low-end-hardware-the-budgets)
- [Testing](#testing)
- [The web app and the client](#the-web-app-and-the-client)
- [Packaging](#packaging)
- [Moving from a 0.9 server](#moving-from-a-09-server)
- [Compared with mature media servers](#compared-with-mature-media-servers)
- [Build order inside stage 1](#build-order-inside-stage-1)
- [Risks](#risks)
- [Decisions for the owner](#decisions-for-the-owner)
- [Windows handoff](#windows-handoff)

---

## Resume here (core session, 2026-12-17)

**In flight:** RS5a, the module host, is draft #1129 on branch `rs5a-modules` (worktree
`/Volumes/WittyDev/Github/rust-rs5a`, pushed at a9836675, tests pass). It is pinned to WittyModule `sdk/witty-0.10` at
cd83313, and waits on the SDK's size commit from branch `sdk/size`: jsonschema out of hosts, and only the tokio and
axum features each crate uses. Then move the pin, measure against the 16 MB budget, and mark it ready.

**Next three:**
1. Merge #1129 once it fits; tell rust-discs that module routes are mounted, so they can test the disc player end to end.
2. RS5b, the Host API for items through a `Viewer`, including `items.setPlayRoute` with the rules in the RS5 table.
   It needs #1117 (library) merged, and the library to record which module identified each item.
3. The limits dialog's missing parts (WEB-261: other kinds' ages, always and never titles, collections), the
   activity log (RT4-147), a child asking for extra time (RT2-098), and `GET`/`PUT /me/limits` (SET-227).

**Status (2026-12-18):** #1117 (library and playing core) is merged; core fixed its last Windows test failures, and
the base got #1116's deny.toml change (23c484e4). #1126 (child shim in `main`) is merged too.
#1129 (module host, 6a70f084) is pinned at SDK aaad5d9 (zip 9.9.0, no advisories) with lto "fat". Only the size
budget fails: Linux musl 16.20 MB against 16 (it was 17.03 on thin), and the base now holds the library too. Don't
raise the budget: the goal is back toward 12 MB. Find what makes the Linux musl build about 4 MB bigger than macOS.
Ruled out (2026-12-18): the SDK's own crates (no Linux-only parts linked), aws-lc (not in the tree; wms-net will use
ring), and any musl-only allocator (none). Not yet done: `cargo bloat --release --crates --target
x86_64-unknown-linux-musl -p wms-server` in Linux CI or under WSL on windows-pc; this Mac has no musl target. Part of
the gap is likely the comparison itself: the Mac figure is arm64 (denser code, compact unwind tables), while CI's is
x86_64 ELF with full `.eh_frame` and a static libc. So compare section sizes (`size -A`) too. Then merge.
The SDK head past aaad5d9 (998c9b5 on) needs Rust 1.96: move rust-toolchain.toml and CI to 1.96 when the pin moves on.

**Also owed (SDK sdk/witty-0.10, from SDUI):** when RS5c and RS5f are built, support two SDK forms.
- **Settings rows (2999231):** `colour` and `folder` rows, both validated by `check_setting`. Folder rows appear only on
  admin pages and use the server's folder browser. `scope: "device"` settings are never stored by the server: refuse them
  on write, and leave them out of reads.
- **Whole-page module presets (7c16b38):** `kind: "page"` with `pageKinds`, served with the other module views.

Move the SDK pin to a commit that has both.

**Order after #1129 (2026-12-18, the coordinator):** the web app becomes one app (web/src/app with the SDUI 9
renderer); the Go shell (web/dist, /api/v1/sdui) is deleted. So RS5 starts with `POST /api/v2/screens/{id}`
(renderScreen) and `POST /api/v2/menu` (renderMenu), both stubs today, which draw module screens and menus through
the host. Then the pages the web session's smoke steps need, in the order it sends: film, music, live TV, games,
health, backup, connect, touch. Then RS5b–f below.
- **renderScreen and renderMenu details (agreed with the web session):** the whole screen is sent with an ETag;
  If-None-Match gets 304, and events say when to refetch (no diff route). `POST /screens/{id}/sections/{s}/items?cursor=`
  pages a section. `GET /looks` lists the looks for the picker. ScreenRequest gains `size` (compact, medium,
  expanded or large, which the client works out from its window) and, for admins, `preview` (a draft's token, for
  the layout editor). The device's chosen layout comes from the session's device, not the request.
- **Done means (the coordinator, 2026-12-18):** the RS5 PR with renderScreen and renderMenu also sets
  `__SERVER_SCREENS__` to true (`define` in web/vite.app.config.ts) and deletes the app's fallbacks in the same
  change: `Home` in web/src/app/Frame.tsx, ScreenRoute's `fallback` prop, the constant's check in
  web/src/app/screens/ScreenRoute.tsx and its declaration in web/src/globals.d.ts. There's no `features` flag in
  ServerInfo: the web app ships inside the server. The same PR adds `Change::SessionEnded { session }` (sign-out,
  switch, expiry, revoke; sent to no viewer), so playback ids die with their session.
- **Where screens come from (`wms-screens`, built first in RS5):** areas implement `ScreenSource` (`prefixes`,
  `who`, `screen`, `section`, `command`, with boxed futures so it's dyn-compatible) and register it on App.
  renderScreen picks a source by the id's longest prefix and checks `who` before calling it. `Ask` carries the
  Viewer, the size class and `upload(&params)`, which takes the single-use upload bound to that screen and action.
  The SDUI 9 types come from WittyModule's witty-screens. rust-system's ids: admin/settings/<section>,
  admin/backup, admin/logs, admin/health, admin/update, admin/connect, admin/notifications.
- **Section paging:** `POST /screens/{id}/sections/{s}/items`. With no cursor it answers the whole section, which an
  Answer's `refresh: [sectionIds]` relies on. For Tables it takes `?sort=<key>&dir=asc|desc`, and a key that isn't
  one of the table's declared sortable columns gets 422.
- **Uploads (admin screens: backup restore, theme import; design in the shared notes' sdui9-admin-design.md):**
  `POST /api/v2/uploads?action=<screen>/<action>`, signed in only. The body is the file's raw bytes with its own
  Content-Type, using the generator's raw-body support (WittyModule#52), and is streamed to a temp file, never held
  in memory. The cap is the named action's declared `maxMb`, looked up by the server (no client number is
  trusted), and anything over it gets 413. The answer is `{upload: id}`, and the app then runs the command with
  `params.upload = id`, so commands stay JSON. An id is single-use, belongs to whoever uploaded it, and is bound to the action it was uploaded for (any other command gets 409); the file is
  deleted once used, or after an hour.
- **Features:** `GET /api/v2/server` lists `features`, including those that enabled modules declare, written as
  `<module>.<feature>`. The web app asks only for WittyTV's `tv-sets`.

**Decided 2026-12-18 with the library, SDK and SDUI sessions:**
- Calling a feature contract a module provides (RS5b): `modules.providers(feature)` in preference order, then
  `provider.call(op, &Value, for_person).await`, through the same consent, grants and person scoping as module routes.
- startPlayback answers an item's `play_route` (as `route`) instead of a plan when it has one.
- One registry owns every stream: the library's `Playbacks`. The Host API's transcode (RS5e) goes through a
  `HostMedia` trait in wms-modules (start_disc, start_live, start_file, stop), which wms-http wires to Playbacks.
  Live channels are `kind: live`.
- Next core PR: `LibraryKind::Recordings`, `Change::SessionEnded { session }`, `Change::Written { path }` (a
  transcode that wrote into a folder ended; for no viewer), `DELETE /sessions` (endOtherSessions).
  `Core::session_alive` stays as the on-access check.
- The module call context carries `device {kind, platform}` from the app session's client info; it's left out for
  jobs and events (RS5b).
- The `libraries` capability and findLibrary (`GET /v1/libraries/{name}`): system locations only, granted names
  only, never started without an administrator's grant when it's optIn (RS5d).
- Module settings GET answers `{page, values, set}`. Secrets are never sent; `set` lists the secret keys that have
  a value, and a screen's secret controls get `hasValue` from it.

**Commands (runCommand, `POST /commands/{op}`):** a form's field errors come back as `Answer.errors {name: message}`
in a 200, for server and module ops alike. There's no 422 with field errors, so fix runCommand's description when RS5
regenerates. A module op `<module>:<op>` goes to the module's `uiCommand` (`POST /v1/ui/commands/{command}`,
prefix stripped) and its Answer is forwarded as is. A module's 404 stays 404; 501 is only for a declared server op
that isn't built yet.

**Release signing (Go removal):** `scripts/sign` (Go, PEM, secret WMS_SIGNING_KEY) moves to Rust and the SDK's
one-line key format, using the SDK's signing code (no second implementation). It switches together with
`witty catalog sign`. Once it's ready, the owner converts both secrets once with the SDK's
`scripts/convert-witty-keys.sh`. Its callers are release.yml, build-release.sh and publish-all.sh.

**Module host additions from the SDK (RS5b and RS5e):** routes marked `x-witty-auth: "host"` are never mounted
under /api/v2/modules/<id>/ and are reached only in-process. `modules.read_feature(feature, route, for_person)` is
an AsyncRead of a provider's route; dropping it ends the request. The transcode source `{feature: {name, route}}`
needs the feature in `uses` (403 otherwise; 404 when nothing provides it). Item pictures are
`{poster?, backdrop?, logo?, thumbnail?}`, using the client API's picture ids.

**Module paths the SDK names (2026-12-18):** `GET /api/v2/extensions` and `POST /api/v2/extensions/run`
`{module, id, item?, at?}` (RS5f); `GET /api/v2/features` (who provides and uses which feature); module images and
files at `/api/v2/modules/{id}/files/{path}`. The server owns `files/` and `settings/` under a module, and the
manifest schema refuses module routes there. Transcodes handed to modules use `/api/v2/playbacks/{session}/index.m3u8`,
and stills `/api/v2/stills/{id}.jpg` (RS5e).

**Ending a person's other sessions:** `DELETE /api/v2/sessions` (endOtherSessions), in the next core PR; it sends `Change::SessionEnded` for each.

**Module setup steps (RS5c, with module settings):** `GET /api/v2/setup/module-steps` lists the enabled modules'
setup steps and where each stands. `POST /api/v2/setup/module-steps/skip` and `/done`, with `{module, step}`, record
a step as put off or done (the catalogue's `setup.skip` and `setup.done` commands; WittyTuner's wizard Finish).
Administrators only; an unknown module or step gets 422.

**Owed to the client (2026-12-18, the coordinator's decisions):**
- **Folder browser:** `GET /api/v2/fs?path=`, admin only. Places with no path; canonical paths, folders first, names
  only. Being built on `core/fs-browser`.
- **Module settings pages (RS5c):** `GET /api/v2/modules/{module}/settings/{page}` returns `{page, values}`, with
  server-scope values plus the caller's profile-scope ones, and never secrets (reported only as set or unset) or
  device-scope values. `PUT` takes `{scope: server|profile, values}`: every value passes `check_setting`; 422 names a
  bad or unknown key or scope "device"; 403 for scope "server" from a non-admin; all or nothing; 204.
- **Module page presets (RS5f):** a module's `kind: "page"` presets, with their pageKinds, are listed beside the stock
  ones.
- **Module files (RS5f):** `GET /api/v2/modules/{module}/files/{path}` serves only what witty.json declares
  (`extends.*` files and declared asset folders), with relative paths only (no `..`, nothing absolute, no symlinks
  out). Content type by extension (.wgsl and .glsl text/plain). ETag = module version + file hash; immutable
  caching with `?v=<version>`. Signed-in people only, enabled modules only.
- **Playback response:** gains `kind` (music, film, episode, clip, recording, live or other, from the item's type)
  and `hasVideo` (from the probed streams). The client shows the visualizer when there's no video.

**Also owed, from the SDK (2026-12-18):**
- **RS5e, transcode:** reset the audio encoder's clock at each playout entry, so an entry's audio starts with its
  video (WittyTV #1102). Use `aresample=async=1:first_pts=0` per entry, or fresh priming. The SDK's transcode
  description promises it, and only the server encodes, so test it on a two-entry playout. Also `PATCH
  /v1/transcode/{session} {maxHeight?, maxKbps?}`: applied at a segment boundary, on one timeline. And drawn playout
  slates.
- **RS5b/RS5c:** `POST /v1/ratings/allowed` and `GET /v1/server`. Feature events are delivered as `<feature>.<type>`.
  `x-witty-capability` may name alternatives with `|`.
- **From sdk/recordings:** wakes, activities, folder space, append, and disc titles.

**Open PRs into rust-server-0.10 (2026-12-17):**

| PR | What | State |
|---|---|---|
| #1117 | Library and playing core (library session) | draft, conflicts with the base; #1126, the child_shim line, follows it |
| #1129 | RS5a, the module host (core) | draft, waits on the SDK's size commit |
| #1111, #1116, #1121, #1122, #1127 | Tray, instance, remote access, backup, updates (system session) | CI running; merge when green |
| #1118 | Notifications (system) | fails cargo-deny on webpki-roots until it moves to `wms-net` |
| #1128 | Logging, doctor, hardware (system) | one failure, CI running |
| #1113 | Windows service mode | five failures; ask the system session |

**Decided today:** the program size budget is 16 MB, with a table of what each area adds (Budgets), and one
outgoing HTTPS client, `wms-net` (hyper and tokio-rustls, ring, the system's certificates and proxy, no HTTP/2).
No `panic = "abort"`. Read Go code from `origin/alpha` (PARITY.md).

## In short

| Area | Choice |
|---|---|
| Shape | One program, plus FFmpeg and module processes, which always run as separate, sandboxed processes |
| Home | This repository: a Cargo workspace at the top level, on the branch `rust-server-0.10` |
| Runtime and HTTP | Tokio, hyper 1 and axum |
| Contract | OpenAPI 3.1, written by hand. The server's routes, the Rust client and the TypeScript client are all generated from it |
| Database | SQLite through rusqlite, built in. One writer, several readers, numbered migrations |
| Media | FFmpeg and ffprobe as child processes, never linked in. Rust reads common file headers itself, to scan faster |
| Modules | The supervisor and sandbox are crates shared with the SDK's standalone host |
| TLS | rustls |
| Away from home | iroh (QUIC, hole punching, relays). **The owner's decision** |
| Data from 0.9 | A clean start, with an optional one-time import. **The owner's decision** |

## What the server is, and isn't

In 0.10.0-alpha, all module code leaves the server. What's left is the host:

| The server does | It doesn't |
|---|---|
| Accounts, profiles, parental limits, sign-in and pairing | Live TV, channels or recording (WittyTV) |
| Libraries, scanning, metadata, artwork, search | Disc menus, disc pages or disc playback (the disc modules) |
| Playing video and audio: direct play, remuxing, transcoding, HLS, subtitles | Games, books, photos, podcasts or shorts (their modules) |
| The encryption guards | Any way for a module to get around them |
| The module host: supervisor, sandbox, permissions, registry, store, signatures | Any module id in its own code |
| Building each person's SDUI documents, and serving the web app | Laying out or drawing them |
| Remote access, backup, logging, tasks, updates | |

The Go server's non-test code is about 225,000 lines in `internal/`, 60,000 of them in `internal/server` alone, where the HTTP handlers hold much of the logic. The new server keeps the lessons and the tests' intent, but not that structure.

## Where the code lives

**Proposed, and used for RS0: this repository, at its top level.** The Go code is deleted from the same branch when the Rust server takes over, so nothing has to move later.

Why not a new repository: the web app, packaging, docs, FFmpeg builds, issues and release workflow are all here and all stay. A second repository would mean moving them, or keeping two in step.

```
Cargo.toml                the workspace
api/client/               the client API, OpenAPI 3.1, one YAML file per area (the source of truth)
crates/
  wms-contract            joins the YAML files and generates the code below, with WittyModule's witty-gen
  witty-client-api        generated types and typed client; WittyMediaClient uses it
  wms-api                 generated server traits and router, and their small runtime
  wms-config              flags, environment and config.toml
  wms-log                 logging
  wms-db                  SQLite: connections, migrations
  wms-core                the rules: accounts, limits, pairing, settings, tasks, live events… No HTTP in here
  wms-web                 the built web app (web/dist-app), as part of the program
  wms-http                the HTTP server: sign-in checks, limits, headers, the web app's pages
  wms-server              the program
web/                      the web app (TypeScript). The old app, and beside it the new one (web/src/app), on this server
```

Later steps add `wms-media` (FFmpeg and probing), `wms-scan`, `wms-play` (HLS and transcoding), `wms-guard` (encryption guards), `wms-metadata`, `wms-modules`, `wms-remote`, `wms-backup`, `wms-update` and a crate for the tray app.

Names: `witty-*` crates are for use outside the server, and `wms-*` crates are the server's own.

**Which way crates depend on each other:** `wms-server` → `wms-http` → `wms-core` → `wms-db`. A crate that holds rules never sees HTTP, and one that serves HTTP never writes SQL. `unsafe` is forbidden in every crate except the few that call the operating system, which say so and are reviewed on their own.

## The stack

| Part | Choice | Why | What else was weighed |
|---|---|---|---|
| Async runtime | **Tokio** 1 | Everything else here is built on it, and it covers all our platforms | smol: smaller, but it would need adapters for nearly every library. Thread per core runtimes: aimed at big servers, and weak on Windows |
| HTTP | **axum** 0.8 on **hyper** 1 | A thin layer over hyper. HTTP/1.1, HTTP/2, WebSocket and streaming. Its router is plain data, which suits generated code | actix-web: fast, but with a runtime model of its own. Poem and similar write the OpenAPI from code, the wrong way round for us. hyper alone: we'd rewrite the router |
| Database | **SQLite**, with **rusqlite** 0.44 and SQLite built in | Nothing to set up, one file to back up, proven for this job on 0.9. Gives us FTS5 search and the online backup API | sqlx: async on top of a library that isn't, and its checked queries need a database at build time. An ORM: hides the queries we have to tune. Newer SQLite rewrites in Rust: not mature enough for people's data. PostgreSQL: a second server for a home to run |
| TLS | **rustls** | Memory-safe, the same on every platform, no system OpenSSL | OpenSSL: a C dependency to ship and patch. The system's TLS: three behaviours to test |
| FFmpeg | **A child process** | See [Media](#media-scanning-probing-and-playing) | Linking libav*: a hostile file or a graphics driver crash would take the server down, and couldn't be sandboxed |
| Passwords | **Argon2id** (19 MiB, 2 passes), at most two at once | Current guidance. The limit keeps sign-ins from using up a small machine's memory | bcrypt: what 0.9 uses. Weaker against graphics cards |
| Logging | **tracing**, as JSON lines and readable text | Structured, and follows a request across tasks | log: no structure |
| Config | **clap**, and one **TOML** file | One file instead of `wms.json` and `settings.ini`. TOML takes comments | JSON: no comments. YAML: surprises people |
| Outgoing HTTP | **reqwest** on rustls, behind our own connector | The connector checks every address as it connects, so a feed can't point the server at the home network | |
| Images | The **image** crate and a fast resizer | Decoding strangers' pictures is memory-safe | libvips: faster, but more C code reading untrusted files |
| Tray icon | **tray-icon** | All three desktops, no toolkit | |

Each choice is weighed against small machines in [What this says about the stack](#what-this-says-about-the-stack).

## The API

### The contract comes first

`api/client/*.yaml` is written by hand and reviewed like code. From it, `cargo run -p wms-contract` generates the following, using `witty-gen`, the generator of the module SDK:

| Output | For |
|---|---|
| Rust types, with validation | Server and client |
| One server trait for each area, and the router | The server. **An operation in the contract that the server doesn't implement doesn't compile** |
| The table of operations: who may call each, and its limits | The sign-in checks and the tests |
| A typed Rust client, over any transport | WittyMediaClient, over HTTPS or peer to peer |
| A typed TypeScript client, `web/src/app/api/client.generated.ts` (RS2) | The web app |

In 0.9 it was the other way round: `openapi.json` was made from the Go code, and tests kept 596 paths in step.

Generated code is checked in, so a contract change shows its effect in review. A test fails if it's out of date.

### The rules of the contract

- **Base path: `/api/v2`.** It's a new contract, and an app made for 0.9 must not mistake it for the old one. v1 isn't served.
- **Every operation says who may call it** (`x-witty-auth`: `public`, `user`, `adult` or `admin`). The generated router checks that before the handler runs, so a handler can't forget.
- **Planned operations are in the contract from the start**, marked `x-witty-status: planned`. They answer 501 until they're built, so the client and web sessions can work against their shapes.
- **Errors are RFC 9457 `application/problem+json`** with a stable `code`, plain words fit to show in `detail`, and `fix` where there's something to do. The module APIs use the same shape.
- **What a person may not see doesn't exist:** the answer is 404, never 403.
- **Long lists are paged by cursor**, not by offset, so adding a title during a scan doesn't repeat or skip rows.
- **Times** are RFC 3339 strings, **durations** are milliseconds as integers, and **ids** are strings apps pass back unchanged.
- **Keep what worked.** 0.9's routes were shaped by real apps. A shape changes when there's a reason, not for its own sake.

### Live updates

A signed-in device can listen to a stream of server-sent events. It replaces polling. An event says what to ask for again, and carries no more than its listener could ask for: a child isn't told about a library it can't open, and only administrators hear about tasks.

- **Coming back:** each event has an id. A device that reconnects with the last one gets what it missed. If that was too long ago, or the server has restarted, it gets `resync`: ask for everything again. A new stream starts with that too, so an app needs only one rule.
- **Losing access:** when a session ends, or an account's limits change, its open streams find out at once.
- **Cost:** a session may hold eight streams, one for each browser tab. A slow device can fall 64 events behind before it has to resync, so it never makes the server keep more.

Library changes, settings, accounts and tasks are there now. Notifications and remote control follow with their features. WebSocket is used only where both sides stream, such as watch parties.

### The module APIs

The Host API and the Module API belong to the module SDK ([MODULE-SYSTEM-0.10.md](https://github.com/wittywilla/WittyMediaServer/blob/module-system-0.10/docs/plans/MODULE-SYSTEM-0.10.md)), and SDUI's schema to WittyScreens, the SDUI SDK. The server implements them from the SDKs' crates. It keeps no copy of either.

## Data

**One SQLite file, `server.db`, in the data folder.** Each module has its own storage, which the server's database never holds.

- **One writer, several readers.** Writes go through one connection, in order, each in a transaction. Reads run alongside on a small pool of their own. A write can't fail because another is in progress, which 0.9 had to work around.
- **SQL is written by hand**, in `wms-db` and `wms-core` only. Tables are `STRICT`, with foreign keys on.
- **Migrations** are numbered SQL files built into the program. Each runs in one transaction and its checksum is recorded. The server refuses a database that is newer than itself, or whose history doesn't match.
- **Before any migration** of an existing database, the server makes a copy with SQLite's backup API.
- **The file is marked as ours** (SQLite's `application_id`). The server refuses any other database, and refuses a folder holding a 0.9 server's `wms.db`, saying why.
- **One server per folder**, held by a file lock.
- **Permissions:** only the server's account can read the folder (on Windows, through the folder's own permissions).

**Settings.** What the server must know before it opens the database is in `config.toml`, flags or the environment. Everything else is in the database. The port can be in either, and the config file wins, so `settings.ini` goes.

**Limits** belong to an account, and every request gets them with its `Viewer`. Age ratings, libraries and genres are there now, with 0.9's safe start for children (7 and under, nothing unrated, music up to 16). Ages and genres have nothing to act on until titles arrive in RS3. A limit that the server can't read is an error, never "no limits". **The server takes no limit that it doesn't enforce:** screen time, switches for single features, and exceptions for single titles each come with the thing they limit.

**Who looks after whom** is as in 0.9: administrators look after everyone, and adults look after kids' accounts unless the settings say otherwise or they have limits themselves.

**Tasks** run one of a kind at a time, report how far they are, and can be stopped at safe places. The last 200 are kept. One that the server left unfinished is marked as interrupted.

**Search** uses FTS5, with accents folded, in the same database.

## Media: scanning, probing and playing

### FFmpeg stays a separate process

- **Safety:** decoding strangers' files is the server's biggest risk. Each FFmpeg runs in the same sandbox modules use: it reads its one input, writes its own temporary folder, and has no network.
- **Stability:** graphics drivers crash. That must end one stream, not the server.
- **Licence and updates:** FFmpeg can be updated without a new server. The static builds and `ffmpeg.lock` carry over.

The cost is starting a process: a few milliseconds on a PC, more on a small board. It matters in one place, scanning, and the next part deals with that.

### Scanning

1. **Walk** the folders and compare with what's known: path, size, time modified, file id. An unchanged library costs no file reads.
2. **Probe** what changed. A Rust reader takes the facts from the headers of common files (Matroska, MP4, FLAC, MP3). Anything it doesn't fully understand goes to `ffprobe`.
3. **Identify** from names, folders and sidecar files, then ask module scan hooks for the kinds they own.
4. **Describe** from metadata sources, at each source's pace.
5. **Pictures** last, in the background, so a new library can be browsed and played long before it's finished.

Every step can be stopped and carries on after a restart. Scans give way while someone is watching.

The Rust reader is checked against `ffprobe` on the whole test corpus, and is turned off for any container where they disagree.

### Playing

`POST /api/v2/items/{id}/playback` takes what the device can play and answers with a plan, with the reasons for it: direct play, remux, or transcode (video, audio or both). The choice is a pure function, so it's tested with tables of devices and files and no FFmpeg.

- **The answer has an address that any player can open**, without headers: a system player can't send them. It carries a long random token that opens that title and nothing else. It ends when playing stops, the session is signed out, or nothing has used it for a while, so a long film never outlives it. It's kept out of the logs, and the sign-in token is never in an address.
- **The device says what it can play.** There's no list of apps in the server: an app that decodes nearly everything says so, and gets direct play by the ordinary rule.
- **Direct play** streams the file with range requests.
- **HLS** uses fragmented MP4. Segments line up with keyframes and are made on demand, so seeking doesn't wait for everything before it.
- **Hardware first:** the server tries each encoder with a tiny real job at start-up and falls back by itself, as 0.9 learned to do.
- **Quality switches** start the new stream before the old one ends.

### Pictures

`GET /api/v2/pictures/{id}?width=…&height=…` answers with a picture no bigger than asked for, so a small device never downloads or decodes more than it shows. The server rounds down to a few fixed sizes. Otherwise every window size would fill the disk with another copy, and anyone signed in could keep the processor busy. Resizing is limited to one at a time on a small machine.

### The encryption guards

`wms-guard` looks at every input before FFmpeg does, whoever it came from: a library, a person or a module. An encrypted disc, stream or file is refused. It's one crate with no settings and no extension point, and the transcoder takes only inputs that the guard has passed. The types enforce that: an unchecked input can't be handed to FFmpeg.

## The module host

The design belongs to [MODULE-SYSTEM-0.10.md](https://github.com/wittywilla/WittyMediaServer/blob/module-system-0.10/docs/plans/MODULE-SYSTEM-0.10.md). This server is one of its two hosts. The other is the SDK's standalone host.

**Agreed with the module SDK session:** the parts both hosts need are written once, in the SDK's workspace (WittyModule, branch `sdk/witty-0.10`), and the server depends on them. It never goes the other way.

| Crate | What | State on 2026-12-15 |
|---|---|---|
| `witty-api` | Host API and Module API types, clients, traits and routers. Local sockets, which are named pipes on Windows | Built |
| `witty-manifest` | Reading and checking `witty.json` | Built |
| `witty-hostkit` | Tokens, the supervisor, the event outbox, the egress proxy and package checks | Built. Tests pass on macOS |
| `witty-sandbox` | The sandbox, also used for FFmpeg | Not yet. This session writes it |

**How the server uses `witty-hostkit` (RS5):**

- One `outbox::Outbox` for each process. It delivers at least once and in order, so the server nudges it when the process runs.
- One `egress::Egress` for each module, kept as long as the module is. Its `env()` goes in the process's environment, and the sandbox must leave it as the only way out.
- `package::install` checks a package and puts it in its folder. Asking for consent, turning the module on and removing the old version are the server's.
- `witty_manifest::fits` compares version ranges.

**How it serves pages:** by the rules in WittyModule's [HOST.md](https://github.com/wittywilla/WittyModule/blob/sdk/sdui-0.10/docs/screens/HOST.md). What that adds here:

- `witty-screens` is used with `default-features = false`, which leaves out its layout engine.
- `ModuleUi::resolve` runs with a module's routes before its file is used, and a module with a missing operation is refused.
- An app says which SDUI version it draws. The contract has to name that header, and the error that says which side is older. Both are added with `renderScreen` (RS3).

The server adds the registry, the consent screens, the store, and mounting each module's routes at `/api/v2/modules/<id>/…`.

**How RS5 is built, in slices.** A new crate, `wms-modules`, takes `witty-hostkit`, `witty-api`, `witty-manifest` and
`witty-gen` from WittyModule's `sdk/witty-0.10` as a git dependency pinned to a commit. It does for every installed module
what `witty-host` does for one: a `Process` per process, one `Signer`, an `Outbox` per subscriber, an `Egress` per
module, and the Host API served on a local socket by an implementation of `witty_api::host::HostApi` backed by the core.
The trait's methods have default answers, so each slice fills in more of it.

| Slice | What | Who waits on it |
|---|---|---|
| RS5a | Installed modules in `<data>/modules/<id>/<version>` and the `modules` table (version, on, grants). `GET /modules`, `POST /modules` (a package, by an administrator; installed off), `PUT /modules/{id}` (on or off, with the capabilities agreed to). Processes started for modules that are on. `/api/v2/modules/{id}/…` checked by `Routes::allow` and passed on with `routes::forward`, acting for the signed-in person. Host API: `hello`, `renewToken`, `grants` | The disc player (`play/disc/:module/:item`), every module's own pages |
| RS5b | Host API for libraries and items, every call through a `Viewer`: `listLibraries`, `listItems` (with `ids`), `getItem`, `updateItem`, files and images, tickets. `items.setPlayRoute(item, route)`: kept with the item, only for items in a library the calling module holds, that its scan hook identified, or that its `scanDescribe` answered for (the library keeps which module identified each item and which modules described it). The library also keeps which module set the route: the identifying module, or the holding one, may always replace it; a describing module may set a route only when none is set or it set the one there, so describers can't overwrite each other, and only a route of its own (`/play/<kind>/<its id>/…`, at most 512 characters, no scheme or host, no `..` or `#`); `""` clears it. The SDK's witty-host enforces the same rules. The item mapper puts it in `witty_screens::Item.play_route` on every row, card and page, adding `t=` from the person's resume point | Every module that reads the library; disc items opening the disc player (DSC-026) |
| RS5c | Events from the core to subscribers through the outbox, jobs and checks, settings for the server and per person | WittyTV, WittyStats, WittyPhotos |
| RS5d | Tickets for `ticket` routes, the WebSocket proxy, `native.run` with `POST /v1/native/verify`, `network.ports`, the egress proxy inside the sandbox | WittyTV, the disc modules, WittyPlay |
| RS5e | Transcode sessions, held libraries, play sessions under screen time and limits, audit rows | The disc modules, WittyTV, WittyPlay |
| RS5f | The store (catalogue 7, withdrawals), views and their bridge, readers, dialogs, `stats.read`, `files.browse` | WittyStats, the readers, WittyIntegratedFileBrowser |

Asked for by the module rewrites, for RS5:

- **The store** uses witty-hostkit's `read_catalog` (catalogue format 7), `read_withdrawals` and `withdrawn()`, and passes the withdrawals to `install`, which refuses a version withdrawn for security and says when one was withdrawn as broken.
- **The Host API** (SDK `sdk/witty-0.10` 19b8a8e) gains an `ids` filter on `listItems`: a comma-separated query string, at most 500 (more is refused), in the order asked with repeats kept, leaving out unknown ids and items the person can't see; the other filters, limit and cursor still apply. It also gains and a `library.removed {library, kind}` event; WittyPhotos needs both.
- **Settings per person** (SDK `sdk/witty-0.10` 55c3b66): a setting marked `"x-witty-scope": "person"` is saved per person and removed with them. `getSettings` adds `person`, and `PUT /v1/settings/me` changes them: 204, 403 WM4003 without a person, 400 for a server or unknown key, and `null` clears. `settings.changed` fires for a person's own change too.
- **Pictures in views:** the view bridge's `image {item, kind (primary, backdrop or thumb), width up to 4096}` answers `{url}`: `/api/items/{id}/image?ticket=…`, lasting at most 10 minutes, good only for that item, person and host, and taking no cookie. The view's `img-src` allows that path only, not the whole origin. The kind `motion` (SDK da599a9) is a live photo's clip, at `/api/items/{id}/motion`, for a muted video: a ticket scoped `motion:{item}` for 10 minutes, which serves no picture (and a picture's ticket no clip), Range requests served, and 404 WM4008 for an item without one. The view's `media-src` is the `/api/items/` prefix and `blob:`; the scan pairs the clip with its picture (and a RAW with its JPEG) as one item, because a module can't see sibling files (LIB-152). `views.<name>.images` adds up to 8 lowercase https origins (WM1015 refuses anything else); the catalogue says so in `viewImages`, and the install screen shows them with the permissions.
- **`files.browse`** (high risk): `GET /v1/files/places` (drives with free and total space; home, media and other folders) and `GET /v1/files/folder` (path, showHidden, limit 100 up to 500, offset; each entry a dir, file or missing link; a note of `denied` or `empty-mount` in containers). Administrators only (WM4004, 403, also with no person), never file contents, network paths refused (WM4005, 400); a relative path or a file is 400, a missing folder 404 WM4001. WittyIntegratedFileBrowser's helper moves into the host this way; SYS-279 and the IFB rows wait on it. (SDK fba7dac) A path that isn't a folder is WM4006; `access` (the server's user and group, and the folder's owner) comes back only in a container on Linux, as does `empty-mount`; a denied folder inside one that can't be entered is a note, not a 400.
- **`stats.read`** (SDK 9e7066b, for WittyStats): `getStatsCatalog`, `getStatsNow {sections}`, `getStatsHistory {range, series}`, `getStatsDrives` and `getStatsReport`, with the field names of the 0.9 metrics answers (RT4-072 to 076). They act for the person, under the `statsViewers` setting: WM4007 (403) with no person or one it doesn't allow; history and drives are for administrators (WM4004).
- **Readers** (MODULE-SYSTEM-0.10.md 18): a reader (WittyComics, WittyPDF, WittyEbook) is a view declared in `extends.readers [{formats, view}]`, and the host answers the bridge's `reader` group for the person, only for the item the view was opened with: `hello` {item, format, reading, start, key, book}; `reader.page {n}`, a signed picture address on the page route; `reader.file`, a signed address for a PDF's bytes, with Range; `reader.chapter {path}` and `reader.search {q}` for EPUB; `reader.annotations.list|add|update|remove`; `reader.progress {position, total}`; `reader.define {word}`, missing without a dictionary; and `reader.settings.get|save`, kept per person. WittyInk becomes the npm reader kit.
- **The batch for the module ports** (MODULE-SYSTEM-0.10.md 18; SDK branches `sdk/host-tv` and `sdk/sockets`):
  - Native code runs only from `WITTY_NATIVE`, and files enter it only through `POST /v1/native/verify` against the signed `native.json` (`native.run`).
  - `network.ports` lets a module bind declared UDP or TCP ranges on the LAN; an admin may move them, and the module reads `grants.ports`.
  - A WebSocket proxy for `x-witty-socket` routes: a signed ws address valid 60 s, 1 MB a message, 64 per module, and an open socket keeps the process awake.
  - `POST /v1/tickets` for `ticket` routes.
  - `transcode` playout, stream and live sessions through the HLS gate and the MPEG-TS guard, with a disc's `ranges`, `audio`, `subtitle` and `still`.
  - Held libraries (create, rename, delete; put the whole set of items by path; item images).
  - `detail=true` and `watchedBy` on items (`history.read`), and `POST /v1/items/allowed`.
  - Shared feature contracts in `schemas/7/features/`.
  - WittyPlay also needs play sessions (start, end, `session.stopped`) under screen time and limits, and audit rows it writes and lists.
- **Saving a file from a view:** the bridge's `save {name, type, text up to 8 MB}`. A view's sandbox can't download, so the web app and the clients offer it to the person as a download.
- **Dialog views** (SDK fba7dac): `views.<name>.display` is `page` or `dialog`, and only a dialog may say `gives: "folders"` (WM1016). A dialog closes with the bridge's `close {result}`, at most 64 KB; a folders dialog gives `{"folders": [absolute paths]}`, and nothing means cancelled. hello `params` is at most 16 KB. The library form's "Browse folders" opens the installed module whose view gives folders (today WittyIntegratedFileBrowser); that's how SYS-279 is done.
- **Pictures and uploads stay with the server.** Any library's pictures, motion clips and originals, uploads into a library, and the upload settings are the server's, because they decode, resize and write into library folders. WittyPhotos keeps albums, EXIF, RAW previews, the map and its pages.

### The sandbox on each system

The same policy is used for modules, FFmpeg and any other child process. A small launcher (the server's own program, started in a special mode) applies the limits to itself and then becomes the target. It has one thread at that point, so a limit can't miss one.

| System | Files | Network | Programs and system calls | Resources |
|---|---|---|---|---|
| **Linux** | Landlock | An empty network namespace, or Landlock's port rules where namespaces are off (some containers) | seccomp | cgroups v2, else rlimits |
| **macOS** | Seatbelt profile | Seatbelt | Seatbelt | rlimits, and a watchdog for memory |
| **Windows** | AppContainer and folder permissions | AppContainer without the network capability | A Job object allowing no child processes | Job object |
| **FreeBSD** | Capsicum | Capsicum | Capsicum | rctl where it's on, else rlimits |

Four limits worth knowing:

- **The egress proxy needs more than an open port.** Landlock's network rules name a port and not an address, so a module allowed the proxy's port could reach that port on any computer. An AppContainer can't reach the same computer's ports at all unless an administrator allows it. So on Linux the proxy has to be handed into an empty network namespace, and on Windows it has to be a named pipe. Only macOS can allow one port on this computer alone.
- **FreeBSD:** Capsicum needs a program's help, as nothing can be opened by name once it's on. The Rust SDK can do that for modules: it opens the module's folders first and then locks itself in. 0.9 has no real sandbox there. FFmpeg gets its files as open handles.
- **macOS:** one sandbox can't start another, so a module that starts programs needs the server to start them for it.
- **Windows has Unix sockets, but Tokio doesn't support them there,** so the module contract's transport is a named pipe on Windows.

Where a system lacks a layer, Settings says which, and the server doesn't claim more than it can do.

## Security

The people it's defended against, and most of the rules, carry over from [SECURITY-REVIEW.md](../SECURITY-REVIEW.md). What changes is how much the design enforces by itself:

| Rule | 0.9 | Now |
|---|---|---|
| Every route checks who's calling | A table in the docs, and a test | In the contract, and enforced by the generated router |
| Limits on request size and time | Set by each handler | In the contract, with safe defaults |
| Kids' and limited profiles see only their titles | A check in each query | Every library query takes a `Viewer`. There's no way to ask without one |
| Encrypted media is refused | Checks at each entrance | A type only the guard can make |
| Secrets stay out of logs | Redacted on the way out | A `Secret` type that prints as `[hidden]`, and redaction for support bundles as well |
| Modules act only within their permissions | A list of module ids in the code | Capability tokens, checked on every call |

**Sessions:** a random 256-bit token, stored only as a hash. Browsers on the server's own page get it as an `HttpOnly`, `SameSite=Strict` cookie, and a request signed in by cookie that changes something must come from the same origin.

**First run:** the first account needs the setup code the server shows on its own screen, unless the request comes from the same computer. It's never logged. How a background service shows it is settled with the installers (RS8).

**Signing in with a code:** the device shows a six-character code, and an adult approves it after seeing what is asking and from where. A code lasts ten minutes, works once, and is worth nothing without a secret that only the device has. An adult can approve a device for a child they look after, but nobody can sign a device in as another adult. A new password takes back approvals that haven't been used.

**Guessing passwords:** tries are limited per name and per address, with waits that grow. Signing in to an account of one's own doesn't clear the others. An unknown name takes as long to refuse as a wrong password.

**Signing in with a tap:** a kid's or guest's account can have no password, kept as an empty hash. It signs in with a tap only from the home network, and only while the sign-in screen shows pictures. Home means a private address, no forwarding headers, a local host name, and our own page as the origin. Behind a reverse proxy everyone is away until RS7 adds a list of trusted proxies. A refused tap takes as long as a wrong password. Adults always have a password.

**The parents' PIN:** four to twelve digits, stored only as an Argon2 hash. A kid's account that's kept on its device can't sign out, and can switch to someone else only with the PIN or the other account's password. Wrong PINs are counted per account, like passwords.

**Things that can't be undone** ask for the password again. Since RS2, like "sudo mode", a sensitive call answers 403 `confirm_needed`; the app asks for the password (and the two-factor code when it's on), sends `POST /me/confirm`, and tries again. The session stays confirmed for ten minutes. Wrong passwords count like wrong sign-ins. It replaces `yourPassword` on resetPassword. It guards: adding an administrator, deleting another administrator, resetting another administrator's password or making someone one, approving a device as an administrator, and starting or turning off two-factor. Later steps use it for backups, the data folder and module routes marked confirm.

**Two-factor sign-in** (since RS2): as in 0.9. A secret of 20 random bytes; six-digit codes with a 30-second step, accepted one step either side, each usable once; eight recovery codes shown once and kept only as SHA-256 hashes. Adults only. Calls: `getTwoFactor` {on, recoveryLeft, available}, `startTwoFactor` (confirmed) → {secret, uri}, `turnOnTwoFactor` {code} → recovery codes (other devices signed out), `turnOffTwoFactor` (confirmed), and for administrators `resetTwoFactor` on another non-administrator's account. Signing in and switching account take `code`; problems `code_needed` and `code_wrong`. Account gains `twoFactor`. The command `wittymediaserver reset-2fa <name>` is the way back for an administrator. The web app shows a QR code for it, drawn in the page. Asking for a code isn't counted as a try when confirming, since it's the person's own account; at sign-in it is, so codes can't be guessed faster than passwords.

**Dependencies:** `cargo deny` checks licences, advisories and sources on every pull request. Releases carry a software bill of materials and build provenance.

## Away from home

**HTTPS:** rustls, with certificates from an ACME authority, the owner's own files, or a reverse proxy.

**Peer to peer:** the 0.9 rules stay exactly as they are. It's off until the owner turns it on, only listed devices get in, every request made this way counts as coming from the internet, and being listed signs nobody in.

The library under it has to be chosen again, because the Go one can't come along. In 0.9 the main argument against iroh was that it needed Rust in every app. Now every app is Rust.

| | **iroh** 1.7 (proposed) | **rust-libp2p** 0.57 |
|---|---|---|
| Made for | One thing: a connection to a known key, over QUIC | A toolkit for many kinds of network |
| Hole punching | Built into the connection. Starts on a relay, then moves to a direct path without a break | A separate step (DCUtR), which needs a relay first |
| When no direct path works | Traffic goes on through a relay, encrypted end to end | Public relays carry only enough to introduce the two |
| Finding the server | DNS run by the company behind iroh, or the Mainline DHT, which nobody runs. **We'd use the DHT** | The public IPFS DHT |
| Who runs the relays | The company behind iroh, with limits, or our own: the relay server is open source | Volunteers, or our own |
| Moving from 0.9 | Every device pairs again | Every device pairs again (the clients are new anyway) |

**Proposed: iroh**, finding servers through the DHT, with WittyRelay becoming an iroh relay. **The catch:** until WittyRelay is hosted, connections that can't be made directly would depend on one company's free relays, or not work, as is the case today. That's the owner's decision.

Both sit behind one small trait (dial a key, accept a stream), so the rest of the server doesn't know which it is. **Nothing depends on it:** plain HTTP and HTTPS always work, in the server and in the client. The client session is checking whether iroh builds for tvOS and 32-bit ARM Android, which the choice waits for. A trial on the pairing lab's simulated networks comes before it's final.

## Low-end hardware: the budgets

The owner, 2026-12-15: "A MAJOR priority is going to be memory management and the ability for things to run on lower end hardware with ease… even a garbage PC is able to run most of the features we offer." It's rule 7 of the roadmap and part of the release gate. **A change that breaks a budget doesn't merge.**

### The reference machine

| | The server itself, in CI | The whole product, before release |
|---|---|---|
| Processor | One core of a CI machine | Two slow cores, such as a Raspberry Pi 4's or an old Celeron's |
| Memory | 256 MB, no swap | 2 GB, shared with everything else |
| Graphics card | None | None |
| Disk | The CI machine's | A hard disk or SD card |

CI holds the server to its share with a Linux control group. It can't imitate a slow disk or slow cores well, so a real small machine has to confirm the second column.

### Checked now, on every pull request

`scripts/rust/budgets.py` starts the release build as it ships on Linux, uses it, and compares it with `scripts/rust/budgets.json`:

| | Budget | Linux CI, 2026-12-15, RS1 |
|---|---|---|
| Program size | 16 MB (12 until 2026-12-17) | 9.4 MB |
| Start to first answer | 500 ms | 44 ms |
| Memory, idle | 20 MB | 10.7 MB |
| Processor, idle | 0.5% of one core | 0% |
| Memory, 20 devices listening for events | 25 MB | 11.2 MB |
| Processor, 20 devices listening | 0.5% of one core | 0% |
| Memory, eight people browsing at once | 40 MB | 11.8 MB |
| Memory, 32 sign-ins at once | 80 MB | 49.9 MB |
| Answer time while eight people browse, 95th percentile | 25 ms | 3.4 ms |

The budgets count on Linux only. On macOS the same measurement gave anything from 1 to 30 MB, because the system moves an idle program's memory away, or leaves freed memory with it, as it sees fit.

These cover what RS0 and RS1 do. Each step that needs more has to raise a budget in the same pull request, where it can be seen.

**The program size, raised to 16 MB on 2026-12-17.** At full parity, everything Go does is in one program, so the
size grows with the areas. Memory and processor use matter more on a low-end computer than a few megabytes of disk,
and those budgets are unchanged. Linux CI, rust-server-0.10 on 2026-12-17: 11.49 MB. Expected additions, measured on
macOS, where the program is about a quarter smaller:

| Area | Adds | Notes |
|---|---|---|
| Instance (lock, PID, autostart) | 0.27 MB | |
| Backup | 1.1 MB | wms-backup, zip, chacha20poly1305 |
| Diagnostics | 0.7 MB | doctor, hardware, log bundles |
| Updates | about 1.5 MB after `wms-net` | the program's one HTTPS client: hyper and tokio-rustls, the system's certificates and proxy, no HTTP/2. Notifications (SMTP, webhooks), ACME and the module store use it too, never a stack of their own |
| The module host (RS5) | to be measured after the SDK's size commit | its own JSON Schema subset in place of jsonschema, and only the tokio and axum features it uses |

An area that adds more than its line says shows its numbers in its pull request. `panic = "abort"` is ruled out: a
panic in one request must not stop the server. The Linux build stays position-independent (PIE): a static,
non-PIE build is 0.43 MB smaller (12.92 MB against 13.35 MB for #1129 on 2026-12-18), but it would lose address
randomisation for the main program, and the server can be reachable from the internet through remote access.
HTTP/2 is left out: the server speaks plain HTTP on the home network, where browsers use only HTTP/1.1.

### Set now, checked as each part is built

| | Budget | From |
|---|---|---|
| Server, idle, 50,000 titles, no module running | 35 MB | RS3 |
| Server while scanning | 80 MB, and no more for a bigger library | RS3 |
| A scan's processor use while someone watches | A quarter of one core | RS4 |
| Each direct play stream | 1 MB | RS4 |
| Each remuxed or transcoded stream, in the server | 4 MB | RS4 |
| FFmpeg, one 1080p transcode without a graphics card | 300 MB | RS4 |
| FFmpeg, one remux | 60 MB | RS4 |
| A module's process | What its manifest declares, enforced. 32 MB proposed as the default | RS5 |
| A page of titles, 50,000 in the library | 25 ms at the 95th percentile | RS3 |
| First scan, films | 60 a second to browse and play; pictures follow. 0.9 does about 15 | RS3 |
| The program's size, without FFmpeg or the web app | 25 MB | RS7 |

For comparison, 0.9 idles at 36 to 74 MB and peaks at 72 to 80 MB while scanning ([MINIMUM-HARDWARE.md](../MINIMUM-HARDWARE.md)). It's light already, so these need real care, not just a new language.

### How it stays small

- **Idle costs nothing.** No polling: file changes come from the system's own notices, and timers sleep until the next thing that's due. Modules start when they're needed and stop when idle. Threads for the database and for hashing end after five seconds.
- **Data is streamed.** Files, segments and module answers pass through fixed buffers. Nothing that can be large is read whole. A scan works through a bounded queue, so a library of any size uses the same memory.
- **Every queue and cache has a limit,** by size and not by count, and what's over it waits or goes.
- **SQLite** keeps 1 MB a connection, on at most five connections. The system already caches the file.
- **Password hashing** takes 19 MB each time, so at most two run at once.
- **Connections** are limited, with small buffers for each.
- **Few dependencies.** A crate that brings in many others has to earn it, and what only some builds need is a Cargo feature.

### Playing on a machine that can't transcode

In this order, the first that works:

1. Direct play.
2. Remux, which copies the picture and sound and costs almost nothing.
3. Convert only the sound.
4. Convert the picture with a graphics part, if there is one.
5. Convert the picture on the processor, at the best quality that machine keeps up with. The server measures that once, at first start.
6. Wait for a place, and say so, with how many are ahead.

A stream that falls behind steps down in quality by itself. It never stops with only an error.

### What this says about the stack

| Choice | Its cost | Verdict |
|---|---|---|
| Tokio, hyper, axum | Most of the dependency tree, shared by everything | Kept. At most four worker threads |
| SQLite built in | Over 1 MB of program | Kept. It replaces a database server |
| FFmpeg as a process | Its own memory, for each stream | Kept. The memory goes back to the system when the stream ends |
| iroh or libp2p | Large either way | A Cargo feature, loaded only when the owner turns it on. Measured in the trial before choosing |
| Argon2id | 19 MB for a moment | Kept, two at once |
| The allocator | macOS holds on to freed memory, so its idle figure looks higher | Budgets are checked on the Linux build. An alternative is measured in RS4 |

## Testing

| Kind | What it checks | From |
|---|---|---|
| **Contract** | Every operation is called on a real server. Each answer must match its schema. Each must refuse anyone who isn't signed in, or isn't an administrator where that's needed. Planned ones answer 501 | RS0 |
| **Budgets** | Memory, processor use, size and speed on a small machine | RS0 |
| **Generated code** | It's up to date with the contract | RS0 |
| **Rules** | Unit tests in `wms-core`, without HTTP | RS0 |
| **Migrations** | From every released database to the newest, with data in it | RS0 |
| **Golden** | Scan results, playback plans and FFmpeg command lines, against checked-in files | RS3 |
| **Probe** | The Rust header reader against `ffprobe` | RS3 |
| **Fuzzing** | Every parser of untrusted bytes: headers, subtitles, playlists, sidecars, module packages. Runs nightly | RS3 |
| **Modules** | The SDK's conformance suite, host half, against this server | RS5 |
| **Sandbox** | A hostile test program tries to get out, on each system | RS5 |
| **Soak** | A day of scans, streams and module restarts. Memory, open files and child processes must level off | RS7 |
| **Whole product** | The web app and the Rust client against a real server | RS2 on |

CI builds and tests on macOS, Windows and Linux. FreeBSD runs in a virtual machine from RS5, when the sandbox needs it.

Tests make their own media, with no sound played and no real titles. They use a free port, never 9797.

## The web app and the client

**The web app** stays TypeScript and is built into the server. It moves to the generated TypeScript client one area at a time.

How that's done, since RS2: the new app is a second entry beside the old one. It's in `web/src/app`, and is built by `npm run build:app` to `web/dist-app`, which `wms-web` puts in the program. It uses the old app's styles and small parts (buttons, fields, dialogs, menus, icons, words), so it looks the same, and never anything of the old API: a test follows its imports to make sure. Screens move into it area by area. The old app and the Go server keep working until RS8, when the old entry is deleted.

- **Signing in:** the page signs in, then calls `keepInBrowser`, which turns the token into a cookie the page's scripts can't read (`HttpOnly`, `SameSite=Strict`, and `Secure` over HTTPS). Signed in by that cookie, a request that changes something has to come from the server's own page (`Origin` matching `Host`). No token is kept in the page.
- **The words:** the old app's catalogues hold some 9,000 messages in 35 files a language. The build gives the new app one file a language, with only the messages its own files use, so a language costs one request of about 3 kB.
- **Sizes, RS2:** the first page's script is 100 kB compressed and its styles 41 kB. Setup, Settings and signing in with a phone load when they're needed. The program grew from 9.4 MB to 9.5 MB. It calls a large part of 0.9's 596 paths, so this is **one of the largest pieces of work in stage 1**, and the order below follows it. Module pages leave with their modules.

**WittyMediaClient** uses `witty-client-api`: the generated types and client, over a transport it's given. The same calls work at home and over peer to peer. It's a git dependency until there's a reason to publish it.

**SDUI documents** are built by this server for one person and one device, with `render` from WittyScreens' crate, `witty-screens`. The server's part is to answer the crate's questions (which items, which seasons, which filters), giving only what that person may see. Laying a document out and drawing it is the app's work, so the crate's layout engine goes behind a Cargo feature that the server leaves off. The WittyScreens session measured 0.35 ms for the heaviest page and 1.9 MB of memory for the catalogue, on an M-series Mac.

**What the client needs first,** in its session's order: sign-in (built), SDUI Home and pictures, playback and progress, pairing, libraries (built, as records), the item page, live events, then search and settings. All but search and settings are in the contract now, so the client can build against the types before the server answers. Home and playback need scanned titles (RS3), so pairing comes sooner than this order, in RS1.

## Packaging

The installers stay as people know them. What's inside changes.

| System | Packages | Built for |
|---|---|---|
| Windows | `.msi` and `.zip`, as a tray app or a service | x64, arm64 |
| macOS | `.dmg` with a menu-bar app | Apple silicon and Intel, in one |
| Linux | `.deb`, `.rpm`, AppImage, `.tar.gz` | x64 and arm64, static (musl), so one build runs everywhere |
| Containers | One image for x64 and arm64 | |
| FreeBSD | `.pkg` | x64 |

32-bit systems aren't built, as today. Code signing on Windows and macOS is still a purchase for the owner to decide on.

## Moving from a 0.9 server

0.10 can't read a 0.9 data folder. It refuses one, leaves it untouched, and says what to do. There are two ways forward:

| | Clean start only | Clean start, or a one-time import |
|---|---|---|
| People keep | Their media files, and sidecar files beside them | Also accounts, watch history, ratings, collections and the details they fixed by hand |
| People do again | Everything else | Passwords, pairing devices, modules and settings |
| Cost | None | A separate tool to write and test, deleted before beta |
| Fits "no backwards compatibility" | Fully | The server itself holds no old code: the tool reads the old folder and writes a file the new server takes in |

**Proposed: the import tool.** Watch history and hand-made fixes are the one thing a rescan can't bring back. It would be written last, when the new tables have settled. **The owner decides.**

Module data is a separate question for each module, such as WittyTV's recordings.

## Compared with mature media servers

In general terms, how established home media servers are built, and what's different here:

| | The usual way | Here |
|---|---|---|
| **Program** | A large server on a managed runtime or in C++ | One native Rust program |
| **Transcoding** | FFmpeg as a child process, with the server's own rights | The same, inside a sandbox |
| **Plugins** | Loaded into the server's process with full rights, or not offered at all | Separate processes, with permissions the administrator agrees to |
| **API** | Grew from the code. Described afterwards, if at all | Written first. Server and clients are generated from it |
| **Access checks** | In each handler, where forgetting one is a common source of holes | In the contract, checked before the handler |
| **Database** | SQLite, often with many writers and "database is locked" errors | SQLite with one writer |
| **Remote access** | A company's relay and account, or the owner opens a port | Peer to peer with no account, or HTTPS |
| **Apps** | One code base per platform, drifting apart | One Rust client, and SDUI that modules extend |

**What they do better today:** years of real files, devices and odd televisions. That knowledge is mostly in details, so this project's own quirk lists and tests from 0.9 are ported as data and test cases, not left behind.

## Build order inside stage 1

Each step ends with something that runs. "Opens" says who can start because of it.

| Step | What | Opens |
|---|---|---|
| **RS0** | Workspace, config, logging, database, generator, HTTP server, contract tests, CI. First run, sign-in, accounts and libraries (as records) | Client and web sessions can build against a real server |
| **RS1**, built | Settings, profiles and limits (`Viewer`), pairing, tasks, live events | Client: sign-in and pairing |
| **RS2**, built | TypeScript client. The web app served, with setup, sign-in and settings on the new API | Web: everything else, area by area |
| **RS3** | Scanning, probing, the guards, items, search, artwork | Client: browsing |
| **RS4** | Playing: plans, direct play, HLS, transcoding, hardware, subtitles, progress | Client: the player |
| **RS5** | The module host on the SDK's crates, sandboxes, store, SDUI | WittyPlay, the proof, and then stage 2 |
| **RS6** | Metadata sources, collections, music, notifications, sharing, watch parties | |
| **RS7** | Remote access, peer to peer, backup, updates, diagnostics | Client: away from home |
| **RS8** | Installers and the import tool. **The Go code is deleted** | Nightly builds |

**What 0.9 has for accounts that isn't here yet,** and where it goes:

| | Step |
|---|---|
| The *Who's watching?* screen, switching profile, signing in with a tap at home, a picture for each profile | RS2, done |
| Two-factor sign-in, asking for the password again before something is deleted for good | RS2, done |
| The server's name in colours, and its port in the settings | RS2, done |
| Which country's ratings to read, and limits by tag, collection or single title | RS3 |
| Screen time, with asking for more | RS4 |
| A switch for each feature a profile may use | With each feature |

RS3 and RS5 can run side by side after RS1. RS5 waits on the SDK's crates more than on this server.

**Stage 1 is done when** the server passes the host half of the SDK's conformance suite, WittyPlay runs on it, the web app uses nothing but the new API, and no Go is left.

**0.10.0 is done when** every row of [the parity inventory](PARITY.md) is `done` or dropped with the owner's OK: 5,041 rows across the server, the web app, the modules and the SDK, with the apps' own list linked from it. `scripts/rust/go-left.py --release` must find no `.go` file in any repository.

## Risks

| Risk | What we do about it |
|---|---|
| **The size of it.** 0.9 is large, and its edge cases aren't all written down | Port its tests' intent area by area, before writing the area. Keep the order above, so there's always a server that works |
| The web app is tied to the old API | RS2 comes early, and the contract keeps good shapes |
| The generator is in another repository, WittyModule | `Cargo.toml` pins `witty-gen` to a commit, so the code only changes when we move the pin. It supports only the OpenAPI we use, and refuses the rest by name |
| Four sessions change contracts at once | Each contract has one owner, and a change shows up as a diff in generated code |
| Sandboxes differ between systems and versions | Hostile tests on real systems, and an honest status in Settings |
| iroh is younger than libp2p, and its relays belong to one company | The trait, the trial, and our own relay |

## Decisions for the owner

1. **Where it lives:** this repository, top level, on the long-lived branch `rust-server-0.10` (proposed, and used so far), or a new repository.
2. **Peer to peer:** iroh (proposed), knowing that its public relays belong to one company until WittyRelay is hosted, or rust-libp2p. The client session has since built iroh 1.7.0 for tvOS (it needs `-lresolv`) and for 32-bit Android, so nothing in the apps stands in its way.
3. **Data from 0.9:** a clean start with a one-time import tool (proposed), or a clean start only.
4. **The API's new address, `/api/v2`,** with nothing answering at v1. Apps made for 0.9 stop working with a 0.10 server, as already planned.
5. **One config file, `config.toml`,** in place of `wms.json` and `settings.ini`.
6. **Merging WittyModule's pull requests 42 and 43** (the SDK's egress socket, and the generator's TypeScript client). Both pass CI, and the SDK session agrees. This branch pins the generator by commit, so it doesn't wait on the merge.
7. **The parity review's decisions,** D1 to D6 in [PARITY.md](PARITY.md): chiefly that music, radio, short videos and karaoke stay in the server rather than becoming new modules, and that WittyTV becomes a module.
8. **Dropping the live metrics stream** (parity row RT4-077): WittyStats, its only user, will ask for the current readings every 2 seconds while its view is on screen, through the module capability `stats.read`. Nothing samples when no one is looking. Proposed: drop it.

## Who edits what

Since 2026-12-16 several sessions write the Rust server at once. Each owns crates and files, so no two edit the same
file. Every branch comes off `rust-server-0.10` and goes back by a pull request into it, which the core session reviews
and merges.

| Session | Owns | Parity rows it marks |
|---|---|---|
| core (architect) | wms-db, wms-core, wms-http (lib.rs, the router, `api/mod.rs` and the handlers for accounts, settings, libraries as records, tasks, the server, screens), wms-web, wms-contract, wms-server's `main.rs`; the host API for modules (RS5); RUST-SERVER.md, PARITY.md and its counts; the routes files | its own, the routes files, and owner changes not agreed below |
| rust-library | RS3 and RS4: wms-media, wms-guard, wms-scan, wms-metadata, wms-pictures, wms-play; `api/items.rs`, `api/playback.rs` and new handler files of its own; `items.yaml`, `playback.yaml` and new contract files of its own; docs/plans/RUST-LIBRARY.md | library.md and playing.md, except the rows below |
| rust-system | wms-config, wms-log, and new wms-instance, wms-backup, wms-update, wms-remote, wms-diag, and the tray program `wittymediaserver-tray`; the commands in `crates/wms-server/src/commands/`; new contract files of its own (`system.yaml`, `backup.yaml` and so on) | system.md and settings.md, except the core's rows (RS2's, and the account rules) |
| WittyTV, discs, WittyPlay, small modules | their modules, and host pieces they're asked for (WittyTV: wms-mpegts, wms-hlsgate) | their own rows, and the owner changes they've agreed with the core |

Rules:
- **A crate depends downwards:** wms-http and wms-server on everything; area crates on wms-core and wms-db; never an
  area crate on wms-http. Each area gives wms-http one service, added to `App` in the pull request that brings it.
- **Tables:** each area keeps its own database steps in its crate and runs them with `Db::steps("area", STEPS)` when it
  starts (LIB2-146). Areas count their steps apart, so steps never take each other's numbers.
- **The contract:** each session edits only its own YAML files. The generated files are never merged by hand: whoever
  merges second runs `cargo run -p wms-contract` again.
- **Parity:** a session edits only the status and test cells of its own rows. Owner changes are agreed with the core
  first. The core updates the counts in PARITY.md.
- **Errors:** an area crate has its own error type, and wms-http turns it into a problem, as `api/mod.rs` does for
  wms-core's.
- **Rows decided on 2026-12-16:**
  - The core keeps screen time and limits (LIB-134 to 141).
  - The database (LIB2-145 to 150) stays the core's.
  - rust-library takes stats, feeds, smart playlists and watch later (LIB-142 to 146).
  - rust-system takes:
    - notifications and their channels (LIB2-126 to 134);
    - the data folder and moving it (LIB2-135 to 144);
    - repairs, snapshots and backups (LIB2-151 to 154);
    - remote watching and watch parties (SYS-123 to 141, SET-148, 149, 159).
  - The account rules in system.md (SYS-001 to 034) stay the core's.
  - The disc code goes into the disc modules, not the server.
  - WittyTV's guard and HLS gate become the server's (BIM-139 to 144, BIM-181 to 189).

## Windows handoff

For carrying this workstream on from the owner's Windows machine. [HANDOFF-WINDOWS.md](HANDOFF-WINDOWS.md) has the rest: the standing rules, and setting up the machine.

**Where the work is**

| Repository | Branch | What |
|---|---|---|
| WittyMediaServer | `rust-server-0.10`, from `independent-modules` | This document and the Rust server: `Cargo.toml`, `api/`, `crates/`, `scripts/rust/`, `.github/workflows/rust.yml` |

The draft pull request goes to `independent-modules`. It moves to `testing` once that branch is in use.

**What works now (RS0, RS1 and RS2):** config, logging, the database with migrations, the generator, the HTTP server, the first account, sign-in with a password or a code, accounts and their limits, settings, tasks, live events, libraries as records, and the web app's setup, sign-in and settings. Also *Who's watching?*, a tap to sign in at home, switching account, profile pictures, the parents' PIN, two-factor sign-in, `wittymediaserver reset-2fa`, asking for the password again, the server's name in colours with its badge, and the port in the settings with a restart from the page (`wittymediaserver config path` and `config port` too). **What doesn't:** anything to do with media, HTTPS, and running as a Windows service.

**Setting up**

You need Rust and the Microsoft C++ build tools, because SQLite is compiled in. FFmpeg isn't needed until RS3.

```powershell
winget install Rustlang.Rustup
winget install Microsoft.VisualStudio.2022.BuildTools --override "--quiet --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
git clone -b rust-server-0.10 https://github.com/wittywilla/WittyMediaServer
cd WittyMediaServer
$env:CARGO_TARGET_DIR = "D:\WittyDev\target\server"
```

`rust-toolchain.toml` makes rustup fetch the right compiler by itself.

**Building and testing**

```powershell
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

After changing anything in `api/client`:

```powershell
cargo run -p wms-contract
```

To run the server, in a folder of its own and never on 9797, which is the owner's own server:

```powershell
cargo run -p wms-server -- --data D:\WittyDev\data\rust-server --listen 127.0.0.1:9890
```

The web app is only in the program if it was built first. Without it, the server says so at its address, and the API works all the same:

```powershell
cd web; npm ci; npm run build:app; cd ..
```

To work on the pages with instant reloads, run the server as above and then `npm run dev:app` in `web` (it sends `/api` on to port 9890).

**Good to know on Windows**

- `budgets.py` measures memory on Linux and macOS only. Let CI do it, or use WSL.
- Nothing is sandboxed yet, on any system. The Windows sandbox (AppContainer and a Job object) goes in the SDK's `witty-hostkit` and has to be tested on a real Windows machine, so that's a good piece to do there.
- Files are checked out with LF line endings (`.gitattributes`). Generated code and migrations are compared byte for byte, so keep it that way.

**Next step:** RS3. Still owed from RS2: an uploaded logo for the badge (LAY-046), which waits for uploads in the contract, and carrying 0.9's name colours and settings.ini port over (UPG-004, UPG-005). `witty-sandbox`, in WittyModule, comes before RS3 needs FFmpeg.

---

<sub>Written 2026-12-15. A plan, not a promise.</sub>
