# Hosting a module's view

How an app (the web app first) runs a module's API 7 view, and which routes of the server it needs. The routes are in
[`api/client/views.yaml`](../../api/client/views.yaml), all `x-witty-status: planned` until core builds them. The view
side is WittyModule's `docs/VIEWS.md` and `schemas/7/view-bridge.json` (SDK 3c0665c96). This note is a proposal for
RS5f in [RUST-SERVER.md](RUST-SERVER.md).

## The shape

1. **Find the views.** `listViews` answers every view of the modules that are on: its display (`page` or `dialog`),
   what a dialog gives, its SDUI fallback and the frame features it asks for, and two lists: `players` (from
   `extends.players`: media kinds, and whether the app's own player can play the item) and `readers` (from
   `extends.readers`: formats). Play of an item whose kind a player claims opens that player's view as `player` with
   `{item}`; opening a book opens the reader that claims its format. The library form's Browse folders opens the dialog
   that gives `folders`. Nothing in `modules.yaml` or `screens.yaml` said any of this, so it is new.
2. **Open one.** `openView` answers an opening: `url`, a signed address to set as the frame's `src`; `id`, which every
   bridge route below `/openings/{id}` takes; `params` for hello (the server makes them for a reader or a player, since
   only it knows the book's format, start and key); `allow` for the frame's `allow` attribute; `api`; and `operations`,
   the module's routes this person may call.
3. **Run it.** `<iframe sandbox="allow-scripts" allow="…" src="…">`, and answer its bridge messages, below.

The opening is stateless: a signed value naming the sign-in session, the person, the module and its version, the
view and the item. The server keeps nothing for it and nothing needs cleaning up. Every route that takes it checks
that it was made for the caller's session and that the module is still on. It lasts 24 hours at most, and ends with
the sign-in.

## The frame's files and content rules

The frame has an opaque origin and no token, so its files are served by ticket, outside `/api/v2`
(`/api/views/{ticket}/…`). The ticket names the module, its version and the view (not the opening), so the same view
has the same address all day and the browser cache serves its files again. A cookie that comes with the request (the
frame's own load is same-site) is ignored: only the ticket counts, on every frame address.

Every answer of `/api/views/` carries `X-Content-Type-Options: nosniff`, `Content-Security-Policy: sandbox
allow-scripts` (so the file is sandboxed even when opened on its own) and the view's rules:

| Directive | Allows |
| --- | --- |
| `default-src` | `'none'` |
| `script-src` | the view's own files (`/api/views/{ticket}/`), `/api/kit/` |
| `style-src` | own files, `'unsafe-inline'` (a reader's chapter keeps its styles inline in a shadow root) |
| `font-src` | own files, `data:` |
| `img-src` | own files, `/api/items/`, `/api/view-media/`, `blob:`, `data:`; a reader adds `/api/reader/`; `views.<name>.images` origins |
| `media-src` | own files, `/api/items/`, `/api/view-media/`, `blob:` |
| `connect-src` | `ws(s)://<host>/api/view-sockets/`; a reader adds `/api/reader/` |
| `worker-src` | own files, `blob:` (pdf.js) |
| `frame-src`, `object-src`, `form-action`, `base-uri` | `'none'` |
| `frame-ancestors` | `'self'` |

The prefixes are written before the view loads, so a prefix is the finest a rule can be; the ticket in each address
is what makes it one picture, stream, socket or page. `/api/kit/`, `/api/items/{id}/image` and `/api/reader/` are
the addresses the SDK names. `/api/view-media/` and `/api/view-sockets/` are ours to choose.

## Each bridge method

| Method | Who answers | How |
| --- | --- | --- |
| `hello` | app | `api`, `module`, `view`, `params` from the opening; `person`, `device`, `platform`, `theme` and `locale` are the app's own |
| `call` | server, existing | The module proxy, `/api/v2/modules/{moduleId}{path}` (modules.yaml), with the method and path from `operations`. The app sends JSON, or the bytes for a `bytesBody` route, and answers JSON or an `ArrayBuffer` by the answer's content type (`image/*`, `audio/*`, `video/*`, `application/octet-stream`). An error is the Problem as it came |
| `socket` | server | `openViewSocket`: `{url}` good 60 s to connect; WM2009, WM5007, WM5008, WM5009 as the SDK says |
| `media` | server | `getViewMedia`: `{url}` about 10 minutes, Range passed through |
| `image` | server | `getViewImage`: `{url}` at most 10 minutes, kinds poster, backdrop, logo, thumbnail, motion (WM4008), width at most 4096 |
| `play` | app, and server for a player's stream | `{item}` opens the app's player (`startPlayback`); `{stream}` plays the address in it. In a view opened as `player` whose entry names a `stream` route, `startPlayerStream` gives the address, which lasts while used so playback goes on after the view closes |
| `settings.get`, `.save` | server | `getMyModuleSettings`, `saveMyModuleSettings` (person-scoped, also for the app's own settings page of the module). At `/me/module-settings/`, not below `/modules/{id}/`, which is the module's own routes |
| `on('settings')` | app | sent after a save, and when the event stream says the person's module settings changed (open question 1) |
| `storage.*` | app | Kept on the device: VIEWS.md scopes it to the device, the person, the module and the view, says it isn't synchronised and may go with the app's data. A route would make the server keep what the SDK says it doesn't. The web app keeps it in `localStorage`, keyed by server, person, module and view, and counts the 64 KB itself (WM4021) |
| `save` | app | Downloads the file under its name (a `blob:` link in the app's own document), or the platform's save sheet. No route: the bytes are already in the app |
| `navigate` | app | `{view}` opens another view of the same module (`openView` again); `{page}` goes to the SDUI page |
| `cast` | app, later | Answers `{cancelled: true}` until remote control is in the contract |
| `notify`, `resize`, `close`, `theme` | app | `close(result)` of a dialog goes to whoever opened it; for `folders` the app checks the shape, and the library form's save checks the paths again |
| `on('back')`, `on('control')` | app | The app asks and waits up to a second |
| `pickImage` | app, later | Answers `null` (cancelled) until the server has logos to search and upload (LAY-046); then it needs a search of logos and an upload, which belong with that work |
| `reader.info`, `.page`, `.file`, `.chapter`, `.search`, `.annotations.*`, `.progress`, `.settings.*` | server | The reader routes below `/openings/{id}/reader`, 403 WM4015 for a view not opened as reader. `.annotations.update`/`.remove` and `.progress`, `.settings.save` answer 204, which the app turns into `{}` |
| `reader.report` | server, existing | `reportClientErrors` with `kind: reader` and the module and view in `page` |
| `reader.define` | app, later | Answers WM4017: the server has no dictionary |

## Light

Nothing polls. The catalogue is read once and again on an event. Addresses are made when the view asks; a running-out
address is asked again by the view when its element fails, as the SDK says. An open socket or stream keeps the
module's process awake; nothing else does.

## What the contract can't say

- **The signed frame addresses** are not operations: the frame loads them, not the app. They're described in the
  header of `views.yaml`, as `modules.yaml` describes the module proxy.
- **Size in bytes** (params 16 KB, settings 64 KB, reader settings 16 KB, ink 256 KB) can only be a description and
  `x-witty-max-body`; the server checks the written-out size.
- **Path and query maps** of `ViewRouteRequest` are plain objects; the server checks them against the module's routes
  document.
- **Times:** the bridge gives an annotation's `created` in milliseconds; the contract's rule is RFC 3339, so the app
  converts.

## Open questions for core

1. **Events.** `EventKind` has nothing for modules. Proposed: `modules` (a module turned on or off, installed or
   removed: read `listViews` again) and `moduleSettings` with the module as `id`, to this person only (feeds
   `on('settings')`).
2. **`hello.person.id` is an integer** in the bridge schema, and our ids are strings. Change the SDK to a string, or
   have the server give the view a number?
3. **Where frame addresses live.** Follow the SDK's `/api/kit/`, `/api/items/{id}/image` and `/api/reader/` as
   written, or move all of them under one prefix (`/api/frame/…`) and change VIEWS.md to match?
4. **Which player or reader wins** when two claim a kind or format: the order of `listViews`, chosen by an
   administrator, or the most recently turned on?
5. **How a page places a view.** SDUI's `NativeView` is for the app's own views. Placing a module's view in a page
   (with `params`) needs a WittyScreens component; until then views open from actions, players, readers, the folders
   dialog and `navigate`.
6. **Who may open which view.** Today any signed-in person may open any view of a module that is on, and the module's
   routes say what they may do. Should a view, like a menu entry, be able to say `admin`?
