<!-- SPDX-License-Identifier: CC0-1.0 -->

# .wittyaudio, version 2

The companion of a song, an album, an artist, an audiobook, a podcast or a radio station. It shares its container, matching, trust, privacy, limits and rules for unknown things with its sisters: read [container-2.md](container-2.md) first. Schema: [wittyaudio-2.schema.json](wittyaudio-2.schema.json). Licence: CC0-1.0.

**used** means the server or a player acts on it today; **kept** means it is only stored.

**What is used today, honestly.** Little: how loud a song or album is, where a song starts, its volume, and the check of length and fingerprint, and a song's lyrics: the words sung, their line and word times, and "no words", and the title, tagline and overview of a song or album in other languages. They come before an `.lrc`, the tags and online. Voices, sides, background lines, translations and pronunciations are kept and not shown yet. Tags and covers are not read from the file yet.

## Where it lies

| For | Name | `scope` |
| --- | --- | --- |
| A song, or an audiobook or podcast episode in one file | the file's name with `.wittyaudio` for its ending | `song`, `audiobook`, `podcast-episode` |
| An album, or an audiobook in several files | `album.wittyaudio` in its folder | `album`, `audiobook` |
| An artist | `artist.wittyaudio` in the artist's folder | `artist` |
| A podcast | `podcast.wittyaudio` in its folder | `podcast` |
| A station | `<name>.wittyaudio` | `station` |

A song's file beats the album's, which beats the tags. An audiobook in several files has one `album.wittyaudio` for what all share and one file beside each part for times. Read today: beside the song, and `album.wittyaudio`.

## A small example

```json
{
  "format": "wittyaudio",
  "version": 2,
  "scope": "song",
  "language": "ja",
  "work": { "kind": "song", "title": "Kawa no Hikari", "ids": { "isrc": "GBAAA2600001" } },
  "cuts": [ { "id": "album", "kind": "album", "duration": 211.4 } ],
  "details": { "title": "Kawa no Hikari", "artists": [ "The Paper Foxes" ], "track": 3 },
  "people": [ { "id": "aki", "name": "Aki Example" }, { "id": "ren", "name": "Ren Example" } ],
  "credits": [ { "person": "aki", "role": "singer" }, { "person": "ren", "role": "composer" } ],
  "lyrics": [
    { "id": "words", "kind": "words", "language": "ja",
      "voices": [ { "id": "a", "person": "aki", "side": "left" }, { "id": "b", "person": "ren", "side": "right" } ],
      "lines": [
        { "id": "l1", "start": 12.5, "end": 15, "text": "川の光", "voices": [ "a" ],
          "syllables": [ { "start": 12.5, "text": "川" }, { "start": 13.1, "text": "の" }, { "start": 13.4, "text": "光" } ] },
        { "id": "l2", "start": 14, "end": 16, "text": "ああ", "voices": [ "b" ], "background": true }
      ] },
    { "id": "roman", "kind": "pronunciation", "language": "ja-Latn", "of": "words",
      "lines": [ { "of": "l1", "text": "kawa no hikari", "syllables": [ { "start": 12.5, "text": "kawa " }, { "start": 13.1, "text": "no " }, { "start": 13.4, "text": "hikari" } ] } ] },
    { "id": "english", "kind": "translation", "language": "en", "of": "words",
      "lines": [ { "of": "l1", "text": "Light on the river" } ] }
  ],
  "music": { "bpm": 92, "key": "A minor", "grid": [ { "start": 0.42, "bpm": 92, "beatsPerBar": 4 } ],
    "sections": [ { "id": "v1", "kind": "verse", "start": 12.5 } ], "chords": [ { "start": 12.5, "chord": "Am7" } ] },
  "loudness": { "track": { "integratedLufs": -9.4, "truePeakDb": -0.3, "samplePeak": 0.96 } },
  "mix": { "mixIn": 8, "mixOut": 200, "fadeOut": 4 }
}
```

## Top level

