# The SDUI SDK: WittyScreens (0.10.x)

**Status, 2026-12-15:** the SDK is built and its tests pass, on WittyModule branch `sdk/sdui-0.10`
([draft pull request](https://github.com/wittywilla/WittyModule/pull/42)). No app uses it yet. WittyScreens is a working name.

SDUI (server-driven UI) means that the server says what a screen is made of, and the app draws it.
This document says what was wrong with ours, what replaces it, and what is left.

## Resume here (2026-12-17, later)

- **Where the code lives:** WittyModule `sdk/witty-0.10` at c8265d9 (`sdk/sdui-0.10` is retired). Server-side SDUI is this branch, draft #1097.
- **Landed since the last note:**
  - 7c16b38: whole-page `ModulePreset`.
  - 2999231: `colour` and `folder` settings rows, and `scope: "device"`.
  - e15af1f: the `witty-screens-assets` crate (Inter and the golden cases as constants; fonts now in `crates/witty-screens-assets/fonts`), parley 0.14, and Rust 1.96.
- **In flight:** nothing uncommitted. The server and apps still have to support the page presets, the colour picker, the folder browser and device settings. Disc playRoute for server-built items is agreed: module-sdk adds `items.setPlayRoute`, core's mapper appends `t=`.
- **Next 3:**
  1. Validation that an item's `route` resolves.
  2. Dock position "side".
  3. Rechecking the 23 frames in a browser once #1100 uses `Inter.woff2`.
  The corner layout is done: c8265d9 (`FrameState.corner` and `dock`, `Frame::corner_at`, `cornerAt` in wasm); the apps still have to wire it. Go `sdui/conform/cases_test.go` still builds livetv cases; drop it with the Go removal.
- **Open PRs:** WittyModule#41 (module SDK); WittyMediaServer#1097 (draft); WittyMediaServer#1100 (web renderer, draft).
- **#1100:** conflicting with `testing`, and its session stopped at the usage limit. Still to do: the review fixes, pinning the wasm frame to the current rev, and loading `Inter.woff2` from the assets crate's path. Then I recheck the 23 frames in a browser and confirm to the coordinator.
- **Known failures, not mine (module-sdk's sockets merge, Windows only):** clippy on `witty-host/src/native.rs:25`, plus the socket tests `a_socket_that_goes_quiet_is_closed` and `sockets_close_when_the_module_stops_and_hold_off_an_idle_stop`.
- **Checks:** run them on `ssh windows-pc` in `D:\WittyDev\Github\sdui-sdk-checks`, whose rustc is 1.100. Mac builds stall.

## In short

- One Rust library, `witty-screens`, holds the schema, the catalogue, the checks, the page renderer and
  **the layout engine**. The native app paints what it lays out, so no platform can drift.
- Everything else is made from it: JSON Schemas, TypeScript types, the reference, the picture of every
  device in the editor.
- Tools are part of `witty`: `witty screens check | lint | edit | draw | test | gen | docs`. The editor
  also opens from WittyStudio. There is no separate program.
- There is one version, **SDUI 9**. Older documents are refused.

## Decisions

1. **An app draws exactly one version** (owner, 2026-12-15). When an app and its server differ, the app shows
   "update the app" or "update the server". Servers never render an older version.
2. **The name WittyScreens is waiting for the owner.** It appears in crate names, the command and the docs.

## What was wrong

### Schema and versions

- The library existed twice, in the server and in WittyModule, and the copies had drifted. A third
  copy of the checks was written by hand in TypeScript.
- The old schema accepted almost anything: a component's name could be any text and its properties
  any object. 22 of 35 components sent properties that were never declared: 4,043 uses in 4,547 nodes
  of the golden cases. 42 declared properties never appeared.
- There were three version numbers and a format number, and nothing compared them between app and
  server. The catalogue header only changed a cache key. The web app checked one number, the docs named
  another.
- The web app's types were written by hand and their comments were out of date.

### Renderers

- Three renderers each did their own layout, so each had its own errors. Android ignored the catalogue's
  revision, dropped things from its remote-control plan, and failed a whole page over one bad node.
  Apple dropped the same node silently, sent numbers and yes/no values as text, and had no QR code or
  form. Questions before an action were asked in different ways.
- Apple's conformance tests were silently skipped in CI. Nothing compared pictures on any platform.
- Only the browser drew modules' own views.

### Accessibility and language

- Every CrossBar (3 of 3) and every set of tabs (9 of 9) in the cases had no name to announce, nor did
  4 lists and 3 shelves.
- The catalogue gave 13 components no colour for being focused, pointed at or pressed.
- Text is sent in English and translated by the web app, in 26 languages. The native apps showed English.
- The tool that collects text to translate reads Go source. In its place, `witty screens gen` now writes every text to `schemas/sdui/9/text.json`.

### Modules

- The server's code names modules: 15 WittyPlay commands, theme scopes in the presets, TV levels, limits,
  menu folding and data sources. A module now brings its own. **Moving them is the module work's.** The 15
  commands are still in the SDUI 9 catalogue until WittyPlay ships its own file.
- A module couldn't ask for its page to be refreshed.

### Found while building

- Updating a page in place lost a node that had moved to another part of the page. Fixed, and tested
  for every pair of small trees.
- The schema refused a module's own command on a button. Fixed.

## The design

```
page (JSON, by hand or in the editor)
  └─ render ──► document (for one person on one device)        server
                  └─ Stage ──► scene (boxes, text, pictures,   app, editor, tests
                                focus, accessibility tree)
                                  └─ paint                     app
```

| Part | Where | What it does |
|---|---|---|
| `witty-screens` | `crates/` | Types, catalogue, validation, rendering, updates, layout. No input or output, so it builds for every platform |
| `witty-screens-kit` | `crates/` | Linter, generator, conformance, editor, commands |
| Catalogue | `schemas/sdui/9/catalogue/` | 35 components, 53 data sources, 43 commands, 17 card styles, 14 looks, as data |
| Golden cases | `schemas/sdui/9/cases/` | 133 pages with everything needed to draw them, and what must come out |
| Reference, schemas, types | generated | CI fails when one is out of date |

**The scene.** The app gives the window's size, a way to measure text, and where things are scrolled to.
It gets back positioned pieces with their colours worked out, where each remote press leads, what a
screen reader says, and which pictures to fetch at what size. Moving focus needs no new scene. Only what
is near the window is in it.

**The browser** lays out with CSS and stays TypeScript. It is held to the same cases by writing down the
layout it made, which `witty screens test --layouts` compares. **The web app doesn't do this yet.**

**Problems** have a code, a line and a fix, in the format the whole SDK uses. `SD1` is a file a server
refuses, `SD2` accessibility, `SD3` televisions, `SD4` data and weight, `SD5` conformance.

**The linter** draws each page on four devices with full, missing and failing data. It finds pages a
remote can't enter, parts it can't reach, unnamed lists, weak contrast, sections never shown, and pages
too heavy for a small computer. Its first run on our own built-in pages found several, now fixed.

**Conformance** compares the document, the layout without pixels, and a digest of the positioned scene.
There are no pixel comparisons: fonts differ between machines. When the client's painter exists, it
should add them with one bundled font.

## Compared with others

| System | What it does | What we took, or do differently |
|---|---|---|
| [Airbnb, Ghost Platform](https://www.infoq.com/news/2021/07/airbnb-server-driven-ui) | One schema for web, iOS and Android; sections, and layouts by form factor; native renderers for each | The same split of contents and layout. We share the layout code as well as the schema |
| [Shopify, Shop app](https://shopify.engineering/server-driven-ui-in-shop-app) | Sections with a Grid or Shelf layout; a client that doesn't know a layout uses the section's default | We refuse a version we can't draw, so nobody sees half a page |
| [Yelp, CHAOS](https://engineeringblog.yelp.com/2026/04/keeping-server-driven-ui-consistent-across-platforms.html) | One definition generates Kotlin, Swift, Python and TypeScript; a version for each component, with backports for old clients | Also one source and generated types. We have one version for everything and no backports |
| [Adaptive Cards](https://learn.microsoft.com/en-us/adaptive-cards/rendering-cards/implement-a-renderer) | A published schema; unknown elements are dropped with a warning; a newer card shows its fallback text | Also a published schema. Dropping things silently is what hurt us on Apple, so we don't |
| [Nubank, Catalyst](https://www.infoq.com/presentations/mobile-server-driven-ui-scale) | A whole language sent as JSON; whole screens cached; updates of only what changed were planned | Ours is a fixed catalogue, not a language. Updates of only what changed are built |
| [Uber](https://www.infoq.com/presentations/sduie) | Reports that a very flexible action system cost more than it gave, and that buttons were left without actions | A closed list of actions. The checker refuses a button that does nothing |
| [Lyft](https://android-developers.googleblog.com/2022/10/lyft-reduced-their-code-for-ui-components-using-jetpack-compose.html) | Its server-driven UI team adopted Jetpack Compose | We found no public description of how it handles versions |
| [DoorDash](https://careersatdoordash.com/?p=5364) | Wrote about redoing an earlier attempt | The article couldn't be opened, so nothing here relies on it |
| [Compose previews](https://developer.android.com/studio/preview/compose-screenshot-testing) and [Xcode previews](https://developer.apple.com/documentation/xcode/previewing-your-apps-interface-in-xcode) | Several devices, text sizes and themes at once; Compose turns previews into picture tests | The editor shows four devices at once, with large text, right to left, and missing or failing data. One set of cases serves both previews and tests |

The Airbnb row is from InfoQ's summary: Airbnb's own article couldn't be opened.

What we have that these descriptions don't mention: shared layout code, remote-control focus as part of
the contract, and a weight limit for pages.

## Small computers

Measured in a release build on the Mac, while it was busy with other builds. Each is the most expensive of
the 133 cases. CI fails when one goes over its budget.

| What | Measured | Budget |
|---|---|---|
| Largest document | 30.7 KB | 40 KB |
| Memory a document holds | 254 KB | 328 KB |
| Render a page: time | 0.84 ms | 1.2 ms |
| Render a page: memory allocated | 605 KB | 786 KB |
| Read a document | 0.32 ms | 0.5 ms |
| Lay out a page and its first screen: time | 0.14 ms | 0.3 ms |
| Lay out a page and its first screen: memory allocated | 417 KB | 524 KB |
| Scroll a whole screen further: time | 0.22 ms | 0.4 ms |
| Scroll a whole screen further: memory allocated | 153 KB | 197 KB |
| The catalogue, once | 1.9 MB | 2.4 MB |

If a small computer is 20 times slower, scrolling takes about 4.4 ms of the 16.7 ms a frame has. **The 20 is
an assumption. Nothing has been measured on a real small computer.** Painting isn't included.

- Only what is near the window is laid out and kept, so cost doesn't grow with a library's size.
- Long rows and grids come in pages. Updates send only what changed.
- `wanted` names each picture at the size it is drawn.
- The linter warns about a page over 64 KB, 600 nodes, 64 MB of decoded pictures on one screen, 8 sections
  that load at once, or a refresh more often than every 15 seconds.

## Changes to how screens look or behave

For the Rust client session to agree. Each applies on every platform.

| Change | Why |
|---|---|
| Focused, pointed-at and pressed colours for 13 components that had none | You couldn't see where you were |
| A list or grid without a title is announced by its page's name, and so are tabs | Screen readers said nothing |
| QR codes and forms are described as what they are | They were announced as plain groups |
| Music, photos, books and games pages say how to begin when they are empty | They were blank |
| Studio, network and category pages have one grid of everything, in place of one for films and one for shows | The second grid came after an endless one, so it was hard to reach |
| A page can have 40 sections on every device; a television had 12 | The last rows of a big home page were left out without a word |
| The menu drawer of a film or show library has no "Collections" entry | It opened the same page as "All" |
| Layout makes room for larger text, and mirrors for right-to-left | So text isn't cut off, and every language reads the right way |
| A computer's pages have 24-point side margins, not 16 | 16 looked cramped on a wide window |
| Focus goes back to the card it was last on when it comes into a row again; going up to the first row scrolls the page to the very top | Each app did this its own way, or not at all, and a hero's title was cut off |
| Up and down pick the card nearest by its middle | So moving focus is the same in a language read from the right |
| Every app draws the same 52 icons, from `catalogue/icons.json`; heart, shuffle, clock, history, calendar, kids, grid, warning and share have their own shapes | Each app had its own icons, and the web app drew several of these with one shape |
| A profile's choice of grid or list, and of episode cards or a list, is kept with the page on the server | It was kept on each device and drawn by each app, so it didn't follow the profile and looked different everywhere |

The server's name keeps its custom colour: it belongs to the app's frame, which this doesn't draw.

## Layout parity with 0.9

Owner's rule for 0.10.0-alpha: nothing the 0.9 UI can do may be missing; looks may change. The
`docs/plans/PARITY.md` inventory (Rust server session) should take this section in.

**Everything the Go server's screens could express is in WittyScreens.** Checked mechanically, entry by entry,
against the Go catalogue: all 35 components with every property and value, 17 card styles, 53 sources, 43
commands, 12 page kinds, 31 presets, 14 looks with every menu style, the frame's regions, TV levels, TV
themes, the remote, music, the settings menu, 7 device profiles, every limit, and all 133 conformance cases.

**What the apps kept for themselves.** I swept the web app and the native apps (WittyMediaClient 0.8) for
layout and view choices that don't come from the server. Each now has a home, decided as follows (the owner
asked for decisions without waiting):

| Option (where it was) | Decision | State |
|---|---|---|
| Grid or list of a library (every app, per device) | Kept with the page's personal changes, drawn by the shared layout | Done |
| Episodes as cards or a list (web per show, owner's default) | Kept with the page; the owner's default is the SeasonList's `style` on the show page | Done. The Rust server must carry the owner's `episodeView` default into the stock show page |
| Page order, hidden, pinned, spacing per page, card size, first tab | Already the page's personal changes | Done |
| Look, theme, personal colours, where the frame's parts go, key legend shown | Already looks, theme scopes and region placements | Done |
| Menu entries hidden and in order | Already the menu's personal changes | Done |
| Web menu style (side, top, both), its groups and overflow, folded; the rail kept open (native) | The look and region placements say where the menu is. Groups and overflow become part of the menu's personal changes; folded and kept open are the device's, sent to the layout with the window | Done: `grouped` and `overflow` in the menu's personal changes. Folded and kept open are the device's |
| Spacing for every page at once (web, per device) | The profile's spacing, used by every page that has none of its own | Done: the profile's `density` |
| Libraries added to a television's top menu (TV apps only) | Part of the menu's personal changes, so the web app's TV mode has it too | Done: `top` |
| WittyTV guide: its shapes, row size, hours across, now line, progress, logos, art, preview, channels per page | The guide becomes a screen the shared layout draws from `tvThemes`; the choices stay on the account (`tvLook`). Today three apps draw every shape themselves | **Gap**, the biggest one; its own piece of work |
| Player: seek bar, chapter marks, hide-after, fit or fill, on-screen remote and its style, 3D, quality, streaming, skipping | The player isn't a page. Its settings get one shared definition in the crate, read by every app under the same keys | Done: `PlayerLook` in `settings.rs` and `settings.json`, with the web's key names |
| Music now playing: what fills the back, lyrics mode, visualizer, karaoke; mini player folded | As the player: the catalogue's music tables already say what exists; the settings get one shared definition | Done: `MusicLook` |
| WittyPlay shelf as cases, cartridges or spines (Apple only) | A card style a profile chooses for a games grid, so every app has it | Done: card styles `case`, `cart` and `spine`, chosen through `view` |
| Moving posters, moving backgrounds | Account settings every app reads; reduced motion always wins | Kept as it is |
| TV mode on a computer | The app asks for the tv device profile | Kept as it is |
| Home order and hidden in the account (older Android Home) | Replaced by the home page's personal changes | The Rust server must move this data across when it upgrades a server |

## What changed when everything became Rust

- The library, linter, generator and editor were first written in Go, and were rewritten in Rust. The Go
  version was the reference: the Rust one gives the same result for every case, apart from the changes
  above and how repeated IDs (`x~2`) and ETags are made.
- Swift, Kotlin and Go bindings were dropped. Rust and TypeScript remain.
- Three renderer contracts became one layout engine and one contract for the browser.
- The command is `witty screens`, not `witty sdui`.

## Not done

1. **Apps.** The Rust client draws with `witty-screens`. It switches to `witty-screens-text` once that uses the
   same parley as the client (after the toolchain moves to Rust 1.96). The web app's renderer is moving to the
   SDUI 9 types on `web-sdui-9`, and is checked against the golden cases.
2. **No real server serves it.** The Rust server plans to use the crate. What it must do is in WittyModule's
   `docs/screens/HOST.md`.
3. **The old Go** (`sdui/`, `kit/sdui`, `docs/sdui`) is still in WittyModule, because Go that the module SDK
   session is replacing imports it. It goes in the same change as the rest. The first Go draft of this SDK is gone.
4. Translating on the native apps. The texts are collected now, but text that the layout puts together, such as
   "Disc 2", is in English. Recommended: the server translates while it renders, so that no app has to.
5. Done: `witty-screens-text` lays out text once, for measuring and for painting. The editor and
   `witty screens draw` use it. A `text` feature, on by default, lets a module's CI build without it.
6. Measurements on a real small computer, and picture comparisons.
7. The WittyTV guide, the last layout gap in "Layout parity with 0.9" (proposed as its own session). Three
   0.9 web hooks for modules are being added to the screens file: full-screen pages (`frame`), folding a
   library kind into a module's menu entry (`folds`), and a module's card style for its library kind
   (`cardStyles`).

## Windows handoff

**State, 2026-12-16:** everything is pushed. Nothing needed is only on the Mac.

| Repository | Branch | What |
|---|---|---|
| WittyModule | `sdk/sdui-0.10` | The SDK. It includes `sdk/witty-0.10`, the module SDK session's branch |
| WittyMediaServer | `sdui-sdk-0.10` | This document |

Agreements with the other sessions are in WittyModule, `docs/screens/notes/module-sdk-sdui-boundary.md`. Where it
says `witty-sdui`, read `witty-screens`.

```powershell
winget install Git.Git GitHub.cli Rustlang.Rustup
winget install Microsoft.VisualStudio.2022.BuildTools --override "--add Microsoft.VisualStudio.Workload.VCTools --includeRecommended --passive"
git config --global core.longpaths true
gh repo clone wittywilla/WittyModule
cd WittyModule
git switch sdk/sdui-0.10
cargo test --workspace
cargo run --release -p witty-cli -- screens test
cargo run -p witty-cli -- new ..\tonight --template screens
cargo run -p witty-cli -- -C ..\tonight screens edit screens.json
```

Expect "133 of 133 cases pass". CI passes on Windows (x64 and ARM), macOS (Intel and Apple silicon) and Linux (x64
and ARM): `.github/workflows/sdk.yml`. The editor has only been used on a Mac.

Build output gets large. Set `CARGO_TARGET_DIR` to a folder on the large drive.

**Next step:** move the web app to SDUI 9, then delete the old Go together with the module SDK session.
