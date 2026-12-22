# Hosting a module's view

How an app (the web app first) runs a module's API 7 view, and which routes of the server it uses. The routes are in
[`api/client/modules.yaml`](../../api/client/modules.yaml), and are built (`crates/wms-modules/src/views.rs`,
`crates/wms-http/src/api/views.rs`), but for the address of an item's picture, which waits for the item pictures. The view side is WittyModule's `docs/VIEWS.md` and `schemas/7/view-bridge.json` (SDK 3c0665c96). This is
RS5f in [RUST-SERVER.md](RUST-SERVER.md), in the shape core chose.

## The shape

1. **Find the views.** `listViews` (any signed-in person; `listModules` is for administrators) answers, for each
   module that is on and has views: its views (display `page` or `dialog`, what a dialog gives, the SDUI fallback, the
   frame features), its `players` (`extends.players`: media kinds, and the stream operation if it has one), its
   `readers` (`extends.readers`: formats), the bridge version for hello, and the routes this account may call. Play of
   an item whose kind a player claims opens that view with `{item}`; the library form's Browse folders opens the
   dialog that gives `folders`. Nothing in `modules.yaml` said any of this before.
2. **Load it.** `<iframe sandbox="allow-scripts" allow="…" src="…">`, with the address `signViewAddress` gives for `files`:
   `/api/v2/modules/{id}/views/{view}/{signature}/`. The files
   come from the module's package, same origin, under a signed `files` address (decided 5, below); they're package content, not
   secrets. Each answer carries the view's content rules and `Content-Security-Policy: sandbox allow-scripts`, so a
   file opened directly gets an opaque origin too. The route is a path of any depth, so like the module proxy it is
   in the header of `modules.yaml`, not an operation.
3. **Answer the bridge** with the app's own session, below.

### The view's content rules

| Directive | Allows |
| --- | --- |
| `default-src` | `'none'` |
| `script-src` | the view's files, `/api/kit/` (`hls.js`), `'wasm-unsafe-eval'` |
| `style-src` | the view's files, `'unsafe-inline'` |
| `font-src` | the view's files, `data:` |
| `img-src` | the view's files, `/api/v2/modules/{id}/` (signed media), the signed image prefix, `blob:`, `data:`, and `views.<name>.images` origins |
| `media-src` | the view's files, `/api/v2/modules/{id}/`, the signed image prefix (motion clips), `blob:` |
| `connect-src` | the view's files (a WebAssembly file, a list), `ws(s)://<host>/api/v2/modules/{id}/` (signed sockets) |
| `worker-src` | the view's files, `blob:` |
| `frame-src`, `object-src`, `form-action`, `base-uri` | `'none'` |
| `frame-ancestors` | `'self'` |

The view's files are the ones under its signed address. A prefix is the finest a rule can be; the signature in each address is what makes it one route or one picture. The
signed image address is the server's to choose (not yet in the contract: items have no picture route), and the rules
name its prefix.

## Each bridge method

| Method | Who answers | How |
| --- | --- | --- |
| `hello` | app | `api` and `module` from `listViews`; `view`, `params` from what opened it; `person`, `device`, `platform`, `theme`, `locale` are the app's own |
| `call` | server, the existing proxy | `/api/v2/modules/{id}{path}` with the method and path from `operations`, made by the app with its session. JSON, or bytes for a `bytesBody` route; the answer is JSON or an `ArrayBuffer` by its content type. An error is the Problem as it came |
| `socket` | server | `signViewAddress {kind: socket, path}`; the app makes the address `ws(s):` |
| `media` | server | `signViewAddress {kind: media, path}`; Range passed through |
| `image` | server | `signViewAddress {kind: image, item, picture, width}`; WM4008 for motion with no clip |
| `storage.get`, `.set`, `.remove`, `.keys` | server | `getModuleStorage`, `putModuleStorage`, `removeModuleStorage`, `listModuleStorage`. The value is carried as JSON text (`{json}`), as the contract can type only objects |
| `settings.get`, `.save` | server | `getModuleSettings`, `saveModuleSettings` with `scope=person`; the answer's `values` is what the bridge gives |
| `on('settings')` | app | After a save, and when the event stream says the module's settings changed (decided 1) |
| `save` | app | A download, or the platform's save sheet. No route: the bytes are already in the app |
| `navigate` | app | `{view}` loads another view of the module; `{page}` goes to the SDUI page |
| `play` | app | `{item}` opens the app's player (`startPlayback`); `{stream}` plays the address. A player's `stream` operation: later |
| `cast` | app, later | `{cancelled: true}` until remote control is in the contract |
| `notify`, `resize`, `close`, `theme` | app | `close(result)` of a dialog goes to whoever opened it; for `folders` the app checks the shape, and the library form checks the paths again when it saves |
| `on('back')`, `on('control')` | app | Asked, with up to a second for the answer |
| `pickImage` | app, later | `null` (cancelled) until there are logos to search and upload (LAY-046) |
| `reader.*` | app | `info`, `search` and `progress` use the person's session; `page`, `chapter` and `file` are signed addresses. Any other view answers WM4015 |

