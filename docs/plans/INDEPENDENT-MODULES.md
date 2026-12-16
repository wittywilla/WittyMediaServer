# Independent modules: every module in its own repository, and able to run as its own app

**Module API 7, in WittyMediaServer 0.10.x.** It takes [MODULE-API7.md](MODULE-API7.md) (extension points, shared
features) and folds it into one version with everything below. That replaces API 7's earlier landing plan.

**Design, 2026-12-15:** [MODULE-SYSTEM-0.10.md](MODULE-SYSTEM-0.10.md) is how this is built: one package model, a
schema-first contract, capability consent, isolated views and the `witty` SDK. Where the two differ, it wins.

**Decided, 2026-12-15:**

- **Everything is Rust in 0.10.0-alpha** (the owner: "Everything needs to be rewritten in rust… Nothing left in GO
  even modules"). Where this plan says Go below, read Rust: the server, the SDK, the standalone host and every
  first-party module are Rust. See the [roadmap](ROADMAP.md#everything-in-rust-in-0100-alpha).

- 0.9.x is finished first. Its last fixes ship in 0.9.5-alpha, on module API 6, and nothing from this plan goes in.
- Then 0.10.x starts, on module API 7, which is this whole plan. API 7's extension points and this version land as
  one break, not two.
- **No backwards compatibility in 0.10.x, strictly.** The project is alpha only, with no beta or stable release, so
  there's nothing old to keep working. Nothing is designed around what older code relied on: no legacy paths,
  aliases, shims or workarounds. Where rebuilding something is the better design, rebuild it, however drastic the
  change. Every consumer (server, web app, modules, Apple and Android apps) moves to the new way in the same step.

**The direction, 2026-12-15:** modules must be *truly* independent. None of a module's code lives in
WittyMediaServer. Everything a module is sits in its own repository, built so that the module can be turned into a
standalone app with little work.

- [What "independent" means](#what-independent-means)
- [Where things stand](#where-things-stand)
- [The design](#the-design)
- [The work, in order](#the-work-in-order)
- [Decisions](#decisions)

---

## What "independent" means

A module passes all five checks below. `wittymodule check --independent` tests the first four; the fifth is the
kit's conformance suite.

1. **All of it is in its repository.** Rust service, web part, SDUI pages, database schema and migrations, jobs,
   settings, locale strings, docs and tests. The server's tree has no file, type, table, route, flag or string that
   belongs to one module, and names no module id in generic code.
2. **It talks to a host only through the published contract.** Rust: the SDK's host client (`/host/v1`, generated from the
   contract's schemas) and its service crate. Web: the `@wittywilla/module-kit` package and the `host` object its `register(host)` is given.
   Nothing else: no `@wms/app/*` import, no server crate, no knowledge of the server's database.
3. **It declares what it needs.** Host features with version ranges, shared features with ranges, `minServer`. A
   host that can't give them refuses the module and says why; nothing is assumed.
4. **It owns its data.** Its own database and files in its own data folder, reached only through the host's
   `data.store`. Backup, uninstall and export read the module's declaration, not a list in the server.
5. **It runs on more than one host.** The same build runs inside WittyMediaServer and on the kit's **standalone
   host**. Passing the conformance suite on both is what "can become its own app" means in practice.

The rule in [MODULARITY.md](../../MODULARITY.md) still holds: move, don't copy, and delete the server's version in
the same step.

## Where things stand

Measured on `v0.9.0-alpha` plus the API 7 branch.

| Blocker | Size | Why it stops independence |
|---|---|---|
| Module code built into the server | WittyTV about 27,000 lines; discs, CD, books, photos and WittyPlay leftovers about 25,000 more (inventory in [MODULE-API7.md](MODULE-API7.md#what-a-module-needs-from-the-server-today)) | The module isn't in its repository at all |
| `builtin` delivery | WittyVideo, WittyChannels, WittyShorts, WittyAudio, WittyPodcasts | Modules that are only names for server code |
| Web parts import the server's web app (`@wms/app/*`) | About 130 distinct imports in WittyPlay, WittyDisc, WittyPhotos, WittyTuner, WittyRigs, WittyCouch, WittyCD. The top ones: `api`, `state`, `components/common`, `icons`, `ui`, `spec`, `pages/settings/ui`, `sdui/render` (about 8,000 lines of server web code) | A bundle only works inside this one web app, at this one version |
| Type copies in the server | `internal/dvd`, `internal/bluray`, `internal/cd`, `internal/tuner` | The server compiles a copy of each module's types |
| Module-only host calls | `/host/v1/discs/*`, `/cds/*`, `/tv/guide/*` | The host has APIs that exist for one module |
| Module ids in generic code | About 25 places in Go, 30 in the web app | The server knows modules by name |
| One host only | Every module expects WittyMediaServer behind `/host/v1` | There is nothing else to run it on |

The extension points and shared-feature registry from API 7 are the right base and are kept. What API 7 didn't
cover is the web dependency, the `builtin` modules, and a second host.

## The design

### One contract, two hosts

```
            module (its own repo, its own release)
      Go service ── host.Client ──┐        ┌── register(host) ── web part
                                  │        │
                         /host/v1 + web host contract
                                  │        │
          ┌───────────────────────┴────────┴───────────────────────┐
   WittyMediaServer                                     standalone host (WittyModule kit)
   accounts, libraries, transcoder,                     one app around one module: a small
   apps, store, registry, guards                        account store, a folder library,
                                                        FFmpeg, settings, jobs, the web shell
```

The contract is the only thing both sides share, and it lives in WittyModule. The server is one implementation of
it. The kit's standalone host is the second, and keeps the contract honest: a host call that only makes sense in
WittyMediaServer is a sign the call belongs in the module.

### Go: the host package is the whole server

- `host.Client` stays an HTTP client of `/host/v1`. Everything a module needs from a server is there, with a
  version per host feature (`host`, `http`, `web`, `sdui`, `ext`, `features`, and from here `data`, `media`,
  `transcode`, `notify`, `jobs`).
- The module-only calls go: `/discs/*` becomes `disc.analysis`, `/cds/*` becomes `music.discid`, `/tv/guide/*`
  becomes `tv.guide.ingest`, each a shared feature of the module that owns the data (as API 7 planned).
- **New general host features the moves need:** `transcode` (hand the host an input, get a stream back, with the
  host's encryption guards applied to every input), `media` (open an item's file for reading, with the person's
  access checked), and `events` already there (`scan.finished`, `user.deleted`).
- The server's type copies go. Where the server must read a module's answer (only the encryption guards), it reads
  its own structure with its own code, as it already does for discs.

### Web: a kit package, not the server's web app

- New package **`@wittywilla/module-kit`**, published from WittyModule (`kit/web`): the API client, the app state
  hooks, the common components, icons, the settings UI, the spec page, the SDUI renderer and the look tokens.
- These are **moved** out of `web/src` into the package. The server's web app depends on the package like every
  module does. The design stays the same on every platform: the package *is* the design system.
- A bundle lists `@wittywilla/module-kit` as a peer dependency with a range, and gets it from its host at run
  time (import map), so a module ships no copy of React or the kit.
- `@wms/app/*` is removed, and `wittymodule check` refuses a bundle that names it.

### The standalone host (`wittymodule/standalone`)

A small Go package and a command:

```bash
wittymodule run --standalone ./my-module
```

- Implements `/host/v1` for one module: a local account store (one owner, optional more people), a folder library
  with a light scanner (kinds the module declares), FFmpeg found or bundled, settings in a file, the job runner,
  events, notifications as local notices.
- Serves the module's web part inside a minimal shell built from `@wittywilla/module-kit`, and its SDUI pages.
- `wittymodule pack --app` turns it into a desktop app (macOS, Windows, Linux) for that module. Mobile follows
  later through the WittyMediaClient shell drawing one module's SDUI.
- Shared features a module `uses` are optional in standalone unless the module bundles the provider; a required
  one makes `pack --app` fail and says which.

### Built-in modules

The `builtin` delivery goes. Each name becomes one of two things:

- **Host core**, not a module: video, audio and library playback that every module stands on. WittyVideo and
  WittyAudio stop being listed as modules.
- **A real module** in its own repository: WittyChannels joins WittyTV (library channels are WittyTV's);
  WittyShorts and WittyPodcasts move out after WittyTV.

### Conformance

The kit's conformance suite starts a module on the standalone host and on a test WittyMediaServer, and runs the
same checks against both: install, hello, every declared route, every extension point, jobs, data in and out,
backup and restore, uninstall leaving nothing behind. A module is independent when it passes both.

## The work, in order

Every step below is part of **one release, 0.10.0-alpha** (see the [roadmap](ROADMAP.md)). Each step is its own pull request in the repository named, against `alpha` once 0.9.5-alpha is out and the release-channel branches exist; nothing ships until all of them are in.

| Step | Repository | What | Done when |
|---|---|---|---|
| **K1** | WittyModule | `kit/web` package `@wittywilla/module-kit`: move the components modules import today out of the server's `web/src`. Server web app depends on it | Server builds and its suites pass with the package; no file is in both places |
| **K2** | WittyModule | `standalone` host and `wittymodule run --standalone`; conformance suite runs a module on it | `template/wittyhello` passes the suite on the standalone host |
| **K3** | WittyModule, server | `wittymodule check --independent`; host features `media`, `transcode`; `builtin` delivery removed | The server lists no `builtin` module; the check runs in every module's CI |
| **M1** | WittyPlay | The proof: replace every `@wms/app/*` import, move the leftovers (`wittyplay.*` ops, continue playing) out of the server, pass the suite on both hosts, `pack --app` builds | WittyPlay runs as its own desktop app |
| **M2** | WittyTV (new repo) | The TV0 to TV7 move from [MODULE-API7.md](MODULE-API7.md#wittytv-the-move-one-step-at-a-time), straight into this form, with WittyChannels folded in | `internal/channels`, `internal/livetv` (but the HLS gate), `internal/tuner` (but `mpegts`) and `web/src/pages/tv` are gone |
| **M3** | WittyDisc, WittyDVD, WittyBluray | Disc page, remote, tray, `disc.analysis`, `disc.playback`; type copies deleted | The server holds only the guards |
| **M4** | WittyCD, WittyInk and readers, WittyPhotos, WittyTuner, WittyRigs, WittyCouch | Same pattern, one at a time | `check --independent` passes for every module |
| **M5** | server | Delete every module id from generic code; capabilities, parental switches, backup parts, log topics from manifests | A search for module ids in `internal/` and `web/src` finds only tests and `known.json` |
| **A1** | WittyMediaClient | Apple and Android draw every extension point with general components; a one-module shell for standalone mobile apps | An app holds no code for one module |

K1 and K2 don't depend on each other and can run at the same time. M1 needs both. M2 (WittyTV) comes next and is
the main line (decided 2026-12-15). M3 and M4 run in the background alongside it, one module per session.

The WittyMediaClient apps keep working at every step: paths they call move with the module in the same
coordinated change, as in the API 7 plan.

## Decisions

1. ~~One break or two~~ **Decided:** one break. API 7 (PR #1088, WittyModule#36) and this plan are module API 7,
   in 0.10.x. `minServer` for every module becomes `0.10.0-alpha`.
2. **The web package's name and home:** `@wittywilla/module-kit`, built from WittyModule's `kit/web`, published to
   npm (public, so third-party modules can use it) — or to GitHub Packages.
3. **WittyVideo and WittyAudio as host core** (they stop being listed as modules), and WittyChannels folded into
   WittyTV.
4. **The standalone desktop app** is the first target; mobile standalone apps come after A1.
