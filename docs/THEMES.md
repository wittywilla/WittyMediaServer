# Themes

A theme changes how WittyMediaServer looks: its colours, its corners, even its font. This guide helps you pick one, or make your own in a few lines with no code.

## A look is a layout and a theme

What you see is two choices:

- **The layout** says where the menu sits (along the top, down the side, or both), how pages are arranged, and their shapes, finish and type. Fourteen come with the server: Lumen, Rail, Stage, Aero, Classic, Classic Cable, Classic Satellite, Compact, Paper, Crossbar, Marquee, Big picture, Dashboard and Retro. Each works on a TV, a phone, a tablet, a computer and a headset.
- **The theme** is the colours. Fifteen come with the server: Witty, Midnight, Cinema, Evergreen, True black, Light, Paper, High contrast, Aero Day, Aero Aurora, Aero Meadow, Aero Sunset, Cable blue, Satellite and Teletext.

Any layout can wear any theme. Each layout has a theme of its own that it wears until you choose another: Lumen wears Witty, Stage wears Midnight, Retro wears Teletext, and so on.

**Who decides.** First-time setup picks the layout and theme everyone starts with. Each person can then choose their own, per device, in **Settings → Appearance**. An administrator can **require** a layout, a theme or both, for everyone, for Kids profiles or for one profile, under **Settings → Pages & menu → Looks**. A required choice shows a lock, and who set it. The most specific one wins: a profile's over the kids', over everyone's.

**Importing a theme.** An administrator can install a theme ZIP under **Settings → Appearance**, or in setup's Theme step. When the administrator allows it, each profile can import its own. An imported theme works with every layout. A ZIP whose `theme.css` holds anything but variables is refused, with the rule named.

## Changing your theme

![The home page in the Midnight theme](images/theme-midnight-home.webp)
*The Midnight theme. Openly licensed and public-domain media, credited in [the list](images/CREDITS.md).*

![A Movies library in the Paper theme](images/theme-paper-movies.webp)
*The Paper theme. Openly licensed and public-domain media, credited in [the list](images/CREDITS.md).*

![The home page in the Cinema theme](images/theme-cinema-home.webp)
*The Cinema theme. Openly licensed and public-domain media, credited in [the list](images/CREDITS.md).*

![The home page in the Light theme](images/theme-light-home.webp)
*The Light theme. Openly licensed and public-domain media, credited in [the list](images/CREDITS.md).*

1. Open **Settings → Appearance**.
2. Point at a theme, or move to it with the keyboard or a remote, to see it in the large preview at the top. Click it, or press Enter or OK, to use it. It applies straight away, on this device only, and other devices aren't affected.

**Automatic** follows your device's light or dark setting.

| Theme | Looks like |
|---|---|
| Witty | The house look: deep slate with a violet accent |
| Midnight | Blue-black, with a clear blue accent |
| Cinema | Warm near-black and amber, for a dim room |
| Evergreen | Dark forest tones with a fresh green |
| True black | Pure black, kind to OLED screens at night |
| Light | Clean, bright grey with a violet accent |
| Paper | Warm off-white and rust, easy on the eyes by day |
| High contrast | Black and white with bright yellow, for the clearest reading |

To change the layout instead, use **Look** on the same page: choose a layout, then its colours.

## Making a theme in the app

This is the quickest way, and the result is always easy to read.

1. On **Settings → Appearance**, go to **Colours** (or press **Make your own** under the themes). The preview beside it changes as you choose.
2. Give it a **Name**, and choose **Dark** or **Light**.
3. Pick an **Accent**, the colour of buttons and highlights, and a **Background tint**, a hint of colour in the page.
4. Choose **Corners**: **Crisp**, **Soft** or **Round**.
5. Press **Use on this device**. If you're an administrator, you can press **Add for everyone** instead.

The app works out every other shade and checks that the text stays readable. If your accent would make the words on a button hard to read, it's adjusted a little and the app says so.

## Making your own by hand

A theme is a ZIP with two small text files. CSS is only a list of settings, so you don't need to have written it before.

### The shortest working theme

Make a new folder with these two files in it. Any text editor will do.

`theme.json`, which names it:

```json
{
  "id": "my-theme",
  "name": "My theme",
  "scheme": "dark"
}
```

`theme.css`, which sets its colours:

```css
:root {
  color-scheme: dark;
  --bg: #14090b;     --bg-rgb: 20 9 11;
  --accent: #d4a017; --accent-rgb: 212 160 23;
  --accent-2: #b98b12;
  --accent-fg: #17120a;
  --accent-text: #e0b542;
}
```

