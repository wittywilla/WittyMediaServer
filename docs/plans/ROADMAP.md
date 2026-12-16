# WittyMediaServer: the roadmap for 0.10.x

> **Status on 2026-12-15**
>
> **Now:** 0.9.5-alpha, the last 0.9.x release (the WittyTV fixes and stragglers, on module API 6).
>
> **Next:** the 0.10.x series, built around one goal: **modules that are truly independent**, on a rebuilt module
> system (module API 7), with a real SDK for anyone who wants to make one.
>
> This replaces the roadmap of 2026-11-02, which planned 0.6.3 to 0.8.0. Those releases are history: see the
> [changelog](../../CHANGELOG.md). Their unfinished features are carried into the lists below, or into the module
> that now owns them.

---

## The direction

The owner, 2026-12-15:

- "Start on the now TRULY independent modules… not have their code residing in the WittyMediaServer project, but
  have everything in an independent way… make everything able to be easily ported into its own standalone app."
- "Don't be afraid to make things even more robust, or rebuild how we implement modules in general if that would
  allow us more of an ability for developers to make their own modules. Make a module SDK as well… The SDK needs a
  CLI and basic GUI." SDUI gets an SDK too.
- "We need strict 'no backwards compatibility' standard for all work on 0.10.x… Change things DRASTICALLY if you
  need to… rebuild stuff to be better if that's the best option!"