| Field | What it is | Status |
| --- | --- | --- |
| `format` (required) | Always the first key. | used |
| `version` (required) | The version of the format: 2. Always the second key. | used |
| `scope` | What the file is for. Default `song`. Known: `song`, `album`, `artist`, `audiobook`, `podcast`, `podcast-episode`, `station`. | used |
| `id` | A random id of this file (UUID), kept when it is edited. | kept |
| `language` | The language of the file's own words. | kept |
| `work` | Which work it belongs to. | kept |
| `cuts` | The cuts it knows, the base cut first. The one that fits the media is used. | used |
| `record` | Who made it, from what. | kept |
| `origins` | Who says so, for single fields: by JSON Pointer, such as "/details/overview". | kept |
| `details` | Corrected details. | kept |
| `people` | People and groups named anywhere in the file. | kept |
| `credits` | Who did what. | kept |
| `pictures` | Pictures. 32 for one role at most, but any number for `person`, `chapter` and `title`. | kept |
| `clips` | Short silent videos. | kept |
| `chapters` | Chapters or scenes. They replace the media's own chapters. | kept |
| `playback` | How it plays best. | used |
| `related` | Works that go with it. | kept |
| `lyrics` | The words. | used |
| `music` | Beats, chords, sections. | kept |
| `loudness` | Loudness. | used |
| `mix` | Joining songs. | kept |
| `look` | How to show it. | kept |
| `voiceRemoval` | For karaoke. | kept |
| `skips` | Parts to skip. | kept |
| `texts` | Transcripts, or a book's text by time. | kept |
| `characters` | People in a book. | kept |
| `narration` | Narrators by part. | kept |
| `station` | A radio station. | kept |
| `notes` | Free text. | kept |
| `translations` | The file's words in other languages. | used: the title, tagline and overview |
| `extensions` | A tool's own data under its own name (`tool.key`). Kept, never used, left out of a copy to share. | kept |

## Details, people, credits

| Field | What it is | Status |
| --- | --- | --- |
| `title` | The title. | kept |
| `originalTitle` | The title in its own language. | kept |
| `sortTitle` | The title to sort by. | kept |
| `edition` | The edition. | kept |
| `year` | The year. | kept |
| `releaseDate` | When it came out. | kept |
| `overview` | What it is about. | kept |
| `tagline` | One line. | kept |
| `genres` | Genres. | kept |
| `tags` | Tags. | kept |
| `languages` | The languages spoken or sung. | kept |
| `countries` | Where it was made. | kept |
| `links` | Addresses to read more. | kept |
| `artists` | The artists, as shown. | kept |
| `album` | The album. | kept |
| `albumArtist` | The album's artist. | kept |
| `track` | The track number. | kept |
| `trackTotal` | How many tracks. | kept |
| `disc` | The disc number. | kept |
| `discTotal` | How many discs. | kept |
| `publisher` | The label or publisher. | kept |
| `moods` | Moods. | kept |
| `explicit` | Strong words. | kept |
| `compilation` | By several artists. | kept |
| `series` | A book's series. | kept |
| `seriesNumber` | Which book of it. | kept |
| `abridged` | A shortened reading. | kept |
| `season` | A podcast's season. | kept |
| `episode` | A podcast's episode. | kept |
| `biography` | An artist's life. | kept |

`people` and `credits` are the same as in a `.wittyinfo`: roles such as `singer`, `featured`, `composer`, `lyricist`, `instrument` (with `instrument`), `mixer`, `narrator`, `host`.

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `role` (required) | What it is for. Known: `poster`, `backdrop`, `logo`, `thumb`, `banner`, `clearart`, `disc`, `square`, `front`, `back`, `artist`, `label`, `sleeve`, `booklet`, `person`, `chapter`, `title`, `map`. | kept |
| `file` (required) | The member. | kept |
| `language` | The language of the words on it. | kept |
| `alt` | What it shows, for people who do not see it. | kept |
| `colours` | Its main colours, the strongest first. | kept |
| `source` | A source in `record.sources`. | kept |
| `license` | Its licence. | kept |

## Lyrics

One entry for the words, and one for each text beside them.

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `kind` (required) | The words sung, or a text beside them. Known: `words`, `translation`, `pronunciation`. | kept |
| `language` | Its language. A pronunciation names its script: ja-Latn, zh-Latn. | kept |
| `of` | The `words` it goes beside. | kept |
| `voices` | The singers. | kept |
| `lines` | The lines. | kept |
| `file` | A member with `{"lines": [...]}`. | kept |
| `plain` | The words without times. | kept |
| `cut` | The version it is timed for. | kept |
| `source` | A source. | kept |
| `license` | Its licence. | kept |
| `origin` | Who says so. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `person` | A person in `people`. | kept |
| `label` | Or a name to show. | kept |
| `side` | Where its lines stand in a duet. Known: `left`, `right`, `centre`. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id. Needed when a translation or pronunciation goes beside it. | kept |
| `start` | When it starts. | kept |
| `end` | When it ends. Left out: the next line's start. | kept |
| `text` (required) | The words. | kept |
| `voices` | Who sings it. Left out: the first voice. | kept |
| `background` | Background voices, shown smaller. May overlap the line before. | kept |
| `syllables` | The parts by time. Joined, they are `text`. | kept |
| `of` | In a second text: the line it stands beside. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `start` (required) | When it is sung. | kept |
| `end` | Until when. Left out: the next one's start. | kept |
| `text` (required) | The letters, with the space after them if a word ends here. | kept |

