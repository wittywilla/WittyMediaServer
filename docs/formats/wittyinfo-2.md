<!-- SPDX-License-Identifier: CC0-1.0 -->

# .wittyinfo, version 2

The companion of a film, an episode, a season, a show or a disc. It shares its container, matching, trust, privacy, limits and rules for unknown things with its sisters: read [container-2.md](container-2.md) first. Schema: [wittyinfo-2.schema.json](wittyinfo-2.schema.json). Licence: CC0-1.0.

**used** means the server or a player acts on it today; **kept** means it is only stored.

## Where it lies

| For | Name | `scope` |
| --- | --- | --- |
| A film or episode | the video's name with `.wittyinfo` for its ending | `item` |
| A disc, image or folder | the image's or folder's name with `.wittyinfo` | `item` |
| A season | `seasonNN.wittyinfo` in the show's folder, or `season.wittyinfo` in its own | `season` |
| A show | `show.wittyinfo` in the show's folder | `show` |

An episode's own file beats the season's, which beats the show's. Season and show files hold no `cuts`, `chapters`, `filters`, `safety` or `disc`.

## A small example

```json
{
  "format": "wittyinfo",
  "version": 2,
  "scope": "item",
  "language": "en",
  "work": { "kind": "film", "title": "Lantern Hill", "year": 2031, "ids": { "imdb": "tt0000000" } },
  "cuts": [ { "id": "cinema", "kind": "cinema", "duration": 6312.48,
    "fingerprints": [ { "kind": "sha256-headtail-v1", "value": "9f2c" } ] } ],
  "record": { "updated": "2026-12-24T18:00:00Z", "license": "CC0-1.0",
    "makers": [ { "id": "m1", "kind": "person", "name": "Wren" } ] },
  "segments": [
    { "id": "s1", "type": "intro", "start": 45, "end": 90, "origin": { "how": "checked", "by": "m1" } },
    { "id": "s2", "type": "credits", "start": 6130, "end": 6250 },
    { "id": "s3", "type": "postcredits", "start": 6250, "end": 6300 }
  ],
  "absent": [ "recap" ],
  "chapters": [ { "id": "c1", "title": "The gate", "start": 0 }, { "id": "c2", "title": "Rain", "start": "12:00", "thumbnailAt": 725 } ],
  "filters": [ { "id": "f1", "category": "violence", "level": 2, "start": 3020, "end": 3044, "action": "blur",
    "areas": [ { "x": 0.4, "y": 0.2, "width": 0.3, "height": 0.5 } ] } ],
  "safety": [ { "id": "w1", "kind": "flashing", "level": 3, "start": 4100, "end": 4112, "flashesPerSecond": 8 } ],
  "pictures": [ { "id": "p1", "role": "poster", "file": "images/poster.jpg", "alt": "A lantern on a dark hill" } ],
  "playback": { "startAt": 8, "audioLanguage": "en", "subtitleMode": "forced" }
}
```

## Top level

| Field | What it is | Status |
| --- | --- | --- |
| `format` (required) | Always the first key. | used |
| `version` (required) | The version of the format: 2. Always the second key. | used |
| `scope` | What the file is for. Default `item`. Known: `item`, `season`, `show`. | used |
| `id` | A random id of this file (UUID), kept when it is edited. | kept |
| `language` | The language of the file's own words. | kept |
| `work` | Which work it belongs to. | kept |
| `cuts` | The cuts it knows, the base cut first. The one that fits the media is used. | used |
| `record` | Who made it, from what. | kept |
| `origins` | Who says so, for single fields: by JSON Pointer, such as "/details/overview". | kept |
| `details` | Corrected details. | used |
| `people` | People and groups named anywhere in the file. | kept |
| `credits` | Who did what. | kept |
| `pictures` | Pictures. 32 for one role at most, but any number for `person`, `chapter` and `title`. | used |
| `clips` | Short silent videos. | kept |
| `chapters` | Chapters or scenes. They replace the media's own chapters. | used |
| `playback` | How it plays best. | used |
| `related` | Works that go with it. | kept |
| `season` | The season number, in a season's file. | used |
| `segments` | Parts to skip or know about. | used |
| `absent` | Segment types it has none of: nothing else may guess one. | used |
| `filters` | Content someone may not want. | kept |
| `filterSets` | Ready choices. | kept |
| `safety` | Safety marks. | kept |
| `access` | Accessibility. | kept |
| `subtitles` | Subtitle files. | kept |
| `appearances` | Who and what is there, by time. | kept |
| `commentaries` | Commentary as text by time. | kept |
| `trivia` | Facts. | kept |
| `orders` | Orders to watch in. | kept |
| `extras` | Trailers and extras beside the film. | kept |
| `disc` | What is on the disc. | kept |
| `image` | The picture. | kept |
| `sound` | The sound. | kept |
| `live` | For channels. | kept |
| `ambience` | Colours for lights. | kept |
| `notes` | Free text. | kept |
| `translations` | The file's words in other languages: title, tagline, overview and what playing names. | used |
| `extensions` | A tool's own data under its own name (`tool.key`). Kept, never used, left out of a copy to share. | kept |

