# Making a module

For developers: how to write a module, release it, list it in a catalogue, publish a fork or run a store of your own.

To add, update or remove modules on a server, see [Modules and the store](MODULE-STORE.md). That guide also has what limits a module, in plain words.

- [How a module runs](#how-a-module-runs)
- [Rules every module follows](#rules-every-module-follows)
- [The manifest](#the-manifest)
- [Version ranges, including the edges](#version-ranges-including-the-edges)
- [Writing a helper](#writing-a-helper)
- [The helper protocol](#the-helper-protocol)
- [A module's SDUI](SDUI-MODULES.md)
- [A module that owns its whole feature](MODULES-API5.md)
- [Writing a service](#writing-a-service)
- [Writing a web part](#writing-a-web-part)
- [What a module may ask for](#what-a-module-may-ask-for)
- [Logging and file types](#logging-and-file-types)
- [Versions](#versions)
- [Releasing a module](#releasing-a-module)
- [What a server does with a release](#what-a-server-does-with-a-release)
- [Withdrawing a version](#withdrawing-a-version)
- [Data survives a version change](#data-survives-a-version-change)
- [The catalogue](#the-catalogue)
- [Stores other than this project's](#stores-other-than-this-projects)
- [Using someone's fork](#using-someones-fork)
- [Signing](#signing)
- [Which systems](#which-systems)
- [A starter set for offline use](#a-starter-set-for-offline-use)
- [Developing a server and a module together](#developing-a-server-and-a-module-together)
- [Overrides, custom modules and installing from a file](#overrides-custom-modules-and-installing-from-a-file)
- [How the apps use modules](#how-the-apps-use-modules)

**A server takes module API 7 only**, made for its own series of servers ([MODULES-API5.md](MODULES-API5.md) has what such a module carries; the file keeps its old name). It refuses a version built for any other API, and says why. A module made for an older server isn't loaded: it's turned off, with nothing it saved lost, and says it needs an update. `minServer` can't name anything older than 0.9.5-alpha, and a range is read as written.

**Two numbers that aren't the same.** The *module API* (`api` in a manifest, 6 today, `wittymodule.API`) is the contract between a server and its modules. The *client API revision* (`apiRevision`, in [Client API](CLIENT-API.md)) is the one apps use, and has nothing to do with this.

## How a module runs

The server has no module's source. Each module is a repository of its own at `github.com/wittywilla/<Repository>`, and arrives at run time as a signed archive. `go.mod` in the server names only **WittyModule**, which holds the contract between the two sides and has no dependencies, and **core libraries** such as WittyDisc: shared code with no program of its own, compiled into the server at the version `go.mod` pins, so no fork or release can change it. The server never builds with a module.

`delivery` in the manifest says what kind of module it is:

| Delivery | What a release holds | How it runs | Used by |
|---|---|---|---|
| `helper` | A program per platform | A separate process, one call at a time over pipes: [the helper protocol](#the-helper-protocol). It can also be a [service](#writing-a-service) | WittyPhotos, WittyIntegratedFileBrowser, WittyTuner, WittyDVD, WittyBluray, WittyCD, WittyRigs; as services, WittyPlay and WittyCouch |
| `program` | A program per platform | The server starts it for one job, in that job's own protocol. It must also answer the hello, so an install can check it runs | WittyCouch Host |
| `web` | One bundle for every platform | The browser loads it when a page first needs it, under the page's content security policy | WittyInk, WittyEbook, WittyPDF, WittyComics, WittyVisualizer, WittyStats |
| `library` | Nothing to install | Linked into others, and reaches a server inside them | WittyDisc, WittyModule |
| `builtin` | Nothing to install | Part of the server, and updates with it | WittyVideo, WittyChannels, WittyShorts, WittyAudio, WittyPodcasts |

A helper or service can also have a part in the browser: a web bundle in its archive, named by `webEntry` and `webStyle`. WittyPlay's player, WittyCouch's player and the file browser's window work this way.

The server keeps only the shape of what a module says:

| In the server | What it is |
|---|---|
| `internal/dvd`, `internal/bluray`, `internal/cd`, `internal/tuner` | The types those modules answer in, kept as a copy. A helper and the server compile them separately, and they match by field name |
| `internal/tuner/mpegts`, and `isofs` from WittyDisc | The server's **own** encryption guard and disc image reader, so it refuses encrypted media itself, whatever a module says |
| `web/src/moduletypes` | The TypeScript types of the browser parts, from `scripts/sync-module-types.mjs`. Types only: nothing from them runs |

Types are matched by name, in a self-describing format, so a field one side hasn't heard of is ignored. `wittymodule check` keeps a manifest honest, and a change the other side has to know of raises the API version.

A module's repository carries:

- **README.md:** what it does, ending with a **Legal** section.
- **LICENSE:** AGPL-3.0-or-later. WittyCouch Host is AGPL-3.0-or-later too, with Moonlight-derived parts under GPL-3.0 because it's built on Moonlight's code.
- **NOTICE:** credits `<name>, developed by WittyWilla`. The licence requires anyone who redistributes the code or builds on it to keep that attribution.
- **THIRD-PARTY-NOTICES.txt**, written by `wittymodule pack` into each archive: the license of every library in its programs. The server shows it at `GET /api/modules/{id}/notices`.

## Rules every module follows

1. **No reaching into the host.** Everything from the server comes through a small interface: the helper protocol, a service's calls, or what a web part is handed. The host interface that an app provides is the only way in.
2. **Isn't in the server.** A module reaches a server only as a signed release, and nothing unsigned is ever fetched and run. A page whose module is missing says so and offers to add it, and a signed-in person who calls its route gets `424 Failed Dependency` with `module` and `moduleName`.
3. **Light by default.** Heavy parts load only when used, and every module is expected to run on low-end hardware. A helper is gone after a minute idle, and a service after five.
4. **Untrusted files stay boxed in.** Books, PDFs and disc menus are untrusted input: no scripts run, documents are shown in sandboxed frames with a strict content security policy, and parsers have size and time limits.
5. **Encrypted media stays refused.** No module, helper or not, gets a way around that, and no extension point exists for it. The server reads disc structure and watches streams with its own code for this reason.
6. **Nothing from outside is trusted.** The server treats everything a helper says as untrusted, and you should treat every file you're given the same way.

## The manifest

Every module has a `module.json`, shipped in its releases and covered by their signature:

```json
{
  "id": "wittyphotos",
  "name": "WittyPhotos",
  "version": "0.3.0",
  "repo": "wittywilla/WittyPhotos",
  "license": "AGPL-3.0-or-later",
  "delivery": "helper",
  "entry": "wittyphotos-module",
  "api": 6,
  "minServer": "0.9.5-alpha",
  "maxServer": "0.9.x",
  "status": "stable",
  "group": "photos",
  "summary": "Photo libraries: what a photo says about itself.",
  "libraries": ["photos"],
  "updates": "Reading EXIF, picture sizes, and the preview inside RAW files.",
  "stays": "The photo pages in the app."
}
```

| Field | What it means |
|---|---|
| `id` | Lowercase letters and digits, 2 to 64, starting with a letter |
| `name`, `version` | What people see. Versions follow [semantic versioning](https://semver.org) |
| `repo` | `owner/name` on GitHub, where its releases are |
| `license` | Its licence, shown in the store |
| `delivery` | `helper`, `program`, `web`, `library` or `builtin`: see [How a module runs](#how-a-module-runs) |
| `entry` | The program, without `.exe`, built from `cmd/<entry>`. For a web bundle, its script |
| `style` | A web bundle's stylesheet, if it has one |
| `programs` | More programs that come with a helper, each built from `cmd/<name>` |
| `webEntry`, `webStyle` | The script and stylesheet of a helper's part in the browser. They sit in `web/` inside each platform's archive |
| `api` | The module API version it was built for |
| `minServer`, `maxServer` | Which servers it fits: see [Version ranges](#version-ranges-including-the-edges) |
| `capabilities` | Facts the server needs without starting the helper, such as `rawExtensions` or `logTopics`. Signed with everything else |
| `permissions` | `network`, `programs`, `devices`, `data`: see [What a module may ask for](#what-a-module-may-ask-for) |
| `dataFormat`, `dataFrom` | See [Data survives a version change](#data-survives-a-version-change) |
| `group`, `summary`, `needs` | What the store shows: which shelf, one line, and what it needs in order to work |
| `updates`, `stays` | Honestly, which parts a release really changes, and which only a new server can |
| `libraries` | Kinds of library that need it. Any one module listing a kind is enough, and modules that list the same kind share it |
| `requires` | Modules it's built on, installed first |
| `core` | One others can't do without, so it can't be taken off a server |
| `pages` | Pages it adds to the app: see [Pages](#pages) |
| `status`, `statusNote` | How finished this version is: `stable`, `beta`, `experimental` or `incomplete`. Every version says one. `statusNote` is one line on what isn't done or may break, and `experimental` and `incomplete` need it |

**The module API.** A server takes API 7 only (`MinAPI` and `API` in `internal/modules/sdui.go`, both 7: the server's own numbers, which the `wittymodule` it is built with must not get ahead of). A release carries `sdui.json`, checked against the catalogue at install and before every use, and a version without one is refused unless an administrator [overrides](#overrides-custom-modules-and-installing-from-a-file) that, when it runs without its SDUI ([SDUI for modules](SDUI-MODULES.md)). It also carries `integration.json`, saying what it adds to the server ([MODULES-API5.md](MODULES-API5.md)). It's one number for the whole server, as the helper protocol and host interfaces are one contract. There is no backwards compatibility: a version built for API 6 or older isn't taken.

`wittymodule check` (WittyModule 0.6.1-alpha) refuses a manifest with an API other than 7, a `minServer` below `0.9.5-alpha` (`wittymodule.FirstServer`), a `maxServer` that stops before it or covers a whole `0.x`, or no `status`. A server refuses such a release with a message that says so.

**Kinds of library.** Only the kinds the signed catalogue lists for a module count, so a release or a fork can't claim a kind it didn't come with. A kind is available if any one module providing it is there. A person can give a shared kind a name of this server's own, which changes nothing else.

## Version ranges, including the edges

Ordering is semantic versioning, so a pre-release comes before its release.

| Server | `minServer` / `maxServer` | Result | Why |
|---|---|---|---|
| 0.9.0 | `0.9.0` / `0.9.x` | Works | In range |
| 0.9.0-alpha | `0.9.0` / `0.9.x` | **Refused** | The alpha comes before 0.9.0. A module that works on the alpha says `minServer: 0.9.0-alpha` |
| 0.9.0-beta | `0.9.0-alpha` / `0.9.x` | Works | Beta is after alpha |
| 0.9.7 | `0.9.0-alpha` / `0.9.x` | Works | `x` covers every release and pre-release in that series |
| 0.10.0-alpha | `0.9.0-alpha` / `0.9.x` | **Refused** | A pre-release of a later series is past the maximum |
| 0.9.0-rc1 | `0.9.0-alpha` / `0.9.0` | Works | Comes before 0.9.0 |
| 0.9.1 | `0.9.0-alpha` / `0.9.0` | **Refused** | An exact maximum means exactly that |

`maxServer` is required, and `x` alone isn't allowed: every module states a real maximum. It is one series such as `0.9.x`, never a whole `0.x`.

**A version made for an older server doesn't run, and isn't offered.** The table is how a range is read, by `wittymodule` and by the server alike: nothing widens it. From 0.9.5-alpha a server takes module API 7 only, made for its own series (`minServer` 0.9.5-alpha or later, `maxServer: 0.9.x`). A version made for an older server, by its module API or by a range that stops below this server (`internal/modules/supports.go`, `madeForOlder`):

- **is never offered.** The store lists it as "Not available yet" ("There's no version of WittyPlay for this server yet"), version lists refuse it, and no request or override installs it. The release's signed manifest is checked again after download, whatever a catalogue listed.
- **is turned off when it's what is installed, and never deleted.** Its data folder and its rows stay, so the update picks them up. The module's status carries `needsUpdate` with the words to show (`kind` `needs-update` when a version made for this server is known, `not-ready` when there isn't one yet; `version`, `update`, `title`, `message`, `action` `update` or `check`, `button`, and `askAdmin` for someone who doesn't run the server), and its store item has the same `fit` (`kind`, `why`, `action`). Its own pages show the same card, with Update for an admin.

A version made for a newer server (`minServer` above this one) is refused with "needs a newer server". An exact maximum (`0.9.3`) is kept as written. Our own modules declare the series they were made for: `minServer: 0.9.5-alpha`, `maxServer: 0.9.x` for 0.9.

**Before a server update,** an administrator is shown which modules the newer server would turn off. `GET /api/update` (and its check and apply) carries `beforeYouUpdate` when there are any (`internal/modules/beforeupdate.go`): each module in use that was made for this server, the version made for the newer one when one is known (`to`, `ready`), and the words to show. The title is "Before you update", and the button is "Update everything" when every module has a version ready, or "Update anyway" when some don't. **Settings → About** lists them, and the update banner counts them.

Pre-release *modules* are offered only to a server that's itself a pre-release, or that already runs that module's pre-release. A stable server never gets one by surprise, but keeps one it already has, and an admin may still choose one from the list of versions, after a warning.

A server whose version can't be read (a build from a commit with no tag) can't be compared, so it installs nothing and says so.

**When a server upgrade leaves a module out of range,** nothing breaks. On start, the server takes the first of these that passes, and the settings page says what happened:

1. The chosen installed version.
2. The previous installed version.
3. Going without it: its pages say so, and offer to add a version that fits. A version made for an older server is turned off and says it needs an update, as above.

The refused version stays on disk, in case the server is rolled back, and the next check looks for a release whose range fits. A module never holds a server back.

## Writing a helper

A helper is a small Go program in `cmd/<entry>`, with its manifest embedded:

```go
func main() {
	wittymodule.Main(manifestJSON, func(method string, params json.RawMessage) (any, []byte, error) {
		switch method {
		case "read":
			// return a result to send as JSON, and optionally a blob
		}
		return nil, nil, &wittymodule.CallError{Code: "unknown", Message: "no such call"}
	})
}
```

`github.com/wittywilla/wittymodule` has both ends of the protocol, the manifest, the version rules and the release tool, and has no dependencies. An error that's a `*wittymodule.CallError` means the helper answered no, such as for a file it can't read, and says nothing about its health. Any other failure of a call counts against the version: see [What a server does with a release](#what-a-server-does-with-a-release). A panic in a handler answers that call with an error and doesn't end the helper.

The server starts a helper on first use and stops it after a minute idle, with one call at a time and a time limit of 60 seconds by default. A job that keeps state, such as an open disc, has a helper of its own for as long as it lasts.

## The helper protocol

A helper is started with `--wms-helper` and talks over stdin and stdout: one line of JSON per message, each at most 1 MiB, optionally followed by a binary blob of the size it announced (at most 128 MiB). Sizes are checked before memory is set aside.

```
helper → {"module":"wittyphotos","version":"0.3.0","api":6}
server → {"id":1,"method":"read","params":{"path":"..."}}
helper → {"id":1,"result":{...},"blob":0}
server → {"id":2,"method":"read","params":{"path":"..."}}
helper → {"id":2,"error":"...","code":"no-preview"}
helper → {"notify":"task","params":{...}}
```

- **Hello.** The first line names the module, its version and its API. They must match the manifest, or the install fails. A helper has 45 seconds to say it, as a virus scanner can hold a new program the first time.
- **Ending.** A helper exits when stdin closes, so it can't outlive the server.
- **Streams.** A stream is a helper that gives one answer and then writes the stream (`wittymodule.ServeStream`). Nothing else can be said on that pipe, and the process exits when the stream ends.
- **Notifications.** A helper may tell the server things as it goes with `wittymodule.Notify`, which is how a task's progress and a disc check's findings arrive. The server may ignore them, or drop them for arriving too fast.

## Writing a service

A service is for what one call at a time down a pipe can't do: a game has calls that overlap, and connections a browser makes straight to it. It's a `helper` in its manifest. The package `wittymodule/service` is both ends.

It starts the same way and says hello. The server then calls `service`, and it answers with the address it listens on and a token made for that start. The address must be on this machine. Every request carries the token in `X-Witty-Service-Token`. A service leaves about five minutes after its last use, unless it says it's still busy, and one that dies is started again on the next call.

It's held to the same limits as a helper, except where its manifest asks for what the server's list allows.

### Who is asking

When the server passes a person's request through to a service, it says who they are in two headers, and the service may trust them because only the server holds the token:

| Header | Value |
| --- | --- |
| `X-Witty-User` | The signed-in account's id |
| `X-Witty-Admin` | `1` for an administrator, and absent otherwise |

The server always removes every `X-Witty-` header a browser sent (including `X-Witty-Service-Token`) before it sets its own, along with its own sign-in: the `Authorization` header and its sign-in cookie. A request with no `X-Witty-User` didn't come from a signed-in person, and a service should refuse it. The server's own calls to a service (`/call/...`) carry no identity.

WittyPlay's standalone emulators are reached this way, under `/api/modules/wittyplay`:

- `/docker/status`, `/docker/diagnostics`, `/docker/settings`, `/docker/emulators`, `/docker/installed` and `/docker/emulators/{id}[/install]` are for administrators. The server checks that itself before passing them on, and WittyPlay checks `X-Witty-Admin` as well.
- `/docker/emulators/{id}/settings`, `/docker/sessions` and `/docker/sessions/{sid}[/connect|/pause|/resume]` are for anyone signed in. WittyPlay decides whose settings and whose session a request touches.
- Requests are held to 256 KB and answers to 4 MB and 45 seconds, an answer's cookies are dropped, and the server adds `X-Wittyplay-System-Dir` (its BIOS folder) over whatever a client sent.
- **Starting a game takes no path from a browser.** `POST /api/modules/wittyplay/games/{id}/play/emulator` names the game as its `item`: the server checks the account may play it, and WittyPlay reads the file from `X-Witty-Item`. A module route that took a path from a browser would let anyone read any file the emulator can be pointed at.
- `/kasm/{sid}/{ticket}/...` is an emulator's desktop, and is the one module route that asks for no sign-in. What it serves comes out of a container, so it's answered with `Content-Security-Policy: … sandbox` and shown in a sandboxed frame, where it has no origin of the server's and a browser sends no cookie. The session's random 256-bit ticket in the address is the way in; nobody's identity is passed on; nothing can be written.

See [SECURITY-ROUTES.md](SECURITY-ROUTES.md) for the full list.

The server holds no stubs of a module's code: WittyPlay, WittyCouch and WittyRigs reach it through their routes, their scan hooks and the host API ([MODULES-API5.md](MODULES-API5.md)).

## Writing a web part

A web bundle runs in the browser, under the page's content security policy, with the access of whoever is signed in. It gets the app's React and shared parts from `globalThis.__wmsModuleHost` (`web/src/moduleHost.ts`), because a bundle has to use the app's React or its hooks break, and pdf.js stays there so a bundle doesn't carry its own copy. Adding to that object raises the module API, and removing anything breaks bundles already released.

If a bundle fails to load or crashes, the page says what's missing and tells the server. Three reports in a day from an admin's browser take that version out of use. Anyone else's report goes in the module's log.

### The reader host

WittyEbook, WittyPDF and WittyComics talk to the app around them only through `ReaderHost`, declared in WittyInk:

```ts
interface ReaderHost {
  key: string; book: BookMeta; format: 'epub' | 'pdf' | 'cbz'; reading?: string
  start: number; saveProgress(position, total): void
  annotations: { list(); add(a); update(a, patch); remove(a) }
  pdf?: { url?; data?; wasmUrl?; iccUrl? }               // what pdf.js opens
  comic?: { pages; pageUrl(n) }
  epub?: { info; chapterUrl(path); search(q) }
  define?(word): Promise<Definition[]>                   // optional dictionary
  toast(message): void; close(): void
}
```

In the server (`web/src/pages/Reader.tsx`) the host is backed by the HTTP API: notes and the reading position are kept per account. In WittyReader it's backed by local files and storage on the device.

### Pages

A manifest can list up to 16 `pages`, each with an `id`, `title`, `icon`, `where` (`main` or `settings`) and `admin`. They appear in the app's menus while the module is in use, at `/m/<module>/<page>`. Only a module with a web part can draw a page. Its bundle exports `pages`: components by id. Each gets one prop, `host`:

| | |
|---|---|
| `host.request(method, path, body?)` | Calls this server's API with the viewer's own access, and returns parsed JSON. Only this server: any other address is refused |
| `host.user` | `{ admin }` |
| `host.store` | `get(key)` and `set(key, value)`, as promises: a little JSON for this person and this module. At most 64 KB a key and 32 keys |
| `host.token()`, `host.base()` | For a page that opens a stream itself: the sign-in, and the server's address, or `''` on the same origin |

`admin: true` hides a page from anyone else. It keeps nothing safe by itself, so what the page calls has to check for itself.

## What a module may ask for

The manifest's `permissions` say what the sandbox leaves open, and the server has its own list of which stock modules may have each (`mayHave` in `internal/modules/service.go`). A manifest can't grant itself anything, and a fork has none of them.

| | What it opens | Who may have it |
|---|---|---|
| `network` | Sockets, as a tuner or a game streamed to a browser needs them | WittyTuner, WittyPlay, WittyCouch, WittyRigs |
| `programs` | Starting FFmpeg and its own programs | WittyTuner, WittyPlay, WittyCouch, WittyRigs, WittyBluray |
| `devices` | Capture cards, tuners and graphics on this machine | WittyTuner, WittyPlay |
| `data` | Writing in a folder of its own, given in `WITTYMODULE_DATA`, and those in `WITTYMODULE_WRITE` | WittyBluray, WittyPlay, WittyCouch, WittyRigs, WittyTuner |

A permission a server doesn't know means the version can't run there, and it's shown with that reason.

**The limits on a program.** [What limits a module](MODULE-STORE.md#what-limits-a-module) has the table for each system. In terms a developer needs:

- **Everywhere:** a small environment (`GOMEMLIMIT` of 256 MiB, `GOMAXPROCS` of 2), with `PATH` and a few more only for a module with `programs`.
- **Linux:** the server starts itself as a launcher, which applies the limits and then becomes the program, so nothing in a program can skip them. It uses `PR_SET_NO_NEW_PRIVS`, an address space limit, Landlock for writes, a seccomp filter on 64-bit (no sockets unless it has `network`, no changing owners or modes, no reaching into another process), and namespaces where the system allows them.
- **Windows:** a low-integrity token and a job with a 512 MB limit and no other processes. A helper goes into its job just after it starts, so for a moment it's outside: starting it suspended made helpers hang at random for half a minute in testing, so it isn't done.
- **macOS:** the launcher starts the program in `sandbox-exec`, with a profile from `helperProfile` in `internal/modules/sandbox_profile.go`: no network, other programs or writes outside its folders, unless it has the permission for those. It also allows signals only within the helper's own sandbox: a plain `(deny signal)` with a rule for the helper's own programs let it signal the server on GitHub's Mac runner, so the rule is now `(target same-sandbox)` (#139). The profile is tried on a program that does nothing before it's relied on, and an official helper that won't start inside it starts without it, with the pages saying so. A module from another publisher (a fork, a store's, or one installed with an `unsigned`, `untrusted-key` or `custom` override) never does: it gets the strict profile, needs the `weak-sandbox` override because sandbox-exec is deprecated and can't stop it reading, and is refused outright when the profile doesn't work (`weakSandboxForOthers` in `internal/modules/sandbox_darwin.go`). `TestMacHelperSandbox` passed on a real Mac (an M3 Pro, macOS 27.0.1) on 2026-11-10, signalling the server refused too; the starter modules haven't been run under it there yet. WittyPlay's helper is started without it (`helperLauncher` in `internal/modules/sandbox.go`): WittyPlay puts each game in a `sandbox-exec` of its own, and a Mac won't start one sandbox inside another (`sandbox_apply: Operation not permitted`, seen on macOS 27), so inside the launcher's every game failed. Its game runners keep their own sandbox, which is the stricter one. A version an older server took out of use for that (its game runner kept stopping before the game was ready) is put back in use once, at the first start with the fix (`liftNestedSandboxBlocks`), with a `put-back` event; `nestedSandboxFixed` in the module's saved state keeps it from happening again.
- **FreeBSD:** a jail takes root, and Capsicum takes away opening files by name, which is how a helper reads your media. So the launcher sets what an ordinary account can give up for good, in `internal/modules/sandbox_freebsd.go`: `RLIMIT_NPROC` (no programs), `RLIMIT_SBSIZE` (no new socket of any kind), `RLIMIT_FSIZE` (no writing into a file), `RLIMIT_NPTS`, an address space limit and no new privileges, each only where it has no permission for that. It can still delete and rename this account's files, and signal its other programs. The server turns off being debugged, or a helper could get round all of it that way. As root, a helper also goes in a jail of its own over the whole file system, with no network, but root takes off the limits. Each of those was tried from inside a helper in a FreeBSD 15.1 virtual machine, with a real helper started the same way.
- **Saying so:** `GET /api/modules` and the store's view carry `sandbox`, with `level` as `full`, `partial`, `limited` or `unconfined`, and a `title` and `words` when it isn't full. The Modules page and the store show those.

A module with `programs`, `devices` or `data` can't have namespaces or Windows' low integrity, since what it starts or writes would be refused. Those run with the limits that are left. A module with `programs` also has no memory limit. Containers often refuse unprivileged namespaces, and a stock helper then runs without them, while a fork doesn't run.

Reading is left alone on every system, since a helper reads media wherever it is.

## Logging and file types

WittyLog notices a module by itself and gives it a level and options in **Settings → WittyLog**. A helper's stderr is kept, bounded, and logged if it fails. To offer more, list **topics** in the manifest:

```json
"capabilities": { "logTopics": ["scan|Scanning|Each file looked at", "cache|Cache|Hits and misses"] }
```

The helper is told what the owner chose through its environment when it starts: `WITTYMODULE_LOG` holds a level (`debug`, `info`, `warn`, `error` or `off`) and `WITTYMODULE_LOG_TOPICS` a comma-separated list of topics that are on. Print what's wanted to stderr, one thing per line, best with `log/slog` (its level, `cat`, `session` and `topic` are read). Never print tokens, passwords or the contents of files. The server lists no module's topics itself: what a module offers is what its manifest says. See [how every part logs](LOGGING.md#module-logging-levels-and-options-per-module).

### Checks for Repair

**Settings → Repair** checks every installed module by itself: whether the version it should run is in use, and whether its helper is running or stopped with an error. A module that can tell more lists its own checks in the manifest, each as `"id|title"`:

```json
"capabilities": { "doctor": ["host|Can standalone emulators run here, with the permissions they need?"] }
```

and answers the service call `doctor.Check` (no arguments) with a list of findings:

```json
[{"check": "host", "key": "permission-screen-recording", "severity": "problem",
  "title": "macOS hasn't let the server record the screen", "what": "…", "steps": ["Open System Settings, …"]}]
```

`severity` is `info`, `warn` or `problem`; `key` stays the same for the same finding. Say what is wrong and what to do, in plain words, with no secrets or file contents: the server shows it in Repair under Modules and puts it in the bug-report download (`doctor.json`, `features.json`). A helper that isn't running is started to answer, and has 15 seconds; and at most 20 findings are kept. WittyPlay and WittyTuner do this.

A module that needs to know about file types shouldn't keep a list of its own. `GET /api/media-types` gives every format, codec and container the server knows, with extensions, how each plays, which libraries take it and whether this machine can handle it. `docs/media-types.json` is the same list as a file, for use when a module is built. See [Supported formats](SUPPORTED-FORMATS.md).

## Versions

Versions move in small steps as work lands. A bump isn't a release: nothing is tagged or published by one.

```bash
go run github.com/wittywilla/wittymodule/cmd/wittymodule@v0.6.0 bump -note "Reads a new format." -changelog CHANGELOG.md .
scripts/bump-server.sh 0.6.1-alpha "What changed."
```

The first raises a module's version in its `module.json` and `package.json` and in its changelog, and refuses anything not newer. The second does the same for the server and says which modules' ranges no longer cover it. In a module's own repository, CI runs `wittymodule needs-bump`, which fails when it has changed since its last tag and still has that tag's version, since tags never move.

Versions stay below v1 while the APIs settle, so a minor version may change them.

### What's new, and developer notes

A version's section of the module's `CHANGELOG.md` is what the catalogue lists for it, and what **Settings, Module store, What's new** shows. People read that, so split it in two:

```markdown
## 0.7.3

### What's new
- Friends can invite each other into a game, and see who is playing.

### Developer notes
- `POST /games/online/friends/{user}/invite`, and the commands `wittyplay.invite.accept` and `wittyplay.invite.decline`.
- `web/tests/virtualpad.test.ts` presses a virtual pad's buttons in CI.
```

**What's new** is two or three plain sentences: no file names, API paths, command names or test names. **Developer notes** holds everything else; the server folds it away under a toggle on the module's page and leaves it out of the What's new list. A version with only developer notes, or one that only retook the README's pictures, is shown as "Bug fixes and improvements." and isn't news.

A section written before this, with no headings, is read the same way as well as it can be: each bullet's bold first sentence is the plain part, and a bullet that names code (anything in backticks) is a developer note.

## Releasing a module

`wittymodule` does this from the module's own folder:

```bash
go run github.com/wittywilla/wittymodule/cmd/wittymodule check .
go run github.com/wittywilla/wittymodule/cmd/wittymodule pack -out release .            # programs
go run github.com/wittywilla/wittymodule/cmd/wittymodule pack -out release -web dist . # a bundle
go run github.com/wittywilla/wittymodule/cmd/wittymodule sign release/wittyphotos-0.3.0-SHA256SUMS.txt
```

| Command | What it does |
|---|---|
| `check [-server version] <folder>...` | Checks manifests against the folder around them |
| `pack [-out dir] [-targets list] [-freebsd-gcflags flags] <folder>` | Builds every platform and writes the checksum list |
| `pack [-out dir] -prebuilt <folder of programs> <folder>` | The same for programs built some other way, named `<entry>-<goos>-<goarch>`. A system with none there is left out |
| `pack [-out dir] -web <built folder> <folder>` | Packs a built web bundle |
| `sign [-key file] <file>` | Writes `<file>.sig`. The key defaults to `WMS_SIGNING_KEY`, then `~/.wms-signing/release.key` |
| `keygen -key file` | Makes a signing key, and prints the public half |
| `bump`, `needs-bump` | See [Versions](#versions) |
| `withdraw`, `restore` | See [Withdrawing a version](#withdrawing-a-version) |
| `catalog-add`, `catalog-check`, `catalog-sign` | See [The catalogue](#the-catalogue) |

`kit/module-kit.sh` in WittyModule writes what a module's repository needs from its templates: its workflows, Dependabot's settings, a `.gitignore`, a `.gitattributes` and a section of its README. `.github/workflows/release.yml` runs when a `v*` tag lands. The building job has no signing key and no write token. The signing job runs on a clean machine, in a `release` environment, and sees only the checksum list and the key, and it refuses a list naming anything but its own module and version. A module with a part in the browser builds that first, and packs them together.

A release of version `V` has one signed list covering everything:

```
<id>-V-SHA256SUMS.txt       hashes of each archive, the manifest, and every file in each archive
<id>-V-SHA256SUMS.txt.sig   its signature
<id>-V-module.json          the manifest, so a release can be judged before downloading it
<id>-V-<os>-<arch>.tar.gz   a program's files (.zip on Windows), or
<id>-V-web.tar.gz           a bundle's files, the same for every platform
```

A release then has to be listed. The refresh in [WittyModuleCatalog](https://github.com/wittywilla/WittyModuleCatalog) adds it and signs the catalogue, and servers find it from there.

## What a server does with a release

**Check.** Reads the catalogue, or for a fork its GitHub releases. A release not seen before has its list, signature and manifest fetched and verified, up to twelve per check. What was learned about a fork is kept in `<data>/modules/<id>/feed.json` and verified again when it's read. Nothing leaves the server unless settings allow it: `moduleUpdateCheck` looks twice a day, and if never set it follows `updateCheck`. `moduleAutoInstall` installs what fits, and is off by default. An admin pressing **Check now** always works, and a module taken off this server asks nobody anything.

**Install.** Each step leaves the running module untouched if it fails:

1. Verify the list's signature, and that the manifest is for this module, this version and this repository, and agrees with what the catalogue said.
2. Download the archive, hashing as it arrives, and stop at the size in the release.
3. Unpack to a work folder, refusing links, devices, absolute paths and paths that climb out.
4. Check every file against the signed list, refusing any extra or missing file.
5. Start the helper once, where there is one. Its hello must name the same module, version and API. A `program` must answer the hello too.
6. Rename the folder into `versions/V`, then save the state atomically.
7. Switch over. The next call uses the new version, with no server restart.

**On disk.** Everything is in `<data>/modules/`, never in the program folder, so this also works in containers and in protected installs. The active, previous and pinned versions are kept. The signed list stays beside the files and is checked again every time a helper starts, so a file changed on a shared data folder is refused rather than run. If the data folder doesn't allow programs to run (`noexec`, common on network shares), the install fails at step 5 with a plain message.

**Going back by itself.** Three calls in a row failing at the process level (crash, hang, garbage), or a browser's reports as above, block that version with the reason, and the previous version takes over or the module goes without. A `*CallError` isn't a failure. Changed files end a version's use at once. A WittyPlay game that won't start isn't one either, unless WittyPlay's helper itself went away or answered nonsense (`stream.ErrHelper`): the runner stopping, a core crashing or refusing, or a console this server can't draw is that game's, core's or console's problem, and is recorded against the core (`game_core_plays`), so one console failing never takes every game away. A version blocked by games failing before this, with "the game runner stopped before the game was ready", is put back once (`liftGameFailureBlocks`, with a `put-back` event). A blocked version isn't installed automatically again, but an admin can choose it.

## Withdrawing a version

A release can't be taken back from everyone who has seen it. So each module can publish a signed list, `<id>-withdrawn.json` and its `.sig`, on a release with the tag `withdrawals`. The **Withdraw a version** workflow in a module's repository does this, from the Actions tab, using `wittymodule withdraw` and `restore`. Set `withdrawn` on the version in the catalogue too.

| Severity | Choosing it | If it's in use | Automatic updates |
|---|---|---|---|
| `broken` | A warning | Stays, with a warning | Never picked |
| `security` | **Refused** | Goes out of use straight away, even if pinned | Never picked |

The list has the module's name inside what's signed, so one module's list can't be used for another. It has a serial number that only goes up, and a server keeps the highest it has seen, so an old list can't bring a withdrawn version back, and hiding the list doesn't either. A newer signed list can restore a version.

## Data survives a version change

A version says, in its signed manifest, the newest format of data it writes (`dataFormat`) and the oldest it can read (`dataFrom`), and the server remembers the newest format used so far. A version that can't read what's there is **refused**, with the reason, both when choosing it and at every start. Today no module declares a format, as notes, progress and saves belong to the server. The first that keeps data of its own must set these.

## The catalogue

A server learns which modules exist from one signed file, with nothing compiled in. It lists every module and every version, with what a store shows and where each version's files are. This project's is in [WittyModuleCatalog](https://github.com/wittywilla/WittyModuleCatalog), at

```
https://github.com/wittywilla/WittyModuleCatalog/releases/download/catalog/catalog.json
https://github.com/wittywilla/WittyModuleCatalog/releases/download/catalog/catalog.json.sig
```

`internal/modules/known.json` in the server is a copy of its descriptions with no versions, so a page can name a module on a server that has never been online.

`Catalog` in WittyModule (`catalog.go`) is the code that reads and checks one, and `wittymodule catalog-add`, `catalog-check` and `catalog-sign` write them. The `.sig` is the same as a release's: base64 of Ed25519 over the file's exact bytes.

```json
{
  "format": 1,
  "name": "WittyMediaServer modules",
  "serial": 12,
  "generated": "2026-11-01T12:00:00Z",
  "modules": [
    {
      "id": "wittyphotos",
      "name": "WittyPhotos",
      "summary": "Photo libraries: what a photo says about itself.",
      "description": "Plain text, as long as a store page needs.",
      "icon": { "url": "wittyphotos.png", "size": 4210, "sha256": "…" },
      "publisher": { "name": "WittyWilla", "url": "https://github.com/wittywilla" },
      "repo": "wittywilla/WittyPhotos",
      "group": "photos",
      "libraries": ["photos"],
      "requires": [],
      "core": false,
      "needs": [],
      "updates": "Reading EXIF, picture sizes, and the preview inside RAW files.",
      "stays": "The photo pages in the app.",
      "versions": [
        {
          "version": "0.3.0",
          "delivery": "helper",
          "api": 6,
          "minServer": "0.9.5-alpha",
          "maxServer": "0.9.x",
          "status": "stable",
          "license": "AGPL-3.0-or-later",
          "permissions": [],
          "released": "2026-11-01",
          "prerelease": false,
          "changelog": "Plain text: this version's section of the module's changelog.",
          "sums": "https://github.com/wittywilla/WittyPhotos/releases/download/v0.3.0/wittyphotos-0.3.0-SHA256SUMS.txt",
          "sig": "https://github.com/wittywilla/WittyPhotos/releases/download/v0.3.0/wittyphotos-0.3.0-SHA256SUMS.txt.sig",
          "manifest": "https://github.com/wittywilla/WittyPhotos/releases/download/v0.3.0/wittyphotos-0.3.0-module.json",
          "platforms": {
            "linux-amd64": { "url": "https://github.com/…/wittyphotos-0.3.0-linux-amd64.tar.gz", "size": 1446318, "sha256": "…" }
          },
          "withdrawn": { "severity": "security", "reason": "Only there when a version has been taken back." }
        }
      ]
    }
  ]
}
```

| Field | What it means |
|---|---|
| `format` | This file's format. A server refuses a higher one in words ("a newer server can read it") and keeps its last good catalogue. Adding a field doesn't raise it, and readers ignore fields they don't know |
| `serial` | Only ever goes up, and a server keeps the highest it has seen, so an older catalogue can't be replayed to bring a withdrawn version back |
| `summary`, `description`, `changelog`, `reason` | **Plain text**, with no control characters and line breaks only in the long ones. Always show it as text, never as HTML or Markdown |
| `icon` | Optional. A PNG of at most 256 KiB, checked against its size and hash. A server fetches and keeps it, so a page never asks anyone else for it. With no icon, the store draws one from the name |
| `screenshots` | Optional. Up to 8 PNG or JPEG pictures of at most 2 MiB each, checked the same way, fetched when someone opens the module's page |
| `publisher` | Who it comes from. `key`, also optional, is the base64 public key its releases are signed with, when that isn't the catalogue's own |
| `group`, `libraries`, `requires`, `core`, `needs`, `updates`, `stays` | As in the [manifest](#the-manifest), from the newest version |
| `versions` | Newest first, up to 100, and may be empty for a module listed before its first release. A version never changes once listed, except for `withdrawn` |
| `delivery`, `api`, `minServer`, `maxServer`, `license`, `permissions` | As in the manifest. An install is refused unless all of these match the release's signed manifest (`MatchesManifest`) |
| `prerelease` | Offered under the rules in [Version ranges](#version-ranges-including-the-edges). A version with a label such as `-beta` counts anyway |
| `changelog` | May be empty when there's nothing to report: the store then shows a plain line of its own |
| `platforms` | Keyed `GOOS-GOARCH` (`linux-arm` is the armv7 build), or `all` for a web bundle. A platform not listed means no build for it |
| `sums`, `sig`, `manifest`, each `url` | `https`, or a path below the catalogue's own folder, which is how an offline starter set and a test catalogue work. Nothing else: no `http`, `file`, `..` or query |
| `withdrawn` | `broken` warns, and `security` refuses it, as in [Withdrawing a version](#withdrawing-a-version). A module's own signed list still counts as well |

Limits: 8 MiB for the file, read with that limit in force; 1000 modules; 100 versions each; 256 MiB for an archive.

**What the signature means, and doesn't.** The catalogue only offers. An install still checks the release's own signed list and manifest and every file in the archive, and also that the catalogue's description of the version matches. So a catalogue can't describe a version as asking for less than it does, and holding only a catalogue's key runs nothing.

**The rules for a server.**

1. Check the signature before reading anything in the file (`VerifyCatalog`), then compare `serial`. Failing either keeps the last good catalogue, and the store says why in a line.
2. Keep the file and its signature in `<data>/modules/`, and check them again when reading them back, so the store works offline.
3. Offer a version only if `Supports` passes for this server. Show the reason on one that doesn't, rather than hiding it.
4. Ask for one file at a time, with its limit in force, and hash as it arrives.
5. Never let a page fetch from an address in a catalogue. The server fetches and serves what the page shows.

**A test or offline catalogue** is a folder holding `catalog.json`, `catalog.json.sig` and the files, with relative paths:

```bash
wittymodule pack -out release/wittyphotos .
wittymodule sign -key test.key release/wittyphotos/wittyphotos-0.3.0-SHA256SUMS.txt
wittymodule catalog-add -catalog catalog.json -base wittyphotos -pub <test public key> release/wittyphotos
wittymodule catalog-sign -key test.key catalog.json
```

## Stores other than this project's

A store is a `catalog.json` at an `https` address. To run one, make a folder with `catalog.json` and the release files, as in [the catalogue](#the-catalogue), and run `wittymodule catalog-sign -key <file> catalog.json`, which writes `catalog.json.sig` and `catalog.json.key`. Give people the address and, somewhere else, the key.

![The page listing other module stores](images/store-sources.webp)
*Other stores, on a server using only this project's.*

What a server does with one, in `internal/modules/stores.go`:

- An admin adds it after a warning, with its key pinned at that moment. The key comes from what the admin pastes, or from `catalog.json.key` beside the catalogue, for the admin to check.
- Its signature is checked against the pinned key before anything in the file is read. Its serial only goes up, and raising the serial is required for any change: the same serial with different contents is refused.
- A module from it is held to the fork rules: an admin chooses each version, nothing updates by itself, and it gets a fork's limits. Its releases must be signed with the store's key, or the `publisher.key` it gives.
- An `id` that this project's catalogue also lists is a fork of that module. A store can't replace a module by listing it, and WittyTuner can't be replaced at all. An `id` nobody knows is shown as in development.
- A store's addresses are fetched like any other address someone typed: no private or local addresses unless the admin allowed that for this store, no following redirects that break that, and never link-local. Sizes are enforced while reading: 8 MiB for a catalogue, 4 KiB for a signature, 256 KiB for an icon, 2 MiB for a screenshot.
- Characters that reorder or hide text are taken out of what it says, and a module using the name of one of this project's modules is called out.

What a person sees and agrees to is in [Other stores](MODULE-STORE.md#other-stores).

## Using someone's fork

Someone can publish their own version of a stock module, and an admin can point that module at it. Every other part of the system then treats it as that module. What a person sees is in [Using someone's fork](MODULE-STORE.md#using-someones-fork).

**To publish a fork:** change `repo` in `module.json` to yours, keep the `id`, run `wittymodule keygen -key <file>`, and add that key as your repository's `WMS_SIGNING_KEY` secret. The release workflow that comes with the module does the rest. Give people the public key it printed.

**What your fork gets:**

- No permissions at all: `mayHave` is only for stock modules.
- The strict sandbox. On Linux it has no sockets and can't change what's in files, and if the system can't apply that (Landlock ABI 3, which is kernel 6.2, and a 64-bit system) it doesn't run. On Windows it keeps its network.
- No forks where there's nothing to box them in: `ForkRefusal` in `internal/modules/source.go` refuses a fork on FreeBSD, on a Mac whose sandbox-exec won't take the profile, and whenever `WITTY_NO_MODULE_FORKS=1` is set, whether it comes from the form or a store. On a Mac where it works, a fork also needs the `weak-sandbox` [override](#overrides-custom-modules-and-installing-from-a-file).
- Its key is good for that one module, and it never updates by itself.

A forked game runner goes through the same limits, and may also write to its own save folder and open devices such as a graphics card.

**WittyTuner can't be replaced.** Nothing outside it could tell whether a fork still refused encrypted channels. Disc engines can be replaced, because video never passes through them: FFmpeg reads the disc from locations the server has checked. This isn't a way to add decryption, because the refusal doesn't depend on the module. What FFmpeg opens for WittyTuner must name a limited list of protocols, never with `crypto` or files on it.

**What these limits don't cover.** A fork's menus and subtitles are pictures the server can't read, and it checks only samples of a disc for encryption, so a disc scrambled only in places a sample misses could in principle show a fork's pictures of it. FFmpeg still can't play such a disc's video.

## Signing

**One module key, separate from the server's release key, not one per module.**

- A release key can sign a server, which runs with no limits at all. A key that signs modules has to sit in the secrets of many repositories, where it's far more exposed, so it shouldn't be able to. `moduleKey` in `internal/update/keys.go` is trusted for modules and never for a server.
- One key per module would mean many keys to look after, and a new server for every rotation. What it would buy is limited: a bundle signed with a leaked key can already act as an admin in that admin's browser.
- Because one key is shared, the signing job refuses a checksum list naming anything but its own module and version, and required approval on the `release` environment, with a protection rule on `v*` tags, is strongly recommended.
- Forks have keys of their own, good for one module only.

If a module key leaks, remove it from `moduleKey` and release a new server, and any version it signed stops being trusted. The owner's steps are in [The module key](PUBLISHING.md#the-module-key).

## Which systems

A helper or service is built for every system the server runs on: Windows, Linux, macOS and FreeBSD, the last on amd64 and arm64. `wittymodule pack` builds them all by default, and each is listed in the catalogue under its system. WittyPlay's FreeBSD builds need `-freebsd-gcflags github.com/ebitengine/purego/internal/fakecgo=-std`, which the kit passes to anything using that library. A web bundle is one file for all of them.

A program built with something other than Go, as WittyCouch Host is, packs what it built with `-prebuilt`, and may not reach them all: WittyCouch Host has no FreeBSD build, or any for Linux on 32 bits or Windows on arm64. A server that finds no build for its own system says that in plain words in place of the button to add it, for that module and for any built on it.

FreeBSD builds are cross-compiled and packed, and haven't been run. macOS hasn't been built or run here.

## A starter set for offline use

A release of the server can carry signed modules, for a machine that never reaches the network. This is a step in packaging: it only copies a folder that a catalogue was built into.

```bash
WMS_STARTER=<a folder with catalog.json, catalog.json.sig and the archives> scripts/build-release.sh 0.6.0-alpha linux/amd64
```

They land in `modules/` beside the program, or in `Contents/Resources/modules` in a Mac app, and go through the same checks as a download: the catalogue's signature, its serial, and each archive's size, hash and signature. Nothing's installed until someone adds it.

## Developing a server and a module together

A normal build of the server needs only WittyModule and the core libraries `go.mod` names, at released versions. Nothing about a module needs to be beside it. How the repositories are set up on a development machine is in `docs/REPOSITORIES.md`.

**A change that crosses the line** is two changes in two repositories: the module's, and WittyModule's when the contract between them changes (`integration.json`, the scan hooks, the host API). A module asks for what it needs with `host` ranges in its `integration.json`, so a server that doesn't offer it yet refuses the version with the reason.

**To try a real module on a server,** build a catalogue from your checkouts with a throwaway key. Only a server built with the `updatetest` tag reads it, and no release can be:

```bash
scripts/make-test-catalog.sh /tmp/catalog <folder holding the repositories> WittyPlay WittyDVD
python3 -m http.server --bind 127.0.0.1 8099 --directory /tmp/catalog &
go build -tags updatetest -o /tmp/wittymediaserver ./cmd/wittymediaserver
WMS_UPDATE_KEY=$(cat /tmp/catalog/test-key.pub) WMS_MODULE_CATALOG=http://127.0.0.1:8099/catalog.json /tmp/wittymediaserver
```

**Tests of what the server does with a real module** need that folder, and are skipped without it:

```bash
WMS_TEST_CATALOG=/tmp/catalog go test ./...
```

## Overrides, custom modules and installing from a file

A server refuses some versions on a judgement rather than an impossibility, and an administrator can install those anyway with an **override**. The rules for a module's author are in WittyModule's `docs/SPEC.md` (sections 4 and 22); what a person sees is in [Installing past a rule](MODULE-STORE.md#installing-past-a-rule). The server's side is `internal/modules/override.go` and `override_install.go`.

| Kind | When | Severity |
|---|---|---|
| `incomplete` | The manifest's `status` is `experimental` or `incomplete`; or a version has no `sdui.json`, or one that fails the catalogue, and then runs without its SDUI | 1 |
| `out-of-range` | The version needs a newer server than this one (`minServer` is above it) while its module API is the one this server speaks: the range is then ignored. Never a version made for an older server, which needs an update (`rangeOnly`) | 2 |
| `local-file` | Installed from an uploaded release archive | 2 |
| `custom` | A module ID this server doesn't know | 3 |
| `untrusted-key` | Signed, by a key this server doesn't trust for this module | 3 |
| `weak-sandbox` | A module from another publisher on macOS, where the only sandbox is sandbox-exec | 3 |
| `unsigned` | No signature at all | 4 |

**Never overridden.** A module API other than the one the server speaks (6), a version made for an older server, a delivery or protocol other than the one expected, a data format that would lose data, a version withdrawn for security, no build for this system, a replacement for WittyTuner, `WITTY_NO_MODULE_FORKS=1`, a system with no sandbox for other publishers' code (FreeBSD and others), and a Mac whose sandbox-exec won't take the profile.

**The go-ahead** (`OverrideAccept`) names exactly the kinds needed, no more and no fewer; from severity 3 it has the module's ID typed; the route asks for the administrator's password, and code with two-factor sign-in, again. Anything else is refused: 409 `needs-override` without one, 400 `bad-override` with one that doesn't fit, each with `needsOverride` saying what would.

**What an override changes, and what it doesn't.** It is kept in the module's state (`override`: the kinds, who, when, the version, the key's fingerprint, the permissions given and where it came from) and written to the audit log. The module is pinned and `noAuto` is set, so nothing updates it by itself; installing a version that needs no override clears it, and one that needs another asks again. `unsigned`, `untrusted-key`, `custom` and `weak-sandbox` make it someone else's code: no `mayHave` permissions, only those the administrator ticked (each one the manifest asks for, never under `WITTY_NO_MODULE_FORKS=1`), and the strict sandbox with no fallback. `incomplete`, `out-of-range` and `local-file` on a trusted official module keep the official rules. **Remove override** goes back to the previous version when that needed none, or takes the module off; a custom module goes altogether.

**Known only after download.** A version's own `status` and its `sdui.json` are read from the release itself, never from what a catalogue says. A version whose need shows only then is downloaded, verified and held (at most 8, for 30 minutes), with phase `needs-override` and the module's `pending`; installing that version again with a go-ahead uses the held copy.

**From a file.** `POST /api/module-uploads` takes the archive and, when there are any, its checksum list, signature and the publisher's key. It is unpacked under the usual limits and checked as a download is, and every file is held to a signed list when there is one. An unsigned version is hashed at install and signed with the server's own key (`<data>/modules/.local-key`, trusted only for versions an override names), so a file changed afterwards is refused like any other. A module this server doesn't know is kept across restarts as a custom module from its saved state.

**A store** shows a version's `status`, `statusNote`, a summary of its SDUI (`ui`) and a summary of its `integration.json` (`integration`: `routes`, `screens`, `settings`, `data`, `feature`) from the catalogue, which `wittymodule catalog-add` writes, read and checked by `wittymodule.ParseCatalog` with the rest of the signed bytes; they only describe it. Once a version is installed, the module's `integrationAdds` sums up its own `integration.json`, which says more (`routeKinds`, `setup`, `libraries`). The module page shows both as **What this adds**.

## How the apps use modules

The same modules run inside apps built for one job. Each app has its own repository.

- **WittyReader** is a web app at heart: the reader modules with a host that opens files from the disk and keeps notes on the device. No server needed.
- **WittyMediaPlayer** is a Qt 6 window that decodes with FFmpeg's libraries, and runs the WittyDVD and WittyBluray engines in a small helper program beside it, reached over a pipe with the same helper protocol. WittyVisualizer's effect files run there too.
- **WittyMediaClient** is the apps that connect to a server. It uses the server's [Client API](CLIENT-API.md).

## Host media: live streams as an extension point

A module that makes live television or radio asks the host for a stream (`transcode`) and the host converts it, cuts it
in pieces and serves the playlist under `/api/v2/module-transcodes/`. The code is `crates/wms-live`, reached through
`crates/wms-modules/src/live.rs`. A module needs the `transcode` capability.

| What is asked | What it decides |
|---|---|
| `playout` | Titles and slates played one after another by the clock. A piece that fails or ends early is dark until the next is due |
| `stream` | An address: an MPEG transport stream, an HLS playlist, or at home a DASH manifest. The module needs `network` for the host |
| `feature`, `route` | A transport stream from the module that provides a feature (needs `features.use`), or from the module's own route |
| `live.window` | How many seconds a player can go back, 1 to 21600 (6 hours) |
| `maxHeight`, `copyVideo`, `lowPower`, `deinterlace` | The tallest picture, converting even what could be copied, taking as little of the computer as can be |
| `output` `mpegts` | A recording: a `stream` or `feature` source written as it came, to the data folder or a picked folder |
| `still` | One frame of an item, a disc title or a file at `start`, as a JPEG kept for ten minutes. No session |
| `media` with `live` | A disc stretch the module described, played from `start` behind a live window |

`changeTranscode` gives a running stream new limits (a film is made anew from where the player is, under the same
addresses), `endTranscode` ends it, and the event `transcode.ended` says why
one ended (`done`, `stopped`, `encrypted`, `unreachable`, `disk` or `refused`).

What the host decides for every module:

- A picture that every player shows is copied; any other is converted, to at most 1080 lines, or 720 on a small computer
  when it is taller than 1080. High dynamic range is always mapped. The sound is AAC 160k stereo 48 kHz.
- A lost source is opened again, longer apart each time, and given up after five tries. Players get a dark frame
  meanwhile. A recording goes on in the same file, with the break marked in it.
- A stream nobody asks for ends after 90 seconds. At most 16 streams run at once.
- A stream plays only for the sign-in it was made for, or for the host when nobody's request started it.
- A profile's limits hold: the kinds of channel it may watch or record, and its screen time, which is looked at when a
  stream is started and with every piece sent.
- Whoever is sent pieces of a stream is shown in "now watching" and counted in "Playing now", until it ends.
- The administrator's "low power" setting makes live streams the small computer's way, running ones too.
- A module's read is let go of when its stream stops.
- Nothing encrypted is played or recorded.

---

<sub>WittyMediaServer documentation</sub>
