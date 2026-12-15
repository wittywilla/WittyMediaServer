# The module system of 0.10.x: module API 7 and the Witty SDK

For the owner and every session working on modules, the server, the apps or the SDK. This is the design of
module API 7 as it ships in WittyMediaServer 0.10.x. It builds on and replaces the delivery parts of
[INDEPENDENT-MODULES.md](INDEPENDENT-MODULES.md) and [MODULE-API7.md](MODULE-API7.md). Their goals (no module code
in the server, every module in its own repository, every module able to run as its own app, extension points and
shared features) all stand. What changes is **how** a module is built, shipped, run, isolated and checked.

**The brief (owner, 2026-12-15):** "Don't be afraid to make things even more robust, or rebuild how we implement
modules in general if that would allow us more of an ability for developers to make their own modules. Make a
module SDK as well. This needs to actually be robust… The SDK needs a CLI and basic GUI." And: "Change things
DRASTICALLY if you need to… rebuild stuff to be better if that's the best option."

**The rules it is held to:** strict no backwards compatibility in 0.10.x (no shims, aliases or legacy paths; every
consumer moves in the same step), the same look on every platform, nothing in the server that only one module uses,
and third-party modules built exactly as first-party ones.

- [Summary](#summary)
- [What is wrong with module API 6 and the first API 7 draft](#what-is-wrong-today)
- [1. One package model](#1-one-package-model)
- [2. The contract: schemas first](#2-the-contract-schemas-first)
- [3. Transport](#3-transport)
- [4. Capabilities, consent and tokens](#4-capabilities-consent-and-tokens)
- [5. The supervisor](#5-the-supervisor)
- [6. The OS sandbox](#6-the-os-sandbox)
- [7. UI: SDUI first, isolated custom views](#7-ui-sdui-first-isolated-custom-views)
- [8. Data, migrations, backup and uninstall](#8-data-migrations-backup-and-uninstall)
- [9. Events](#9-events)
- [10. Extension points and shared features](#10-extension-points-and-shared-features)
- [11. Packaging, signing and publishing](#11-packaging-signing-and-publishing)
- [12. The dev host and the standalone host](#12-the-dev-host-and-the-standalone-host)
- [13. Conformance](#13-conformance)
- [14. The SDK: CLI, Studio, generated SDKs](#14-the-sdk-cli-studio-generated-sdks)
- [15. Versioning](#15-versioning)
- [16. Compared with mature plugin ecosystems](#16-compared-with-mature-plugin-ecosystems)
- [17. The work, in order](#17-the-work-in-order)
- [18. Decisions for the owner](#18-decisions-for-the-owner)

---

## Summary

| Area | API 6 / first API 7 draft | 0.10.x (this design) |
|---|---|---|
| Shape of a module | Five delivery kinds (`helper`, `program`, `web`, `library`, `builtin`); services ride on helpers | **One package**, one manifest (`witty.json`), with optional parts: processes, UI documents, views, assets, migrations |
| Contract | Go structs matched by field name; prose docs | **JSON Schema 2020-12** for the manifest and **OpenAPI 3.1** for both APIs, published, versioned, the source of truth |
| SDKs | Go only, hand-written | **Generated** Go and TypeScript SDKs, plus thin ergonomic wrappers; any language can generate its own |
| Transport | Line-delimited JSON over stdin/stdout, one call at a time; a TCP service with a shared secret | **HTTP/1.1 and HTTP/2 over a Unix socket** (Windows: AF_UNIX), both directions, concurrent, streaming, WebSocket |
| Permissions | `mayHave`, a hard-coded list of our module ids; anyone else gets nothing | **Capabilities** declared in the manifest, each with a reason, **consented by an admin at install**, enforced on every Host API call by **scoped, short-lived tokens** |
| Processes | Started by the module manager, ad hoc restart | A **supervisor**: on-demand start, readiness and liveness, restart with backoff, crash-loop disable, resource limits, deadlines, structured logs, metrics |
| Sandbox | Per-module exceptions in server code | One policy compiled from the consented capabilities, per OS (Linux namespaces + Landlock + seccomp + cgroups; macOS Seatbelt; Windows AppContainer + Job objects); network by **host-name allowlist through an egress proxy** |
| Web UI | Bundles run inside the web app's JS realm, share its React, import ~130 `@wms/app/*` internals, receive the person's session token | **SDUI by default**, drawn natively by every app. Custom views run in a **sandboxed, opaque-origin iframe** with a typed **postMessage bridge** and a **view token** that can only call the module's own routes |
| Data | `data.store: sqlite`, backup part names | Each module owns a data folder and declares its data; **migrations** are numbered, run before activation, with a **snapshot and automatic rollback**; backup, export and uninstall read the declaration |
| Events | A long-poll `GET /events` | Typed events in the OpenAPI `webhooks` section, **pushed** to the module, at-least-once with ids, and module-emitted events with schemas |
| Extension points | Typed in Go (`extend.go`) | Same points, **typed in the manifest schema**; shared features carry **their own OpenAPI document** |
| Signing | Ed25519 over the manifest; catalogue signature | Ed25519 over a **digest of every file** in a reproducible package, a publisher key with rotation statements, catalogue countersignature, optional Sigstore keyless provenance |
| Second host | Planned | The SDK's **dev host** is the standalone host: same Host API, one binary, used by `witty dev`, `witty test` and `witty app` |
| Tools | `wittymodule` (check, pack, sign, bump, catalogue) | **`witty`** CLI (new, dev, check, test, build, pack, sign, publish, doctor, logs, app, explain, schema, sdui) with `--json`, stable exit codes and error codes, plus **Studio**, a local GUI on the same engine |

---

## What is wrong today

Measured on `refs/remotes/origin/modularity-extension-points` (server PR #1088) and WittyModule's
`modularity-extension-points` (PR wittywilla/WittyModule#36). Each finding was checked against the code.

**Confirmed from the brief:**

1. **Five delivery kinds.** `manifest.go` defines `helper`, `program`, `web`, `library`, `builtin`. A service is not a
   kind: it is a helper whose first pipe call (`service`, `service.MethodStart`) answers with a TCP address and a
   token. The server branches on delivery in `internal/modules/manager.go` (lines 563, 672, 765). Every new
   capability has to be taught to each kind.
2. **Web bundles share the server's realm and session.** `web/src/moduleHost.ts:65` hands every bundle
   `token: getToken`, the signed-in person's own session token. A bundle can therefore do anything the person can,
   including an administrator's account changes. Bundles share the app's React instance and import its internals
   (`kit/web/app-exports.json`, about 130 names), so any refactor of the web app is a breaking change for every
   module, and a bundle can break the app around it.
3. **The contract is Go types.** `service/wire.go` serialises by reflecting on Go struct fields, including
   unexported ones ("hidden fields"), and `service.Call(recv, back, args)` mirrors Go method calls. There is no
   schema a non-Go tool can read, so there are no clients for other languages and version drift is found at run time.
4. **Helpers are pipes, one call at a time.** `protocol.go` is line-delimited JSON with a blob side channel; a slow
   call blocks every other call to that helper.
5. **Permissions are a list in server code.** `internal/modules/service.go:381` `mayHave` names seven of our module
   ids. Its comment is explicit: "a fork or anyone else's gets none of these." A third-party module **cannot** be
   given network, programs, devices or data at all. That alone makes the ecosystem closed.
6. **Services are Go in practice.** `service.Main` is the only implementation of the service side.

**Found in this review:**

7. **A service reaches the host over TCP**, so a sandbox that allows "only the host" has to allow the network:
   `serviceReachesHost` (`service.go:393`) gives the disc modules' services the network for that reason.
8. **One shared secret per service start** (`X-Witty-Service-Token`) and one host token per module: no scoping per
   person, per call or per capability. A module acting for a person is trusted to say who the person is.
9. **Module-only Host API calls** remain: `/host/v1/discs/*`, `/cds/*`, `/tv/guide/*` (`host_api.go:82-90`).
10. **No capability consent anywhere.** Permissions are granted silently if listed; the admin never sees a list of
    what a module may do before it runs. Network hosts are shown, but not enforced on any platform.
11. **Events are a long poll** (`GET /host/v1/events`): missed while a module is down, no ids, no replay.
12. **The OS sandbox code is per module**, partly in `internal/hostsandbox` (written for game cores), partly in the
    stream package, partly in `forklimits_*`. No single policy is derived from a manifest.
13. **Process lifecycle is ad hoc**: idle stop asks `service.busy`; there is no readiness probe, no crash-loop
    detection, no per-module resource budget, no metrics per module.
14. **Two manifests plus SDUI** (`module.json`, `integration.json`, `sdui.json`), with overlapping fields (`pages`
    in `module.json` and in `sdui.json`; `libraries` in `module.json` and `scan.libraryKinds`), each with its own
    format version.
15. **Packages are not reproducible** and signatures cover the manifest, not every file, so two packs of the same
    source differ and a release can't be verified from source.
16. **No conformance suite outside Go tests**, and nothing that checks a module against a second host.
17. **The CLI has no machine-readable output** or stable exit codes, so CI parses text.
18. **Module ids in generic code** (about 25 places in Go, 30 in the web app), as the API 7 inventory found.

---

## 1. One package model

A **module** is one package. It has one manifest, `witty.json`, at its root, and any of these parts:

| Part | What it is | Replaces |
|---|---|---|
| `processes` | Zero or more programs, each a separate OS process with its own sandbox and capabilities. All speak the same Module API (OpenAPI) on a Unix socket | `helper`, `program`, service-on-helper |
| `ui` | SDUI documents: pages, navigation, settings, home rows, sources, actions (schema owned by the SDUI SDK, version 9) | `sdui.json` |
| `views` | Custom views: static web apps run in an isolated frame (section 7) | `web` bundles, `web.routes` |
| `extends` | Contributions to the host's extension points (section 10) | `extends`, `web.cards/players/readers/…` |
| `provides` / `uses` | Shared features (section 10) | same names, now with schemas |
| `data` | Data folder, migrations, backup class, uninstall rule (section 8) | `data`, `dataFormat`, `lifecycle.uninstall` |
| `permissions` | Capabilities with reasons (section 4) | `permissions`, `mayHave`, `network.hosts` |
| `assets`, `locales` | Icons, images, strings | scattered |

There are no delivery kinds. A module with no processes is a UI-only module (SDUI pages calling host features). A
module with one long-running process is today's service. A module with a long-running main process and a strictly
sandboxed parser process with no network and no data (`processes.parser`, `run: "on-demand"`) is today's
helper-plus-service, now with **one** way to talk to both. A one-shot program is a process with
`run: "on-demand"` and an idle timeout of zero.

`library` is not a delivery: a library is an SDK package (Go module or npm package) and never reaches a server.
`builtin` goes, as INDEPENDENT-MODULES.md decided: video and audio playback become host core and stop being listed as
modules.

**The manifest** (full schema: `schemas/7/manifest.json`, `$id`
`https://schemas.wittymediaserver.com/module/7/manifest.json`):

```json
{
  "$schema": "https://schemas.wittymediaserver.com/module/7/manifest.json",
  "id": "wittyhello",
  "name": "WittyHello",
  "version": "1.0.0-alpha",
  "publisher": "wittywilla",
  "license": "AGPL-3.0-or-later",
  "repo": "wittywilla/WittyHello",
  "status": "stable",
  "api": "7",
  "server": ">=0.10.0-alpha <0.11.0",
  "summary": "Says hello: the template every module starts from.",
  "permissions": [
    { "capability": "library.read", "why": "Greets you by the title you last added." },
    { "capability": "notify", "why": "Sends a hello when a scan finishes." }
  ],
  "processes": {
    "main": { "run": "on-demand", "idleStop": "5m", "limits": { "memory": "128MB" } }
  },
  "ui": { "documents": ["ui/*.json"] },
  "extends": {
    "menus": [{ "id": "wittyhello", "menu": "account", "label": "Say hello", "icon": "wave", "run": { "call": "hello.say" } }]
  },
  "events": { "subscribe": ["library.scan.finished"] },
  "data": { "format": 1, "backup": "settings", "uninstall": "ask" }
}
```

Rules every tool checks (codes WM1xxx): a stable id (`^[a-z][a-z0-9]{1,63}$`), semantic versions with a channel
pre-release (`-alpha`, `-beta`, none), a server range that names a 0.10 series only, every file named exists, every
`call` names an `operationId` in the module's own API document, every capability is known, every extension point is
known and its target exists.

## 2. The contract: schemas first

The contract is four machine-readable documents, published in the SDK at `schemas/7/` and on
`https://schemas.wittymediaserver.com/module/7/`:

| Document | Format | Direction | What it holds |
|---|---|---|---|
| `manifest.json` | JSON Schema 2020-12 | — | `witty.json` |
| `host-api.json` | OpenAPI 3.1 | module → host | library, items, settings, secrets, notify, jobs, store, media, transcode, users (redacted), features, events (emit), logs |
| `module-api.json` | OpenAPI 3.1 | host → module | lifecycle (install, upgrade, migrate, enable, disable, uninstall, backup), health, ready, jobs, scan hooks, UI sources and actions, feature calls, events (as `webhooks`) |
| `view-bridge.json` | JSON Schema 2020-12 | view ⇄ host | the postMessage protocol for custom views (section 7) |

A module also has **its own** OpenAPI document, `api.json`, for the routes it serves to apps (the old
`integration.json` `http`). The host mounts them at `/api/modules/<id>/…` after its own checks. Each operation
carries the old route flags as extensions: `x-witty-auth` (`user`, `admin`, `ticket`), `x-witty-item`,
`x-witty-plays`, `x-witty-stream`, `x-witty-confirm`, `x-witty-limits`. Apps and other languages can generate a client
for any module from its `api.json`.

**Source of truth.** The documents are written by hand and reviewed; Go and TypeScript types are **generated** from
them (`witty gen`), and a golden test fails if the checked-in generated code differs from what the generator makes.
Nothing goes the other way. The server implements the Host API by importing the generated Go server interface, so a
host that drifts from the schema does not compile.

**Every operation is annotated** with `x-witty-capability` (which capability its token must carry) and
`x-witty-since` (the API minor it arrived in). The conformance suite and the token checker read the same annotation.

**Errors** are RFC 9457 `application/problem+json` with a `code` (`WM…` for the platform, the module's own codes for
modules) and a `fix`, everywhere.

## 3. Transport

Both directions are **HTTP over a Unix domain socket** (Go and Node support AF_UNIX on Windows 10 1803 and later):

- The host listens on `<runtime>/host.sock` and gives each process its path in `WITTY_HOST_SOCKET`.
- Each process listens on the socket path the host gives it in `WITTY_MODULE_SOCKET` (inside its own runtime folder,
  which only that process and the host can open). It must answer `GET /.well-known/witty/ready` within its start
  deadline.
- HTTP/1.1 with keep-alive and h2c, so calls overlap, answers stream, and a person's WebSocket is passed through.
- No TCP, so the OS sandbox can deny every network socket to a process that has no `network` capability and it can
  still reach the host. This deletes `serviceReachesHost`.
- Large bodies stream; there is no blob side channel.

A remote module (on another machine) is out of scope for 0.10.x; the same API over HTTPS with mutual TLS is the
obvious extension.

## 4. Capabilities, consent and tokens

**Capabilities** are named, versioned grants in a published catalogue (`schemas/7/capabilities.json`). Each says what
it allows, its risk (`low`, `medium`, `high`), and the Host API operations and OS resources it opens. The first set:

| Capability | Risk | Opens |
|---|---|---|
| `library.read` | low | items, libraries, facets, images (as the person, or library-wide for jobs) |
| `library.write` | medium | edit items, held libraries, posters, rescans |
| `media.read` | medium | open an item's files for reading (person's access checked) |
| `transcode` | low | hand the host an input, get a stream back (encryption guards applied by the host) |
| `notify` | low | send notifications |
| `jobs` | low | report progress, schedule declared jobs |
| `store` | low | the host key-value store for this module |
| `data` | low | a data folder of its own (read-write) |
| `users.read` | medium | account names and avatars (never emails, never credentials) |
| `secrets` | medium | secrets an admin enters in the module's settings |
| `features.provide`, `features.use` | low | the shared-feature registry, for the names declared |
| `events.emit` | low | publish declared events |
| `network` | high | outbound connections, **only to the hosts listed** (`"hosts": ["api.example.com"]`) unless `"any": true` (shown in red) |
| `network.listen.lan` | high | listen on the LAN (casting, discovery) |
| `programs` | high | start other programs: only those listed, from the host's tool list (FFmpeg) or bundled in the package |
| `devices` | high | device classes listed (`tuner`, `gpu`, `optical`, `usb:<vid>:<pid>`) |
| `files.read` | high | read folders an admin picks at install |

**Consent.** At install, and at every upgrade that adds a capability or widens one, the admin sees each capability
with its risk and the module's own reason, and grants or refuses. A refused required capability refuses the install;
a refused optional one (`"optional": true`) installs without it and the module is told (`GET /v1/grants`).
Consent is stored per module with the manifest digest it was given for. An upgrade that widens grants is **downloaded
but not activated** until consent; nothing runs in the meantime with old code (no downgrades, no old versions). The
server has no list of modules: first-party modules ask and are consented exactly like any other.

**Tokens.** Every call to the Host API carries a bearer token minted by the host and checked on each call:

| Token | Who holds it | Scope | Lifetime |
|---|---|---|---|
| Process token | a module process | the module's granted capabilities, module-wide (jobs, scans) | 15 minutes, renewed over the socket (`POST /v1/token`) |
| Delegated token | a module process, per request | the **intersection** of the person's rights and the module's grants, bound to that person and that request | the request, at most 5 minutes |
| View token | a custom view's frame | only the module's own `api.json` operations (`x-witty-auth: user`) for that person, and the view bridge | 10 minutes, renewed through the bridge |
| Feature token | a provider, during a feature call | the caller's person, the feature's declared calls | the call |

Tokens are opaque to modules (HMAC-signed, `wtk_` prefix, key rotated at host start) so the format can change
without a contract change. The person's own session token never leaves the host's own apps. The host passes the
delegated token to the module in `Witty-Token` with each proxied request, and the SDK's wrapper attaches it to every
host call made while handling that request. The Host API refuses a call whose capability the token lacks with
`403 WM2003`.

## 5. The supervisor

One supervisor in the host runs every process of every module, driven by the manifest:

- **Start**: `run: "always"` at host start, `run: "on-demand"` on first call (a request, a job, an event, a scan
  hook, a feature call). Start deadline (default 10 s) for `ready`. Calls arriving during start wait, bounded.
- **Health**: `GET /.well-known/witty/health` every 30 s for `always` processes; three failures restart it.
- **Idle stop**: `idleStop` (default 5 m) with no call in flight and `busy: false` on the health answer.
- **Restart with backoff**: exponential, 1 s doubling to 5 min, with jitter, reset after 10 min healthy.
- **Crash-loop disable**: five crashes in 10 minutes disables the module, records why, notifies admins, and shows a
  "Try again" in the admin UI. A disabled module's extension points disappear from every app at once.
- **Resource limits** per process, defaults and caps by the host: memory, CPU share, process count, open files, disk
  quota of its data folder. Enforced by cgroups v2 (Linux), Job objects (Windows), rlimits plus a watchdog (macOS).
- **Deadlines**: every call has one (`x-witty-limits.time`, default 30 s; streams excepted), propagated as
  `Witty-Deadline` and enforced by the host.
- **Logs**: a process writes JSON lines (or plain text, wrapped) to stdout/stderr; the supervisor adds
  `module`, `process`, `version`, `request`, and keeps a ring buffer plus the host's log with a module topic.
  `witty logs` and Studio read the same stream.
- **Metrics**: per module and process: starts, crashes, restarts, uptime, calls and latency by operation, errors by
  code, memory and CPU. Exposed in the admin UI and on the host's metrics endpoint (OpenMetrics).
- **Upgrades** are blue-green: the new version's processes start and pass `ready` and `migrate` before the old ones
  are stopped; a failure leaves the old version running and reports why.

## 6. The OS sandbox

One policy, compiled from the granted capabilities, applied by the supervisor before the process runs:

| | Linux | macOS | Windows |
|---|---|---|---|
| Filesystem | Landlock (5.13+): read the package, read-write the data and runtime folders, read picked folders; fall back to a mount namespace | Seatbelt profile generated per process (`sandbox_init` with a compiled profile) | AppContainer with ACLs on the package, data and runtime folders |
| Network | network namespace with no interfaces unless `network`; with it, traffic goes through the host's **egress proxy**, which allows only the listed host names | Seatbelt denies `network*` except the host socket; with `network`, outbound only, through the proxy (`HTTPS_PROXY`), and a Seatbelt rule for the proxy's port | AppContainer without `internetClient` unless `network`; with it, the proxy |
| Syscalls | seccomp allowlist (from `hostsandbox`), `programs` adds `execve` | Seatbelt `process-exec` only for listed programs | Job object: no child processes unless `programs` |
| Resources | cgroups v2 | rlimits + watchdog | Job object limits |
| Devices | only the device nodes granted | IOKit rules for granted classes | device interface ACLs |

**Hostname allowlisting** cannot be done by an OS sandbox, which sees addresses. The egress proxy is how the
`network.hosts` list is finally **enforced**, on every platform, not only shown. SDKs set the proxy for their HTTP
clients; the sandbox makes the proxy the only route out.

Where a platform lacks a layer (Landlock on an old kernel), the host says so in the admin UI and in `witty doctor`,
and treats `high`-risk modules as needing a second confirmation there.

## 7. UI: SDUI first, isolated custom views

**SDUI is the default.** A module's pages, settings, menus, home rows and actions are SDUI documents (schema and
renderers owned by the SDUI SDK, wire version 9). Every app (web, Apple, Android, TV) draws them with its own native
components, the same way on every platform, and they need no code from the module in any app. Data comes from the
module's `ui.source` operation; actions call the module's operations by `operationId` (`{"call": "hello.say"}`) or
host actions (navigate, play, open a native screen). This covers almost everything modules do today.

**Custom views** are for what SDUI can't draw (a game canvas, an editor). A view is a static web app in the package
(`views/<name>/index.html`), and runs:

- in an **iframe with `sandbox="allow-scripts allow-forms allow-pointer-lock"` and no `allow-same-origin`**, so it
  has an **opaque origin**: no cookies, no storage of the app's, no access to the app's DOM or JS, on every server
  with no DNS setup. The answer carries `Content-Security-Policy: sandbox allow-scripts …; default-src 'self'`
  plus `connect-src` limited to the view endpoint, so a view can't call out to the internet unless its module has
  `network` and lists the host (then `connect-src` lists it too);
- on Apple and Android in a `WKWebView`/`WebView` with the same bridge, no app cookies, and navigation locked to the
  view;
- with its **own** framework and **own** copy of the UI kit (`@wittywilla/ui`, owned by the SDUI SDK; tokens and
  web components), so it looks like the host and breaks with nothing the host changes;
- talking to the host only through **`@wittywilla/view-bridge`**: JSON-RPC 2.0 over `postMessage`, messages typed
  by `view-bridge.json`, every message checked on both sides against the schema, the source window checked, and a
  per-frame channel set up with a `MessageChannel` port so nothing else on the page can speak on it.

Bridge calls (first set): `call` (an operation of the module's own `api.json`, made by the host with the view
token), `navigate`, `play`, `notify`, `theme` (current tokens, and a subscription), `size` (the frame asks for a
height), `close`, `token` (renew). The host never gives a view the person's session.

This deletes `moduleHost.ts`'s `token`, the `@wms/app/*` exports, `kit/web/app-exports.json`, the shared React, and
`web.cards/players/readers/takeover` as code hooks. Players and readers become extension points whose UI is a view
(section 10).

## 8. Data, migrations, backup and uninstall

- **Ownership.** Each module has `<data>/modules/<id>/` (the `data` capability), with `db/`, `files/`, `cache/`
  (never backed up) and `tmp/` (cleared at start). Modules that only need small state use the host `store`
  (key-value, per module, transactional, in the host's database) and need no data folder.
- **Migrations.** `data.format` is an integer. On upgrade from format A to B the host: stops the old processes'
  writes (`POST /v1/lifecycle/quiesce`), takes a **snapshot** (copy-on-write where the filesystem allows, otherwise a
  copy) of the data folder and the module's store rows, starts the new version's process in migrate mode, calls
  `POST /v1/lifecycle/migrate {from: A, to: B}`, and activates the new version only on success. On failure it
  restores the snapshot and the old version keeps running. Going to a lower format is refused (no downgrades).
- **Backup.** `data.backup` names a class: `settings` (small, always), `library` (with the library), `saves`
  (people's progress), `none`. The host calls `lifecycle/backup` (the module flushes and lists any extra paths),
  then archives the folder. Restore is the reverse with `lifecycle/restore`.
- **Export.** `data.export: true` adds an export button: the module's `lifecycle/export` streams a zip.
- **Uninstall.** `data.uninstall`: `ask` (default; the admin chooses), `keep`, `remove`. The host calls
  `lifecycle/uninstall`, revokes tokens and consent, removes every extension point, feature provision and job, and
  deletes the folder if removing. Conformance checks that nothing is left (section 13).
- **People leave.** `user.deleted` is an event every module with person data must handle; conformance checks it.

## 9. Events

- **Host events** are declared in `host-api.json`'s OpenAPI `webhooks` section with schemas: `library.scan.finished`,
  `library.item.added/changed/removed`, `user.created/deleted`, `playback.started/stopped`, `settings.changed`,
  `server.starting/stopping`. A module subscribes in `witty.json` `events.subscribe`.
- **Delivery** is a push to the module's `POST /v1/events` with an envelope `{id, type, time, source, data}` (CloudEvents
  field names), **at least once**: the host keeps a per-module outbox (bounded, 24 h) and retries with backoff; a module
  dedupes by `id`. A module that is stopped and `on-demand` is started for an event only if it subscribes with
  `"wake": true`; otherwise events wait in the outbox for its next start.
- **Module events**: `events.emit` lists the module's own event types with a JSON Schema each; other modules
  subscribe as `<module>.<event>`. Emitting goes through the host (`POST /v1/events`), which checks the schema.

## 10. Extension points and shared features

The API 7 extension points stay, each now a **typed section of the manifest schema** rather than Go types, and each
drawn by every app from `GET /api/extensions` with general components:

| Point | Manifest | Runs |
|---|---|---|
| Menus (account, add, admin) | `extends.menus` | `run.call`, `run.page`, `run.view` |
| Item and library actions | `extends.actions` | same, with item/library kind filters |
| Player controls | `extends.playerControls` | same |
| Jobs | `extends.jobs` | `POST /v1/jobs/{id}` on the module, scheduled by the host, shown in Tasks |
| Pages, navigation, settings, home rows | SDUI documents | drawn natively |
| Scan hooks | `extends.scan` | `/v1/scan/identify`, `/v1/scan/describe` on the module |
| Players and readers for a media kind | `extends.players`, `extends.readers` | a custom view, opened by the host's player shell |
| Setup steps | `extends.setup` | an SDUI page or a view |
| Library kinds, item kinds, parental features, log topics, notification kinds, task types, backup parts | `declares.*` | read by the host, no code; this deletes the static lists (`api_capabilities.go`, `parental.go`, `logging.go` categories…) |

**Shared features** keep the registry from PR #1088 (one provider per name, required uses cascade, reasons shown),
and gain a contract: a provider ships `features/<name>.json`, an **OpenAPI document** for that feature at a semantic
version. Consumers generate a client from the provider's published document (`witty gen feature disc.analysis@^1`).
The host checks calls against the provider's schema in dev and in conformance, and always checks the version range.
The calls planned in MODULE-API7.md (`disc.analysis`, `disc.playback`, `music.discid`, `tv.guide.ingest`,
`reader.kit`) are each written as such a document by the module that owns the data.

## 11. Packaging, signing and publishing

- **Package**: `<id>-<version>-<os>-<arch>.wmod` (a zip; `any-any` for a package with no native code). Contents:
  `witty.json`, everything it names, `api.json`, `SBOM.spdx.json`, `THIRD-PARTY-NOTICES.txt`, and
  `META-INF/DIGESTS` (SHA-256 of every file, sorted) plus `META-INF/SIGNATURE`.
- **Reproducible**: sorted entries, fixed timestamps (from `SOURCE_DATE_EPOCH` or the commit time), fixed modes, no
  extra fields. `witty pack` twice gives identical bytes; CI checks it.
- **Signing**: Ed25519 over `DIGESTS`, by the publisher's key. Publishers register keys in the catalogue; a key
  rotation is a statement signed by the old key. The catalogue countersigns accepted releases (a "listed" badge;
  first-party and third-party alike). Optional **Sigstore** keyless provenance from GitHub Actions (SLSA level 3)
  is recorded and shown when present.
- **Install checks**: digest of every file, publisher signature, catalogue countersignature (or an admin's explicit
  "install unlisted" with the publisher fingerprint shown), manifest schema, API and server range, consent.
- **Publishing**: `witty publish` uploads the packages to the module's GitHub release and opens the catalogue entry
  (a pull request to WittyModuleCatalog, as today), by channel (alpha, beta, stable) per RELEASE-CHANNELS.md.

## 12. The dev host and the standalone host

One implementation, in the SDK (`devhost`), of the whole Host API against local stores: a folder library with a
light scanner, a small account store, settings and secrets in a file, the job runner, the event outbox, the
supervisor (with the same restart and crash-loop rules), the token minting and capability checks, notifications as
local notices, and an SDUI shell plus the view frame. It is:

- **`witty dev`**: runs the module from source with hot reload (rebuild on change, restart the process, reload UI
  documents and views in place), and an inspector of every host call, event and log line (what Studio shows);
- **`witty dev --server http://localhost:PORT`**: the same, against a development WittyMediaServer instead (the
  server's dev-module install, with consent prompted in the terminal);
- **`witty test`**: the conformance suite's host;
- **`witty app`**: the standalone app. `witty app --pack` wraps the dev host, the module and a web shell into a
  desktop app per platform. Mobile standalone apps come after the WittyMediaClient shell work (A1).

The second host is what keeps the contract honest: a Host API call that only makes sense in WittyMediaServer is a
sign it belongs in a module.

## 13. Conformance

`witty test` runs the published suite (`conformance/`, versioned with the API) against a module on the dev host,
and with `--server` against a WittyMediaServer. Stages:

1. **Static**: manifest schema, every `call` resolves, `api.json` valid, SDUI documents (the SDUI SDK's
   `sdui/conform`), views have CSP-clean HTML, package reproducible.
2. **Lifecycle**: install with consent, ready within its deadline, health, enable, disable, upgrade (from a fixture of
   the previous format, if `data.format` > 1), migrate, backup and restore round trip, uninstall leaves nothing
   behind (no files, no store rows, no extension points, no jobs, no features).
3. **Contract**: every operation in `api.json` answers with a response that matches its schema for the declared
   statuses; every Module API operation the manifest implies is answered (jobs, scan hooks, sources, features, events);
   problem+json errors.
4. **Security**: a call without the needed capability is refused by the host; a view cannot reach the person's
   token; the process cannot open a socket without `network`, cannot write outside its folders (on platforms with
   the layer).
5. **Robustness**: the process survives a host restart, handles duplicate events, answers within deadlines, and stops
   cleanly on SIGTERM within 10 s.
6. **People**: `user.deleted` removes that person's data.

The suite's own results are a JSON report (`--json`) and JUnit XML (`--junit`) for CI. The **host** half of the suite
runs the other way round: a reference module exercises every Host API operation, and WittyMediaServer's CI runs it to
prove the server implements the schema.

## 14. The SDK: CLI, Studio, generated SDKs

**Home.** The SDK lives in the WittyModule repository (decision 1 proposes renaming it). Layout:

```
schemas/7/            manifest.json, host-api.json, module-api.json, view-bridge.json, capabilities.json
diag/                 the one diagnostic shape (WM codes; SD codes from the SDUI SDK)
jsonschema/           a dependency-free JSON Schema 2020-12 validator with line/column positions
openapi/              the OpenAPI 3.1 loader and the Go and TypeScript generators
sdk/go/witty/         the Go SDK: generated types and client, the module server, ergonomic wrapper
sdk/ts/               @wittywilla/witty (Node module SDK) and @wittywilla/view-bridge
engine/               everything the CLI and Studio do: new, check, build, pack, sign, test, dev, doctor
devhost/              the dev and standalone host
conformance/          the suite
studio/               the local GUI (served by `witty studio`, embedded in the binary)
templates/            go-service, ts-service, sdui, view, full
cmd/witty/            the CLI
sdui/                 the SDUI SDK's packages (owned by that session)
action/               the GitHub Action
```

**The CLI** `witty` (replaces `wittymodule`):

| Command | Does |
|---|---|
| `witty new <dir> --template go-service\|ts-service\|sdui\|view\|full` | a module that passes `witty test` as made |
| `witty dev [--server URL]` | runs it on the dev host with hot reload |
| `witty check [--strict]` | every static check (manifest, API, SDUI, views, permissions) |
| `witty test [--server URL] [--junit FILE]` | conformance |
| `witty build [--platform os/arch,…\|--all]` | builds every process for each platform |
| `witty pack` | reproducible `.wmod` per platform |
| `witty sign [--key FILE]`, `witty keygen` | Ed25519 signing of the digests |
| `witty publish [--channel alpha\|beta\|stable]` | release upload and catalogue entry |
| `witty doctor` | toolchains, sandbox layers on this machine, socket support, keys |
| `witty logs [-f]` | the dev host's (or a server's) logs for the module |
| `witty app [--pack]` | the standalone app |
| `witty explain CODE` | the page for an error code |
| `witty schema [name]` | prints a published schema |
| `witty gen` | regenerates SDK code from the schemas (SDK developers), or a feature client |
| `witty sdui …` | the SDUI SDK's tools (check, lint, preview, test, gen, docs) |
| `witty studio` | the GUI |

Every command: `--json` (a versioned JSON document on stdout, logs on stderr), `--ci` / `CI=true` (no prompts, no
colour, no spinner; a prompt that would be needed fails with `WM9002`), stable exit codes:

| Exit | Meaning |
|---|---|
| 0 | success |
| 1 | the check or test found problems |
| 2 | usage error (bad flag or arguments) |
| 3 | environment problem (missing toolchain, no socket support) |
| 4 | network or remote problem (publish, catalogue) |
| 5 | internal error (a bug in the SDK; please report) |
| 130 | interrupted |

The **GitHub Action** `wittywilla/WittyModule/action@v1` installs `witty` and runs `check`, `test`, `pack` and
optionally `sign`/`publish`, with annotations from the diagnostics.

**Studio** (`witty studio`, a local web UI on 127.0.0.1 with a random port and a one-time URL token):
a new-module wizard; the manifest and permissions editor with live validation; dev host start and stop; live
previews of SDUI pages in phone, tablet, TV and desktop frames (the SDUI SDK's `<witty-sdui-preview>`); logs; host
call and event inspectors; conformance results; the pack, sign and publish flow. Studio is a thin client of a local
JSON API over the **same `engine` package** the CLI uses: there is no second copy of any logic, and every Studio
action has a CLI equivalent it shows.

**Generated SDKs.** Go (`sdk/go/witty`, no dependencies) and TypeScript (`@wittywilla/witty`, Node 22+, no runtime
dependencies) are generated from the OpenAPI documents, with an ergonomic layer on top: one `witty.Run(Module{…})`
(Go) / `run({…})` (TS) that serves the Module API on the socket, attaches the delegated token, renews the process
token, structures logs and handles SIGTERM. Any other language uses the documents with a standard OpenAPI generator;
the conformance suite is what proves it works.

## 15. Versioning

- **Module API**: major 7 for all of 0.10.x. Additive changes raise the minor (`7.1`, `7.2`); each operation and
  capability carries `x-witty-since`. A module's `api` names the minor it needs (`"7.2"`); a host refuses a module
  needing a newer minor, with the reason. A breaking change is API 8, in a new server series, and under the no
  backwards compatibility rule a server takes one major only.
- **SDK**: semantic versioning, `0.x.y-alpha` while the project is alpha. The SDK's minor tracks the newest API minor
  it supports; generated code is regenerated in the same release.
- **Schemas** are immutable once published at a version: `.../module/7/manifest.json` only gains optional fields
  within 7, enforced by a golden-schema test that diff-checks for removals or new required fields.
- **SDUI**: its own wire version (9 in 0.10.x), owned by the SDUI SDK.
- **Diagnostic codes** never change meaning.

## 16. Compared with mature plugin ecosystems

| Concern | VS Code | Figma | Grafana plugin SDK | Home Assistant | Shopify CLI + App Bridge | Backstage | **Witty 0.10** |
|---|---|---|---|---|---|---|---|
| Manifest | `package.json` contribution points | `manifest.json` | `plugin.json` | `manifest.json` (integrations), `config.yaml` (add-ons) | `shopify.app.toml` + extension TOMLs | `package.json` + code | `witty.json` with a **published JSON Schema** |
| Process isolation | One shared extension host for all extensions | Plugin code in a JS sandbox in the page | Backend plugins as separate processes (go-plugin, gRPC) | Integrations in-process; add-ons in containers | Apps are remote services | In-process | **One OS process per module process**, supervised |
| OS sandbox | None | n/a (JS sandbox) | None | Add-ons: AppArmor, container | n/a | None | **Per-OS sandbox from grants** + hostname egress proxy |
| Permissions | None (full Node) | `networkAccess.allowedDomains` with reasoning, shown in review | None (signature level only) | Add-on security rating | OAuth access scopes at install | None | **Capabilities with reasons, admin consent at install and on widening**, risk levels |
| Tokens | n/a | n/a | n/a | Long-lived tokens | **Session tokens, short-lived** | Service tokens | Process, **delegated per request**, view and feature tokens, short-lived |
| UI | Contribution points native; webviews in iframes with postMessage | UI in iframe, postMessage | React in the host realm (shared runtime) | Frontend config flows; add-ons via ingress iframe | App Bridge iframe; UI extensions as remote UI rendered by host components | React in the host app | **Declarative SDUI drawn natively on every platform**; custom views in opaque-origin iframes with a **schema-typed** bridge |
| Contract | TypeScript `.d.ts` | TypeScript typings | Go SDK + protobuf | Python APIs | GraphQL schema | TypeScript | **OpenAPI 3.1 + JSON Schema**, generated SDKs, any language |
| Languages | JS/TS | JS/TS | Go (backend), TS | Python | Any (remote) | TS | **Any** (Go and TS first-class) |
| Lifecycle | Activation events (lazy) | Per run | Process per plugin, restarted | Restarted with HA | Remote | With the app | On-demand, health, backoff, **crash-loop disable**, blue-green upgrade |
| Data and migrations | `globalState`/storage | `clientStorage` | n/a | Config entries + migrations | App's own | DB per plugin | Owned folder + store, **numbered migrations with snapshot and rollback**, backup classes, export, clean uninstall |
| CLI | `yo code`, `vsce` | Figma CLI-less (desktop) | `create-plugin`, sign tool | `scaffold` | **Shopify CLI**: dev with tunnel, deploy | `backstage-cli` | `witty` with `--json`, stable exits, codes, Action |
| GUI tooling | VS Code itself | Figma itself | none | none | Partners dashboard | none | **Studio** |
| Dev loop | Extension Development Host | Desktop reload | Docker dev env | dev container | `shopify app dev` | `yarn dev` | `witty dev`, hot reload, **standalone host**, inspectors |
| Signing | Marketplace signs | Review | **Signature levels**, MANIFEST signed | none (HACS) | Platform | none | Publisher Ed25519 over every file, catalogue countersign, reproducible packs, optional Sigstore |
| Conformance | none | Review | Plugin validator | Quality scale | App review | none | **Published conformance suite on two hosts** |

**Where we match:** VS Code and Figma's iframe + postMessage views; Shopify's short-lived session tokens and
install-time scopes; Grafana's out-of-process backends and signed manifests; Home Assistant's declarative config
flows (our SDUI settings and setup steps); Shopify CLI's dev loop.

**Where we beat them:** OS-level sandboxing derived from consented capabilities, with hostname egress enforcement
(none of the six do all three); a schema-first contract with generated SDKs for any language (only Shopify, through
GraphQL, comes close); one UI description drawn natively on web, Apple, Android and TV (Shopify's remote UI is the
nearest, and is web-admin only); a conformance suite that runs on a second host; reproducible, per-file signed
packages; crash-loop and blue-green handling in the host.

**Where we deliberately differ:**

- **Not in-process.** VS Code, Home Assistant and Backstage load plugins into the host for speed. A media server runs
  untrusted parsers on untrusted files; process isolation is worth the cost.
- **No shared React or app internals** (unlike Grafana and Backstage). Their plugins break on host upgrades; ours
  can't reach the host's code at all.
- **No remote apps** (unlike Shopify). A home server can't count on the internet; modules run on the server.
- **One major API per server series** with no compatibility layer, where VS Code keeps old APIs for years. That is the
  project's rule for alpha; it would be revisited for a stable series.
- **Admin consent, not per-person consent.** Modules act for the household's server; the admin decides once, people
  see what a module can do on its page.

## 17. The work, in order

Branches: SDK work on WittyModule `sdk/witty-0.10` (this plan's PR), SDUI SDK on `sdk/sdui-0.10`, the server on
`module-system-0.10` from `independent-modules`. Everything lands on `alpha` after 0.9.5-alpha ships.

| Step | Where | What | Done when |
|---|---|---|---|
| **S1** | SDK | Schemas: manifest, host API, module API, view bridge, capabilities; the JSON Schema validator; `diag` | Golden-schema tests pass; the validator passes the JSON Schema test suite's subset we use |
| **S2** | SDK | Generators and the generated Go and TS SDKs, with wrappers | Generated code is checked in, golden test passes, both SDKs build with no dependencies |
| **S3** | SDK | CLI core: `new`, `check`, `dev`, `explain`, `schema`, `--json`, exit codes | `witty new` of every template, then `witty check` clean |
| **S4** | SDK | Dev host: supervisor, tokens and capabilities, store, events, jobs, logs | `witty dev` serves the template's pages and calls |
| **S5** | SDK | Conformance stages 1 to 3, then 4 to 6 | the template passes `witty test` |
| **S6** | SDK | Studio | every flow works, each showing its CLI command |
| **S7** | SDK | build, pack, sign, publish, doctor, logs, app; GitHub Action; CI on macOS, Windows, Linux × arm64, x64; signed SDK releases | the SDK releases itself with its own Action |
| **H1** | server | The module runtime rebuilt on the SDK: the generated Host API server, the supervisor, sockets, tokens, consent UI, egress proxy, the sandbox policy compiler. Delete `internal/modules`' delivery kinds, `protocol.go` users, `mayHave`, `serviceReachesHost`, `moduleHost.ts` token, `@wms/app/*`, `moduleBundles.tsx` | the server passes the host half of conformance |
| **H2** | server + apps | Views in frames on web, Apple, Android; extension points drawn from `/api/extensions`; consent screens in every app's admin | the template module works in every app |
| **M*** | modules | Each module moves to `witty.json` and the generated SDK, then the INDEPENDENT-MODULES moves (WittyPlay first, then WittyTV) | `witty test` passes on both hosts for each |

The old WittyModule packages (`manifest.go`, `integration.go`, `protocol.go`, `service`, `host`, `cmd/wittymodule`)
are deleted in the same change as H1 moves the server off them; no module keeps using them.

## 18. Decisions for the owner

1. **The SDK's home and name.** Proposed: keep it in the WittyModule repository for now, and rename the repository
   to **WittySDK** (Go module `github.com/wittywilla/wittysdk`, CLI `witty`) when H1 lands, so every consumer changes
   import path once. Alternative: keep the WittyModule name.
2. **npm scope**: publish `@wittywilla/witty`, `@wittywilla/view-bridge`, `@wittywilla/ui`, `@wittywilla/sdui` to the
   public npm registry (recommended, so third parties install them normally) or GitHub Packages (needs a token even
   to read).
3. **TypeScript services on a server without Node.** Proposed: `witty build` makes TS services into a Node
   single-executable application per platform, so the server needs no Node. Cost: about 40-90 MB per platform per
   module. Alternative: the server ships one Node runtime that every TS module shares.
4. **Custom views' origin.** Proposed: opaque origin (sandboxed iframe without `allow-same-origin`), which needs no
   DNS. Alternative for later: a real per-module origin (`<id>.views.<server>`), which allows a view its own storage
   but needs wildcard DNS and certificates that most home servers lack.
5. **Unlisted modules.** Proposed: an admin may install a module that the catalogue has not countersigned, after a
   warning showing the publisher's key fingerprint and every capability. Alternative: refuse unlisted modules
   outside developer mode.
6. **High-risk capabilities.** Proposed: `network` with `any`, `programs`, `devices`, `files.read` and
   `network.listen.lan` need a second confirmation and are shown in red. Say if any of these should be refused
   outright for unlisted modules.
7. **Sigstore provenance**: optional (recommended for alpha) or required for a catalogue listing.