- `syllables` joined give exactly `text`. A word ends where a piece ends with a space. For writing without spaces every piece may be a character. This is how the player's own `LyricsWord` works today.
- A second text stands beside a line by `of`. It takes that line's times and needs `start` only if it differs. It may have syllables of its own.
- Lines are in order of `start`. Lines of several voices may overlap, and several lines may be current at once.
- A syllable may have an `end`, for a pause after it. Without one it lasts to the next.
- In the player's API this is: `LyricsWord.endMs` (optional), on `LyricsLine` `voices` (a list) and `background`, a `voices` list at the top with `id`, `name` (the label, or the person's name) and `side`, and on each line its translation and its pronunciation, the pronunciation with word times of its own when it fills along.
- `background` is a line of its own. A player that can't show two lines at once leaves it out.
- No words to sing: an entry of kind `words` without `lines`, `file` and `plain`. That is "instrumental".
- Words sung again are written again. Nothing refers to a chorus.
- Long texts go into `data/`: `{"lines": [ ... ]}`, with the lines as above. Writers do that from 200 lines on, so that a scan stays quick.
- A person's own shift of the lyrics stays on the server.
- Lyrics belong to someone. They have a `source` and a `license`, and are left out of a copy to share unless ticked.

## How the song is built

| Field | What it is | Status |
| --- | --- | --- |
| `bpm` | Its speed. | kept |
| `key` | Its key. | kept |
| `grid` | The beat. A new entry where the speed or the bar changes. | kept |
| `beats` | Every beat, for music without a steady one. | kept |
| `keyChanges` | Other keys later on. | kept |
| `chords` | Chords. | kept |
| `sections` | Verse, chorus and so on. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `start` (required) | The first beat. | kept |
| `bpm` (required) | Beats a minute. | kept |
| `beatsPerBar` | Beats in a bar. Default 4. | kept |
| `beatUnit` | The note that is one beat. Default 4. | kept |
| `firstBeat` | Which beat of the bar comes first. Default 1. | kept |

A new `grid` entry starts where the speed or the bar changes. A beat is at `start + n * 60 / bpm`. `beats` is for music without a steady one, and wins over `grid`.

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, unique in the whole file. | kept |
| `start` (required) | Where it starts. | kept |
| `end` | Where it ends. Left out: the next one. | kept |
| `cut` | The cut whose clock the times are on. Left out: the base cut. | kept |
| `label` | What to call it. | kept |
| `note` | Free text. | kept |
| `origin` | Who or what says so. | kept |
| `kind` (required) | Which. Known: `intro`, `verse`, `pre-chorus`, `chorus`, `post-chorus`, `bridge`, `solo`, `break`, `drop`, `outro`. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `start` (required) | From when. | kept |
| `end` | Until when. Left out: the next one. | kept |
| `chord` (required) | Such as Am7 or C/E. N is none. | kept |

## Loudness

| Field | What it is | Status |
| --- | --- | --- |
| `track` | The song. | used |
| `album` | The album. | used |

| Field | What it is | Status |
| --- | --- | --- |
| `integratedLufs` | The whole. A reader turns it into a gain: -18 minus this. | used |
| `rangeLu` | The range. | kept |
| `truePeakDb` | The true peak, in dBTP. | kept |
| `samplePeak` | The highest sample, 1 being full scale. | used |

A player's gain is `-18 - integratedLufs` dB, held back so that the peak stays under full scale. -18 LUFS is the level of ReplayGain 2 and of our own measuring today. The file keeps the measured value, not the gain, so another level can be chosen.

## Joining songs

