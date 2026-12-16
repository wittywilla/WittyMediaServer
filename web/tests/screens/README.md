# The SDUI 9 golden cases, drawn by the browser

`npm run test:screens` (scripts/test-screens.mjs) proves the browser draws every page the way the Rust apps do.
For each case in WittyModule's `schemas/sdui/9/cases`, at the commit `web/sdui-sdk.json` names, it:

1. draws `expected.document` with the app's own components and CSS (harness.tsx), in headless, muted Chrome, at the
   case's window size (its `canvas`, else 390, 720, 1024 or 1440 points wide for compact, medium, expanded, large);
2. reads the layout off the page (read.ts), in the form of `expected.layout`;
3. runs WittyModule's `witty screens test --layouts <folder>` on what it read. That compares it with each case.

It needs `WITTY_MODULE`, a WittyModule checkout at the pinned commit. `WITTY` names a built `witty`; without it, witty
is run through cargo. Options: `--only <id part>`, `--keep <folder>` (keep the layouts), `--shots` and `--html` (a
picture and the markup of each page), `--debug` (no minifying), `--probe <js>` (prints what the script says, per case).

The page has no server behind it. Pictures load as one pixel, and the page's own requests find nothing.

## What the reader reads

From the page as Chrome lays it out and as a screen reader hears it:

- role and name: Chrome's computed role and name (`--enable-blink-features=ComputedAccessibilityInfo`). A search
  field with words in it is the one exception: Chrome gives it no computed name, so its `aria-label` is read;
- words and their line limits: `-webkit-line-clamp`, or one line where the text doesn't wrap and ends in an ellipsis;
- sizes: the boxes of cards, pictures, the spotlight and the Dock, before any transform. Text sizes come from the
  font size;
- peek: what a row keeps free at its end when it scrolls to a card, in cards;
- pictures: an `img` or background picture whose address is one of the document's Pictures. Icons are the drawn
  `svg`, compared with the app's icons;
- actions: each part is pressed (or typed into, or changed), and what the app then does is described. A spotlight is
  turned through its slides with its dots, a More menu is opened and read, and a phone's Dock sheet is opened;
- focus: the stops in the order they are on the page, and the group each is in.

A few things the page can't show are read from attributes. These are named so the reader can find the parts, not
to carry values:

- `data-node`, `data-type` and `data-part` say which component and which of its parts an element draws;
- `data-sdui-focus`, `data-focus-default` and `data-nav-group` mark the focus stops and their groups;
- `data-card-style` gives a collection's card style. A Grid with no cards has no columns to measure, so it says how
  many it has in `data-columns`;
- a Widget on a phone is stacked, so its width and height in grid cells are `data-w` and `data-h`;
- `data-echo` marks what a focused card says, repeated beside its row; it is not read twice.

The page has no server, so the harness answers the page's personal changes itself and counts what it saves: the
Dock's View keeps a grid's way of showing there, and that counts as its `control.open`. A Grid drawn as rows, not
columns, is one the profile sees as a list (`view: list`).

## Cases that can't pass yet

At WittyModule `f641ebd`, 93 of the 134 cases with a layout match (`detail-missing` has none). The other 41 come
from the cases themselves. A rule there gives a line limit, or a peek, for something the page doesn't draw: a
ListItem's subtitle when it has none, a Grid's or Shelf's title when it has none, a DetailHeader's overview when it has
none, and the peek of an empty Shelf. `detail-show-playlist-no-pictures` expects a picture that, with
`playlistPictures` off, nothing draws. These are reported to WittyModule rather than worked around here. The cases
are not edited to pass.
