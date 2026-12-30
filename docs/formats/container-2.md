<!-- SPDX-License-Identifier: CC0-1.0 -->

# The shared container of our file formats, version 2

Licence of this text and the schemas: CC0-1.0. Anyone may use them.

`.wittyinfo`, `.wittyaudio` and `.wittyplay` are the same kind of file with different contents. This page says what they share. The contents are in [wittyinfo-2.md](wittyinfo-2.md), [wittyaudio-2.md](wittyaudio-2.md) and [wittyplay-2.md](wittyplay-2.md). `.wittyrelay` is not one of them; it takes over only the rules for reading strangers' files.

Version 2 does not read version 1. A file with `version` 1 is refused with the words "This file is from an older test version."

**Status words.** Everything is marked **used** or **kept**.
- **used**: our server or players act on it today. The code was read on 24 December 2026.
- **kept**: stored, checked and saved again, nothing more. No button may be shown for it.

In the schemas the same mark is `x-status`.

## 1. The archive

```text
Lantern Hill (2031).wittyinfo
├── manifest.json        first, stored without compression
├── images/              JPEG, PNG, WebP
├── clips/               short silent videos: MP4 (H.264), WebM (VP9, AV1)
├── subtitles/           SRT, WebVTT, ASS, SSA; UTF-8
├── data/                long lists as JSON: lyrics, transcripts, light colours
├── fingerprints/        binary fingerprints
└── signature.json       optional, last
```

- A ZIP file without ZIP64, encryption, links or several disks. Members are stored or deflated.
- `manifest.json` is the first member, stored. Its local header has no extra field and gives the sizes (no data descriptor). So the JSON starts at byte 43, and a reader needs only the start of the file.
- The manifest is UTF-8 JSON, one object. `format` is its first key and `version` its second. Writers do this. Readers accept any order.
- Pictures, clips and members over 1 MB are stored. The rest is deflated.
- The time on each member is `record.updated`, so the same content gives the same bytes.
- **Bare JSON is read too**: the manifest alone, without a ZIP. It can name no members. Writers always write the ZIP.
- Other members are allowed under a folder named for the tool. They are kept and never used.
- A member that nothing names is dropped on saving only in the five folders above, and only if every entry could be read.
- **Something that lies beside the file** is named with `beside`: a plain file name in the same folder. That is for what is too big to go inside: described sound, sign language video, trailers.

### Names and media types

| | `.wittyinfo` | `.wittyaudio` | `.wittyplay` |
| --- | --- | --- | --- |
| `format` | `wittyinfo` | `wittyaudio` | `wittyplay` |
| Media type | `application/vnd.witty.info+zip` | `application/vnd.witty.audio+zip` | `application/vnd.witty.play+zip` |
| Bare JSON | `application/vnd.witty.info+json` | `application/vnd.witty.audio+json` | `application/vnd.witty.play+json` |

The types are not registered. A file is known by its content: `PK\x03\x04` at 0, `manifest.json` at 30, `"format"` in the first 200 bytes. The type of a download or an ending is only a hint. Apps register the ending and the type for opening. Where a system wants to know what a type is based on, say plain data, not ZIP, so that it does not unpack the file.

### One style of names

- Keys: `camelCase`, whole words. Lists are plural.
- Words for a choice: small letters with hyphens (`making-of`).
- Times: `start`, `end`, and names ending in `At` or `From`, in seconds from the start of the media. `end` is the first moment that no longer belongs to it. Readers also take a clock text (`"1:02:03.5"`). Writers write seconds, to the millisecond.
- Lengths are in seconds. Every other unit is in the name: `gainDb`, `integratedLufs`.
- Parts of a whole go from 0 to 1. Colours are `#rrggbb`.
- What a person reads: `label` on a mark, `title` on something with a title, `note` for free text.
- Every entry may have an `id`. Ids are unique in the whole file. Writers give every entry one and never change it.

## 2. Which work it belongs to

`work` says it in words and ids. `cuts` says it for the media itself.

### work