| Field | What it is | Status |
| --- | --- | --- |
| `trimStart` | Play from here. | kept |
| `trimEnd` | Play up to here. | kept |
| `fadeIn` | Seconds of fade at the start. | kept |
| `fadeOut` | Seconds of fade at the end. | kept |
| `mixIn` | By when a mix may have brought it in fully. | kept |
| `mixOut` | From when a mix may leave it. | kept |
| `joinsNext` | It runs into the next song: no gap and no crossfade. | kept |
| `delaySamples` | Samples the encoder put before the music. | kept |
| `paddingSamples` | Samples it put after. | kept |
| `sampleRate` | What those samples are counted at. | kept |

The order in time is `trimStart`, `mixIn`, `mixOut`, `trimEnd`. The crossfade and gapless play of our player go by the listener's settings and by nothing in the file.

## Looks

| Field | What it is | Status |
| --- | --- | --- |
| `art` | The cover's look, by the player's own names. Known: `square`, `circle`, `vinyl`, `cd`, `sleeve`, `polaroid`, `tilt`, `drift`, `deck`, `cassette`, `stack`. | kept |
| `canvas` | A clip to play behind or in place of the cover. | kept |
| `label` | The picture on the record's label. | kept |
| `sleeve` | The picture of the sleeve. | kept |
| `recordColour` | The colour of the record. | kept |
| `colours` | Colours for the background. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `role` (required) | What it is for. Known: `canvas`, `cover`, `backdrop`, `menu`. | kept |
| `file` (required) | The member. | kept |
| `alt` | What it shows. | kept |
| `still` | The picture shown instead when nothing should move. | kept |
| `flashing` | It has flashing light. Players then show the still. | kept |
| `source` | A source. | kept |
| `license` | Its licence. | kept |

The known words for `art` are the ids in `web/src/app/music/look.ts`. They stay as they are and are never shown; a reader that doesn't know one shows the square cover. The canvas is found by the server's own rules today, not in this file. A picture on the label and the sleeve is a picture with role `label` or `sleeve`. Someone who asked for less motion gets the `still`.

## Karaoke

| Field | What it is | Status |
| --- | --- | --- |
| `way` | The way. Known: `quick`, `quick-stronger`, `own-parts`. | kept |
| `voiceLevel` | How much voice to leave. | kept |
| `vocals` | A file of one's own with the voice, in the same folder. | kept |
| `instrumental` | One with the music. | kept |
| `note` | What is left to hear. | kept |

`vocals` and `instrumental` name files beside the song. No sound is ever inside.

## Other works

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id. | kept |
| `relation` (required) | How the other work goes with this one. Known: `sampled-here`, `samples-this`, `original-of-this`, `cover-of-this`, `remix-of-this`, `other-version`, `read-before`, `read-after`. | kept |
| `work` (required) | The other work. | kept |
| `start` | Where in this work. | kept |
| `end` | Until where. | kept |
| `theirStart` | Where in the other work. | kept |
| `note` | Why. | kept |
| `origin` | Who says so. | kept |

`cover-of-this` means: the other work is a cover of this song.

## Chapters, books, podcasts

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, unique in the whole file. | kept |
| `start` (required) | Where it starts. | kept |
| `end` | Where it ends. Left out: where the next one starts. | kept |
| `cut` | The cut whose clock the times are on. Left out: the base cut. | kept |
| `label` | What to call it. | kept |
| `note` | Free text. | kept |
| `origin` | Who or what says so. | kept |
| `title` (required) | Its name. | kept |
| `kind` | What sort. Default `chapter`. Known: `chapter`, `scene`, `track`, `part`. | kept |
| `thumbnailAt` | The moment to picture it by. Default: its start. | kept |
| `picture` | A picture to show instead. | kept |
| `description` | What happens. | kept |
| `links` | Addresses that go with it. | kept |
| `people` | Who is in it, or who reads it. | kept |
| `pregapStart` | Where the gap before a track starts. | kept |
| `hidden` | Left out of lists; kept as a mark. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, unique in the whole file. | kept |
| `start` (required) | Where it starts. | kept |
| `end` | Until when. Left out: the next one. | kept |
| `cut` | The cut whose clock the times are on. Left out: the base cut. | kept |
| `label` | What to call it. | kept |
| `note` | Free text. | kept |
| `origin` | Who or what says so. | kept |
| `person` (required) | The narrator. | kept |
| `character` | As whom. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Their id. | kept |
| `name` (required) | Their name. | kept |
| `readBy` | The narrator, in `people`. | kept |
| `about` | Who they are. | kept |
| `spoiler` | It gives something away. | kept |