## Where this differs from the SDK

For the SDK session, so VIEWS.md and the bridge schema can follow:

- **Storage is per person and module, on the server**, shared by the person's devices and the module's views: 64 KiB a value, 1 MiB for
  each module and person. The SDK says per device, person, module **and view**, 64 KB in all, not synchronised.
  Two views of one module now share keys, so a view should prefix its own. WM4021 now means the 1 MiB is full.
- **Signed addresses last up to an hour** (core's `sign_address`), with `expiresAt` in the answer. The SDK says 60
  seconds to connect a socket and about 10 minutes for media and pictures. A view that asks again when an element
  fails works with either.
- **Addresses:** socket and media are the module's own route under `/api/v2/modules/{id}/`, signed, not a separate
  prefix; the SDK's `/api/items/{id}/image` becomes the server's signed image address. Only `/api/kit/` stays as the
  SDK writes it.
- **Settings scope** is `person` everywhere (agreed with the module SDK).
- **`signViewAddress` takes a filled-in `path`**, not an operationId and maps: the app fills the route from
  `operations`, as it does for `call`.

## Later questions

- **Readers, what is left.** The server's half is built: `GET /items/{id}/reader` with pages, chapter and search;
  `signViewAddress` kinds `page`, `chapter` and `file` (`/modules/{id}/views/~book/{signed}`, ten minutes, access
  looked at again on use); that folder in `connect-src` for reader views. Left:
  1. `getItem`, `getProgress` and `saveProgress` are not on this line of the server (they come with `lib/routes`), and
     the app uses them to open a book and to keep the place.
  2. Check that the server's page for a book or comic offers Read as a `play` action: that is what opens the reader.
  3. A browser check with the real reader modules.
- **Joining `lib/routes`.** The reader calls came from `reader-calls` without it. This line has no library routes, so:
  - access is `Library::item` (the person's limits), then `Library::file_paths`, added here for the book's files;
    use lib/routes' `media_files` in its place;
  - `Book` and `Comic` kinds, `ItemKind::readable`, and progress kept for them (from `reader-open`) were added to
    `wms-library`; the scan that makes such items is lib/routes';
  - `api/items.rs` holds only the four reader handlers, and `App::library` exists only for them: keep lib/routes'.
- **A player's stream**: an address the app's own player can play an item from after the view closes, lasting while
  it is used, as a playback's does.
- **Opening a reader**: the app makes the params from the item and `GET /items/{id}/reader`: `key` is the item's id,
  `start` its saved `positionMs` / 1000. The server doesn't say a comic's reading direction, so `reading` is left out.
- **pickImage** and **cast**, with logos and remote control.

## Decided with core and the module SDK

1. **Events.** `EventKind` gains `module` (installed, removed, turned on or off, updated: read `listViews` again)
   and `moduleSettings` (with `scope`; a view hears its person's own as `on('settings')`), with the module as `id`.
2. **Reserved names under the proxy.** `witty check` already refuses module routes under `views/`, `storage/`,
   `files/` and `settings/` (WM1032).
3. **`hello.person.id`** is a string; the module SDK changes the bridge schema.
4. **Which player or reader wins:** the first in `listViews`, which is install order for now.
5. **The view's files need the person's session.** The frame can't carry one: its requests come from an opaque
   origin, so the `SameSite=Strict` session cookie doesn't go with them, and it has no token. So the app asks
   `signViewAddress` for kind `files` and sets the frame's `src` to that signed prefix (bound to the person, module and
   view, at most an hour); the view's own scripts and styles load under it, and its CSP names it. A frame left open
   longer is opened again with a new address.
6. **Storage** is per person and module; **the settings scope** is `person`; **a socket address** lasts 60 s and is
   good for one connection; media, image and files addresses up to an hour.