| Field | What it is | Status |
| --- | --- | --- |
| `kind` | What it is. Known: `film`, `episode`, `season`, `show`, `video`, `disc`. | kept |
| `title` | Its title, to recognise it by. | kept |
| `year` | Its year. | kept |
| `season` | The season number. | kept |
| `episode` | The episode number. | kept |
| `ids` | Its ids. | kept |
| `partOf` | The show, album, book series or podcast it belongs to. | kept |

Known id systems, by key in `ids`: `imdb`, `tmdb`, `tvdb`, `eidr`, `wikidata`, `musicbrainz-recording`, `musicbrainz-release`, `musicbrainz-release-group`, `musicbrainz-artist`, `musicbrainz-work`, `acoustid`, `isrc`, `iswc`, `isbn`, `barcode`. Others are kept. The table shows the kinds of a `.wittyinfo`; music has its own.

### cuts

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | used |
| `kind` | Which it is. Known: `cinema`, `directors`, `extended`, `broadcast`, `home`, `unrated`, `album`, `single`, `radio-edit`, `live`, `remaster`. | kept |
| `label` | What to call it. | kept |
| `duration` (required) | Its length in seconds. | used |
| `tolerance` | How far the length may differ. Default: see container-2.md. | used |
| `frameRate` | Frames a second, such as 24000/1001. | kept |
| `fingerprints` | Its fingerprints. | used |
| `pieces` | What it shares with the base cut. Not on the base cut itself. | used |

The first cut is the **base cut**. All times in the file are on its clock, unless an entry names another cut in `cut`. So what the cuts share is written once.

Another cut says with `pieces` what it shares with the base cut:

| Field | What it is | Status |
| --- | --- | --- |
| `start` (required) | Where it starts in this cut. | used |
| `end` (required) | Where it ends in this cut. | used |
| `baseStart` (required) | Where the same moment is in the base cut. | used |
| `rate` | Seconds of the base cut for each second of this one. Default 1. | used |

Between `start` and `end` of a piece, a moment `t` of that cut is `baseStart + (t - start) * rate` on the base cut. Pieces are in order of `start` and do not overlap; a cut where they do is set aside.

To play another cut, a reader moves each mark over:
1. Marks with `cut` naming this cut are used as they are. Marks naming any other cut are left out.
2. Marks without `cut` are moved through the pieces. A mark with no part in any piece is left out.
3. If only part of a mark is there, it runs from its first to its last moment that is. For filters and safety marks that covers more, never less.
4. A cut without `pieces` shares nothing.
5. A subtitle file without `cut` belongs to the base cut alone, for it would drift.

The server does this today for a film's segments, chapters, filters, subtitles and `startAt`. The web page's editor works on the base cut.

Example: the director's cut has ten more minutes at 50:00.

```json
"cuts": [
  { "id": "cinema", "kind": "cinema", "duration": 6312.48 },
  { "id": "directors", "kind": "directors", "duration": 6912.48, "pieces": [
    { "start": 0, "end": 3000, "baseStart": 0 },
    { "start": 3600, "end": 6912.48, "baseStart": 3000 } ] },
  { "id": "tv", "kind": "broadcast", "duration": 6059.981, "pieces": [
    { "start": 0, "end": 6059.981, "baseStart": 0, "rate": 1.0416667 } ] }
]
```

### Fingerprints

| Kind | What it is | Status |
| --- | --- | --- |
| `sha256-headtail-v1` | SHA-256 of the size in decimal, a newline, the first MiB and the last MiB. Names one exact file. | used |
| `sha256`, `sha1`, `md5`, `crc32` | Of the whole file, in small hex. For games, whose open lists use them. | kept |
| `flac-md5` | The MD5 of the sound that a FLAC file carries. Fits a file with other tags. | kept |
| `sound-bands-v1` | The sound itself. Fits another encoding. | kept |
| `disc-structure-v1` | The layout files of a disc. Fits an image and a folder of the same disc. | kept |

A picture fingerprint has no kind yet. One can be added without a new version, for readers skip kinds they do not know.

