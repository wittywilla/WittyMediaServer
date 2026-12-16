# Channels and live TV

Use this guide to make always-on TV channels from your own library, add live TV from tuners and IPTV, and find your way around the guide. This is WittyTV: everything shows side by side in one programme guide, in the theme you choose, from an early-2000s cable box to a modern one.

- [Your first channel](#your-first-channel)
- [The guide](#the-guide)
- [The look](#the-look)
- [The preview](#the-preview)
- [Watching a channel](#watching-a-channel)
- [Channels in one click](#channels-in-one-click)
- [Making your own channel](#making-your-own-channel)
- [Discs on a channel](#discs-on-a-channel)
- [Commercials](#commercials)
- [Bumpers](#bumpers)
- [Keeping to the timetable](#keeping-to-the-timetable)
- [Clone a station](#clone-a-station)
- [Who sees a channel](#who-sees-a-channel)
- [Logos and title art](#logos-and-title-art)
- [Tuners and IPTV](#tuners-and-iptv)
- [Live TV playlists](#live-tv-playlists)
- [Guide data](#guide-data)
- [Recordings](#recordings)
- [Encrypted channels](#encrypted-channels)
- [ATSC 3.0](#atsc-30)
- [What costs what](#what-costs-what)
- [What hasn't been tested](#what-hasnt-been-tested)
- [For developers](#for-developers)

## Your first channel

1. Open **TV guide** in the menu and press **Edit channels**, or go to **Settings → Library channels & WittyTV** and press **Open the channel list**. Either way you reach **Channels**, the page for channels from your library (its address is `/tv/channels`).
2. Under **Add with one click**, press **Add** on anything suggested. It's on the air straight away.
3. Open **TV guide** in the menu. Move with the arrow keys or a remote, press Enter or OK to watch, and dial a channel with the number keys.

Channels from your library need no module and no extra hardware. Live TV from tuners and IPTV needs the **WittyTuner** module: see [Modules and the store](MODULE-STORE.md).

A channel runs all the time, like real TV: tune in and you join the show part-way through. FFmpeg only runs while someone is watching, and everyone on a channel shares one stream.

## The guide

The top of the guide says everything about the highlighted programme: channel, title, year and genre, start and end, how far in, and what's next. From there you can **Watch full screen**, **Start over** (the title from the beginning, on your own), open the film or show, make the channel a favourite, change channel, read more, and see the whole day.

![A TV guide with a row for each channel, and a film playing in the preview](images/wittytv-guide.webp)
*WittyTV, with channels made from a library in one press, and the preview playing [Sita Sings the Blues](https://commons.wikimedia.org/wiki/File:Sita_Sings_the_Blues.webm), Nina Paley, 2008, [CC0](https://creativecommons.org/publicdomain/zero/1.0/). Other titles in the guide are in [the list](images/CREDITS.md).*

Above the grid:

- **Which channels:** a button with the name of the set shown, such as **All channels**. Press it for every set, with a search box: **All channels** and **Favourites**; **Your sets** and **Shared sets** (see [Sets of channels](#sets-of-channels)); one for each **source** (your library and each tuner or playlist), when there is more than one; and every **group**, which are a channel's categories, or a playlist's groups. A playlist can have hundreds of groups, so they're in this list rather than across the bar. **C** goes to the next set, and **[** and **]** to the one before and after; on a remote, the yellow button is the next set and the blue one opens the list. Each device remembers the set it last showed, for each account and server, and shows all channels again if that set has gone.
- **Find a channel:** type a number or part of a name, and only those channels are shown. It's in the set shown. Clear it, or press Escape in it, for all of them again.
- **Channels at a time:** 25, 50, 75, 100 or All, beside the time buttons and in **Look**. With a number, that many channels are shown, with **Previous** and **Next** under them and where you are, such as *Channels 51–100 of 10,423*; Page Up and Page Down (and Channel Up and Down on a remote) go a page at a time, and moving down past the last row or up past the first goes to the next or previous page. **All** scrolls through every channel, drawing only those on screen, which stays quick with ten thousand. Each device remembers its choice.
- **Time:** earlier, **Now**, later, Tonight or Tomorrow 8 PM, Tomorrow morning, and any day of the next two weeks.
- **Search** covers every channel you can see, up to two weeks ahead.
- **Look** changes how the guide looks, and **Recordings** lists what you've recorded.

| Key | In the guide |
|---|---|
| Arrows, Page Up, Page Down | Move around |
| OK or Enter | Watch, or details for something later |
| 0 to 9 | Dial a channel. One that isn't in the set shown is offered with **Show all channels** |
| F | Make the channel a favourite |
| T | Add the channel to one of your sets |
| M | Remind me |
| R | Record, on a channel that can be recorded |
| D | The whole day on this channel |
| S or / | Search the schedule |
| L | The last channel |
| I | More about this programme |
| N or Home | Back to now |
| + and - | Fewer or more hours across the screen |
| A, B | A day back, a day on (the red and green buttons) |
| C, [ and ] | The next set of channels, the one before, the one after (C is the yellow button) |

**Watch from the start.** A tuner channel whose provider keeps an archive of what it showed (a playlist that says so, or an Xtream Codes-style provider) offers **Watch from the start** on a programme that has started, at the top of the guide and in its details, as far back as the provider keeps (its details say how many days). It plays that programme from its beginning, as your own stream, which you can pause and rewind; the banner says **From the start**, and **Back to live** (or L) goes to the channel as it is now.

**Favourites and reminders** belong to your account. A reminder appears on any page a minute before the programme starts, with a button to watch it. **Home** has an **On TV now** row, which can be moved or hidden like any other.

Up from the top row and Left from the first cell hand the arrows back, so a remote can reach everything above the grid. Every cell is read out to screen readers with its channel, title and times.

**On a phone.** Held upright, or in any window narrower than 760 pixels, the guide is a list of what's on in place of the grid: one channel to a row, with the programme's whole name, its times, how far through it is and what's next. The time buttons move the list to another half hour, and it says which. The top of the guide is compact, with the preview beside its words, so the list starts on the first screen. Keyboard keys aren't shown on a touch screen.

## Sets of channels

A set is a list of channels in an order of your own, such as Kids or Sport, to show in the guide on its own. Anyone signed in can make their own; they're kept with the account.

- **Making one.** In the guide, open the set list and press **New set…**, or highlight a channel and press **T** (or **Add to set…** in its details) and then **New set with this channel…**. Give it a name, then tick channels in the list of every channel on the right: it finds them by number, name or group, and **Select all shown** puts in everything found. A set can hold up to 5,000 channels, and you can have 50.
- **Its order.** The channels in the set are listed on the left in the order the guide shows them. Drag one, use its arrows, or press Shift and Up or Down on it.
- **Changing and deleting.** **Edit sets…** in the set list goes to **Sets of channels**, which lists your sets in the order the guide offers them (drag them, or use the arrows), with **Change** and delete. Deleting a set asks first; the channels themselves stay.
- **Adding from the guide.** **T**, or **Add to set…**, ticks the sets the channel is in. A tick puts it in or takes it out at once.
- **Shared sets.** An administrator can share a set with the household. Everyone signed in sees it under **Shared sets**, each person only with the channels they may watch, and only an administrator changes it.

## The look

WittyTV has themes of its own, apart from the app's theme. Press **Look** on the guide, or open **Settings → Appearance** and choose **WittyTV** under **On this page**. Each is drawn as a small picture of itself, and changes show straight away. A theme changes the guide, the player's banner and mini guide, recordings and the other TV pages, not only the grid.

![The guide in the Satellite look, with a film playing](images/wittytv-satellite.webp)
*The Satellite look, playing [Sita Sings the Blues](https://commons.wikimedia.org/wiki/File:Sita_Sings_the_Blues.webm), Nina Paley, 2008, [CC0](https://creativecommons.org/publicdomain/zero/1.0/).*

![The guide in the Modern look, with a film playing](images/wittytv-modern.webp)
*The Modern look, playing [Sita Sings the Blues](https://commons.wikimedia.org/wiki/File:Sita_Sings_the_Blues.webm), Nina Paley, 2008, [CC0](https://creativecommons.org/publicdomain/zero/1.0/).*

![The guide in the Big picture look, with a large preview](images/wittytv-bigpicture.webp)
*The Big picture look, playing [Sita Sings the Blues](https://commons.wikimedia.org/wiki/File:Sita_Sings_the_Blues.webm), Nina Paley, 2008, [CC0](https://creativecommons.org/publicdomain/zero/1.0/).*

![The same guide in the Classic look, like an old cable box](images/wittytv-classic.webp)
*The Classic look, playing [Sita Sings the Blues](https://commons.wikimedia.org/wiki/File:Sita_Sings_the_Blues.webm), Nina Paley, 2008, [CC0](https://creativecommons.org/publicdomain/zero/1.0/).*

| Theme | What it is like | Colours |
|---|---|---|
| **Modern** | Clean and calm, with a big preview and the programme's picture up top. A title with its own logo artwork shows that in place of its name, and screen readers still get the name | From your app theme |
| **Classic** | The chunky blue box of the early 2000s, bevelled and square, with raised cells, a clock, and coloured A, B and C keys. It's all type | Its own |
| **Satellite** | A receiver's display: flat black and amber, thin rules, capitals, and digits in boxes like an LED read-out | Its own |
| **Teletext** | Blocky letters and eight flat colours on black, with a page number and double-height headlines | Its own |
| **Newspaper** | The listings page: ink on paper, serif type and hairline rules, with no filled cells | Its own |
| **Big picture** | The preview comes first and takes about half the width, the words sit beside it, and the grid is short | From your app theme |
| **Outline** | Light and open: cells are drawn rather than filled, and only the highlight is solid | From your app theme |
| **Compact** | Small type and tight rows, with the top reduced to a strip, for seeing the most channels at once | From your app theme |
| **Custom** | Your own: choose the layout from any of the above, the type and the colours. It starts from what was on your screen, and it stays as you left it if you try another theme | Your choice |

**Which wins.** Your own choice comes first. Then what your [app theme](THEMES.md#wittytv-themes) suggests. Then the theme the server's owner chose for new viewers, under **Options** in **Settings → Library channels & WittyTV**. **Look** always says which of these you're seeing. **Stop choosing, and use the default** goes back down that list, and **Back to how it started** undoes all your choices. Custom is each viewer's own, so an owner or an app theme can't set it. Looks saved before there were themes moved over as they were: anything that wasn't one of the themes became that theme's overrides, or Custom.

**Colours.** Under **Colours**, choose **Background**, **Programmes**, **On now**, **Highlight**, **Accent** or **Text**, and pick one of the swatches, any colour, or type its code. A colour you pick overrides that one for this theme only, and **Back to following the app theme** or **Back to its own colours** undoes them. Text is always worked out to be readable on what it's on, and a colour that can't be read is moved until it can, whatever you choose, and it says so when that happens.

**The programme's picture** and title art show in Modern and Outline, or in Custom with one of those layouts. **The programme's picture at the top** in **Look** turns them off.

The rest of **Look**:

- **Row size** and **Hours across the screen**.
- **Show:** a line at the current time down all channels, how far into each programme it is, episode names and details, and channel logos.

**Room at the top.** Every theme leaves the same room above the first line of a TV page. It grows with the window, and across the room, in **TV mode** or with a controller or remote, it and the sides clear TV overscan, which can crop up to about 5% off each edge.

Each channel can also have its own colour, in its editor, on its row, at the top of the guide and on its banner.

## The preview

**Look** has a live picture beside the highlighted programme, on the right or left, in every theme. It can show **The highlighted channel**, **The last channel I watched**, or be **Hidden**.

To resize it, do any of these:

- Drag its inner corner.
- Focus that corner, which is a slider. Left and Right make small steps, Page Up and Page Down go to the named sizes, and Home and End go to the smallest and largest.
- Use the - and + buttons under the picture, which work with a remote.
- Choose **Preview size** in **Look**.

**Automatic**, where it starts, suits the theme and the window: about 38% of the page's width in Modern, a third in Classic, half in Big picture and a fifth in Compact, so it reads the same on a laptop as across a room. On a phone it takes the whole width on a line of its own, as long as a third of the screen's height still leaves room for the guide; in Compact, about 60%. A size you set stays yours until you choose **Automatic** again.

It snaps to Small, Medium, Large, Extra large and Huge, and any size between works. It's part of the page's layout and not a layer over it, so at any size it moves what's beside it and covers nothing. Its largest size is worked out from the page, so the words and the guide always keep room. On a phone it has a line of its own above the words.

The buttons under it also turn its sound on, go full screen and hide it.

**One picture, not two.** The preview and the full-screen view are the same stream in two places. Going full screen from the preview, using F or the button, and coming back to the guide carry on from where the picture was: nothing tunes again, and nothing jumps back. On the way back the guide keeps the channel in the preview while it loads.

## Watching a channel

Tuning shows a banner with the channel number, name, times, a progress bar and what's next.

When nothing is scheduled, a channel shows a **We'll be right back** card with the channel's name and what's coming up, in the watch view and in the guide's preview alike, so the picture never looks broken. It goes when the next programme starts.

![A small list of channels over the picture](images/wittytv-miniguide.webp)
*The mini guide over a channel, playing [Sita Sings the Blues](https://commons.wikimedia.org/wiki/File:Sita_Sings_the_Blues.webm), Nina Paley, 2008, [CC0](https://creativecommons.org/publicdomain/zero/1.0/).*

![A channel playing full screen, with what's on along the bottom](images/wittytv-watching.webp)
*A channel, full screen, playing [Sita Sings the Blues](https://commons.wikimedia.org/wiki/File:Sita_Sings_the_Blues.webm), Nina Paley, 2008, [CC0](https://creativecommons.org/publicdomain/zero/1.0/).*

| Key | While watching |
|---|---|
| Up, Down, Page Up, Page Down | Change channel |
| 0 to 9 | Dial a channel |
| Space or K | Pause |
| Left, Right | Back or forward 10 seconds, in what's been kept |
| L | Back to live |
| Backspace | The channel before |
| G | The mini guide: a few channels with what's on now and next, over the picture |
| I | More about this programme, over the picture |
| Enter | The banner |
| N | Skip a break, while watching a programme from its start |
| R | The on-screen remote |
| F | Full screen |
| A, S | The next sound track, the next subtitles (when the channel has them) |
| M, + and - | Mute and volume |
| Escape | Back to the guide |

The player's **−10** and **+30** buttons go back and forward within what's been kept. Nothing goes past live: **+30** is greyed out there.

**On a phone or tablet.** A tap on the picture shows the controls and the banner, and never pauses: the play button does that. A double tap on the left or right third of the picture goes back or forward 10 seconds within what's been kept, never past live. While the controls show, channel up and down are on the picture. The bar keeps **−10**, play, **+30**, **Options** and full screen, with **Back to live** and **Start over** beside **Options** when they apply. **Options** has the rest: sound, subtitles, quality, **Channel up**, **Channel down**, **Last channel**, **Now and next** and **The full guide**. **Back** closes the mini guide, More info or the quality list before it goes back to the guide. The lock screen and a headset's buttons show the programme and the channel, and can play, pause and change channel. See [On a phone or tablet](PLAYING.md#on-a-phone-or-tablet).

**When a channel won't play,** the player says why in words, with **Try again**, **Back to the guide** and **Next channel**. A library channel or a programme watched from its start that fails on the server says "This channel couldn't be played just now. Try again in a moment, or try another channel." An administrator sees what FFmpeg said as well. For tuner channels, see [When something goes wrong](LIVE-TV.md#when-something-goes-wrong).

**Quality.** The size button in the controls, or **Quality** under **Options** on a phone, opens the same menu as the film player's: **Auto**, **Original** (as the channel sends it) or a smaller size. The choice is remembered on this device, one for at home and one for away.

- **Auto fits your connection.** A live stream can't be made ahead and stored, so one that needs more than your connection carries would stall every few seconds. At home, Auto starts with the channel as it is. A device away from home on a private connection, direct or through a relay, starts at 720p and 3 Mbit/s, which fits a home connection that sends 5 Mbit/s.
- **It steps down** when the stream needs more than the connection gives or keeps stalling, and up again once there has been plenty of room for a while. A change goes straight to the step that fits. Each change is a fresh tune-in, and the player says "Changing the quality to suit your connection…" while it happens.
- **Home and away are kept apart.** The device remembers where Auto settled for each kind of connection: the home network, a private connection away from home, one through a relay, and away some other way. A phone that settled low away from home doesn't start low at home.
- **Copy playback report**, at the foot of the menu, copies plain text to paste into a message to whoever is helping you: the last segments and how long each took, the buffers, stalls, how the device reaches the server, the quality step, the server's version and the encoder. Nothing that signs in or finds the server is in it.

**Sound and subtitles.** When what's on has more than one sound track, or subtitles or broadcast captions, the player's **Audio** and **Subtitles** buttons (and A and S, and the remote's buttons) choose between them, as in the library player. Everyone on a channel shares one stream, so a choice only changes what your player plays, and the language you choose is kept for the next programme and channel. Today a library channel's stream carries the programme's main sound track and no subtitles, so the buttons appear mostly for tuner channels with captions; other languages ([#238](https://github.com/wittywilla/WittyMediaServer/issues/238)) and subtitles ([#239](https://github.com/wittywilla/WittyMediaServer/issues/239)) in the shared stream are planned.

You can pause and rewind within what's kept: 5 minutes on library channels and 30 on tuner channels, unless you change **Pause buffer** under **Options**.

![A library channel paused full screen, with the player's controls and Start over](images/wittytv-paused.webp)
*A channel, paused. Openly licensed and public-domain media, credited in [the list](images/CREDITS.md).*

**In the background.** A channel keeps playing, with its sound, when you switch to another tab or app or minimise the window, so you can leave it on while you work. To stop that on one device, turn off **Keep playing when this tab is in the background**, in **Look** (under **Playing**) or in the player's settings (the gear). Then a channel stops when you switch away, which frees a tuner, and starts again at what's on now when you come back. It's that device's choice: your other devices keep their own. An administrator chooses what new devices start with under **Options**, **Keep playing in the background, on new devices**. The apps offer the same choice.

**Everyone at the same moment.** Two people watching the same channel, on any accounts and devices, see the same moment, as with a real broadcast. Each player keeps to the server's clock (a tuner channel, which arrives as it's broadcast, about 12 seconds behind it) and corrects itself every 2 seconds: a little off, it plays 3% faster or slower until it's back, and 5% when it's 3 seconds or more out, which nobody notices. It never plays faster with less than a segment loaded ahead, and it doesn't jump while it plays: it jumps only when a real stall has left it 30 seconds or more out. A device whose own clock is wrong still keeps time, because the player asks the server's. Pausing and going back leave you where you chose, behind the others; **L** or **Live** brings you back to everyone else.

## Channels in one click

**Add with one click**, on the **Channels** page, offers what your library can fill: Classics such as Movies and Saturday morning, Genres, Studios, Your collections, Decades, TV networks and Marathons. **Add** puts one on the air, **Change first** opens it in the editor, and **Add all** does a whole group. A channel takes at least three titles, or it would be the same thing again and again.

A network channel can run the network's shows all day, be limited to a decade, follow day parts from the genres that suit them, or put each show in its original day and time. A style is only offered when your library's details support it. **Fill in missing facts**, under **Network facts**, asks your metadata services about the network and original air times of shows that don't have them, without touching any files.

## Making your own channel

On the **Channels** page, press **New channel**, or **Edit** on a channel. Admins can also press **Edit channel** in a library channel's details in the guide. Each channel's editor has an address of its own, `/tv/channels/<id>`, so it can be bookmarked or shared with another admin. **Back** returns to wherever you opened it from. Leaving with changes that aren't saved asks first; they're kept in this browser either way, and come back the next time you open the channel.

The editor has three levels, which are three views of the same channel. Moving between them never loses anything.

![The page for making a channel](images/wittytv-new-channel.webp)
*Making a channel.*

| Level | What you set |
|---|---|
| **Simple** | What it plays: everything, one TV network, a genre, a decade, one show or movies. **How it plays** and **Shows start** |
| **Rules** | Exactly what it may play: libraries, kinds of title, networks, genres, shows, decades, collections, years, seasons, age rating, score, length, watched or not, and title words. Plus day parts |
| **Full timetable** | Your own week, slot by slot. Time no slot covers plays the channel's rules, or a "We'll be right back" card |

**How it plays:**

| Choice | What it does |
|---|---|
| **Take turns** | The next episode of each show in turn, like a station running reruns. Each channel starts each show at an episode of its own, so two channels with the same shows don't have the same day |
| **In order** | Every episode of one show, then the next show |
| **As first aired** | By original air date, across all shows |
| **Shuffle** | Nothing repeats until everything has played. **Keep each show's episodes in order** is an option |

**Shows start** on a grid: back to back, every 5 minutes, quarter hours, half hours or on the hour.

**Day parts** are different things at different times: Saturday morning cartoons, prime time drama. **Add the classic day parts** fills in a day, **Add a holiday block** gives a part first and last dates that win over anything that plays all year, and **Add a marathon** runs straight on, with no commercials or optional bumpers.

**If it doesn't fit**, for a programme that won't finish before its slot ends:

- **Finish on time: fill the gap** looks for one that fits, or fills the gap so the next slot starts on time.
- **Let the show finish** lets it run over.
- **Cut it at the end of the slot** stops it there.

A programme longer than the whole slot runs over.

**What it will look like** shows the whole day with every bumper and commercial, what was cut, and how many programmes started off the timetable, before you save.

**Saving.** A draft stays in your browser until you save, so a closed tab doesn't lose work. Each save keeps the version it replaced, and **Earlier versions** can go back to any of the last 20. A change applies right after whatever is on now, and **Make a new schedule** reshuffles from there. The same channel, library and day always give the same schedule, and the guide never changes under the viewer.

## Discs on a channel

A channel can play a DVD or Blu-ray's **main feature**, or any scenes from any of its titles. This needs the disc's module, [WittyDVD](DVD.md) or [WittyBluray](BLURAY.md).

Under **Discs and scenes** in the editor:

- **Main feature** adds the disc's main feature in one press.
- **Choose scenes** opens a picker, with a picture for each chapter. Press a chapter to start from it and another to end with it, nudge the times to the second, press **Try it**, and then **Add this scene**.
- **Add every chapter as a scene of its own** does the whole title at once.

Each is a programme of its own. With no other rules, these are all the channel plays. Otherwise they add to what the rules choose.

Discs play with no menus or remote features. An encrypted disc is listed with the normal refusal and can't be chosen, and a scene whose disc has since gone or become encrypted just doesn't play.

## Commercials

**Commercials** is a kind of library: your own adverts. You can have as many as you like, such as one for an era or one per channel. Its videos are never looked up online and never become a channel's programmes, and they stay out of Home and search unless you turn that on for the library.

To use them:

1. Go to **Settings → Libraries → Add library** and choose **Commercials**.
2. In a channel's editor, under **Commercials**, tick one or more libraries, and for each choose **All of them** or **Only these**. **Only these** shows how many you've chosen, and **Choose videos** opens a list you can search, a page at a time, in a dialog of its own.
3. Choose **After each show, play** 0 to 5 commercials, and optionally **During a programme, a break every** so many minutes, with 1 to 5 commercials.

**New channels start with commercials.** A channel you make, in the editor, with one click from a suggestion or from any app, starts with the server's default commercials: out of the box, every commercials library, two after each show and a break of two every 15 minutes. The editor shows them already filled in under **Commercials** when you make a channel, so you only change what you want different. Change the default, or turn it off, in **Settings → Library channels & WittyTV → Commercials on new channels**; channels you already have keep their own.

They also fill gaps to the time grid, and never count as watched. No break comes so near the end that you'd just wait for the programme to finish. The guide shows one programme with its breaks inside it, and its times are when it really starts and ends.

Commercials are picked at random, but one that played lately waits until up to 24 others have (half of them, in a small library), unless it's the only one short enough for a gap. Commercials come only from the channel's commercials libraries, unless you turn on **Commercials may also come from the bumper libraries**. A video in the channel's bumper libraries, or one a bumper rule names itself, is a bumper on that channel, and isn't played as a commercial as well (say, promos chosen as bumpers out of the same collection), unless that switch is on or the bumpers are all the commercials it has.

Commercials come under a profile's limits like anything else: unrated ones hide a channel from a Kids profile, since viewers share one stream.

## Bumpers

A **bumper** is a short video around a programme: a station ident, or a sting before one particular film. **Bumpers** in a channel's editor has three parts.

**Bumper libraries** are where this channel's bumpers come from: any of your Commercials libraries, each whole or only the videos you choose, as for commercials. Each shows how many videos it has. By default bumpers come only from these, and commercials only from the commercials libraries. **Bumpers may also come from the commercials libraries** lets the bumper rules use the channel's commercials too, and **Commercials may also come from the bumper libraries** (under Commercials) works the other way round. Both are per channel.

**Your uploads and picks** are shared by every channel. The editor shows how many there are, and **Manage** opens them in a dialog. **Upload videos** takes a video of at most 30 minutes and 2 GB, and **Choose from my media** uses one you already have. Uploads go into an ordinary commercials library in the data folder, called *WittyTV bumpers*, so ratings and thumbnails work as they do for any video; tick it under Bumper libraries to use it.

**Rules for this channel** say when, which videos and for what:

| Part | Choices |
|---|---|
| **When** | Before each programme, after each programme, between commercials, or in a break every so many minutes |
| **Videos** | Any from the channel's bumper libraries, or only the ones you choose in a dialog you can search, a page at a time |
| **Play** | One to five of them, which take turns |
| **For** | Every programme, or particular films, shows, genres or collections |
| **Mandatory** | Never cut or left out to keep to the timetable |

A break every so many minutes splits the programme into stretches, with the bumper between them. The guide still shows one programme.

## Coming up next

**Coming up next** in a channel's editor, under its bumpers, tells viewers what is on next, in three ways:

| Part | What it does |
|---|---|
| **"Up next" banner** | A strip along the bottom of the picture with the next programme's logo (else its poster, else its title), when it starts and the channel's logo. It shows **near the end** of a programme (as its end credits start where they are known, else 30 seconds before the programme's own end), **halfway through**, **both**, or **never**, for 5 to 30 seconds. It is drawn by the player over the picture, never into it, only over the programme itself (not a break inside it), and centred so that a channel logo in a bottom corner stays clear. A programme too short for it has none |
| **Squeeze the end credits into a box** | While a programme's end credits roll, where they are known, the picture shrinks into a framed box at the top right and the rest of the screen says what's on next: the channel, the next programme's logo or title, its episode and start time, and its poster. The picture grows back just before the credits end. The player does it, so nothing is cut from the programme, and the sound carries on. On to start with |
| **What's next screen** | A screen of 5 to 30 seconds after the commercials, right before the next programme: its backdrop, logo or title, poster and start time, and along the bottom the programme after it and the channel. Not in a marathon block, or on a cloned station |

The What's next screen is part of the schedule, like a bumper, rather than something a player adds. So it shows on every app the same way, start over can skip it like any break, and the timetable holds: with **Cut commercials short to keep to the timetable** it counts as mandatory and commercials give way to it; without, it takes the end of the gap up to the next start time when there's room for it, and on a channel that plays back to back it plays straight after the commercials. The server draws the screen as a picture from the library's artwork when it plays, so it always names what really comes next. Its words are in English for now.

Where the end credits start comes from the file's chapters, a skip file beside it or a time someone set, and otherwise from listening to the season: the server does that by itself after a scan finds new episodes (see [Finding intros nothing marks](PLAYING.md#finding-intros-nothing-marks)).

A channel uses **the server's setting** until you turn that off and choose its own. The server's setting is under **Settings, Channels, Options, Coming up next**, and new servers start with the banner near the end and the What's next screen on. Changing it makes the rest of the schedule again on every channel that follows it, after what is on now.

## Keeping to the timetable

When a programme runs long, something has to give, or everything after it starts late. Turn on **Cut commercials short to keep to the timetable** in the editor. The next start time then comes first: the first time on the grid that the programme and its mandatory bumpers can make. Everything else gets the room that's left, and gives way in this order:

| What | Choices |
|---|---|
| **Commercials**, the last one first: those after the programme, then the last break inside it and back | **Cut them short** (the default), **Leave out whole ones**, or **Always play them** |
| **Bumpers that aren't mandatory** | **Leave them out** (the default), **Cut them short**, or **Always play them** |
| **A programme can lose from its end** | **Never** (the default), or up to 5 minutes. Only used when a programme is just over its slot |

**A full-length film gets few commercials.** A film that all but fills its slots has little or no room for them, however many you asked for, and a break with nothing left in it doesn't interrupt the film at all. To have them all, choose **Always play them**. The next programme then starts at the next time on the grid after they finish, and that's what the guide shows.

Mandatory bumpers are never touched. A gap that's left is filled with commercials, the last cut to fit exactly, and then a card. It needs a grid to keep to: a channel playing back to back offers to start programmes on the half hour.

## Clone a station

A cloned channel follows a real TV station's schedule, played from your own files. Pick a station and a day or a week: every programme in its guide is matched to your library, and anything you don't have is filled with the closest thing you do. Only the guide's words are used. Nothing is recorded, downloaded from the station or decrypted.

1. On **Channels**, press **Clone a station** (or choose **Clone a station** as the level in any channel's editor).
2. **Where the guide comes from:**
   - **Public schedule** reads TVmaze's free schedule for a country. It needs no key.
   - **Guide file or link** reads an XMLTV guide, the open guide format, from a link on the internet or a file you choose (gzipped or not, up to 200 MB).
   - **This server's guide** uses the guide your tuners and IPTV playlists already have in WittyTuner.
3. **Which days:** the first day, and either **One day, every day** or **A week, each day on its weekday**.
4. **Find stations**, then press the station. Its schedule is matched to your library straight away, and the channel takes the station's name if it has none yet.
5. Look over the matched schedule and save.

Editing is on a computer or in a web browser. In TV mode a cloned channel shows in the guide and plays like any other, and its editor shows the usual "change this on a computer" card.

![Clone a station: where the guide comes from (a public schedule, a guide file or link, or this server's guide), which days, and Find stations](images/clone-source.webp)
*A guide file chosen, for a made-up station.*

### The matched schedule

![A cloned station's day: each programme with its time, what the guide says, what will play and how it was found, in colour](images/clone-schedule.webp)
*A made-up station, "WDMO Demo 9", from a guide file, matched to a test server's library.*

Each programme shows its time, what the guide says, what will play, and how it was found, with a colour and a word:

| Colour | Word | Meaning |
|---|---|---|
| Green | **Exact** | The same episode, by season and episode, by its title, by when it first aired or by its TVDB, IMDb or TVmaze id; or the same film by name and year |
| Green | **Your pick** | You chose it |
| Amber | **Closest episode** | The same series, the nearest episode you have: the next one first, then the previous, then the same season |
| Amber | **Same series** | Another episode of the series, taking turns through it. A guide that doesn't say which episode always gets this |
| Amber | **Similar show** | A show like it: genres, network, era, rating and words in the title, from the metadata your library already has |
| Amber | **Filler** | Whatever is closest to the slot's length without running over |
| Red | **Missing** | Nothing fits; the channel's own choices play there |

Each also shows how sure the match is, as a percentage. The buttons at the top show only the stand-ins or only the missing ones. **Swap** lists what else could play in that slot, best first, and one press chooses it. **Back to automatic** undoes your pick. A stand-in says in the guide which programme it stands in for.

Stand-ins don't repeat while there are others to use, so a series that airs twice in an evening plays two different episodes.

### Keeping to the clock

Every programme starts when the station's does. A programme shorter than its slot leaves time for commercials, and one longer than its slot is cut at the slot's end. Where the guide has a gap of five minutes or more, the gap is a slot of its own, filled the same way; shorter gaps and very short entries (station idents) join the programme before them.

### Commercials on a cloned station

Commercials are on by default, from the channel's commercials libraries (all of them, until you choose). The time a programme leaves is spread through it: some in breaks inside it and the rest after it. Breaks go at the programme's natural break points where your files mark them (where its own adverts were, the end of its opening titles or recap, the start of its credits: the same skip markers the player uses), and are evenly spaced where not. With **Match the era**, a commercial from the programme's own years plays first, where the commercial's year is known.

You need commercials of your own: see [Commercials](#commercials). For old adverts you may reuse, the Internet Archive has many marked public domain or under a Creative Commons licence. Check each item's own licence on its page before you use it (a collection's name isn't a licence), keep its credit with the file, for example in its .nfo, and leave out anything without a clear licence.

### Advanced options

**Advanced options** on the matched schedule:

| Option | What it does |
|---|---|
| **When something is missing, use** | Switch off any of the stand-in rules: the closest episode, any episode of the series, a similar show, the closest length |
| **Commercial breaks** | On or off. Off leaves the time after a programme to a "right back" card |
| **How many breaks** | Few (one each half hour of the slot), normal (two), or many (three) |
| **Match the era** | Commercials from the programme's own years first |
| **Repeat** | Automatic (one day: every day; a week: each day on its weekday), the first day every day, each day on its weekday, or only on the dates cloned |
| **Same moment as the station** | Off (the default): the station's own clock times, here, so 8 pm on a New York station is 8 pm where you are. On: the very moment it airs, in this server's time zone |
| **Shift everything by** | Moves the whole schedule by up to 12 hours either way |
| **Follow the station** | Reads the guide again each week for the coming week, so the channel keeps up with the station's new schedule. What you chose by hand stays wherever the same programme is in the same slot. Not for a guide you uploaded |
| **Guide key** | Your own key, for a guide link that says `{key}` where it goes. It's kept on this server only, never in the channel, and shows as dots once saved. It goes only over `https://`, in a link's path or query, and only to the first site a link uses it with: to use it with another site, enter the key again |

**Read the guide again** imports the same days once more, and **Clone another station** starts over, keeping everything else about the channel.

### Where guides come from

| Source | Key | What it has | Licence and limits |
|---|---|---|---|
| **TVmaze** public schedule | None | Series episodes on broadcast and cable networks, by country (US, GB, CA, AU and others), with season, episode, air date and TVDB and IMDb ids. Not films, news or sport, which become slots filled by the stand-in rules | CC BY-SA 4.0 (tvmaze.com/api): the credit is shown and kept with the clone. At least 20 requests in 10 seconds; the server asks for a day at a time and keeps each day for an hour |
| **XMLTV** link or file | Usually none | Whatever the guide has: every programme, often with season, episode, categories, year and IMDb or TMDB ids | The guide's own. Links must be on the internet; a guide on your own network goes in WittyTuner or is uploaded |
| **iptv-org EPG** | None | Guides grabbed from hundreds of broadcaster sites, in XMLTV | Public domain (Unlicense). There are no ready-made guide files: run its grabber (for example its Docker image), then upload the guide.xml it writes or add it to WittyTuner |
| **This server's guide** | Whatever WittyTuner's sources need | The coming days of every channel your tuners and IPTV playlists have | As the source's |
| Paid XMLTV services (for example Schedules Direct, from US$35 a year) | Your own | Full US and Canada listings | Their terms. Paste a link with `{key}` and the key under **Guide key**, or use them through WittyTuner |

Free sites that hand out whole-country XMLTV files exist, but the ones checked say their data is for testing only and state no licence, so they aren't recommended.

## Who sees a channel

A channel is shown to someone only when all of these hold:

- Their profile may use channels, under its **Live TV** limits.
- **Shown to**, under **Who sees it**, lets them in: **Everyone**, **Adults only** or **Chosen profiles**.
- Every title the channel could play is one they may see.

Everyone on a channel shares one stream, so a mixed channel can't show a Kids profile only its child-friendly half. It's hidden from that profile instead. **Count towards "watched" and Continue Watching** is off unless you turn it on, and bumpers and commercials never count.

## Logos and title art

A channel's picture is, in order: your own upload (**Upload your own logo**), the logo chosen in the editor, or the logo of the one network or studio it plays. Those two come from the logo service, an optional download you agree to under **Settings → Metadata agents**: see [Where details come from](METADATA.md). With none of those, a library channel wears a logo WittyTV draws for it.

**Drawn logos.** WittyTV draws a logo for each library channel that has none, matched to what it plays: a genre, a decade, a network, a studio, a collection, a show marathon, films, Saturday mornings, discs and scenes, a library or a followed station, 40 kinds in all. Each is an emblem (a frame with a picture for its kind inside: a ghost or a bat for horror, a ringed planet for science fiction, the decade's own figures for an era) and, unless you turn it off, the channel's name in WittyTV's own lettering. They're one colour on a transparent background, white on dark screens and dark on light ones, like the logos the logo service gives. A channel keeps its design through restarts and a change of name, and channels next to each other always get different frames, pictures and lettering. Every kind has over a thousand designs: see [the contact sheet](images/wittytv-made-logos.svg). All of them are drawn by code from plain shapes; none copies a real network's mark. Turn the name off under **Settings → Library channels & WittyTV → Options → Channel name on drawn logos**. With **Channel name under the logo** on, drawn logos are the emblem alone, with the name under them like every other logo, so it isn't shown twice. A logo you upload or choose always comes first, and **No logo** in the editor means none at all.

No logo files come with the server.

**Tuner and playlist channels** wear, in order: what you chose for that channel, the logo its channel list names, or a match on its name. A match takes off what isn't part of the name, such as `HD`, `(US)` or `UK |`, and only a name that's exactly right takes a logo by itself. A name that could only ever match the wrong thing, such as a number or a word like `Movies`, isn't looked up, and the first 500 different names of a channel list are looked up by themselves, one a second, so a list of thousands stays gentle on everyone. All of this waits for the same one agreement, and nothing is looked up before it.

To put one right, open a tuner under **Tuners and IPTV**, and press **Change** beside a channel. Say what to look it up as, search and choose, upload your own, or choose **No logo for this channel**. It stays through a new reading of the channel list, and **Back to automatic** undoes it. See [Logos](FIXING-METADATA.md#logos).

**Title art** shows in the themes with the programme's picture, as [above](#the-look).

## Tuners and IPTV

These need the **WittyTuner** module. No channel lists or stream addresses come with the server, so bring your own. Scanning uses computed band plans, not lists of stations. [Live TV: tuners, IPTV and the guide](LIVE-TV.md) goes further: big playlists, guide matching, the demo tuner, and what happens when a stream drops.

**No tuner yet?** **Add a demo tuner** (or **Try a demo tuner** in first-time setup) adds pretend channels and a guide made on the server itself, to try the guide, recording and WittyTV with no hardware and no internet. See [the demo tuner](LIVE-TV.md#try-it-with-no-tuner-the-demo-tuner).

![The Channels and tuners page in Settings](images/settings-channels.webp)
*Settings, Library channels & WittyTV, on a server with no tuner attached.*

1. Go to **Settings → Live TV & tuners**, which WittyTuner adds once it is installed (Settings → Module store). Its tuners, their channels and the guide sources are WittyTuner's own, kept in its own data; the guide and recordings stay the server's. On a TV or phone app, the same is an administrator's page from WittyTuner: the tuners, what's on this network to add with a press, each tuner's channels, and the guide sources.
2. Press **Add live TV**. It goes a step at a time:
   1. **What you have**, in plain words: a playlist from a TV provider, an Xtream Codes-style provider (a server address, a username and a password, which brings its channels, groups as groups, logos, guide and catch-up), one stream address, a tuner box on your network, a SAT>IP box, a TV card or capture device in this computer, or something else.
   2. **Its details.** For a device, **Search for it** looks on your network and this computer; whatever it doesn't find, type in by hand, such as a tuner box's address. A playlist or stream is an address, or a file on the server. **Check it** asks for its channels without saving anything, and says what it found: the model and how many tuners it has, how many channels, and how many are marked as encrypted. When it doesn't work it says which way: nothing answered at that address, something answered but isn't that kind of device, or the playlist couldn't be read (a web page about a playlist isn't the playlist). The server checks the details again when you press **Add and read its channels**.
   3. **Its channels.** They're read straight away, with how many are clear and how many encrypted. A tuner that scans offers **Scan for channels**, with its progress.
   4. **Try a channel** tunes one for a few seconds, as watching it would, and says what came: the picture and sound, and whether the server saw it's clear. An encrypted channel is refused here as it is everywhere else. **Skip** if you'd rather not.
   5. **Guide data**, for a playlist or stream: an XMLTV address, if your provider has one. **Skip** if the playlist names its own guide, or to add one later.
On a new server with WittyTuner, first-time setup has a **Live TV** step that opens the same steps, which you can skip.
3. **Search for tuners** lists devices it finds; **Set up** on one opens the same steps with its details filled in. **What WittyTuner can use** lists every kind with how far it's been tried, and **Add by hand** on any of them starts at its details.
4. Press **Channels** on a tuner to choose which channels show in the guide, renumber them, or set a guide id. **Read the list** and **Scan for channels** are there too.
5. **Many channels at once.** Tick channels in the list (or the box at the top for every one shown), and a bar offers **Show in guide**, **Hide from guide**, **Renumber** from a number upward in the order shown, **Make into one**, **Separate** and **Check health**.
6. **Health.** **Check all channels** opens each channel of the tuner shown in the guide for a moment, a few at a time, with its progress, and the list says which open and which are failing, and why. A channel's **Catch-up** days, when its source keeps an archive, are under its name.
7. **Duplicates.** The same channel from two playlists or tuners can be made into one: the one you keep stays in the guide, and the others become its backups, hidden from the guide and tried in turn when it fails to open. **Duplicates**, beside **Search for tuners**, lists every channel listed more than once (the same guide id, or the same name), with the one suggested to keep; **Make into one** does each group in one press.

**Streams at once** limits how many channels can be open on a tuner. Your changes stay when the list is read again.

| Add a tuner | Works on | How far it's been tried |
|---|---|---|
| **Demo tuner (built in)**: pretend channels and a guide made on this server | All | Tested with real FFmpeg |
| **IPTV playlist (M3U)** | All | Tested with real FFmpeg against local streams and public test streams |
| **IPTV single stream**: HTTP, HLS, RTSP, RTP or UDP | All | Tested with real FFmpeg against local streams |
| **Network tuner (HDHomeRun-style)** | All | Tried on an emulated HDHR5-4K, FLEX 4K and CONNECT DUO, not real hardware. The scan call isn't in the maker's guide. See [HDHomeRun](#hdhomerun) |
| **SAT>IP** | All | Not tried on hardware |
| **Linux DVB**: DVB-T/T2/C/S/S2, ATSC, ISDB-T | Linux | Not tried on hardware. Dish switches (DiSEqC) aren't done |
| **Analogue and capture cards (V4L2)** | Linux | Not tried on hardware |
| **Windows capture card (DirectShow)** | Windows | Listing tested, not tried with a card |
| **macOS capture device (AVFoundation)** | macOS | Not tried. This has not been run on a real Mac yet |
| **External TV backend**: an HTTP M3U and XMLTV API, or SVDRP with an HTTP stream | All | Tried on stand-ins |
| **Custom command**: your own program writes MPEG-TS to standard output | All | Tested with a small test program |

The page labels each one **Tested**, **Tried on stand-ins**, **Not yet tried** or **Not built yet**. **Windows digital tuner (BDA)** is listed but not built: use a capture card through DirectShow, or an external backend.

The custom command runs a program on the server, so a web session alone can't set one up. It stays off until the server is started with `WMS_TUNER_COMMANDS=1`.

On FreeBSD and macOS, WittyTuner's helper program runs without a sandbox.

### HDHomeRun

An HDHomeRun is found by a search of the home network: **Settings → Live TV & tuners → Add live TV → A tuner box on your network → Search for it**. The search asks on UDP port 65001, as the maker's own apps do, and asks for `hdhomerun.local`. It finds a device on the same network as the server, not one behind another router or on a guest Wi-Fi.

If the search finds nothing, add it by its address instead, such as `192.168.1.50` or `hdhomerun.local`. The HDHomeRun app shows the address, and so does your router's list of devices. Adding by address works whatever the firewall says about the search.

![Add live TV, step 2: the address of the tuner box, and what it answered: its model and how many channels it lists](images/hdhomerun-details.webp)
*Checked before anything is saved. A stand-in for the device, at the guides' example address.*

On Windows, the first search can make Windows Firewall ask whether **wittytuner-module** may use the network. Choose **Allow** for private networks. If it was told no, or the server runs as the background service (which can't show the question), the search may hear no answer: add the device by its address, or allow `wittytuner-module.exe` in Windows Security → Firewall & network protection → Allow an app through firewall. Its folder is `modules\wittytuner\versions\<version>` in the [data folder](DATA-FOLDER.md).

What works: the channel list (`lineup.json`), a scan for Antenna channels, watching, recording, and as many channels at once as the device has tuners. One more is refused with "all of this device's tuners are in use". ATSC 3.0 channels play when they aren't encrypted. A channel the device marks DRM is listed as encrypted and never tuned. Older models the maker calls legacy, without HTTP streaming, aren't supported yet and say so. The device's own guide is an online service of its maker's, so the guide comes from a guide source you add (see [Guide data](#guide-data)).

![Add live TV, step 3: five channels found, four clear and one encrypted, with buttons to scan for channels or read the list again](images/hdhomerun-channels.webp)
*Its channels. The encrypted one is listed, and never tuned.*

**If it doesn't work,** send the person helping you:

1. The model and firmware: on the device's label, in the HDHomeRun app, or at `http://<its address>/discover.json` (`ModelNumber` and `FirmwareVersion`).
2. Whether **Search for it** finds it, or only adding it by its address works.
3. What the page says, word for word, at the step where it stops: adding it, reading its channels, scanning, or **Try a channel**.
4. The log: **Settings → WittyLog → Download logs as ZIP**, with **Sanitize for sharing** on. Or copy the lines with `module=wittytuner` from `wms-<date>.log` in the `logs` folder of the data folder, from the time you tried. The lines that matter say `network tuner` (the model and firmware that answered), `network tuner found`, and `the network tuner refused a channel` (the device's own error, such as `805 All Tuners In Use`).

## Live TV playlists

A playlist comes from an `http://` or `https://` address, or a file on the server. Where it comes from decides what it may do.

**At home** means the address you typed is a file, a private or VPN address, or a name only a local network can resolve: one with no dots, such as `mediabox`, or ending in `.local`, `.lan`, `.home`, `.internal` or similar. A playlist at home can name any kind of stream, and devices on your network.

**From the internet** means anything else, and such a playlist:

- can only name `http://` and `https://` channels, because FFmpeg would make other connections itself. RTSP, RTMP, SRT, UDP, RTP and DASH channels are refused with a message. Add those as a single stream, or keep the playlist at home.
- can't lead back to your home network. Everything fetched for it, guide included, goes through a client that checks each connection as it's made.

**A name that resolves differently at home counts as the internet.** With split DNS, `http://tv.example.com/channels.m3u` counts as internet even if it points at your own network at home, so its channels on your network stop. Asking DNS would let a public name count as home. Use the private address, a `.local` or `.lan` name, or a file.

**Guides and files.** A guide named in a playlist has to be a web address. From another device, a playlist or guide named as a file has to be in a library folder or the server's data folder. On the server's own desktop, it can be anywhere.

**How a stream is read.** FFmpeg never reads an HTTP stream itself. It reads through a small gate on this machine's loopback address, for that one stream. The gate reads each playlist first and writes it out again naming only itself, so a key is refused before FFmpeg sees it, and a playlist can't lead FFmpeg anywhere else. A playlist naming anything but web addresses, a segment that's really a playlist, and scrambled segments are refused there too.

## Guide data

- **XMLTV:** from an address or a file, under **Guide data**, refreshed by itself, gzip included. Channels are matched by guide id, name, call sign and number, forgivingly and with a confidence score; **Match channels to the guide** lists the rest for one-press fixes, and remembers what you choose. See [Matching channels to the guide](LIVE-TV.md#matching-channels-to-the-guide). A playlist's own guide and a backend's are added for you.
- **Over the air:** DVB EIT and ATSC PSIP, read while a channel is being watched, recorded or scanned. It costs nothing when idle, and only channels recently tuned have this data. It reaches only the channel being watched, not others on its multiplex.
- **Library channels:** their own schedule.

ATSC huffman-compressed guide text isn't read, so those events are skipped.

Besides the title and times, the server keeps what an XMLTV guide says about each programme for **More info**: cast and crew, star ratings, the year, length, languages, country, subtitles, sound and picture, new or repeat, and IMDb and TMDB ids. A guide's programme pictures aren't kept, because showing them would send viewers' devices to the provider's site.

## Recordings

Highlight a show on a tuner channel, and press **R** or **Record**. **Record every airing**, under more about a programme, follows a title on that channel.

**Recording choices.** In more about a programme, **Record this…** and **Record every airing…** ask first:

- **Start early** and **Keep going after it ends**, up to an hour each, for programmes that don't keep to the guide's times.
- For every airing: **New episodes only** skips an episode this series has already recorded (by its season and episode, or else its episode name); **On any channel** records it wherever it's on, not only on this channel; **Keep** keeps only the newest few recordings this series made and deletes older ones when a newer one has finished.

On **Recordings**, **Change** on a series changes these, and a recording waiting to happen says so when no tuner will be free when it starts.

![The recordings page](images/wittytv-recordings.webp)
*Recordings, on a server with none yet.*

- **Each person has their own.** You see and cancel your own recordings, and an administrator sees all of them. Up to 50 can be waiting and 20 series running per person, with no limit for an administrator. Only an administrator can delete a recording's file.
- **Profiles.** It needs the profile's **Live TV** limit to allow tuner channels.
- **Tuner channels only.** Library channels play what's already in your library, and encrypted channels are never recorded. **Can record** in a tuner's channel list marks a channel as not recordable, where a device's documents say so. The server decides this, so every app, the website and the TV apps alike, shows **Record** only where it can be recorded.
- **Where they go.** `recordings` in the data folder by default. Under **Options**, **Recordings folder** chooses another, and **Library to update after a recording** rescans a library, so a folder inside it shows up there.
- **Recordings come first.** When no tuner is free, a live viewer on that tuner is stopped, with a message. A viewer and a recording don't share one tuner yet.
- **Disk space.** A recording stops and says so when under 2 GB is left on its disk. Old recordings aren't cleaned up automatically.
- **Cost.** A raw stream is written straight to disk, using almost no processor. Other sources use FFmpeg copying the stream as it is.
- **A stream that drops** during a recording is opened again and added to the same file until the programme's end, and the finished recording says how many times it dropped.

## Encrypted channels

**Encrypted channels are refused, and never decrypted.** There's no setting, add-on or command option that changes this. A channel that says **Encrypted: can't be played here** stays listed, and can't be tuned or recorded. Nothing is wrong with your antenna, tuner or setup. **What can I do?** next to the label opens a page with what follows, on any device.

| Where | How it's detected |
|---|---|
| Network tuners | A `drm` tag in the lineup, which is the maker's documented marking, or `DRM: 1`, and error 811 when tuning |
| Licensed devices | A DTCP-IP stream type, or a DASH manifest with `ContentProtection` |
| DVB, SAT>IP | `free_CA_mode` in the SDT, and CA descriptors in the PMT |
| Backends | The channel's CA field |
| Any MPEG-TS | `transport_scrambling_control` in the packets, also mid-stream |
| IPTV | DRM licence lines in the playlist, and any `#EXT-X-KEY` in an HLS playlist or any of its variants, on opening and again while it plays or records, every 5 to 30 seconds. A key that appears stops the stream and marks the channel, and a recording keeps what was clear |

The check sits between every driver and the server, so a driver, a custom command or a downloaded version of WittyTuner can't leave it out. A helper saying a channel is clear means nothing: it can only ever refuse one. WittyTuner can't be replaced by a fork.

One limit: the check sees scrambling in MPEG-TS packets. Encryption inside the video itself, as on ATSC 3.0, shows only if the device reports it, as the maker's guide says it does. If a device didn't report it, FFmpeg would fail to decode the channel, and you'd see an error rather than the label.

**The label.** Each tuner channel is **Encrypted**, **Clear** or **Not checked yet**. Playlists mostly don't say, so a channel is checked when first tuned, and what a stream shows is remembered. A scan reports how many of each it found. **Check again** in the channel list forgets what a stream showed, for a station that has changed.

**A clear version of the station.** When a station is encrypted here and clear elsewhere, every screen offers to watch the clear one instead. Stations match by call sign or name, and by number over the air.

### What you can do

- **Watch a clear version of the station.** Many stations also air on ATSC 1.0 or another unencrypted source.
- **Use a licensed device or app** certified for encrypted channels.
- **Bring in what a licensed device itself offers** to home media servers, through an interface it documents. What arrives goes through the same checks: if it's still encrypted, it shows the same label.

| The device offers | Add it as |
|---|---|
| A network tuner protocol | **Network tuner** |
| An HTTP or HLS stream | **IPTV single stream**, or a playlist |
| A folder of exported files | A library folder |

**What to look for in a device:** an ATSC 3.0 tuner, if the station uses it; certification for encrypted channels, stated by the maker, which in the US is the A3SA scheme; for use with this server, a documented network stream or export that covers encrypted channels specifically; and any limits on recording. Any restriction a device reports is honoured.

**Devices, as their makers publish them, checked on 2026-10-30.** None of this is a recommendation, and support can change, so check with the maker before buying. **None of these documents a way to pass encrypted channels to other software.** No maker here endorses this software, and none has been paid or asked to appear.

| Device | What its maker publishes | Source |
|---|---|---|
| SiliconDust HDHomeRun FLEX 4K | 2 ATSC 3.0 and 4 ATSC 1.0 tuners. Some DRM-encrypted ATSC 3.0 channels will not work, and it uses the ATSC 1.0 version of such a channel. It documents an HTTP interface, and this server can use it as a network tuner for channels that aren't encrypted | [Product page](https://shop.silicondust.com/shop/product/hdfx-4k/) |
| ZapperBox | Tuner models work with encrypted channels and can record them, and encrypted recordings play only on the device that made them. APIs documented for finding a box and sending remote keys. Reaching other devices is planned through its own apps. Its zApp tool converts recordings to standard HLS, and clear ATSC 3.0 recordings then play without sound in players without Dolby AC-4 | [FAQ](https://zapperbox.com/pages/faqs) |
| ADTH NextGen TV USB tuner | Certified to the A3SA standard for playing encrypted channels online, on Android TV, Google TV and Fire TV devices, which do the decoding. No documented way for other software to receive channels | [Support](https://support.adth.com/en/support/solutions/articles/43000754091-how-to-play-encrypted-channels-on-adth-nextgen-tv-usb-) |
| ADTH NextGen TV Box | Supports encrypted channels, without internet from software 2.0.0, and records to a USB drive from 2.0.4. No documented way for other software to receive channels | [Support FAQ](https://support.adth.com/en/support/solutions/articles/43000703336-faq) |
| NextGen TV sets | A3SA said in April 2026 that nearly 40 models from Hisense, Panasonic, Samsung, Sony and TCL can decrypt protected content | [A3SA news](https://a3sa.com/news-updates/) |

## ATSC 3.0

Unencrypted ATSC 3.0 channels tune, play and record like any others, where the tuner offers them.

| Part | State |
|---|---|
| **Tuners** | Network tuners that present ATSC 3.0 as MPEG-TS over HTTP, as the FLEX 4K's maker documents. **Not tried on real hardware.** Linux DVB has no ATSC 3.0 delivery system, so DVB cards can't. SAT>IP and capture cards don't apply |
| **Picture** | HEVC decodes, and is converted to H.264 for players. This needs real processor work, and a 4K or 1080p HEVC channel may be too much for a small machine |
| **Sound** | FFmpeg has no AC-4 decoder, and most US ATSC 3.0 stations use AC-4. Such a channel plays **without sound**, says so, and offers the same station on ATSC 1.0 if there is one. MPEG-H sound has no decoder either |
| **Recording** | The raw stream is saved as it arrives, so the AC-4 sound is kept, but it plays silently here until FFmpeg can decode it |

A channel is treated as ATSC 3.0 when its source names HEVC or AC-4. The server asks FFmpeg what it can decode, so a build with an AC-4 decoder gets sound with no change here. The fallback when a source doesn't name the codec reads FFmpeg's error, and hasn't been tried with a real AC-4 stream.

## What costs what

- **An idle channel costs nothing.** A day's schedule is worked out the first time something needs that day, then kept. Days nobody watched are worked out as needed, so an unwatched channel still moves on as real TV would.
- **Watching.** Everyone on a channel shares one stream, and FFmpeg stops about 45 seconds after the last request, deleting what it kept and releasing any tuner. A player says when it leaves, so a channel only flicked past stops about two seconds later. The web app says so 3 seconds after the page showing it goes (the guide's preview giving way to full screen, or back), unless it's shown again first, and at once on moving the guide's highlight on, changing channel or closing the tab.
- **Pass H.264 through**, under **Options**, sends video the browser can already play as it is, which is much lighter on the machine. Turn it off only if channels stutter when shows change. Sound is always stereo AAC, so a stream stays playable across programmes. H.264 that a player couldn't start from part-way through, as in many Blu-ray encodes, is converted even with this on, so tuning in doesn't show a picture standing still.
- **HDR programmes.** An HDR10 or HLG film on a channel is mapped to an ordinary picture: by the graphics chip wherever it can, and by the processor on a larger machine. A small server with no graphics chip sends it as it is, because its processor can't map it in time, and the player's stream information says so.
- **The limit.** Live sessions that convert count against how many conversions may run at once, and a viewer is told plainly when the server is full. **Largest picture on channels** is lighter on small machines.
- **The preview.** It waits for the highlight to settle, then shares the channel's ordinary stream, so a channel someone else is watching costs nothing extra. It stops while the page is in the background, and dragging changes only its own width. **On a tuner, a preview uses up a tuner**, which is why it can be pointed at the last channel or hidden.
- **Pause buffers** are kept on disk in the transcode folder, only while someone is watching. An hour of HD can take a few gigabytes.

## What hasn't been tested

**Run end to end on a real server with real FFmpeg:** one-click network channels, rule channels, hand timetables, tuning in mid-show, the guide and its themes, the preview and its resizing, commercials, bumper rules, commercials cut short, DVD and Blu-ray main features and scenes on a channel, IPTV playlists and streams against a local server, a stand-in network tuner, refusal of encrypted channels, XMLTV guide data, recording from a stand-in tuner, and profile limits.

**Run against a generated provider:** a playlist of 10,000 channels with a 160,000-programme guide, paged, searched and dialled in the guide; channel checks, a backup playing for a dead channel, and catch-up in the `shift` form.

**Not tried:** every physical tuner, because none was available, real logo downloads, real phones and Safari, a real IPTV or Xtream provider, catch-up in any form but `shift`, and the Apple TV and Android TV guides on a device or simulator.

**Not built:** Windows digital tuning (BDA), dish switches on Linux DVB, ATSC 3.0 sound, ATSC huffman-compressed guide text, and a viewer and a recording sharing one tuner. The Apple TV and Android TV apps have guides of their own; on phones and tablets the apps show this guide. Old recordings are cleaned up only by a series recording's **Keep the newest**.

## For developers

Everything here lives on the server behind JSON, so apps can draw their own guide. The full route list is in [Client API](CLIENT-API.md).

**Playing.** `GET /api/tv/{key}/tune?viewer=<id>` gives `url`, standard live HLS. Add the same `viewer`, and `POST /api/tv/{key}/leave?viewer=<id>` on leaving, so the channel stops promptly. A token in the playlist's address carries on to its segments, for players that can't set headers. The stream is H.264 and stereo AAC in MPEG-TS, which every native player handles. Viewers share one stream, so the codec isn't chosen per client.

**The guide.** `GET /api/guide`, with `list=1` for numbers only, and `favourites=1`, `group=` or `channel=` to narrow it. It returns any window of any channels in one format, and the web page loads only the rows on screen, so a playlist of thousands stays quick. A TV app needs a grid that moves with a remote and D-pad focus: arrows, Page keys, 0 to 9 to dial and Enter to watch. `now` in the tune answer is the programme as the guide tells it, and `playing` is what's on the screen when that's a bumper inside it.

**The look.** An account's WittyTV look is kept under `tvLook` in `GET /api/me/ui`, so an app can follow it: `theme`, with `custom` for its layout and type and `themeColours` for what's overridden, per theme. Which look shows: the person's own choice, then what their UI suggests, then the owner's, which `GET /api/guide` gives as `theme` (empty when the owner chose none).

**More info.** `GET /api/tv/{key}/programme?start=<a moment in it>` is one programme in full, for the Design 2 More info screen: the guide's facts, which buttons apply, the library title when there is one (its credits, trailers and page), else the guide's own credits, and the title's other airings in the next 14 days. The SDUI `credits` source takes `programme: "<key>@<start>"` for the same cast and crew. See [Client API](CLIENT-API.md#more-info).

**Encrypted channels.** The guide, the tune answer and the tuner settings give each tuner channel `security: {state, label, detail, reason, helpUrl}`, where state is `encrypted`, `clear` or `unknown`, and `alternative` names a clear version. Show those, and the page from `GET /api/modules/wittytuner/encrypted-help` (WittyTuner's), rather than wording of your own. Keep the device notes here in step with WittyTuner's `api/help.go`.

**A channel's definition:**

```
Definition
  mode      simple | rules | timetable    how much of the editor the owner has opened
  rules     what may play by default      library, genre, network, decade, rating, show, season,
                                          watched state, length, kind, hand-picked items, clips
  order     how it plays                  rotate | sequential | aired | shuffle, keep episodes in order
  blocks[]  day parts and timetable slots days, start, end, own rules, own order, fit, season, marathon
  filler    between programmes            commercials libraries, how many between shows
  bumpers   around programmes             bumper rules, and what gives way to keep to the timetable
  alignMin  start times snap to a grid    0, 5, 15, 30 or 60 minutes
```

`GenerateDay` is a pure function of the definition, the seed, the day and the state left by the previous day, so the same input gives the same day. Each block's pool is an SQL query in a stable order. A cursor per pool remembers the last item by id, so a strip of weekday slots carries on from yesterday's episode, and a newly scanned episode slots in without disturbing it. Trimming is worked out at the same time, and each stretch records what it lost in `trimmed`.

**The shared stream** is in `internal/hls/live.go`: FFmpeg is paced to real time with a short start-up burst, and its segments make a rolling timeline with a discontinuity between runs. **Drivers** are in the WittyTuner project, and describe their own settings, so the web form is generated from them. Raw MPEG-TS passes through the server's `mpegts.Guard` on its way to FFmpeg, which reads the scrambling bits and collects guide data.

| Method and path | Who | What |
|---|---|---|
| `GET /api/guide?from&hours&offset&limit&kind&group&favourites&channel` | Signed in | Channels and programmes |
| `GET /api/guide/search?q&days&limit` | Signed in | Search what's coming up. 429 with `Retry-After` when several are running |
| `GET /api/tv/favourites`, `PUT` and `DELETE /api/tv/favourites/{key}` | Signed in | This account's favourite channels |
| `GET` and `POST /api/tv/reminders`, `DELETE /api/tv/reminders/{id}` | Signed in | This account's reminders |
| `GET` and `POST /api/channels/bumpers`, `POST .../upload`, `DELETE .../item/{id}` | Admin | The bumper library |
| `GET /api/channels/videos` | Admin | A page of the videos in some libraries (`libraries=`), the bumper list (`own=1`) or chosen ones (`ids=`), with `search=`, `offset=` and `limit=` |
| `GET /api/channels/discs`, `POST /api/channels/clip-preview` | Admin | Discs for scenes, and trying one |
| `GET /api/tv/{key}/tune` | Signed in | What's on, and the stream |
| `GET /api/tv/{key}/programme?start` | Signed in | One programme in full, for More info |
| `GET /api/tv/{key}/live/playlist.m3u8`, `/seg/{name}` | Signed in | The shared stream |
| `POST /api/tv/{key}/leave?viewer=` | Signed in | A player has gone |
| `GET /api/time` | Signed in | The server's clock, for keeping viewers to the same moment |
| `GET /api/tv/{key}/logo` | May watch the channel | A tuner channel's logo, through the server. Internet addresses only |
| `GET /api/channels` | Signed in | Library channels this account may see |
| `POST /api/channels`, `PUT` and `DELETE /api/channels/{id}` | Admin | Manage |
| `GET /api/channels/{id}`, `/history`, `POST /restore` | Admin | Definition and earlier versions |
| `POST /api/channels/preview` | Admin | Size and first day of a draft, without saving |
| `GET /api/channels/suggestions`, `/options` | Admin | One-click channels, and choices for the editor |
| `POST /api/channels/from-network` | Admin | A definition for one network |
| `POST /api/channels/{id}/rebuild` | Admin | Regenerate after what's on now |
| `POST /api/channels/networks/refresh` | Admin | Fill in missing network facts |
| `PUT` and `DELETE /api/channels/{id}/logo`, `GET` (signed in) | Admin | The owner's own logo |
| `GET` and `POST /api/recordings`, `DELETE /api/recordings/{id}` | May use tuner channels | Recordings. Each person sees and cancels their own, an administrator all of them |
| `GET` and `POST /api/recording-rules`, `DELETE /api/recording-rules/{id}` | May use tuner channels | Every airing of a title |
| `GET` and `PUT /api/tv/settings` | Admin | Buffers, recordings folder, conversion limits, commercials on new channels |

Tuners, their channels, checks, duplicates and guide sources, and the encrypted-channels page, are WittyTuner's own routes under `/api/modules/wittytuner/`: see [CLIENT-API.md](CLIENT-API.md) and WittyTuner's `integration.json`. WittyTuner fetches each guide source and hands the guide to the server (host API `POST /tv/guide/{source}`), which keeps it.

---

<sub>WittyMediaServer documentation</sub>