## Segments

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, unique in the whole file. | kept |
| `start` (required) | Where it starts. | used |
| `end` | Where it ends. Left out: the end of the video. | used |
| `cut` | The cut whose clock the times are on. Left out: the base cut. | used |
| `label` | What to call it. Used on `custom`. | used |
| `note` | Free text. | kept |
| `origin` | Who or what says so. | kept |
| `type` (required) | What it is. The first seven are used, the others kept. Known: `intro`, `recap`, `credits`, `preview`, `postcredits`, `commercial`, `custom`, `studio`, `sponsor`, `intermission`, `black`, `silence`. | used |
| `action` | Offer a button (the default), skip by itself if the viewer allows it, or only mark it (the default for `postcredits` and for a type the reader does not know). Known: `button`, `auto`, `mark`. | used |

- One of each: `intro`, `recap`, `credits`, `preview`, `postcredits`. The first counts, for `credits` the last. Any number of the others.
- `absent` settles a type: nothing else may guess it.
- With a `postcredits`, skipping the credits lands on it.
- What wins, for each type: the video's own file, times set by hand on the server, `.skip.json`, EDL, the season's file, the show's file, chapter names, what was found by ear.

## Chapters

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, unique in the whole file. | kept |
| `start` (required) | Where it starts. | used |
| `end` | Where it ends. Left out: where the next one starts. | kept |
| `cut` | The cut whose clock the times are on. Left out: the base cut. | used |
| `label` | What to call it. | kept |
| `note` | Free text. | kept |
| `origin` | Who or what says so. | kept |
| `title` (required) | Its name. | used |
| `kind` | What sort. Default `chapter`. Known: `chapter`, `scene`, `track`, `part`. | kept |
| `thumbnailAt` | The moment to picture it by. Default: its start. | used |
| `picture` | A picture to show instead. | kept |
| `description` | What happens. | kept |
| `links` | Addresses that go with it. | kept |
| `people` | Who is in it, or who reads it. | kept |
| `pregapStart` | Where the gap before a track starts. | kept |
| `hidden` | Left out of lists; kept as a mark. | kept |

What the player shows as Scenes. With at least one, they replace the video's own chapters.

## Details

| Field | What it is | Status |
| --- | --- | --- |
| `title` | The title. | used |
| `originalTitle` | The title in its own language. | kept |
| `sortTitle` | The title to sort by. | used |
| `edition` | The edition. | kept |
| `year` | The year. | used |
| `releaseDate` | When it came out. | kept |
| `overview` | What it is about. | used |
| `tagline` | One line. | used |
| `genres` | Genres. | used |
| `tags` | Tags. | kept |
| `languages` | The languages spoken or sung. | kept |
| `countries` | Where it was made. | kept |
| `links` | Addresses to read more. | kept |
| `contentRating` | The age rating. | used |
| `studios` | Studios. The server uses the first. | used |
| `collection` | The collection it is in. | kept |
| `episodeKind` | How an episode counts. Known: `canon`, `filler`, `mixed`, `recap`. | kept |