**Checksums of the whole file** may say what they are of in `of`: `file` (the default), `without-header`, `track` (with `track`, its number) or `disc-data`. `size` is the size in bytes of that. A version may have several; any one that fits is enough. A `crc32` alone gives certainty 0.8 when the size is the same too, else 0.5. Before a patch is applied, a `sha1` or `sha256` has to agree.

**`sound-bands-v1`** is what `wms-scan/src/markers/detect.rs` computes today to find intros: mono, 5512 Hz, frames of 2048 samples every 551 samples, 17 bands from 300 to 2000 Hz, 16 bits a frame. The member holds the 16-bit numbers, little-endian, one after the other, from the first sample. A silent frame is 0. A frame that is not silent but comes out as 0 is written as 1. Two hours are about 144 KB. The sound cannot be made from it again.

**`disc-structure-v1`** is SHA-256 over these files, in order of their path in capitals:
- DVD: every `VIDEO_TS/*.IFO`. In `VIDEO_TS.IFO` the four bytes from 0x22 (they hold the region) count as 0.
- Blu-ray: `BDMV/index.bdmv`, `BDMV/MovieObject.bdmv`, every `BDMV/PLAYLIST/*.mpls` and `BDMV/CLIPINF/*.clpi`.

For each file the path in capitals, a newline, the size in decimal, a newline and the bytes go in. It is read through `DiscFs`, so an image and a folder give the same value. More than 64 MB or a file that can't be read: no fingerprint.

### How sure it is

A reader gives a result, a certainty, and an offset and rate. The sure ways come first.

| Result | When | Certainty |
| --- | --- | --- |
| `exact` | A fingerprint of the file, its sound (`flac-md5`) or the disc is the same. | 1 |
| `same-sound` | `sound-bands-v1` agrees at one offset and rate, for most of the length. | 0.95 |
| `same-layout` | Disc: 9 of 10 titles in the file have the same number and a length within 1 s. At least 3 titles. | 0.8 |
| `same-length` | The length fits a cut and an id agrees, or the file lies beside the media under its name. | 0.8 |
| `length-only` | The length fits a cut, nothing else is known. | 0.5 |
| `other-rate` | The length fits after a usual change of rate (25/24, 1001/1000 and both together, or back). | 0.5 |
| `partly` | The sound agrees in some stretches only. They can become `pieces`. | 0.4 |
| `unchecked` | No cut in the file, or no length known. | 0.3 |
| `not-this` | Nothing fits, or ids of the same system differ. | 0 |

- 0.8 and more: used. From 0.3 to below 0.8: used only when a person says yes; the answer is remembered on the server, never in the file.
- One exception: an `unchecked` file that lies beside the media under its name is used.
- "Fits" means: within `tolerance`. Without one: 2 seconds or 0.12 % for video, whichever is more; 1.5 seconds for sound. (Version 1 allowed 0.5 %, which is 36 seconds in two hours. That let another cut through.)
- `same-sound`: at most 30 % of the bits differ over at least 80 % of the frames that are not silent. These two numbers are a start. They have not been measured.
- The sound fingerprint does not bear a change of rate. So for `other-rate` the reader resamples the sound by the rate first and then compares.
- A found offset is `found = moment in the media - moment in the cut`. The reader adds it to every time.
- Season, show, album and artist files have no cut. They hold defaults and are always `defaults`, certainty 0.8.

**Today** only `sha256-headtail-v1` and the length are used, of every cut. The nearest length wins; of two as near, the first.

### The list of versions belongs to the format

Which list says what the media is, and how it is matched, is a hook of each format. `.wittyinfo` and `.wittyaudio` use `cuts`, as above. `.wittyplay` uses `versions` instead: each has `id`, `label`, `region`, `languages`, `revision`, `serial`, `fingerprints` and `discs` in order, and no `duration`, `pieces`, `rate` or offset. Entries name one in `version`. Its results are `exact`, `same-id`, `unchecked` and `not-this`. Its `work.kind` is `game`, `hack`, `homebrew`, `collection`, `console` or `library` (the last two hold default looks), and it adds the id systems `igdb`, `mobygames`, `retroachievements` and `serial`.

## 3. Trust

### record