Then [pack it as a ZIP](#packing-it-as-a-zip) and install it. Everything you leave out keeps its normal value, and hover and tinted shades are worked out for you.

### The settings most people change

A colour like `#d4a017` is a code. Search the web for "colour picker", choose a colour and copy its code in.

| Setting | What it changes |
|---|---|
| `--bg` | The page background |
| `--bg-2`, `--bg-3`, `--bg-4` | Panels and side menu, then fields and cards, then hovered things |
| `--fg`, `--fg-2`, `--fg-3` | Main text, secondary text, hints and captions |
| `--accent` | Buttons, highlights, progress bars and selected items |
| `--accent-2` | The accent when hovered or pressed |
| `--accent-fg` | Text on the accent |
| `--accent-text` | The accent as words: links and highlighted text |
| `--radius` | Corners everywhere. `0` makes everything square |
| `--font` | Every piece of text |

**Two to keep in step:** `--bg-rgb` is `--bg` written as three numbers, and `--accent-rgb` is `--accent` the same way. A colour picker shows these too, as RGB.

**For a light theme,** set `color-scheme: light` and `"scheme": "light"`, and choose dark text on light surfaces.

**To keep it readable,** text needs to stand out from what's behind it. The bar is a contrast of 4.5:1 for text. Search the web for "contrast checker", and test `--fg-3` and `--accent-text` against `--bg-3`, and `--accent-fg` against `--accent`. The built-in themes all pass.

### Starting from a built-in theme

To change a theme that's nearly right, press the download button on its card in **Settings → Appearance**. Unzip it into a new folder. Then, in `theme.json`, change `id` and `name`, and delete the `"builtin": true,` line, as a ZIP with that line is refused. `theme.css` has a note beside each setting.

## WittyTV themes

WittyTV, the TV guide, has eight themes of its own, separate from the app's theme and from the looks above. An app theme can suggest one, with one more setting in `:root`:

![The TV guide in the Teletext look](images/wittytv-teletext.webp)
*The Teletext look, playing [Sita Sings the Blues](https://commons.wikimedia.org/wiki/File:Sita_Sings_the_Blues.webm), Nina Paley, 2008, [CC0](https://creativecommons.org/publicdomain/zero/1.0/).*

![The TV guide in the Newspaper look, like a printed paper](images/wittytv-listings.webp)
*The Newspaper look, playing [Sita Sings the Blues](https://commons.wikimedia.org/wiki/File:Sita_Sings_the_Blues.webm), Nina Paley, 2008, [CC0](https://creativecommons.org/publicdomain/zero/1.0/).*

```css
:root {
  --tv-theme: modern;  /* modern, classic, satellite, teletext, listings, bigpicture, outline or compact */
}
```

Modern, Big picture, Outline and Compact take their colours from your theme's tokens, so they look like part of it. The others have their own.

It's only a suggestion. What a viewer picks comes first, then the app theme's suggestion, then what the server's owner chose for new viewers, and **Look** on the guide says which is showing. Custom can't be suggested, because it's each viewer's own. The built-in Midnight theme suggests Modern this way. See [Channels and live TV](CHANNELS.md#the-look).

### The TV pass

Design 2 gives every theme a ten-foot look, set in `theme.css` and written into `theme.json` `tv` for the apps:

| Variable | Default | Meaning |
|---|---|---|
| `--tv-ring-color` | `--fg` | the focus ring across the room. 4.5:1 on every surface and 3:1 on raised fills (`--bg-4`) |
| `--tv-text` | `--fg` | body text a step stronger for distance (10% toward white on dark themes, toward black on light ones). 7:1 on every surface |
| `--hero-scrim` | `.8` | how solid the scrim behind words over a picture is (the Home billboard, a title's header), 0 to 1. The scrim is the theme's own page colour (`--bg`): light under dark words on a light theme, dark under light words on a dark one. It must be solid enough that `--fg` and `--fg-2` read at 4.5:1 over it when the picture under it is white and when it is black, and is best kept at .9 or less so the picture still shows |

`scripts/theme-contrast.py` checks all of it, and `--focus` on the surfaces too. The accent is not checked as the thing
behind a focus ring: a ring sits a gap away from what it surrounds, so the surface shows between them (a control
filled with the accent is separated from its ring by that gap). A theme that omits these gets them derived.

## Packing it as a ZIP

`theme.json` and `theme.css` must be at the top of the ZIP, not inside a folder.

- **Windows:** select the files, right-click, and choose **Compress to ZIP file**.
- **macOS:** select the files, right-click, and choose **Compress**.
- **Linux or FreeBSD:** `cd my-theme && zip -r ../my-theme.zip .`

To install it, use **Import a theme** on **Settings → Appearance**. To change it later, install a ZIP with the same `id` again. To take it away, press **Delete** on its card.

## Limits

- **No remote images or fonts.** A theme uses its own files. A stylesheet that names an address on another site is refused, even in a comment, because a stylesheet that can load from elsewhere can read what's typed into a page. That includes `//` anywhere in it, so don't use that for comments. Pictures kept in the stylesheet as `data:` addresses are fine.
- **No scripts.** A theme can hold only `.css .json .png .jpg .jpeg .webp .gif .avif .svg .woff2 .woff .ttf .otf .txt .md`, and anything else makes the install fail.
- **Size.** ZIPs up to 25 MB, each file up to 10 MB, and up to 200 files. Keep images small, as WebP and AVIF give the smallest files.
- **File names** are plain relative paths: no `..`, no absolute paths, no backslashes.
- **Ids** are letters, digits, `.`, `-` and `_`, up to 64 characters. A built-in theme's id is taken, so give your copy a new one. A built-in theme can't be removed.
- **Theme files are public,** because the sign-in page is themed too, so don't put anything private in one.
- **A theme is variables, a scene and assets.** `theme.css` holds `:root` variables (and `color-scheme`) and `@font-face` for the theme's own fonts, nothing else. Rules for the interface's classes, other selectors and other stylesheets are refused when the ZIP is installed, with the first offending rule in the message. Every app draws from the same variables, so a theme looks the same everywhere.

Viewers using a theme that has been removed go back to the server's theme after a reload. Check that the licence of any font or image lets you share it.

## Going further

Every colour, corner and shadow goes through the settings below, so most themes need nothing else. For more, a theme can have a scene, a finish and its own fonts and pictures.

### Pictures and fonts

Put them in the ZIP and use relative addresses in variables:

```
my-theme.zip
  theme.json
  theme.css
  assets/backdrop.webp
  assets/fonts/MyFont.woff2
```

```css
@font-face {
  font-family: "MyFont";
  src: url("assets/fonts/MyFont.woff2") format("woff2");
  font-display: swap;
}
:root { --font: "MyFont", Georgia, serif; }
```

### A scene

`theme.json` may have a `scene`: ordered layers drawn behind the page and under the menu, bottom first, positions in percent of the window. A layer is a `gradient` (`angle`, `stops: [{at, color}]`), a `radial` light (`x`, `y`, `w`, `h`, `color`, `fade`), a `shape` (`kind` `circle` or `hill`, `x`, `y`, `size`, `color` or `stops`) or an `image` (`file`, a picture of the theme). On modest hardware and with reduced transparency or motion an app draws only the first layer. Without a `scene` the page is its `bg` colour.

```json
"scene": { "layers": [
  { "type": "gradient", "angle": 180, "stops": [{ "at": 0, "color": "#6fcfff" }, { "at": 100, "color": "#e1f8d6" }] },
  { "type": "shape", "kind": "circle", "x": 12, "y": 22, "size": 9, "color": "rgba(255,255,255,.3)" }
] }
```

### A finish

`theme.json` may have a `finish`: `glass` (`hi` and `lo` fills, an `edge` and a `shadow` colour: the recipe for a glass panel) and `gloss` (five colours for a glossy button: highlight, upper body, lower body, glow, edge). The experience says how much to use (`effects`: none, subtle or full). Left out, both are worked out from the colours.

### Recipes

**Only change the accent:**

```css
:root { --accent: #e50914; --accent-2: #b20710; --accent-rgb: 229 9 20; --accent-text: #ff5a5f; }
```

**Square and flat:**

```css
:root { --radius: 0; --shadow: none; --card-shadow: none; }
```

**Bigger posters:**

```css
:root { --card-w: 200px; }
```

The name in the corner isn't part of a theme. To change it, use **Name and logo** on **Settings → Appearance**. The license notice in **Settings → About** always remains.

## Every setting

Set these in `:root`. Hover, selected and tinted shades are worked out from them. The sizes, spacing and motion the interface is built from are settings you can change too, such as `--card-w` or `--text-base`: see [Design standards](DESIGN.md).

| Setting | Normal value | Used for |
|---|---|---|
| `--bg` | `#0f1115` | Page background |
| `--bg-rgb` | `15 17 21` | `--bg` as R G B, for the fades over artwork: `rgb(var(--bg-rgb) / .6)`. Keep it in step with `--bg` |
| `--bg-2` | `#171a21` | Side menu, panels, dialogs |
| `--bg-3` | `#1f232c` | Inputs, selects, cards, hovered rows, tiles |
| `--bg-4` | `#2a2f3a` | Hover on `--bg-3`, chip outlines, scrollbar thumb |
| `--border` | 10% of `--fg` | Hairlines around panels, lists and tiles. Built on `--fg` it shows on any background |
| `--border-strong` | 20% of `--fg` | Emphasised lines |
| `--control-line` | half of `--fg` | Outlines of fields and switches. Keep it 3:1 on `--bg`, `--bg-2` and `--bg-3` |
| `--fg` | `#e8eaf0` | Main text |
| `--fg-2` | `#a9afbd` | Secondary text: meta lines, overviews, inactive tabs |
| `--fg-3` | `#848b99` | Hints, captions, table headers, section labels |
| `--accent` | `#7955ff` | Primary buttons, progress bars, selected items |
| `--accent-2` | `#6a4df0` | Hover and pressed state of accent buttons |
| `--accent-fg` | `#fff` | Text and icons on the accent |
| `--accent-text` | `--accent` | The accent as text. Keep it readable on `--bg`, `--bg-2` and `--bg-3`, and on `--accent-soft` over them (the accent at 14%: a selected row, the chosen page in a menu) |
| `--accent-rgb` | `121 85 255` | `--accent` as R G B for glows: `rgb(var(--accent-rgb) / .25)`. Keep it in step with `--accent` |
| `--brand-accent` | `--accent-text` | The highlighted "Media" in the default name |
| `--danger` | `#ff5c6c` | Errors, delete buttons |
| `--ok` | `#3ad29f` | Success messages |
| `--warn` | `#e0a030` | Warnings, the rating star |
| `--radius` | `10px` | The whole interface's corners: every other radius is worked out from it |
| `--shadow` | `0 10px 30px rgba(0,0,0,.45)` | Panels, dialogs, popovers |
| `--card-shadow` | `0 10px 24px rgba(0,0,0,.5)` | Poster cards on hover |
| `--overlay` | `rgba(0,0,0,.6)` | Backdrop behind dialogs |
| `--sidebar` | `240px` | Side menu width |
| `--card-w` | `148px` | Poster card width |
| `--font` | `"Inter", "Segoe UI Variable Text", system-ui, …` | Every piece of text |
| `--tv-theme` | not set | See [WittyTV themes](#wittytv-themes) |

The three status colours are also text on their own soft fills (`--ok-soft`, `--warn-soft`: the colour at 13% over a surface; `--danger-soft` at 11%), in badges and notices, so they must read at 4.5:1 there as well as on `--bg`, `--bg-2` and `--bg-3`. `scripts/theme-contrast.py` checks both.

`color-scheme` (`dark` or `light`) in `:root` tells the browser how to draw its own controls.

## Every field in theme.json

| Field | Required | Meaning |
|---|---|---|
| `name` | Yes | Shown in the theme picker |
| `id` | No | Defaults to the ZIP's name. Installing with the same id replaces it |
| `scheme` | No | `dark` (the default) or `light` |
| `description`, `author`, `version` | No | Shown in the picker, or for your records |
| `colors`, `radius` | No | The colours as data, which draws the picker's preview exactly |
| `scene`, `finish` | No | The background scene and the glass and gloss recipes (see "Going further"). Worked out from the colours when left out |
| `tv` | No | `{ringColor, heroScrim, tvText}`: the ten-foot pass (see "The TV pass"). A theme that leaves it out gets them worked out |
| `preview` | No | Four colours for the preview if `colors` isn't there: `bg`, `surface`, `text`, `accent` |
| `builtin` | | Reserved: a ZIP with this is refused |

## For developers

`python scripts/theme-contrast.py` checks the built-in themes against the contrast rules, and `--fix` adjusts them. With a scene, every text colour (`--fg`, `--fg-2`, `--fg-3`, `--accent-text`) must also read at 4.5:1 on the scene's colours, along its gradients and its hill with the radial light over them, since the scene stays put and any words can scroll over any part of it; `--fix` moves only the scene colours that fall short until `--fg` and `--fg-2` read (lighter on a light theme, darker on a dark one, keeping their hue), then the fainter `--fg-3` and `--accent-text` toward the text until they read too. `scripts/design-tokens.py` writes `colors`, `radius`, `shape` and `type` in `theme.json` for the built-ins, from their CSS and the stylesheet's defaults.

---

<sub>WittyMediaServer documentation</sub>