Who took part is in `people` (names, pictures, ids) and `credits` (role, character).

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Their id. | kept |
| `name` (required) | Their name. | kept |
| `sortName` | The name to sort by. | kept |
| `picture` | A picture in `pictures`. | kept |
| `ids` | Their ids. | kept |
| `about` | A few words. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id. | kept |
| `person` (required) | A person in `people`. | kept |
| `role` (required) | What they did. Known: `actor`, `voice`, `director`, `writer`, `producer`, `composer`, `lyricist`, `performer`, `featured`, `singer`, `instrument`, `engineer`, `mixer`, `narrator`, `author`, `host`, `guest`, `translator`. | kept |
| `character` | Whom they play. | kept |
| `instrument` | What they play. | kept |
| `note` | Anything more. | kept |

## Pictures

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `role` (required) | What it is for. Our picture chooser offers `poster`, `backdrop`, `logo` and `banner`; the others are kept. Known: `poster`, `backdrop`, `logo`, `thumb`, `banner`, `clearart`, `disc`, `square`, `front`, `back`, `artist`, `label`, `sleeve`, `booklet`, `person`, `chapter`, `title`, `map`. | used |
| `file` (required) | The member. | used |
| `language` | The language of the words on it. | kept |
| `alt` | What it shows, for people who do not see it. | kept |
| `colours` | Its main colours, the strongest first. | kept |
| `source` | A source in `record.sources`. | kept |
| `license` | Its licence. | kept |

## Playback

| Field | What it is | Status |
| --- | --- | --- |
| `startAt` | Where the first play starts. | used |
| `volumeDb` | Louder or quieter by this much. | kept |
| `audioLanguage` | The sound to choose. | used |
| `subtitleLanguage` | The subtitles to choose. | used |
| `subtitleMode` | When to show them. Known: `off`, `forced`, `always`. | used |
| `aspectRatio` | The shape, for a file that says it wrong. | kept |

`volumeDb` and `aspectRatio` reach the web player in the server's answer, but it does nothing with them for video. So they are kept.

## Filters and safety marks

A **filter** is about taste. The file says what is there; each person's settings say what is done.

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, unique in the whole file. | kept |
| `start` (required) | Where it starts. | kept |
| `end` (required) | Where it ends. | kept |
| `cut` | The cut whose clock the times are on. Left out: the base cut. | kept |
| `label` | What to call it. | kept |
| `note` | Free text. | kept |
| `origin` | Who or what says so. | kept |
| `category` (required) | What it is. Known: `violence`, `blood`, `language`, `nudity`, `sex`, `drugs`, `frightening`, `discrimination`, `self-harm`, `other`. | kept |
| `level` | 1 mild, 2 moderate, 3 strong. Left out: not said. | kept |
| `action` | What the file suggests. The viewer decides. Known: `skip`, `mute`, `blur`, `warn`. | kept |
| `areas` | What to blur, by time. Left out: the whole picture. | kept |
| `hideSubtitles` | Hide the subtitles too while it is muted. | kept |

`filterSets` are ready choices, "For ages 10 and up":

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `label` (required) | What to call it. | kept |
| `age` | For this age and up. | kept |
| `rules` (required) | The rules. | kept |

Each rule has a `category`, a `level` from which it holds, and an `action`. A set never changes anyone's settings by itself, and never loosens a child's limit.

A **safety mark** is about harm. It is not hidden behind the filters' settings.

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, unique in the whole file. | kept |
| `start` | Where it starts. Left out: somewhere in the film. | kept |
| `end` | Where it ends. Left out: see the text. | kept |
| `cut` | The cut whose clock the times are on. Left out: the base cut. | kept |
| `label` | What to call it. | kept |
| `note` | Free text. | kept |
| `origin` | Who or what says so. | kept |
| `kind` (required) | What it is. Known: `flashing`, `loud-jump`, `shaky-camera`, `needles`, `animal-harm`, `choking-sounds`, `spiders`, `heights`. | kept |
| `level` | 1 mild, 2 moderate, 3 strong. | kept |
| `flashesPerSecond` | Measured flashes a second. | kept |
| `area` | The part of the picture that flashes. | kept |
| `spoiler` | The label gives something away. | kept |