| Field | What it is | Status |
| --- | --- | --- |
| `created` | When it was made. | kept |
| `updated` | When it was last saved. | kept |
| `license` | The licence of what the makers added, an SPDX id. | kept |
| `makers` | Who and what worked on it. | kept |
| `sources` | Where things come from. | kept |
| `changes` | The history, the newest last. The oldest go first when it is full. | kept |
| `removed` | Entries taken out. | kept |
| `basedOn` | SHA-256 of the manifest this one was edited from. | kept |

- A maker's `name` is what the person typed for this purpose. It starts empty. It is never the account's name. The server has no place to type one yet, so it writes only its own (`program`).
- `license` covers only what the makers added. Pictures, clips, subtitles, lyrics and texts have a `license` and `source` of their own, for they usually belong to someone else.

### Who says so

Every entry may have an `origin`. For single fields, `origins` has the same by JSON Pointer.

| Field | What it is | Status |
| --- | --- | --- |
| `how` | Set by a person, found by a program, looked at again and confirmed by a person, or read from the disc. Known: `person`, `program`, `checked`, `disc`. | kept |
| `by` | A maker in `record.makers`. | kept |
| `source` | A source in `record.sources`. | kept |
| `certainty` | How sure a program is. | kept |
| `at` | When. | kept |

The order of trust: `checked`, `person`, `disc`, `program`, not said. An entry a program found and a person then moved becomes `person`. One that a person looked at and left becomes `checked`.

### Signature (kept)

`signature.json`:

```json
{ "payload": "<base64url>", "signatures": [ { "alg": "ed25519", "key": "<base64url>", "value": "<base64url>" } ] }
```

The payload is JSON: `format`, `id`, `signedAt`, and `members`, an object with the SHA-256 of every other member by name, the manifest included. What is signed is the text `witty-format-2`, a zero byte and the payload's bytes. Nothing has to be put in a standard form first.

- All members must be listed and agree. Otherwise the file counts as "changed since it was signed". It is still read like an unsigned one.
- A signature proves that the holder of a key made these bytes. It does not prove a name, and it lifts no limit. The server may remember "I trust this key".
- The key is made for signing files. It is never the server's own identity key, for that would tie files to a server.
- Saving a changed file drops the signature, and `record.basedOn` names the manifest it came from.
- Bare JSON can't be signed. 8 signatures at most.

### Merging two files

First the fit: theirs is moved to our base cut, by the rules above. If that is not sure, there is no merge. Then field by field:

1. Same value, or only one has it: take it.
2. Both have it and differ: the higher trust wins. The same trust: ours stays, and the difference is shown.
3. If the version both came from is at hand (`basedOn`), a side that did not change gives way to the side that did.
4. Entries are matched by `id`, never by their place in a list. Without ids in common, they are the same if type and both ends agree within one second. Otherwise both stay.
5. One of a kind (intro, recap, credits, preview, postcredits): never two. Rule 2 decides.
6. Filters and safety marks are never lost by a merge: the wider range and the higher level win.
7. `record.removed` stops an entry from coming back, unless it was changed after that moment.
8. The same id for two different things: theirs gets a new one, with everything that names it.
9. Unknown fields: ours stay, theirs are added where we have none.
10. Makers and sources are joined. Two disc titles are the same if number and `start` agree.

The person sees a list of the entries that differ, and only those: ours, theirs, result, with a choice in each row, and "take all ours" and "take all theirs". An entry only one side has is marked "added", not as a conflict. Nothing is saved before they say so.

### What a person sees of certainty

No badges where people watch or listen, and no percentages. Only the editor and the review list show it: what needs a person (0.3 to below 0.8) comes first under "Please check", each with "Yes, that's right" and "No". The rest says once per group "Found automatically"; a small mark with that name on an entry is in the editor only.

## 4. Privacy

Never in a file: watched state or resume points, a person's own settings, names of accounts, profiles or servers, paths, server addresses, stream addresses, tokens. File names are not kept either (version 1 did). A person's own copy of a game file (wittyplay-2.md) is the one place for their settings and play time, under `extensions`. `beside` is the one exception, and the summary shows it.

