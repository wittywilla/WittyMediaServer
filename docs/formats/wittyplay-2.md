<!-- SPDX-License-Identifier: CC0-1.0 -->

# `.wittyplay`, version 2

Licence of this text and the schema: CC0-1.0. Anyone may use them.

A game's companion file, or the looks of a console or a whole library. The archive, trust, privacy, limits and unknown things are those of [container-2.md](container-2.md). The schema is [wittyplay-2.schema.json](wittyplay-2.schema.json).

**used** means WittyPlay acts on the same thing today, in its version 1 reader, and must go on doing so here. **kept** means stored, checked and saved again, nothing more: no button may be shown for it. WittyPlay does not read this version yet.

A file never holds a game, a BIOS file or a key, and has no members of other tools. A save state is in a person's own copy only (below).

## Example

```json
{
  "format": "wittyplay",
  "version": 2,
  "work": { "kind": "homebrew", "title": "Lantern Hill", "year": 2031 },
  "versions": [ { "id": "v1", "label": "First release", "region": "World" } ],
  "details": { "console": "nes", "players": { "min": 1, "max": 2, "coop": true } },
  "look": { "display": "case", "label": "title", "colour": "#2a6f4f" },
  "play": { "aspectRatio": "4:3", "remote": "enough", "startButton": "start" },
  "controls": { "default": {
    "names": { "a": "Jump", "b": "Light the lamp" },
    "touch": { "phone-portrait": { "hand": "right", "controls": { "a": { "x": 0.9, "y": 0.8, "size": 0.18, "opacity": 0.7 } } } }
  } }
}
```

## The file

| Field | What it is | Status |
| --- | --- | --- |
| `format` | Always the first key. | used |
| `version` | The version of the format: 2. | used |
| `id` | A random id of this file (UUID), kept when it is edited. | kept |
| `language` | The language of the file's own words. | kept |
| `work` | Which game. | kept |
| `versions` | The versions it knows. | used |
| `record` | Who made it, from what. | kept |
| `origins` | Who says so, for single fields: by JSON Pointer, such as "/details/overview". | kept |
| `details` | The facts. | used |
| `pictures` | Pictures. | used |
| `look` | For a game's file: how it is pictured. For a console or library: the default. | used |
| `consoles` | A look per console, by console id. | used |
| `play` | How it plays. | used |
| `controls` | Buttons. | used |
| `cheats` | Cheat codes. | used |
| `patches` | Translations and fixes. | kept |
| `saveInfo` | About the game's saving. | used |
| `saves` | Saves of the game itself, and in a person's own copy their save states. | kept |
| `notes` | Free text. | kept |
| `translations` | The words in other languages. | kept |
| `extensions` | A tool's own data under its own name (`tool.key`). Kept, never used, left out of a copy to share. | kept |

## A version

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id. | used |
| `label` | What to call it. | kept |
| `region` | Where it was sold, as dump names write it. | kept |
| `languages` | Languages the game can be played in. | kept |
| `revision` | Its revision. | kept |
| `serial` | The code on the disc or cartridge. | kept |
| `fingerprints` | Checksums of the game file. Used today: `sha256-headtail-v1`. | used |
| `discs` | A set of discs, in order. | kept |

## `look`

| Field | What it is | Status |
| --- | --- | --- |
| `display` | How the box art is shown. | used |
| `case` | The case drawing, when `display` is `case`. | used |
| `cases` | A case drawing per kind of medium. | used |
| `label` | What goes on the case's label. | used |
| `colour` | The colour of the case and the page behind the game. | kept |
| `coverFit` | A wide picture shown whole, or filling. | kept |

## `play`

| Field | What it is | Status |
| --- | --- | --- |
| `emulator` | `libretro` or a standalone emulator. | used |
| `core` | A core's id. | used |
| `coreOptions` | A core option's value, by its name. | used |
| `shader` | A shader preset. | used |
| `aspectRatio` | `4:3`, `8:7`, `core`, `stretch` or `square`. | used |
| `integerScaling` | Whole-number scaling. | used |
| `rotation` | 0, 90, 180 or 270. | used |
| `videoStandard` | Which television. | used |
| `disc` | Which disc starts. | used |
| `remote` | Whether a TV remote alone (arrows, OK, Back) can play it. | kept |
| `needs` | What it takes to play. | kept |
| `startButton` | The button that begins the game. | kept |

## A control set, in `controls`

| Field | What it is | Status |
| --- | --- | --- |
| `players` | Per player. | used |
| `hotkeys` | Shortcuts. | used |
| `turbo` | `rate` and `mode`. | used |
| `analog` | Dead zone and sensitivity. | used |
| `rumble` | Shaking. | used |
| `names` | What a button does in this game, by button: `{"a": "Jump"}`. | kept |
| `touch` | On-screen controls per shape of screen. | kept |

## On-screen controls

| Field | What it is | Status |
| --- | --- | --- |
| `hand` | Which hands it is for. | kept |
| `controls` | By the control's key. | kept |

## A patch

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id. | kept |
| `label` | What it changes. | kept |
| `beside` | The patch file, beside this one. | kept |
| `checksum` | Of the patch. | kept |
| `base` | Of the game it goes on. | kept |
| `result` | Of the outcome, if known. | kept |
| `order` | Which goes first. | kept |
| `version` | The version it is for. | kept |

## A save

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id. | kept |
| `kind` | `battery` or `memory-card`, the game's own memory; `state`, a save state. | kept |
| `file` | The member. | kept |
| `version` | The version it was made with. | kept |
| `label` | What it holds. | kept |
| `slot` | With kind `state`: its slot; 0 is where the person stopped. | kept |
| `core` | With kind `state`: the core that made it, the only one that can read it. | kept |
| `at` | When it was saved. | kept |
| `image` | The member with a picture of the moment. | kept |

## A person's own copy

A person can keep or move everything they have of one game. It is this same format: cheats in `cheats`, core options and picture settings in `play`, the battery save and save states in `saves`. What is only theirs (play time, favorite, note, screenshots, other settings, controller layout) is under `extensions`. A copy to share leaves out `extensions` and every save of kind `state`.

## How sure it is

The list of versions is `versions`; there are no lengths, offsets or rates. The results are `exact` (a fingerprint of the file is the same), `same-id` (an id of the same system agrees), `unchecked` and `not-this` (ids of one system differ). A file beside the game under its name is used when `unchecked`.

## The order of who decides

A person's own saved choices come first, then the game's file, then the server's, then the program's defaults.