- The server sends filters with every playback today. No player acts on them, so filters are kept. Until one does, the UI must not promise that anything is filtered.
- When a player blurs: it covers the areas from the first box to the end, and blurs the whole picture if it can't do single parts.
- For `flashing`, a warning before playing, on a still black page with nothing counting down. Title "This film has flashing lights" (our title size; 40 px or more on a TV), under it "Some scenes flash, which can cause seizures." (body size). Buttons: "Dim those scenes" (focused), "Skip them", "Play as it is". If a program found it: "Found automatically." A film nobody checked gets no warning page and says in its details "Flashing: not checked". Wording and order are the same as the visualizer's warning wherever they overlap.
- `level` of a filter is what the player calls severity: 1, 2 or 3.
- Players do `mute` and `skip` first and `blur` later (no app blurs a part of the picture yet). The web player is getting off, warn, mute and skip per profile; filters become used when that has landed. `aspectRatio` and `volumeDb` stay kept.
- A mark found by a program says so. No mark at all never means "safe". The words are "Not checked".

## Accessibility

| Field | What it is | Status |
| --- | --- | --- |
| `tracks` | Tracks beside the video. | kept |
| `scripts` | Audio description as text, for a voice to read. | kept |
| `subtitleStyles` | Looks for subtitles. | kept |
| `dialogueGainDb` | A good boost for speech. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `kind` (required) | What it is. Known: `audio-description`, `sign-language`, `dialogue`. | kept |
| `beside` (required) | The file in the same folder. | kept |
| `language` | Its language, a sign language too. | kept |
| `label` | What to call it. | kept |
| `cut` | The cut it is timed for. | kept |
| `offset` | Seconds to start it later. | kept |
| `duckDb` | How far to turn the film down while it speaks. | kept |
| `place` | Where to show a sign language video. Known: `bottom-right`, `bottom-left`, `top-right`, `top-left`, `side`. | kept |

`scripts` are timed texts of kind `description-script`, read aloud by the device's voice. Easy-to-read subtitles are a subtitle of kind `easy-read`.

### Subtitle files

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | used |
| `file` | The member. | used |
| `beside` | A file in the same folder. | kept |
| `language` | Its language. | used |
| `label` | What to call it. | used |
| `kind` | What it is for. Default `full`. Known: `full`, `forced`, `sdh`, `easy-read`, `signs`, `commentary`, `karaoke`. | used |
| `style` | A style in `access.subtitleStyles`. | kept |
| `cut` | The cut it is timed for. | used |
| `offset` | Seconds to show it later. | kept |
| `source` | A source. | kept |
| `license` | Its licence. | kept |

A file in the item's own `.wittyinfo` (`file`, timed for the cut that plays) is offered while playing, with its `language`, `label` and `kind` (`forced`, `sdh` and `commentary` mark the track). `offset` is not applied yet.

### Styles

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `label` | What to call it. | kept |
| `size` | Against the usual size. | kept |
| `colour` | The letters. | kept |
| `background` | The box behind. | kept |
| `backgroundOpacity` | How solid the box is. | kept |
| `outline` | An outline. | kept |
| `place` | Where. Known: `bottom`, `top`. | kept |

### Timed texts

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `kind` (required) | What it is. Known: `transcript`, `book-text`, `description-script`, `commentary`. | kept |
| `language` | Its language. | kept |
| `label` | What to call it. | kept |
| `cut` | The cut whose clock it is on. | kept |
| `people` | Who speaks. | kept |
| `lines` | The lines, for a short text. | kept |
| `file` | A member with `{"lines": [...]}`, for a long one. | kept |
| `source` | A source. | kept |
| `license` | Its licence. | kept |

Used for commentary, description scripts and transcripts. A line:

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id. Needed when another text goes beside it. | kept |
| `start` | Where it starts. | kept |
| `end` | Where it ends. | kept |
| `text` (required) | The words. | kept |
| `speaker` | A person or character. | kept |
| `of` | The line in the first text it stands beside. | kept |