Writers take EXIF, XMP, comments and other added data out of a picture they put in, with anything that lies after its end. Its colour profile stays. Orientation is applied first.

From a clip they take everything that is not the moving picture: names, places and times, tags, chapters, attachments, other tracks (where a phone keeps the places it was at), notes inside the video stream, and anything lying between or after the frames. It is overwritten where it lies, so the video plays as before. A WebM's extra data beside a frame goes too, and with it a VP9 video's transparency.

**Before sharing** a small sheet opens: the summary sentence on top ("12 marks, 3 pictures, English lyrics, made by 'Wren'. Names 1 file beside it."), then one tick for each thing that can stay out (lyrics, unticked; the maker's name; pictures), then "Cancel" and "Share". A person must see the name that goes out. Saves of a game are named in the summary. The copy to share leaves out:
- `extensions`, members of other tools and the signature,
- `record.basedOn`, and the makers' names unless ticked,
- `notes`, unless ticked,
- pictures, clips, subtitles, lyrics and texts without a free licence, unless ticked. The words by the tick: "These may belong to someone else."

`wittyinfo share` makes that copy today; the sheet is not built yet.

## 5. Reading a stranger's file

| Limit | Value |
| --- | --- |
| The whole file | 64 MB |
| Unpacked in all | 128 MB |
| Members | 512 |
| `manifest.json` | 2 MB; bare JSON the same |
| One member in `images/` | 16 MB, 8192 pixels a side, 40 million pixels |
| One member in `clips/` | 16 MB, 20 seconds, 1920 pixels a side, no sound track |
| One member in `subtitles/` | 4 MB |
| One member in `data/` | 8 MB |
| One member in `fingerprints/` | 1 MB |
| `signature.json` | 64 KB |
| One member in `saves/` (`.wittyplay` only) | 96 MB, 96 MB together; they do not count toward the size of the whole file |
| Any other member | 4 MB, 16 MB together |
| Packing | no member over 1 MB packed more than 100 to 1 |
| JSON depth | 16 |
| Entries in one list | as in the schema; 50 000 in the whole manifest |
| Lines in one `data/` member | 50 000 |
| Title, label, name | 200 characters |
| Notes, descriptions | 20 000 characters |
| Languages in `translations` | 200 |
| Times | 0 to 604 800 seconds (7 days) |
| Problems listed | 100 |

1 MB is 1 048 576 bytes. A format may set lower limits, never higher ones.

- **Names of members**: letters, digits, space and `. _ -`; at most three folders and 100 characters a part; every part starts with a letter, a digit or `_`; no `..`, no backslash. No name twice, capitals or not.
- The list at the end of the ZIP and the header of each member must agree. Members must not overlap.
- Limits hold for what really comes out, not for what the header says.
- JSON: no key twice in one object, no number that is not finite. Texts hold no control characters but newline and tab.
- Pictures: the header must be readable and be what the ending says. They are decoded only when shown.
- Clips: the whole structure is followed. The length is that of the headers and of the frames themselves, the picture size that of the headers and of the video stream. An MP4 has one video track of H.264 (`avc1`, `avc3`), its data in the file, not in fragments. A WebM has one track, VP9 or AV1, without packing, locking or lacing, and says the size of every part but the whole. A clip that can't be followed is refused.
- **Nothing runs, nothing is fetched.** No scripts, no HTML: texts are shown as plain text. A `url` opens only when a person presses it, and its host is shown. Subtitles are drawn by our own renderer, without outside fonts.
- A file without `format` is refused in plain words, whatever else it holds.
- `beside`: a plain name without `/`, `\` or `:` that does not start with a dot. It is looked for in the same folder only, as an ordinary file, not a link, inside the library, and checked by the usual rules for media. Someone who may not see that file does not learn that it is there.
- A server reads the manifest, and a member only when it is asked for. It never holds the whole file in memory.

### What happens with a bad file

1. **The file is refused** when the archive, a name, a limit, the JSON, `format` or `version` is wrong. Every problem is listed with its place.
2. **One entry is set aside** when only that entry is wrong: an end before its start, a wrong type, an id used twice, a member that is missing. The rest is used. The entry is kept as it was, saved in its place, and listed by `check`. An editor gives the reason in plain words, shows the entry's text as it is, and deletes it only when the person says so.
3. If anything in `filters`, `safety` or a disc title that is not to be shown is set aside, the reader says so where it matters: "One filter in this file can't be read." It never acts as if all were well.
4. A writer refuses to write a new entry that is wrong.

## 6. Unknown things

- An unknown **key** at any level is ignored and kept.
- An unknown **word** (a type, kind, role, category, action) never makes an entry wrong. The reader ignores the entry, or does the harmless thing the format names. It is kept.
- An unknown segment type is only marked, never skipped. An unknown filter category is shown by its label and is off. An unknown filter action counts as `warn`.
- Kept means: the same key, value and order. A file opened and saved without a change has the same manifest but for `record`.
- An id that names nothing is ignored, kept and reported.
- `check` reports unknown keys and words as hints, not as errors, with the nearest known one: "`intor`: did you mean `intro`?"
- A tool's own words start with `x-`. Its own data goes under `extensions`, as `tool.key`.
- After the first release the formats change only by adding. `version` rises only when an old reader would do harm. A newer file is read for what is known, and a writer never lowers its version.

## 7. Languages

`language` is the language of the file's own words. `translations` has them in others:

```json
"language": "en",
"segments": [ { "id": "s3", "type": "custom", "start": 2710, "end": 2745, "label": "Dream" } ],
"translations": { "de": { "entries": { "s3": { "label": "Traum" } }, "details": { "title": "Laternenberg" } } }
```

The nearest language wins: the same tag, then the same language, then the file's own. A title, tagline or overview that the nearest doesn't have is looked for in the next nearest. Tags are written in their usual form (`ger` is `de`, `pt_br` is `pt-BR`). The server uses a `.wittyinfo`'s or a `.wittyaudio`'s translations of the title, tagline and overview (on the title's page; the title in search too) and of the entries' texts that playing shows; the rest is kept. Someone's languages are those their device asks for, or the server's when it is set to one.

## 8. The crate

`crates/witty-format` reads and writes version 2, without a web server, a database or FFmpeg. The server and the `wittyinfo` program use it.

| Module | Does |
| --- | --- |
| `archive`, `limits`, `names`, `json` | the ZIP and its limits, member and `beside` names, strict reading that keeps order |
| `check` | problems, entries set aside and hints, by each format's schema |
| `file` | open (manifest only, members on request), change, save |
| `fit`, `cut` | `sha256-headtail-v1` and the length: which cut it is; the marks on that cut's clock |
| `picture` | pictures without what a camera wrote in them |
| `clip` | a clip's limits, and clips without what a camera wrote in them |
| `share` | the copy to share, and the sentence that says what is in it |
| `info`, `audio` | typed views on the manifest |
| `convert` | NFO, skip file, EDL, chapters, LRC and ReplayGain in; NFO, skip file and LRC out |

- The manifest stays a JSON map with its order. The typed views read from it and write single entries into it. That is what keeps unknown things.
- A format is a small record: its name, folders with their limits, its list of versions (`cuts`, or `versions`) and its table of fields. `.wittyplay` is one more record. It has a folder `saves/`: only the game's own saves (battery memory, memory card), each tied to a version, added by the person, and in a person's own copy their save states (wittyplay-2.md). A patch is never inside: it is named with `beside` and its checksum, with the checksum of the base and, if known, of the result, and an order; it is applied to a copy at start. The container never accepts a game, a BIOS file or a key: `wittyplay` allows no other members at all.
- One family of icons: a page with our corner and a small drawing inside (film frame, note, controller). They are told apart by shape, never by colour alone, and must read at 16 px.
- The two schemas each stand alone, so shared parts are in both. A test compares them.
- `x-status` and `x-known` are our own keywords. Validators ignore them; some want to be told.

## 9. Not built yet

The sheet before sharing, `disc-structure-v1`, merging, `sound-bands-v1`, TTML and cue sheets, signatures, WittyPlay reading `.wittyplay` 2, and the program `witty-format`.
