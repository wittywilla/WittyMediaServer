# The module system of 0.10.x: module API 7 and WittySDK

For the owner and every session working on modules, the server, the apps or the SDK. This is the design of
module API 7 as it ships in WittyMediaServer 0.10.x. It builds on and replaces the delivery parts of
[INDEPENDENT-MODULES.md](INDEPENDENT-MODULES.md) and [MODULE-API7.md](MODULE-API7.md). Their goals (no module code
in the server, every module in its own repository, every module able to run as its own app, extension points and
shared features) all stand. What changes is **how** a module is built, shipped, run, isolated and checked.

**The brief (owner, 2026-12-15):** "Don't be afraid to make things even more robust, or rebuild how we implement
modules in general if that would allow us more of an ability for developers to make their own modules. Make a
module SDK as well. This needs to actually be robust… The SDK needs a CLI and basic GUI." And: "Change things
DRASTICALLY if you need to… rebuild stuff to be better if that's the best option." Then: "Let's make everything Rust now - with all the new sdks
and such… Nothing left in GO even modules", no Electron, and "a MAJOR priority is going to be memory management and
the ability for things to run on lower end hardware with ease."

**Design and fact.** This says what 0.10.x will be. What is built and tried today is in
[Windows handoff and state](#20-windows-handoff-and-state), which is the part to trust for status.

**Names** (proposed, the owner decides): WittySDK (the kit), `witty` (the command), WittyStudio (the GUI), WittyHost
(the dev and standalone host), WittyUI (`witty-ui`, `@wittywilla/witty-ui`) and WittyScreens (`witty-screens`, the
SDUI SDK).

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
- [12. WittyHost: the dev and standalone host](#12-wittyhost-the-dev-and-standalone-host)
- [13. Conformance](#13-conformance)
- [14. The SDK: CLI, Studio, crates](#14-the-sdk-cli-studio-crates)
- [15. Versioning](#15-versioning)
- [16. Compared with mature plugin ecosystems](#16-compared-with-mature-plugin-ecosystems)
- [17. The work, in order](#17-the-work-in-order)
- [18. Decisions for the owner](#18-decisions-for-the-owner)
- [19. Small computers](#19-small-computers)
- [20. Windows handoff and state](#20-windows-handoff-and-state)

---

## Summary

| Area | API 6 / first API 7 draft | 0.10.x (this design) |
|---|---|---|
| Shape of a module | Five delivery kinds (`helper`, `program`, `web`, `library`, `builtin`); services ride on helpers | **One package**, one manifest (`witty.json`), with optional parts: processes, UI documents, views, assets, migrations |
| Contract | Go structs matched by field name; prose docs | **JSON Schema 2020-12** for the manifest and **OpenAPI 3.1** for both APIs, published, versioned, the source of truth |
| SDKs | Go only, hand-written | **Generated Rust** client, types, trait and router, plus a thin ergonomic crate (`witty`); any language can generate its own from the same documents |
| Transport | Line-delimited JSON over stdin/stdout, one call at a time; a TCP service with a shared secret | **HTTP/1.1 over a local socket** (a Unix socket; on Windows a named pipe), both directions, concurrent, streaming |
| Permissions | `mayHave`, a hard-coded list of our module ids; anyone else gets nothing | **Capabilities** declared in the manifest, each with a reason, **consented by an admin at install**, enforced on every Host API call by **scoped, short-lived tokens** |
| Processes | Started by the module manager, ad hoc restart | A **supervisor**: on-demand start, readiness and liveness, restart with backoff, crash-loop disable, resource limits, deadlines, structured logs, metrics |
| Sandbox | Per-module exceptions in server code | One policy compiled from the consented capabilities, per OS (Linux namespaces + Landlock + seccomp + cgroups; macOS Seatbelt; Windows AppContainer + Job objects); network by **host-name allowlist through an egress proxy** |
| Web UI | Bundles run inside the web app's JS realm, share its React, import ~130 `@wms/app/*` internals, receive the person's session token | **SDUI by default**, drawn natively by every app. Custom views run in a **sandboxed, opaque-origin iframe** with a typed **postMessage bridge**. A view holds **no token**: the app makes its calls, and only to the module's own routes |
| Data | `data.store: sqlite`, backup part names | Each module owns a data folder and declares its data; **migrations** are numbered, run before activation, with a **snapshot and automatic rollback**; backup, export and uninstall read the declaration |
| Events | A long-poll `GET /events` | Typed events in the OpenAPI `webhooks` section, **pushed** to the module, at-least-once with ids, and module-emitted events with schemas |
| Extension points | Typed in Go (`extend.go`) | Same points, **typed in the manifest schema**; shared features carry **their own OpenAPI document** |
| Signing | Ed25519 over the manifest; catalogue signature | Ed25519 over a **digest of every file** in a reproducible package, a publisher key with rotation statements, catalogue countersignature, optional Sigstore keyless provenance |
| Second host | Planned | The SDK's **WittyHost** is the dev and the standalone host: same Host API, one binary, used by `witty dev`, `witty test` and `witty app` |
| Tools | `wittymodule` (check, pack, sign, bump, catalogue) | **`witty`** CLI (new, dev, check, test, build, pack, sign, verify, publish, doctor, logs, app, explain, schema, screens) with `--json`, stable exit codes and error codes, plus **WittyStudio**, a local GUI on the same engine |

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
| `processes` | Zero or more programs, each a separate OS process with its own sandbox and capabilities. All speak the same Module API (OpenAPI) on a local socket | `helper`, `program`, service-on-helper |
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

`library` is not a delivery: a library is a Rust crate and never reaches a server.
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
    "main": { "run": "on-demand", "idleStop": "5m", "limits": { "memory": "24MB", "cpu": 0.25 } }
  },
  "ui": { "documents": ["ui/*.json"] },
  "extends": {
    "menus": [{ "id": "wittyhello", "menu": "account", "label": "Say hello", "icon": "hand-wave", "run": { "call": "sayHello" } }]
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

**Source of truth.** The documents are written by hand and reviewed; the Rust types, client, trait and router are
**generated** from them (crate `witty-gen`), and a golden test fails if the checked-in code differs from what the
generator makes. Nothing goes the other way. A host implements the generated trait `witty_api::host::HostApi`, so one
that drifts from the schema does not compile. The generator refuses, by name, anything in a document it doesn't
understand. The reference pages (`docs/reference/`) come from the same documents and are held the same way.

**Every operation is annotated** with `x-witty-capability` (which capability its token must carry) and
`x-witty-since` (the API minor it arrived in). The conformance suite and the token checker read the same annotation.

**Errors** are RFC 9457 `application/problem+json` with a `code` (`WM…` for the platform, the module's own codes for
modules) and a `fix`, everywhere.

## 3. Transport

Both directions are **HTTP/1.1 over a local socket**: a Unix domain socket on Linux and macOS, a **named pipe on
Windows**. (Windows has AF_UNIX, but the async runtimes don't support it there, and a pipe has an access list.)

- The host gives each process `WITTY_HOST_SOCKET`, the address it calls, and `WITTY_MODULE_SOCKET`, the address it
  answers on, with `WITTY_PROCESS` and, with the `data` capability, `WITTY_DATA`. Nothing else of the host's
  environment is passed on.
- The **boot line**, one line of JSON on standard input, holds what is secret: `{token, expires, secret}`. An
  environment can be read by other programs of the same account; a pipe can't. Standard input stays open, and its end
  means stop, so a module never outlives its host.
- Both sides prove themselves: the module calls with its token, and the host calls with the `secret`, so nothing else
  on the computer can pretend to be the host.
- Calls overlap and answers stream. The module's own routes are under `/http/`. Passing a person's WebSocket through
  is designed, not built.
- No TCP, so the sandbox can refuse every network socket to a process without `network`, and it still reaches the
  host. This deletes `serviceReachesHost`.

A remote module (on another machine) is out of scope for 0.10.x.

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
| Ticket | an address a player or download opens | one operation of the module's, for that person | the ticket's |
| Feature token | a provider, during a feature call | the caller's person, the feature's declared calls | the call |

Tokens are opaque to modules (HMAC-signed, `wtk_` prefix, key rotated at host start) so the format can change
without a contract change. The person's own session token never leaves the host's own apps, and **a custom view gets no
token at all** (section 7). Stopping or removing a module ends every token it had. The host passes the
delegated token to the module in `witty-token` with each proxied request, and the SDK's wrapper attaches it to every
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
  quota of its data folder. Memory and CPU are **required**
  in the manifest. The supervisor measures what is really held (macOS footprint, Linux resident plus swapped, Windows
  committed memory), not what is resident, which on a busy computer leaves out compressed pages. Over memory: ended
  (WM5005). Over CPU for a minute: lowest priority (WM5006). Hard limits by the system come with the sandbox.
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

Designed, not built. The Rust server session owns the crate (`witty-sandbox`, with nothing about modules in it): a
launcher that limits itself and then becomes the program. The supervisor starts it in front of the module's command.
One policy, compiled from the granted capabilities:

| | Linux | macOS | Windows |
|---|---|---|---|
| Filesystem | Landlock (5.13+): read the package, read-write the data and runtime folders, read picked folders; fall back to a mount namespace | Seatbelt profile generated per process (`sandbox_init` with a compiled profile) | AppContainer with ACLs on the package, data and runtime folders |
| Network | network namespace with no interfaces unless `network`; with it, traffic goes through the host's **egress proxy**, which allows only the listed host names | Seatbelt denies `network*` except the host socket; with `network`, outbound only, through the proxy (`HTTPS_PROXY`), and a Seatbelt rule for the proxy's port | AppContainer without `internetClient` unless `network`; with it, the proxy |
| Syscalls | seccomp allowlist, `programs` adds `execve` | Seatbelt `process-exec` only for listed programs | Job object: no child processes unless `programs` |
| Resources | cgroups v2 | rlimits + watchdog | Job object limits |
| Devices | only the device nodes granted | IOKit rules for granted classes | device interface ACLs |

**Hostname allowlisting** cannot be done by an OS sandbox, which sees addresses. The egress proxy is how the
`network.hosts` list is finally **enforced**, on every platform, not only shown. SDKs set the proxy for their HTTP
clients; the sandbox makes the proxy the only route out.

The proxy is built (`witty-hostkit`, `egress`). Each module has its own, on a port of this computer, with a secret. It
refuses names that aren't listed, and a listed name that leads to this computer or the home network, so nobody can
point a name inside. With `any` the home network is allowed, this computer still isn't. It can't tell apart sites that
share an address behind one name. Each connection shows in WittyStudio.

Only macOS can allow a module the proxy's port and nothing else. Landlock on Linux allows a port on every computer, and
an AppContainer on Windows reaches no port of its own computer. So the proxy also takes connections from a listener it
is handed (`Egress::serve`), such as a Unix socket or a named pipe. The plan, not yet tried: on Linux the module runs in
an empty network namespace, where the sandbox's launcher leads a loopback port to that socket. On Windows the sandbox
makes the pipe, open to the module's container, and the SDK's HTTP client uses it. Its address is in
`WITTY_EGRESS_SOCKET`, set only there; the secret stays in the proxy variables. The sandbox makes the Host API's pipe the
same way. The module's own pipe is made by the module, inside the container, so the host reaches it by another address
than the module is given: the sandbox's launcher sets the inner one, and the supervisor's `socket` is the outer one.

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
- with its **own** framework and **own** copy of the UI kit (WittyUI, owned by the SDUI SDK; tokens and
  web components), so it looks like the host and breaks with nothing the host changes;
- talking to the host only through the **view bridge** (one small file, copied into the module): JSON-RPC 2.0 over a message port, messages typed
  by `view-bridge.json`, every message checked on both sides against the schema, the source window checked, and a
  per-frame channel set up with a `MessageChannel` port so nothing else on the page can speak on it.

Bridge calls: `hello`, `call` (an operation of the module's own `api.json`), `navigate`, `play`, `notify`, `theme`,
`resize`, `close`. **The view holds no token.** It names the operation, and the app around it makes the call as the
signed-in person, limited to that module's routes. There is nothing in the frame to steal or renew. The frame's files
are served under an address with an unguessable key, because a frame with no origin sends no cookie.

**Where web pages can't be shown.** Apple TV has no web view. A view names the SDUI page that stands in for it
(`fallback`), or says `false`, and the apps there leave its entries out. `witty check` warns when it says neither.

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
  dedupes by `id`. An event a module refuses five times is given up, so it can't hold up the rest. One it couldn't be
  reached for is kept until it is a day old. Each process has its own outbox of at most 1,000 events and 1 MB. A module that is stopped and `on-demand` is started for an event only if it subscribes with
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
version. Consumers generate a client from the provider's published document with `witty-gen`.
The host checks calls against the provider's schema in dev and in conformance, and always checks the version range.
The calls planned in MODULE-API7.md (`disc.analysis`, `disc.playback`, `music.discid`, `tv.guide.ingest`,
`reader.kit`) are each written as such a document by the module that owns the data.

## 11. Packaging, signing and publishing

- **Package**: `<id>-<version>-<os>-<arch>.wmod` (a zip; `any-any` for a package with no native code). Contents:
  `witty.json`, everything it names, `api.json`, `SBOM.spdx.json`, `THIRD-PARTY-NOTICES.txt`, and
  `META-INF/DIGESTS` (SHA-256 of every file, sorted) plus `META-INF/SIGNATURE`. (The SBOM and notices aren't made yet.)
- **Reproducible**: sorted entries, fixed timestamps (from `SOURCE_DATE_EPOCH` or the commit time), fixed modes, no
  extra fields. `witty pack` twice gives identical bytes; CI checks it.
- **Signing**: Ed25519 over `DIGESTS`, by the publisher's key. Publishers register keys in the catalogue; a key
  rotation is a statement signed by the old key. The catalogue countersigns accepted releases (a "listed" badge;
  first-party and third-party alike). Optional **Sigstore** keyless provenance from GitHub Actions (SLSA level 3)
  is recorded and shown when present.
- **Install checks**: digest of every file, publisher signature, catalogue countersignature (or an admin's explicit
  "install unlisted" with the publisher fingerprint shown), manifest schema, API and server range, platform, consent.
  Built (`witty-hostkit`, `package::install`), but for the catalogue and consent: an update must be by the same key and
  newer, files are read in small pieces, and a package is put in place whole or not at all.
- **Publishing**: `witty publish` uploads the packages to the module's GitHub release and opens the catalogue entry
  (a pull request to WittyModuleCatalog, as today), by channel (alpha, beta, stable) per RELEASE-CHANNELS.md.

## 12. WittyHost: the dev and standalone host

One implementation, in the SDK (crate `witty-host`), of the whole Host API for one module, on the same parts the
server uses (crate `witty-hostkit`: the supervisor, tokens, the guard, routing), so both hosts behave the same:

- **`witty dev`** runs the module from source, builds and starts it again after a change, loads views again in place,
  and opens WittyStudio, which shows every host call, event and log line;
- **`witty test`** runs the conformance suite on it;
- **`witty dev --server URL`** (later) does the same against a development WittyMediaServer. It needs the server's
  side first;
- **`witty app`** (later) wraps WittyHost, the module and the native shell (`witty-shell`, from WittyMediaClient) into
  an app. No Electron.

The second host is what keeps the contract honest: a Host API call that only makes sense in WittyMediaServer is a
sign it belongs in a module.

## 13. Conformance

`witty test` builds the module as it is released and runs the suite (in crate `witty-engine`) against it on WittyHost,
and later, with `--server`, against a WittyMediaServer. **Today** it checks: start and readiness, CPU to start, CPU when
idle, that only the host is answered, every route against its schema, refusal of bad requests, every job, repeated
events, off and on, backup and restore, deleted accounts, memory against the budget, recovery after a crash, and a
clean stop. Each check was tried against a module broken for it: seven deliberate faults, all caught. The stages it
grows to:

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

## 14. The SDK: CLI, Studio, crates

**Home.** The WittyModule repository (decision 1), a Cargo workspace. Edition 2024, no unsafe code.

```
schemas/7/             the contract: manifest, capabilities, host-api, module-api, view-bridge
crates/witty           what a module is written with
crates/witty-api       generated types, client, trait and router, for both directions
crates/witty-gen       the generator
crates/witty-schemas   the published documents, and checking JSON against them
crates/witty-manifest  witty.json: its types and every static check
crates/witty-hostkit   the supervisor, tokens, the guard, routing: what both hosts are made from
crates/witty-host      WittyHost
crates/witty-engine    new, check, build, pack, sign, verify, test, doctor, reference pages
crates/witty-studio    WittyStudio: a thin page over the engine
crates/witty-cli       the witty command
crates/witty-diag      the one shape of a problem
templates/             service, view (SDUI's comes from the WittyScreens session)
sdk/ts/bridge.js       the view bridge
docs/reference/        made from the schemas
action.yml             the GitHub Action
```

**Processes are Rust.** `build` has two kinds: `rust` (Cargo) and `command`, which leaves a program at `WITTY_OUT`, so
a third party can still use any language that makes a program. The contract is what conformance proves, not the language.

| Command | Does |
|---|---|
| `witty new <dir> -t service\|view` | a module that passes `witty test` as made |
| `witty check [--strict]` | every static check, including heavy dependencies and views with nothing for TVs |
| `witty dev`, `witty studio` | runs it, and starts it again after every change; the GUI |
| `witty test [--junit FILE]` | conformance, with what the module used |
| `witty build`, `witty pack [--platform …\|--all] [--key FILE]` | programs; reproducible packages |
| `witty keygen`, `sign`, `verify` | Ed25519 over the digest of every file |
| `witty doctor`, `explain`, `schema` | this computer; an error code; a published schema |
| `witty screens …` | the WittyScreens tools (from that session) |
| later: `dev --server`, `publish`, `logs`, `app` | not built |

Every command takes `--json` (one document on standard output, the rest on standard error) and `--ci`. Exit codes:
0 all is well, 1 something is wrong with the module, 2 a mistake in the command, 3 this computer lacks something, 130
interrupted. A network code (4) comes with `publish`.

The **GitHub Action** (`action.yml`) runs `check`, `test` and `pack`, and signs when given a key. It builds `witty`
from its own commit until there are releases to download.

**WittyStudio** is a page the `witty` program serves on 127.0.0.1: new-module wizard, manifest and permissions editor
with live validation, start and stop, trying routes, jobs and events as different people, settings, views in phone,
tablet, desktop and TV frames, an activity inspector with filters, conformance and packaging. The address has a key
used once for a strict cookie, and requests with another Host or Origin are refused, so no other page or site can use
it. It has no logic of its own. It may move into the native shell later without touching the engine. SDUI previews come
from WittyScreens.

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
| Languages | JS/TS | JS/TS | Go (backend), TS | Python | Any (remote) | TS | **Any** that makes a program (Rust first-class) |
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

Branches: the SDK on WittyModule `sdk/witty-0.10`, the SDUI SDK on `sdk/sdui-0.10`, the server on `rust-server-0.10`,
this design on `module-system-0.10`. Nothing merges before 0.9.5-alpha is out. After that: `testing`, then `nightly`,
then `alpha`.

| Step | Where | What | State |
|---|---|---|---|
| **S1** | SDK | Schemas, checking, diagnostics, generator, the Rust SDK | done |
| **S2** | SDK | Supervisor, tokens, WittyHost | done |
| **S3** | SDK | CLI, templates, conformance, WittyStudio, CI, Action, reference pages | done, except the commands marked later |
| **S4** | SDK | Event outbox that survives a restart, egress proxy, install-time package checks | done |
| **S4b** | SDK | WebSocket pass-through; tools and devices by grant | next |
| **S5** | server session | `witty-sandbox`; the server's module runtime on `witty-hostkit`; consent | their branch |
| **S6** | SDK | `dev --server`, `publish`, `logs`, `app`; signed SDK releases | needs S5, and a release |
| **H2** | server + apps | Views and extension points in every app | after S5 |
| **S7** | SDK | Parity with the Go `wittymodule` tool: `bump`, `needs-bump`, withdrawals, the catalogue, `check --server`. Extension points the old modules use: scan identify, facets and file types, admin checks, settings per person | next |
| **M*** | modules | Each module rewritten in Rust on `witty.json`, with every row of its parity page | `witty test` passes on both hosts |

The old Go packages in WittyModule are deleted in the same change that moves the last user off them.

### The module rewrites

Parity with 0.9 is a release gate: every feature of every module, with every option and layout, and no `.go` file
left (WittyMediaServer's `docs/plans/PARITY.md`). This session owns the `sdk` rows and every `module` row, about
2,400. Each module is rewritten on its repository's `rust-0.10` branch, following the SDK's
`docs/PORTING-FROM-API-6.md`, and marks its rows (Status, Rust test) on this branch's copy of the parity pages,
merged into `rust-server-0.10`.

| Order | Module | Rows | Why here |
|---|---|---|---|
| 1 | WittyDisc | 50 | The disc library WittyDVD and WittyBluray build on. Ported: WittyDisc#42 |
| 2 | SDK (S7) | 103 | Every module's release steps still run the Go tool |
| 3 | WittyPhotos, WittyStats, WittyIntegratedFileBrowser | 168 | Small, and use most of the host API: they prove the port guide |
| 4 | WittyEbook, WittyReader, WittyPDF, WittyComics, WittyInk, WittyVisualizer | 306 | TypeScript today: they move to SDUI pages and views, with no process or a small one |
| 5 | WittyCD, WittyDVD, WittyBluray | 292 | On WittyDisc; parsers of untrusted files, with no permissions in their process |
| 6 | WittyTuner, then WittyTV | 500 | WittyTV leaves the server (step H2 and S5 first); it needs the home network rule of section 18 |
| 7 | WittyCouch, WittyCouchHost, WittyRigs, WittyRelay | 208 | Game streaming over UDP: the home network rule |
| 8 | WittyPlay | 694 | The largest, with native emulator cores in signed packages |

A module counts as ported when `witty check --strict` and `witty test` pass, every Go test has a Rust test, its
rows are `done` or `partial` with a named test, and its repository has no Go. Its features that need the Rust
server's module runtime (S5) are tested on WittyHost until then, and again on the server once it runs modules.

## 18. Decisions for the owner

1. **Names.** WittySDK, `witty`, WittyStudio, WittyHost, WittyUI, WittyScreens, and renaming the WittyModule
   repository to WittySDK when the server moves over. Recommended: yes to all.
2. **The number 7.** 0.9.5-alpha already calls its Go module system "module API 7". This one is also 7, and not
   compatible. The files differ (`module.json`, `witty.json`), so no server can mix them up, but people can.
   Recommended: call this one **8**. It is a rename of one folder and one constant while nothing is published.
3. **Unlisted modules.** May an admin install a module the catalogue hasn't countersigned, after a warning with the
   publisher's key and every capability? Recommended: yes.
4. **High-risk capabilities** (`network` to any host, `programs`, `devices`, `files.read`, `network.listen.lan`):
   a second confirmation, or refused for unlisted modules? Recommended: a second confirmation.
5. **Custom views have no storage of their own** (an origin of their own would need wildcard DNS and certificates that
   home servers lack). Recommended: accept it; views keep state through their module.
6. **Publishing the SDK's crates**: crates.io, so anyone installs them normally, or only from GitHub. Recommended:
   crates.io, from the first 0.10 alpha.
7. **Sigstore provenance**: optional or required for a listing. Recommended: optional during alpha.

### Decided while the owner was away

The owner asked sessions to make the best call and keep going (2026-12-16). These can still be changed.

1. **The home network, beside the proxy.** Discovering tuners, SAT>IP and game streaming need UDP, multicast and RTSP,
   which no HTTP proxy carries. So a module with `network.listen.lan`, or `network` with `any`, gets a real network
   stack, and HTTP still goes through the proxy. Linux: no empty namespace, Landlock's TCP port rules, and seccomp
   holding UDP to the home-network addresses allowed. macOS: Seatbelt's `network*` rules for local addresses. Windows:
   the `privateNetworkClientServer` capability. The Rust server session writes this into `witty-sandbox`. Why: without it WittyTuner, WittyCouch and WittyRigs can't
   keep their features, and parity is a release gate. It stays a high-risk capability, with a second confirmation.
2. **Native code is always signed.** Libraries a module loads, such as emulator cores, come in a signed package: the
   module's own, or a package of their own that the module depends on. A module never runs or loads code it
   downloaded. Why: the signature has to cover everything that runs, or checking it means nothing. The sandbox gives the
   module's own folder read and execute, and no other folder execute.
3. **Module rewrites start with WittyDisc**, the smallest, whose disc image reader WittyDVD and WittyBluray build on.
   Its Rust port is on WittyDisc's `rust-0.10` branch.

## 19. Small computers

The owner's priority: a weak PC runs most of what we offer. For modules that means:

- **Nothing runs until it is needed.** Processes start on demand and stop when idle. Off means no process at all.
- **Budgets are declared and held.** Memory and CPU are required for every process, shown at consent, and enforced.
- **The low-end profile** is part of `witty test`: at most 128 MB declared per module, 250 ms of CPU to start, 1% of a
  core when idle, and a peak under 90% of the declared budget. `witty check` warns of crates that bring a browser or
  another language's runtime, and of an async runtime with a thread per core.
- **The templates show how**: one thread, pages instead of whole lists, small release builds. Both hold about **2 MB**
  and start with **3 to 5 ms** of CPU (macOS, arm64, measured by `witty test`).
- **Not measured yet**: a really weak computer, and many modules at once on the real server.

## 20. Windows handoff and state

As of 2026-12-16. Keep this current with every push.

| Repository | Branch | What |
|---|---|---|
| wittywilla/WittyModule | `sdk/witty-0.10` | the SDK, all of `crates/` |
| wittywilla/WittyMediaServer | `module-system-0.10` | this document |

**Built and tried on macOS arm64**: every crate above, both templates from `witty new` through `check --strict`,
`test`, `pack`, `sign` and `verify`, seven deliberately broken modules (all caught), and WittyStudio in headless Chrome.

**On Windows and Linux**: `.github/workflows/sdk.yml` runs the formatter, the linter, every test, and both templates from
`witty new` to a verified package on six systems (macOS, Linux and Windows, arm64 and x64). All six passed at
`b0319e1`. Newer commits are checked on the pull request. WittyStudio itself was tried on macOS and Linux only.

**To build and test on Windows**: install Rust 1.95 or later with the MSVC build tools, then:

```
git clone -b sdk/witty-0.10 https://github.com/wittywilla/WittyModule
cd WittyModule
cargo test --workspace
$env:WITTY_SDK = "$PWD"
cargo run -p witty-cli -- new ..\hello
cargo run -p witty-cli -- -C ..\hello test
cargo run -p witty-cli -- -C ..\hello dev --open
node crates/witty-studio/tests/page.mjs target/debug/witty.exe <a module made with -t view>
```

**What differs there**: named pipes in place of sockets (`witty-api/src/socket.rs`), job objects to end a module with
all it started, and committed memory for the budget (`witty-hostkit/src/usage.rs`), whose peak is only what was seen
when measured. **Only on a Mac**: building and signing macOS packages. Nothing else.

**Not built**: the sandbox, WebSocket pass-through, `dev --server`, `publish`, `logs`, `app`, and an SDUI template
(it is in the WittyScreens pull request, wittywilla/WittyModule#42). Until there is a sandbox, the egress proxy holds
only modules whose HTTP client uses the proxy the host sets: one that opens its own sockets isn't stopped.

**Next step**: merge the WittyScreens pull request (#42) into `sdk/witty-0.10` once its review is settled and the owner
agrees, then S4b above, then `dev --server` with the server session.

- **Readers get their book through the view bridge, and WittyInk becomes a library.** In 0.9 a reader (WittyComics, WittyPDF, WittyEbook) was a component in the web app. WittyInk handed it a `ReaderHost`: the book's details and start, comic page addresses, PDF bytes, EPUB chapters and search, annotations, progress, dictionary look-ups, and the profile's reader settings. All of that already lived in the server. In API 7 a reader is a sandboxed view (`extends.readers [{formats, view}]`), so the bridge gains a `reader` group of calls. The host answers them for the person reading, only for the item the view was opened with:
  - `hello` params `{item, format, reading, start, key, book}`;
  - `reader.page {n}` gives an image address;
  - `reader.file` gives a PDF's bytes as a short-lived address the view may fetch with ranges;
  - `reader.chapter {path}` and `reader.search {q}` for EPUBs;
  - `reader.annotations.list|add|update|remove`;
  - `reader.progress {position, total}`;
  - `reader.define {word}`, missing when there's no dictionary;
  - `reader.settings.get|save`, for the shared reader settings, kept per person by the host.
  
  WittyInk stops being a module. It becomes the shared reader kit, an npm package each reader bundles, mapping those calls onto the same `ReaderHost`, so the readers barely change. Its settings become the host's shared reader settings. Its parity rows are proven by the kit's tests and the readers' tests. Reason: one book, one set of rules about who may read it, and they stay in the server; no module needs a capability to read books.

- **Native code a module downloads stays signed, by hash.** WittyPlay downloads emulator cores and programs at run time, which "only from signed packages" seemed to forbid. Instead, the module ships `native.json` (name, SHA-256, size, os, arch, kind) inside its signed package, under a new capability `native.run`, shown at install. It downloads into its data folder and asks the host to verify (`POST /v1/native/verify`). Only a file whose hash is listed moves into `WITTY_NATIVE`, the module's one folder the sandbox lets it execute from. The signature still covers every byte that runs.
- **Sockets, ports and held libraries (S4b and more), from the module ports' requests.**
  - Views open WebSockets to their module: `x-witty-socket` routes, bridge `socket`, proxied by the host.
  - `network.ports` gives fixed UDP or TCP ranges on the LAN (game streaming), shown at install, which an admin may move.
  - Modules may make and fill libraries of their own: `createLibrary`, `putLibraryItems`, item images.
  - `transcode` gains playout lists, network streams, live windows and disc byte ranges.
  - Tickets for streaming routes, item details, watched state (`history.read`) and a parental check per item.
  - Shared feature contracts live in the SDK under `schemas/7/features/`.

## 21. Resume here (2026-12-18, night)

The SDK has one branch, `sdk/witty-0.10` (WittyModule), at 3c0665c (SDUI phase 1 on top of ac2013e).
Build with Rust 1.96 on windows-pc (`wb`, `wb.ps1`); never cargo on this Mac. Every part number and
decision is in the shared notes, `module-sdk-state.md`.

Landed since 6b93fe1, all checked in WSL (fmt, clippy -D warnings, workspace tests, check-lean):

- the live-TV batch, part 20 (sockets between a module's processes), hls.js in the view kit;
- lean `witty` (miniz zip, ed25519 without pkcs8/pem, raw base64 keys) and `witty key convert`;
  `scripts/convert-witty-keys.sh` is the owner's one switch-over of the signing secrets;
- the `libraries` capability and findLibrary; `RequestContext.device`; item pictures;
  `x-witty-auth: "host"` routes; WM1032 (a route under the server's `files/`/`settings/`);
- thin generated routers: the Host API (65dadd4, the probe -200 KiB) and the server's client API
  (ac2013e: the server -0.31 MB, axum out of its top crates);
- uiCommand page commands, `<module>:<op>` (the colon tells them from the server's dotted ones);
- readScanFile with the sibling and ASCII-case rules; `Identified.files` names matched the same way;
- WittyTV recording from a feature source;
- the Windows first-call freeze (the usage scan ran under a global lock on a tokio worker) and the
  `witty test` idle check (no host health visits; 5 s);
- SDUI phase 1 (SDUI's session): the catalogue, secret controls, the `tools` feature.

In flight:

1. `sdk/reader-book`: reader modules answer the book half (`extends.readers[].book`, WM1033),
   readItemFile Range, annotations/settings/define move to the module (`witty.call`), `witty.copy`,
   `witty.open`, workers from a view's own files, putItemPicture for scan-identified items.
   Landing with it: the settings.json keywords `x-witty-show-if`, `x-witty-pattern-hint`,
   `format: uri | uri-template`, and `CommandAnswer` as SDUI's Answer.
2. `sdk/job-usage`: usage from the Windows job object and from the module's own process tree
   elsewhere, never a scan of every process.
3. `parity-modules` (WittyMediaServer): the `sdk` and `module <Name>` rows brought up to date.

Next, agreed with the module sessions (designs in the shared notes):
getLibraryScan (scan progress), `witty.share`, adding files to a library (`library.files.write`),
`control` for a view that isn't a player, witty_manifest's check-only parts behind a feature, and a
WittyStudio pass against §14.

Owner OK needed: marking any parity row `dropped`; the signing-key switch-over (they run the script).