## Who and what is on screen

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, unique in the whole file. | kept |
| `start` (required) | Where it starts. | kept |
| `end` | Where it ends. Left out: see the text. | kept |
| `cut` | The cut whose clock the times are on. Left out: the base cut. | kept |
| `label` | What to call it. | kept |
| `note` | Free text. | kept |
| `origin` | Who or what says so. | kept |
| `kind` (required) | What. Known: `person`, `music`, `place`, `thing`. | kept |
| `person` | A person in `people`. | kept |
| `character` | Whom they play here. | kept |
| `work` | The song that plays. | kept |
| `by` | Who performs the song. | kept |
| `box` | Where in the picture. | kept |
| `spoiler` | It gives something away. | kept |

"Who is that?" shows what holds at this moment. An entry with `spoiler` is shown only after its `end`.

## Discs

One disc is one item in the library. Something on it is found by the item and the title number. `disc` gives those titles names, kinds, pictures and marks.

| Field | What it is | Status |
| --- | --- | --- |
| `kind` | What sort of disc. Known: `dvd`, `bluray`, `bluray-uhd`. | kept |
| `label` | The name on the disc. | kept |
| `number` | Which disc of a set. | kept |
| `total` | How many the set has. | kept |
| `fingerprints` | The disc's own: `disc-structure-v1`. | kept |
| `mainTitle` | The number of the title that is the film. | kept |
| `titles` | Its titles. Those left out are for the disc player to judge. | kept |
| `menu` | The menu, in words. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. One title number may have several entries. | kept |
| `number` (required) | The title number the disc player uses: the disc-wide title on a DVD, the playlist on a Blu-ray. | kept |
| `kind` (required) | What it is, in the server's class words. `menu`, `decoy`, `duplicate` and `stub` are not to be shown. Known: `main`, `play-all`, `episode`, `menu`, `decoy`, `part`, `duplicate`, `alternate`, `intro`, `stub`, `trailer`, `featurette`, `extra`. | kept |
| `title` | Its name. | kept |
| `season` | For an episode: its season. | kept |
| `episode` | For an episode: its number. | kept |
| `work` | The work it is, with its ids. | kept |
| `extraKind` | For an extra: what sort. Known: `trailer`, `teaser`, `making-of`, `deleted-scene`, `interview`, `short`, `bloopers`. | kept |
| `duration` | Its length. Also used to know the disc again. | kept |
| `picture` | A picture in `pictures`. | kept |
| `description` | What it shows. | kept |
| `start` | For an episode inside a longer title: where it starts. | kept |
| `end` | And where it ends. | kept |
| `firstChapter` | The same by chapter: the first. | kept |
| `lastChapter` | And the last. | kept |
| `segments` | Its own parts to skip, on the title's clock. | kept |
| `absent` | Segment types it has none of. | kept |
| `chapters` | Names for its chapters. | kept |
| `origin` | Who says so. A name read from the disc has `how: "disc"`; a person's wins. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, for a translation. | kept |
| `number` (required) | The chapter's number in the title. | kept |
| `title` | Its name. | kept |
| `picture` | A picture in `pictures`. | kept |
| `thumbnailAt` | Or the moment to picture it by, on the title's clock. | kept |
| `origin` | Who says so. | kept |

- **The file's own marks belong to the film**, that is to `mainTitle`: `segments`, `chapters`, `cuts` and the rest are on its clock. The main title's entry in `titles` has no `segments`. If it has, the top level wins.
- **Every other title has its own** `segments` and `chapters`, on its own clock from 0. A season's or a show's file still gives an episode its defaults.
- **An episode inside a longer title** has the same number as others and its own `id`, with `start` and `end`, or `firstChapter` and `lastChapter`. Its marks are on the clock of the whole title.
- `chapters` give names to chapters the disc has. They are found by number, so no time is needed.
- `menu`, `decoy`, `duplicate` and `stub` are not to be shown: never listed, never in Live TV, never in search. The kinds are the class words of the server's disc titles, one for one (`play-all` is its `playAll`), so nothing is lost either way. An episode keeps its `season` and `episode`; `extraKind` may say more about a `featurette` or an `extra`. A title the file doesn't name is judged by the disc's own module. "Not the main title" does not mean "extra".
- **Names**, in this order: one a person typed in this server, then the `.wittyinfo`'s, then the disc's own, then "Bonus feature 3". Blu-ray names in several languages all go into `translations`.
- An `extraKind` such as `deleted-scene` is given only if the disc or a person says so. The length alone does not say it.
- **Which disc**: `disc.fingerprints` with `disc-structure-v1`, else the numbers and lengths in `titles`. See container-2.md. If neither fits, nothing under `disc` is used, for the numbers would name other things.
- On a disc with episodes and no film there is no `mainTitle`, and no marks at the top level.
- Resume points and watched marks stay on the server. Never in here.
- Encrypted discs stay refused. The file changes nothing about that and says nothing about keys.
- Status: all kept. The disc modules keep names in their own store today (`disc.<item>.names`) and read no `.wittyinfo`.

