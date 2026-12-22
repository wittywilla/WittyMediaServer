# Design standards

The WittyMediaServer interface, in one place: what it's trying to be, the values it's built from,
every shared part and its states, the patterns for whole pages, how we write, and what makes it
work on a phone, a keyboard, a screen reader and a TV across the room.

These are rules, not suggestions, and a script holds us to the checkable ones: see
[Keeping to it](#keeping-to-it). See the parts working at `/design` when signed in as an
administrator.

**New here?** Read [Principles](#principles), then [Adding a page](#adding-a-page).

- [Principles](#principles)
- [Foundations](#foundations): [colour](#colour), [type](#type), [space](#space), [shape](#shape), [depth and layers](#depth-and-layers), [motion](#motion), [icons](#icons)
- [Components](#components)
- [Patterns](#patterns): [pages](#pages), [navigation](#navigation), [dialogs and sheets](#dialogs-and-sheets), [forms](#forms), [loading, empty and error](#loading-empty-and-error)
- [Writing](#writing)
- [Accessibility](#accessibility)
- [Remote and keyboard](#remote-and-keyboard)
- [Native apps and ten feet](#native-apps-and-ten-feet)
- [Keeping it fast](#keeping-it-fast)
- [Keeping to it](#keeping-to-it)
- [Adding a page](#adding-a-page)
- [Adding a step to first-time setup](#adding-a-step-to-first-time-setup)

## Principles

1. **The artwork is the loudest thing.** Everything around a poster stays quiet: surfaces are close
   in tone, labels sit on dark plates, and only one thing in a view is in the accent colour.
2. **The accent means "do this next".** Primary buttons, progress and focus use it. Something merely
   *selected* (a chip, a segment, a top-bar link) is inverted instead, in every theme.
3. **One of everything.** One type scale, one spacing grid, one button, one dialog. A new look for an
   old job needs a very good reason.
4. **Every input is a first-class input.** Mouse, touch, keyboard, remote, game controller and screen
   reader all get the whole app. Nothing depends on hover. Nothing is reachable by pointer alone.
5. **Modest hardware first.** If an effect costs a frame on a cheap TV, it doesn't ship, or it turns
   itself off there.
6. **People choose; the owner sets the default.** A person's own choice beats the owner's default,
   which beats ours. One clear step takes you back.

## Foundations

All values are CSS custom properties in `web/src/styles.css`. Use a token, not a number. If no token
fits, that's usually the design saying "don't". `scripts/design-tokens.py` writes them out as data for
the native apps.

### Colour

Themes set a few colours; everything else is worked out from them, so a theme can't forget a state.

| Surface | Use |
|---|---|
| `--bg` | the page |
| `--bg-2` | panels, dialogs, side menu: one step up |
| `--bg-3` | things inside those: fields, buttons, rows |
| `--bg-4` | hover on `--bg-3` |

| Text | Use |
|---|---|
| `--fg` | the content |
| `--fg-2` | supporting sentences |
| `--fg-3` | captions and labels (still 4.5:1) |
| `--accent-text` | links and the accent as words. Never `--accent`, which may be too dark to read |

| Other | Use |
|---|---|
| `--accent`, `--accent-2`, `--accent-fg` | the main action, its hover, and the words on it |
| `--danger`, `--ok`, `--warn` | status, and always with words or an icon as well |
| `--border`, `--border-strong`, `--control-line` | hairlines, emphasised lines, outlines of fields (3:1) |
| `--hover`, `--pressed` | states that work on any surface |
| `--accent-soft`, `--accent-line`, `--ok-soft`, `--warn-soft`, `--danger-soft` | tinted backgrounds |
| `--focus` | the focus ring: 4.5:1 on every surface |
| `--on-image`, `--scrim`, `--picture-bg` | words on artwork, the plate behind them, and what's behind a picture or video (these never change with the theme) |

The player is always dark, whatever the theme: `.player` sets its own colours.

### Type

Sizes are in `rem`, so they follow the reader's browser setting and grow for controllers. The font is
the system's own (`--font`): no download, sharp on every screen, and it has every alphabet a title
might use.

| Token | Size | For |
|---|---|---|
| `--text-2xs` | 11 | badges, uppercase labels |
| `--text-xs` | 12 | captions, card subtitles, hints |
| `--text-sm` | 13 | secondary text, small buttons, chips |
| `--text-md` | 14 | controls, card titles, dense text |
| `--text-base` | 15 | body |
| `--text-lg` | 17 | panel headings |
| `--text-xl` | 20 | section headings, dialog titles |
| `--text-2xl` to `--text-5xl` | 24, 30, 38, 48 | large artwork text |
| `--page-title` | 24 to 30 | the `h1` of a normal page |
| `--display` | 30 to 48 | a title over a backdrop |

Also `--leading-tight`, `--leading-snug`, `--leading-body`; `--tracking-display`, `--tracking-heading`,
`--tracking-label`; `--weight-heading`; `--font-mono`.

### Space

A 4px grid: `--sp-1` 4, `--sp-2` 8, `--sp-3` 12, `--sp-4` 16, `--sp-5` 20, `--sp-6` 24, `--sp-8` 32,
`--sp-10` 40, `--sp-12` 48, `--sp-16` 64.

| Token | For |
|---|---|
| `--gutter` | the page's side margin (16 to 40, by width) |
| `--section-gap` | between sections of a page |
| `--bar-space` | the room the top bar really takes (measured by TopBar.tsx, margins and a floating bar included): anything that starts or sticks below the bar uses this |
| `--topbar-h` | the bar's nominal height. Only the bar's own rules and TV mode (`tvmode.css`) use it; the design check fails it anywhere else |
| `--tabbar-h`, `--rail`, `--sidebar` | the frame's sizes, for anything placed against it |
| `--dock-space`, `--tabbar-space` | room to keep clear at the bottom. They're `0` unless the audio bar, mini player or phone bar is there |

Anything floating at the foot of the page: `bottom: calc(var(--sp-5) + var(--dock-space) + var(--tabbar-space))`.

### Shape

Radii follow the theme's `--radius` (10 by default), so `--radius: 0` makes the whole interface
square: `--r-xs` 4 (badges), `--r-sm` 6, `--r-md` 10 (buttons, fields, posters), `--r-lg` 14 (panels),
`--r-xl` 20 (dialogs), `--r-full` (pills).

### Depth and layers

Three shadows: `--e-1` resting artwork, `--e-2` a lifted card, `--e-3` anything over the page. Panels
on the page have a hairline, not a shadow.

One stacking order. Use these names, never a number above 9:

| Layer | Value | What |
|---|---|---|
| `--z-sticky` | 10 | sticky headers and save bars inside a page |
| `--z-tabbar` | 25 | the phone's bottom bar |
| `--z-dock` | 45 | audio bar, mini player |
| `--z-topbar` | 55 | the top bar, above the dock, so what opens from it is never behind |
| `--z-scrim`, `--z-drawer` | 56, 57 | the side drawer and the dim behind it |
| `--z-modal` | 60 | dialogs and sheets |
| `--z-fullscreen` | 70 | the full-screen music player |
| `--z-popover` | 80 | menus and popovers, which can open from any of these |
| `--z-toast` | 100 | toasts and tooltips |

Overlays render into `<body>` through a portal, so nothing around them can clip or cover them.

### Roles, elevation, density (Design 2)

[plans/DESIGN-2.md](plans/DESIGN-2.md) section 2 is the contract; `web/src/tokens.json` is the data, generated from
`web/src/styles.css` by `scripts/design-tokens.py`.

- **Type roles** (`--role-<name>-size|weight|leading|tracking`): `display`, `pageTitle`, `heading`, `title`, `body`,
  `caption`, `label`, at the 1x device. Apps read the role, not the numeric scale. Television sizes are `tv.type`.
- **Space steps** (`--space-none|xs|s|m|l|xl`): 0, 4, 8, 16, 24, 40, the SDUI spacing steps.
- **Elevation** (`--elev-0` to `--elev-3`, classes `.elev-0` to `.elev-3`): 0 is the page, 1 a panel (a hairline, no
  shadow), 2 a lifted card, 3 something over the page. Each names its fill (a surface token), its line and its shadow.
  Surfaces step by tone, never by shadow on the page.
- **Focus by input**: `focus.style` says what is drawn (`ring-lift` on media, `fill` on controls, `ring` on fields);
  `focus.input` has the pointer, keys (3 px, a keyboard in use) and tv values.
- **Breakpoints** (`--bp-compact|medium|expanded`): 600, 840 and 1200, as in SDUI.
- **Density** (`html[data-density=compact|spacious]`): `--density-space` and `--density-control` multiply spacing and
  control height. Chosen per profile per device; the default is comfortable (1 and 1).
- **Motion**: `--dur-focus` 120 ms, `--dur-screen` 240 ms, `--dur-hero` 600 ms, and `motion.reduced`, which names
  what becomes a cut (focus moves, screens, the hero), what turns off (lift, tilt, marquee) and what stays (press,
  progress).
- **Input and nav tables**: `input` (keyboard, game pad and remote actions to keys, from the plan's section 3) and `nav`
  (zones, the back ladder, the scoring weights `ui/spatial.ts` uses). `design-tokens.py` fails if `nav.weights` and
  `ui/spatial.ts` disagree, so the Swift and Kotlin ports cannot drift from the web.
- **The `tv` block** is in TV units (1 unit is 1 pt on Apple TV at 1920x1080 and 0.5 dp on Android TV at 960x540): safe
  area, gutter, top bar, rail, type, targets (66), focus (ring 4, gap 4, scale 1.06, lift 6), shelf spacing and peek,
  card sizes, the Dock. It is in `--tv-*` in the stylesheet, unitless.

### Experiences, finish and scenes (Design 2)

An app is drawn by **experience** (layout, shell, shape, finish, type set, density, motion: [SDUI.md](SDUI.md#experiences)) and **theme** (colour, finish recipes, scene: [THEMES.md](THEMES.md)), chosen separately. The finish is data, not per-look code: the theme's `finish` gives a glass recipe and a gloss recipe, the experience's `effects` say how much of each (none, subtle, full), and every renderer draws the same recipes on Button, Card, Tabs, Dock, the menus, Notice and dialogs; on modest hardware and with reduced transparency every level drops one step. The scene is the theme's background layers, drawn behind the page and under the menu; reduced to its first layer on modest hardware. Glass is gradients, a highlight edge and a soft shadow, never `backdrop-filter` on scrolling content. The type sets are system, humanist, rounded (Nunito), mono (a monospaced face) and serif (Source Serif 4); the three fonts are bundled by every client with their licences credited. The standing rule holds in every experience: the server's name is drawn from `brand` and never hard-coded.

### Motion

| Token | Time | For |
|---|---|---|
| `--dur-1` | 90ms | pressing |
| `--dur-2` | 150ms | hover and focus |
| `--dur-3` | 240ms | something appears |
| `--dur-4` | 420ms | a backdrop changes |

`--ease-out` for things arriving, `--ease-standard` for things that change in place. Things appear;
they don't bounce or fly. Animate `transform` and `opacity` only (colours on hover are fine), and never
`transition: all`.

`prefers-reduced-motion` turns transitions and animations off globally.

**Moving posters** (`ui/tilt.ts`): movie and show posters lean toward the pointer, up to `--tilt-max`
degrees at `--tilt-scale`, with a soft light that follows. A remote gets it as a settle from the
direction it moved. Square covers don't move. Each person can turn it off, and it stays off when the
device asks for reduced motion or less data, or has two cores or 2 GB or less.

### Icons

`web/src/icons.tsx`: a 24 grid, filled, in `currentColor`, sized by the context (16 in dense controls,
20 by default, 24 on the phone bar). Never a text character as an icon, which looks different on every
platform. An icon on its own needs a name: `IconButton`'s `label` is required for this reason. Icons
are decoration beside words, so they carry `aria-hidden`.

## Components

Import from `web/src/ui`. Each is on `/design`. Older pages may use the class directly: classes are part
of the theme contract (see [THEMES.md](THEMES.md)) and keep working.

Every interactive part has these states, which come free:

| State | Looks like |
|---|---|
| Hover | the surface shifts with `--bg-4` or `--hover`. Only in `@media (hover: hover)` if it moves or reveals anything |
| Pressed | `scale(.975)` on buttons |
| Focus | the ring in `--focus`, on `:focus-visible` |
| Disabled | `opacity: .45`, no hover, not reachable if the control itself is disabled |
| Selected | inverted (`--fg` on `--bg`) for small controls, `--accent-soft` for rows and tiles |
| Busy | `aria-busy`, with a spinner in place of the icon |

| Part | Use it for | Notes |
|---|---|---|
| `Button` | an action. `variant`: `primary` (one per view), `ghost`, `danger`. `size`: `sm`, `big`. `icon`, `busy` | Says what happens: "Remove profile", not "OK" |
| `LinkButton` | navigation that looks like a button | A real link: it opens in a new tab |
| `IconButton` | an action with just an icon. `label` required | The label is the screen reader's name and the tooltip |
| `Tooltip` | a short hint | Never holds anything you need: touch doesn't show it. Escape dismisses it |
| `Field` | a label, hint and error around one control | Wires up `id`, `aria-describedby` and `aria-invalid` for you |
| `Input`, `Textarea`, `Select` | text and lists | `Select` is the browser's own list, which every device shows well |
| `Switch` | on or off, taking effect at once | `label` or `labelledBy`. Use a checkbox in a form that has a Save button |
| `Segmented` | one of two to four short choices | A radio group: Tab is one stop, arrows move |
| `Tabs` | sections of a page | `to` makes each a link; otherwise `panelId` ties them to a panel |
| `Chips`, `Chip` | filters that can be on or off | `onRemove` adds a named remove button |
| `Dialog` | something that needs an answer or a focused job | See [dialogs](#dialogs-and-sheets) |
| `Sheet` | things beside the page | From the side on wide screens, from the bottom on phones |
| `ask()` | "are you sure?" | Replaces `confirm()`, which a remote can't always answer. `await ask({ title, body, confirm: 'Remove', danger: true })` |
| `Menu` | a short list of actions from a button | Arrows, Home, End, typing a letter, Enter, Escape or Back. Opens upward if it must |
| `toast()` | a short note that something happened | `tone`: `ok`, `warn`, `danger`. `action` adds one button. Pauses under the pointer or focus |
| `Card` | a surface holding related things | |
| `PosterCard` | a title with artwork | `shape`: `wide`, `square`. The `ItemCard` and `ShowCard` the libraries use render the same classes |
| `Shelf`, `CardRow` | a titled row of cards | The arrows are the mouse's extra way along; a remote moves card by card |
| `Skeleton`, `SkeletonGrid`, `PageSkeleton`, `Spinner` | loading | They wait a moment, so a fast load shows nothing. `PageSkeleton` is a whole page's shapes on a phone (`home`, `library`, `item`, `search`), and a spinner on a wider screen; `shapeFor(path)` picks one for an address |
| `RowSheet`, `Rows`, `SheetRow` | a phone's "⋯": a page's other actions, as a sheet of rows | Choosing a row closes it. Any `Button` or `LinkButton` put in `Rows` becomes a row, so a page can hand it the buttons it shows in a row on a wide screen |
| `EmptyState` | nothing here | Says why, and what to do |
| `LoadError` | it couldn't load | With a retry |
| `Notice` | something to know, in the page | `tone` as for toasts |
| `Progress`, `ProgressRing` | how far along | `label` required. No `value` means "working on it" |
| `DataTable` | sortable rows | Real table semantics, `aria-sort`, stacks into labelled rows on phones |

Also: `.pill` (rating and small labels), `.meta` (a line of facts, dots between them automatically),
`.badge` on artwork, `Placeholder` (art for something with no picture; on a phone, the title's own
colour by the avatar rule in `ui/avatarColor.ts`, with the title in white over its lower third), `BackLink`, `ScanButton`, and
in Settings `PageHead`, `Section`, `Row` and `SaveBar`.

## Patterns

### Pages

A page has one `h1`, which the announcer reads aloud on every page change: `.toolbar` with an `h1`, or
`PageHead` in Settings. One main action gets the `primary` button. A page over a backdrop is
`.detail-hero` + `.detail`; the top bar runs over it by itself.

### Centring

One rule for every page, here and in the apps (WittyMediaClient's docs/APP-DESIGN.md says the same, #609):

- **The page's column is centred in the window.** Nothing leaves an empty band on one side only. Settings centres its
  menu and page together, and the page alone on a phone, where the menu is a page of its own.
- **Headings, lead text, single buttons, notices and footers are centred**: a setup step's title and lead, Away from home,
  the general legal note at a page's foot.
- **A Settings page reads from one edge**: its title, lead and buttons (`PageHead`) start where its sections start, and
  so does what's in its cards (Connect a device on Remote access). Titles are in sentence case, as the menu is. Every
  Settings page's title starts at the same place, so moving between them nothing jumps (the page keeps the scroll
  bar's room whether it scrolls or not). A module's section is held to the same.
- **Every Settings page has the menu** (#763): beside it on a computer, a laptop and a tablet (wider than 760px), and on
  a phone the page alone with Back to the menu. A row whose page has an address elsewhere (Sign in a TV, Connect a
  device, Your year, Collections, a module's own page) opens inside Settings at `/settings/open/<its address>`
  (`pages/settings/open.ts`), with Settings' head in place of its own. A module's section that opens a screen of its
  own over the whole window (WittyPlay's console) is a Settings page saying so, with a button that opens it.
  `npm run test:layout` fails a page that doesn't.
- **A page inside the app reads from one edge too** (Help, Collections, a library, Games…): a spec page's head is
  centred only on a standalone page (`StandaloneCard`) or a page that is one centred card; otherwise it starts where its
  sections start.
- **Things side by side are centred as a group**: a code beside its QR code, a row of buttons (a spec page's dock), the
  words on a bar and their button (the bars under the top bar run the window's width, their contents in the middle).
- **Long reading text, lists and forms read from the start** inside the centred column, where centring would make them
  harder to read: settings sections and rows, the settings menu, a form's labels and fields. A narrow form is centred
  as a block in its card.
- **Two kinds of row keep their ends**: a setup step's foot (Back at the start, Continue at the end, like any step-by-step
  guide) and a settings row (what a setting is at the start, its control at the end).
- **Nothing is drawn under the top bar.** A page starts below it; a part that stays put while the page scrolls (a
  sticky column, the strip of links on a long Settings page, the settings menu) stays below it too, and a link to a
  section lands below the bar and the strip. Only a page over a backdrop runs its picture under the bar.
- TV mode follows the same rule at ten feet.

### Standalone pages

A page with no app around it: signing in, Who's watching, signing in with a phone, the two-step code, can't
reach the server, choosing a server in the apps, Away from home when signed out, the last-resort error page, and the
pages the apps' local connector answers a browser with. Every one is drawn the same way, with
`components/StandaloneCard.tsx` (and `pkg/wittyconnect/page.go` for the connector, which has no web client):

1. **One card, centred both ways**, in the setup wizard's look (design tokens only, so it follows the theme).
2. **The server's logo and name at the top**, small: the name its owner gave it in setup (`brandName` from
   `GET /api/status`). A page that knows no server yet shows the app's own.
3. **No scrolling** at 1280×720, 1366×768, 1440×900 and 1920×1080 at 100% zoom, at phone sizes (360×640,
   390×844) where it can, and in TV mode. Use the wide card (`wide`) for two columns (a QR code beside its code
   and PIN, a row of profiles), and let short screens take the card's tighter spacing. Scrolling is only a
   fallback for a very small or zoomed screen.
4. **One heading and one short sentence, no label said twice**, in plain words. A page drawn from a spec has its
   eyebrow hidden (the brand line stands for it). The first action is a full-width button; the others are text
   buttons inside the card (`.sa-text-btn`), never a bar of their own.

On an address only this device can use (127.0.0.1, localhost), leave out a QR code a phone would scan: lead with
the code. `npm run test:standalone` (in CI) loads each page at those sizes and checks the card is there and
centred, the logo and name show, and nothing scrolls at 720 pixels tall or more. A new standalone page goes in
its list (`scripts/test-standalone.mjs`, `PAGES`).

### Navigation

- **Wide screens**: a side menu, a top bar, or both, chosen per device under *Settings, Appearance*.
- **Top bar**: what doesn't fit goes under **More** by measuring, and the page you're on moves its name
  onto that button, so you can always see where you are. Someone can choose to scroll sideways instead.
- **Side menu**: folds to a rail of icons, or away, and remembers that on this device.
- **Arranging**: drag by the handle, use the arrow keys on it, or the Move buttons (what a remote has).
  Hide anything; group into Watch, Listen, Read and Play dropdowns. A new library joins at the end.
- **Whose arrangement**: a person's own, else the owner's (`Use for everyone`), else ours.
- **Phones**: a row of sections scrolling sideways at the top; a floating bar at the bottom with Home,
  TV, Search, the drawer and You. Over a picture the row has a soft scrim of the page's colour behind
  it (80% at the top, 70% behind the names, gone 32 below), not a halo round the words; once the page
  is scrolled under it, it gains the page's colour at 85% with a blur and a hairline. Below Home, a library or a
  tab's first page (an item, a show, an album, a settings page…) a round Back takes the row's place.
  You opens the You page (`/you`, `pages/YouPage.tsx`): the person and Switch profile, then grouped
  lists of everything about them, this device and, for an administrator, the server, each row
  leading to the page for it, then this server and Sign out. It's a phone's only: a wider screen has
  the account menu, and `/you` there goes to Profiles. A page's other actions go behind one "⋯"
  (`RowSheet`): an item's beside Play and Save, a library's beside Filters. Loading shapes
  (`PageSkeleton`) and placeholder art with the title on it are a phone's too. All of this is the
  same phone design as the WittyMediaClient apps (their `docs/APP-DESIGN.md`, One mobile design
  with the website, and You and settings); wider screens are as they were.
- **Inside the app**: WittyMediaClient draws its own strip, Back, activity button and floating bar
  round the server's pages, and sets `<html data-app="wittymediaclient">` before a page loads. At
  phone width the website's own top bar and floating bar then step aside, so there's one of each;
  the room at the foot (`--tabbar-space`) stays for the app's bar.
- **Activity**: `components/ActivitySlot.tsx`, left of the account menu, holds the activity button.

### Dialogs and sheets

A title that says what it's for. The safest answer comes first in the row of buttons. `alert` means it
needs an answer: it's read out at once, and a click outside doesn't dismiss it. A form fills the
dialog and ties its submit button to it with `form="id"`. Don't stack dialogs. Keep it to a dialog's
worth: a long job gets a page.

Focus moves in, Tab stays in, Escape or Back closes, and focus returns to what opened it. All of that
is `a11y.tsx`, for anything with `role=dialog`.

### Forms

A visible label on every field, above it. Hints say what makes a good answer before there's a wrong
one. Errors say what's wrong and how to fix it, beside the field. Settings that take effect at once use
`Switch` with no Save button; a group that's saved together uses `SaveBar`, which stays in view while
there's something to save.

### Loading, empty and error

Every page has all three.

- **Loading**: shapes where the content will be, after a short wait. Never a blank.
- **Empty**: says why it's empty, and offers the next step.
- **Error**: says what happened in plain words, with a way forward. Never a code alone.

## Writing

- **Plain and short.** "Remove profile", not "Delete user account entity". Say it as you would to a
  friend who isn't technical.
- **Say what will happen.** Buttons name their action. A question names the consequence: "Your files
  stay where they are."
- **Sentence case** for everything: buttons, headings, menus.
- **"You" and "your".** Not "the user".
- **No blame.** "That name is taken", not "Invalid input".
- **Punctuation**: curly quotes and apostrophes. An ellipsis in a label means more is coming
  ("Rename…"). No exclamation marks.
- **Names people choose are data**, shown exactly as written and always escaped.

## Accessibility

The bar is WCAG 2.2 AA, on every screen.

- **Contrast**: 4.5:1 for text on every surface, 3:1 for outlines. `scripts/theme-contrast.py` checks
  every built-in theme and fails CI; the theme maker can't produce one that falls short.
- **Keyboard**: everything works, in a logical order, with no traps. Escape closes what opened.
- **Focus**: always visible. `:focus-visible` gets a ring in `--focus`; cards ring the poster.
  `scroll-padding` keeps the focused thing clear of the bars.
- **Names**: real roles and labels. Icon buttons have names, fields have labels, images have `alt`
  (`alt=""` for decoration).
- **Live regions**: `announce()` for things that change without focus moving, and page changes are
  announced for you. Toasts are read out.
- **Targets**: 24px at least everywhere (2.5.8), 44px on touch, 48 at ten feet. A small mark gets an
  invisible bigger box around it.
- **Colour is never alone**: selected things change shape or fill, status has words.
- **Motion**: `prefers-reduced-motion` is respected everywhere. Nothing moves by itself without a way
  to stop it. `prefers-contrast: more` and `forced-colors` are handled.
- **Phones**: a 16px gutter, no sideways page scroll.

## Remote and keyboard

Arrow keys alone reach everything, with no extra code in most pages. The rule for which control is
next is in `web/src/ui/spatial.ts`, pure and tested, and the same rule should be ported to any client
without a platform focus engine. `web/src/tv.ts` applies it, and `web/src/a11y.tsx` handles Back and
focus restoration.

**The contract for a page:**

- Use real `a`, `button` and `input` elements. A click handler on a `div` can't be reached.
- Nothing is hover-only: what hover reveals also appears on `:focus-visible`, or isn't needed.
- `data-nav-group` on a set of controls that belong together makes coming back land where you left.
  Rows, the top bar, the side menu and the phone bars already are groups.
- `data-nav-row` on one line of things whose items differ in height or lift when focused, such as a games shelf:
  Up and Down always leave it, and Right past its end goes to the link in the `data-nav-head` beside it, as a
  `.hub-head` is for a row. It's a group too.
- `data-focus-key="..."` on a control with no `href` lets Back return to it.
- `data-tv-first` on a page's main action (Play on an item) is where focus lands when someone arrives with a
  remote. Without one, it's a primary button on screen, and otherwise the first control in the page, passing over text fields and the links in the headings of rows.
- If you handle arrows yourself, call `preventDefault`, and leave them alone at the ends, so a remote
  can move on. `Segmented`, `Tabs` and `Menu` show how.
- Text fields give up the arrows at the ends of the text. Selects open on OK. Sliders keep only the
  arrows along their length.

**How the next control is chosen** (`score` in `spatial.ts`, port this): only controls whose centre is
past the current one in that direction count. The distance along the direction counts in full; the
distance across it is penalised heavily, and more for left and right, so a far card on this row beats a
near one on the next. Lowest score wins. On entering a group, the last focused control in it wins if
it's also that way. From the link in a row's heading (`.hub-head` or `data-nav-head`), Down and Left go into that row first, as it may be
short or scrolled away and nowhere near straight ahead.

**Back**: `GoBack`, `BrowserBack`, keyCode 461 and 10009, and Backspace outside a text field, close the
top dialog or menu, or else go back a page. Going back returns focus to the control you left, per
history entry. A pointer has no such place to return to, so this is only for keyboard and remote use.
An app showing this page in a TV's web view reads what has its own Back from `<html data-own-back>`, a
selector the page sets, so the list has one home: `OWN_BACK` in `tv.ts`. An app can also set `<html data-app-back="/address">`: when
Back has nothing left to go back through, the page goes to that address, for the app to catch. It's how a controller's B leaves a web view.
`<html data-app-up="/address">` is the same for Up: when Up finds nothing above it on the page itself (not in a
dialog, a menu or the player), the page goes to that address. It's how a remote's Up leaves a web view for a bar the
app draws above it, as Android TV's Live TV tab does over the guide. Neither address is ever loaded: the app catches it.

`data-nav-skip` on a control: the arrows don't stop on it from outside. A programme grid has this on every cell but the
highlighted one, so it's one stop however many cells are drawn. Moving up or down the page never jumps over a `role=grid`.

From outside a scrolling list, only what can be seen in that list can be landed on. When the focused
control goes away, such as a button that removes its own row, the next arrow lands on what's closest
to where it was. A bar inside the player has to be added to `PLAYER_CONTROLS` in `tv.ts`, or a remote
can't reach it.

**Scope**: inside a dialog, menu or the full-screen player, arrows stay in it.

## Native apps and ten feet

The Apple TV and Android TV apps use this design. `python scripts/design-tokens.py` writes it out, and
`--check` (in CI) fails when the files are out of date. Don't edit them by hand.

| File | Holds |
|---|---|
| `web/src/tokens.json` | type (with roles), space (with named steps), shape, depth, elevation, layers, motion, control and card sizes, focus, density, breakpoints, input, nav, `tv` units, poster tilt, the ten-foot rules |
| `themes/<id>/theme.json` | `colors`: every colour of that theme as `#rrggbb` or `#rrggbbaa`; `radius`, `shape`, `type`, and `tv` (the ten-foot colours: `ringColor`, `heroScrim`, `tvText`) |

Sizes are CSS pixels at normal scale: use them as dp or pt. Times are milliseconds, tracking is in em,
and radii are multiples of the theme's `radius`.

| Here | Apple TV (SwiftUI) | Android TV (Compose for TV) |
|---|---|---|
| Spacing, type and radius tokens | a constants file generated from `tokens.json` | the same |
| `theme.json` `colors` | `Color` assets | `ColorScheme` |
| `Button` | `Button` with a custom `ButtonStyle` | `Button` |
| `PosterCard` and moving posters | `.buttonStyle(.card)`: the platform's own parallax is the same idea, so use it | `Card` with `CardDefaults.scale` |
| `Shelf`, `CardRow` | `ScrollView(.horizontal)` with `.focusSection()` | `TvLazyRow` |
| `data-nav-group` | `.focusSection()` | `focusRestorer()` |
| `spatial.ts` | the platform's focus engine: don't reimplement it | the same |
| `Dialog`, `ask()` | `.alert`, `.sheet` | `AlertDialog` |
| `Menu` | `Menu` | `DropdownMenu` |
| Side rail | `TabView(.sidebarAdaptable)` | `NavigationDrawer` |
| Back | the Menu button, `.onExitCommand` | `BackHandler` |

**The ten-foot rules**, on any client:

- **Everything can be reached and used with a D-pad.** No action needs a pointer.
- **Focus is always obvious**: a ring in `--tv-ring-color`, 4 TV units wide with a 4-unit gap, and a poster that grows by 6%: a ring concentric with the corner and a slightly larger poster. Exactly one thing has
  it, and moving it never scrolls it out of sight or clips it.
- **Large targets**: at least 48, spaced so focus moves predictably.
- **Readable from the sofa**: base text grows by a quarter, and no text below `--text-2xs` at that
  scale. Keep lines short.
- **Clear of the edge**: the side margin grows, because TVs can crop the picture.
- **Back always works**: every view has a way out with the Back button.

In the web app these apply through `html.using-controller` (a controller in use), `@media (pointer:
none)` (a device with no pointer) and `html.ten-foot` (TV mode, and couch mode).

**TV mode** (`html.tv-mode`: Appearance, the account menu, or `?tv=1`) goes further: the app as the Apple TV
and Android TV apps are, from WittyMediaClient's `docs/APP-DESIGN.md`, On a TV. Its own frame and screens are in
`web/src/tvmode/`, every size in TV units (`--tvu`, a point on a 1920×1080 TV), and with it off nothing of it
reaches the page. [plans/TV-MODE.md](plans/TV-MODE.md) is its contract. Two attributes are for it and work anywhere:
`data-nav-entry="selector"` on a group says where focus lands when it's entered from outside (the top bar: the
chosen tab), and `data-keep-focus` on a bar keeps the focus on it when one of its links changes the page.
`data-tv-options` marks a page's options, which a controller's Start opens in TV mode.

## Keeping it fast

- **No blur on anything that scrolls or covers video.** `backdrop-filter` and `filter: blur` repaint
  every frame. Use a solid or nearly solid colour. The one exception is a phone's top bar while the
  page is scrolled under it: 52 high, phones only, and solid with reduced transparency.
- **No per-card effects.** One listener and one element can serve a library of thousands, as moving
  posters do. A filter on each of 2,000 cards is a slideshow.
- **Long lists use `content-visibility`**: `.grid` and `.album-grid` already do.
- **Lazy images**: `loading="lazy"` on everything in a list.
- **Lazy pages**: routes load when they're opened.
- **Lists that can run to thousands are windowed**: `pages/games/VirtualGames.tsx` draws only the rows near the screen and asks for only the pages of results those rows need. The page itself still scrolls.
- **No React state for scrolling or dragging.**
- **No polling where an event will do.**
- **No new UI libraries.** Every icon is a path in `icons.tsx`.
- Watch the CSS and JS sizes in `npm run build`.

## Keeping to it

CI runs these, and fails on a problem. Run them from the repository root.

| Command | Checks |
|---|---|
| `python scripts/design-check.py` | raw colours, one-off font sizes and radii, z-index numbers, `transition: all`, blur, unnamed icon buttons, unlabelled fields, images without `alt`, click handlers on a `div`, `confirm()` |
| `python scripts/theme-contrast.py` | every built-in theme against [Accessibility](#accessibility) |
| `python scripts/design-tokens.py --check` | the data files match the CSS |
| `node --experimental-strip-types --test web/src/ui/*.test.mjs web/src/shell/*.test.mjs web/src/pages/setup/*.test.mjs` | the navigation rule, the menu's arithmetic, the theme maker's colours, and which steps first-time setup shows |

Older code that hasn't been moved over yet is listed file by file in
`scripts/design-check-baseline.json`. Counts may go down, never up, and a file that isn't listed must be
clean. After clearing some, `python scripts/design-check.py --update` lowers the baseline, and
`--list <file>` shows a file's problems. If something really must stay, say why on the line with
`design-ok`:

```css
mask-image: linear-gradient(#000 80%, transparent); /* design-ok: a mask only reads how solid it is */
```

A drawing of a real object, which keeps its own colours in every theme, says so once around the
whole drawing. Its colours and corners are then its own, and the other rules still apply. The DVD
remote, the disc going into its tray and the CD player are drawn this way:

```css
/* design-ok-begin: a drawn remote control */
.remote { background: linear-gradient(180deg, #2a2d35, #15171c); }
/* design-ok-end */
```

Anything else in such a file still uses the tokens: the video player sets its own dark ones on
`.player`, so its panels and buttons use `var(--bg-2)`, `var(--border)` and `var(--on-image)` rather
than colours of their own.

## Adding a page

1. **Start from the page's job.** What is the one main action? That gets the `primary` button.
2. **Use the frame.** Routes in `App.tsx` already get the side menu, top bar and gutter.
3. **Title it** with `.toolbar` and an `h1` (settings pages: `PageHead`; a library's page: `LibraryHeader`, which every library page has). Exactly one `h1`.
4. **Build from [shared parts](#components).** A grid of things:

   ```tsx
   export default function GamesPage() {
     const [games, setGames] = useState<Game[] | null>(null)
     useEffect(() => { api.get<Game[]>('/games').then(setGames).catch(() => setGames([])) }, [])
     return (
       <>
         <div className="toolbar"><h1>Games</h1><span className="count">{games?.length ?? ''}</span></div>
         {!games ? <SkeletonGrid />
           : games.length === 0 ? <EmptyState icon={<IconGame />} title="No games yet" text="Add a folder of games in Settings." />
           : <div className="grid">{games.map((g) => <PosterCard key={g.id} to={`/game/${g.id}`} title={g.title} art={g.poster} />)}</div>}
       </>
     )
   }
   ```

5. **Add CSS only for what's really new**, in a file of its own imported by the page, using tokens
   only. Name classes with a short prefix (`gm-row`).
6. **Do the three page states** (loading, empty, error).
7. **Name things**: icon buttons, fields, images.
8. **Keep logic out of components.** Fetching and shaping data goes in `api.ts` or the server, so the
   native apps get the same behaviour.
9. **Check it** at 390, 820, 1440 and 1920 wide, with the keyboard alone, and in a dark and a light theme.
   `npm run test:keys` in `web` walks every page with Tab and with the arrows on a test server, and
   names any control with no name, focus that doesn't show or can't get somewhere, and pages with no
   heading. `WMS_PAGES=/your/page` walks just yours. Its first lines say what it needs.

## Adding a step to first-time setup

A step belongs to whatever needs it. `web/src/pages/setup/plan.ts` lists them, and each is a file beside it.

1. **Add a line to `STEPS`:** its `id`, its `label`, what it `needs` (`'server'`, or the modules any one of which is enough), `later` (where in Settings the same choice is: a test checks that page exists and is called that), and `when` if it depends on anything else. A module's step is skipped when the module isn't there, so nothing else has to check.
2. **Write the step** from the parts in `setup/parts.tsx`: `StepHead`, `LaterNote`, `StepActions`, `ChoiceCards`, `TickRow`. These already work with a remote, a keyboard, touch and a screen reader. A checkbox for what's saved with the step, a switch for what takes effect at once.
3. **Read what's saved when it opens, and save when the choice is made.** Someone can come back to any step. Nothing goes online until they've agreed, and leaving something off is always the easy button.
4. **Add it to `SetupWizard.tsx`**, and to `describeOutcome` if the last page should say what was chosen.
5. **Run** `npm run test:setup` in `web`, which walks the whole of it with arrows and OK alone. Its first lines say what it needs.

In `ChoiceCards`, the arrows move and OK chooses. They don't choose as they go, as a remote has to pass through the cards to reach what's below them.

---

<sub>WittyMediaServer documentation</sub>
