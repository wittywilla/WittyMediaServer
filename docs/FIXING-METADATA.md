# Fixing wrong details

Put right a wrong match, title, poster or episode number, on one title or hundreds. Whatever you fix stays fixed, and every change can be undone.

All of this is for administrators. To see where details come from in the first place, read [Where details come from](METADATA.md).

- [Which tool to use](#which-tool-to-use)
- [The Edit dialog](#the-edit-dialog)
- [Choosing the right match](#choosing-the-right-match)
- [Locks, sources and Revert](#locks-sources-and-revert)
- [Artwork](#artwork)
- [Translations](#translations)
- [Skipping](#skipping)
- [Songs and albums](#songs-and-albums)
- [Bonus features, versions and moving](#bonus-features-versions-and-moving)
- [Logos](#logos)
- [Refreshing a title](#refreshing-a-title)
- [The Fix matches page](#the-fix-matches-page)
- [Fixing episode numbers](#fixing-episode-numbers)
- [Editing several titles together](#editing-several-titles-together)
- [Naming rules](#naming-rules)
- [History and undo](#history-and-undo)
- [From the command line](#from-the-command-line)

## Which tool to use

| You want to | Use |
|---|---|
| Fix one title: its name, poster, plot or rating | [**Edit**](#the-edit-dialog) on its page |
| Join an album that is split in two, or an artist written in two ways | [**Tidy music**](#tidy-music) |
| Say it's really a different film or show | [**Edit**, then Search and match](#choosing-the-right-match) |
| Go through everything that looks wrong | [**Fix matches**](#the-fix-matches-page) |
| Write a title's words in another language | [**Translations**](#translations) on its page |
| Fix a show whose episodes have the wrong numbers | [**Renumber episodes**](#fixing-episode-numbers) |
| Change a genre or tag on many titles at once | [**Edit together**](#editing-several-titles-together) |
| Fix a song, an album or an artist: names, numbers, year, genre or picture | [**⋯ → Edit details and picture**](#songs-and-albums) |
| Teach the server how a folder is named | [**Naming rules**](#naming-rules) |
| Make lots of small fixes in a text editor, or work with the server stopped | [The metadata folder](METADATA-FOLDER.md) |
| Fix a game | **Fix match** on its page: see [Video games](METADATA.md#video-games) |

## The Edit dialog

Press **Edit** on a film, episode or show. One dialog holds everything about it, in sections you can jump between: **Match**, **Details**, **Artwork**, **Skipping**, **Organise** and **Logos**. **Delete**, **Cancel** and **Save** stay in view however long it runs.

*Ctrl+S* saves, and *Escape* closes, asking first if something isn't saved.

**Details** has the title, sort name, year, director (or who created a show), season and episode, edition, collection, tagline, overview, genres, tags, content rating, score, network, status and studios. Only what fits that kind of title is shown. Typing waits for **Save**. Choosing a match, uploading a picture or moving a title happens at once, and a bar offers **Undo**.

**Delete** takes a title out of its library and leaves its files on disk. It won't come back on a scan, and can be brought back from **Fix matches**, under **Removed**. Nothing here ever deletes a file.

## Choosing the right match

In the **Match** section:

1. Type a name, or paste an id or address from TMDB, IMDb, TheTVDB, TVmaze, AniList or Wikidata, and press **Search**. For example: `tt0000123`, `tmdb:12`, `https://www.tvmaze.com/shows/56/a-show`.
2. Every source that's on is asked at once, films and shows alike, so a disc of a series can be matched to the series. Each result says how likely it is out of 100, and **Why?** says why in plain words.
3. Choose a result. Nothing changes yet. It shows what would change, field by field, with what's there now beside what's coming.
4. Untick anything you want to keep. Text you typed, a hand-written NFO and pictures beside the file are shown but not ticked, and locked fields can't be ticked. For a show, it also says how many of your episodes the source knows.
5. Press **Use this match**.

A match you choose **stays**: no scan or refresh changes it, even if the file is replaced by a better copy.

**Remove this match** takes away what the source gave and keeps what you typed. The title is named after its file again, and nothing is looked up for it until you choose one.

**Check for changes** shows what looking it up again would change, and keeps the match it has.

## Locks, sources and Revert

Each field says where its value came from:

| It says | Means |
|---|---|
| **You typed this** | You changed it here, or in the [metadata folder](METADATA-FOLDER.md) |
| **From TMDB**, or another source | That source gave it |
| **From an NFO file** | From an NFO beside the file that a person wrote |
| **Saved earlier** | From an NFO this server wrote |
| **From beside the file** | A picture or other file next to the media |
| **From the file name** | Worked out from the name |
| **A frame from the video** | A picture taken from the video itself |

| Control | What it does |
|---|---|
| **Lock** | A locked field stays as it is. No scan, refresh, new match, NFO or file beside it can change it, whether the title is matched or not. Anything you type locks itself |
| **Lock all**, **Unlock all** | Every field at once |
| **Revert** | Goes back to what the source said before you typed over it, and unlocks the field |

## Artwork

Press **Artwork** on a title's page, **Change** on its poster, or **Change** beside a picture in the edit dialog's Artwork section. Each opens the artwork picker, a window of its own in the middle of the screen (the whole screen on a phone), with a tab for each kind of picture the title has: poster, backdrop, banner and title logo.

- **The grid** has every picture from every source, each with where it came from and its size. The one in use says **In use**.
- **The preview** on the right shows the highlighted picture large, at the shape it's shown.
- **Upload a file:** JPEG, PNG, WebP or GIF, up to 20 MB and 25 megapixels. The server checks it's a real picture and writes it again from its pixels, so nothing else in the file (such as where a photo was taken) is kept.
- **Paste a picture's address:** a web address, or a picture in one of your libraries, then **Preview**.
- **Use a frame from the video**, for a film or an episode.
- **Make a title poster:** the title's words as a poster, on a colour of its own or over a frame from the video. Change the words, add a second line such as the year, and pick the colour. It can be used for any title, even one that has a poster.

Nothing changes until **Apply**, which uses every picture you chose, on every tab, at once, and can be undone. **Cancel**, Escape or Back leaves everything as it was. By keyboard or remote: the arrows move in the grid, Enter previews, and Enter again applies.

The edit dialog also has **Remove**, and **Revert** where there's something to go back to.

**A film with no poster** gets a frame from its video. Under **Settings → Metadata agents → Artwork**, choose a poster made from its title instead, or nothing (a plain card). A picture beside the file or from a source always comes first, and replaces one the server made.

Pictures from sources are fetched by your server, so no browser or app contacts them. Without a TMDB key, a film gets the poster in its folder, or else a free one from Wikimedia Commons where Wikidata names one: mostly older and public-domain films, as most posters aren't free. Each one's licence and author are listed under **Settings → Legal**, in *Posters from Wikimedia Commons*. TV shows get theirs from TVmaze.

With **Save information and artwork next to your media** on, the chosen poster and backdrop are also copied to the standard names beside the file, and the NFO is rewritten. A hand-written one is kept as `.nfo.bak`.

## The title's editor

For administrators: **⋯ → Scenes, subtitles and languages** on a film's, an episode's or a show's page (**Chapters, subtitles and languages** on a home video's). One editor with its parts at the side: **Intro and scenes**, **Subtitles**, **Languages**, **Details**, **Pictures** and **File**. A show has no scenes or subtitles of its own. Each part saves with its own **Save**, and closing loses nothing: the next time, you can go on where you left off.

**Details** and **Pictures** lead to **Edit details** and **Artwork**, and show what the title's file itself says. **File** says in plain words what the `.wittyinfo` holds and where it lies, lets you **Download a copy**, and **Import a file…** shows what would change before anything does; a damaged file is named as such and not imported. **Remove this file** asks first, and keeps a file beside the video with `.bak` on the end.

## Translations

For administrators: the **Languages** part of the title's editor. It writes into the title's `.wittyinfo` ([the format](formats/wittyinfo-2.md)) and keeps everything else in that file. For a song or an album: **⋯ → Translations** on its page (a song's is in its lyrics editor too), which writes into the `.wittyaudio`.

1. Say what language the original is written in, if it isn't said already.
2. Choose a language under **Add a language** (or **Another language…** and its code, such as `ca`).
3. Write each text beside the original: side by side on a wide screen, the original above on a phone. The title, tagline and summary come first. Scenes, parts to skip, content marks and the rest are in groups you can open, each saying how many are written. **Show only what is still empty** lists what is left.
4. Press **Save**. Closing without saving loses nothing: the next time, you can go on where you left off.

**Remove this language** takes one out, and asks first.

**Who sees it:** someone whose device is in that language sees the title, tagline and summary on the title's page, and the names of scenes, skip buttons, content marks and added subtitles while playing. What is left empty stays as the original. If the server is set to one language for everyone (**Settings → Language**), that language is used. Each text is looked for by itself, so a language that has only the title doesn't hide a summary from the next one someone reads. Search finds a title by its name in any language its file has, and by those its service gave with the match (TMDB all it knows, TheTVDB English, the original and the server's own language, AniList English and the original); a title matched before this is found that way after **Check for new details**. Lists and grids of titles still show the original names, as do notes, picture descriptions, disc titles and the other texts kept in the file but not shown yet.

## Skipping

For administrators. **On a film or an episode,** the editor's **Intro and scenes** part sets its skips, scenes and content marks: see **Scenes and skips** below.

**On a show,** **⋯ → Skip times** sets one usual intro, its start and end, for every episode with none of its own. Leave them empty to go by the files. To have the server find each episode's intro and credits by ear, use **Find intros and credits** on the show's page: see [Finding intros nothing marks](PLAYING.md#finding-intros-nothing-marks).

Discs have their own menus, so none of this is offered for them.

### Subtitles

For administrators: the editor's **Subtitles** part lists every subtitle the title has and where each comes from: inside the video file, a file beside it, or added to its `.wittyinfo`. Only the last kind can be changed here.

- **Add a subtitle file**: an SRT, VTT or ASS file of up to 4 MB, saved as UTF-8. The language and kind are guessed from a name such as `name.en.forced.srt`, and can be changed.
- **Kind**: **Normal**, **Forced** (only the parts in another language) or **For the deaf and hard of hearing**.
- **Rename** sets the name shown in the player, **Download** saves the file, and **Remove** asks first.

Each change is saved at once. The file is kept in the title's `.wittyinfo` beside the video. If it can't be written there (the library is read-only, writing beside media is turned off, or the folder can't be written to), the server keeps it, says which, and it still shows in the player. The player offers these subtitles with the others, under the same access rules as the title. If the `.wittyinfo` was made for another cut of the video they aren't offered until you press **Use it anyway**.

### Scenes and skips

For administrators: the editor's **Intro and scenes** part (a disc's page has **⋯ → Edit scenes and skips**). It saves into the title's `.wittyinfo` ([the format](formats/wittyinfo-2.md)) and keeps everything else in that file.

**The timeline** has a lane each for **Skips**, **Scenes** and **Content**. Drag a block to move it, or either end to make it longer or shorter. **All**, **10 minutes** and **2 minutes** zoom in, and **Earlier** and **Later** move along. **Undo** (or Ctrl+Z, ⌘Z on a Mac) takes back the last change.

**Without dragging:** every end and block can be focused with Tab. The arrow keys move it 1 second, 10 with Shift, and `,` and `.` move it one frame once the video has played long enough for the length of a frame to be told. You can also type times such as `1:02.5`.

**Finding the moment:** the slider under the timeline shows a picture of that moment. **Open the video** shows the video itself, muted. **Set start to now** and **Set end to now** take the moment shown. **Play from here** and **Play around the end** check a part.

- **Skips**: any number of parts, each an **Intro**, **Recap**, **Credits**, **Preview of what comes next**, **Scene after the credits**, **Advert break** or **Something else**, with a name of your own. Each has a **Skip button**, **Skip by itself** (for people whose settings allow that) or **Only mark it**. A video has one intro, recap, credits, preview and scene after the credits: with two, only the first counts (for credits, the last). Leave the end empty for a part that runs to the end. **This video has no…** stops the season's or show's defaults and anything found by itself from adding a kind.
- **What plays now** lists the skips in force as saved and where each came from, and the faint blocks on the timeline show the ones that don't come from this list. **Change it here** makes one your own.
- **Go by the files again** takes the skips out of the title's `.wittyinfo` and forgets times set by hand before. Scenes and content marks stay.
- **Scenes**: titles and start times that take the place of the video's chapters in the player. **Copy the video's chapters** starts from those.
- **Content**: parts some people may not want to see or hear, with how strong it is and a suggestion. Each person's settings decide what happens.

**Saving** writes the `.wittyinfo` beside the video. If it can't be written there (the library is read-only, writing beside media is turned off, or the folder can't be written to), the server keeps it, says which, and it works the same. If the file was made for another cut of the video it isn't used until you press **Use it anyway**. Closing without saving loses nothing: the next time, you can go on where you left off.

**Not in the web app:** editing a season's or a show's skips and scenes (a show has only its usual intro, above), opening the editor from the player, and changing the details and pictures written in the file itself. `wittyinfo edit` does that last.

### Songs and albums

#### Names, numbers and pictures

For administrators: **⋯ → Edit details and picture** on a song, in any list of songs, or **More → Edit details and picture** on the page of an album or an artist.

- **A song** has its title, artist, album artist, album, track and disc numbers, year, genres, composer, the name it is sorted by, and a picture of its own.
- **An album** has its name, album artist, artist, year, genres, composer, the name it is sorted by, and its cover. A change here reaches every song on it.
- **An artist** has a name, the name it is sorted by, and a picture. A new name goes on all their albums and songs.
- **Several songs**: **More → Edit songs** on an album or an artist. Tick the songs (or find others in the whole library), then **Edit songs**. Up to 500 at once.

Only what you change is changed. Where songs differ, the field says **Mixed** and each keeps its own until you type something; **Empty all** clears it on every one of them.

**Albums and artists follow their songs.** Songs with the same album and album artist are one album. So an album you give the name of another by the same artist joins it, a song you give another album moves there, and an album with nothing left in it goes away. Songs you add later with the old name in them join the renamed album or artist too.

**What you type stays.** Scans never change it back. **Put back** beside a field returns it to what the file says, and **Undo** takes back the whole change, right after saving or later under [History](#history-and-undo).

**Your music files are never changed**, and neither are the tags in them. Where the server may save beside your media, it also writes what you typed to the song's `.wittyaudio`, and to the `album.wittyaudio` of an album that has a folder to itself. An artist's name and picture are only kept by the server. The server doesn't read these details back from a `.wittyaudio`.

#### Tidy music

For administrators: **More → Tidy music** on the page of a music library, or **Settings → Tidy music**. The server looks for things that seem to be one but are kept as two, and lists each with what would change and why:

| It finds | When | Accepting |
|---|---|---|
| **Songs that lost their album** | A song with no album, "Unknown Album" or only its folder's name for one is in the folder of exactly one album (with at least two songs there), by the same artist, with a track number that is free and is missing from the album or comes right after its last | The songs move to the album |
| **An album in parts** | The same artist has it in two spellings (capitals, punctuation, spaces, accents, "&" or "and"), or with "(Disc 1)" and "(Disc 2)" in the names. The years don't differ, no track number is used twice, and the parts either share a folder or have a track number on every song | They become one album, each disc with its number |
| **An artist written in several ways** | Only capitals, punctuation, spaces, accents, "&" or "and", or "The" are different. Short names, where that may well be two artists, also need an album in common | All of their songs and albums go under one name |
| **Albums under an artist "feat." someone** | The artist is in the library without the guests too | The albums go to the artist. Each song still says who performs it |
| **An album under Various Artists** | It has at least three songs, all by one artist, alone or with guests | The album goes to that artist |

- **Accept** makes the change. Where there are several spellings, **Name to keep** chooses one; the one most songs have is suggested.
- **Leave** keeps things as they are, and that isn't suggested again. **Left as they are**, at the end of the page, brings it back.
- **Undo** takes either back, where you pressed it. What you accepted can also be undone later under [History](#history-and-undo).

Nothing changes until you accept it. What you accept is kept like [a change you make yourself](#names-numbers-and-pictures): scans don't take it back, and your music files are never changed. When in doubt the server says nothing, so two whole copies of one album, or a live version beside the usual one, aren't suggested. It doesn't look for spelling mistakes, and it looks at one library at a time.

#### Lyrics

For administrators: a song's **⋯ → Lyrics**, on a list of songs or in the player, or **Fix lyrics → Time the lyrics** beside the words. It starts from whatever lyrics the song already has.

1. **Words.** Paste or type them, one line of the song on each line. Lines you keep keep their times.
2. **Tap along.** Press **Play**, then the big button (or Space or Enter) as each line begins. **Undo** takes back the last mark, and you can start again from any line.
3. **Check.** The line being sung is highlighted. Move a line by 0.2 seconds, type its time (such as `1:02.5`), set it to now, play from it, change, add or remove lines, or move all of them together. **Word times** is optional: tap each word of a line.

**Save** puts the words in the song's `.wittyaudio` ([the format](formats/wittyaudio-2.md)) and keeps everything else in that file. It is written beside the song; where it can't be (saving metadata is off, or the folder is read-only), the server keeps it. The editor says which. Saving also drops a correction made earlier under **Fix lyrics**, and any earlier sooner or later setting for the song. The song itself is never changed. Until every line has a time, the words show without following the song.

A song's lyrics come from the first of these that has them: a correction made under **Fix lyrics**, the `.wittyaudio`, an `.lrc` or `.txt` beside the song, the song's own tags, then online if you have turned that on.

#### A song's file

A song's lyrics editor has a **File** part too, showing what its `.wittyaudio` holds, with the same download and preview. Its **Details** and **Pictures** parts are the song's own, [above](#names-numbers-and-pictures). `wittyinfo edit` changes any file's details and pictures on a small page.

### Converting a whole library

**Settings → Metadata → Convert a library** (and first-time setup's **Details and artwork** step) gathers the NFO files, posters, skip files, subtitles and `.lrc` lyrics already beside your media into `.wittyinfo` and `.wittyaudio` files, or writes every one back out as those usual files. With WittyPlay installed, game lists, box art and screenshots go into `.wittyplay` files the same way. Each kind has its own progress bar; it waits for any scan to finish first and carries on in **Tasks** if you leave. **Rename the old files with .bak on the end** keeps them out of the way without deleting anything.

**Copy Jellyfin's seek previews** shows when some of your videos have them: the small pictures a player shows along the time bar, which Jellyfin calls trickplay and can keep beside a video in a `.trickplay` folder. They are copied as they are to a `.wittyseek` folder beside the video and described in its `.wittyinfo`. The player doesn't show them yet.

- Jellyfin writes down how far apart the pictures are only in its own database. The server works it out from the length of the video, then compares some pictures with the video. What can't be matched stays where it is, unless you say to copy it anyway.
- With **Rename … to .bak** on, Jellyfin's folder is renamed only after every copy was read back and is the same, and the pictures were matched with the video. To go back, take `.bak` off its name.
- If a sheet is missing or damaged, nothing of that set is copied, and the result says why.
- Previews in Jellyfin's own data folder are never read or changed. In Jellyfin, turn on saving trickplay images next to media first.

## Bonus features, versions and moving

The **Organise** section:

- **It's a bonus feature** takes a trailer, featurette, deleted scene, interview or short out of the lists, and puts it on the page of the film or show it belongs to. **Make it a title of its own** undoes that.
- **This is another version of…** does the same for a second copy of a film, such as a DVD and a 4K file. Its page then offers a choice of version. **Split it off** undoes that.
- **Move to**, under **In the wrong library?**, puts a title in another library that holds the same kind of thing. Its files don't move: the library it was found in leaves it alone from then on, and the new one looks after it. Where it can't move, it says why.

## Logos

Anywhere a logo is needed, **Change** opens the same place. Search by name, and choose among what's found, with its source and licence beside it and a link to its page. Or use **Upload your own**, which a search won't replace unless you choose one, or **No logo: just the name**. A change applies everywhere that name appears on your server.

| To change the logo of | Go to |
|---|---|
| A studio or network on a title | **Edit**, then **Logos**, or **Change logo** on its own page |
| A channel from your library | Its editor, under **Logo**. You can also give it another name to go by |
| A tuner or playlist channel | **Settings → Live TV & tuners**, the tuner, then **Change** beside the channel. See [Logos and title art](CHANNELS.md#logos-and-title-art) |
| A console or a game studio | A game's page, under **Logos** |
| Any of these, or a streaming service | **Settings → Metadata agents**, under **Logos**, then **Find or set a logo**. A name nothing has yet can be started from there |

Downloading logos needs your agreement first, and these places explain that and link to it. Uploading and choosing none work without it. See [The logo service](METADATA.md#the-logo-service).

## Refreshing a title

**Refresh** on a title's page shows what looking it up again would change, and you choose what to take. **Update it** applies that, and **Undo** is offered straight after. The title keeps its match, and locked fields stay as they are.

If nothing would change, you can press **Look again anyway**.

## The Fix matches page

Open **Fix matches** from a library's page, where a count shows how many need a look, or from **Settings → Metadata agents**. It covers film, disc, TV and anime libraries, worst first. It has three tabs: **Review**, **Naming rules** and **History**. Choose a library at the top to narrow it down.

![The Fix matches page](images/fix-matches.webp)
*The Fix matches page. Openly licensed and public-domain media, credited in [the list](images/CREDITS.md).*

Opening it asks nobody anything: how sure each match is comes from what's stored, comparing the file's name and year with what it's matched to.

| Under Review | What's there |
|---|---|
| **Needs a look** | No match, or one under 70% |
| **No match**, **Not sure**, **Looks right** | Those on their own |
| **You chose**, **Left alone** | What you've decided, which nothing changes |
| **Everything** | The whole list |
| **Removed** | Titles taken out of a library. **Bring it back** returns one |

**To fix one:**

1. Choose a title. It finds suggestions, one request per source. If a file's whole name finds nothing, its first words are dropped and it's tried again.
2. Press **Accept** on the right one, or choose a suggestion to see what would change first. **Search** takes a name, an id or an address.
3. If nothing fits, press **It has no match**. If it's right but scored low, press **It's right: stop asking**. **Edit details** opens the Edit dialog.

**To go faster:**

- **Find suggestions for all** does the whole list in the background, gently. **Stop** ends it.
- **Choose the 4 that are 90% sure** ticks those at once, and **Accept their best suggestions** accepts them. The number is however many there are.

A year you typed, or one kept from before, counts when scoring, so an exact name and year comes to 100%. The words beside a score are **Very likely** (90 or more), **Likely** (70 or more), **Not sure** (40 or more) and **Unlikely**.

| Key | |
|---|---|
| `J`, `K` | Next and last |
| `A` | Accept the first suggestion |
| `1` to `6` | Accept that suggestion |
| `N` | It has no match |
| `E` | Edit details |
| `X` | Choose it, for doing several at once |
| `/` | Search |
| `U` | Undo |

The arrow keys and a remote reach everything too. Moving down the list follows along in the panel beside it, and OK on a title goes to its first suggestion.

## Fixing episode numbers

When a show's episodes have the wrong numbers:

1. On the Fix matches page, choose the show, and press **Renumber episodes**.
2. Each file is shown beside what the source calls that number. **Not listed** means the source doesn't have that number.
3. Change the numbers by hand, or choose a **Season** and use **Move episodes by** with **Move them** or **Move seasons instead**. **Number them in order** counts through them from 1.
4. Press **Save**.

Numbers you change are locked, so a scan keeps them.

## Editing several titles together

On the Fix matches page, tick some titles, and press **Edit together**. You can add or take away genres and tags, set a year or a content rating, and lock or unlock. Press **Change**, which says how many, and **Undo all of it** is offered straight after.

## Naming rules

**An id in a file or folder's name** always wins over a search, and doesn't appear in the title. The usual forms all work:

```
My Film (2001) [tmdbid-123].mkv
My Film (2001) {imdb-tt0000123}.mkv
A Show [tvdb-456]
A Show [tvmaze-78]
A Show [anilist-90]
```

**A folder with a naming of its own** can have rules, under **Fix matches → Naming rules**. Choose a library, and press **Add a rule**. The first rule that fits a file decides.

| Field | What it does |
|---|---|
| **How the path reads** | Uses `{title}`, `{year}`, `{edition}`, `{tmdb}`, `{imdb}`, `{tvdb}`, `{any}`, and `*` for anything within a folder's name. For example, `Harbour Studio/{year} - {title}` |
| **Where to look** | **Look everywhere**, one source only, or **Don't look it up** |
| **Add tags** | Tags for what it fits, separated by commas |
| **These are bonus features** | Marks what it fits as a trailer, featurette and so on |
| **On** | Turns the rule off without removing it |

**Try them** shows what each file would become, without changing anything. Press **Save** to keep them. Rules apply to new and changed files when the library is next scanned.

## History and undo

Every match, edit and renumbering can be undone, right after it, or later under **Fix matches → History**. Press **Undo** beside an entry. Changes made together, such as one apply from the metadata folder, are one entry and go back together.

The last 5,000 changes are kept, and the page shows the newest 100.

## From the command line

Nothing on this page needs a terminal. When the server won't start, or you'd rather not use the page, these do related work:

| Command | What it does |
|---|---|
| `wittymediaserver doctor --only metadata` | Looks for broken matches, missing artwork, duplicates and unreadable NFO files. See [Repair](REPAIR.md#what-it-checks-and-fixes) |
| `wittymediaserver doctor remap --from <old> --to <new>` | Tells the server a library's folder moved. See [Moved a drive?](REPAIR.md#moved-a-drive) |

---

<sub>WittyMediaServer documentation</sub>