```json
{
  "format": "wittyinfo", "version": 2,
  "work": { "kind": "disc", "title": "Lantern Hill", "year": 2031 },
  "disc": {
    "kind": "dvd", "label": "LANTERN_HILL", "mainTitle": 1,
    "fingerprints": [ { "kind": "disc-structure-v1", "value": "51ab" } ],
    "titles": [
      { "id": "t1", "number": 1, "kind": "main", "title": "Lantern Hill", "duration": 6312.5,
        "chapters": [ { "number": 1, "title": "The gate" }, { "number": 2, "title": "Rain" } ] },
      { "id": "t2", "number": 4, "kind": "extra", "extraKind": "making-of", "title": "Building the hill", "duration": 1260,
        "picture": "p4", "segments": [ { "id": "t2s1", "type": "studio", "start": 0, "end": 9 } ] },
      { "id": "t3", "number": 5, "kind": "trailer", "title": "Trailer", "duration": 118, "origin": { "how": "disc" } },
      { "id": "t4", "number": 7, "kind": "episode", "season": 1, "episode": 1, "title": "The well", "firstChapter": 1, "lastChapter": 6 },
      { "id": "t5", "number": 7, "kind": "episode", "season": 1, "episode": 2, "title": "The mill", "firstChapter": 7, "lastChapter": 12 },
      { "id": "t6", "number": 9, "kind": "decoy", "duration": 6312.5 }
    ],
    "menu": [ { "label": "Play", "title": "t1" }, { "label": "Extras", "items": [ { "label": "Building the hill", "title": "t2" } ] } ]
  },
  "pictures": [ { "id": "p4", "role": "title", "file": "images/titles/04.jpg" } ]
}
```

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id. | kept |
| `label` (required) | What it says. | kept |
| `title` | The entry of `disc.titles` it plays. | kept |
| `chapter` | From this chapter. | kept |
| `items` | What is under it, 6 deep at most. | kept |

## Extras, orders, trivia

Extras that are files of their own:

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `kind` (required) | What it is. Known: `trailer`, `teaser`, `making-of`, `deleted-scene`, `interview`, `short`, `bloopers`. | kept |
| `title` | Its title. | kept |
| `beside` (required) | The file in the same folder. | kept |
| `duration` | Its length. | kept |
| `language` | Its language. | kept |
| `picture` | A picture in `pictures`. | kept |
| `description` | What it shows. | kept |

What to watch before and after is in `related`:

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id. | kept |
| `relation` (required) | How the other work goes with this one. Known: `watch-before`, `watch-after`, `story-before`, `story-after`, `remake-of-this`, `original-of-this`, `spin-off`, `same-world`. | kept |
| `work` (required) | The other work. | kept |
| `start` | Where in this work. | kept |
| `end` | Until where. | kept |
| `theirStart` | Where in the other work. | kept |
| `note` | Why. | kept |
| `origin` | Who says so. | kept |

A show's orders:

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `kind` (required) | Which. Known: `aired`, `story`, `disc`, `recommended`. | kept |
| `label` | What to call it. | kept |
| `items` (required) | The steps. | kept |

An item of an order has `season` and `episode`, or another `work`, and a `note`. Trivia has `text`, `spoiler` and, if it belongs to a moment, `start` and `end`.

## Picture and sound