- The text of a book beside its reading, and a transcript, are timed texts (`texts`), with the speaker for each line. The text of a book belongs to someone, as lyrics do.
- A podcast's chapters have pictures and `links`. A link opens only when pressed.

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

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id. Needed when another text goes beside it. | kept |
| `start` | Where it starts. | kept |
| `end` | Where it ends. | kept |
| `text` (required) | The words. | kept |
| `speaker` | A person or character. | kept |
| `of` | The line in the first text it stands beside. | kept |

## Radio

| Field | What it is | Status |
| --- | --- | --- |
| `slogan` | Its slogan. | kept |
| `place` | Where it is. | kept |
| `timeZone` | The time zone of the programme (IANA). | kept |
| `programmes` | What is on. | kept |

| Field | What it is | Status |
| --- | --- | --- |
| `id` (required) | Its id. | kept |
| `title` (required) | Its title. | kept |
| `days` | On which days. Left out: every day. Known: `mon`, `tue`, `wed`, `thu`, `fri`, `sat`, `sun`. | kept |
| `start` (required) | The time of day it starts, HH:MM. | kept |
| `end` (required) | The time it ends. Earlier than the start: the next day. | kept |
| `people` | The hosts. | kept |
| `picture` | A picture. | kept |
| `description` | What it is. | kept |

Logos are pictures with role `logo` or `square`. The address of the stream stays on the server: it can hold a key, and files name no outside place to fetch from.

## Parts to skip

| Field | What it is | Status |
| --- | --- | --- |
| `id` | Its id, unique in the whole file. | kept |
| `start` (required) | Where it starts. | kept |
| `end` (required) | Where it ends. | kept |
| `cut` | The cut whose clock the times are on. Left out: the base cut. | kept |
| `label` | What to call it. | kept |
| `note` | Free text. | kept |
| `origin` | Who or what says so. | kept |
| `type` (required) | What it is. Known: `silence`, `talking`, `advert`, `custom`. | kept |
| `action` | As for a film. Default `mark`. Known: `button`, `auto`, `mark`. | kept |

## From and to other formats

Every import and export returns a list of what was lost, and the UI shows it. Import never replaces what the file already says.

| Format | Import | Export | Lost |
| --- | --- | --- | --- |
| **LRC** | lines, `[offset:]` (worked into the times), a line with several times becomes several lines, `[ti:]`, `[ar:]`, `[al:]` into `details` if empty | lines by time | In: `[by:]` goes into `record.sources`; `[length:]` is only compared; lines without a time. Out: ends, voices, sides, background, translations, chords, sections. Times to 1/100 s where a program can't read 1/1000. |
| **Enhanced LRC** (`<mm:ss.xx>`) | word and syllable times; `v1:`, `F:`, `M:`, `D:` become voices | word times; voices as `v1:` if ticked | Out: the end of a syllable before a pause (written as an empty time mark if ticked), the rest as LRC. Today's reader drops the voices. |
| **TTML lyrics** | `p` and `span` with times, agents to `voices`, a background role to `background`, translations and pronunciations to entries of their own | the same | In: fonts, colours, regions, places on screen, frame and tick times are rounded to 1 ms. Out: chords, beats, sections, licences. TTML in other shapes is read as plain lines. |
| **Plain text** | `plain` | the words | Out: everything by time. |
| **ReplayGain** (tags) | gain to `integratedLufs = -18 - gain`; peak to `samplePeak` | the same way back | In: nothing for ReplayGain 2; for tags of the first ReplayGain the value is near, not the same, and says `program`. Out: range, true peak. An Opus gain counts from -23 LUFS and is worked out from there. |
| **Cue sheet** | one sound file with several tracks: chapters of kind `track`, `INDEX 01` to `start`, `INDEX 00` to `pregapStart`, `TITLE`, `PERFORMER` and `SONGWRITER` to people and `credits`, `CATALOG` to `barcode` | the same | In: `INDEX 02` and up, `FLAGS`, `PREGAP` and `POSTGAP` without sound, the ISRC of each track (goes into the chapter's `note`), unknown `REM` lines, a sheet for several sound files gives one file for each. Out: all but the names, times and barcode. A cue frame is 1/75 s and comes back the same from 1 ms. |
| **Chapters** (in MP4, MP3, Matroska; podcast JSON) | name, start, end, picture, link | the same where the format has it | In: pictures that are only an address are left out, nothing is fetched. Out: people, descriptions. |
| **NFO** (album, artist) | title, artist, year, genres, moods, label, ids, biography | the same | In: ratings, play counts, addresses of pictures. Out: everything by time. |
