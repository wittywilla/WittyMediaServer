# Hosting a module's view

How an app (the web app first) runs a module's API 7 view, and which routes of the server it uses. The routes are in
[`api/client/modules.yaml`](../../api/client/modules.yaml); the new ones are `x-witty-status: planned` until core
builds them. The view side is WittyModule's `docs/VIEWS.md` and `schemas/7/view-bridge.json` (SDK 3c0665c96). This is
RS5f in [RUST-SERVER.md](RUST-SERVER.md), in the shape core chose.

## The shape

1. **Find the views.** `listViews` (any signed-in person; `listModules` is for administrators) answers, for each
   module that is on and has views: its views (display `page` or `dialog`, what a dialog gives, the SDUI fallback, the
   frame features), its `players` (`extends.players`: media kinds, and the stream operation if it has one), its
   `readers` (`extends.readers`: formats), the bridge version for hello, and the routes this account may call. Play of
   an item whose kind a player claims opens that view with `{item}`; the library form's Browse folders opens the
   dialog that gives `folders`. Nothing in `modules.yaml` said any of this before.
2. **Load it.** `<iframe sandbox="allow-scripts" allow="…" src="/api/v2/modules/{id}/views/{view}/">`. The files
   come from the module's package, same origin, for anyone (the frame has no session); they're package content, not
   secrets. Each answer carries the view's content rules and `Content-Security-Policy: sandbox allow-scripts`, so a
   file opened directly gets an opaque origin too. The route is a path of any depth, so like the module proxy it is
   in the header of `modules.yaml`, not an operation.
3. **Answer the bridge** with the app's own session, below.

### The view's content rules

| Directive | Allows |
| --- | --- |
| `default-src` | `'none'` |
| `script-src` | `/api/v2/modules/{id}/views/{view}/`, `/api/kit/` |
| `style-src` | the view's files, `'unsafe-inline'` |
| `font-src` | the view's files, `data:` |
| `img-src` | the view's files, `/api/v2/modules/{id}/` (signed media), the signed image prefix, `blob:`, `data:`, and `views.<name>.images` origins |
| `media-src` | the view's files, `/api/v2/modules/{id}/`, the signed image prefix (motion clips), `blob:` |
| `connect-src` | `ws(s)://<host>/api/v2/modules/{id}/` (signed sockets) |
| `worker-src` | the view's files, `blob:` |
| `frame-src`, `object-src`, `form-action`, `base-uri` | `'none'` |
| `frame-ancestors` | `'self'` |

A prefix is the finest a rule can be; the signature in each address is what makes it one route or one picture. The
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
| `settings.get`, `.save` | server | `getModuleSettings`, `saveModuleSettings` with `scope=profile`; the answer's `values` is what the bridge gives |
| `on('settings')` | app | After a save, and when the event stream says the module's settings changed (open question 1) |
| `save` | app | A download, or the platform's save sheet. No route: the bytes are already in the app |
| `navigate` | app | `{view}` loads another view of the module; `{page}` goes to the SDUI page |
| `play` | app | `{item}` opens the app's player (`startPlayback`); `{stream}` plays the address. A player's `stream` operation: later |
| `cast` | app, later | `{cancelled: true}` until remote control is in the contract |
| `notify`, `resize`, `close`, `theme` | app | `close(result)` of a dialog goes to whoever opened it; for `folders` the app checks the shape, and the library form checks the paths again when it saves |
| `on('back')`, `on('control')` | app | Asked, with up to a second for the answer |
| `pickImage` | app, later | `null` (cancelled) until there are logos to search and upload (LAY-046) |
| `reader.*` | later | Core hasn't decided. Until then a reader view answers WM4015 to every reader call |

## Where this differs from the SDK

For the SDK session, so VIEWS.md and the bridge schema can follow:

- **Storage is per account and module, on the server**, shared by the account's devices: 64 KiB a value, 1 MiB for
  each module and account. The SDK says per device, person, module **and view**, 64 KB in all, not synchronised.
  Two views of one module now share keys, so a view should prefix its own. WM4021 now means the 1 MiB is full.
- **Signed addresses last up to an hour** (core's `sign_address`), with `expiresAt` in the answer. The SDK says 60
  seconds to connect a socket and about 10 minutes for media and pictures. A view that asks again when an element
  fails works with either.
- **Addresses:** socket and media are the module's own route under `/api/v2/modules/{id}/`, signed, not a separate
  prefix; the SDK's `/api/items/{id}/image` becomes the server's signed image address. Only `/api/kit/` stays as the
  SDK writes it.
- **Settings scope is called `profile`** here and `person` (`x-witty-scope: person`) in the SDK.
- **`signViewAddress` takes a filled-in `path`**, not an operationId and maps: the app fills the route from
  `operations`, as it does for `call`.

## Later questions

- **Readers**: the whole `reader.*` group (pages, file, chapters, search, annotations, progress, settings, define,
  report). Core hasn't decided where they go.
- **A player's stream**: an address the app's own player can play an item from after the view closes, lasting while
  it is used, as a playback's does.
- **Opening a view with server-made params**: a reader needs its book's format, start and key, which only the server
  knows. Without an opening, the app has to read them from the item.
- **pickImage** and **cast**, with logos and remote control.

## Open questions for core

1. **Events.** `EventKind` has nothing for modules. Proposed: `modules` (one turned on or off, installed or removed:
   read `listViews` again) and module settings changed, with the module as `id`.
2. **Reserved names under the proxy.** `views`, `settings` and `storage` under `/modules/{id}/` are now the server's,
   so a module's own route can't start with them. Should `witty check` refuse such routes?
3. **`hello.person.id`** is an integer in the bridge schema; our ids are strings.
4. **Which player or reader wins** when two claim the same kind or format: proposed, the order of `listViews`.
5. **The view's files are public.** Fine as package content, but anyone can read the files of a module that is on.
   The alternative is a signed address for the frame's `src`, which breaks the browser's cache per address.
