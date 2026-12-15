# Module API 7: extension points, shared features, and what every module needs from the server

For the owner and every session working on modules. This plan covers three things:

- what the built-in modules still need from the server (the inventory);
- the general extension points and the shared-feature registry that replace those needs (module API 7);
- the order WittyTV and the other modules move in.

It follows [MODULAR-MODULES.md](MODULAR-MODULES.md) (module API 5), which it extends, and [MODULARITY.md](../../MODULARITY.md), the rule.

**Next (2026-12-15):** [INDEPENDENT-MODULES.md](INDEPENDENT-MODULES.md) takes this further: no module code in the server at all, and every module able to run as its own app. **Decided:** this API is folded into that version. Both are module API 7, in 0.10.x, with `minServer` 0.10.0-alpha; 0.9.5-alpha ships on API 6. Where this document says 0.9.5-alpha for API 7, read 0.10.0-alpha.

**Status (2026-12-10):** module API 7 is designed and its first part is built, in pull requests against `v0.9.0-alpha`:

- **WittyModule 0.6.1-alpha:** the types and checks; `docs/EXTENSION-POINTS.md`; the template module `template/wittyhello` and its tests.
- **This server:** the registry, `GET /api/extensions`, running an extension, the host API's `/features` calls, and the job runner.

Nothing moves out of the server yet. Moves start after 0.9.5-alpha, on the `alpha` branch ([RELEASE-CHANNELS.md](../../RELEASE-CHANNELS.md)).

**The owner, 2026-12-09:** "Don't be afraid to make a new module api version as well. Make it robust and actually fit the vision of 1st party and 3rd party modules needing nothing more from the server other than the listed compatible versions. Move all module version support requirements to the latest alpha release that this new API will be implemented on with WittyMediaServer."

So:

- A server of 0.9.5-alpha takes module API 7 only.
- Every module's `minServer` becomes `0.9.5-alpha`.
- A module needs nothing from a server except its `minServer`/`maxServer` and the host-feature ranges in its `integration.json`.