So 0.10.0-alpha, one huge release, is all Rust (see [Everything in Rust](#everything-in-rust-in-0100-alpha)) and has
three aims, in this order:

1. **The platform:** a module system that's robust, safe for third-party code, and the same for every module, with
   an SDK good enough that someone outside the project can make a module without asking us anything.
2. **Every module out of the server:** the server holds only what every module shares (accounts, libraries,
   playback, the transcoder, the guards, the store, the apps' contract), and nothing that belongs to one module.
3. **Modules as their own apps:** any module can be packaged as a standalone app, because the server is just one
   host of the module contract.

**What that means for everything else:** a feature that belongs to a module is planned, tracked and released in
that module's repository, not here. This roadmap covers the platform, the server and the apps. Each module's own
roadmap moves into its repository during 0.10.x (step R2 below).

---

## Where things stand (2026-12-15)

| Piece | State |
|---|---|
| WittyMediaServer | 0.9.4-alpha published; 0.9.5-alpha being finished |
| Module API | 6 (web host 5, sdui 8, host 2). API 7's extension points and shared features are built in unmerged pull requests (#1088, WittyModule#36) and move to 0.10.x |
| Modules | About 25 repositories, all on API 6 with `minServer` 0.9.0-alpha. About 52,000 lines of module code are still in the server, WittyTV alone about 27,000 |
| Branches | Hundreds of stale branches across the repositories; a clean-up and a common set of GitHub settings are under way |
| Plans | [INDEPENDENT-MODULES.md](INDEPENDENT-MODULES.md) (the target), [MODULE-API7.md](MODULE-API7.md) (inventory and extension points), and the module system and SDK designs being written now (`MODULE-SYSTEM-0.10.md`, `SDUI-SDK-0.10.md`) |

---

## The release train

```
0.9.5-alpha ──► 0.10.0-alpha ─────────────────────────────────────────────► 0.10.1, 0.10.2, … ──► … ──► beta ──► stable
last 0.9.x      THE SHIFT, in one release, all in Rust: the server,         features, on the     when the
(Go, API 6)     every module, both SDKs and WittyMediaClient; the rebuilt   new platform         gate is met
                module system; every module out of the server; modules
                as their own apps; the ecosystem's foundations
```

**0.10.0-alpha is one huge release.** The whole shift ships at once, as a single break: a new module system, every
module independent, and the tools for anyone to make one. Nothing of it trickles out in patches. The patch releases
after it (0.10.1-alpha, 0.10.2-alpha and on) carry **other features**, built on the new platform.

While 0.10.0-alpha is being built, its work lands on `testing` and is promoted to `nightly`, whose nightly builds
anyone can try; it reaches `alpha` when it ships. A stage below is a milestone inside the release, not a release of its own.

### 0.9.5-alpha: finish 0.9.x

The last release on module API 6. The WittyTV pull requests (squeeze-back credits, phone layout, channel logo,
logo variants, drawn logos), their WittyMediaClient and WittyPlay partners, and module API version clean-up in
text. Nothing from 0.10.x goes in.

After it ships, the branches change in every repository (the owner, 2026-12-15): **`testing` → `nightly` →
`alpha`**. New work goes to `testing` by pull request; `nightly` is promoted from it and builds the nightly releases;
what has proved stable goes to `alpha`, the default branch, where alpha releases are tagged. `v0.9.0-alpha`, `main`
and `master` go. `beta` and `stable` exist as empty placeholders until there's a beta.

### 0.10.0-alpha: the shift

Ships when every stage below is done and every app, module and store entry is ready for it. A server on module
API 7 runs no API 6 module, so all of it lands together.

#### Stage 1: the platform, in Rust

The Rust server, the Rust SDKs and the Rust client's foundations are built here, side by side with the contracts
they share.

| Area | What |
|---|---|
| **Module system, rebuilt** | One package model and one manifest with a published schema, in place of five delivery kinds. The host API (module to host) and module API (host to module) are written as OpenAPI, which is the source of truth. Capability permissions that an administrator agrees to at install, and per-module tokens with narrow scopes: a module never sees anyone's session. A supervisor with health checks, restarts, crash-loop protection, resource limits and metrics. Custom views run isolated from the app, with declarative SDUI as the default UI. Design: `MODULE-SYSTEM-0.10.md` |
| **API 7 extension points and shared features** | Menus, actions, player controls, jobs, `provides`/`uses` with versions, from [MODULE-API7.md](MODULE-API7.md), rebased onto the rebuilt system |
| **The module SDK** | The `witty` CLI (`new`, `dev`, `check`, `test`, `build`, `pack`, `sign`, `publish`, `doctor`, `logs`, `app`) and **Studio**, a basic GUI built on the same engine. Go and TypeScript SDKs generated from the schemas. A dev host with hot reload, and a conformance suite that runs a module on more than one host |
| **The SDUI SDK** | One versioned schema with generated builders, a validator and linter (accessibility, focus and TV rules included), golden fixtures that the web, Apple and Android renderers all pass in CI, a previewer for phone, tablet, TV and desktop, and generated docs. Part of the same `witty` CLI and Studio. Design: `SDUI-SDK-0.10.md` |
| **The shared UI kit** | The components modules use, moved out of the server's web app into a published package that the server's web app uses too. `@wms/app/*` imports are gone |
| **The standalone host** | The second host of the contract, in the SDK. It's what `witty dev` and `witty app` run on |
| **The apps** | The web, Apple and Android apps draw every extension point with general components, and talk to modules only through the new contract |
| **Built-in modules** | The `builtin` delivery goes. WittyVideo and WittyAudio become host core, not modules. WittyChannels is folded into WittyTV |
| **The proof** | The template module and WittyPlay are fully independent: nothing of theirs in the server, they pass conformance on both hosts, and WittyPlay builds as a standalone desktop app |

#### Stage 2: WittyTV leaves the server

Steps TV0 to TV7 from [MODULE-API7.md](MODULE-API7.md#wittytv-the-move-one-step-at-a-time), straight into the new
form: favourites, reminders and sets, then the guide (a shared feature WittyTuner uses), library channels, tuning
and live streams through the host's transcoder, DVR, and the rest. The server deletes `internal/channels`,
`internal/livetv` and `internal/tuner` (keeping the HLS gate and the MPEG-TS guard), and `web/src/pages/tv`.
WittyTV's carried-over features (live sync, full screen without retuning, languages and subtitles per viewer,
keep a title off channels, recordings in a series' folder) go into WittyTV's own roadmap.

#### Stage 3: the disc modules leave

WittyDisc takes the disc page, remote and tray. WittyDVD and WittyBluray offer `disc.analysis` and
`disc.playback` as shared features and take their presentation halves. The server's type copies go. The
encryption guards stay the server's and get stronger, not weaker.

#### Stage 4: everything else leaves

WittyCD (`music.discid`), WittyInk and the readers (`reader.kit`), WittyPhotos, WittyTuner, WittyRigs, WittyCouch,
WittyShorts, WittyPodcasts. Then every module id goes from the server's generic code: capabilities, parental
switches, backup parts, log topics, task types and notification kinds all come from manifests.
`witty check --independent` passes for every module.

#### Stage 5: modules as their own apps

`witty app` makes desktop apps (macOS, Windows, Linux) of WittyPlay and WittyTV first. A one-module shell in
WittyMediaClient for standalone phone and TV apps. What a standalone app may and may not do without a server is
written down.

#### Stage 6: the ecosystem's foundations

- A developer site generated from the schemas: every extension point, shared feature and SDUI component, with the
  template gallery.
- Third-party publishing: developer keys, a submission flow into the catalogue, and review rules.
- A stability and compatibility policy for the module API, written down ready for beta (see below).

**Order (decided 2026-12-15):** WittyTV first. Once stage 1 has proved the pattern with WittyPlay, stage 2 (WittyTV)
is the main line of work, and the smaller modules of stages 3 and 4 move in the background at the same time, one
module per session. Stages 5 and
6 can start as soon as the SDK's `app` and `publish` commands exist.

**Done when (the release gate):** first, **full feature parity** with the Go server and modules (owner, 2026-12-16):

> "get feature parity with the old go version of wittymediaserver and its modules. ensure we fully replace all go
> files with rust rewrites. I don't want any broken features or missing functionality. it's okay if it looks
> different, it matters if its there. including the different layout options."

- **Everything is there.** Every feature, setting, API, background job and module function of 0.9.x works in Rust.
  That includes every layout and view option. It may look different.
- **Nothing is dropped** without the owner's OK.
- **The inventory** is `PARITY.md`, generated from the Go code. Each row has a Rust owner and a test.
- **Zero `.go` files** remain in any repository, and CI counts them.

Then: the server, the client and every stock module meet their memory and CPU budgets on
the low-end reference profile, with the common features (browse, play with direct play or one transcode, live TV)
working there; nothing of any module is in the server; every stock module passes conformance on
both hosts and has an API 7 version in the store; WittyPlay and WittyTV build as standalone desktop apps; the web,
Apple and Android apps pass the SDUI conformance suite; and a module made only from the SDK docs by someone outside
the project installs and runs.

### Names (proposed 2026-12-15, for the owner to confirm)

The owner asked that the new SDKs and tools carry names that fit the Witty family. Products are `Witty<Thing>`,
Rust crates `witty-<thing>`, npm packages `@wittywilla/<thing>`.

| Name | What it is | Replaces the working name |
|---|---|---|
| **WittySDK** | The whole kit for making modules: the repository, the docs site, and everything below. WittyModule is renamed to it | WittyModule, "the module SDK" |
| **`witty`** | The command-line tool: `witty new`, `witty dev`, `witty test`, `witty screens …` | `wittymodule` |
| **WittyStudio** | The app for making modules (the GUI), built with the same Rust toolkit as WittyMediaClient | Studio |
| **WittyScreens** | The SDK for server-driven screens that every app draws the same: schema, crate `witty-screens`, linter, previewer, editor | the SDUI SDK, `witty-sdui` |
| **WittyHost** | The small host that runs one module on its own: behind `witty dev` and standalone module apps | the standalone host, the dev host |
| **WittyUI** | The shared components and look: crate `witty-ui` for the Rust apps, package `@wittywilla/witty-ui` for the web app and custom views | the UI kit, `@wittywilla/module-kit` |

"SDUI" stays the name of the technique in the docs; WittyScreens is the product.

### 0.10.1-alpha and on: features on the new platform

The incremental releases after the shift carry other features: the carried-over work below, in the order the owner
chooses, plus each module's own features, released from its own repository on its own schedule.

### Everything in Rust, in 0.10.0-alpha

**The owner, 2026-12-15:** "Let's make everything Rust now - with all the new sdks and such. Everything needs to be
rewritten in rust for the 0.10.x releases. Nothing left in GO even modules. Let's do it now instead of wait." And,
about the apps: "I want these apps to no longer use electron, and for them to be their own independent piece of
software. Keep this in mind with the new SDK stuff."

Every module and every app is rebuilt for 0.10.0-alpha anyway, so they're rebuilt once, in Rust, not twice. 0.10.0-alpha
ships with **no Go** in the server, the SDKs or any first-party module, and no Electron.

| Part | In Rust |
|---|---|
| **The server** | A new Rust server that implements the module API 7 contracts, the client API and the web app's API. It's written fresh to the new design, not translated line by line. The web app (TypeScript, in the browser) stays, served by it. Design: `docs/plans/RUST-SERVER.md` |
| **The module SDK** | The `witty` CLI, Studio, the dev and standalone host, the conformance suite, and the primary module SDK crates. TypeScript bindings stay for custom web views. The contracts stay language-neutral (OpenAPI and JSON Schema), so other languages remain possible for third parties |
| **The SDUI SDK** | Rust bindings as the primary ones, tooling in the `witty` CLI, and the previewer drawing with the client's own renderer |
| **Every first-party module** | Rewritten in Rust as it's rebuilt for API 7 and moved out of the server (stages 1 to 4) |
| **WittyMediaClient** | One Rust app for desktop (Windows, macOS, Linux, FreeBSD, KDE Plasma Bigscreen), Android and Android TV, iPhone, iPad and Apple TV. Its own native app with its own SDUI renderer, not a browser page in a frame. It replaces the Electron desktop app and the Swift and Kotlin apps, which are deleted. One native renderer means the same look everywhere, by construction. Design: `docs/RUST-REBUILD.md` in WittyMediaClient |
| **Studio's GUI** | Built with the same Rust UI toolkit as the client, not Electron |

Choices to make first, in those designs: the async runtime and HTTP stack, the database layer, FFmpeg and media
handling, the OS sandboxes, the UI toolkit, video and audio playback on each platform (hardware decoding, HDR,
subtitles, live streams), TV remotes and game controllers, accessibility with screen readers on every platform,
and packaging and signing for every store.

There's no compatibility layer for Go modules: no Go is left, and the project has no beta or stable release to
keep working.

---

## Carried over: platform, server and apps

These were on the old roadmap and are still wanted. They're for the 0.10.x patch releases after 0.10.0-alpha. Module features moved to their modules' own roadmaps (step R2).

| Area | What |
|---|---|
| Server | A hosted WittyRelay (free, no setup); local AI starting with photo recognition (a plan first); a minimum hardware document measured on a real Pi, an ARM NAS and for disc playback; a real sandbox on FreeBSD |
| Customisation | Library order, right-click menus, home rows, per-profile layouts and the rest of [library-navigation-customisation.md](design/library-navigation-customisation.md) not yet done |
| Apps | Native parity on Apple and Android; iPhone and iPad on real devices; webOS, Tizen and Roku (started or decided against); WittyMediaPlayer on macOS and Linux; WittyVisualizer in the native apps; a server build for Android TV boxes |
| Packaging | A combined Windows installer; hosted apt and dnf repositories; Arch, Flathub and the Snap Store; code signing on Windows and macOS (a purchase, the owner's call) |
| Real-world testing | Everything in [What hasn't met the real world](../ROADMAP.md#what-hasnt-met-the-real-world) |

---

## Housekeeping that runs alongside

| Step | What |
|---|---|
| **R1** | Repository clean-up: stale branches gone (with a backup first), one set of GitHub settings and rulesets in every repository, standard community files. Under way now |
| **R2** | Each module's plan moves from `docs/plans/modules/` into its own repository, as its roadmap. The server keeps only platform, server and app plans |
| **R3** | Old release plans (0.6.3, 0.7.0, 0.8.0) and finished QA passes are deleted from `docs/plans`; git history keeps them. Plans that are still live (designs, apps) get their status lines brought up to date |
| **R4** | [GITHUB-PRACTICES.md](GITHUB-PRACTICES.md) and [GAME-PLAN.md](GAME-PLAN.md) are rewritten for alpha, beta and stable branches and for how the work runs now |

---

## Beta, and what changes then

The beta gate stays as [beta-and-1.0.md](releases/beta-and-1.0.md) sets it: every feature the owner wants is at
least somewhat implemented. 0.10.x adds two rows to it:

- **The module platform is finished:** every module is independent, the SDK is complete and documented, and a
  module made only from the SDK by someone outside the project has been published.
- **A compatibility policy is written:** what a module API version promises and for how long. Until beta there is
  no backwards compatibility at all. From beta on, the policy applies.

---

## Standing rules for 0.10.x

1. **No backwards compatibility, strictly.** Alpha only, no beta or stable yet, so nothing old has to keep working.
   No legacy paths, aliases, shims, fallbacks or downgrade paths. Every consumer (server, web app, modules, Apple
   and Android apps) moves to the new way in the same step.
2. **Rebuild when that's better.** Don't design around what old code relied on. A drastic change is fine when it
   gives the better result.
   That includes the UI. The owner, 2026-12-15: "Adjusting UI to make more sense can also be a part of this.
   Adjusting things based on knowledge of how to do something better is also okay." The rebuilt apps and pages
   aren't copies of today's screens: where a screen, flow or wording could make more sense, change it, keeping
   the same look on every platform.
3. **Modules own their code** ([MODULARITY.md](../../MODULARITY.md)). Move, don't copy. One way in for every
   module, ours or anyone's.
4. **Robust to an industry-leading standard.** Every platform piece is measured against mature plugin ecosystems,
   tested on every platform, and documented from its schemas.
5. **Security first.** Third-party code gets the least it needs, by declared permission. Encrypted media stays
   refused, with no extension point for it.
6. **The same on every platform.** Shared UI is drawn identically by every app.
7. **Efficient enough for a garbage PC: a MAJOR priority.** The owner, 2026-12-15: "A MAJOR priority is going
   to be memory management and the ability for things to run on lower end hardware with ease. The rust rewrite
   needs to be efficient as all hell to ensure even a garbage PC is able to run most of the features we offer."
   Every part has a memory and CPU budget, measured in CI on a low-end reference profile (a few cores, little RAM,
   no GPU, a slow disk). Idle costs next to nothing: modules start on demand and stop when idle. Work streams
   instead of loading whole files, buffers are bounded, and caches have limits. Heavy work (transcoding, scanning)
   degrades gracefully instead of failing. A change that breaks a budget doesn't merge.
8. **No copyrighted names** of media, products or brands in code, docs, commits, pull requests or fixtures.
9. **Licences:** the server and modules AGPL-3.0-or-later, client apps GPL-3.0-or-later, third-party licences
   shown.
10. **Work on GitHub, cleanly:** a branch and pull request per change, green CI before merging, release tags only
    from the Release workflow, and branches deleted once merged.
11. **Rust everywhere.** The server, the SDKs, every first-party module and WittyMediaClient are Rust. The browser
    web app stays TypeScript. No Go, no Electron.

---

## Decisions waiting for the owner

1. **The names:** confirm or change the proposed WittySDK, `witty`, WittyStudio, WittyScreens, WittyHost and WittyUI
   ([Names](#names-proposed-2026-12-15-for-the-owner-to-confirm)).
2. **Custom views isolated in frames for every module, ours included** (proposed: yes, one way in for everyone).
3. **WittyTV's data on the move:** a clean start, or a one-time import of channels, recordings and favourites
   (recordings are files people keep).
4. **Modules' default branch:** `main` or `master`, to match the server's stable branch.
5. ~~The order of the stages~~ **Decided 2026-12-15:** WittyTV first, with the smaller modules moving in the
   background alongside it.
6. **The order of features for 0.10.1-alpha and on**, from the carried-over list.
7. **The Rust choices:** the client's UI toolkit and playback stack (`docs/RUST-REBUILD.md` in WittyMediaClient), and
   the server's stack (`RUST-SERVER.md`), once they're written.

---

<sub>Roadmap for 0.10.x, written 2026-12-15. A plan, not a promise.</sub>