| Field | What it is | Status |
| --- | --- | --- |
| `shapes` | Its shape by time. | kept |
| `stereo` | How a 3D picture is packed. Known: `sbs`, `sbs-half`, `tab`, `tab-half`, `mvc`. | kept |
| `swapEyes` | The eyes are the wrong way round. | kept |
| `projection` | For VR. Known: `flat`, `180`, `360`, `fisheye`. | kept |
| `black` | How bright the film's black is, for bars that match. | kept |
| `colourNotes` | Notes on the colours. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, unique in the whole file. | kept |
| `start` (required) | Where it starts. | kept |
| `end` | Until when. Left out: the next one. | kept |
| `cut` | The cut whose clock the times are on. Left out: the base cut. | kept |
| `label` | What to call it. | kept |
| `note` | Free text. | kept |
| `origin` | Who or what says so. | kept |
| `ratio` (required) | The shape of what is shown inside the bars. | kept |
| `crop` | The black bars (`top`, `bottom`, `left`, `right`), as parts of the height and width. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `loudness` | The whole film. | kept |
| `scenes` | By scene. | kept |
| `bestTracks` | The best tracks. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `integratedLufs` | The whole. | kept |
| `rangeLu` | The range. | kept |
| `truePeakDb` | The true peak, in dBTP. | kept |
| `dialogueLufs` | Speech alone. | kept |

A best track has a `language`, `kind`, `channels`, `title` and `why`.

## Live TV

Follows `shared/TV.md` part D. Bumpers and Up next follow the rules of WittyTV; the file only says where the film leaves room.

| Field | What it is | Status |
| --- | --- | --- |
| `breaks` | Good places for a break. | kept |
| `bumpers` | Good places for a bumper. | kept |
| `upNextFrom` | From when an "Up next" may show. | kept |
| `keepClear` | No logo, strip or banner here. | kept |

- A break has a `start`, a `quality` from 0 to 1, and an `end` if any moment in between will do.
- `keepClear` means no logo, strip or banner, in the whole picture or in `areas`. Subtitles stay clear by the player's own rule.

## Lights

| Field | What it is | Status |
| --- | --- | --- |
| `cut` | The cut whose clock it is on. | kept |
| `steps` | The steps. | kept |
| `file` | A member with `{"steps": [...]}`. | kept |

A step has `start`, `colours` from left to right, `brightness` and `fade`. A player never changes lights faster than twice a second, whatever the file says, and not at all during a `flashing` mark.

## From and to other formats

Every import and export returns a list of what was lost, and the UI shows it. Import never replaces what the file already says.

| Format | Import | Export | Lost |
| --- | --- | --- | --- |
| **NFO** (film, episode, show) | title, original and sort title, year, date, plot, tagline, genres, tags, age rating, studios, countries, collection, ids, actors and crew | the same | In: ratings and votes, watched state and play counts (on purpose), picture addresses, stream details, unknown elements. Out: all times, filters, chapters, translations, discs, `alt`, origins. Several studios and tags stay. |
| **EDL** (`start end type`) | 3 and 0 become `commercial`; 1 becomes a filter `other` with `mute`; 2 becomes a chapter at its second time; words (`intro`, `recap`, `credits`) become segments | intro, recap, credits and commercial with their word; filters with `mute` as 1; chapters as 2 | In: the difference between cut (0) and advert (3) stays only in `note`; frame numbers without a known frame rate. Out: labels of chapters, categories, levels, blur, ids. Today's reader drops 1 and 2. |
| **Skip file** (`.skip.json`) | `intro`, `recap`, `credits`, `commercials`, with labels | the same | Out: every other type, `action`, notes, origins, all but one intro and recap. |
| **Chapters** (Matroska XML, FFmpeg metadata, those in the video) | name, start, end, language | name, start, end, one language | In: nested chapters become one list; ordered chapters do not become a cut; ids. Out: pictures, descriptions, people. FFmpeg metadata has one language. |
| **Chapter names on a disc** | into `disc.titles[].chapters` by number, `how: "disc"` | none | |
| **Subtitles** | the file as it is | the file as it is, language and kind in its name | Out: `label`, `style`, `offset` (ask first, then write it into the times). |

Times are kept to the millisecond. A Matroska time finer than that is rounded.