- [What a module needs from the server today](#what-a-module-needs-from-the-server-today)
- [Module API 7](#module-api-7)
- [What is built, and what is next](#what-is-built-and-what-is-next)
- [WittyTV: the move, one step at a time](#wittytv-the-move-one-step-at-a-time)
- [The other modules](#the-other-modules)
- [Decisions for the owner](#decisions-for-the-owner)

---

## What a module needs from the server today

Surveyed against `v0.9.0-alpha` at `c4081cd5`. Line counts leave out tests.

Each need falls into one of three classes:

- **Host:** stays in the server, because every module shares it, or because the server must check it itself.
- **Point:** becomes a general extension point or shared feature.
- **Move:** belongs to one module and moves into it.

### Extension points that exist, and the gaps

| What a module adds | Exists today as | Gap |
|---|---|---|
| API routes | `integration.json` `http`, proxied by `module_routes.go` (auth, feature, item, limits, WebSocket) | None |
| Pages | `sdui.json` `pages`; `web.routes` with frames | None |
| The main menu | `sdui.json` `navigation`; `navFold` | None |
| Other menus (account, Add, admin) | Nothing | **API 7 `extends.menus`** |
| Settings sections | `sdui.json` `settings` (every app); `web.settings` (web) | None |
| Setup steps | `web.setup`, `module_setup.go` | None |
| Home rows | `sdui.json` `inserts` into `home` | None |
| Item actions | `itemMenu` in a bundle's `register`, given only to the module that claims the player for a media kind; no manifest field; play buttons hard-coded in `ItemPage.tsx`, `openItem.tsx` | **API 7 `extends.actions`** |
| Player controls | Nothing. The disc remote and tray live in the server and are lent back to WittyDisc (`moduleApp.ts:107-114`) | **API 7 `extends.playerControls`** |
| Background jobs | Progress reports only (`POST /host/v1/tasks/{name}`). No module job is scheduled by the host. WittyTV's loops start from route registration | **API 7 `extends.jobs`** |
| Shared features | Nothing. Workarounds:<ul><li>WittyInk's reader kit is a special global (`moduleBundles.tsx:20,105`);</li><li>WittyTV's disc scenes call the disc modules' routes directly (`DiscScenes.tsx:133`);</li><li>WittyTV channels use `dvdsession` and `s.BD` inside the server;</li><li>`requires` has no version range</li></ul> | **API 7 `provides` / `uses`** |
| Cards, players, readers, takeover | `web.cards`, `players`, `readers`, `takeover` | None |
| Scan hooks, live sessions, data, lifecycle, network | `scan`, `live`, `data`, `lifecycle`, `network` | DVD, Blu-ray, CD, books and photos still use engines wired by hand in `serve_cmd.go:292-373`, not scan hooks |
| Capabilities flags, library types, item kinds | Static lists, `api_capabilities.go:72-88,153-154` | **Next:** computed from manifests |
| Parental features, log categories, theme scopes, backup parts | Partly from manifests (`feature`, log topics, `data.backup`). `profileHides`, `liveTVHides`, `logging.go` categories, `themeOverrides.ts` and backup parts are static | **Next:** declared by modules |
| Module-only host calls | `/host/v1/discs/*`, `/cds/*`, `/tv/guide/*`, each allowed for one module | **API 7 shared features**, offered by the module that owns the data |

### WittyTV

WittyTV is the largest. It is built into the server, not a store module, and owns these tables in the `schema.wittytv` track:

- channels, channel days, history and bumpers;
- EPG channels and programmes;
- recordings and recording rules;
- favourites, reminders and TV sets.

Its settings rows are `tv*`, `dvr*` and `wittytvLookAsk`. Its data folders are `channel-logos/`, `bumpers/`, `recordings/` and `clone-guides/`.

| Area | Lines | Class |
|---|---:|---|
| `internal/channels` (library channels, schedules, station cloning, sets, favourites, reminders, up next, logo bug) | 7,242 | Move |
| `internal/livetv` except `hlsgate.go` (guide store and ingest, DVR scheduler and recording, programmes) | 3,015 | Move |
| `internal/livetv/hlsgate.go` (refuses encryption keys on a stream) | 550 | **Host** (an encryption guard; offered to the module through the transcoder host API) |
| `internal/tuner` (the tuner source interface) | 106 | Move (into WittyTV, as the contract WittyTuner's shared feature answers) |
| `internal/tuner/mpegts` (scrambled-stream detection) | 1,421 | **Host** (an encryption guard) |
| `internal/tuner/xmltv` | 429 | Move (WittyTV's; WittyTuner has its own copy) |
| `internal/server` TV handlers:<ul><li>`api_channels.go` 1,675</li><li>`api_tuners.go` 887 (recordings and rules)</li><li>`api_clone.go` 542</li><li>`api_tvextras.go` 543</li><li>`api_tvsets.go` 491</li><li>`api_tvprogramme.go` 570</li><li>`api_tvcatchup.go` 278</li><li>`api_timeshift.go` 397</li><li>`upnext.go` 528</li><li>`api_logobug.go` 92</li><li>`recordable.go` 114</li><li>`parental_live.go` 141</li><li>`host_tv.go` 93</li><li>`wittytv_look.go` 52</li></ul> | about 6,400 | Move |
| `web/src/pages/tv` (57 files, plus CSS), `remote/tvTarget.ts`, `spec/specs/channelEditor.ts`, the `tv` locale files | 8,581 + 1,634 CSS | Move (the module's web part) |
| **Total** | about 27,000 | |

**Calls the WittyMediaClient apps make**, which must keep answering: they are documented in `docs/CLIENT-API.md`, `LIVE-TV.md` and `CHANNELS.md`.

- `GET /api/guide`, `/guide/search`.
- `/api/tv/{key}/tune`, `leave`, `live/*`.
- `startover`, `timeline`, `shift/*`, `catchup/*`, `programme`, `logo`.
- `GET /api/channels`, `/channels/{id}/logo`.
- `/api/tv/settings`.
- `/api/recordings`, `/recording-rules`.
- `/api/tv/favourites`, `/tv/reminders`.
- `/api/tv-sets`.
- `/api/time`.
- These admin calls: channel create, preview, suggestions, from-network, bumpers, clip preview, videos and discs.

**Generic server code that names WittyTV.** Each item becomes an extension point (Point), except where marked otherwise.

- `server.go`: fields `Channels` and `TV`; channel-suggestion warm-up after a scan.
  - Becomes a `scan.finished` event and a **job**.
- Starting and stopping the TV manager: `serve_cmd.go:367,584`, `background.go:50`, the loops started in `tunerRoutes` and `cloneRoutes`.
  - Becomes **jobs** and **lifecycle**.
- `api_notify.go`: recording notifications.
  - Becomes the host API's `Notify`.
- `api_auth.go:747`: forgetting a deleted account.
  - Becomes the `user.deleted` event.
- `sdui_data.go`: the `liveNow` and `recordings` sources and channel search; `sdui_pages_data.go` reminders.
  - Become **module SDUI sources**.
- `pkg/sdui`:
  - the catalogue's `liveNow`, `recordings`, the `livetv` page kind, the `guide` native screen;
  - the stock Home `onnow` row, presets and experiences.
  - These become the module's `sdui.json`: pages, sources, inserts and presets.
  - The `guide` and `livePlayer` native screens stay in the catalogue as **general** native screens. Any module may name them.
- `api_capabilities.go` (13 TV flags), `sdui_limits.go` (`liveTVHides`), `library/access.go` (`LiveTV`, channel switches), `parental.go`, `api_parental.go`.
  - Become **flags and parental features declared by modules**.
- `backup.go` (the channels and recordings parts, table classes, data folders), `uninstall/data.go`, `datahome/readme.go`.
  - Become the module's **data** part.
- Log topic `tv`, `explain.go` tuner patterns, task types `guide` and `recording`, notify kind `Recordings`.
  - Become **declared by the module**.
- `stream_tokens.go:168-171`: live, catch-up and shift as stream-token scopes; `limits.go:44` bumper upload size.
  - Become route declarations (`plays`, `stream`, `limits`).
- `api_quality.go` live special case, `main.tsx` quality for `/tv/`.
  - Become a host playback-quality API.
- `look.go` `TVTheme`; `wittytv_look.go` and its callers in `api_admin`, `api_modules`, `module_setup` and `post_update`.
  - Become a **setup step** of the module's.
- Web:
  - `App.tsx` routes, `ReminderWatcher` and `TvHost` in the mini player;
  - `SettingsPage.tsx` "Library channels & WittyTV";
  - `AppearanceSettings.tsx` and `setup/Look.tsx` looks;
  - `HomePage.tsx` `onnow`;
  - `PlayerPage.tsx` `TvMini`;
  - `NativeViewHost`, `sdui/routes.ts`, `themeOverrides.ts`, `Sidebar.tsx` and `TopBar.tsx` TV cases;
  - `Profiles.tsx` switches.
  - These become **web routes, frames, settings, setup, home rows, player controls and the mini player as a frame**.
- Shared with the host, not WittyTV's:
  - the `logos` table and logo service;
  - `internal/hls/live.go`;
  - the commercials library kind;
  - credits detection, whose `tvFindCredits` switch moves.

**In flight in other sessions, and WittyTV's code: it moves with the module.**

- **Logo variants and colour logos:** a logo variant editor and a "colour logos" WittyTV setting. They touch `pages/tv/TvSettings.tsx`, `LookPanel.tsx`, `look.ts`, `components/BrandLogo.tsx`, `LogoChooser.tsx`, `library/logos.go`, `api_channels.go` (`tvSettings`) and `api_logos.go`.
  - The editor and the setting move in TV3 and TV6.
  - The logo store itself stays the host's, as other modules use logos too.
- **Generated logos for channels without one:** category logos made by a script, and a "show the channel's name" setting.
  - Both move in TV3, with library channels. The generating script becomes WittyTV's, run as one of its **jobs**.
  - Its setting moves with the TV settings.

Nothing in this plan's first stretch edits those files. The WittyTV move takes them as they land.

### Discs, CD, books, photos and the rest

| Area | Server code left (lines) | Host (stays) | Point | Move |
|---|---:|---|---|---|
| Disc (shared) | `disckey` 107, `api_dvd` 414, `api_disc` 372, `api_discrank` 238, `host_discs` 429, library `discfolder`/`discrank`/`discsource` 836 | HLS transport, rankings stored on items | Disc analysis cache; `/host/v1/discs/*` becomes the disc modules' **shared feature** `disc.analysis`; disc playback for WittyTV becomes `disc.playback`; the disc folder scan becomes a **scan hook**; disc play buttons become **actions** | The disc page, ranking logic, `Remote.tsx`/`remoteKeys.ts`/`InsertDisc.tsx` (545) to WittyDisc |
| DVD | `dvd` 1,942, `dvdsession` 1,944, `dvdremote` 1,239 | `scramble.go`, `check.go` (guards and answer checks), the helper transport | `serve_cmd.go` engine wiring becomes **a player host for a media kind** | Presentation half of `dvdsession` (plan #20-22) |
| Blu-ray | `bluray` 1,882, `bdsession` 2,864, `bdremote` 1,296, `api_bluray` 186, library `bluray` 258 | `encrypted.go` (AACS guard), transport | Java runtime choice becomes a tools host API; scan hook | Presentation, BD-J UI, the disc page |
| CD | `cd` 516, `cdlookup` 388, `cdengine` 291, `api_cd` 516, library `cd` 721 | FFmpeg audio stream | `cdlookup` becomes a **shared feature** (`music.discid`); `/host/v1/cds/*` likewise; scan hook; `needing("wittycd")` becomes a declared route | Layout view, CD+G, matching |
| Books and readers | `ebook` 2,616, `api_books` 271, `api_reading` 194, library books/comics/reading/bookshelf 2,161, `sdui_sources.go` book sources | The sanitiser, unpacking, annotations | WittyInk's reader kit becomes a **shared feature** (`reader.kit`, web); converters become a shared feature; book sources become module SDUI sources | Dictionary, bookshelf grouping |
| Photos | `photoengine` 88, `api_photos` 624, library `photos` 908 | Storage, EXIF, image serving, uploads | The engine wiring becomes a **scan hook**; `NativeViewHost` photo views become declared views | `/api/photos/*` queries |
| Games remnants | `games_played`, `rigs`, `streams_live` game names, `sdui_data` continue-playing, `catalog_data.go:1178-1233` (15 `wittyplay.*` ops) | Rig libraries as held libraries | The ops become the module's `sdui.ops`; continue playing becomes a home row from live sessions | |
| Others | `api_shows.go:459` visualizer flag, `FolderPicker.tsx`, `audio/visualizer.tsx` | `/api/fs` | Flags from manifests; the audio stage becomes a slot | |

**Module ids named in generic code** have to go before the server holds "nothing that only one module uses". They appear in:

- Go: about 25 places, among them `server.go:417`, `api_discrank.go:44`, `host_discs.go:47`, `parental.go:106-124`, `sdui_limits.go:41-55`, `sdui_nav_dedupe.go:64-80`, `api_capabilities.go`, `modules/service.go:381-398`, `sandbox.go:53` and `serve_cmd.go:292-373`.
- Web: about 30, among them `App.tsx`, `openItem.tsx`, `ItemPage.tsx`, `PlayerPage.tsx`, `LibraryPage.tsx`, `remote/capabilities.ts`, `moduleBundles.tsx`, `themeOverrides.ts`, `navModel.ts`, `setup/plan.ts` and `EngineColours.tsx`.

The security policy per module (`mayHave`, own sandbox) stays the server's by design, but becomes data in `known.json`, not code.

---

## Module API 7

The whole contract is in WittyModule's `docs/EXTENSION-POINTS.md`. In short:

- **One way in.** A module adds to the host only through extension points:
  - `sdui.json`: pages, the main menu, home rows (`inserts` into `home`), settings;
  - `integration.json`: routes, web screens, the other extension points below, and shared features.
- **New in `integration.json` (format 2):**
  - `extends.menus`: the account, Add and admin menus.
  - `extends.actions`: item and library actions.
  - `extends.playerControls`: on the player's bar or in its menu.
  - `extends.jobs`: background jobs the server's job runner schedules, shown in Tasks.
  - `provides` / `uses`: shared features with a name, a semantic version and a range. The host's registry keeps one provider per name, and leaves out a module whose required features aren't there. That cascades, with the reason shown.
- **Ranges for everything used.** `host` names a range for every host feature the module uses: `http`, `web`, `host`, and the new `ext` and `features`. That and `minServer`/`maxServer` are all a module needs from a server.
- **What the apps see.** The server resolves menus, actions and controls per person (`GET /api/extensions`). Every app draws them with its own components, the same on every platform. It runs an op through `POST /api/extensions/run`, which goes through the module's own route and all of that route's checks. An app that doesn't know a kind leaves it out.
- **Feature calls.** Between modules they go through the host: `POST /host/v1/features/{name}/{call}`. The caller must list the feature in `uses`, and the version in use must fit the caller's range. The provider is told who calls and for whom, and checks that person's access with the host itself.

**What this server offers from 0.9.5-alpha:**

| Host feature | Version |
|---|---|
| `http` | 1 |
| `web` | 6 |
| `sdui` | 8 |
| `host` | 3 |
| `ext` | 1 |
| `features` | 1 |

---

## What is built, and what is next

**Built (first stretch, pull requests against `v0.9.0-alpha`):**

- **WittyModule 0.6.1-alpha:**
  - `extend.go`: types and strict checks.
  - `integration.json` format 2 and the required host ranges.
  - `API`/`MinAPI` 7, `FirstServer` 0.9.5-alpha.
  - `service.Config.Jobs` and `Features`.
  - `host.Client.Feature` and `CallFeature` (host API 3).
  - The store summary of what a version adds.
  - `docs/EXTENSION-POINTS.md` and specification 7.0.
  - `template/wittyhello`, which uses every extension point. Its tests show it passes every check a server makes (`wittymodule check` included) and answers every call a server makes, built only from the public packages.
- **This server:**
  - `MinAPI` 7, and the built-in modules on API 7.
  - `Offers` adds `ext` 1 and `features` 1, with host API 3 and web 6.
  - The registry (`internal/modules/features.go`): one provider per name, required uses, the cascade. A module it leaves out has nothing in use.
  - `GET /api/extensions`, `POST /api/extensions/run`, `GET /api/extensions/features` (administrators), `POST /api/extensions/jobs/{module}/{id}` (administrators).
  - Host API `GET /features/{name}` and `POST /features/{name}/{call}`.
  - The job runner: jobs at start, on their schedule and by hand, one run at a time, shown in Tasks, stopped at their time limit.

**Next, in this order:**

1. **Every app draws the new extension points** from `GET /api/extensions`:
   - the web app: the account, Add and admin menus, a title's and a library's menus, the player's bar and menu;
   - the web host's `features` (`register` returns `features`; `host.features.get`);
   - then WittyMediaClient, Apple and Android, through the same endpoint. That is general components only, with nothing per module.
2. **Declared, not hard-coded:**
   - capabilities flags, library types and item kinds from manifests;
   - parental features and their switches;
   - log categories, task types, notification kinds, backup parts and data folders.

   Each is replaced by a manifest field, and the server's static list goes.
3. **A player host for a media kind on the server side, and scan hooks for discs, CD, books and photos**, so `serve_cmd.go` wires no engine by hand.
4. **Shared features in place of module-only host calls:**
   - `/host/v1/discs/*` becomes `disc.analysis`;
   - `/cds/*` becomes `music.discid`;
   - `/tv/guide/*` becomes `tv.guide.ingest`, offered by WittyTV.

   Each is moved in the same step as its users (no aliases).
5. **Every module repository on API 7.** Each sets `"api": 7`, `"minServer": "0.9.5-alpha"` and `integration.json` format 2 with its host ranges, and builds with WittyModule 0.6.1-alpha. This lands **with** the server's API 7 in 0.9.5-alpha. A server of API 7 runs no API 6 module, so the store must carry API 7 versions of every stock module when 0.9.5-alpha is published.

## WittyTV: the move, one step at a time

**When:** after 0.9.5-alpha, on `alpha`. Only once next steps 1, 2 and 4 are in, because WittyTV needs every one of them.

WittyTV becomes a store module, `wittytv`, a service with a web part, in a repository of its own. The server deletes its copy in the same step that each piece moves (no backwards compatibility). The apps keep working because every path they call keeps answering, now from the module.

**Paths.** Module routes are mounted at `/api/modules/wittytv/…`. The apps change their paths in the same coordinated step, as WittyPlay's game API did, with the SDUI catalogue's commands updated with them. The TV web pages keep their addresses: `/tv`, `/tv/watch/{key}`, `/tv/recordings`, `/tv/channels/*`, `/tv/sets/*`. The Android web views open these.

| Step | What moves | What it needs first | The apps |
|---|---|---|---|
| TV0 | Repository `WittyTV` from the template; module `wittytv` with `data.store` and the `schema.wittytv` tables in its own database (a clean start, as WittyPlay's, unless the owner wants an import) | API 7 everywhere | Nothing yet |
| TV1 | Favourites, reminders, TV sets (`api_tvsets`, part of `api_tvextras`, the `channels` library parts for them) and the reminder watcher (a web part with a **job** for due reminders, and the host API's `Notify`) | `extends.jobs`, events | Paths become `/api/modules/wittytv/tv/favourites…`, `/tv-sets…`, `/tv/reminders…` |
| TV2 | The guide (store, ingest, search, programme "More info") and WittyTuner's guide feed: `/host/v1/tv/guide/*` becomes WittyTV's shared feature `tv.guide.ingest`, which WittyTuner `uses` | shared features | `/guide`, `/guide/search`, `/tv/{key}/programme` |
| TV3 | Library channels: model, schedule, pool, suggestions, cloning, bumpers, up next, logo bug, channel editor (web), and their admin routes. Disc channels use the disc modules' `disc.playback` | `disc.playback`, scan event, jobs (clone refresh, bumper folder) | `/channels…`, `/tv/{key}/logo` |
| TV4 | Tuning and live HLS for library and tuner channels, start over, time shift, catch-up. The module asks the host's transcoder for the stream. **The HLS gate and the MPEG-TS guard stay the server's**, applied by the transcoder host API to every input a module hands it | a transcoder host API for live inputs | `/tv/{key}/tune`, `live/*`, `shift/*`, `catchup/*`, `/tv/settings` |
| TV5 | DVR: the scheduler and recording (jobs), recordings and rules, the after-recording rescan (host `Rescan`), recording notifications | jobs, host `Rescan`, `Notify` | `/recordings…`, `/recording-rules…` |
| TV6 | What's left in the server:<ul><li>the `liveNow` and `recordings` sources, the `livetv` page kind, the stock Home row, presets and experiences (all become the module's `sdui.json`);</li><li>capabilities flags, the parental switch, backup parts, log topic, task types, notify kind, theme scope (declared);</li><li>the WittyTV look setup step (a module setup step);</li><li>the mini player (a frame the module claims);</li><li>TV settings (module settings)</li></ul> | next step 2 | The `liveTv` flags stay as names. They are now computed from the module being in use |
| TV7 | Delete `internal/channels`, `internal/livetv` (but `hlsgate.go`, which moves into the host's transcoder package), `internal/tuner` (but `mpegts`), every `api_tv*`/`api_channels`/`api_clone`/`upnext`/`recordable`/`parental_live`/`host_tv`/`wittytv_look`, `web/src/pages/tv`, and the WittyTV migrations track | all of the above | The contract tests (`contract_modules_test.go`) record the paths before TV1 and replay them, module absent (`424`) and present |

At each step:

- the golden contract tests and the SDUI conformance fixtures run in both states;
- the WittyMediaClient sessions (Apple s3, Android s4) update their paths and run their suites (`ChannelSetsTests`, `GuideRulesTests`, `TvLookTests`, `GuideSetsTest`, `TvLookTest`);
- a manual pass checks live TV tune and catch-up with `streamToken`, on phone and TV, over peer to peer.

## The other modules

They move in the same way, after WittyTV:

1. **Discs:** WittyDisc takes the remote, tray and disc page. WittyDVD and WittyBluray offer `disc.analysis` and `disc.playback`, and take their presentation halves. The guards stay.
2. **WittyCD:** layout, CD+G and matching, with `music.discid`.
3. **WittyInk and the readers:** the reader kit becomes `reader.kit`.
4. **WittyPhotos:** its queries and a scan hook.
5. **The WittyPlay leftovers:** ops, continue playing.

## Decisions for the owner

1. **0.9.5-alpha carries module API 7.** Chosen here: the extension-point work lands in `v0.9.0-alpha` now and ships in 0.9.5-alpha, as your note asked. The consequence is that 0.9.5-alpha can't be published until every stock module has an API 7 release in the store. The alternative is to hold API 7 for 0.9.6-alpha and ship 0.9.5-alpha on API 6.
2. **WittyTV's data on the move:** a clean start, as WittyPlay's was (the default under "no backwards compatibility"), or a one-time import of channels, recordings and favourites. Recordings are files people keep, so an import may be worth it here.
3. **WittyModule's version:** 0.6.1-alpha, following its RELEASE-CHANNELS.md ("stays on 0.6.x"), although API 7 is a breaking change. Say if you'd rather call it 0.7.0-alpha.
