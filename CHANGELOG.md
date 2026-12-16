# Changelog

All notable changes to WittyMediaServer. Versions follow [semantic versioning](https://semver.org);
`-alpha` releases may change settings and APIs between versions.

## Unreleased

Changes since the last release are kept one to a file in `changes/unreleased/` until the
release brings them here. `node scripts/changelog.mjs` shows them as they will read.

## 0.9.5-alpha

Released 2026-12-16.

The last 0.9 release, and another for WittyTV. A channel's logo can stay up except during commercials and bumpers, and every library channel without a logo gets one drawn for what it plays. Logos can be shown in colour or with the channel's name under them, and each logo's white and dark versions can be fixed by hand. End credits can squeeze into a corner to show what's on next. On a phone, Live TV's guide bar folds to one line. The server is built with Go 1.27.5 and the newest network library, which fix published security problems.

### Added

- The short legal notices at the foot of pages have a **Hide** button that folds them to a small **Legal notice** button, which opens them again. The choice is kept with your account, so it follows you to every device, and **Settings → Appearance → Legal notices** turns them back on. **Settings → Legal** always has them in full.
- A channel's logo over the picture can stay up all the time, leaving only while a commercial or bumper plays: choose **Always, except commercials and bumpers** under **Shows over**, in **Settings → Channels** for every channel or in a channel's own editor.
- WittyTV channels can **squeeze the end credits into a box**: while a programme's credits roll, the picture shrinks into a framed corner and the rest of the screen shows what's on next. On by default where the credits are known; each channel chooses under **Coming up next**, or follows the server's setting.

**Logos**

- A logo's white and dark versions can now be fixed in its logo editor, shown beside the original: drawn automatically (with a finer or coarser cut), as the whole shape, inverted, or in full colour on a plate, or replaced by uploads of your own. The choice and the uploads stay through new downloads and every redraw.
- WittyTV draws a logo for every library channel that has none of its own, matched to what the channel plays: 40 kinds, from each genre and decade to networks, studios, collections, show marathons, films, Saturday mornings, discs and followed stations, with over a thousand designs each. Every logo is an emblem (a bold frame with a picture for its kind) and the channel's name in WittyTV's own lettering, one colour on a transparent background, white on dark screens and dark on light ones, the same in the guide, the banner, the corner of the picture and every app. A channel keeps its design through restarts and renames, and channels next to each other always look different. Turn the name off with **Channel name on drawn logos** in **Settings → Library channels & WittyTV → Options**. A logo you upload or choose always comes first, and **No logo** still means none.

**WittyTV**

- Channel logos can be shown in colour, on a plate, instead of white (still the default), for every viewer, in Settings, Library channels & WittyTV. The channel's name can be shown under its logo, too.
- The channel logo over the picture can sit in the corners of the video by its own aspect ratio (as before, so a 4:3 programme keeps it off the bars), of a 16:9 frame, or of the whole screen.

### Changed

- **The module API guide is `docs/MODULES-API6.md`,** named for the module API a 0.9 server takes (it was `MODULES-API5.md`). Help, the other guides and the server's comments link to the new name, and say module API 6 where they said API 5.
- On a phone, Live TV's **Guide** bar is one line, the title, the set of channels and an arrow; the arrow opens **Find a channel** and the time buttons, and the app remembers which you left it on. The programme's buttons and the guide's are centred on the page.

### Fixed

- On a Mac, Settings' graphics status no longer says there's no graphics device when VideoToolbox encodes video on the chip: any hardware encoder that passes its test now counts as video encoding on the chip. `wittymediaserver hardware` says Windows and macOS list no devices and tests their encoders instead.
- On a phone, the Live TV page in the **Classic** guide look squeezed the programme's name, times and buttons into a thin strip beside the preview. The preview now sits above them across the screen, as in every other look.

**Logos**

- White and dark logos keep their inner detail. Letters or shapes set inside a logo in a clearly different colour (light letters on a dark disc, coloured letters on a black backdrop) used to come out as a plain white blob; they're now cut out, while emblems, frames, outlines and shadows beside the logo stay. Logos already downloaded are redrawn once, the next time the server starts, with nothing downloaded again.

### Security

- Built with Go 1.27.5 and the newest `golang.org/x/net`, which fix published problems in HTTP/2, HTTP request handling, multipart uploads and JSON decoding.

## 0.9.4-alpha

Released 2026-12-08.

A WittyTV release. Live TV fills the screen and has a full-screen guide with a small player you can move. Channels can show their logo in a corner and an "Up next" banner, with a What's next screen and end credits found by themselves. A channel keeps playing in the mini player, new channels start with commercials, and channel suggestions appear almost at once. Live always stays on screen, and watch parties gain Sync. Shows also get cast and crew cards.

### Added

- A **Full-screen guide** button in Live TV's guide bar: the guide takes the whole page, with a small player showing what's on in the bottom right. Its four-arrow handle drags it anywhere over the guide (or moves it with the arrow keys), and it stays where you put it. In every look, on a computer and a phone.
- New channels start with commercials. Out of the box a channel gets every commercials library, two commercials after each show and a break of two every 15 minutes, whether it's made in the editor, with one click from a suggestion or from any app. The editor shows them already filled in under **Commercials**, so you only change what you want different. Change the default, or turn it off, in **Settings → Library channels & WittyTV → Commercials on new channels**.
- Watch parties have a Sync button that brings you straight back in step with the room.
- WittyTV can show a library channel's logo in a corner of the picture while it plays, as a broadcaster's does. Choose the corner, how see-through it is (10 to 100 %), its size, and what it shows over: programmes, commercials, bumpers and filler, and slates. By default it shows over programmes and leaves for commercials and bumpers, following the moment the picture is at, so it is right behind live and after starting over too. Set it for every channel in Settings, Library channels & WittyTV, or give a channel its own in its editor, with a preview of each.
- WittyTV channels can tell viewers what's on next: an **"Up next"** banner along the bottom of the picture near the end of a programme (or halfway through, or both) with the next programme's logo and start time, and a short **What's next** screen between programmes, after the commercials, showing the next programme and the one after it. The screen is part of the schedule, so every app shows it and the timetable holds. Each channel chooses under **Coming up next** in its editor, or follows the server's setting in **Settings → Channels**: banner near the end and the What's next screen, to start with.
- After a scan finds new episodes, the server listens to their seasons for intros and end credits by itself, in the background, as a task that can be stopped, and each episode only once. WittyTV's **"Up next"** banner then shows as a programme's credits start rather than at a guess near its end. Turn it off with **Find intros and credits after scans** in **Settings → Channels**.
- A WittyTV channel plays on in the app's mini player, the same one films and episodes use, while you browse: press **Mini** in the channel's player (or **Keep playing in a corner** in Options), the mini player button on the guide's preview, or just leave the channel for another page. The mini player shows the channel's number and name and what's on now, with a line for how far through the programme it is, channel up and down, pause, **Full player** to go back to the channel full screen, and **Stop**, which lets the channel go at once. Back to the guide still hands the channel to the guide's preview, and starting a film ends the channel.

### Changed

- In the Classic look the preview is bigger, up to half the page's height, and the programme's buttons line up with the foot of the picture.
- In the Classic look, the clock sits to the left of the preview, level with the channel's number and name, instead of at the screen's edge.
- On a computer, scrolling Live TV moves only the guide: the preview and the programme above it stay where they are.
- On an ultrawide screen (21:9, 32:9), Live TV's programme, clock and preview gather towards the middle instead of sitting at the far ends; the guide still uses the whole width.

### Fixed

- **Cast and crew are cards you can open, on a show's page as on a film's.** A show's page drew its crew as columns
  of names (a long list on shows with many producers) beside a row of small cast pills. Every part of the credits
  (the cast, the guest stars, then each department) is now a heading and a row of the same tiles: the person's
  picture, or their initials, with their name and their part or job under it. Each tile opens that person's page,
  which lists what else of theirs is in the library. Short parts share a line, with a thin rule between them, so a
  department of one person no longer leaves a wide empty gap. A part with more people than fit says how many more
  and opens the full list. When the cast and crew has more than 24 people, a find field narrows it to the people
  whose name, part or job matches. A remote or a game pad moves along a line and up and down between them, and the
  web, Apple and Android apps draw it the same way. (#1062)
- WittyTV's one-click channel suggestions (networks, decades, genres, studios, marathons) now appear almost at once. The server used to read the whole library again for every channel it considered, hundreds of times per visit: on a library of 26,000 titles that took about 27 seconds. It now reads the library once, counts every candidate from that one read, and keeps the result until something in the library changes. On that large library the first visit takes 0.3 s and later visits 0.1 s. On a home library of about 1,500 titles a visit went from 60–300 ms to about 5 ms. The suggestions themselves are unchanged. The server also makes them in the background after each scan, so they're ready before the Channels page asks.
- Making a channel looks like the rest of the app: one **On this page** bar instead of two with different names, the colour and logo fields laid out like the others (also on a phone, where **Use it** no longer drops onto a line of its own), the four ways to set it up in one row, **Commercials** straight after **What it plays**, **All of them** and **Only these** as the app's usual switch, real numbers in **What it will look like**, a **Channels** back link like the channel list's, and a hint in the save bar until the channel has a name.
- On a phone, **Find a channel** in the guide is no longer cut off.
- In the guide, a favourite's star and the lock sit in the corner of the channel's cell, so a two-word channel name keeps to one line instead of being squeezed onto two.
- The Live TV guide moves on with the clock: a half hour that's over drops off the front instead of staying until you reload.
- Live TV always shows its Live button, so anyone who drifts off the channel's time can get back in step with one tap.
- Live TV fills the space under the top bar from edge to edge, instead of sitting in a box with margins, and no longer shows **Customise this page** or **Edit for everyone** under it. Live TV still changes in **Settings → Pages and menu**.

## 0.9.3-alpha

Released 2026-12-07.

Live TV and film fixes for a server that decodes on an Intel chip, above all in Docker on a NAS. **A channel, a film's start and a seek now move from the first moment, with the sound**, instead of a picture standing still for about 1.7 seconds while the sound played; **HDR programmes are no longer green**; and **short commercials play** instead of being taken for a failure and skipped. In the web app, the guide's channel logos fill their space, the preview leaves room for the programme beside it, the key legend can be hidden, and a show's playlist has its pictures again, with a switch to turn them off. Checked by the automated builds and tests on GitHub's machines and by hand in Docker on a UGREEN NAS with an Intel i5-1235U.

**Known in this version.** The live TV test that plays channels in Chromium and Firefox on GitHub's machines still measures the sound 50 to 130 ms out of step on some channel changes, as in 0.9.2 (#1050, #1052). The Apple and Android apps don't yet draw the pictures in a show's playlist.

### Added

- **The key legend can be hidden.** The row of keys along the bottom of the screen has a Hide button, and a switch
  in the Keys dialog (?) and in Settings, Appearance turns it off and on again. The choice follows you to your
  other devices, and the keys keep working with it off.
- **Pictures in a show's playlist.** With a show's episodes as a Playlist, each row has the episode's still at the left again,
  with how far through it is and the watched tick. Customise this page has a switch, Pictures in the playlist, to turn
  them off.

### Changed

**WittyPlay**

- **The game menu's tiles line up, a game can be left without saving, and save states have names.** (#1060, wittywilla/WittyPlay#181) A tile with no
  second line (Resume, Fast forward, Screenshot, More) sat a line lower than the tile beside it; every tile now has its
  icon and title at the same height. **Quit without saving**, beside **Save and quit**, asks first and leaves without
  writing the resume state. **Save** asks for a name (the date and time to start with) and, before writing over a save,
  names the one it replaces; names are kept with the saves on the server, so every device shows them, and can be
  changed. Needs WittyPlay with named saves; the apps show them from WittyMediaClient's next version.

### Fixed

- **Channel logos in the guide fill their space.** A channel's logo sat at a fixed small size against its
  number, with most of a wide channel cell empty. It now fills the room beside the number, centred, in every
  guide style.
- **The guide's preview leaves room for the programme beside it.** In a mid-size window the preview took so
  much width that Watch full screen ran over the picture. It now always leaves the programme's words, buttons
  and the clock their room.
- **Picture and sound start together when the graphics chip decodes.** With Intel Quick Sync or VA-API decoding, a
  channel's tune-in, a film's start and every seek showed the first picture standing still for about 1.7 seconds
  while the sound played, out of step: FFmpeg placed the chip's pictures late on a constant frame rate and
  filled the gap with the first one. Pictures decoded on the chip now keep their own times.
- **HDR films and channels are no longer green on Intel graphics in Docker.** The picture mapped from HDR on the
  graphics chip came back without its colour (Intel's Vulkan driver copied only the brightness of a two-plane
  picture). It now comes back as one RGBA plane and is turned into an ordinary picture by the processor, at the
  same speed.
- **Commercials play when a channel is tuned to during a break.** A commercial shorter than a channel's head start
  was read all at once and ended at once, which the server took for a failed copy: the next commercial waited for a
  retry, and that commercial was converted rather than copied from then on.

## 0.9.2-alpha

Released 2026-12-04.

Live TV and Intel graphics fixes, above all for a server in Docker on a NAS. **A channel now starts with picture and sound together**, instead of a picture standing still for one to three seconds while the sound played, and **commercial breaks play in step**: no lost or frozen breaks, and no sound left ahead of the picture after one. On Intel chips, films the chip can't decode start straight away, streams with a bitrate limit no longer fail on low-power encoders, and `wittymediaserver hardware --test` checks playback on your own machine. Modules that say "Not available yet" after an update are looked for again within minutes. Checked by the automated builds and tests on GitHub's machines, including a new test that plays live TV in Chromium and Firefox and measures what a viewer sees and hears; the Android TV and Apple TV apps on a channel whose adverts change frame rate are not yet tried.

**Known in this version.** On a server with a slow processor, live TV's picture can still stop for a few seconds soon after tuning in, while the conversion catches up (#1052). In Chromium-based browsers the new live TV test measures the sound 45 to 60 ms ahead of the picture on some channels, though not in Firefox; it may be how the test measures each browser rather than what you hear (#1050). Sound running ahead of the picture at 2× to 4× speed hasn't been reproduced yet and isn't fixed here.

### Added

- **`wittymediaserver hardware --test` checks playback on your own hardware.** It plays a film and a channel
  through the server with each graphics encoder that works and with the processor, and says how long each
  took to start, whether picture and sound start together, whether the picture stands still at the start, and
  how long a segment takes to write to the transcode folder. The Docker guides say how to read it, and how to
  put the transcode folder on an SSD or in memory when the disk is slow (#1043).

### Fixed

- **Commercial breaks keep the sound in step.** When the sound changed layout at a break (5.1 in the
  programme, stereo in the advert), the sound's times started again from nothing: for seconds after the
  break it was jumbled and out of step with the picture. A tuner's sound now keeps its own times (#1034).
- **Channels start with picture and sound together.** A tuner joins a broadcast part way through, with the
  sound sent ahead of the picture, and the converted stream showed the first picture standing still for one
  to three seconds while the sound played. A channel now starts at its first complete picture, with the
  sound from the same moment. On small servers a channel also waits for two segments before it plays, as a
  tuner sends at viewing speed and the player otherwise ran out of picture at once (#1034).
- **Quick Sync and NVENC cut segments where they should.** These two encoders made an ordinary picture, not
  a keyframe, of the keyframe asked for at every segment's start, so segments meant to be 4 seconds came out
  at 4.8 and seeking in a film converted on the graphics chip landed in the wrong place. They're now told to
  make real keyframes there (#1035).
- **Picture subtitles with VA-API stay on the graphics chip.** A film whose DVD, Blu-ray or DVB subtitles were
  drawn into the picture failed its first try on VA-API (Intel and AMD on Linux), because the picture went to
  the chip before the subtitle was laid over it, and the film then went on converting on the processor. The
  subtitle is now laid over first (#1037).
- **Intel chips that can't keep to a bitrate are found at the start.** On Intel chips that encode only in
  low-power mode (N5105 and similar NAS chips, Arc, Core Ultra) without the HuC firmware, a stream with a
  bitrate limit, away from home or at a quality chosen in the player, failed on the chip and then went on with
  the processor. The hardware test now tries a bitrate limit too: such streams use the next encoder or the
  processor from the start, and Settings and `wittymediaserver hardware` say why, with the fix
  (`i915.enable_guc=2` on the host) (#1039).
- **Films an Intel or AMD chip can't decode start straight away.** On Linux, an AV1 or 10-bit HEVC film on
  a chip too old to decode it was still sent to the chip's decoder, failed its first try, and only then
  decoded on the processor. The server now asks the graphics driver (vainfo) what the chip decodes, and
  `wittymediaserver hardware` lists it (#1041).
- **Sound stays with the picture after a break at another frame rate.** A channel's adverts often run at
  another frame rate than its programmes (29.97 against 59.94). The live conversion kept the first rate it
  saw for the whole stream, so after such a break the picture came out up to two frames late, with the sound
  50 to 85 ms ahead until the channel was tuned again, and a channel tuned during an advert played its
  programmes at half their frame rate. Each picture now keeps its own time. Splices into and out of a break
  also start from a whole picture, with no damaged pictures in between (#1046).
- **A commercial break on streams of its own plays.** A channel made from separate feeds can bring its
  breaks on other streams (other PIDs, another service). The live conversion followed only the programme's
  streams, so the whole break was left out and the picture stopped for its length, 6 to 10 seconds. A
  tuner's break now plays on the programme's own streams (#1046).
- **"Not available yet" doesn't outlast a module's release by half a day.** The server looked at the module catalogue
  3 minutes after starting and then twice a day, so a server that looked just before the 0.9 modules were published
  said "Not available yet" for up to 12 hours. While a module waits for a version made for this server, or setup
  after an update waits, it now looks again after 15 minutes, then 15, 30 and 60, and every 2 hours until one is out.
  The store says when the server last looked, with **Check now** on each module that isn't available yet. Setup after
  an update reads the catalogue when its Modules step opens on a look over 5 minutes old and again before it is
  finished, so Update shows without a restart, and it says when it last looked, with **Check again** (#1031).

## 0.9.1-alpha

Released 2026-11-30.

A fix for updating from 0.8: **if you are on 0.9.0-alpha and post-update setup won't let you finish, update to this one.** Removing a module made for 0.8 on the Modules step did nothing, so setup could never be finished and nobody else could use the server. Remove now works, and a module with no 0.9 version yet can be kept turned off for now. Checked by the automated builds and tests on GitHub's machines.

### Fixed

- **Post-update setup can always be finished.** On the Modules step after updating to 0.9, Remove said it had worked
  but left a module from the store on the list, so setup could never be finished: the module manager took a module
  made for an older server, which it turns off, for one already gone. Remove now takes it off, keeping its settings,
  saved data and the libraries that need it (they wait for it). A module with no version for this server yet also has
  **Keep it off for now**: it stays turned off, everything else works, and once a version for this server is out the
  banner for administrators offers Update.

## 0.9.0-alpha

Released 2026-11-30.

The 0.9 line: everything kept only for versions before 0.8 is gone, and a good deal is new. **Before you update, be on 0.8.5-alpha or later**: data made before 0.8.0 is refused with a sentence saying so, and modules must be made for 0.9 (module API 6), so after the update an administrator is asked once to update or remove any that aren't. Reaching your server away from home has one name and one switch, and a device is connected by scanning a QR code. On a phone a tap on the picture shows the controls and never pauses. Karaoke takes the voice out at once. The apps for this version are WittyMediaClient 0.7.0.

This version was checked by the automated builds and tests (Linux, Windows, macOS, FreeBSD and the container image, on GitHub's machines), by a pairing lab across simulated networks, and by sessions that ran the server, WittyPlay and the desktop app on one Windows computer. Nobody has run it on a phone, a television or a Mac of their own yet.

**Known in this version.** Joining with a code away from home fails about one time in twenty: no server takes the code within three minutes, and trying again works (#1024). An invite made in the first second after the server starts can leave out its relay, which matters on a network that needs one (#1022). At home, a QR code shown before the server restarted makes the phone wait a minute before it says so (#1023). The Statistics page draws its title twice. The phone and TV apps don't have Karaoke's instant voice yet.

### Added

- **Before you update.** Settings, About and the update banner list the modules a newer server would turn off
  until they're updated, and whether each one's update is ready ("WittyPlay 0.7.20 → 0.8.0", or "not ready yet"),
  so nothing goes missing by surprise. The install question says it too, and its button reads Update everything, or
  Update anyway when some aren't ready (`beforeYouUpdate` on `GET /api/update`).
- **The codec matrix** (#848). Every kind of video found in a real library of 2,953 files (91 combinations of
  container, codec, profile, bit depth, HDR, GOP, frame rate, interlacing, sound and odd streams), made small by
  FFmpeg, is played in normal playback and on a live channel as a programme, joined part way and between programmes
  in CI; `scripts/codec-matrix` plays a running server's own libraries the same way in a real browser.
- **Copy playback report**, in the live player's quality menu: the last segments (when each was asked for, how long
  it took, its size), the buffers, stalls, how the device reaches the server, the quality step, the server's version
  and the encoder, as plain text to paste into a message. Nothing that signs in or finds the server is in it.

### Changed

- **The module store, Installed, Browse and Updates on one page** (#698): plain words for every state, and a store
  or entry that can't be read never takes the page down.
- **Modules have to be made for 0.9.** The server takes module API 6 only, built with WittyModule 0.6.0 for
  0.9.0-alpha or later (`maxServer: 0.9.x`), and the server now calls itself 0.9.0-alpha. Nothing widens a module's range any more: "Made for an older server",
  its pop-up, "Install anyway" and `confirmOlder` are gone. An installed module made for an older server is turned
  off, never deleted, and says **WittyPlay needs an update**, with **Update WittyPlay**, or **isn't ready for this
  server yet**, with **Check again**, in Settings, the store and on its own pages (`needsUpdate` on its status). Every
  store card carries one `fit.kind`, sentence and `fit.action`; the kinds `needs-update`, `not-ready` and `blocked`
  are new and `older-server` is gone. The server's own parts say the 0.9 series. The kit's tokens have `--bar-space`
  and `--sub-bar` in place of `--topbar-h`.
- **Data from before 0.8.0 is refused, plainly.** The database now starts from 0.8.0-alpha's schema in one step
  instead of replaying every change since the first version. A data folder or a backup made before 0.8.0 isn't
  touched: the server says "This data was made by WittyMediaServer before 0.8.0. Install 0.8.5-alpha once and start
  it, so it brings everything up to date, then install 0.9." Data from 0.8.0 and later carries on as before (#707).
- **The installers stop over a copy older than 0.8.0.** 0.9 can't bring data from before 0.8.0 up to date, so the
  Windows installer, the `.deb` and `.rpm`, and the Mac installer now stop before replacing anything when
  WittyMediaServer 0.7 or older is installed, and say to install 0.8.5-alpha once and start it first, with the link (#709).
- **The connection ID is in the log at start, with its data folder.** A server started on another data folder (a
  portable copy, a test server, a new data location) has another connection ID under the same name, and devices
  paired with one can't reach the other; the line "peer-to-peer connections are on" now says which ID and folder.
  Invites and Connect a device codes carry `idEnding`, the ID's last 8 characters (#710).
- **Your own WittyRelay is as dependable as the rest, and stays optional.** Each relay is registered with on its own,
  so one that is down no longer holds up the others, an invite waiting for its device to be listed, or the search for
  public relays (an unanswering relay used to hold all three for up to 30 s). When a relay restarts, the server hears
  the connection drop and registers again in seconds, not at the 5-minute renewal, so devices away from home aren't
  locked out meanwhile. A busy relay is asked again when it says (`retryAfterSec`, WittyRelay 0.3.0), and a wrong
  access key is no longer sent again on every change to the device list. An invite running out no longer costs a
  registration of its own (#711).
- **4K on a small server is converted to 720p** (#848). Decoding 4K HEVC 10-bit alone takes most of two processors,
  so at 1080p even the fastest setting made only 0.9 seconds of film a second, in normal playback and on WittyTV; at
  720p it keeps up. A graphics chip passed to the container (`/dev/dri`) still converts 4K at 1080p.
- **Away from home, said one way in settings, repair and help.** Reaching the server when you're not on its
  network had been named "from away", "from anywhere" and "peer to peer" in different places. Settings, Check
  connection, Repair, the log viewer, the help guides, the reasons a device couldn't connect and the server's own
  messages now say **away from home**, and a connection made that way is a **private connection**. The section of
  Remote access is **Private connections**, the log area and Follow's choice are named to match, and the status card
  reads "Reachable away from home: yes". Nothing changes in how it works, in the API or in the settings file.
  Translations of the sentences that only swapped "from away" keep their place; the ones that named peer to peer
  show in English until they are translated again.
- **One Voice control in karaoke: Off, Guide or On,** on the bar and in the Mix, in place of three buttons with two
  names; V goes round them. A label over the bar says which version is playing and how far along the separated one
  is. The close button stays in view, and a remote's arrows pass along the bar without changing the voice (#951).
- **Karaoke's separated version in seconds, not minutes.** With Demucs on a graphics card, a song's first separated
  version took 78 to 164 s to be heard on a busy server, of which the card's own work was 8 s: Python and the model
  were started again for every song, at low priority, and the four parts were converted one at a time. Demucs now
  stays running between songs (and leaves after ten minutes idle), the parts are converted side by side, and the
  next song in the queue is made ahead: 34 s for the first song of a sitting, 12 s for the next (#970).
- **Account numbers are never reused.** A removed account's number is never given to an account made later. The
  database rebuilds its accounts table once, on the first start of this version, keeping every account, profile and
  what belongs to them.
- **Apps 0.7.0 or newer.** The app contract is reset for 0.9: `apiRevision` is 20, the baseline every 0.9 server
  has, and `features` lists only the optional parts (discs, games, live TV, karaoke and intros, peer to peer, remote
  control, watch parties). Apps older than 0.7.0 say "This server needs a newer version of the app". `GET
  /api/remote` no longer sends `state` (read `level`), and a new server name sent without its colouring is refused
  instead of being re-split. A server set up from 0.9 signs devices in with a PIN from the start; servers set up
  before keep their choice.
- **Live TV's automatic quality keeps home and away apart.** The quality step was kept once for the device, so a
  phone that settled low away from home started low at home too, and climbed back with a fresh tune-in each step (and
  the other way round). The step is now kept for each kind of link: the home network (peer to peer across it included,
  which the server now tells the player), peer to peer from away, through a relay, and away some other way. A change
  goes straight to the step that fits rather than one tune-in at a time, never to a step the server's own limit would
  answer with the same stream, and the player says "Changing the quality to suit your connection…" while it does.
  The jump back to live after a long stall, which a thin buffer always cancelled, is made.
- **Pairing from away through your own WittyRelay takes seconds, not 20.** An app with an invite waited 20 s for
  its own connection before showing the invite through the relay, though a server reached only through your own
  relay can't let it in until the invite has listed it. With a relay known, the invite now goes through it after
  3 s, while the app keeps waiting for its own connection. Measured in the network simulator: connected in 9.3 s
  (was 26.4 s).

### Fixed

- **A code that a newer one ended says so.** Connect a device keeps up to 3 of a person's codes open; past that, the
  oldest ends. A device typing that one was told this server never made it. It now gets `replaced`: "A newer code was
  made on the server since this one. Use the newest code." (#712)
- **A device that never connected doesn't stay on the list.** A join that failed on the way left a device an invite
  added on the Remote access list for good, and on your WittyRelay's list too. It is still shown as invited and not
  yet connected, and now it is taken off an hour after it was added if it never made a request (#713). A device
  added while signed in at home stays, as it may not connect from away until its owner is away.
- **A code from away reaches the owner's WittyRelay, not a public relay.** A TV or phone that joined by a code knew
  the server's addresses through every relay it was on, with nothing saying which was the owner's. When an ordinary
  public relay answered first, the device stayed there, where no page can pass, and said the server could be reached
  only through a public relay. It now asks the other relays which of them carry whole connections and moves to one
  (#728). The server also tells the address book about a waiting code in 30 s tries for as long as the code waits,
  rather than four tries of 90 s, and an address book that found nobody at the start is woken at once rather than
  two minutes later: in the pairing lab a code typed just after a start was found only after 108 s, or not at all.
- **Recordings and the guide** (#825). A recording whose title and sub-title made a file name too long for the disk
  looked for a free name for ever, holding its tuner; one whose file couldn't be written (folder gone, disk full)
  opened the channel again every few seconds to the end and was then marked done. A guide refresh that failed
  part way took most of the guide already there with it. Cancelling one airing of a series recording didn't last:
  it was scheduled again within minutes. Two guide entries that overlapped by a few minutes showed as one. While
  WittyTuner was restarting, each playing channel asked it about its stream hundreds of times a second. On
  Windows, "cancel and delete" of a running recording failed and left it marked done.
- **The connection test says what is true for a network that blocks direct connections.** It said a relay would be
  used "when WittyRelay is available"; it now says that away from home, devices need your own WittyRelay, since the
  public relays only introduce devices (#829).
- **Notifications and screen time** (#840). A notification you cleared could come back: the note of an update
  returned, and was mailed again, every half hour. More time given to a profile late in the evening ended at
  midnight, however much of it was left, and the last few seconds of screen time before a restart weren't counted.
- **Files that end early** (#848). A download or copy that was cut off still gives its whole length in its header,
  so a channel scheduled all of it, and joining it past where its picture really ends made a broken segment that
  players failed on before the channel's card came. The scan now reads where the picture ends and keeps that as the
  length, WittyTV checks the same for files scanned before, and **Library health** lists them as **Files that end
  early**.
- **WittyTV converts a programme it can't copy** (#848). A copied picture that fails (a file damaged part way) is
  converted from the next try on, rather than failing the same way until the channel gives up.
- **Videos a small server converts no longer go black when it falls behind** (#848). On a NAS with 2 to 4
  processors and no graphics chip, a video the browser can't play as it is (HEVC in Firefox, for one) was converted
  with the slower setting first; when that fell behind, the player moved to a smaller picture by starting a new
  stream, and the screen was black for 7 to 10 seconds while it started (measured on 1080p HEVC 10-bit at 2
  processors). Now a small server converts with the faster setting from the start, as WittyTV already did there; a
  step down to a smaller picture keeps the last picture on the screen until the new one comes; and the stream it
  stepped down from stops at once, so a viewer never has two conversions of one film going. Closing the tab stops
  its conversion within a few seconds too, rather than a couple of minutes later; reloading the page, or opening the
  same film again, keeps it.
- **Four smaller faults** (#864). A channel's stream folder left by a crash or a power cut is cleared at the next
  start; it stayed for good, a time-shift buffer's worth each. Restoring a backup during first-time setup from
  another device no longer says "too many wrong setup codes" after five requests with the right one. Changing your
  password keeps you signed in on the device you changed it on, whatever else that device sends. A database being
  repaired or restored loses its rows without a parent in every table, not only most of them.
- **Undoing a restore can no longer lose what the restore replaced** (#867). After the data folder had moved, Undo
  put nothing back, said it had, and deleted the copy of what was there before. A restore cut off by a power cut
  at the wrong moment did the same at the next start. Undo now follows a data folder that has moved, a restore
  cut off is put back by what is on the disk, and a safety copy that still holds anything is never deleted.
- **A backup schedule catches up before its first backup too** (#871): on a machine never on at the chosen hour, a
  new schedule never made one at all.
- **A tuner is no longer left taken when a channel is started twice at the same moment** (#873). The channel later
  said every tuner was in use, until a restart.
- **A viewer is told in words when a library channel or a start-over stream fails** (#879), not sent FFmpeg's own
  lines with the file's path in them. Administrators still see the detail.
- **Restarting the server during a scan no longer reports "the scan failed"** (#887).
- **Live channels stop in order at shutdown** (#917). Stopping every channel came straight back while one could
  still be asking the database what to play next; the server now waits for each, five seconds at most.
- **A backup is never made without its database** (#925). If the copy of the database couldn't be read, the backup
  was made anyway with a note among its problems, and a scheduled one then removed the older, whole ones. It now
  fails. A restore that has to move files to another drive no longer depends on Windows being set to English, and
  a restore can't be taken back while its backup is still being unpacked.
- **What you type is no longer lost a few seconds after a page opens.** With WittyPlay installed, the web app drew
  every page again from scratch once WittyPlay's part of it arrived, which on a busy server came seconds after the
  page opened: a folder being typed under Backup's Schedule, a search, an open menu were all lost. The page now
  stays as it is and only the game cards change.
- **Karaoke takes the voice out at once.** The first karaoke of a song left the voice in for most of a minute on a busy
  server (50 to 68 s measured), and about 3 s every time after, while the server made a quick version. The browser now
  makes it as the song plays: the voice drops as karaoke opens, and the song never stops or loses its place. The
  separated version takes over with a short fade when it's ready. A mono recording says there's nothing to take out.
  The first key after the player's controls fade is no longer lost (#950).
- **A film you left stays stopped.** When a viewer left a converted film, the page's last segment request, still
  waiting as the page went, started FFmpeg again in a stream the server had already ended, and nothing could stop
  it: on a one-processor NAS the next film shared the processor with one nobody watched (a skip took 9.4 s to show
  a picture). An ended stream now starts nothing (#956).
- **A module's own view can draw the page heading.** The SDUI catalogue lists `ownHeading` on NativeView, which the
  web app already reads, so a module page such as WittyStats's no longer shows its title twice while it loads (#959).
  The web app's module host says web host API 5 again, as the server offers it (`Offers()`) and modules ask for it
  (`"web": ">=5"`); the module API it loads bundles of is 6, now named `MODULE_API`. The module guide is titled for
  module API 6.
- **A scan no longer renames games back to their file names.** Every scan after the first gave each game the name
  its file has again ("µCity" became "ucity"), dropping the name, tagline and year its module had found for it,
  until a full scan put them back. A scan now leaves those as they are for a file that hasn't changed; a new or
  changed file, and every file in a full scan, is still named and looked up afresh. This is for libraries a module
  scans and describes, such as games.
- **Scheduled backups in a shared folder are pruned only by the server that made them** (#968). Two servers saving
  to one folder each removed the other's older backups. Each scheduled backup's name now carries a mark made from its
  server, and a server prunes only its own.
- **Backup keeps the tab you chose.** Settings › Backup went back to its first tab, Back up, whenever the page was
  drawn again: on a reload, or when the app drew it anew while the server was busy, which could happen just as you
  started typing a folder under Schedule. The tab is now part of the page's address (`?tab=schedule` or
  `?tab=restore`), so it stays, and a link can open it.
- **HDR programmes on a channel are no longer washed out.** A live channel converted an HDR10 or HLG film to an
  ordinary picture without mapping its colours, as the film player does. Now the graphics chip maps them wherever
  it can, and a larger machine's processor does otherwise. A small server with no graphics chip still sends them
  as they are, because its processor can't map them in time (measured on 2 CPUs: 0.94× real time at 1080p), and
  the player's stream information says so.
- **WittyTV plays over a home connection's upload.** Live TV reached peer to peer from away (as the apps do) came at
  the channel's full rate, 6 to 7 Mbit/s for a 1080p channel on a small server, above a 5 Mbit/s home upload: on the
  owner's path it stalled 11 s a minute and the player abandoned segments half loaded. Live TV's Auto quality now
  starts a device reached peer to peer at 720p and 3 Mbit/s, steps down when the stream needs more than the link gives
  or keeps stalling, up again once there's room, and remembers the step on the device. A copied channel over the cap
  is converted to it. Measured at 5 Mbit/s and 50 ms through the connector: no stalls in 76 s (was 11 s in 60 s).
  The remote smoke test checks it through a 5 Mbit/s upload and WittyRelay.
- **Live TV no longer freezes for a second with the sound behind.** To keep everyone at the same moment, the player
  jumped ahead whenever it was 3 s behind. On a slow link that landed past what it had loaded, so it dropped the
  segment on its way, stalled, fell behind and jumped again: at 5 Mbit/s and 50 ms, 49 freezes and 125 s frozen in
  5 minutes. Live TV now only catches up by playing 3 to 5% faster or slower, never faster with under a segment in
  hand, and jumps only when a real stall has left it 30 s or more out. Measured the same way for 10 minutes: no
  stalls after tune-in and no jumps. The web smoke tests watch a channel for 10 minutes on 2 CPUs and 2 GB behind a
  5 Mbit/s link.
- **The Mac installer always installs to Applications.** When macOS knew another copy of the app (one left in
  Downloads, say), the installer updated that copy instead, said it had worked, and the service then failed to
  start. The apps in the package are no longer relocatable.
- **A scan keeps what it couldn't look at.** A folder inside a library that couldn't be listed once a scan was
  under way (a share that dropped, a change of permissions) had everything in it marked missing, as if deleted.
  Those folders now keep their titles, as a drive that is away does. Search also notices titles going missing and
  coming back (it could keep or lack one until something else in the library changed), and on Windows a library
  rule's "extra" is attached to the only film in its folder, which never happened.

- Joining by code no longer crashes the app when a server is found with no addresses to try (#1019).

### Removed

- **Old setting names and leftovers from before 0.7 are gone.** The server no longer reads the `hwAccel` setting
  (the list of encoders in Settings → Live transcoding replaced it), setup step names from 0.8.0 to 0.8.2, old log
  area names (`dvd`, `ffmpeg`, `signin` and the rest: a log level saved under one goes back to its default), or the
  fixer for titles an earlier name parser got wrong. The Windows installer no longer clears a 0.5.2 copy, and the
  `.zip` and `.tar.gz` no longer carry the `wms` forwarder for one: uninstall 0.5.x before installing. **If `wms.json`
  says `"listen": ":9797"`** (written by `config init` before 0.7.0), delete that line, or Settings can't change the
  port (#702).
- **Karaoke's by-hand routes.** `POST /media/{id}/stems/approximate` and `…/stems/separate`, the `separation` part of
  `GET /media/{id}/stems`, and the feature names `stems-approximate` and `stems-separate` are gone: opening karaoke
  (`POST /media/{id}/karaoke/prepare`) is the one way a karaoke version is made, as every app already does. Settings
  and Repair say "quick version", as the player does (#980).
- **The web app no longer carries code for an older server.** It always comes with its own server, so the menu
  worked out in the browser, the hand-drawn pages an older server got instead of server-driven ones, and the
  notes about what an older server lacks are gone. The menu arrangement saved in the browser before menus were
  server-driven is no longer moved over. Player choices saved by versions before 0.9 (3D kept for everything, the
  old remote switch) are brought up to date once, the first time a player opens.

### Security

- **Removing an account ends the invites made for it.** Account numbers are used again, so an invite link, a TV's
  code or a Connect a device code made for a profile that was then removed could sign its device in to the next
  account made, an administrator's included. They now end with the account (#845).
- **A sign-in code ends with the account it was made for** (#891). The codes typed on a device, and pairings
  approved and not yet collected, outlived a removed account and could be used for the next account created.
- **Smaller safeguards** (#893). One part of a module route's address can't hold a slash. A folder on another
  machine is recognised in one more of the ways Windows writes it. Two values used while signing a device in or
  joining a watch party are left out of the request log. A module's name is checked before its pictures are
  served. What an interrupted backup left in a backup folder you chose is cleared at the next start.
- **A profile kept on its device needs the parents' PIN to sign its other devices out** (#939), as it does to sign
  out or switch profile.
- **A proxy that doesn't say who the visitor is isn't taken for the visitor** (#943). A reverse proxy that sent
  headers of its own (`X-Real-IP`, `X-Forwarded-Proto`, `Via` and the like) but no `X-Forwarded-For` passed
  everyone on as itself: this computer, or a machine at home. Such a visitor is now an unknown one from the
  internet, from a listed proxy too, and a claim of HTTPS from a proxy that isn't listed counts only when that
  proxy is at home or on this machine. If your proxy is set up by hand, see that it sends `X-Forwarded-For` and
  is listed under trusted proxies in Settings, Remote Access; the common ones need nothing.

## 0.8.7-alpha

Released 2026-11-29.

A fix release for 0.8.6 with security fixes: **everyone on 0.8.6 or earlier should update.** Sign-in codes and
invites now end with the account they were made for, a reverse proxy that doesn't say who the visitor is no longer
passes everyone on as someone at home, a profile kept on its device needs the parents' PIN to sign its other devices
out, and a backup is never made without its database. Live TV also plays over a home connection's upload without
stalling. If you reach the server through a reverse proxy you set up by hand, read the entry about proxies
below before updating.

This version was checked by the automated builds and tests only (Linux, Windows, macOS, FreeBSD and the container
image, on GitHub's machines). Nobody installed or ran it on a device of their own before it came out.

- **WittyTV plays over a home connection's upload.** Live TV reached peer to peer from away (as the apps do) came at
  the channel's full rate, 6 to 7 Mbit/s for a 1080p channel on a small server, above a 5 Mbit/s home upload: on the
  owner's path it stalled 11 s a minute and the player abandoned segments half loaded. Live TV's Auto quality now
  starts a device reached peer to peer at 720p and 3 Mbit/s, steps down when the stream needs more than the link gives
  or keeps stalling, up again once there's room, and remembers the step on the device. A copied channel over the cap
  is converted to it. Measured at 5 Mbit/s and 50 ms through the connector: no stalls in 76 s (was 11 s in 60 s).
  The remote smoke test checks it through a 5 Mbit/s upload and WittyRelay.
- **Live TV no longer freezes for a second with the sound behind.** To keep everyone at the same moment, the player
  jumped ahead whenever it was 3 s behind. On a slow link that landed past what it had loaded, so it dropped the
  segment on its way, stalled, fell behind and jumped again: at 5 Mbit/s and 50 ms, 49 freezes and 125 s frozen in
  5 minutes. Live TV now only catches up by playing 3 to 5% faster or slower, never faster with under a segment in
  hand, and jumps only when a real stall has left it 30 s or more out. Measured the same way for 10 minutes: no
  stalls after tune-in and no jumps. The web smoke tests watch a channel for 10 minutes on 2 CPUs and 2 GB behind a
  5 Mbit/s link.
- **A proxy that doesn't say who the visitor is isn't taken for the visitor.** A reverse proxy that sent headers of
  its own (`X-Real-IP`, `X-Forwarded-Proto`, `Via` and the like) but no `X-Forwarded-For` passed everyone on as
  itself: this computer, or a machine at home. Such a visitor is now an unknown one from the internet, from a
  listed proxy too, and a claim of HTTPS from a proxy that isn't listed counts only when that proxy is at home or
  on this machine. If your proxy is set up by hand, see that it sends `X-Forwarded-For` and is listed under
  trusted proxies in Settings, Remote Access; the common ones need nothing.
- **A profile kept on its device needs the parents' PIN to sign its other devices out**, as it does to sign out
  or switch profile.
- **Smaller safeguards.** One part of a module route's address can't hold a slash. A folder on another machine is
  recognised in one more of the ways Windows writes it. Two values used while signing a device in or joining a
  watch party are left out of the request log. A module's name is checked before its pictures are served. What
  an interrupted backup left in a backup folder you chose is cleared at the next start.
- **A backup is never made without its database.** If the copy of the database couldn't be read, the backup was
  made anyway with a note among its problems, and a scheduled one then removed the older, whole ones. It now fails.
  A restore that has to move files to another drive no longer depends on Windows being set to English, and a
  restore can't be taken back while its backup is still being unpacked.
- **The Mac installer always installs to Applications.** When macOS knew another copy of the app (one left in
  Downloads, say), the installer updated that copy instead, said it had worked, and the service then failed to
  start. The apps in the package are no longer relocatable.
- **Live TV's automatic quality keeps home and away apart.** The quality step was kept once for the device, so a
  phone that settled low away from home started low at home too, and climbed back with a fresh tune-in each step (and
  the other way round). The step is now kept for each kind of link: the home network (peer to peer across it included,
  which the server now tells the player), peer to peer from away, through a relay, and away some other way. A change
  goes straight to the step that fits rather than one tune-in at a time, never to a step the server's own limit would
  answer with the same stream, and the player says "Changing the quality to suit your connection…" while it does.
  The jump back to live after a long stall, which a thin buffer always cancelled, is made.
- **Copy playback report**, in the live player's quality menu: the last segments (when each was asked for, how long
  it took, its size), the buffers, stalls, how the device reaches the server, the quality step, the server's version
  and the encoder, as plain text to paste into a message. Nothing that signs in or finds the server is in it.
- **Sound and picture back together after 4× is checked on every build again.** The A/V test measures the return to
  1× against a fresh start at the same place, and on CI's one-processor runner it is back within 40 ms, so the check
  fails the build again (0.8.6 only reported it). Start checks average each start's flashes, keeping a flat 40 ms.
- **Apps can say what connecting is doing.** Each step in `pkg/connectsteps/steps.json` gains `doing`, the words an
  app shows while on it ("Looking for a way to reach your server…"), and the file gains `slow`, a hint shown after ten
  seconds ("This can take up to a minute the first time from away."), for WittyMediaClient's connecting screen
  (wittywilla/WittyMediaClient#173).
- **Live TV fills a tablet's width.** The page's margins left 23 px at each side of the guide on a tablet, either
  way up, as they did on a phone before 0.8.6. Live TV now runs to the edges up to 1180 wide, and on a touch screen
  up to 1366. A TV keeps its overscan margin. The smoke's layout check now fails at tablet sizes too when Live TV
  doesn't reach both sides.
- **Removing an account ends the invites made for it.** Account numbers are used again, so an invite link, a TV's
  code or a Connect a device code made for a profile that was then removed could sign its device in to the next
  account made, an administrator's included. They now end with the account (#845).

## 0.8.6-alpha

Released 2026-11-25.

A fix release for 0.8.5, mostly for a NAS or other small server in Docker: HDR films start again, regular playback no
longer opens on black with the sound behind, WittyTV tunes in without a frozen picture, and Settings keeps its menu.
Use client 0.6.4 with it. Docker users: as in 0.8.5, publish port **9796** (TCP and UDP) and pass `/dev/dri` for an
Intel or AMD graphics chip; **Settings → Live transcoding → Graphics** says what the server can use.

- **WittyTV: no sound before the picture at tune-in.** A channel's sound now starts with its first picture, and
  "Tuning…" stays until there is one, rather than giving way to a frame standing still while the sound plays. The
  sound comes back after a few seconds at most whatever happens, and a page playing in the background isn't held.

- **HDR films start again on a NAS without a graphics chip.** 0.8.5's image carries a Vulkan driver that runs on the
  processor (for games), and HDR films were tone-mapped through it: several times slower, and in a 2 GB container
  FFmpeg ran out of memory on the first segment, so the picture stayed black and the film never started. That driver
  isn't taken for a graphics chip any more: HDR is tone-mapped on the processor as in 0.8.4, and on a real Intel,
  AMD or NVIDIA chip as before. CI now starts open-GOP, HEVC 10-bit, late-sound and HDR10 test films from the start,
  part way and after a skip, and fails on a black or frozen picture or the sound out of step.
- **Sound and picture closer together after a change of speed.** Watching at 4× and going back to normal could leave
  the sound out of step with the picture until the next seek. After each real change of speed (half a step or more)
  the player now lines them up by itself, in the browser, the desktop app, and the Android and Apple apps (client
  0.6.4). Played straight from the file it's back within 20 ms. A video the server converts on a slow machine can
  still end up to about 60 ms apart after 4×; that part follows in the next release, and CI reports it meanwhile.
- **A NAS that can't keep up at a speed plays at the fastest speed it can, and says so** (web and Android), instead of
  stalling: it steps down to a smaller picture once, then caps the speed menu for that video.
**Settings keeps its menu, and every page reads from one edge (#763)**

- **Every Settings choice opens inside Settings, with the menu beside it.** Sign in a TV, Connect a device, Your year,
  Collections and playlists, Fix matches, Controllers, Help and Legal used to open as pages of their own with no menu.
  They now open beside the menu, under Settings' own title. Libraries opens Settings' own Libraries page. Opened any
  other way, each is the page it always was.
- **The menu no longer disappears on a laptop or a tablet.** At 1280 pixels wide and narrower, Settings showed the page
  alone, without its menu. The menu now stays beside the page down to a tablet's width. On a phone, Settings is the
  menu, then the page, with Back to the menu.
- **A module's settings stay in Settings.** Games & emulators threw you into WittyPlay's console. It is now a Settings
  page with a button that opens the console. A module's own page that the menu opens is drawn inside Settings.
- **Settings pages no longer shift sideways.** Each page's title and content started 5 pixels to one side or the other,
  depending on whether the page was long enough to scroll. Every Settings page now starts at the same place.
- **Module settings for WittyPlay opens again.** A group of settings without a title stopped the page with "This page
  ran into a problem".

Developer notes:

- `pages/settings/open.ts`: `inSettings()` gives a menu row's address inside Settings (`/settings/open/<address>`, or
  the web's own Settings page for it). `App.tsx` `PageRoutes` draws `/settings/open/*`, and a module's app route under
  `/settings/`, inside `SettingsPage`'s frame (its new `page` prop). `InSettings` tells a page it is there: `SpecPage`
  and Connect a device use `PageHead`.
- `test-layout.mjs`:
  - It takes its pages from the links the menu draws, not the raw paths in settingsmenu.json.
  - A new kind, `no-menu`, fails a settings page without the menu beside it (Back to it on a phone), or one that opens
    outside Settings. Before, a page that left Settings was skipped.
  - `align` covers titles a module draws itself and fails a centred title. It also fails a settings page whose title
    starts somewhere other than the others at the same size.
- **WittyTV: a quicker tune-in on a small server.** On a machine with up to four processors or 4 GB (a NAS, a
  container held to 2 CPUs), a live picture the processor converts now uses the fastest encoder setting, at most 1080
  lines, in 2-second segments, and a stream is ready after its first one. At 2 CPUs a 1080p HEVC 10-bit channel was
  converted slower than it plays, so the picture stood still at every tune-in; it now keeps up at 1.7 times, and the
  server has a stream ready in 2.3 to 3.5 s for an HDR10 channel (was 6 to 11 s), 1.6 to 2.1 s for HEVC 10-bit and 1.4
  to 1.9 s for H.264. Larger machines and graphics chips are as before.

- **Live TV fills a tablet's width.** The page's margins left 23 px at each side of the guide on a tablet, either
  way up, as they did on a phone before 0.8.6. Live TV now runs to the edges up to 1180 wide, and on a touch screen
  up to 1366. A TV keeps its overscan margin. The smoke's layout check now fails at tablet sizes too when Live TV
  doesn't reach both sides.
- **Apps can say what connecting is doing.** Each step in `pkg/connectsteps/steps.json` gains `doing`, the words an
  app shows while on it ("Looking for a way to reach your server…"), and the file gains `slow`, a hint shown after ten
  seconds ("This can take up to a minute the first time from away."), for WittyMediaClient's connecting screen
  (wittywilla/WittyMediaClient#173).
- **The processor's graphics drivers are called what they are.** Since 0.8.5 the image has Mesa's software drivers
  (llvmpipe for OpenGL, lavapipe for Vulkan), which WittyPlay uses to draw GameCube and Wii with no graphics card. The
  Graphics status (Settings → Live transcoding, `wittymediaserver hardware`, the log) now says "Software (no graphics
  chip)" for them, never a yes, including on a chip of another make that only they could serve. Nothing in transcoding
  uses Vulkan but HDR tone mapping, which refuses a software device; a test keeps it so (no Vulkan encoder, decode
  pipeline or named decoder; FFmpeg's automatic decoder choice only alongside NVENC). The no-card CI run checks both.
- **WittyTV: a quicker tune-in on a small server.** On a machine with up to four processors or 4 GB (a NAS, a
  container held to 2 CPUs), a live picture the processor converts now uses the fastest encoder setting, at most 1080
  lines, in 2-second segments, and a stream is ready after its first one. At 2 CPUs a 1080p HEVC 10-bit channel was
  converted slower than it plays, so the picture stood still at every tune-in; it now keeps up at 1.7 times, and the
  server has a stream ready in 2.3 to 3.5 s for an HDR10 channel (was 6 to 11 s), 1.6 to 2.1 s for HEVC 10-bit and 1.4
  to 1.9 s for H.264. Larger machines and graphics chips are as before.
- **WittyTV: no sound before the picture at tune-in.** A channel's sound now starts with its first picture, and
  "Tuning…" stays until there is one, rather than giving way to a frame standing still while the sound plays. The
  sound comes back after a few seconds at most whatever happens, and a page playing in the background isn't held.

- **Recent can be clicked into again (WittyPlay).** Moving the mouse across Recent's games kept changing which one was
  chosen, and the chosen one grows, so the game under the pointer moved and a click landed on another, or opened it at
  once. The fix for this (#547, for every row with a details panel or a growing card) was undone by a later merge (#558).
  It's back, as one rule in `web/src/ui/pointerChoose.ts` that every such row uses: a pointer only points, a click chooses,
  and a second click, a double-click or Enter opens; arrows, a remote and a pad move the choice as before. The chosen card
  is marked `aria-current`. A unit test fails if a row chooses on hover again, and `npm run test:pointer` checks Recent,
  Consoles and All games in a real browser (mouse across, click, click again, focus and Enter).
- **WittyTV: no frozen picture at tune-in on open-GOP H.264 (#760).** Some H.264 encodes, many Blu-ray ones among
  them, mark I-frames that aren't IDR frames as keyframes, with one IDR at the very start. A channel copied them as
  they were, so a player tuning in, or a programme joined part way through, had no frame its decoder could start from.
  Graphics-chip decoders, as most browsers, phones and TVs use, held the picture while the sound played, then showed it
  late. The server now looks at one keyframe of each such file and converts its picture when the keyframe isn't an IDR.
**Settings keeps its menu, and every page reads from one edge (#763)**

- **Every Settings choice opens inside Settings, with the menu beside it.** Sign in a TV, Connect a device, Your year,
  Collections and playlists, Fix matches, Controllers, Help and Legal used to open as pages of their own with no menu.
  They now open beside the menu, under Settings' own title. Libraries opens Settings' own Libraries page. Opened any
  other way, each is the page it always was.
- **The menu no longer disappears on a laptop or a tablet.** At 1280 pixels wide and narrower, Settings showed the page
  alone, without its menu. The menu now stays beside the page down to a tablet's width. On a phone, Settings is the
  menu, then the page, with Back to the menu.
- **A module's settings stay in Settings.** Games & emulators threw you into WittyPlay's console. It is now a Settings
  page with a button that opens the console. A module's own page that the menu opens is drawn inside Settings.
- **Settings pages no longer shift sideways.** Each page's title and content started 5 pixels to one side or the other,
  depending on whether the page was long enough to scroll. Every Settings page now starts at the same place.
- **Module settings for WittyPlay opens again.** A group of settings without a title stopped the page with "This page
  ran into a problem".

Developer notes:

- `pages/settings/open.ts`: `inSettings()` gives a menu row's address inside Settings (`/settings/open/<address>`, or
  the web's own Settings page for it). `App.tsx` `PageRoutes` draws `/settings/open/*`, and a module's app route under
  `/settings/`, inside `SettingsPage`'s frame (its new `page` prop). `InSettings` tells a page it is there: `SpecPage`
  and Connect a device use `PageHead`.
- `test-layout.mjs`:
  - It takes its pages from the links the menu draws, not the raw paths in settingsmenu.json.
  - A new kind, `no-menu`, fails a settings page without the menu beside it (Back to it on a phone), or one that opens
    outside Settings. Before, a page that left Settings was skipped.
  - `align` covers titles a module draws itself and fails a centred title. It also fails a settings page whose title
    starts somewhere other than the others at the same size.
- **Music visualizer: an effect hears the music after Bars.** In Chrome, Edge and the desktop app, choosing a
  WittyVisualizer effect while Bars was showing gave an effect that moved but heard only silence, and it stayed silent
  for the next songs: Bars, handing over, switched off the copy of the sound the effect was listening to as well.
- **Music visualizer on a server without WittyVisualizer.** An effect chosen earlier (or on another server) drew
  nothing at all there; the player's own Bars now stand in. `npm run test:visualizer` checks every way into the full
  player (mini player first, straight away, Next, pause and play, Bars then an effect, no module).
- **Music visualizer: no empty screen while an effect loads the first time.** Opened with an effect chosen, the full
  player showed nothing for the seconds the effect took to arrive from a new server; Bars now swell gently under it
  until it fades in.
- **Live TV: +30 is back, up to live.** At the owner's request, the jump forward returns to the live player (#688 had
  removed it). +30, the timeline, Right, Fast forward and Next (outside an ad break) go ahead no further than the live
  edge, and +30 is greyed out there. Back to live stays.
- **WittyTV: leaving full screen keeps the channel where it was.** Back in the guide, the first row was highlighted for
  a moment before the channel just left; the little TV took that, dropped the channel playing and tuned it again a
  second later, at another point in it (and anyone who had paused or gone back lost their place). The guide now keeps
  the channel just left until the highlight reaches its row. `npm run test:tv-handover` checks the round trip.
- **WittyTV: a picture that stands still while the sound plays on is put right.** The web player (and the apps that
  show it) watches the pictures it presents. When the clock runs on for a second with no new one, as when a
  decoder can't start at a tune-in or a programme join, the sound is silenced and the player seeks to where it is,
  which starts sound and picture again together; the sound comes back with the picture. A few tries a stream at most,
  and never for a hidden page playing sound alone.

**Live TV in the phone app (#765)**

- **Nothing behind the app's bars.** "Customise this page" under Live TV sat behind the floating bar, in the app and
  on the website on a phone, since 0.8.5. It now sits above the bar.
- **A phone on its side shows one top bar.** Inside the app the website hid its own bars only on a phone held upright,
  so on its side the website's top bar appeared under the app's, with no room kept for the app's floating bar. It now
  steps aside at any phone size.
- **Every button for the programme can be seen.** On a phone they were a row that scrolled sideways, with half a
  button at the edge and Channel up, More about this programme and Day out of sight. They now wrap onto a second line.
- **48 by 48 for a finger** on Live TV's buttons and the preview's own. On a touch screen the preview's bar keeps
  sound, full screen and close; the resize corner and its − and + are for a mouse.
- **The channel's banner clears the player's buttons on a phone on its side**: one low band with the number, the
  programme and how far through it is, instead of a box drawn beneath −10 and play.
- **Live TV fills a phone's screen.** The page's side margins and the space round Live TV's panel were a frame of
  empty space round every part of it on a 412-wide phone. Upright, the preview is the screen's width. A TV keeps its
  overscan margin.
- **The player's −10 and play step aside** while it shows a message (a channel that can't be watched) or a break's
  "We'll be right back" card. They were drawn over the message and its buttons.
- **The layout check runs as the phone app shows a page** (`LAYOUT_APP=1`, upright and on its side, Live TV's full-screen
  player and a channel's message included), in the smoke tests. It fails when Live TV doesn't reach a phone's sides.

## 0.8.5-alpha

Released 2026-11-25.

A release for NAS and Docker: games, playback and pairing now work in a container on a small machine with no
graphics card, and the module store opens again.

**If you run the server in Docker:** publish port **9796** for TCP and UDP beside 9797, so devices away from home can
connect peer to peer, and pass `/dev/dri` (with its group under `group_add:`) to give games and conversion an Intel or
AMD graphics chip. [docs/DOCKER.md](docs/DOCKER.md) has both, and **Settings → Live transcoding → Graphics** says what
the server found.

**Playback on a NAS (#752)**

- **Smoother playback on a NAS or other small server.** It converts video ahead at the speed you're actually watching,
  and switches to a faster setting by itself when it falls behind, instead of pausing every few seconds.
- **The Android app no longer gives up** with "Lost contact with your server" while a slow server is still converting;
  it waits and keeps going. The server answers "not ready yet, try again" (503 with Retry-After) instead of an error.
- **4K films no longer stop straight away** on a small NAS without a graphics chip: they're converted to 1080p. Passing
  the NAS's Intel graphics in (above) is the real fix for 4K.
- **Conversion keeps to a container's processor limit**, not every processor of the machine it runs on.

**Module store (#694)**

- **The module store opens again.** On 0.8.4 it covered the whole app and couldn't be scrolled: a style from the
  screen-time page also matched the store's pages. Fixed by #695.

**Pairing (#683, #692)**

- **Invite links outlive a restart.** Codes on screen end with a restart, and say so ("restarted"). An invite is
  used up only by a device the server actually takes, the owner's WittyRelay hears about a new device before the
  device is answered, and a new code no longer cancels one that's still on screen.
- **A TV code typed in from away reaches a server behind its router.**

**Connecting a phone to a server in Docker (#683)**

- **A phone at home connects to a server in Docker by its QR code.** In a container the server only knows the
  container's own addresses, which nothing else at home can reach, and apps can't find it on the network. **Connect a
  device** now uses the address its page was opened at: as the address at home, and in the QR code with the code, so
  an app at home that scans it signs in straight away, with no peer-to-peer connection needed.
- **Peer to peer works from a container.** The image listens for peer-to-peer connections on a fixed port, **9796**
  (UDP and TCP), and the compose files and NAS guides publish it. Containers made before need the two `9796` lines added
  to `ports:` ([Docker](docs/DOCKER.md#devices-away-from-home)). Without them a phone could be added to **Devices that
  may connect** and get no further. Outside a container, set the port with `WMS_P2P_PORT` or `-p2p-port`.
- **Connect a device says which port to publish** when the server runs in a container and devices away from home
  can't connect yet.
- **A device isn't shown as connected until it is.** Showing an invite puts a device on **Devices that may connect**,
  but 0.8.4 then called it "Connected through a relay" though nothing had got through. Until its first request does,
  it says **Invited — hasn't connected yet**, and when the server knows why not (it reached the server only through a
  public relay, which carries an invite and nothing more) it says that and what to do.
- **The QR code carries the owner's own WittyRelay** when there is one, first, ahead of the server's name if they
  don't both fit: away from home it's often the only way in. QR codes now go up to 412 bytes (version 15); a pairing
  link stays under 330.
- **Each device's Remove button is in its own row** under **Devices that may connect**, not below the list beside the
  next heading.
- **An app keeps the way in through the owner's WittyRelay.** The addresses an app keeps for next time were capped at
  twelve, direct ones first, so a server with many addresses (Docker bridges, VPNs, several networks) pushed the relay
  circuit from the invite out of the list, and the app couldn't reconnect from away. Now relay circuits come first (up
  to four, the invite's ahead of the rest), then public addresses, then at most two private ones, a home network's
  ahead of a container's. This is in the library the desktop and Apple apps use; Android already kept circuits.

**Live TV (#687, #688)**

- **Sound and picture stay together across programme changes.** A library channel joined part way into a programme
  (tuning in, after every ad break, Start over and rewinding) began each programme with up to a couple of seconds of
  picture alone: the copied picture started at the keyframe before the place, the sound at the place. Players froze the
  picture there, then played on with the sound out of step. Both now start at the keyframe. A test in CI plays four
  programmes across three joins and checks that sound and picture start and end together, with no gaps and no frozen
  picture.
- **No skipping ahead on live TV.** The live player has no +30 any more, and its timeline can't be dragged or keyed
  past where it's playing. Right, Fast forward and Next (outside an ad break) don't move a channel on. Back, Pause,
  Start over, Skip break and Back to live stay.

**Games in Docker**

- **Games can use an Intel or AMD graphics chip in Docker.** The image had no OpenGL library (libEGL) and no Vulkan
  drivers, so WittyPlay found "no graphics card" on every NAS, even with `/dev/dri` passed in. It now has Mesa's EGL,
  OpenGL and Vulkan drivers on every architecture (iris and anv for Intel, radeonsi and radv for AMD, and llvmpipe and
  lavapipe on the processor), about 21 MB more. With no card, GameCube and Wii can now draw on the processor too. An
  NVIDIA card gets its graphics libraries for games (`NVIDIA_DRIVER_CAPABILITIES` includes `graphics`). With WittyPlay
  0.7.21, a chip that can't be used says why: no `/dev/dri` passed in, or the group to add under `group_add:`.
  [docs/DOCKER.md](docs/DOCKER.md#intel-and-amd-graphics-for-games) and the
  [UGREEN guide](docs/DOCKER-UGREEN.md#5-games-on-the-graphics-chip) say how to set it up and check it. CI checks
  the image's OpenGL and Vulkan on the processor, with no card, on amd64 and arm64.
- **The server says what the graphics chip is used for, and why not.** A *Graphics* block in Settings → Live
  transcoding, the end of `wittymediaserver hardware`, and one `graphics:` line in the log at start say, for video
  encoding, games' OpenGL (EGL) and games' Vulkan, yes with the driver or no with the reason: no `/dev/dri` passed in,
  the group to add, an image with no libEGL, or only the processor's (llvmpipe, lavapipe).
- **Games play in Docker, with WittyPlay 0.7.19.** On a NAS with Docker's usual network, games started but no picture
  ever arrived: WebRTC could only offer the container's private address, and the WebSocket the player should have
  fallen back to was refused. The fix is all in WittyPlay, which updates from Settings, Modules on any 0.8 server.
  [docs/DOCKER.md](docs/DOCKER.md#games) now says which consoles play without a graphics card, how to give games an
  Intel or AMD card through `/dev/dri`, and how to have WebRTC in Docker (one published UDP port, or the host's
  network). docker-compose.yml has the UDP port as a commented line.
- **CI plays games in the image.** `scripts/test/docker-games.sh` runs it locked down with no card, installs WittyPlay
  from a test catalogue, downloads two real cores and checks both send pictures over the server's port, on amd64 and
  arm64. The Dockerfile takes `GOTAGS` for that test build.

**Layout (#678)**

- **Every Settings page reads from one edge, with WittyPlay installed too.** A page's title, lead and buttons start
  where its sections start, and Connect a device on Remote access does too. With WittyPlay installed, an old copy of
  the server's settings stylesheet in its bundle pushed every page's title off to one side and the menu under the top
  bar; WittyPlay 0.7.19 drops it (wittywilla/WittyPlay#121). "Remote Access" is "Remote access", as the menu says.
- **Nothing sits under the top bar, whatever the layout.** Settings' sticky parts (the menu, the strip of links, You's
  picture and name, the pages editor's toolbar) stop below the bar's measured height (`--bar-space`), so a floating
  glass bar, a cable box's bar or a taller one no longer covers them. At the end of a short page the menu isn't pushed
  under the bar: the version line it already shows isn't repeated under the page, and the menu ends above whatever is
  docked at the foot.
- **A link to part of a settings page lands below the bar and the strip of links**, whether the strip is drawn yet or
  not, and stays there while a slow page finishes arriving. The menu's Password row lands on Your account.
- **From away** says Connect a device once, not as the page's title and again on the card under it.
- **A layout check** (`npm run test:layout`, in the smoke tests, which install WittyPlay and WittyTuner) opens You,
  every page the settings menu opens, every other settings page and the ones modules add, at computer, laptop, tablet,
  phone and TV sizes, in any layout (`LAYOUT_LOOKS`). It fails on anything under the top bar (as a page opens, after
  scrolling, and after a link to a section), a Settings title out of line with its content, centred words in an
  off-centre box, a Title Case title, and a heading said twice.
**Layout outside Settings (#679)**

- **Nothing slides under the top bar, whatever its style.** Every part that stays put as a page scrolls (a library's
  sort bar, the music bars, Help's list of guides, the design page, the theme preview) sticks where the bar really
  ends, as the bar measures it, not at a fixed 64 pixels, so the floating glass bar and the taller bars no longer cover
  them. Jumping to a month on the photo timeline or to Albums on an artist lands below the page's own sticky bar too,
  and so does a control reached with Tab.
- **A book, a photo or a home video with no backdrop starts below the bar.** Its cover and title were pulled up under
  the bar, as if a picture ran behind it, on a laptop's 1280 by 720.
- **Live TV no longer slides under the bar when you press Tab.** The page fills the window again (the guide had
  stopped doing so when Live TV moved into the server-drawn page), and a box that hides what overflows it can't be
  scrolled by focus any more: Tab to the guide's buttons moved the whole page up under the bar, with no way back.
- **A page reads from one edge.** Help's title and lead start where its sections start, instead of a centred title
  over left-aligned guides, and its search box and guides line up. Only a standalone page (signing in, Who's watching,
  an error) centres its card's title. On a phone a library's ⋯ and search line up with its title, and setup's
  Customize is as wide as the buttons under it.
- **Photos says "Photos" once.** A page whose first row has the page's name shows that row's heading only.
- **TV mode: everything a remote lands on is at least 48 by 48.** Page tabs, sort menus, the links under a sign-in
  card, the player's corner buttons and episode links grow to it.
- **A layout check for every page outside Settings** (`npm run test:layout-pages`, in the smoke tests) opens home, the
  libraries and a title of each, search, music, games, Live TV, Help, the review pages and the signed-out pages at a
  computer's sizes, a phone and in TV mode, and under the floating glass bar. It fails on anything under the bar,
  sideways scroll, a title and its sections in different alignments, centred words in an off-centre box, a heading
  said twice, a control with no focus ring, Tab scrolling a box that hides its overflow, and a TV target under 48.

## 0.8.4-alpha

Released 2026-11-24.

**Languages (#497, #498)**

- **What the server says follows your language.** Backup parts, Remote Access status, the peer-to-peer list, one-click
  channels and every other sentence the server sends are now marked for translation and shown translated where a
  translation exists. German has the ones that were reported; the others follow in the translation pass. A check in
  CI stops new English slipping past.
- **Arabic and Hebrew keep Latin titles in order.** A file name such as "00-aurora-…-2019" or a title's "2 hr 10 min"
  no longer has its digits and dashes moved, and a long title is cut at its end. A screenshot test walks the pages in
  both languages.
**Lighter on a small machine (#643)**

- **An idle server on a small machine is about six times quieter.** Go's execution trace, kept for developers' crash
  reports, woke it about 3,500 times a minute; it is now off by default on tiny and small machines (turn it on in
  **Logs**). On two processors: 0.04 % of one while idle, down from 0.25 %.
- **A server in a container held to two processors now counts two**, not every processor of the machine it's on, and
  holds itself back to match.
- **First scans of films are about a third quicker**: the next films' details are read while one is added.
- **The web app fetches its font once**, not on every visit (a second visit to Home: 424 KB down to 24 KB), its first
  download is smaller, and scrolling a big library no longer draws every card again (2,219 renders for 1,500 films,
  down from 298,565).
- **New page: Minimum hardware** (docs/MINIMUM-HARDWARE.md): what a Raspberry Pi, an old laptop and a NAS can do, and
  what needs a graphics card, from measurements on a two-processor container. Budgets for the web app's download and
  the server's memory, scans and pages are now checked on every change (docs/PERFORMANCE.md, "Budgets").

**Sign-in and other standalone pages (#624)**

- **Sign in, Who's watching, Sign in with your phone, can't reach the server and the error page are one centred card**
  with your server's logo and name at the top. They fit a 1280×720 screen without scrolling, on a TV too.
- **Sign in with your phone** has one heading and one sentence. With a QR code, the code and PIN sit beside it. On an
  address only this computer can use (127.0.0.1), there's no QR code, which a phone couldn't open, and the code leads.
- **The app's "this address is for the app" page** is no longer bare black text. It's the same card, with a line on
  what to open instead.
**First-time setup (#610, #550, #494)**

- **Six plain steps instead of twelve:** Welcome, Your account, Modules, Your media, Look, Finish. Each page has a short
  title, one sentence and one main button, with the usual answer already chosen. The language is on Welcome, the
  server's name is on the account page, and Live TV and Games follow Your media when they're installed.
- **Customize:** every other choice (time zone, two-step sign-in, module updates, details beside your files, colours,
  the TV guide, the home network, posters and keys, logos, lyrics, karaoke voices, streaming lists) waits behind the
  step's Customize button, already answered.
- **Advanced setup**, on Welcome, goes through every choice a page at a time, next to the step it belongs with.
- **Finish** offers Connect a device (the same code and QR code as Settings → Remote Access), adding a profile, and
  this screen as a TV, with the server's address and Copy.
- Fixed: picking a kind of library brings its form into view; the Games page counts a games library made anywhere;
  closing the modules dialog no longer stops installs; the browser tab follows the page; no module requests or warnings
  before the account exists.
- **Sign in:** the server is named once, the page is one centred column, and a wrong password on a chosen profile says
  so ("That password isn't right").
**Parental controls (#649)**

- **Live TV is checked programme by programme.** Antenna, cable and IPTV channels now go by the guide's rating: a
  programme above a profile's TV limit isn't shown when tuning in, stops a stream when it comes on, and can't be
  reached through catch-up. Library channels are held to the same. A programme the guide doesn't rate counts as
  unrated.
- **Ratings country** (Settings → Profiles): titles keep that country's age rating, with the US one when it has none,
  and ratings are read as that country's, since letters mean different ages in different places. Settings offers the
  boards of 21 more countries.
- **Explicit songs are known.** A song's explicit or clean label is read from its file when it is scanned, so an age
  limit keeps explicit songs from kids.
- **The parents' PIN keeps a kids' profile on its device.** With **Ask for the parents' PIN to switch away or sign
  out**, switching to another profile, signing out, or picking a profile with no password on that device's sign-in
  screen asks for the PIN. A parent's own password works too.
- **Limits, for a parent:** a parent changes a kids' profile's screen time, bedtime and age on the child's own device
  with the PIN.
- **New kids' profiles start kid-safe:** no explicit songs, no antenna or IPTV channels, at home only, no recording,
  downloads, sharing, comments, watch parties or playing on other devices, two hours of screen time on school days and
  three at weekends with a bedtime, and the PIN to leave. Profiles made before keep their limits.
- **A friendly "time's up" page** for kids' profiles: one card with the server's name, saying why and when they can
  watch again, with **Ask a parent** and **Switch profile**, on a computer, a phone and in TV mode.
**Clone a station (#622)**

- **A channel can follow a real TV station's schedule, played from your own files.** On **Channels**, press
  **Clone a station**, pick where the guide comes from (TVmaze's free public schedule, an XMLTV link or file, or the
  guide your tuners and IPTV playlists already have), the days and the station. Every programme is matched to your
  library by series, season and episode, episode title, air date and metadata ids, with how sure each match is.
- **What you don't have is filled in**, and each slot says how: the closest episode of the same series, another
  episode of it, a similar show (genre, network, era, rating), or whatever fits the time. Green, amber and red show
  exact matches, stand-ins and gaps, and **Swap** chooses another in one press.
- **It keeps to the station's clock**, with commercials on by default: spread through each programme at its natural
  breaks where your files mark them, from the programme's own era first. **Advanced options** has the matching rules,
  how many breaks, repeating, the time zone, a shift, and **Follow the station**, which reads the guide again each week.
  Only the guide's words are used: nothing is recorded or decrypted. See docs/CHANNELS.md, "Clone a station".
**Connecting another device**

- **A link or QR code works from away through your own WittyRelay (#614).** A device that had never been at home
  couldn't join when the server's only way in was its own relay, which lets through only devices the server has
  listed. While an invite is open, the server now also lists a single-use key made from it, which the app uses only to
  show the invite; the relay still lets through no key the server hasn't listed.
**Players (#470)**

- **A TV remote's Up and Down no longer change the volume of a film.** A TV has a volume of its own: on the picture,
  Up brings the controls back and Down goes into them, at the timeline. On a computer Up and Down still set the volume.
- **The quality menu never offers more than the original has.** A 1080p film of 6.4 Mbps no longer lists "1080p,
  about 8 Mbps"; Original covers it, and the smaller sizes are held to the original's rate.
- **Live TV on a phone gets the simple bar,** as films do: channel up and down, the last channel, now and next and the
  guide are in its Options sheet. Live TV no longer has a speed setting.
- **Picture in picture** is in the player's More menu (and a phone's Options sheet) where the browser has it. Not on
  a TV; the apps use their system's own.
- **On a computer, the music bar no longer shows the page's words in the gap under it.**

**Pages (#438)**

- **WittyTV's channel pages start where every other page starts,** at the top and on the page's left edge, not lower
  down in a narrower column of their own.
- **The chosen game on WittyPlay's home rows stays inside its row.** It grew twice, so its top ran under the tabs and
  the first one started off the left edge of the screen.

**Libraries**

- **An episode whose title starts with a number keeps it.** "S01E05 - 80's Cats" is episode 5, "80's Cats", not
  episodes 5 to 80 called "'s Cats". Run **Scan for changes** to correct ones already scanned.

**Settings, the same everywhere (#612)**

- **One settings menu on every device.** The web (computer and phone), its TV mode, the desktop app, and the
  Android and Apple apps show the same groups and rows, in the same order and words: the Android phone app's You
  page. On a computer and a TV the person is on the left and the groups on the right, and each settings page has the
  same rows beside it. The list comes from the server (`settingsMenu` in its catalogue, docs/SETTINGS-MENU.md).
- **A TV shows every row, and says where to change the ones it can't.** Such a row stays in its place, says what is
  set (Remote access: Off, Live transcoding: Graphics chip…), and opens a panel with that setting's own address and
  QR code to open on a computer or phone.
- **Module settings and Module store sit side by side** under Modules (both were called Modules before, in two
  places), and each page links to the other. **Look** is now **Layout**, beside Edit layout and Theme.
- **Choose colours has no preview,** only the theme cards, like Choose a layout.
**Player, detail page and live TV (#634)**

- **A click on the faded control bar brings it back.** A click where the seek bar sits, a moment after the controls
  have faded, used to pause the film. Now it shows the controls instead.
- **A title's languages are a short list.** A film with 35 subtitle languages shows six, then "+25 more", which shows
  the rest. The facts under a title sit in a grid with room between each label and its value.
- **A break between programmes is named as one.** The guide and Home's On TV now said "We'll be right back" as if it
  were a programme. A gap is now "Short break" (or "Off air" for an hour or more), and "Next" always names the next
  programme.

**Notifications (#654)**

- **A bell beside Activity, for each profile:** new episodes of shows the profile can watch, finished recordings,
  and for administrators failed scans, module updates and server news. Mark one or all read; in TV mode it's the
  last pill in the bar. Settings → Notifications chooses which kinds each profile gets.
- **Email and webhooks for administrators,** off until turned on, through your own mail server or a web address you
  enter. A backup made without a password leaves their addresses and secrets out.

**Live TV: start over and time-shift (#655)**

- **Start over, pause, rewind and skip breaks** on library and custom channels (cloned stations too), for one viewer
  while the channel keeps running live for everyone else. **Back to live** is one button, and **Skip break** jumps a
  whole run of bumpers and commercials on a started-over programme. Parental limits apply to every one of them.
- **Start over on a phone** is in the player's Options sheet (#667).

**Search (#645)**

- **One search across every library:** grouped by kind, typo-tolerant, recent searches per profile, voice where the
  device offers it.

**Library health and backups (#646, #647)**

- **Settings → Library health** lists what needs a look (files that have gone, titles with no match, possible
  duplicates, odd names, NFO files and artwork) with the fix beside each.
- **Scheduled backups can go to a folder of your own,** such as a second drive. A folder that isn't there (a drive
  not plugged in) is never written to: the backup says why instead.
- **Pause for scenes:** opening the scenes panel pauses the film on phones and TVs, or on every screen if you choose
  (#632).

**Modules**

- **A module that is only slow to start no longer looks like a crash in the log.** When a module's helper doesn't say
  hello in time, the log now says the server stopped it, and says so when it wrote nothing, rather than "exit code 1"
  with nothing to go on.

- **A module that is too slow to start says so.** The log reads "stopped by the server: no hello within 45s" with
  what the module wrote, instead of a bare "exit code 1" (#671).

**Modules in this release:** WittyPlay 0.7.18 (console photo switches a remote can reach; N64 homebrew and the
graphics card check on Linux; games on phones).

**WittyMediaClient 0.6.2** goes with this release: the same settings menu as the web, the notifications bell, the
parents' PIN to leave a kids' profile, start over and time-shift, voice search, and new native player menus.

## 0.8.3-alpha

Released 2026-11-24.

**Player (#632)**

- **The film waits while you choose a scene** on a phone, a tablet or a TV, and plays on when the scenes close. On a
  computer it keeps playing; **Viewing settings → Pause for scenes → Every screen** makes it wait there too.

**Connecting another device (#605)**

- **Your own WittyRelay shows its health.** Under **Your own WittyRelay** (in **Technical details and other ways in**),
  a dot and a line say whether the relay is good, busy, full or starting, and how much of it is in use. It's renewed
  with every registration. Older relays don't say, and no line is shown.

- **One way to connect a device, at the top of Settings → Remote Access** (and on the From away page): it says
  whether devices away from home can connect, then **Show a code** gives a short code and a QR code. Type the code on
  a device on your home network (**Add a server → Enter a code** in WittyMediaClient), or scan the QR code or paste the
  link (under **More options**) from away. Whichever is used first ends the other; it works once, for fifteen minutes.
  The code is checked without being sent: the server that made it proves so first. The rest of the page (peer-to-peer
  settings, private networks, the router, HTTPS, limits) is folded under **Technical details and other ways in**.
- **The QR code for joining from away is drawn again.** The link it held had grown too long for one, so none appeared.
- **The code a TV shows for joining from away is no longer offered on the server**: it depended on the public address
  book finding the server, which too often it didn't. A TV signs in at home with **Sign in a TV**, as before.

**Games on a phone**

- **Games start on a phone away from home again.** With WittyPlay 0.7.13 and later, a game reached from away no
  longer stops at "Waiting for the first picture" or a raw "the first message must be the hello" message, and the
  Android app no longer shows "This address is for the WittyMediaServer app on this device only".

**Fixed**

- **Setup's fixes from 0.8.1 are back (#623).** A later change had quietly undone them: setup's last page again shows
  no address on a server that only this computer can reach (#536), setup and Settings again ask for a saved
  TheTVDB, TMDB or Musixmatch key with an empty field (#534), and the converter again counts every format (#535).
- **A library waiting for its first scan says so (#617):** "Waiting to be scanned", then "Scanning…", not an empty
  page. Search lists titles that start with the word first, and finds songs by their artist. Settings' **Channels &
  tuners** is now **Library channels & WittyTV**, and What's new is plain text.
- **Pages, headings and side-by-side groups are centred the same way everywhere (#611),** with no empty band on the
  right of Settings on a smaller window.
- **A module's helper that stops is started properly again (#596),** and why it stopped reaches the log.
- **A 4K screen's backdrop is the 2560-wide copy, not the original (#598),** so it loads faster.

**Modules in this release:** WittyPlay 0.7.14, WittyStats 0.3.1, and updated dependencies in WittyPhotos 0.5.5,
WittyPDF 0.4.4, WittyCD 0.3.4, WittyRigs 0.4.3, WittyCouch 0.4.4, WittyBluray 0.5.3, WittyDVD 0.5.3,
WittyIntegratedFileBrowser 0.4.3 and WittyDisc 0.3.6.

**WittyMediaClient 0.6.1** goes with this release: its **Enter a code** uses the new Connect a device, and its
Android app is now signed with one permanent key, so later versions install over it. Uninstall 0.6.0 once first.

### Developer notes for 0.8.3-alpha

- New routes `POST /api/connect/hello` and `/api/connect/answer` for Enter a code (#608); `RelayOffer.Health` (#620).
- docs/GAMING-STREAM.md: nothing is sent before a game stream's hello (#607).
- CI: jobs side by side, caches from master only, known.json checked, flaky tests fixed (#616).
- Updated dependencies from dependabot (#625).
- gorilla/websocket moves to its fixed commit for GO-2026-6278 (a weak random mask key).
- `scripts/set-tag-rules.sh` covers WittyRelay (#626); docs/PUBLISHING.md lists every repository that needs
  `SITE_BUILD_TOKEN` (#619).

## 0.8.2-alpha

Released 2026-11-23.

**Safer**

- **Peer-to-peer: a device you take off the list is signed out (#589).** Removing a device from the peer-to-peer list
  closed its connections; now it also ends the sign-ins it used over them. Sign-ins on your other devices stay.
- **Peer-to-peer: stricter limits and cleaner names (#591).** Tries at an invite or a code are counted per address
  first, so one busy address can't hold up everyone else's invites. Names that come from elsewhere (an invite's server
  name, a device's name, what a relay says about itself) lose control characters and the invisible characters that
  turn text around.
- **Backups without a password leave relay access keys out (#590),** as they already left out other keys and secrets.
- **Sign-ins stay out of picture and video addresses (#575).** The server's own web pages no longer put the session
  token in the addresses of pictures, videos and downloads, so it can't end up in a log or a copied link.

**Music, TV and artwork**

- **One album folder is one album (#577).** A compilation whose songs each have their own artist was split into one
  album per artist; it's now one album, by the artist the folder above is named after or by **Various Artists**.
  Album names that differ only in spacing or case ("2.5 beats", "2.5beats") are one album too. A **Scan for changes**
  applies it.
- **TV mode's album and artist pages use the whole screen (#580),** with one stop per song for the remote and a music
  bar sized for a TV.
- **A renamed or removed picture beside the media is found again (#584),** instead of a broken image. The server looks
  for the next best picture in the same folder, and a **Scan for changes** fixes the rest. A drive that's away changes
  nothing.
- **Changing quality keeps the sound (#578).** A film started part-way in its original quality, or resumed, could play
  without sound, or stop with an error when the quality changed.
- **On a phone, the category bar opens at its start (#579),** with Featured in view.

**Libraries and modules**

- **Any library can be read-only (#574),** games among them: Settings → Libraries has a **Read-only** switch on every
  library with folders.
- **A module page that doesn't exist says "page not found" (#593),** instead of a broken page.
- **The log no longer calls it a server error when a viewer leaves mid-request (#582).**
- **Scans use less memory on big .wittyinfo archives (#587).**

**Modules in this release:** WittyModule 0.5.6, WittyPlay 0.7.12, WittyTuner 0.5.1, WittyPhotos 0.5.3, WittyComics,
WittyEbook, WittyPDF, WittyVisualizer and WittyCouch 0.4.3, WittyCD 0.3.3, WittyRigs 0.4.2, WittyBluray and WittyDVD
0.5.2, WittyIntegratedFileBrowser 0.4.2 and WittyDisc 0.3.5. Each module's own changelog says what changed; many make
TV remotes' Back button work and stop showing keyboard keys on a TV.

### Developer notes for 0.8.2-alpha

- New route `PUT /api/libraries/{id}/read-only` (admin), in CLIENT-API.md, SECURITY-ROUTES.md and openapi.json (#574).
- `sessions.p2p_devices`, migration 40 (#589); `p2p.CleanName` (#591).
- Fuzz tests for playlists, .wittyinfo, XMLTV (#576) and the transport stream reader, now 97% covered (#594);
  network-simulator scenarios for strangers, revoked devices and bad links (#599).
- The docs contract checks sign-in enforcement on every build, and the modules job can't skip (#586).
- CI: cheaper hashes, a copied database per test and the race detector in four shares (#585); two flaky tests fixed
  (#569); code nothing calls removed (#588); one guide for the Mac (#573).
- A published release starts the website's build when `SITE_BUILD_TOKEN` is set (#603, docs/PUBLISHING.md).

## 0.8.1-alpha

Released 2026-11-23.

- **Live TV's channel banner shows for 3 seconds (#556).** Choosing a channel shows its name and what's on for three seconds instead of seven, then gets out of the way.
- **Albums on more than one disc, in order, with their covers (#558).** A 2-CD album whose files have no disc tag listed
  its songs 1, 1, 2, 2, 3, 3… across both discs, and a TV showed only the first two. The disc is now read from the name
  when the tags don't say (`201-artist-title.flac` is disc 2, track 1; so is `2-01 Title.flac` or a song in a `CD2`
  folder), and every app heads each disc's songs **Disc 1**, **Disc 2**, numbered from 1 again. A release's own picture
  (`000-artist-album.jpg`, `Album (Front).jpg`) is now the album's cover when there's no `cover.jpg` or `folder.jpg`,
  as long as the picture is whole (a cut-short one leaves the art inside the songs). Both apply with an ordinary
  **Scan for changes**: the files aren't read again. A picture the server can't make smaller (some release groups'
  JPEGs) is sent whole instead of "no artwork".
- **A TV's album page, rebuilt (#558).** The cover (or a tile with the album's name when there's none) with the title,
  artist, year, songs, length and genre beside it; **Play**, **Shuffle** and **More** (Add to queue, Go to artist,
  Share); the songs right under them, a guest's name under its song ("Lady Gaga Feat. Beyoncé"), a playing mark in
  place of the playing song's number, and the remote scrolling the list. The keys along the bottom are one short line.
  For the apps: a DetailHeader's `menuAfter`, the `shuffle`, `queue` and `artist` actions, a TrackList's `discs` and a
  Track's `disc` and `credit` (docs/SDUI.md). A playlist of songs shows square covers, not posters cut to a portrait.
- **TV mode shows no keyboard keys (#558).** The bar of keys along the foot of every TV page ("Enter Select · Esc Back
  · Ctrl+[ …", then the remote's after a key was pressed) is one **Keys** button now, which opens the remote's or the
  controller's keys in a dialog (Back closes it). Now playing and karaoke drop their keyboard footers on a TV, More
  info drops its "I", and the player's **Keyboard shortcuts** is **Keys**. Every key still works; a computer out of TV
  mode shows them as before. `npm run test:tv-keys` checks every TV page at 1920×1080 and 1280×720.
- **TV mode's guide fits a TV.** At 1080p and 720p the guide shows at least five whole channels, never one cut in
  half, and moves a whole row at a time; the preview starts smaller and the programme's details take less room. The
  bar of guide buttons and keys along the foot is behind a **Shortcuts** button beside the channel set (closed at
  first, remembered on the device; the remote's Menu opens it and Back closes it; letters and colour buttons work
  either way), and a **Help** button lists what the remote does and the full legal words, which otherwise sit on one
  line. As in the Android TV app (WittyMediaClient #84).
- **Readable titles and text on every theme (#444).** Words over a picture (Home's billboard, a title's page) now sit on a scrim in the theme's own page colour, so a light theme puts dark words on a light wash and a dark one the reverse, and a test checks the drawn page's contrast on every bundled theme. The web app's icons (favicon, home-screen and install icons) are redrawn in the themes' new colours, so a browser or phone that kept the old icon shows the new one once it fetches it again.
- **TV mode keeps to what a remote does well (#469).** Editors with many fields, typing, files or drag handles (libraries, pages and menu, channels and bumpers, transcoding, network, remote access, logs, modules, backups, the theme maker, the layout editor and more) show a card in TV mode instead, with what is set now. On a TV device (the TV apps, Plasma Bigscreen, a TV's own browser) it says to use the WittyMediaClient app on a Windows or Mac computer, or a web browser, with the page's address and a QR code; on a computer in TV mode it says to leave TV mode, and its Leave TV mode button opens the same page in the normal layout, with Back to TV mode there. Playback, profiles, security and sharing show their values without changing them. Browsing, playing, Live TV, WittyTV, karaoke, music and every console and controller setting stay as they were. One table (`pkg/sdui/data/tvlevels.json`, in the SDUI catalogue as `tvLevels`) decides it for the web app and the TV apps; pages, module settings pages and their rows can say `tv` themselves. `GET /api/sdui/tv-summary/{id}` gives the card its lines. Settings on a television opens on its menu. See docs/TV-MODE.md.
- **The card for a computer's settings is centred** in TV mode, as the sign-in screens are: the screen's name, one line, the QR code large with the address under it, what is set now, and Back focused. The Android TV and Apple TV apps draw the same card.
- **Live TV check-up** (#472, with WittyTuner 0.5.0):
  - **Recording an IPTV channel survives a dropped stream.** A stream that ended early ended the recording, sometimes marked done with half a programme. It's now opened again and added to the same file until the programme's end, and the finished recording says how many times it dropped. HLS channels with WebVTT subtitles or data tracks no longer fail to record.
  - **Watching survives a blip.** When a channel's stream stops and the first try to open it again fails (a provider's brief refusal), the server tries again after 1, 2, 4 and 8 seconds before telling viewers it stopped.
  - **Errors in words.** A failed live stream said FFmpeg's own output; it now says what happened (the stream isn't there any more, refused this server, the provider had a problem, couldn't be reached) and what to try. The detail stays in the log.
  - **Guide matching** sees every name a guide gives a channel (numbers and call signs are often among them) and its icon (wittytv migration 10), and the host API's `GET /tv/guide/ids` says each one's source and how far ahead its listings go.
  - **`tvg-shift`:** a channel's guide is moved by its playlist's shift, so a "+1" channel shows its programmes an hour later.
  - **A guide read twice at once** no longer leaves the guide empty: one source's guide is read one at a time.
  - New page: [Live TV: tuners, IPTV and the guide](docs/LIVE-TV.md), with the demo tuner, big playlists, guide matching and what each error means.

- **Scenes and skips: the `.wittyinfo` file and its editor** (#459). A `.wittyinfo` beside a film or an episode (or `show.wittyinfo` / `seasonNN.wittyinfo` for every episode) holds what people add by hand: skip segments (intro, recap, credits, preview, a scene after the credits, advert breaks and any other part) each with a skip button, skipping by itself or only a mark; scenes in place of the file's chapters; content filters each profile chooses to skip, mute or be warned about; replacement details, pictures, subtitles and playing preferences; who made it; and the cut it was made for, so times for another cut are flagged rather than used. It is a small ZIP archive (or a bare JSON manifest written by hand), read strictly with size, count and name limits, and nothing in it is ever fetched or run. A video's own file beats everything else; a season's or show's beats chapters and what was found by itself. The editor is on a title's ⋯ menu (**Edit scenes and skips**), a show's (**Skip defaults for every episode**) and in the player's ⋯ menu, with **Mark start** / **Mark end** at the moment playing, frame steps and nudges, a timeline of draggable ranges, exact times, and a preview that plays the player's own skip button. Edits are written beside the media when **Write .wittyinfo and .wittyaudio files next to your media** and **Save information… next to your media** are on, and kept by the server otherwise, with Import and Export. Settings, Playback gains **Skip previews**, **Skip other marked parts**, **Do as the video's file says** and **Content**. The new `wittyinfo` program makes, checks, packs, unpacks and edits files without a server (`wittyinfo edit` opens the same editor on this computer). See [the format](docs/formats/wittyinfo.md); API `/api/wittyinfo/...` and `segments` in markers and playback answers ([client API](docs/CLIENT-API.md#media-extras)).
- **Songs and albums: the `.wittyaudio` file** (#459). The same archive for music, named after the music plugin: a song's (or `album.wittyaudio` for every song on an album) artists, album, track and disc numbers, composers, label, ISRC, tempo, key, moods, a biography, words timed line by line (and word by word), loudness, a start and end trim and a fade. A song's **⋯ → Lyrics and details** and an album's **⋯ → Album details and cover** open it, with **Line starts now** to time the words while the song plays. See [the format](docs/formats/wittyaudio.md).
- **Every language, in the files and the editor** (#459). A `.wittyinfo` or `.wittyaudio` says what language it is written in and carries translations of each name, title, the details and the words, keyed by language tag; everyone sees the closest to their own. Audio and subtitle choices in a file take any language code, not just the common ones, and the editor, its settings and the setup step are translated into all 26 languages the apps are.
- **Convert a library to these files and back** (#459). First-time setup's **Details and artwork** step and **Settings → Metadata → Convert a library** gather the NFO files, posters, skip files, subtitles and `.lrc` lyrics already beside your media into `.wittyinfo` and `.wittyaudio` files (and, with WittyPlay, game details into `.wittyplay`), or write them back out as those usual files, with a progress bar for each. Setup's **Continue** waits until a conversion it started has finished; old files can be kept with `.bak` on the end, and nothing is deleted.
- **Several pictures of each kind, and a version in every file** (#459). A `.wittyinfo` or `.wittyaudio` can hold a list of posters, backdrops, album covers, back covers and the rest, the first one shown: the editor's **Pictures** adds another, shows a different one first or takes one out, and a title's picture chooser offers every one. Converting a library gathers numbered extras (`Film-poster-2.jpg`, `fanart2.jpg`, an `extrafanart` folder, `cover-2.jpg`, `back.jpg`, `cd.jpg`) and writes them back out. Every file says which version of the format it follows (`"version": 1`); a newer file is read for what is known and the rest kept, and says so ([Versions](docs/formats/wittyinfo.md#versions)). Pictures in a `.wittyinfo` also show in the editor again: their address now takes the sign-in a picture needs.
- **The editor is for a desktop** (#459). On a TV, **Edit scenes and skips** and the music entries say they are desktop only and where to go instead: a remote and a TV's hardware can't place times precisely enough. Files made on a computer play the same on the TV.
- **Peer-to-peer connections, made sturdier and easier (#476, #460).** The page now opens with one plain answer, such as **Direct connection works** or **Your network blocks direct connections; we'll use a relay when WittyRelay is available**, with what to do, and **Test my connection** gives the same answer. **Your own WittyRelay**: point the server at a WittyRelay you run in Docker (a new project, wittywilla/WittyRelay), with **Check** showing what the relay allows before you use it. Every relay that carries whole connections now says its limits (speed, picture size, data and time) before use, the apps show them, and films sent through a relay are made to fit them. *Help other servers* lets you set the upload you share and the picture size. Fixed: an app could wait up to five minutes to reconnect after the server came back (libp2p's own dial back-off on top of ours); the first request after a network change could fail; the first hole punch was nearly always wasted, so a connection stayed on a relay for a minute or more (now about ten seconds in the simulated networks); a relay you named waited for AutoNAT before it was used. Invites and codes are limited to 10 per account in 10 minutes. Tests: fuzzing of the framing, invite links and relay addresses, many devices at once, and a WSL network simulator (`scripts/p2p-netsim`) for NAT types, a shared address, no UDP, loss and delay, a dropped link and a changed address.
- **The app speaks the server's language.** Every page, for everyone, follows the language chosen in setup or Settings: 26 languages, with Portuguese as written in Brazil or in Portugal, and Arabic and Hebrew laid out right to left. Setup's Welcome screen has Back, to fix a wrong language or time zone. Modules get the language through the host API. (#387) The text added since (TV mode's cards, live TV and IPTV, peer-to-peer and your own WittyRelay, karaoke on DirectML, the new setup and the data folder's messages) is translated too.
- **First-time setup asks for the language and time zone first,** on a screen before the welcome page. They're saved as soon as the account is made, and the Name and address step shows them again to change. (#385)
- **Added: first-time setup asks where to keep the settings and data,** on a desktop install (the Windows tray app, the Mac app, a Linux desktop): **Documents** (the default), **the install folder** when the server can write there, or **a folder you choose**, typed or browsed to. It shows free space, checks the folder can be written, and warns when OneDrive, iCloud Drive or another sync program keeps the folder, offering a local one. The choice is kept in `data-location.json` in the account's config folder, which the server, the tray app, the installer and the uninstaller read; a folder that isn't there (a drive not connected) stops the start with a message instead of making a new, empty server. **Settings → Data folder** moves it later: the server restarts, copies, checks the copy, switches, and keeps the old copy until you delete it there. Existing installs keep their folder. The data folder gets a `README.txt` saying what each part is; docs/DATA-FOLDER.md says it at length. `GET`/`POST /api/data-location`, `POST /api/data-location/check`, `DELETE /api/data-location/request`, `POST /api/data-location/old/delete`, `GET /api/data-location/progress`. (#471)

- **Fixed:** first-time setup's Live TV and Games steps were an empty card once their module was installed. The app asked what modules add to it only once, before there was an account, and never again; it now asks again after a refusal, with the server's state, and after the Modules step installs something. A module's step that can't load says so instead of drawing nothing. (#378)
- **Fixed:** first-time setup's Choose colours step ticked Witty after another look was chosen, while the page wore that look's colours. It now ticks the theme the chosen look defines until someone picks another, and "Start with the look's own theme" goes back to it. (#380)
- **Fixed:** first-time setup's Modules step showed generic glyphs, not each module's own icon. The icons now ship inside the server (`web/public/module-icons`, drawn by `scripts/genicon -target server` from the catalogue), so setup shows the same pictures as the catalogue without fetching anything from the internet. (#382)
- **Fixed:** first-time setup's Live TV and Games steps were an empty card once their module was installed. The app asked what modules add to it only once, before there was an account, and never again; it now asks again after a refusal, with the server's state, and after the Modules step installs something. A module's step that can't load says so instead of drawing nothing. (#378)
- **Fixed:** after first-time setup, Home still said "Finish setting up WittyTuner" (or WittyPlay) although the Live TV or Games step had been gone through. The step a module draws in setup never told the server; the wizard now records it when someone moves on from it, as done or put off (`POST /api/setup/module-steps/skip` takes `done`). A module's step that crashes shows the "set it up later" note, and setup carries on. (#427)
- **First-time setup asks for the language and time zone first,** on a screen before the welcome page. They're saved as soon as the account is made, and the Name and address step shows them again to change. (#385)
- Settings → Modules and the module store show each module's picture on a server that hasn't read the module catalogue yet, instead of a drawn letter: the pictures in the list a server is built with are fetched from beside the official catalogue, not from a bare path that was refused. A picture that can't be fetched is logged as a warning (`cat=modules`). (#384)
- Added: **Voice settings** in karaoke, a panel of controls for the singer's part and the music under it: low cut, warmth, presence, air, compression, pan, doubling, echo (amount, time, repeats), reverb (amount, room size), and the music's bass, treble and a dip that makes room for the voice, with presets (Clear voice, Studio, Concert hall, Stadium, Slapback echo, Old radio, Duet spread). Kept for each account on the device. With the quick version, the voice is the song less the music (#424).
- Changed: karaoke's Mix is three sliders, **Voice**, **Background Music** (every part but the singer, together) and **Track** (the whole song), in place of a slider per separated part. **Controls** at the end of the bar hides any of them, and Key and the words' timing; what's hidden is kept in `me/ui` `musicPlayer.karHide`. The rules for apps are in docs/CLIENT-API.md, "Karaoke that sets itself up" (#414).
- Added: **Album art beside the words** in karaoke, a setting kept with the music player's others (`me/ui` `musicPlayer.karArt`, off unless chosen). The cover sits at the left of the words on a computer or a TV, and above them, smaller, on a phone held upright (#408).
- Removed: karaoke's old in-browser voice control (**Voice on / lower / lowest**, which cancelled the middle of the stereo mix) and the audio nodes and mono check behind it. Karaoke only ever shows the Mix, which plays the server's karaoke version; while that's being made, the Mix waits in its place and says how far along it is, so the old control no longer flashes up first (#407).
- **Fixed:** the player's Scenes was an empty strip behind the seek bar. The looks' background picture used the class `scene`, which pinned every scene card behind the page; it's `look-scene` now. The scene cards' own styles, which went with the old disc page in Design 2, are back, so each scene shows its picture and time and "Now playing" sits on its own scene. (#390)
- Added: **Demucs for karaoke**, installed with one press in Settings → Lyrics and music information, so karaoke's properly separated version is there by default. uv (checked against a pinned SHA-256), Python 3.11, Demucs 4.0.1 and CPU-only PyTorch at pinned versions, and the htdemucs model go into the data folder's `separator/` (about 1.1 GB, left out of backups); **Remove** takes it out. Everything installed is credited with its license text in Settings → About. `GET`/`DELETE /api/karaoke/separator`, `POST /api/karaoke/separator/install`. It runs on the graphics card by default (CUDA on NVIDIA, ROCm on AMD under Linux, Metal on Apple silicon), and any song that fails there is separated again on the processor; `?accel=cpu` installs for the processor only. **Separate the whole library ahead of time** (`karaokeLibrary`: `off` by default, or `idle`) does every song in the background, one at a time and only while the server is idle, stopping at 80% of the karaoke space. Without a separator, `GET /media/{id}/karaoke` says `separator: "installable"` so the player can say a cleaner version is an optional install. Machines with under about 4 GB of memory aren't offered it. Not offered on FreeBSD, Windows on ARM, musl Linux or tiny machines.
- Added: **Demucs on Intel and AMD graphics cards under Windows**, through DirectML (#430). On 64-bit Windows the one-press install also brings ONNX Runtime's DirectML build and onnx (pinned wheels, each checked against a SHA-256 the server carries), converts the htdemucs model to ONNX on the machine (never downloaded converted, from us or anyone), checks it against Demucs on the processor and runs a short test on the card. The order is CUDA, ROCm or Metal first, then DirectML, then the processor; a song that fails on a card is redone on the processor. **Runs on** in Settings → Lyrics and music information changes it (`karaokeDevice`: `auto`, or `cuda`, `rocm`, `mps`, `dml`, `cpu` where installed). The Licenses list now names the model's weights, where they came from and their license. A 3:48 song on an RTX 3070: CUDA 10 s, DirectML 9 s, the processor 65 s.
- **Fixed:** the Demucs install no longer puts a `python3.11` in the user's own programs folder or registers Python in the Windows registry; Python stays in the server's `separator/` folder.
- **Fixed:** a scan never sits at "12,709 of 12,709 files" while it goes on (WittyPlay #88). The scan line names what a module is working on ("Scanning Super Nintendo: 11,776 of 12,709 files"), then each later step in its own words ("Finding out about what’s new: 100 of 2,293"), and a module’s pages are drawn again while a library it scans is being scanned, so WittyPlay’s consoles show as the scan sorts them.

## 0.8.0-alpha

Released 2026-11-16.

**Highlights.** This release is Design 2 and what it needs from the server.

- **Design 2.** The old design is gone, with no fallback. Fourteen looks (experiences: Lumen, Rail, Stage, Aero, Classic, Classic Cable, Classic Satellite, Compact, Paper, Marquee, Crossbar, Big picture, Dashboard, Retro), chosen by an administrator's policy, by a profile for each device, or required of a profile, each described as data (including `wire`, its layout in a few words, for the pickers). Fifteen themes, any with any look, with import, a profile's own colours and contrast warnings. The server's name keeps its own colours and mark in every look and theme. See [docs/design-2](docs/design-2/README.md) and [Themes](docs/THEMES.md).
- **First run** is fourteen steps in a web browser, and only there: until it is finished the server answers apps with `setup_required`, while the wizard's own browser calls pass the gate. The server's time zone is a setting.
- **Server-driven UI, catalogue revision 8**: every component and card style drawn by every app, forms and controls, regions (status bar and system dock), layers, QR codes, module pages in Settings slots, person cards with presence, and the conformance fixtures every renderer proves itself against. Modules carry their own SDUI, and the module kit follows the catalogue.
- **WittyPlay Online**: friends, open rooms, seats, memories (saves and screenshots) and their commands, on the same data sources as every other page.
- **Standalone apps** (WittyReader, WittyMediaPlayer) use the server-driven UI and wear the themes where that is built; the rest is listed in `docs/plans/DESIGN-2-RELEASE.md`.
- The rest of this section is everything else added since 0.7.2-alpha, newest first.

- **Each rotating channel has an order of its own** (#354). A channel set to **rotate** took its shows in the same order as every other, ignoring its seed, so two channels rotating the same shows built identical days. Each now rotates in its own order, the same on every turn; rotating channels made before change order once.
- **Crossbar's categories each have their own icon, and a title page has no line under the top bar** (#357). Featured, Your libraries, Jump back in, On TV now, Recommended, Next up, Saved views, Recently added and the rest take an icon from the catalogue's set (so every app draws them; `list` stays for anything else). The top bar's soft edge waits until a page with a backdrop scrolls under it, in every browser.
- **First-run setup asks for language and time zone** (#352). The Name step's **Language and time** starts on the browser's language and sets disc menus and the sound track a title starts with (`menuLanguage`, `audioLanguage`), or keeps each title's original; subtitles stay off. A new time zone takes effect when setup is finished, with one restart of the server then. The server's own pages are English for now.
- **`wittyconnect join`** (#349): the desktop app can offer Join from away, as the Android and Apple apps do, through the same `pkg/wittyconnect.Join`. The key goes down the pipe, never on the command line; events are `code`, then `joined` or `error` (`expired` after fifteen minutes). `wittyconnect version` says `wittyconnect 2` ([Peer to peer](docs/P2P.md)).
- **Windows and Linux pass** (#343). A module's service and helper are stopped before its folders are removed or replaced (uninstalling, removing in first-run setup, or reinstalling over the same version), so Windows no longer refuses to delete files still in use. A helper that leaves cleanly on Windows (`ERROR_NO_DATA`, `ERROR_BROKEN_PIPE`) is started again instead of counted as a crash. Changing the server's time zone restarts it once, without a race. Every text file checks out with LF. On a Mac, CI builds the tray app in a folder of its own, so a disk that ignores case no longer lets it replace the server's program. The installers have new artwork, and the snap is packed where snapcraft can write.
- **A game opened from its item page starts once.** Going from a page in the app's frame to a full-window module screen (an item page's game to `/game/<id>`) drew the game, then drew it again inside WittyPlay's card Provider when that arrived once the page was idle, so a second session started and stopped the first ("started on another device"). The web app now keeps the module registrations that have arrived where every part reads them at once (`moduleRegistry.tsx`): a frame drawn after the bundle has the Provider from its first render, and the full-window frame holds its screen back until the card owner's bundle is in. `npm run test:cards` (in CI) renders it.
- **A page with a scan on it counts up by itself.** A rendered SDUI page carries `meta.refreshSec` while something it shows is in progress (any data source can ask; `libraryScan` and `libraryAdmin` do while a library is scanning, every 2 seconds) and leaves it out once nothing is busy. Clients ask for the page again that long after each answer, quietly and only while it is open and showing, so Scan the library and the libraries' list settle on "Last scanned" without being reopened ([docs/SDUI.md](docs/SDUI.md#pages-that-are-in-progress)). The web app does this on pages and layers.
- **The server takes module API 5 only.** A module version built for API 3 or 4 isn't installed, even with an override, and isn't used: every stock module is on API 5, and the server's own kinds of media are listed as builtin modules of API 5. What was kept for older versions is gone: the loader's older-API branches, and the one-off repairs of WittyPlay 0.3 versions a Mac's sandbox or a failing game took out of use, with the state they saved. The host API's `Item` says `versionOf` and `versionLabel` for another version of an item. WittyPlay's server-wide settings (Settings, Consoles & cores) are WittyPlay's own, at `/api/modules/wittyplay/gaming/settings`; the server's `/settings` never kept them.
- **Scans never time out on their own, and every library has Scan for changes and Full rescan.** A scan runs until it is done or someone stops it (the 30-minute limit on a module's scan call is gone, and a module's service answering a call is no longer stopped as idle after 5 minutes, which ended long calls); what stops one by itself is nothing moving for 10 minutes, and it fails saying what it was waiting for. The walk, each module call and a module's own reports count as moving: a module answering a scan call reports with the host's `Task` named `scan-<library>` (WittyPlay does), which the scan's task shows ("Putting what was found together: 12,400 of 16,780 files") and which is never a task of its own. `POST /api/libraries/{id}/scan` takes `{"mode": "changes" | "full"}`: Scan for changes (the default) reads only new, changed or removed files; Full rescan reads every file and its details again from scratch, and a module scanning the library is told so (`scan: {mode, since}` in the host's libraries) and describes every item with `refresh`. Every scan is written down as it starts (migration 39: `library_scans`, and `scan_describe` for the items still to be described), so a scan a restart cut short carries on when the server is back, a Full rescan from where it got to. Libraries carry `scanMode` while one runs; scan progress carries `mode` and `resumed`. On the web every scan control offers both, and SDUI has `library.rescan` and the page `manage-library` (`/manage/library/{id}`).
- **WittyVisualizer, WittyStats and WittyIntegratedFileBrowser are on module API 5** (0.4.0, 0.3.0 and 0.4.0), each with `integration.json`. None has routes or data of its own: the server keeps the numbers and who sees them (`/api/system/metrics…`), `GET /api/fs` with its checks of the file browser's answers and the typed path when it is missing, and the audio player's visualizer place. The catalogue's `music.visualizer` is now only `defaultOn`: the effects and their controls (`presets`, `controls`) are gone from the server, and every app lists them from WittyVisualizer's settings page (`GET /api/sdui/modules/wittyvisualizer/settings`). On TV and phones, Statistics is WittyStats' page (`/page/wittystats`) and **Server folders** WittyIntegratedFileBrowser's (`/page/wittyintegratedfilebrowser`, administrators only, `?name=<folder>` to open one). The web app now passes a custom page's `item`, `name` and `of` from its address (`/page/<id>?name=…`), so a module page opened about something shows it there too.
- **Albums, the photo map's online map and the gallery's screens are WittyPhotos' own (module API 5); readers come from the `readers` hook.** WittyPhotos answers `/api/modules/wittyphotos/albums…` and `/map` from its own database and settings (`/api/photos/albums…` is gone, with no aliases), and draws the gallery (timeline, albums, favourites, folders, map, viewer) as its web part: a photos library opens at `/photos/library/{id}`. A migration (36) drops the server's album tables and map settings; WittyPhotos starts empty. The server keeps scanning, EXIF, pictures, uploads and share links: `GET /api/photos/list` and `/months` take `ids=`, and a share link can share a set of pictures (`{kind: "photos", ids, title}`, as an album is when the link is made) in place of an album. The scans ask WittyPhotos for EXIF, sizes and RAW previews as service calls. A book opens in whichever module's `integration.json` claims its format (WittyEbook, WittyPDF, WittyComics at 0.4.0), on WittyInk's kit; the app's format-to-module map, its own books library and book pages (`Books.tsx`) and the About page's empty readers list are gone. The built-in books pages give way to WittyInk's while it's in use.
- **Discs and audio CDs are their modules' own (module API 5).** A disc's page, why a title is its film, an administrator's choice of another and the names of its titles are WittyDVD's and WittyBluray's routes, under `/api/modules/wittydvd/discs/{id}` and `/api/modules/wittybluray/discs/{id}` (`/api/items/{id}/disc`, its `/labels`, `/analysis` and `/choice`, and `/api/bluray/capabilities` are gone, with no aliases), and their sections on a title's page are answered by the modules, whose rows run their own commands (`disc.choose`, `disc.clearChoice`, `disc.rank` and `disc.compare` are gone from the catalogue). The names of titles and chapters are kept in each module's own database, starting empty: a migration drops the server's `disc_labels` column. The disc player, Settings' DVDs and Blu-rays (out of Playback, which is now just Playback) and a disc's Disc settings and names are WittyDisc's web part, which WittyDVD and WittyBluray bring. The CD player and its engine are WittyCD's, and finding what a CD is moved to `/api/modules/wittycd/cds/{id}/matches` and `/identify` (`/api/cd/{id}/matches` and `/identify` are gone); on TV, the SDUI page `wittycd-identify`. What stays the server's: the disc sessions and their streams, the scramble and AACS guards and every check of an engine's answers, the disc's ranking and choice of film on its item, the scan, CD audio through FFmpeg and covers. The host API gains `/discs/{id}` (with `page` and `rank`), `/discs/{id}/rank`, `/discs/{id}/choice`, `/discs/libbluray`, `/cds/{id}/matches` and `/cds/{id}/release`. A disc module's service process may reach the host API; the helpers that read discs still have no network.
- **Tuners, their channels and guide sources are WittyTuner's own (module API 5).** Their routes are the module's, under `/api/modules/wittytuner/` (`/api/tuners`, `/api/tuner-channels`, `/api/epg` and `/api/tv/encrypted-help` are gone, with no aliases), as are Settings → Live TV & tuners, the first-run step "Live TV" and the encrypted-channels page; WittyTuner's `sdui.json` has the same for every app's TV. A WittyTV migration (9) drops `tuners`, `tuner_channels` and `epg_sources`, and with them the guide's programmes and what named the old channels (scheduled recordings, series rules, favourites, reminders and set entries of tuner channels): WittyTuner starts with an empty database. The guide, recordings, catch-up, favourites and sets stay the server's, which opens every channel through WittyTuner's service and guards every stream itself; WittyTuner hands each guide it fetches to the host API (`POST /host/v1/tv/guide/{source}`). Channel health checks leave the server's diagnostics with the rest of the tuner settings.
- **Game PCs and game rigs are WittyCouch's and WittyRigs' own (module API 5).** Their routes are the modules', under `/api/modules/wittycouch/` and `/api/modules/wittyrigs/` (`/api/couch`, `/api/rigs` and `/api/wittyrigs` are gone, with no aliases), as are their pages, Settings sections, settings and data: each keeps its own database, starting empty (the server's `wittycouch_hosts` and `wittyrigs_*` tables, their settings and the libraries of rigs added before are dropped). The host API adds held libraries (`POST /libraries`, `PATCH`/`DELETE /libraries/{id}`, `PUT /libraries/{id}/items`, `DELETE /items/{id}`, `PUT`/`DELETE /items/{id}/poster`), `GET /programs/{id}` and the event `library.removed`; module routes are told `X-Witty-Limited`, `X-Witty-Reached` and `X-Witty-Machine`. `/capabilities` no longer lists `game-rigs`.
- **A module version made for an older server is never installed without a warning.** One whose own range stops below this server (WittyPlay 0.3.6, `maxServer: 0.6.x`, on 0.8.0-alpha) may still start, but its pages, settings and features from this server can be missing. Automatic updates, Update All, "latest", first-run setup, restore and repair never pick one; with nothing made for this server they say "No version of WittyPlay for this server is published yet". The store, Settings → Modules, first-run setup and a setup step's "add the module" open a pop-up first (Don't install is the default; one pop-up with a choice for each when setup installs several), and only Install anyway sends `confirmOlder`; without it the install routes answer 409 `older-server` naming each version. One already in use says so in Settings → Modules and the store, with the newer version or Remove. `docs/MODULES.md`, "Version ranges".
- **Readers keep each profile's choices as module settings.** The Reader page hands WittyInk and the readers the profile's settings of those modules (`ReaderHost.settings`), so what is chosen in Settings, Modules and what is chosen while reading are the same on every device. A book's page has its Read button again on the web and desktop apps (server-driven pages had none): Read, Continue reading or Read again, and Read from the start. Apps without the readers aren't offered it.
- The catalogue's visualizer controls: `speedPct` (50 to 200 %, replacing `speed`) and `colour` of `effect` (default) or `theme` (replacing `theme` or `album`; there is no album-art colour source), for every effect.
- Each experience in `GET /sdui/experiences` (and the catalogue) has `wire`: its layout per form factor in a few words (menu place and style, Home shape, cards, dock, brand place, finish), worked out from the experience's own data, for the look pickers' thumbnails. Additive: no revision change.
- The catalogue's `music.visualizer.presets` list the real effects (18: the 17 classics and Aurora Rings) with `motion`, `calm` and `cost`, instead of six invented names, so the effects picker can be drawn from it.
- SDUI catalogue revisions 7 and 8 (8 is final for this release): the `person` card style now shows badges (a friend's presence, a seat), which changes what an existing style shows and so bumps the revision (the rule is now written in docs/SDUI.md, Versioning). Clients that keep their own card-style table check it against `pkg/sdui/conformance/card-style-table.json`. Documents say `catalog: 7`; every fixture is regenerated (the only change in each is that number, apart from the people fixtures).
- A `timeZone` setting (an IANA name) for the server's time zone, applied at once and empty to follow the computer; `GET /settings` also says `timeZoneNow` and `timeZoneComputer`. Time zone data is built in, so it works on Windows and small containers.
- Saving the server's name answers `brandWarnings`: where a fixed colour of it is under 4.5:1 on the top bar, side menu or bevelled bars in the server's theme (ratio, surface, variant), for the name editor's "Check:" notes. The Aero themes' gloss recipes (day, sunset, meadow; aurora already passed) are darkened so button labels read at 4.5:1 over the middle of the gloss, and `scripts/theme-contrast.py` checks it.
- First run: the setup wizard's own calls pass the setup gate. The gate keys on the administrator's session cookie, not on the absence of an `Authorization` header (the web app sends its token that way on every call, so Add Movies, the look and the logos steps all answered `setup_required`). A token with no cookie, or a header token that is not the cookie's, is an app and is still refused until setup is complete.
- A look brings its default theme. The server's theme is the look's own until the administrator chooses a different one; saving the theme the server already wears no longer pins it, and `/api/status` and `/api/settings` report the theme the server really wears (they said `default` whatever the look).
- SDUI catalogue: a data source may yield `person` items (a photo or initials, a name, a line, badges such as presence or a seat; it opens something only with a route), and the `wittyplay.` commands for WittyPlay Online (`room.create`, `room.join`, `room.invite`, `state.save`, `state.load`, `state.delete`, `controller.assign`) with `rewind.open` and `controller.remap` for the player's own panels. A command lists the values it takes beside the item as `params`. Additive: the catalogue stays at revision 6; a conformance fixture, `wittyplay-people-tv`, pins the people cards. More info for a programme stays a native screen, with the `credits` source's `programme` parameter for a page that wants its cast and crew.
- Changed: a DVD's or Blu-ray's page is drawn from WittyDVD's and WittyBluray's own `sdui.json` in every look: Feature Presentation, Scenes, Episodes, Other versions, Bonus material, Disc menus, Why this title (with Make it the film, Use the engine's pick and Rank again for administrators) and Diagnosis, and a plain refusal for an encrypted disc. The server answers the modules' sources (`internal/server/disc_sources.go`); the web's own disc sections are gone. New catalogue commands `disc.choose`, `disc.clearChoice`, `disc.rank`, `disc.compare`, and an item may carry its own command `action` (sources the server answers only). The player stays each app's own.
- Module pages in every look: the readers' frame, top bar and foot (books, comics, PDF) take the look's tokens instead of a fixed dark; segmented controls (Books/Series/Authors, Timeline/Albums/Map) are 44 px for a finger and keep their icon and label apart; the photo month heading is a full target on touch. `web/scripts/test-modules.mjs` checks every module page in every look and theme for contrast, touch targets, sideways scroll and reduced motion.
- Cast and crew for every film, show and episode ([Cast and crew](docs/METADATA.md#cast-and-crew)). The library now keeps people: the cast with their parts, guest stars on episodes and the crew by department (Directing, Writing, Production, Camera, Lighting, Editing, Sound, Art with production design and set decoration, Costume & Make-Up, Visual Effects, Crew), from NFO files (`<actor>`, `<director>`, `<credits>`, `<producer>` and the rest, as media centres write them), TMDB, TheTVDB, TVmaze and a file's own tags, each part from the best source that has it, each person kept once across titles. Refresh metadata reads every source again, titles matched before this release get their people by themselves after the next scans, a few at a time, and an NFO the server writes (with Save information beside the media on) names the cast and crew. Each person has a page with their picture, dates, birthplace, biography and every title of theirs in the library; search finds people and a library can be filtered by one. Nothing about a title a profile may not see shows through its people. For apps: `GET /items/{id}/credits`, `GET /shows/{id}/credits?season=`, `GET /people`, `GET /people/{id}`, `GET /people/{id}/photo`, `person=` on `GET /browse`, features `credits`, `people` and `sdui-credits` ([People](docs/CLIENT-API.md#people)). SDUI catalogue revision 5: the `Credits` component under the header of every built-in film, show and episode page, the `credits` and `filmography` sources, people in `search`, the person page at `/person/{person}` with rows repeated over `personParts`, and facts `knownFor`, `born` and `died` ([Cast and crew](docs/SDUI.md#cast-and-crew)). Every renderer draws `Credits`; the conformance kit has six new cases and every fixture now says revision 5.
- Server-driven title pages say when a film or show is already on Watch later: the button reads **In Watch later**, is marked pressed, and takes it off again (`watchLater.remove`, `DELETE /collections/watch-later/items`). A library's filter bar sends its count in words (`countText`, "1 title"). Fixed: a page asked for again just after a change (Watch later, Mark watched) could come back as it was before the change, from the few seconds a render is reused.
- Built with Go 1.27.4, which fixes a crash an HTTP/1 client could cause in the server (GO-2026-6859). CI fails on every known vulnerability the code can reach except one it accepts by name: GO-2024-3218, a public DHT's records being hidden by whoever floods it, which has no fix and only affects how peer-to-peer connections find a server ([P2P](docs/P2P.md#the-security-model)).
- Design 2: shared design tokens (type roles, elevation, focus by input, key map, TV units, density), a TV pass for every theme, and server-driven pages with a `Dock` and `KeyLegend`, peeking rows and spotlights and See all as a row's last card (catalogue revision 4). Every renderer now draws every component: the `catalog` and `components` request parameters, component fallbacks and the conversion of the first `ui_config.json` format are gone. A television's type sizes moved down a step (`display` is the old page title) and its side margin is 90 points.
- Server-driven pages get books, statistics and likes, so TVs and phones draw them as they draw everything else ([Books, statistics and likes](docs/SDUI.md#books-statistics-and-likes)). The `books` source is a books library's shelf, narrowed to a series, author or format and ordered as WittyInk's bookshelf is, and rows can be repeated over a library's series (`bookSeries`) or authors (`bookAuthors`); the built-in books library page has tabs for every book, each series and each author. `statistics` gives the most watched titles, shows or time in each library from the play log: a profile its own, the whole server only to an administrator, never a title the profile may not open. `liked` is what the profile liked. A module may offer a source on Top Shelf with `"topShelf": true` ([SDUI-MODULES.md](docs/SDUI-MODULES.md#top-shelf)). Fixed: `GET /music/albums` and `/music/artists` answered nothing for a books library; they now give its series and authors.
- WittyLog follows everything new ([Logs](docs/LOGGING.md)). New areas, each with its own level in **Settings → WittyLog → What to log**: **Pages and themes**, **Module store**, **Emulators**, **Peer to peer**, **Remote control and watch parties**, **Profiles and parental controls** and **Karaoke, canvases and intros**. The viewer's **Follow** shows one game, watch party, remote-control command, peer-to-peer connection or karaoke separation from start to end, on the server, in its modules and in the apps, which report under the same ID. **Audit records** are kept whatever the levels say: every manual module override, devices let in or out of peer to peer, invites, key changes, emulator installs and licences, pages published or rolled back, extra screen time. A helper that logs with log/slog (WittyPlay, WittyTuner) keeps its lines' level, area and session. Peer to peer logs its NAT type, relays, each device's connection and path changes, and each step of a connection test. New secrets are never written: invite links, join and room codes, pairing checks, the peer-to-peer key, `X-Witty-Connect` and `X-WMS-Pair-Secret`, a watch party's seat, override passwords and IPTV catch-up logins. The log download adds `features.json` (peer to peer, overrides, emulators and macOS permissions, karaoke's separator, channel health, the pages' revision), and **Repair** gains **Features** checks: peer to peer unreachable from away and why, an emulator's missing macOS permission, a module under an override, no separator, a channel source failing its checks. The viewer explains these in plain words too.
- Web: top tabs on a phone keep Home, Live TV, the search and the profile in the bar along the top; a spotlight on a title with no backdrop is compact instead of an empty band; TV mode's side menu never shows a name clipped while it closes; a television's library pages keep Filters and the saved views; Game PCs is asked about again as soon as modules are changed from Settings (and otherwise after ten minutes). `npm run test:keys` and the other browser scripts run from any checkout, worktrees included, with their own copy of the headless-browser helper.
- New logos for the whole family, replacing the play button: **orbitw**, the W in its orbit. Each app is a ring with its own coloured dot and what it is inside (the server a W, the client a screen, the player a play button, the reader a book), on the website's dark tile ([BRAND.md](docs/BRAND.md)). `scripts/genicon` now draws every icon and background of every app, installer, module and the website from one set of vector drawings, in every size each platform asks for, with colours from the design tokens; each repository brings its own up to date with `scripts/sync-brand.sh`. Every form of every logo (SVG, PNG 16–1024, JPEG; colour, black and white; icons and name lockups) is in `docs/brand/orbitw`. The web client has a favicon, PNG and maskable manifest icons and a home-screen icon; the Mac app has a full `.icns` and its installer a background; the macOS menu bar shows a template icon that follows a light or dark bar. Six other designs stay one flag away.
- The web client serves its font, Inter, itself (`web/public/fonts`, SIL Open Font License), so every screen shows the same letters as the logo's name, which pictures now draw from the same font with its own kerning and the website's spacing.
- Module overrides: an administrator can install a module the server would otherwise refuse on a judgement, knowingly ([Installing past a rule](docs/MODULE-STORE.md#installing-past-a-rule)). The kinds are an unfinished version (its `status` is `experimental` or `incomplete`, or a module API 4 version whose SDUI is missing or fails, which then runs without it), compatibility mode outside a version's server range, a file, a module this server doesn't know, a key it doesn't trust, Apple's weaker sandbox, and no signature. Each needs a go-ahead naming exactly what is bypassed, the password again, and from the third severity the module's name typed; it is shown as **Overridden**, written to the module audit log, never updated by itself, and taken back in one step. Someone else's code keeps no permissions but those ticked, in the strict sandbox. On a Mac, forks and other publishers' modules now run inside Apple's sandbox with that override, and never outside it. What can't be overridden (a module API this server doesn't speak, a withdrawal for security, WittyTuner's replacement, `WMS_NO_MODULE_FORKS=1`, no sandbox at all) is still refused with the reason. Store items say what kind of module each is, how finished, and which pages it adds. For apps: `override` on `POST /modules/{id}/install`, `POST /module-uploads` and its install, `DELETE /modules/{id}/pending`, `DELETE /modules/{id}/override`, `GET /modules/audit`, `moduleKind`, `releaseStatus`, `statusNote` and `ui` on store items with `moduleKind=`, features `module-overrides`, `module-upload`, `module-audit` and `module-store-kinds`.
- Web: modules can be installed past a rule, knowingly ([Modules and the store](docs/MODULE-STORE.md#installing-past-a-rule)). The override dialog names each bypassed rule with the server's reason, has each ticked, offers the module's permissions unticked, asks for the password (and code) again, and from severity 3 has the module's ID typed. **Settings → Modules → Custom modules → Install from a file…** uploads a release archive with its checksums, signature and key, shows what the server found, and installs it through the same dialog. The store filters by kind and status, labels **Overridden**, **Experimental**, **Incomplete** and **Beta** modules, and a module's page shows what it adds, its status note, its override with **Remove override**, and a held download waiting for a go-ahead. **Settings → Modules** has the module audit log.
- Games: the Switch and the Switch 2 play in Ryujinx and Lichii, which an administrator installs and adds by hand in **Settings → Standalone emulators**: this server never downloads them, their keys or their firmware, and checks a program really is that emulator before using it. The Switch 2 is a console of the library, known by its folder or library. A server in Docker can run standalone emulators beside it: put the emulator's Linux build on the `/config` volume and say where the server's folders are on the Docker host.
- Live TV for long playlists. The guide pages through channels on the server, 25, 50, 75 or 100 at a time or all of them scrolling, finds a channel by name or number and jumps to a dialled number, and stays quick with ten thousand channels. **Sets** choose which channels it shows: all of them, favourites, one source, one group of a playlist, or sets of your own (Kids, Sports…) made from any channels, renamed, reordered and, by an administrator, shared with everyone; each device remembers its own. IPTV gains Xtream Codes-style providers and **Watch from the start** on channels whose source keeps an archive (catch-up). Tuner settings gain a health check of every channel, backups (the same station from another source, tried by itself when a channel won't open), duplicates found across tuners, and renumbering, hiding and merging many channels at once. Series recordings can follow a title on any channel, record new episodes only, keep the newest few, and start early or end late; the recordings page warns when no tuner will be free. For apps: `GET /tv-sets` and the rest of [Channel sets](docs/CLIENT-API.md#channel-sets), `set`, `q`, `locate` and `lite` on `GET /guide`, [Catch-up](docs/CLIENT-API.md#catch-up), features `tv-sets`, `tv-guide-paging`, `tv-catchup`, `tv-channel-health`, `tv-duplicates` and `tv-dvr-rules-2`.
- WittyTV **More info** has its data: `GET /tv/{key}/programme` answers one programme in full, from the guide and the library: the facts line, which buttons apply, cast and crew (the library's, or else the guide's XMLTV credits), trailers, where else it airs in the next two weeks, and IMDb and TMDB ids for where to watch. The guide now keeps credits, star ratings, languages, subtitles and the rest of what XMLTV says. The SDUI `credits` source takes a `programme`. Recordings carry `channelKey` and `programme` (and SDUI recording cards `channel` and `programme`) so More info opens from a recording, left out where the profile may not watch that channel. See [More info](docs/CLIENT-API.md#more-info); features `tv-programme-info` and `tv-recording-refs`.
- Added: a library page can be filtered by streaming service. A filter bar offers **Streaming on** with the services that list the library's titles (when streaming listings are on), and the `browse` source takes `service`. On a page it is `service=`, the library's `platform` filter, because `platform=` is the device's.
- The web and desktop apps apply a profile's own colours everywhere, over the theme, the administrator's and a module's, and **Settings → Appearance → Your own colours** sets them, with the server's reason when a colour would make text hard to read.
- Games: GameCube, Wii, Wii U, PlayStation 3, Xbox and Switch are consoles of the library, recognised from their files' own bytes (disc headers, Dolphin's compressed images, Wii U and Switch containers, PS3 discs, Xbox images and programs), with metadata and art. A console no core plays (Xbox, PS3, Wii U) is ready when a standalone emulator is set up for it, and Play starts that emulator; files that need a console's keys are listed as games, never decrypted. Custom consoles made for these before move over by themselves. Standalone emulators now run on a Mac's or a Windows PC's own desktop as well as in Docker or Linux's sandbox, with every one of each emulator's settings in **Emulator settings**, each player's controller set up in the emulator by itself, and an administrator's own emulator programs (the only way to play the Switch, for which no emulator is offered). New: **Settings → What this server plays**. The game page's "Multiplayer, coming later" line is gone.
- The theme reaches server-driven screens whole ([Themes](docs/THEMES.md#sdui-tokens)). The SDUI catalogue says, for every component and card style, which colour token each part is drawn in, which text role each piece of text takes and which corner each rounded part has; `GET /api/v1/theme` adds the theme's `shape` (corners and focus ring) and `type` (typefaces and weights), which every built-in theme now carries in `theme.json`, and `brand`, the server's name with its coloured parts' colour resolved like the rest. An override that sets only an accent, for the server, a module or a profile, now brings the hover, tints, focus ring, accent as text and name colour that go with it. A profile can set its own colours over its theme and over each module (`GET`/`PUT`/`DELETE /api/v1/theme/personal`), refused when text would become hard to read; the order is theme, the administrator's colours, the module's own, the administrator's for the module, the profile's own, the profile's own for the module. New feature names `theme-shape-type`, `sdui-tokens`, `theme-derived` and `theme-personal`.
- Added: the disc modules' rankings decide what a DVD or Blu-ray plays. With WittyDVD or WittyBluray 0.4.0, **Play movie** plays the ranked film, including one the disc cuts into chained titles or that only its commands put together (played as one stream), the scan keeps the film's length and languages, chapters come from the engine, and a TV disc's episodes and the film's other versions, angles and editions are listed to play. The disc page says **Why this title** with how sure the engine is, the diagnoser reports the same with what was mended, and an admin's choice of another title is remembered per disc for everyone (`GET/POST /api/v1/items/{id}/disc/analysis`, `PUT/DELETE /api/v1/items/{id}/disc/choice`, feature `disc-ranking`). Older modules keep the older rule. An optional second opinion from an installed libbluray is off by default (**Settings → Playback & discs**, `GET /api/v1/bluray/capabilities`). Nothing is decrypted.
- Fixed: a macOS `._` file beside a disc image or a video (left on drives macOS didn't format) was added to the library as a video of its own.
- Fixed: on Blu-ray, **Play movie** on a playlist no title of the disc's program names (common on discs that hide their film) showed it as a menu with no chapters, tracks or progress.
- The web and desktop apps draw every layout option: the frame follows the server's shell (a sidebar, a rail, top tabs over the page or not, a phone's tab bar or none, and on a television its top menu or a side menu that opens on focus). **Settings → Appearance → Layout** chooses one for this device (kept by the server with a random name of this browser's own, `device=`), or follows the server's; **Settings → Pages & menu → Layouts** sets what each kind of device starts with and which layouts people may choose.
- Changed: rows of a music, audiobook or podcast library show square album covers (the cover was missing on Home's "Recently added" rows, which drew empty upright cards); books, games and photos rows likewise take their own card. On a phone, Home's libraries are a row of compact chips, and a title's page on a phone or television no longer ends with Customise ([How a row chooses its cards](docs/SDUI.md#how-a-row-chooses-its-cards)).
- Layout options for every app ([Layout options](docs/SDUI.md#experiences)): **Sidebar** (as the apps have always looked), **Top tabs**, **TV rows**, **Compact list** and **Streaming style**. Each sets where the menu is and how it is drawn on each kind of device, and how pages look; the server makes the page changes itself, so every app draws them. The administrator chooses each kind of device's layout and which layouts profiles may choose; each profile chooses its own for each device. For apps: `document.layout.shell`, the navigation's `shell` and `layouts`, `GET`/`PUT`/`DELETE /api/v1/sdui/layout`, `GET`/`PUT /api/v1/sdui/config/layouts`, feature `sdui-layouts`.
- The web and desktop apps draw what modules bring to server-driven pages: a module's own views in a page, drawn by its web bundle (the server now names each bundle's views in `GET /modules/web`, and the app loads bundles built for module API 4); Settings has **Module settings**, each module's settings in Settings' own rows, saved as they change; a module's pages and views take its colours where its palette differs. Title pages offer **Play on** and **Watch party** where the page's header doesn't, and the server marks what plays as able to. Server-driven title and album pages show canvases, with the Canvas tool for administrators.
- Modules carry their own SDUI ([SDUI for modules](docs/SDUI-MODULES.md)). A module built for module API 4 ships `sdui.json` with what it adds to every app: its pages, rows on the built-in pages, its own components (named sections the server expands), the data sources its helper answers, views of its own, menu entries, settings and its theme scope's colours. The server checks it against the catalogue when the module is installed and before every use, and refuses an API 4 module without one; modules built for API 3 work as before. What a module brings shows in navigation, pages, the page editor's palette and gallery, and `/api/v1/theme`. Every app's own Settings draws a module's settings under Settings → Modules from `GET /api/v1/sdui/modules/{module}/settings`. New feature names `sdui-modules` and `module-settings`; WittyModule's kit (`sdui/`, `kit/sdui/`) writes and checks the file.
- The web and desktop apps' server-driven pages get back what the hand-built pages had: on a library of films or shows, Filters with every filter, saving views and the saved views, Select and Edit together, Categories, Fix matches and Scan; on a music library Play all, Songs and Playlists; on a show "Find intros and credits" and the Cards or Playlist switch; New collection, and a collection's Play all, Edit, Remove titles and Delete. A server-driven library page takes the rest of the browse filters (`series`, `kind`, `disc`, `minRating`, `audio`, `subtitle`, `format`, `edition`, `search`, `seed`); an album's own page no longer lists it under "More by this artist".
- Fixed in the web and desktop apps: an album without cover art had no Play button on its page and shared one id with every other such album (albums now carry their first track, `firstItem`); karaoke's separate parts play at any speed and for songs over 15 minutes (streamed and kept in step) instead of falling back to the normal track; the phone's spotlight grows with a long title instead of reaching under the top bar; a title without a backdrop no longer leaves an empty band above its name; cards without art show the coloured title the other pages use; library tiles say "8 episodes" and "6 tracks", not "items"; TV mode's top menu gathers the entries the server places under More in a More tab; the editor's preview sizes the spotlight to the device shown, not the window; the menu is asked for once at start, not once per part of the shell, and a page's request starts while its code loads.
- Karaoke sets itself up. Opening karaoke on a song makes a version with the singer turned down, a quick one in seconds and a properly separated one behind it when Demucs, Spleeter or audio-separator is installed: the server finds an installed separator by itself, with nothing to configure. The web player plays a song's separate parts in step, with a Vocals slider, a Sing button and a slider for each part. Settings shows what was found, has one switch for who may start it (anyone, admins, nobody), and keeps what was made under a size cap, clearing what was sung longest ago. For apps: `GET /media/{id}/karaoke` and `POST /media/{id}/karaoke/prepare`, feature `karaoke-auto`.
- Changed: the web app (and the desktop app, which shows it) draws Home, Libraries, each library, a film's, show's, album's and collection's page, Search, Live TV, Collections and pages of your own from the server's page descriptions ([SDUI](docs/SDUI.md#how-the-web-client-uses-it)), and takes its menu from the server: the side menu, the top bar, a phone's bar and TV mode's top menu. **Customise this page** at the foot of a page reorders, hides and pins its sections, sets spacing and card sizes and the tab it opens on, for your profile on every device, with Undo and Reset; a profile kept from rearranging isn't offered it. **Settings → Pages & menu** is a new editor for administrators: pages and the menu for everyone, built from ready-made pieces, tried as a draft on a phone, tablet, desktop or TV preview, then published; with history, import and export ([Pages and the menu](docs/PAGES.md)). The order and hidden entries of a menu arranged before carry over to the profile's arrangement on the server, as does Home's. Against an older server the app keeps the pages it drew itself. The menu's answer (`GET /sdui/navigation`) gained `personal`, listing every entry with the hidden ones marked.
- API revision 16 (0.7 was revision 10): 15 for the first part of this release, 16 for the second (modules' own SDUI, layout options, the editor's merging publish, the artist page, and the fixes to command bodies, backdrops, karaoke and invitations). Feature names added with 16: `sdui-modules`, `module-settings`, `sdui-layouts`, `sdui-tokens`, `theme-shape-type`, `theme-derived`, `theme-personal`. Revision 15: New feature names in `/capabilities`: `sdui`, `sdui-diff`, `sdui-data`, `sdui-form-factors`, `sdui-topshelf`, `sdui-limits`, `sdui-pages`, `sdui-catalog`, `sdui-navigation`, `sdui-personal`, `sdui-editor`, `theme-engine`, `theme-module-overrides`, `theme-variants`, `pair-totp`, `pair-qr`, `pair-admin-confirm`, `pair-session-info`, `canvas`, `canvas-generate`, `karaoke-stems`, `stems-approximate`, `stems-separate`, `skip-markers`, `intro-detection`, `where-to-watch-xref`, `module-identity`, `remote-protocol`, `syncplay`, `profile-switching`, `profile-avatars`, `parental-controls`, `screen-time`, `parental-feature-switches`, `session-end-streams` and `standalone-emulators`.
- Added: parental controls reach every part of this release. Two new switches under **Limits → What they can do**: **Watch parties** and **Playing on other devices** (`syncplay` and `remoteControl` in a profile's limits and in `GET /api/v1/me/limits`). Server-driven pages leave out what a profile is kept from (games, Live TV, recording, watch parties, playing on other devices), and offer nothing to play when its screen time is over. On another device, the limits of the profile that device is signed in as decide what plays there, whoever asks, an administrator included, and the caller's own decide what they may ask for; nothing is started when either's screen time is over (`screen-time`, `screen-time-there`). In a watch party every kind of limit is asked of every member, again when limits change, and a member whose time runs out sits out instead of holding the others up. A game in a standalone emulator counts as screen time and is ended when the time is up. See [docs/PROFILES.md](docs/PROFILES.md#limits-everywhere-else).
- Changed: signing out, switching profile, signing a device out from another, a new password and removing a profile now end what that sign-in had open at once: its device for playing on, its controller's stream, its seat in a watch party and a game it was running in an emulator. They used to go on for up to 25 seconds as the profile before. The streams say why (`bye` or `closed` with `reason: "signed-out"`, or `"feature-off"`).
- Added: profiles on a shared screen, and parental controls. **Switch profile** changes who a signed-in device belongs to without signing out, asking for the other profile's password or PIN (`POST /api/v1/profiles/switch`). Each profile can have a picture. Limits gain an age for each kind of media (films, TV, games, music, books) shown in each country's ratings, whole collections and tags to allow or hide, and "only these genres"; switches for games, recording, downloads, share links, comments, use away from home, and changing one's own name and picture; and screen time, with a daily allowance for school days and weekends, bedtimes, and "ask a parent" for more with a parents' PIN. The server counts the time and stops what is playing. A parent can see what a profile watched and what it was refused. See [docs/PROFILES.md](docs/PROFILES.md). Features `profile-switching`, `profile-avatars`, `parental-controls` and `screen-time`.
- Fixed: recommendations could name a genre ("because you watch…") from titles an account's limits had hidden since it watched them.
- Added: peer-to-peer connections. An app reaches a server at home with nothing set up on the router, nothing rented and no account with anyone: both are libp2p nodes, the app dials the server's connection ID, and the ordinary API rides inside, encrypted to the server's key on every path. It tries the same network, IPv6 (asking the router for a firewall pinhole), a port mapped on the router (UPnP, NAT-PMP and now PCP, for UDP and TCP), hole punching, and relays, best first, and moves to a better path without stopping what plays. Off until turned on in **Settings → Remote Access**, which first lists who is contacted (the public IPFS network and its relays) and what they see. Only device keys on the server's list may connect; each is shown with when it last connected and can be removed, which cuts it off at once. A device at home adds itself; one away from home takes an invite link or QR code that works once. Requests arriving this way always count as coming from the internet, whatever address the connection has, so every limit and protection for away from home applies. The page shows each layer in plain words (reachable from outside or not, the kind of router, CGNAT, the port mapping, relays) and has a connection test. `wittyconnect` (`cmd/wittyconnect`, `pkg/wittyconnect`) is the app's side, as a helper program for the desktop app and gomobile bindings for phones. Web browsers can't use it; the apps can. It adds about 16 MB to the server program, 1 to 3 MB of memory when off, and 60 to 75 MB when on. [docs/P2P.md](docs/P2P.md), [docs/REMOTE.md](docs/REMOTE.md#private-connections).
- Feature `p2p`; routes under `/api/v1/p2p`.
- Added: peer-to-peer connections on Apple TV, and a TV away from home joining by a code. The connector now builds for Apple TV as well as iPhone and iPad (`scripts/build-wittyconnect-mobile.sh apple`, with a pinned gomobile that has the tvOS targets, kept in `.tools/`), and inside an app it keeps its memory under a soft limit the app sets. A TV that has never been at home with its server can't take an invite link in, so it shows a code of eight letters and digits instead and someone signed in types it into **Settings → Remote Access → A TV that shows a code** (`POST /api/v1/p2p/join`, feature `p2p-join`): the server and the TV find each other through the address book under a key made from the code, and each proves to the other that it knows the code before the TV is put on the list and signed in. Works once, for fifteen minutes; signing a TV in as an administrator takes the administrator's password again. [docs/P2P.md](docs/P2P.md#joining-by-a-code) has the design and what a stranger can't do with it.
- Licence: the server and every Witty module are now AGPL-3.0-or-later (they were Apache-2.0), and the client apps are GPL-3.0-or-later. Code forked or derived from another project keeps its own licence, such as WittyCouch Host's Moonlight-derived parts under the GPL-3.0.
- Added: server-driven UI, built around what a media app is made of (`pkg/sdui`, `/api/v1/sdui`). `GET /api/v1/sdui/pages/{page}` renders a page for the profile and device (platform, form factor, device class, viewport, locale, capabilities), tvOS first, with ETags, 304 and `…/diff?since=<etag>` patches, and `GET /api/v1/sdui/topshelf` feeds a tvOS Top Shelf. A page is a list of **sections**: semantic components (`Hero`, `Shelf`, `Grid`, `DetailHeader`, `SeasonList`, `TrackList`, `FilterBar`, `Tabs`, `Banner`, `Notice`, `Text`, and a small layout set for pages of your own) filled from named **data sources** (`continueWatching`, `nextUp`, `recentlyAdded`, `genre`, `collection`, `savedView`, `liveNow`, `similar`, 27 in all) that the server answers through the profile's limits, a page of items at a time (`props.more.url`). Cards come in 14 styles and know which of an item's fields they show; nobody writes a field path. Pages layer: built-in pages, the administrator's, a page per library or kind of title (`match`), variants for a kind of profile or device, conditions on any section (device, platform, profile kind, feature switches, time of day, libraries present), and each profile's own order, hidden and pinned rows, density and card sizes (`/api/v1/sdui/pages/{page}/personal`), which a new parental switch, **Rearrange pages for themselves** (`editLayout`), turns off. The app's navigation is in the model (`/api/v1/sdui/navigation`); Settings is always in it and always the app's own screen, never a page. The catalogue describes itself (`/api/v1/sdui/catalog`: every component, source and property with label, help, type, default and choices), validation says where, what and how to fix it, and administrators get presets, a draft with a preview token for a real device, import and export, a diff between revisions and reset to default. A client says which catalogue revision and optional components it knows and is sent fallbacks for the rest. Colours come from theme tokens only; a page or section takes a theme **scope**. `ui_config.json` now holds only what was changed (`"version": 2`); a file in the earlier format is converted when first read and kept as `ui_config.v1.json`. A profile kept from something (games, Live TV, recording, watch parties, playing on other devices) gets none of its sections, navigation entries, data or buttons, whatever it arranged for itself; with screen time over nothing offers to play and the document says why (`screenTime`). [docs/SDUI.md](docs/SDUI.md) has the contract, a migration table and the reference, and [pkg/sdui/conformance](pkg/sdui/conformance/README.md) has 57 fixtures that renderers are tested against.
- Added: the theme engine. `GET /api/v1/theme` resolves an account's colours from the server's theme and global overrides, the account's own choice, and per-module overrides, with WCAG AA contrast warnings. Administrators set them with `PUT /api/v1/theme/global` and `/api/v1/theme/modules/{module}`. `/api/themes` is unchanged. It resolves both looks of the automatic theme (`scheme`, `variants`), with contrast warnings for each, and the web app uses it: global colour overrides everywhere, and a module's on that module's pages. **Settings → Appearance → Module colours** sets a module's accent. See [docs/THEMES.md](docs/THEMES.md#the-theme-engine).
- Added: secure pairing at `/api/v1/auth/pair`. A TV shows a QR code (`wms://pair?v=1&s=…&u=…&c=…&k=…`, with an ordinary `approveUrl` for phones without the app) and a 6-digit PIN that changes every 30 seconds (RFC 6238 TOTP from a secret only the server holds). The person approving types the PIN shown now; the one before it is accepted too, never the one that comes next. Each PIN works once, five wrong ones end the session, and a session lasts 5 minutes. Signing a device in as an administrator asks for that administrator's password again (`password`, and `otp` with two-factor sign-in), at `/api/v1/auth/pair/{session}/approve`, `/api/v1/pair/approve` and `/api/v1/pair/invite`: 403 with `reason: "password-required"` without it, so apps that approve as an administrator need to send it. The plain codes at `/api/pair` are otherwise unchanged, apart from `needsPin` in `/pair/info` and an optional `pin` in `/pair/approve` for these sessions. See [docs/CLIENT-API.md](docs/CLIENT-API.md#with-a-qr-code-and-a-pin-secure-pairing).
- Added: canvas, a short looping video behind a song or title. It's found beside the media (`Song.canvas.mp4`, `canvas.mp4`, `.canvas/`) or in the metadata folder, or an administrator uploads one (MP4 or WebM, up to 30 MB, kept in the server's own folder). `GET /api/v1/media/{id}/canvas` and `…/canvas/file`, with byte ranges and stream tokens. See [docs/MUSIC.md](docs/MUSIC.md#canvas-a-looping-video-behind-the-song).
- Added: karaoke stems. A song's separated parts (`vocals`, `instrumental`, `drums`, `bass`, `other`) made by a tool such as Demucs are found beside it (`Song.vocals.flac`, `Song.stems/`, `stems/`), with Native Instruments `.stem.mp4` files listed as one multitrack file, or uploaded by an administrator. `GET /api/v1/media/{id}/stems`, and `stems` in a song's playback answer. The server can also make them: see "making stems" below. See [docs/LYRICS-KARAOKE.md](docs/LYRICS-KARAOKE.md#stems-the-real-vocal-track).
- Added: skip markers. Recaps and credits are found from chapter names, as intros were, in English, German, French, Spanish and romanized Japanese, and intros now also from those languages. An `.edl` or `.skip.json` beside a file adds advert breaks and named ranges. `GET /api/v1/media/{id}/markers`; administrators set them by hand with `PUT`, which no scan replaces. The playback answer adds `recap`, `credits` and `commercials` beside `intro`. See [docs/PLAYING.md](docs/PLAYING.md#recaps-credits-and-adverts).
- Added: where to watch. `GET /api/v1/media/{id}/where-to-watch` puts a title's copies here (quality and versions) beside the services that stream, rent or sell it in the region, from TMDB, and `GET /api/v1/discover/where-to-watch?tmdb=&type=` does the same for any TMDB title. Answers are kept as long as streaming listings; without a TMDB key it answers with `reason: "no-api-key"`. See [docs/METADATA.md](docs/METADATA.md#where-to-watch).
- Added: `GET /api/v1/auth/pair/{session}/info` shows who is asking, for an app that scanned the QR code. **Settings → Signing in → Only sign devices in with a PIN** (`pairRequirePin`) turns code-only pairing off: `/api/v1/pair/start` then answers 426. The web app's sign-in screen has **Sign in with your phone**, with a QR code drawn in the page and the PIN counting down. Features `pair-admin-confirm`, `pair-session-info`.
- Added: intros and credits found by ear. `POST /api/v1/shows/{id}/detect-intros`, or **Find intros and credits** on a show, compares the sound of a season's episodes as a low-priority task and keeps the stretch they share as markers with `source: "detected"`. The web player's skip button now uses every marker (recap, intro, adverts, credits) from every source. Feature `intro-detection`. See [docs/PLAYING.md](docs/PLAYING.md#finding-intros-nothing-marks).
- Added: making stems. `POST /api/v1/media/{id}/stems/approximate` makes an approximate instrumental with FFmpeg alone, labelled as approximate; `POST /api/v1/media/{id}/stems/separate` runs a separator the owner installed and named where the server starts (`stemSeparator`, `WMS_STEM_SEPARATOR`), as a task. `GET …/stems` says under `separation` what the server can do for a song. Features `stems-approximate`, `stems-separate`. See [docs/LYRICS-KARAOKE.md](docs/LYRICS-KARAOKE.md#making-stems).
- Added: `POST /api/v1/media/{id}/canvas/generate` cuts a short, silent, looping canvas from a video as a task. A file beside the media over 64 MB or a minute long is no longer taken for a canvas. Feature `canvas-generate`.
- Added: WittyPlay's Docker backend through the server, under `/api/v1/modules/wittyplay/docker/...`: status and diagnostics, installing and removing emulators, each emulator's settings, the list of running games, pause and resume. Each is held to a size and a time. The server tells a module's service who is asking with `X-Witty-User` and `X-Witty-Admin`, and always drops any `X-Witty-` header a browser sends. Administrators' routes are checked by the server as well as by WittyPlay. An emulator's KasmVNC desktop is at `/api/v1/modules/wittyplay/kasm/{sid}/{ticket}/…` (WebSocket included): sandboxed away from the server's origin, reached by a per-session ticket in its address with no sign-in passed on and nothing writable, and passed on only for a game this server started, that is still going, for a profile that may still play. The ticket is kept out of the log. See [docs/MODULES.md](docs/MODULES.md#who-is-asking).
- Added: **Play with a standalone emulator.** `GET /api/v1/games/{id}/emulators` lists the emulators WittyPlay has set up for a game's console, and `POST /api/v1/games/{id}/play/emulator` starts one. The server checks the account's limits and finds the file itself; a browser never names one. In the web app: **Settings, Standalone emulators** (status and diagnostics, the list with each licence shown before an install, progress, update and remove, settings forms drawn from WittyPlay's schema, running games with Stop) and **Play with …** and **Emulator settings** on a game's page. Off until an administrator turns it on. Feature `standalone-emulators`. See [docs/GAMING.md](docs/GAMING.md#standalone-emulators-optional).
- Small machines: the server fits itself to the machine it starts on. On a Raspberry Pi 3, an old Celeron mini PC or a container given little memory, it keeps its own memory within about a quarter of the machine's, reads fewer files and makes fewer thumbnails at once, and a library scan gives way while a video is being transcoded or a channel is running, then carries on. `WMS_MACHINE` overrides what it works out. See [docs/HARDWARE.md](docs/HARDWARE.md#small-machines).
- A film sent with a speed limit for remote access is still sent by the system straight from the disk, as it is at home, and the API's answers and a module's stream borrow their buffers instead of allocating them.
- Fixed: a DVD's sound drifting out of step with the picture after a join between cells. Where a cell starts part way into a sound frame, the 32 ms lost there was stretched back at one sample a second, for minutes, and more with every join. A gap of 10 ms or more is now filled or cut at once, in a video's stream and on a channel.
- Fixed: on a Mac, a module's helper could signal any program of the server's account, the server included. The sandbox's rule against signalling others didn't hold there; it now allows signals only within the helper's own sandbox, and the Mac test requires that (#139).
- `bump-server.sh`, `publish-all.sh` and `check-executable.sh` run on a Mac, with its own bash 3.2 and BSD sed.
- Fixed: on an Intel Mac, Apple VideoToolbox never worked: FFmpeg there won't start it with a quality setting, so the server's test encode failed. It now gets a bitrate for the picture's size there, for streams and library transcoding; Apple silicon is unchanged (#138).
- Fixed: on a Mac, the menu-bar app's `Info.plist` now says why it asks for Desktop, Documents, Downloads, removable and network drives, and a capture device's camera and microphone (#137).
- Fixed: on a Mac, installing over an earlier background service whose property list couldn't be read took the error message for the data folder's name, and the uninstaller couldn't find a data folder with `&` in its name (#136).
- Added: the server as an AppImage, a Flatpak (`com.wittywilla.WittyMediaServer`) and a snap, for `amd64` and `arm64`, on the Releases page beside the `.deb` and `.rpm` and in the same signed checksum list. The AppImage and the Flatpak open the tray app; the snap runs a service. None of the three has been run yet, and none replaces its own files: a new version is downloaded and installed the same way. See [docs/INSTALL.md](docs/INSTALL.md#appimage-flatpak-and-snap).
- Added: WittyRemote, the Remote Protocol. Any signed-in client can announce itself as a device and be played on and steered from any other, through the server: play (an item or a queue, at a position, with a sound track and subtitles), pause, resume, stop, seek, next and previous, volume and mute, sound and subtitle tracks, speed, a TV's arrow keys, and "cast", which hands over what one device is playing to another at the same place. Devices report what they're playing and controllers follow it live. An account controls its own devices; an administrator can let chosen accounts control devices signed in as others, and nothing is ever played that the caller or the device's own account may not see. Under `/api/v1/remote-control`, with a versioned JSON message format any app can implement. See [docs/REMOTE-PROTOCOL.md](docs/REMOTE-PROTOCOL.md).
- Added: watch parties (SyncPlay). Start one from a title's page, give people its six-letter code, and everyone's player stays in step wherever they are: one state on the server, starts set a moment in the future, each player's clock measured against the server's, small drift closed by playing 3% faster or slower and large drift by seeking. The party waits for a member who is buffering, for 15 seconds at most. A host with hand-over, "everyone can control", late joining, two minutes to come back to a dropped seat, and no way to see anything an account's limits don't allow. Rooms are kept in memory and end with a restart. Under `/api/v1/syncplay`. See [docs/SYNCPLAY.md](docs/SYNCPLAY.md).
- The web app: **Play on…** and **Watch party** on a title's page, **Play on another device** in the player, and the two features' switches under **Settings → Sharing & photos** (for the server) and **Profiles → Limits** (for one profile).
- Fixed: the page editor. Publishing a draft no longer throws away what was published after the draft was begun: the draft remembers the revision it was begun from (`baseRevision`), and publishing applies only what the draft changed, page by page, navigation, theme and personalisation, on top of what is published now; when both changed the same item, `POST /api/v1/sdui/draft/publish` answers 409 naming the items (`conflicts`), and `?prefer=draft` or `?prefer=published` settles them. `POST /api/v1/sdui/validate?target=draft` checks a menu against the draft's pages; deleting a page that isn't there answers 404 for the draft as for what is published; `GET /api/v1/sdui/config/diff` names the draft by the revision it was begun from, with `fromDraft`/`toDraft`; the catalogue's native screens say which a menu entry may open (`menu`), and the validator accepts exactly those.
- Fixed: the server-driven UI's command templates made a body that wasn't JSON for a show (`{"items":[show-5]}`). `{item}` now always stands inside a JSON string (`{"items":["{item}"]}`), Watch later and the other collection routes take a title as a number or as `"5"` or `"show-5"`, and `POST`/`DELETE /api/v1/items/show-<n>/progress` mark every episode of a show the profile may see watched or unwatched, so a show's page offers **Mark watched** too.
- Fixed: a title's backdrop on a phone was always asked for 1920 pixels wide, and a hero slide or banner for a title with no backdrop was sent its poster stretched to 16/9. Backdrops and hero slides are now chosen for the window's width at no more than two pixels a point, from the same sizes as every other picture (960 on a phone), and a title without a backdrop gets none. The conformance fixtures for phones and narrow windows changed accordingly, and two new ones (`backdrops-iphone`, `detail-film-phone-no-backdrop`) cover a 402-point iPhone and a title with only a poster.
- Fixed: the SDUI reference said a tablet's pages have 24-point side margins while the device profile, the conformance fixtures and all three renderers use 16 (the `m` spacing, as on every form factor but the television). The reference now says 16, and its table of device profiles has a **Side margins** row (`Layout.SideMargin`).
- Added: an artist's page in the server-driven UI. Artist cards already opened `/artist/{library}?name=`; that route is now in the catalogue (a `detail` page with `library` and `artist`), with a built-in page `detail-artist` (media kind `artist`): a header with the artist's picture, album count and Play, their albums newest first, and every song of theirs by title, all within the profile's limits. The `tracks` source takes no `album` for that. Two new conformance fixtures, `detail-artist` and `detail-artist-tv`.
- Fixed: **Make karaoke versions automatically** set to **Only when an admin asks** or **Never** didn't stop `POST /api/v1/media/{id}/stems/approximate`, which any signed-in account could still call. With either, only an administrator may ask for it now (others get 403 with `reason` `admin-only` or `off`, and a song's stems listing says so); with **Automatically**, one account may ask 40 times an hour, as karaoke's own requests may (429 `rate-limited`).
- Changed: `POST /api/v1/p2p/invite` signed a device in as an administrator without asking that administrator's password again, unlike approving a device at home (`/pair/approve`) and `/p2p/join`. It now takes `{password, otp}` for such an invite and answers 403 with `reason: "password-required"` without them, through the same check; invites for other accounts are unchanged. The web's **Invite a device that isn't at home** asks for the password when the server wants it.

## 0.7.2-alpha

- Fixed: updating any module failed with "the catalogue and the release disagree" on 0.7.1-alpha.

## 0.7.1-alpha

- Modules made for earlier 0.x servers (such as 0.6.x) now install and run on this server when their module API fits.

## 0.7.0-alpha

- **Layouts follow you, per console and shape of device.** `PUT /consoles/{console}/controls` keeps a `layout` for a phone upright or sideways, a tablet upright or sideways, a computer or a TV, and `saved.layouts` gives them all back. A layout places the on-screen controls, the menu button, the shortcuts bar and the picture, or each screen of a DS or 3DS apart, and `null` puts it back as it came. The server checks it itself. A two-screen console says where each screen sits in the frame (`pad.screens`, `capabilities.screens.frame`). WittyPlay's Edit layout uses all of this.
- **A game's settings open where you press for them.** "Settings for this game" on a game's page opened far down the page, away from its button, with nothing to take you there. It now opens in a sheet over the page: from the side on a wide screen, up from the bottom on a phone, with focus in it. It closes with ×, Esc, a controller's B, a tap outside, or Back (a phone's gesture or the browser's button, which no longer leaves the page), and focus goes back to its button. A console's **Look and settings** opens that console's settings, not every game's. Every menu over a game is easy to leave as well, from WittyPlay's next version: Back and × Back to the game stay in view, and a phone's Back gesture closes a menu instead of leaving the game.
- **Films get posters without a TMDB key, where a free one exists.** A film matched through Wikidata gets its poster from Wikimedia Commons: the film poster Wikidata names, or its picture when that's plainly a poster. That's mostly older and public-domain films, as most posters aren't free. They show in Fix matches, a title's match and Artwork tabs, and on films after a scan or **Check for changes**. Each one's licence and author are listed under **Settings → Legal**, *Posters from Wikimedia Commons*. A TMDB key, when set, still comes first. TV shows already get posters, backdrops and episode pictures from TVmaze without a key.
- **Choosing a core is one picker.** On a game's page, **Change core** beside the core that plays it; in **Settings → Consoles & cores**, **Change core** on each console. Each core says what it's good at (accuracy, speed or a balance of the two), where it runs and how it draws on your server, whether it needs a BIOS file of your own and whether it's installed. Choosing one that isn't installed installs it, with its progress, then uses it. It works on a phone, with a mouse, and with a TV remote or controller, and closes with ×, Escape, B or Back, or a tap outside. A game's own core is set the same way, or left to its console's. During a game, the player can open the same picker (`chooseCore`), which offers to restart on the new core: in-game saves stay, and save states stay with the core that made them.
- **Nine more cores to choose from**, each offered only where a build is published: QuickNES for NES; today's bsnes for Super Nintendo; Gearboy for Game Boy; VBA-M and gpSP for Game Boy Advance; Beetle PCE and Beetle SuperGrafx for PC Engine; Beetle Lynx for Lynx (which needs your own `lynxboot.img`); and RACE for Neo Geo Pocket. They come with the next WittyPlay. bsnes played 16 retail Super Nintendo games here, special chips included, with no firmware files.
- **For apps:** `GET /gaming/consoles/{console}/core` and `GET /gaming/games/{id}/core` give the picker's `choices`, and `GET /gaming/cores/{id}/install` how far an install has got. `GET /games/consoles` gives each core's `coreAbout`. See [Choosing a core](docs/GAMING-API.md#choosing-a-core).

- **WittyTV keeps playing in the background.** Switching to another tab or minimising the window no longer stops a channel: the guide's preview carries on with its sound, and a player that goes quiet in the background tells the server it's still there, so the channel isn't stopped behind it. **Keep playing when this tab is in the background**, in WittyTV's look and in the player's settings, turns it off for one device; then a channel stops when you switch away, freeing a tuner, and starts again when you come back. Administrators choose what new devices start with under **Options**. Apps get the same default as `backgroundPlay` in the guide and tune answers.
- **On a Mac whose WittyPlay can use the graphics card, PlayStation 2 plays on Play!, on the card.** LRPS2 comes first for PlayStation 2, but can't use a Mac's card, so it would still have drawn on the processor, which can't keep a Gran Turismo 4 race at full speed. A game Play! can't open still goes on to LRPS2, and someone who chose LRPS2 keeps it.
- **Comics whose pages are PNGs called .jpg get their cover.** Several public-domain comics name their PNG pages `000.jpg`, and the server's picture tool chose how to read a picture by its name, so their covers failed during scans ("bits 193 is invalid", "unsupported coding type") and the comics had none. It now reads what a picture really is from its first bytes, for every book and comic cover.
- **A theme made with the theme maker shows again.** The server's own security policy refused the stylesheet the page made for it, so the page fell back to the plain built-in look, in every browser. It's now applied in a way the policy allows.
- **On a big screen, the account menu opens and the sign-in screen fits.** At 2200 pixels wide and more the page was enlarged with CSS zoom, which Firefox and Chrome also apply to positions on the screen and to the window's height: the account menu opened off the right edge, so clicking your name seemed to do nothing, and the sign-in screen was a quarter taller than the window, so it scrolled and sat low. Big screens now grow their text, spacing and frame instead, and look much the same.
- **Menus always open on screen, and stay open.** A menu from a button, such as the account menu, is placed wholly on the screen even when its button can't be measured, and a list or row scrolling elsewhere on the page no longer closes it as it opens; the page scrolling its button away still does.
- **WittyPlay's games home is shelves.** Each console is a shelf, and its games stand on it as their console's own kind of case, covers showing (a box, a clamshell, a jewel case, a keep case), as cartridges, cards or discs, or as spines on a bookshelf: a switch above the shelves, kept on each device. Where you left off leads the page with the picture you stopped at; a console's page opens with its collection band; a game playing on another of your devices offers **Continue here**. A game's page says **Moments** for its save states.
- **Rewind is on by default for the 8-bit, 16-bit and older handheld consoles**, whose games take little memory to rewind. An administrator can still turn it off for everyone, and anyone for themselves.
- **Play one game from several devices.** The host of a game makes a four-letter code that lasts ten minutes, and anyone signed in to the server joins with it, if their profile may open that game. Saving, loading and stopping stay the host's.
- **Apps learn what each console can do** from `GET /games/consoles`: its era, its screens, its controls, discs and memory cards, its starting look and its case and cartridge, so they can build their menus from data. See [Games: the API for clients](docs/GAMING-API.md#what-a-console-can-do).
- **With a WittyPlay older than 0.3.5, version 2 of the game stream says it needs an update** (`needs-update`), rather than failing with an error, and isn't offered. Version 1, which every app and the website use with that WittyPlay, plays as before.
- **A game on several discs starts sooner.** Its archived discs are unpacked side by side instead of one after another. Final Fantasy VII, with its first disc as `.bin/.cue` and two more as `.7z`, waited two minutes to start from a USB drive before its first disc could play.
- **An encrypted 3DS game's page says so before Play is pressed**, in the same words as Play: no server can play that copy, so it comes before anything this server lacks. A copy you decrypted yourself, from a console you own, will play.
- **Ready for a Mac's graphics card.** When WittyPlay's runner can draw on a Mac's card, PSP, PlayStation and PlayStation 2 games on Play! use it, at full speed on a fraction of a processor core. Nintendo 64 and LRPS2 stay drawn by the processor there, as their card renderers draw black pictures or nothing on a Mac, and the game page says why.
- **On a phone, the website and the apps are one design.** The row of sections at the top gains a frosted surface once the page scrolls under it, instead of floating over the cards, and the activity button no longer cuts off its last name. Pages below Home, a library or a tab have a round Back button in its place. A film's or show's page has one row of actions, Play, Save and "⋯" for the rest, and its picture fades into the page with no line under it. A library's tools (All films, Fix matches, Categories, Scan) are behind one "⋯" beside Filters instead of taking two rows. Search shows three posters across. The avatar in the bar opens **You**, as in the apps: your name and Switch profile, then everything about your account, this device and, for an owner, the server, as grouped lists that lead to each page, then this server and Sign out. Settings is a grouped list with coloured icons. Pages load as grey shapes of what's coming, and a title with no picture shows its name on its own colour. Wider screens are unchanged.
- **Every core says which server platforms it runs on, and how it draws on yours.** Settings → Consoles & cores shows it for each core, the core choices say how each draws here, and a game the server can't run says which servers would. Every device plays what the server can run, since the server streams it.
- **No more broken core downloads.** A core that isn't published for your server's platform isn't offered to install, and says what plays the same console instead: Beetle Supafaust has no macOS build, so a Mac suggests bsnes 2014 Performance. A weekly check finds a download that's gone before anyone meets it.
- **PlayStation 2 plays on a Mac**, drawn by the processor like Nintendo 64 and PSP, with your own BIOS. On an Apple M3 Pro it ran mostly at full speed, slower in places, and the game's page says so first.
- **BIOS files are found by what they are, not what they're called.** Keep them in a `BIOS` folder beside your games under any name: the server recognises each by its checksum after a library scan or when you press Play, copies what a core needs to its own BIOS folder, and never uses a file whose contents don't match. **Settings → Consoles & cores** shows each one's region, where it came from and which is in use, and a game's page names the file. A PlayStation 2 game starts on a BIOS from its own region when there's one.
- **The game page no longer says a PlayStation 2 BIOS is missing when it's there** under another name than `scph39001.bin`.
- **An encrypted game says what would play:** a copy you decrypted yourself, from a console you own. Nothing here decrypts a game or looks for keys.
- **Nintendo 64 and PSP play on a Mac.** A server without a graphics card games can use, such as a Mac, now has its processor draw these two consoles, at their own resolution. A game's page says so before you press Play, as they can run slower and keep several processor cores busy. On an Apple M3 Pro, Nintendo 64 games ran at full speed, and a demanding PSP game mostly did.
- **Games that can't play on this server say so, and why, instead of crashing.** On a Mac or any server without a usable graphics card, PlayStation 2, Dreamcast and 3DS games now show **Not on this server** with the reason on their page, in the library and in Settings, and Play turns them away before anything starts. Apps get the same answer from the API: `reason: "gpu"` with `message` and `gpuMissing`.
- **One console's games failing no longer takes every game away.** Three games in a row that couldn't start, such as Nintendo 64, PlayStation 2 and PSP on a Mac, counted against WittyPlay itself, which then went out of use for every game on every device. Now only WittyPlay's own helper failing counts. A game that won't start is recorded against its core, and every other console keeps playing. A version that went out of use this way is put back in use once.
- **Stopping the server waits for what it was doing by itself**, such as looking for BIOS files, checking the graphics card or noting channel logos, and for activity still being saved, before it closes its database.
- **Stopping the server waits for Live TV's work too**, such as a channel scan, a guide update or a recording, before it closes its database. Anything still going after 10 seconds is left, and the log says what it was. A recording the stop cuts short keeps what it recorded and says the server stopped during it, where it could look finished before.
- **One way to stream a game to every device.** Browsers, the Apple app and the Android app can all connect to a game through one route, `/play/{id}/stream`, with the same messages over WebRTC and, where UDP can't get through, over a WebSocket. It's version 2 of the stream, chosen from measurements on real games and simulated networks: [docs/GAMING-STREAM.md](docs/GAMING-STREAM.md) has the decision, the numbers and the wire protocol. Several devices of one account can play one game, each holding its own players, and a phone can join as a controller with no picture. The website's player uses it with WittyPlay 0.3.5. Version 1's routes keep working until the apps have moved.
- **TV mode.** The website can be laid out and driven like the Apple TV and Android TV apps, for a TV across the room: Home, Libraries, Games, Live TV and Search along the top with You at the right, a Search with letters on the screen, You in two columns, and Who's watching with large faces. It works with a TV remote, a game controller (the bumpers change tab, Start opens a page's options), a keyboard, and still a mouse or touch. Turn it on in **Settings → Appearance**, with **TV mode** in the account menu, or with `?tv=1`, which the desktop app on a TV and Plasma Bigscreen already use; **Leave TV mode** is in You. It replaces Big screen mode, which only made the words larger: anyone who had that on gets TV mode. With TV mode off, nothing changes.
- **Record is offered only where a channel can be recorded, the same in every app.** The server decides it once and sends `canRecord`, true or false, wherever it describes a channel: the guide, a channel's details, search, reminders and the channel lists. Only channels from a tuner can be recorded, never channels made from your library, and not encrypted channels or ones marked not to be recorded. Recording and series recording refuse anything else with a plain reason, and on the website R no longer tries to record a programme that has finished.
- **Games start on a Mac.** Every game failed with "The emulator crashed while running this game", whatever the core. The server put WittyPlay's helper in Apple's sandbox, and a Mac won't start one sandbox inside another, so the sandbox each game gets of its own couldn't start, and neither could the game. On a Mac, WittyPlay's helper now runs outside the server's sandbox, and each game keeps its own, which is the stricter: no network, no other programs, and nothing to write but its saves. **Settings → Modules** says so. After three such failures the server had taken the WittyPlay version out of use, so games answered "WittyPlay isn't on this server". The first time a Mac server starts with this fix, it puts back in use, once, any version taken out of use because its game runner kept stopping, and the module's history says so. A version that fails that way again stays out of use. Tried on macOS 27 on Apple silicon with the app as the build makes it: a Game Boy game on Gambatte and an NES game on FCEUmm started, and one played in a browser.
- **The Mac app's server can be found and reached on your network.** macOS's Local Network privacy blocked it without asking, so phones, TVs and other computers never listed it under **On your network**. The app and its server had only the signature the linker gives every program, all called "a.out", which macOS can't ask about by name. They're now signed as WittyMediaServer, in the `.pkg` and the `.tar.gz`, and the first time the server reaches the network macOS asks whether it may: choose **Allow**.
- **Apps on the server's own computer find it.** The server's announcements on the home network never reached the computer it runs on, so an app there, or the iPhone simulator on that Mac, could miss it under *On your network*, lose it after a couple of minutes, or keep showing it once it had stopped. Other devices on the network weren't affected.
- **On a Mac, choosing Allow is enough: no restart.** When macOS asks whether the server may use the local network, what it had opened before the answer stayed blocked after **Allow**, so nothing found it until it was restarted. It now notices it can hear nothing and opens again, within a minute, and its log says when it can't hear the local network.

## 0.6.2-alpha

- **The Windows installer updates an installed copy again.** Installing 0.6.1-alpha's `.msi` over 0.6.0-alpha stopped with "The error code is 2613" and put the old version back. The step that stops a running copy was placed where Windows Installer doesn't allow it, which only shows when one installer version replaces another. Every release's Windows installer is now tested installing over the one before, for everyone, for one account and as a service, before it's published.

## 0.6.1-alpha

- **DVDs and Blu-rays in Firefox.** Menus, intros, trailers and films no longer show shifted down or cut off, and a menu's buttons line up with its picture again, at any display scaling and in the mini player. The picture is now placed in the same rectangle as the buttons, in the disc's own shape, instead of being left for the browser to fit, which Firefox got wrong. The fix is in the server's web app, so it comes with this server version: no module needs updating.
- **A stream link is accepted only exactly as it was given out.** Another spelling of the same signature, with spare bits at its end set, used to be read as the same link. It couldn't open anything the real link couldn't, but a link now has one form only.

## 0.6.0-alpha

- **Nintendo 64 homebrew built with libdragon plays.** It goes to ParaLLEl N64 with the settings it needs, on the CPU alone. Without that core, the message says to install it, rather than that the emulator crashed. Some newer homebrew still stops on its own error screen, and the game says so when it starts.
- **Slow core installs finish.** Every request that wasn't a read was cancelled after two minutes, however well it was going, which cut off core installs on slow connections.
- **Lighter on a small server.** Checking a library that hasn't changed takes a tenth of the processor it did: about 1 second instead of 10 for 43,000 files, and it happens every six hours. First scans of films and shows use half the processor, as a title's picture now comes from the nearest keyframe (on a 7 GB film, 110 ms and 77 MB instead of 2.5 s and 219 MB). A library page of one library is about 80 times quicker to look up in the database on a server with a big music library. An idle server wakes a quarter as often and starts with less memory. The install is 6 MB smaller.
- **Quicker pages, especially away from home.** Lists are sent compressed, so a page of a library is a tenth of the size to fetch. The first page no longer brings the code for game pages, adding a library or the player's controls, and the video engine waits until something plays: the TV guide and photo pages are 180 KB lighter.
- **A damaged picture no longer costs two minutes of a whole processor core every time it's looked at.** A `.jxl` file that isn't really JPEG XL isn't listed any more, and a picture that can't be made isn't tried again for an hour.
- **Thumbnails, disc stills and playlist files have limits on disk** (4 GB, 1 GB and 64 MB), and what's oldest goes. Anything removed is made again if it's asked for.
- **Fixed:** a machine too busy to answer FFmpeg's questions at the wrong moment left HDR flat and dim until the next restart.

- **WittyTV with a remote:** arrows change channel again after the first press, as focus no longer lands on the player's buttons. Back from the player to the guide can't lead back into the player. Down from the bar above the guide's grid always reaches the grid, and Up from below it does too, with whatever is lined up around it. The guide's first focus is Watch full screen. Coming back to a page that's slow to load, focus still finds its way, and OK with nothing focused goes to the page's main action rather than doing nothing.
- **Controllers:** a DualSense's D-pad works in Android's web view, where it reports no layout. An app can offer a way out for when Back has nothing left to go back through.
- **Big screen mode:** a long name of the server's own wraps in the side menu rather than being cut off, and the menu has no sideways scrollbar. A web view's own choice of focus no longer stands in for a page's first focus.
- **Games on a current Linux.** melonDS, Play!, SwanStation and PPSSPP now start: each failed for its own reason, none of them a game's fault, and nothing was loosened in the sandbox to do it. A core that needs shared memory has a private folder of its own instead of the system's. PlayStation and Dreamcast discs whose sheets name their files in the wrong capitals play on Linux as they did on Windows, and Dreamcast memory cards now last, where a save to one used to be lost. Every core offered was played through the real stream under the sandbox.
- **3DS packages.** An unencrypted `.cia` plays, from a small test program built for the purpose, with or without the marks and ticket a decrypted package keeps. Its program is copied out once and kept for next time, where a big game used to be copied at every start. Encrypted files are refused exactly as before: `wittyplay-probe cia-info` prints the bytes that say which one a file is.
- **WittyTV has themes of its own, apart from the app's theme.** Modern, Classic, Satellite, Teletext, Newspaper, Big picture, Outline, Compact and Custom replace the two looks and five colour sets, each drawn as a small picture of itself and each really built differently. They cover the guide, the player's banner and mini guide, recordings and the other TV pages.
  - Modern, Big picture, Outline and Compact take their colours from your app theme, and say so. Any colour can be overridden, per theme, with a way back, and it stays readable whatever you pick. Custom keeps your own layout, type and colours.
  - **Look** on the guide and **Settings, Appearance** both have it, and say which wins: your choice, then what your app theme suggests, then the owner's default for new viewers. Looks saved earlier moved over as they were.
  - Every theme has real room above its first line, at every size, and clears TV overscan across the room. The guide now fills the space under the app's bars, whatever else is showing there.
  - The preview starts well above its old 320 pixels: a share of the window that suits the theme, up to half the width in Big picture, and the whole width on a phone. A size you chose stays yours, and it can still be dragged, moved with the arrow keys or chosen by name.
- **Logos, anywhere one is needed.** Tuner and playlist channels now find theirs by name, only exact matches take one by themselves, and a person can put a wrong one right, per channel, through new channel lists. For a network, studio, game studio, console, streaming service or channel you can search by name, choose among results with their source and licence in view, keep your own upload, or choose none. **Settings, Metadata agents, Logos** finds any of them. Until you've agreed to downloads, these places explain and link to the one agreement.
  - Every screen with a logo now has its rights notice, including shows, titles and the TV player. The list of where logos came from is complete, and everyone signed in can read it under **Legal**.

- **Security, second pass over what this release added.** Attacks were tried against the store, backups, support bundles and game cores:
  - Restoring a backup on a new server asks for the setup code, as setting one up does. A stranger on your network could otherwise get
    there first and restore a backup with an account of their own.
  - A module from another store now obeys `WMS_NO_MODULE_FORKS` and the refusal on systems that can't box it in, and a store you turn off can't
    install anything or be fetched. It keeps at most 64 MB of pictures. The key you were shown is the key that's pinned.
  - Looking at a store on your own network, and giving Tdarr a new address, ask for your password: what comes back says what's listening there.
  - Passphrases, several kinds of API key and `password: x` as a program prints it are taken out of logs. One log file or crash report goes
    through the same check as a bundle, and only asking in so many words turns sanitizing off.
  - An administrator's uninstall doesn't follow links left in other people's folders, and the Windows and Mac installers won't set rules
    through a link or junction someone left where the data folder goes.
- **What a module is held to, in plain words.** Helpers had no limits at all on FreeBSD or a Mac. On FreeBSD they now can't start programs, open a
  socket or write into a file, and as root they also go in a jail. On a Mac they run in Apple's sandbox, which hasn't been run on a real Mac yet. Neither
  is a full sandbox, so modules from other publishers stay refused there. Settings, Modules and the store now say what a helper is held to wherever it's
  short of one, Windows included.
- **PlayStation 2 runs under the sandbox on Linux,** where its core used to crash on loading. It keeps its shader cache between games, and backups leave it out.
- On a Mac, a game's sandbox refused to start the game at all. Found by reading, as this hasn't been run on a real Mac.
Modules are now separate from the server, with a store to find them in; there are real installers and uninstallers on each system; and help is built into the app. TV, music, games, metadata and the look of everything have been rebuilt.

### Before you update: what you'll notice

Most of these come from a security review. [Config file and folders](docs/CONFIG.md) explains every setting named here.

**Modules and programs**

- **Modules are downloads now.** The server starts with none it doesn't need and offers each one when a page asks for it. Modules from before this release can't run: the store offers the current version.
- **Scripts that run `wms` need the new name,** `wittymediaserver`. A small `wms` stays in the `.zip` and `.tar.gz` for this release. `wms.json`, `WMS_` settings and your data folders haven't moved.

**Setting up and choosing folders**

- **Setting up from another device needs the setup code,** which is on the server's console, in `docker logs` and in `setup-code.txt` in the data folder. `setupFromHome` goes back to not asking at home.
- **Network shares and device paths can't be chosen from another device** unless `allowNetworkPaths` is set. Libraries already on a share keep working.
- **The Java for Blu-ray menus is set in the config file** (`javaPath`, `WMS_JAVA`), no longer in Settings. A location saved earlier is ignored.

**Live TV**

- **A playlist from the internet can only hold web streams,** http or https. RTSP, RTMP, SRT, UDP and DASH channels in one stop working; add them as single streams. A name that resolves differently at home (split DNS) counts as the internet, so its channels on your own network stop: use the private address or a `.local` name.

**Games, modules and themes**

- **Custom game cores need `WMS_GAMING_CUSTOM_CORES=1`** on the machine. If you use them, set this after updating.
- **`WMS_NO_MODULE_FORKS=1`** keeps forks of modules off, whatever an administrator asks.
- **Themes can't load images or fonts from other sites.** A theme that does is refused. Put them in its ZIP.

**Accounts**

- **Recordings belong to each person.** An administrator sees all of them.
- **A Guest profile can't upload games, and only adults can add patches.**
- **Only an album's owner can make a link to it.**

**Limits you might reach**

- **Connections:** 2048 in all and 128 from one address. `maxConnections` changes the total. Docker Desktop makes everyone look like one address, so it reaches the second limit sooner.
- **Stalled clients** are let go after 2 minutes, or 15 for a file being played.
- **Requests:** JSON bodies are limited to 1 MB, and anything sent without signing in to 16 KB and 15 seconds.
- **Failed sign-ins** are counted until six hours of quiet.
- **Per person:** 50 recordings waiting and 20 series, a 100 GB upload total (in **Settings, Sharing & photos**), 5000 comments, 200 collections, 200 albums and 4 open discs. Opening a fifth closes your own oldest.
- **NFO files** can be at most 1 MB.

**FFmpeg**

- **The bundled FFmpeg moves from a rolling build to the 9.0.2 release** on Windows, Linux and macOS, and only reads library files as real media formats. 32-bit Linux packages keep the newest build there is for them, which was 7.0.2 when this was checked.

### What hasn't been run yet

This is an alpha, so here's what has and hasn't been tried.

- **Windows:** the `.msi` was built and tested under Wine, not on a real Windows machine. ARM64 wasn't checked.
- **macOS:** never built or run here. That covers the `.pkg`, the uninstaller, modules and the sandbox written for a helper.
- **FreeBSD:** the amd64 package and service passed in virtual machines, and a helper's limits were tried from inside one. No real hardware and no arm64.
- **Apps:** Android ran on emulators only, including Android TV. iOS and tvOS have never been built.
- **Game delay figures** were measured with the server and browser on one machine, not from a real screen. Firefox, Safari, phones, TVs and real networks weren't run.
- **Tdarr** itself has never been run against this, because downloading it binds you to its licence.

### Modules

- **Repair no longer says a module has a copy in the server.** It said modules carry on with "built-in copies", which stopped being true when modules moved out.
- **The module store:** search by name, description or category, browse by category, and filter by installed, updates,
  publisher and platform, with a page for each module: what it does, screenshots, what's new, what it asks for, what it's
  built on and which servers it fits. In Settings, Modules, and at `/settings/modules/store`.
- **Update All Modules:** updates everything in order of what's built on what. One failure doesn't stop the rest. Each
  module shows its progress, the run ends with a summary, and it can all be taken back.
- **Errors a person can follow:** every failed install or update says what happened and what to try, with Show details,
  the module's own log lines, a copy button and a link to the repair tools. Each module has its own log view.
- **What's new:** the latest changes from your modules on the Modules page and each module's page, and a plain line when
  there's nothing to report.
- **Other stores:** add a store run by someone else, after a plain warning about what a module can do, who holds its key
  and that nobody here reviewed it. Its key is pinned, and a change is refused loudly. Everything from one is labelled, and
  it can be turned off or removed.
- **Which modules run:** modules start with this release. One built for an older server can't run, and the store and the
  installed list say why and offer the current version. Later servers may keep running a module built for this release or
  after, as a limited courtesy that isn't promised until the beta.
- **Modules are completely separate from the server.** The server has none of their code in it, starts and is fully
  usable with none of them, and a page whose module is missing says so and offers to add it. Adding, updating, removing or
  turning one off needs no new server and no restart. Each runs as a program of its own in a sandbox, or in the browser, and
  is checked against its signature before anything runs.
- **Modules start here.** They work with this release and later ones, and nothing older. A version built for less is
  refused, and the server says why. Limited backward compatibility may exist unofficially, but nothing promises it.
- **A signed catalogue** lists every module and its versions, from a new repository, WittyModuleCatalog. A release of the server
  can carry a starter set of signed modules for a machine with no network.
- **Each module carries the licenses of its own libraries,** which a server shows at `GET /api/modules/{id}/notices`.
- **Every module with a program comes for Windows, Linux, macOS and FreeBSD.** One with no build for a system says that in plain
  words in place of the button to add it, and so does anything built on it. WittyCouch Host has no FreeBSD build yet, so WittyCouch
  says that on FreeBSD.
- **`wms dvd`, `wms bluray` and `wms cd` are gone,** along with the built-in copy of each module. The disc tools are for developers now, in those modules' repositories.
- **Every module and app is now a project of its own.** WittyPlay, WittyDVD, WittyBluray, WittyCD, WittyDisc, WittyTuner, WittyPhotos,
  WittyCouch, WittyCouchHost, WittyRigs, WittyIntegratedFileBrowser, WittyModule, the reader plugins, WittyVisualizer, WittyReader,
  WittyMediaPlayer and WittyMediaClient each have their own repository, history, changelog and releases. The older `clients/desktop`
  and `clients/mobile` shells are retired: WittyMediaClient replaces them.

### First-time setup

Rebuilt so someone who's never done this can finish it, with a keyboard, a remote, a phone or a screen reader.

- **A step belongs to what needs it.** The games and disc pages appear only with their modules, lyrics only where music can be played, and each page says where in Settings to change its answer.
- **Restore from a backup** is one of the two buttons on the first page. Restoring from there now moves on by itself when the server comes back, where it used to sit on its last message.
- **Choosing modules** downloads them through the store's own install, one at a time with progress, and says plainly what didn't work. It no longer says nothing is downloaded. It also asks what to do when a module has a new version.
- **Logos, lyrics, Wikipedia and streaming lists** are each a question of their own, off until answered, with what's sent and who owns what said beside them.
- **Setting up from another device:** the page says where the setup code is, on each system. **A share chosen from another device** lays out the three ways forward as soon as it's typed.
- **Posters beside your files:** setup now asks. It's still on unless you untick it.
- **Remotes:** every step has an address, so Back goes back a step, and OK now ticks an ordinary checkbox or chooses a radio button anywhere in the app. Before, those only answered to the space bar, which a remote doesn't have.
- **The last page** reads what you chose back from the server, rather than from what was pressed.

### Help

- **Pictures, all through the guides and on the project's pages,** taken from a real server full of openly licensed films, music, books and games, with a credit under each one that shows someone's work. Help shows small copies, loaded only as they come into view.
- **First-time setup, step by step:** a new guide with a picture of every page.
- **Help, built in.** Every guide is in the app under **Help**, in the account menu, at the top of each settings page and on the sign-in page, with search. It works with no internet connection, and anyone can read it. Nothing sends you to GitHub to find out how something works any more.
- **Guides rewritten** against the code, with new ones for libraries, accounts, apps, playing, a tour of Settings, what each media type supports, lyrics and karaoke, books, games, the metadata folder, uninstalling, the module store and Tdarr.

### Installing and uninstalling

- **The download page names WittyMediaClient.** The README, [Installing](docs/INSTALL.md) and each release now say which file is the server, and send phones, TVs and other computers to a browser or the app.
- **Real installers, on every system.** Windows gets a normal `.msi` setup: just for you or for everyone, Start menu entry, optional background service,
  firewall rule, start at sign-in, desktop shortcut and command line, each asked for in plain words, with silent flags for admins, and updating in place.
  macOS gets a `.pkg` with a background service. Linux gets a `.deb` and an `.rpm` with a systemd service and a layout ready for a package repository. Each
  takes over from a copy that 0.5.2-alpha or older installed, keeping your library. These replace `wms-setup.exe` and `install.ps1`. FreeBSD gets a `.pkg` with an
  rc.d service, and `install.sh` still works there and on any other Linux.
- **Uninstalling removes everything, if you ask.** Windows' Installed apps, **Uninstall WittyMediaServer** on a Mac, and `wittymediaserver --uninstall` anywhere, FreeBSD included,
  ask whether to keep your library, accounts and settings. A full clean-up takes the program, services, tasks, firewall rules, startup entries, shortcuts,
  registry keys, data, caches, logs and downloaded modules, then lists what it removed and what it couldn't. It never touches your media or anything it didn't
  make, and recorded TV and backups have a question each.
- **Programs you can tell apart.** You open `WittyMediaServer`. Everything else is in a `bin` folder and named for its job: `wms` is now
  `bin/wittymediaserver`, and `wittyplay-host` is `bin/wittyplay-game-runner`. On Windows each says what it is in its Properties and in Task Manager. Scripts that
  run `wms` need the new name; a small `wms` stays in the `.zip` and `.tar.gz` for this release. In Docker the command is `wittymediaserver`, and the compose service
  is too. `wms.json`, the `WMS_` settings and your data folders haven't moved.
- **The tray app shows a server that's already running**, such as a background service, instead of failing to start a second one.
- **Windows' background service is a real service,** under a limited account, in place of a boot task that ran as SYSTEM.
- Test builds are no longer signed with the release key unless `SIGN=1` says it's a real release.

### WittyTV

- **WittyTV guide:** rebuilt around the highlighted programme: channel, title, times, how far in, what's next, and Watch
  full screen, Start over, Open the film, favourite, channel up and down, and the whole day. Filters for favourites and
  categories, jumps to tonight or tomorrow, a search across the schedule, reminders, a mini guide over the player, and
  an *On TV now* row on Home. Very short programmes are handled properly in the rows.
- **WittyTV preview:** resize it by dragging its corner, with the keyboard or remote, or to a named size. It sits beside
  the programme rather than over the guide, so at any size it covers nothing, and it can be hidden. It's remembered for
  your account.
- **WittyTV looks:** the classic cable box stays, joined by a modern look, Midnight colours, your own two colours, a
  colour for each channel, and a theme can suggest a look.
- **WittyTV discs:** a channel can play a disc's main feature or scenes you pick by chapter, from thumbnails, and fine-tune
  to the second. DVDs and Blu-rays alike. Encrypted discs stay refused, with the usual message.
- **WittyTV bumpers:** a bumper library (upload, or choose from your media), and rules per channel: before or after a
  programme, between commercials, or a break every so many minutes, mandatory or only for particular films, shows,
  genres or collections.
- **WittyTV timetable:** "cut commercials short" keeps programmes starting on time, with clear choices about what may give
  way, and the editor shows the whole day with what was cut. Commercial breaks can now come inside a programme, and give
  way the same way.
- **WittyTV logos:** channels wear their network's or studio's logo from the logo service, or one you pick, and the modern
  look shows a title's own logo art.
- **Fixed:** uploaded bumpers keep playing when the data folder moves, as after restoring a backup somewhere else.
- **WittyTV channels:** one click for studios and your collections as well as genres, decades and networks, with *Add all*.
  Holiday seasons and marathon blocks. Channels you already have carry on as they were.

### Titles, posters and details

- **Edit details:** one dialog for a film, an episode or a show, in sections, with Delete, Cancel and Save always in view. Every field says where its value came from, can be locked so nothing changes it (no scan, refresh, new match, NFO or file beside it, matched or not), and can go back to what its source said. It also has artwork from every source with your own uploads, banners and title logos, where the intro ends (typed, or picked in the player), bonus features, versions, moving to another library, and logos.
- **Search and match:** every source at once, or a TMDB, IMDb, TheTVDB, TVmaze, AniList or Wikidata id or address. Each result says how likely it is and why. Choosing one shows what would change, field by field, before anything does. A match you choose stays through scans and refreshes, and a wrong one can be removed, keeping only what you typed.
- **Refresh shows what will change** before it changes anything, and keeps the match a title has. It used to search again and could lose it.
- **Fix matches:** a list of everything that needs a look, worst first, with suggestions and reasons, a key for each action, several at once, editing many titles together, renumbering episodes, naming rules and ids in file names, and a history where anything can be undone.
- **Studios and networks:** first-class data with a row of logo cards and a page of everything from each. Logos are an optional download from Wikimedia Commons, only with your agreement, kept and served by your own server, in white and dark so they read on any theme. Without them, the names look right as text.
- **Categories:** made from genres per library, with spellings of the same genre put together, and they can be hidden, reordered, renamed and merged, with art from what's in them.
- **Browse by anything:** type, category, studio, network, year, decade, age rating, score, picture, sound, audio and subtitle language, edition, tags and whether it's been watched, sorted by Shuffle, Recently added, Title, Newest, Oldest, Highest rated or Best quality. Views can be saved and pinned to Home.
- **Streaming listings:** optional, off until you accept each statement of what it is. Sorts the media on your server by what services currently list it, with a date and credit. Nothing plays from those services.
- **Collections from film series:** when a source says films belong to a series, a library shows them as a collection by itself, and the Collection field changes it.
- **A library's header stays in view** as you scroll, with its name, sort and Filters.
- **Arrow keys and a remote reach everything** in the edit dialog, Fix matches and Pick in player, and carry on from nearby when the button you pressed goes away.
- **One library header** on film, TV, disc, music, audiobook and book libraries, with sort direction everywhere.

### Music

- **A new front page for music, audiobooks and podcasts:** covers to flip through with their reflections, artists as round photos, albums and songs as shelves with **See all**, and colours taken from the artwork. **Play my music** shuffles it all.
- **Full-screen player:** artwork with a visualizer behind it, the full transport, and volume, playlists, a sleep timer, the queue and likes along the top. Keys for everything, and arrows alone reach every control.
- **The bar along the bottom** is new: floating, with shuffle, repeat, like, volume and the queue, and it collapses to a small button. It leaves room under the page, and steps behind the account menu.
- **Lyrics that follow the music.** From a `.lrc` file beside the song, the song's own tags, or, if the owner agrees, LRCLIB, which is free and needs no key. A paid Musixmatch key or your own LRCLIB server can be added. Press a line to go to it, nudge the timing for yourself, or correct it for everyone with **Tap along**.
- **Karaoke:** big words that fill in as they're sung, a count-in, the next line waiting, the voice turned down, and the key moved up or down. The screen says what the voice reduction can and can't do.
- **Visualizer:** Bars, Waves and Drift are on behind the artwork in the full-screen player, with a large button and a **Slow** switch. **It no longer changes effect by itself** unless you choose an interval, now up to every 10 minutes.
- **Sound:** no gaps between songs, crossfade, ReplayGain and a ten-band equaliser.
- **What's playing comes back after a reload,** stopped where it was, with the queue, shuffle and repeat, and it waits to be asked before fetching anything.
- **The queue can be edited as it plays,** and saved as a playlist. Shuffle now really reorders it. **Liked songs, Most played, Played lately** and **stations** made from a song.
- **Artist pages,** with discography, and a biography and photo from Wikipedia if the owner agrees. An `artist.jpg` in their folder comes first. Multi-disc albums are divided by disc, with other versions of an album offered below it.
- **Read:** a booklet or text file beside an album, from the full-screen player.

### Games

- **Games:** far less delay. From a press to the screen went from 75 to 270 ms to 11 to 31 ms, or about 50 on PlayStation 2, measured with the server and browser on one machine. Bands and a grid in some PlayStation 2 games are gone, colours are right, and streams come back by themselves from a dropped network or a stuck encoder. The on-screen numbers show where the delay goes.
- **Game libraries know what's a game.** A file's own bytes now decide which console it's for, and whether it's a game at all: headers, boot sectors, `SYSTEM.CNF` and `PARAM.SFO`,
  even inside a compressed `.cso`. A readme called `.md`, a BIOS, a copier's firmware, an update or a music CD no longer becomes a game, and a PlayStation 2 disc in the wrong folder lands in the right console.
- **Needs a look.** What can't be proven doesn't become a game. It goes on a list on the library's page with its reason and a one-click fix, beside a list of what was left out and why.
- **One game, however it's kept.** Discs come together as one game, in folders, in archives or a mix, with the disc changed from the game's menu. Copies are found by checksum. Regions and revisions
  share a tile, with each still its own game. A set's best version plays, and another can be chosen.
- **Fix this game**, on its page: the wrong console, not a game, which version, split a version off, and why the server believes what it does.
- **Importing thousands of games** takes no attention. It runs in the background, survives a restart and shows how far it's got. Every game gets its name, checksum match and box art from the local
  database first, in about a minute, before any online source is asked. A fan's hack isn't named after the game it was made from, and a set's right region is what's named.
- **PlayStation 2 saves work.** The core had nowhere it could write its memory cards, so games said no card was inserted. Each account now has its own cards for each game.
- **Which version comes first** is yours to set, in Settings, Consoles & cores: USA first isn't right for everyone. It decides which file of an archive plays, which version leads a tile and whose names are used. Games someone has already played keep the version they have.
- **A title you typed stays.** The first scan after an upgrade goes over every game, and could put the file's name back.
- **3DS:** whether a file is encrypted now comes from its bytes, and an encrypted one says so on its page before you press Play. New 3DS games tell the core to be one. Updates and extra content aren't listed as games.
- **Console and studio marks:** logos for consoles and game studios from the logo service, optional as all logos are, and a typed label that looks right without them.
- **A full server says so straight away,** rather than unpacking and patching a game first.
- **A new home for your games.** A hero of covers on a shiny floor with the page tinted by the cover at the front, Continue
  playing with a picture of where you left off, Consoles with their game counts, then recently added, favourites, most played
  and shelves by genre and series. Sort by most popular, newest first, oldest first or A to Z, filter, and jump to a letter.
  Any number of games stays quick: only what's on screen is ever on the page.
- **A new page for each game**: its art, screenshots, year, publisher and players, save states with pictures, cheats, controls,
  and what it needs to play. If something's stopping it from starting, the page says so and takes you to the fix.
- **A new game menu**, with large tiles for save, load, rewind, fast forward, screenshots, controllers, settings and quit, which
  work the same by finger, keyboard, remote or controller. Rewind can be turned on from the menu.
- **A loading screen that says what's happening**, and error screens that say what to do about it.
- **Touch controls redrawn for each console**, with one tap to hide them, and they step aside when a controller is connected.
  The editor can resize them all at once.
- **Couch mode**: the games on their own, full screen and large, with an on-screen keyboard for searching.
- **Button prompts** that match the controller in your hands: letters, shapes or a keyboard's keys.
- **Settings, Consoles & cores** now starts with the consoles you have games for, whether each is ready, and the one thing to do
  if it isn't. There's a button to install every recommended core at once. Everything else is under Advanced.
- Game PCs and gaming PC libraries match the rest, and a gaming PC's library is no longer limited to 500 games.
- **Controllers and My game settings look like the rest of the app**, on every width: tabs, chips and cards from the app's own set,
  button prompts, and larger targets on a phone or from across the room. Choosing a console is a row of chips rather than a drop-down
  list, which a remote can use.

### Every format

- **Every format, everywhere.** One list of file types now drives scanning, playback, serving, the file browser and the
  docs. It covers over 200 extensions: every common video container, codec and raw stream, FLAC to DSD to tracker and game
  music, MIDI through a synthesiser of the server's own, RAW from every major camera, Kindle, FictionBook, Word, Rich Text and
  Markdown in the reader, and RAR, 7-Zip and TAR comics. See **Settings, About, Supported formats**.
- **A file's content decides.** A file with a wrong or missing extension is recognised from its first bytes; a program
  called `film.mkv` is left out and the log says why; a `.cbz` that's really a RAR still opens.
- **Nothing is converted that needn't be.** Browsers now get rewrapped streams, and streams with only the sound converted, so
  an H.264 MKV costs the server next to nothing. The browser says what it really decodes, so HEVC plays directly where it can.
  The new **ⓘ** in the player says how a file is playing, and why.
- **Subtitles beside a video** are found by themselves: SRT, ASS, SSA, WebVTT, MicroDVD, SubViewer, SBV, TTML, DFXP, SAMI,
  LRC, MKS, SCC and more as text, whatever encoding they're in, and VobSub and PGS drawn into the picture. Text no longer forces
  a conversion. ASS can still be drawn in, to keep its styling.
- **Films split across files** (`CD1`, `part2`) are one title. **Cue sheets** split any sound file into tracks, not only WAV
  and FLAC. **Playlists** in a music library (M3U, PLS, XSPF, ASX) become collections.
- **Motion photos** with their clip inside the picture play it. **SVG pictures** are shown, with anything active taken out first.
- Cover art at the front of a video no longer gets taken for the picture. Mono sound that FFmpeg's AAC encoder refused now
  converts. DVDs in `.img` files, which FFmpeg took for pictures, get their thumbnails and play.

### Library transcoding and Tdarr

- **Library transcoding.** Convert a library's files ahead of time, under **Settings, Library transcoding**. Three plain presets (play on any
  device, save space, keep the best quality), with every detail open to change: sound tracks and subtitles by language, commentary, audio description, a
  stereo track beside surround, lossless and object sound, forced and picture subtitles, HDR, Dolby Vision, 3D, files with several pictures, and more. A
  preview says what becomes of each track of a file, a dry run says what becomes of a whole library, and a 20-second test measures this machine. Each new file is checked before
  anything happens to the old one, which you can keep, replace or leave in use, and put back later. What's been watched and your edits stay. It's off until you've read how
  it affects streaming, and can hold still while people watch or outside chosen hours. Copy-protected files are refused. It shows in the activity panel, with pause, cancel and retry. See
  [the guide](docs/LIBRARY-TRANSCODING.md).
- **New files can convert by themselves.** Turn it on for a library and, after a scan finds new files, each is left until it stops changing, then converted within the same limits, showing in the activity panel. A file that fails isn't tried again until it changes.
- **HDR that doesn't mark its own frames** no longer stops live playback with "no path between colorspaces". It's made an ordinary picture like any other.
- **Connect your own Tdarr.** See its nodes and what they're working on in the activity panel, and hand it libraries, over its documented API. Tdarr is a separate program under its own
  licence, and isn't included.
- **The Transcoding page** is now **Live transcoding**, to tell it apart. Its controls have been checked, its text made plain, and a claim that a resolution limit leaves direct play alone,
  which wasn't true, put right.
- **Libraries can be read-only**: nothing the server does may change their files.

### A new look, the same everywhere

- **Design standards**: [the standards](docs/DESIGN.md) now covers every colour, size, part, pattern and rule, and a check in CI keeps the interface to it. Administrators can see every part at `/design`.
- **Shared parts** for buttons, fields, menus, dialogs, toasts, tooltips, cards and tables, which all work with a keyboard, a remote and a screen reader. Settings and the pages around it moved onto them, and "are you sure?" questions are now the app's own instead of the browser's.
- **Themes**: eight well-made themes in place of twenty colour variations, each shown as a small live piece of the app. If you were using one of the old ones, you've been moved to the closest. **Make a theme** builds a whole readable theme from a few choices, with no code. [The guide](docs/THEMES.md) is rewritten for someone who has never written CSS.
- **The top bar stays manageable**: what doesn't fit goes under **More**, and you can see the page you're on even when it's in there. Drag or use the keyboard to reorder, hide what you don't use, and group into Watch, Listen, Read and Play. The side menu folds to a rail of icons. Everyone can have their own arrangement, and the owner can set the default.
- **Phones** get a row of sections along the top and a floating bar at the bottom.
- **Remote and keyboard**: arrow keys reach everything, coming back to a row lands where you left it, and Back returns to the control you left. **Big screen mode** in Appearance, or `?tv=1`, keeps the larger text and stronger focus on for a TV.
- **Moving posters**: movie and show posters lean toward the pointer with a soft moving light, or settle in as a remote reaches them. Turn it off in Appearance; it also stays off on modest devices and when a device asks for less motion.
- **Profile names and usernames can differ**: you sign in with a unique username, and everyone else sees a profile name anyone can choose. Each person picks which one shows at the top right. Usernames now count as taken whatever their case, and can't contain invisible characters.
- **Posters are larger,** about a seventh of the window on a wide screen, and a library's name, sorts and Filters stay tidy at any width.
- **Across the room:** a page starts on its main action, the side menu and top bar grow with the type, a row's heading leads into its row, and going down a page no longer falls into the side menu.
- **On a phone:** every control is at least 44 pixels to the finger, words over artwork stay readable, and rows of people and buttons no longer squeeze a name to nothing.
- **Asking first is the app's own dialog everywhere,** including deleting a channel or recording and removing a tuner, so a remote can always answer. The dialog that asks for your password is the same one.
- An address that isn't a page now says so, with a way home. A library's folder keeps its leading slash on screen.
- **Module store:** a library such as WittyDisc says it comes with other modules, Modules and the store both say Install and show each module's own picture, and a change refused because another is running says so plainly.

### Activity and statistics

- **An activity button in the top bar.** A ring and a count show library scans and other background work as they happen, and it
  stays quiet when nothing is going on. Its panel lists each task library by library, with the file being worked on, the speed, the
  time left, and pause, resume, cancel and try again. A history keeps what finished, with errors that say what happened and what
  to do. It works from the keyboard and with a remote, and is a sheet on phones. Administrators can hide it for themselves, and
  the owner can turn it off or give others a read-only view with no file names and nobody else's details, in **Settings, Activity**.
- **One place for background work.** Scans, game details, logos, streaming listings, match suggestions, radio checks, module installs,
  server updates, the TV guide, channel scans, recordings, WittyDiagnoser and transcodes all report to it, live, with no polling.
  Modules can report too, and apps can follow it through the API: see [Background tasks](docs/TASKS.md).
- **Server statistics, and the WittyStats module.** A screen you arrange yourself: processor per core, memory, graphics, each disk,
  each network connection, the server itself, who is watching what and why it's converting, what's in your libraries, duplicates, scan times, the
  log over time and more. Add, move and resize widgets by drag or by keyboard, keep several layouts, or go back to stock. Any chart can
  be a table, and any widget opens into more detail with CSV and JSON export. The server only samples while someone is looking, and keeps a
  small history for charts. Apps get the same numbers: see [Server statistics](docs/STATS.md).
- **Apps:** a live channel can now be played by a player that can't set headers, which is every Apple TV: `GET /tv/{key}/tune?streamToken=1` adds an address with a stream token for that channel alone. `/capabilities` says the oldest version of each app it works with (`minClientVersions`), names what has landed since the last revision, and lists games and photos, which it had left out. The API guide says how compatibility is decided, and how live channels work.

### Backups, repair and logs

- **Backup and restore:** *Settings → Backup* and `wittymediaserver backup` make one ZIP of your database, settings, metadata, artwork, accounts, watch history, channels, game saves and module settings, with a tick for each, and a size estimate first. It runs in the background while the server carries on, and shows in the activity panel. Your media is never in it, and neither is any program.
- **Real encryption:** a password seals the whole backup with AES-256-GCM, with the key made by Argon2id, and brings your API keys and two-factor sign-in along. With no password, secrets are left out.
- **Scheduled backups:** every day or week, keeping the newest few.
- **Restore,** from Settings, the command line, or first-time setup, so a reset no longer means setting everything up again. An archive is treated as hostile: every file is checked first, and anything that tries to leave its folder, a link, a ZIP bomb, a program, a picture that isn't one or a tampered database is refused, saying why. It shows who could sign in and which folders it would use before you agree. What's there now moves to a safety copy, goes back by itself if anything fails, and can be put back later. Every sign-in ends, on purpose.
- **Metadata files:** *Settings → Repair → Metadata files* writes a plain text file for each film, show, episode, disc, home video, book and game, to fix by hand in any text editor. It shows what your edits would change, field by field, before anything does. Anything wrong is named by file and line, and one bad file doesn't hold up the rest. Changes lock themselves and can be undone in one step. A picture can be dropped beside a file. It works from the command line too, with the server stopped: `wittymediaserver metadata export|check|apply|undo`. See [The metadata folder](docs/METADATA-FOLDER.md).
- **Safer metadata files:** everything read from an NFO, `.metadata.json`, `.info.json`, `.wittycd.json`, or a book's or comic's own details is limited in size and cleaned to plain text: no HTML, scripts, hidden characters or file addresses. `DOCTYPE` and `ENTITY` declarations are refused, and links that lead out of a folder aren't followed. Problems name the file and the line.
- **Repair:** *Settings → Repair* and `wittymediaserver doctor` find and fix problems with metadata, the database, modules and the install, on every platform, even when the server won't start. Each finding says what it found, what the fix does, and whether it's safe. It only looks until you say so, and a safety copy is made before anything changes.
- **A damaged database can be recovered:** a new one is built from everything that can still be read, it says what couldn't be saved, and the damaged file is kept.
- **Moved a drive?** `wittymediaserver doctor remap` or *Settings → Repair* changes where the server looks, after checking the files are really there. Watch progress, matches and edits stay.
- **A forgotten password no longer means a reset.** Whoever manages a profile can give it a new password or PIN under *Settings → Profiles*. An administrator who's locked out, with no second one to ask, runs `wittymediaserver reset-password <username>` on the machine with the server, which keeps everything else. It has no address on the network and isn't in *Settings → Repair*, so it can't be done from another device.
- **Sanitized logs:** *Settings → WittyLog* has **Download logs as ZIP**, with **Sanitize for sharing** right beside it, on by default. IP addresses, computer and web names, network card addresses, account names, emails, file paths, folders, library names and titles become placeholders such as `[path-3]`, the same number all through the file, so a problem can still be followed. It shows the files, how much is replaced, and lines before and after, first. Versions, codecs, status codes, timings, routes and errors stay.
- **`wittymediaserver logs zip` and `wittymediaserver logs sanitize`:** the same with no server running, even with a broken database.
- **Getting to the logs:** every WittyLog tab, a page that fails to load, a crash notice and the page shown when the app itself hits an error now link to the download.

### Security

- **Live TV:** FFmpeg no longer reads an internet stream itself. It reads through a small gate on this machine, so an encryption key that appears in a playing stream is refused within a second, before FFmpeg sees it, and a playlist can't lead the server to your home network. A stream's address and login are no longer on FFmpeg's command line.
- **Fixed, serious:** a web page could claim a fresh server from the browser of anyone at home, or read the list of accounts and sign in as a password-free profile, by sending a made-up header. A page elsewhere never counts as being at home now.
- **Fixed, serious:** a 100-byte picture from any adult's upload could stop the server, and stop it again at every scan.
- **Security:** setup from anywhere but the server's own desktop asks for the setup code, so someone else on your network can't get there first. The code is on the console and in `setup-code.txt` in the data folder; `setupFromHome` goes back to not asking at home.
- **Security:** a file in a library that is really FFmpeg's list format, a playlist, or text no longer opens: FFmpeg only reads library files as real media formats.
- **Security:** the Java for Blu-ray menus is set in the config file (`javaPath`, `WMS_JAVA`) and no longer in Settings. A location saved earlier is ignored.
- **Security:** a playlist from the internet can't send the server to your home network or to a file. Its guide has to be a web address, and its channels web streams. RTSP, RTMP, SRT, UDP and DASH channels in one stop working; add them as single streams.
- **Security:** network shares and device paths can't be chosen from another device, unless `allowNetworkPaths` is set. Libraries already on a share keep working.
- **Security:** a link in a library folder can't hand over files from elsewhere on the machine. Everything that sends a library file now opens it in a way that can't leave the library.
- **Security:** only administrators see file locations and the web addresses of radio stations and podcast episodes, everywhere. Tuner and recording errors no longer show a stream's address or login.
- **Security:** someone without an account can no longer fill the server's memory with unfinished requests: every request sent without signing in is limited to 16 KB and 15 seconds. Ordinary API requests are limited to 1 MB, down from 4.
- **Security:** limits on open connections (2048 in all, 128 from one address, `maxConnections` to change it), with room kept for your home network. A client that stops reading is let go after 2 minutes, or 15 for a file being played.
- **Security:** a game session takes only so many connections, so an account allowed to play can't run the machine out.
- **Security:** helpers can't open a file to other accounts through its access list, and can't reach the kernel's more exposed corners.
- **Sign-in:** a flood of made-up names can't wipe the sign-in limits, one address can't lock a name for everyone else, and counts last until six hours of quiet. Your own password and two-factor code, when asked again, count as they start, so a burst from a stolen session can't get through.
- **Accounts:** names that differ only in case are now taken. Confirming two-factor again changes nothing. Comments, collections and albums have a generous limit per account.
- **Password-free profiles:** their sign-ins now only work at home, those made earlier included.
- **Reverse proxies:** an address a trusted proxy sends that can't be read counts as the internet, never as this machine. Ports and brackets are understood.
- **Pairing:** strangers can't use up the places for pairing or stop a code working at home, and a pending code ends with the sign-in that made it.
- **Administrators:** adding or removing one, or changing another's password, asks for your password and code.
- **Custom game cores:** they now also need `WMS_GAMING_CUSTOM_CORES=1` on the machine. If you use them, set this after updating.
- **Modules:** using a fork, going back to an older version or rolling back asks for your password and code, and is written down. `WMS_NO_MODULE_FORKS=1` keeps forks off.
- **Share links** are removed with what they share. A link to an album stops working when its owner makes the album private, only its owner can link it, and a shared page no longer shows who shared it.
- **Recordings:** each person sees and manages their own, an administrator all of them. Channels that are turned off can't be recorded, one person can have 50 waiting and 20 series, and a recording stops when under 2 GB is left on its disk.
- **Uploads:** each person has a total, 100 GB by default, in Settings, Sharing & photos, and uploads stop when under 2 GB is left on the disk. Downloaded episodes stop with 512 MB left.
- **Games:** a Guest profile can't upload anything, and only adults can add patches.
- **Limits:** a limited account can no longer use a stream or disc session of something it may not see, and show pages, next episodes, album covers and the year in review keep to what it may see. Opening a fifth disc closes your own oldest rather than someone else's.
- **Updates:** a server version can be withdrawn by a signed list, and a server running one says so in Settings. Someone on a full release isn't moved to a test version.
- **Logs:** more kinds of key are hidden, a podcast's address stays out, and apps' reports have a daily budget so nobody can push older lines out.
- **Fixed:** a slow guide host could stop the server saving anything for up to 10 minutes. A huge or unusual file beside the media (an NFO, a metadata file, a pipe) could stop library scans or run the server out of memory: NFO files must now be plain files of at most 1 MB, and JSON metadata files at most 256 KB. A crafted book could hold a processor for days, or take gigabytes of memory to open. A rating or length of "Inf" in a file emptied every list holding that item. A title with `=` or `\` in its file name couldn't have subtitles burned in. A programme called CON or similar failed to record on Windows. With `-listen` set to one address, the local discovery port also answered on the machine's other networks.
- **Containers and services:** the compose file and Kubernetes deployment run with a read-only root, no capabilities and nothing to gain, and the systemd unit is sandboxed further. A new data folder on Windows is private to the server's account.
- **Bundled FFmpeg:** by exact file and hash.
- **Fixed:** a crafted lyrics file could run the server out of memory. Lyrics, booklets and artist pictures beside a song are read the same safe way as other library files, and an artist picture must be a picture.
- **Limits:** liked songs, logo credits and a title's extras keep to what an account may see, and logo and listing totals are for administrators.
- **Lyrics:** your own lyrics server stays the only place that connection goes: redirects stay on its host. A logo's preview waits until logo downloads are agreed to. Guide searches take turns. Bumper uploads leave room on the disk.
- **Backups:** downloading a backup, deleting one, keeping fewer of them, and starting to replace a library's originals each ask for your password, so a stolen session can't take the way back. A backup with no password can't bring keys, this server's identity or a share on another machine when restored, and libraries that convert by themselves come back off. Backups can't turn on custom cores. Uploads and checks leave room on the disk.
- **Removing a recording** only ever removes a file in the recordings folder.
- **Conversions:** a split film's parts, and files being converted, are held to the same list of formats as anything else played from a library. Tdarr's key goes only to the address it was saved for, and changing the address asks for it again. Repair won't look at a share on another machine unless you allow those.
- **Books and lyrics:** timed lyrics can't use up the processor or the memory, and book pages draw two at a time. Files inside an EPUB are never sent as scripts.
- **Themes:** can no longer load anything from other sites. A stylesheet that names an outside address, even in a comment, is refused, and one already installed stops being served. Put images and fonts in the theme's ZIP. A theme's files opened on their own are sandboxed.
- **Web:** the redirect to HTTPS only ever keeps the path and query. Files sent to a signed-in account are marked private for caches in front of the server. HTTPS stays on (HSTS) behind a trusted proxy that says the connection is encrypted. Links from metadata, stations and modules only ever go to web addresses.
- **FFmpeg:** which one a server runs is shown only to administrators.
- **Docs:** [HTTP routes](docs/SECURITY-ROUTES.md) lists every route, who may call it and what it validates, including every route that came with this release.
- **Libraries:** everything updated to its newest stable version, including Vite 8, TypeScript 7 and pdf.js 6. The same older browsers and TVs are still reached.

### Fixed

- **Widescreen NTSC discs play.** Their menus and films came out 853 pixels wide, which the video encoder refuses, so a real 16:9 DVD sat on a spinner.
- **Restoring a backup during first-time setup** from another device on your home network skipped the setup code, and a backup can bring accounts with it. It now takes the same code as making the first account, unless you've allowed setup from home.
- **A request hung up on at the right moment, or an accounts table that couldn't be read,** could make a server that's set up look like a new one to the backup routes. Only a database that answers and has no accounts counts as a new server now.
- **A sign-in under way** could finish after a password change and stay signed in. It now fails if the password isn't still the one it checked.
- `wittymediaserver reset-2fa` could make a new, empty database in a mistyped folder. `wittymediaserver doctor` could leave folders behind that a server running as someone else couldn't use. Neither makes anything now until it's sure.
- Asking for a password on the command line no longer shows what's typed if the terminal can't hide it, or leaves the terminal hiding everything after Ctrl-C.
- A password shorter than the rule could pass if it was made of emoji: its length was being counted in bytes.
- A Vertical videos library now has the **Upload** button its settings promised, and Space and K work when the video has the focus.
- **This library is read-only** now stops uploads and kept podcast episodes too, as it said it did.
- **Who else can see statistics** is now a choice under *Settings → Activity*. It could only be set through the API, though the page said Settings.
- **Maximum resolution** has **2160p (4K)**, which is the only way to send a 4K Blu-ray as 4K.
- A result from Musixmatch under **Other versions** can be chosen. It used to answer that the source wasn't turned on.
- Radio and anime libraries can be saved with no folder, as the server always allowed.
- **Recordings** is reachable from the guide on a phone.
- With WittyCD away, a disc says the module is missing and offers it, instead of saying the disc may be damaged.
- **Low-power mode for discs** says what it does: it was always for Blu-rays as well as DVDs.
- The player's key list says what each key does on a disc, and lists **I**. A PDF with a password says so in plain words.
- Uninstalling on Linux lists and removes what `sudo systemctl edit` wrote, and folders you moved with `XDG_DATA_HOME` and `XDG_CONFIG_HOME`.
- A copy-protected EPUB opened to unreadable chapters. It's now found and refused with a plain message, and nothing tries to decrypt it. An EPUB whose embedded fonts are merely scrambled opens as usual, and a locked copy gives way to another copy of the same book.
- A quick press on a controller could be lost in the menus, in a game's menu as much as anywhere, if the browser happened to hold back
  its drawing for a moment. Controllers are now read on a timer of their own, which costs less, since no frames are asked for just to
  read them. Buttons still held as a game's menu opens are no longer taken for presses in that menu.
- A game's screenshots never showed on a server reached over plain http, or in an app that signs in with a token.
- The console logo for the NES could be its Japanese counterpart's. A logo in English, or marked as preferred, now comes first.
- On a game's page, the first key pressed could move the focus to the Play button rather than doing what it was pressed for.
- In Settings, scrolling with the pointer over the menu moved the page beside it. The menu now scrolls by itself.
- With internet radio or music playing, the account menu could open behind the audio bar, and the mini player could cover dialogs. Everything over the page now has one stacking order.

## 0.5.2-alpha

0.5.0-alpha was never published as a release, so this is the first release with everything from it as
well (see its section below). This one adds the fixes from a full code and design audit, *Settings → Reset*,
and a remote access guide written around security.

- **Fixed:** on Linux, an installed module could fail to start on a busy machine and be counted against its version: its
  address space limit was too close to what Go sets aside when it starts. Real memory use stays limited as before.
- **Server 0.5.2-alpha:** The code and design audits: security and reliability fixes across the server, games, discs, modules, apps and the web UI, and a remote access guide written as a security guide.

- **Modules:** a withdrawn version can't be missed: the list is read on every check, not only when the
  list of releases changes. A file uploaded again is noticed by its upload time.
- **Fixed:** a normal install and the Mac app left out the game runner, so games couldn't start.
- **Security:** the helper sandbox refuses x32 system calls and io_uring, which got around its limits on
  sockets. Signing checks a release's file names exactly, so another version can't pass as this one, and
  more kinds of password and key are hidden in logs.
- **Fixed:** a server stopped by a power cut in a container now reports it, even with the same process
  number each time. A restart now brings a container back on any container runtime.
- **Containers:** `:latest` moves only for full releases, and `:alpha` is the newest alpha.
  `docker-compose.yml` follows `:alpha`.
- **Scripts:** the cutover stops if `moduleKey` isn't the key given, or if something it removes wouldn't be
  available afterwards, such as WittyCouch Host's source. `mirror.sh` refuses to push workflows naming an
  unpublished tool version. ScreenScraper's developer id is described as what it is: not built in today.
- **Privacy:** collections, recent games and CD pages no longer show non-admins where files are on the server, and an HLS
  radio station's address no longer reaches listeners or the logs.
- **Limits:** each person's game saves and patches have a 10 GB total for imports, and imports really can be as large as they say.
  Radio is limited to 4 streams a person and 32 a server. Pictures from game PCs can't pile up, patched games are prepared one at a
  time, and a core is only asked what it offers one at a time, after its file is checked. Game PC stream limits now hold when
  several requests arrive together.
- **Accounts:** deleting one removes its saves, patches, images and game PC identity, and ends its games and streams, so a new
  account can't inherit them. Whoever started a game on a shared PC stops counting as its owner once it has ended.
- **Audit of game streaming, fixed:**
  - A playlist in an archive that named itself crashed the server. Lists can't name lists now.
  - The Linux sandbox had ways round it: x32 call numbers and io_uring reached the network and more, and a core
    could empty or change the mode of any file the server's account could write.
  - Stopping could hang for ever on a runner that said it was ready twice, on one that left a child behind, or
    on one that had stopped reading. Stopping a game still starting could take the server's slot with it.
  - A game still loading was stopped after a minute for having nobody watching, and that counted as a crash.
  - A resume state the core couldn't load was overwritten when you left. It's kept as the previous save now.
  - Starting another game while one loaded could bring the first back on another core. A core trying after
    another now gets its own graphics card access and memory limits, and its option list is kept under its name.
  - An encoder that died during a game froze the picture. Another starts now, and one that keeps dying is left out.
  - Holding rewind at the start of what's kept ended the game without saving.
  - Refresh took a game's lock off, and a rescan could replace a title typed by hand. Games on a gaming PC were
    looked up by the PC's number for them, rather than by name.
  - An IPS patch writing the same place over and over could hold the server for minutes, and a file of unknown
    size could fill the disk past what's left free. TheGamesDB's names failed to load if a count came with them.

- **WittyCouch:** a game's name from a PC can no longer break out of the quotes in the Moonlight command people copy
  and paste, in PowerShell or a POSIX shell, and a name with an apostrophe now reaches Moonlight whole. The host
  program's version check gets nothing of the server's and runs in its sandbox, a program is only looked for in `.build`
  by development builds, and a viewer arriving just as a stream ends can't leave a connection behind.
- **WittyMediaPlayer:** a crashed disc helper can't take the window with it, and dialogs closed while waiting on it are
  safe. Ripped tracks after the first start at zero. A long file whose video ends early no longer reads all its sound
  into memory. Closing with a drive stuck on a bad sector is safe and no longer waits on it, and a disc image never
  overwrites a file that appeared during the copy.
- **Fixed, from the audit of the web app:** leaving a Game PC stream while it starts now ends it, and opening its menu no
  longer leaves keys held down on the PC. The visualizer's flashing notice is each person's own. Filters in a games library
  stay put during a scan or lookup. V no longer opens the visualizer over a game. A disc, and music after an audiobook, play
  at the right speed. Stations using HLS resume first time. Setting every keyboard button at once makes one profile. A
  refused cheat isn't shown as added, and one Esc no longer loses an edited settings file. Games no longer put a sign-in in
  the WebSocket address over HTTPS.
- **Design audit:** a page that can't load now says so, with Try again, rather than looking empty. On narrower screens,
  Settings is a menu of its own with each item explained, and every page has a way back to it. The phone's tab bar says
  where each button goes. Pages carry one legal note, at their foot. *Gaming* is now *Consoles & cores*, *Games* is
  *My game settings*, and the disc options moved from Transcoding to *Playback & discs*. There's an **Automatic** theme
  that follows the device, the crash notice can be dismissed, and small controls are easier to tap.
### Discs, audio and TV: what the audit found

- **Fixed:** a panic during a Blu-ray title action could take the whole server down, and a button's pause or resume never reached the player.
- **Encrypted media stays refused:** a scrambled DVD title asked for directly and any action on an encrypted Blu-ray's refusal screen now get the refusal. IPTV checks every HLS variant, and only calls a stream clear when all of them were read.
- **Encryption that starts later:** an IPTV HLS stream's playlists are read again while it plays or records. A key that appears stops the stream, marks the channel as encrypted and shows the usual refusal; a recording keeps what was clear and stops for the same reason, and a network failure ends nothing.
- **One wording:** encrypted discs are refused in the same words everywhere a viewer sees them.
- **Crafted files:** menu, subtitle and picture sizes are limited on every path, a helper's answers are limited before decoding, a station can't make the server build a huge playlist, and a CD sheet can't leave its folder through a linked folder.
- **Older helpers:** a WittyDVD helper from before chapter runs keeps the disc instead of being blamed, and a cut-short disc image no longer counts against an honest helper.
- **Fixed:** a stopped stream's clean-up could delete a new stream's files, AIFF files are now checked to be CD audio, and a playlist from elsewhere can't reach this machine by a name or a redirect.

- **Reset this server:** *Settings → Reset* puts a server back as it was first installed, after warnings, your
  password and typing RESET. It keeps a copy you can bring back from the same page, unless you choose to delete
  everything. Media files are never touched. `wms reset` does the same when you can't sign in.
- **Server 0.5.1-alpha:** Everything from this round's work together: games on every console, modules with repositories of their own, WittyCD, WittyCouch, WittyRigs, the visualizer, radio search, WittyLog, WittyDiagnoser and the Legal page.

### Internet radio

- **Search a directory of stations**: by name, genre, country or language, with logos and details, and add with one
  click. Stations come from [Radio Browser](https://www.radio-browser.info/), a free community database. Typing an
  address or importing a playlist still works.
- **Pages to match**: station cards with logos, browsing by genre and country, favourites and recently played, and a page
  for each station with its details and website. Stations without a logo get art made from their name.
- **What's on now**: the song, from the stream's own metadata, in the player and on lock screen and headphone controls.
- **HLS stations** now play, and `.pls` and `.m3u` addresses are unwrapped when a station plays. Old servers that answer
  `ICY 200 OK` work.
- **Stations that go quiet are noticed** and marked off the air, from playing them, from the directory, and from a check
  you can run. Checking in the background is a setting, off unless you turn it on, because it contacts stations when nobody
  is listening.
- **Pausing a station hangs up**, so the server isn't relaying it for nobody. A stream that drops reconnects by itself,
  and stations have a sleep timer.
- For apps: `/items/{id}/playback` plays stations, and new routes under `/radio` (see
  [CLIENT-API.md](docs/CLIENT-API.md#internet-radio)).
- **Fixed:** listeners who weren't administrators were sent each station's address, which can hold a private key.
### WittyPlay: make a game yours

Everything here is per person, can be set for all games, a console or one game, and is kept on the server, so it
follows you. See [GAMING.md](docs/GAMING.md).

- **The picture, drawn on your device:** scanlines, CRT curve, phosphor pattern, glow, dark corners, an LCD grid,
  frame blend, sharp, pixel or smooth scaling, whole-number scale, shape (as the game says, 4:3, 16:9, square
  pixels, fill, custom), overscan crop, rotation, and colour, brightness, contrast and gamma. A colour or your own
  image around the picture, with presets to start from and a live preview. Effects cost the server nothing and add
  almost no delay. With no effect on, nothing at all sits between the video and the screen. Without WebGL, CSS
  does what it can. The one effect that flickers is off by default, says so, and stays off for anyone whose device
  asks for reduced motion.
- **On-screen numbers:** frames shown and frames run, network delay, encode time, bitrate, drops, resolution, core
  and encoder, in the corner you choose. Off by default.
- **Speed:** frame skip (automatic or fixed), fast-forward (hold or toggle), slow motion, pause and frame advance,
  rewind, run-ahead, and pausing when the tab is hidden. Fast-forward sends no more pictures than normal, so the
  encoder doesn't pay for it. An administrator sets the fastest speed and rewind's memory, and rewind and
  run-ahead back off or turn themselves off, saying so, on a machine that can't spare the time.
- **Sound:** volume, mute and a buffer size against crackling.
- **States:** 99 slots with pictures and dates, quick save and load, undo a load, automatic save on exit, and a
  choice of resuming always, never or on offer. Starting over now keeps the old automatic save. States and battery
  saves can be downloaded and imported, with what comes in checked.
- **Screenshots and short clips**, saved to your device.
- **Cheats**, through the core's cheat interface, typed in or from your own file. **IPS and BPS patches** of your
  own, applied to a copy when the game starts. Nothing is bundled.
- **Core options:** every option a core really has, with its own names and descriptions, in its categories, in the menu and on the
  settings page, changing the running game. Options a core hides because they don't apply stay out of the way.
- **Custom settings in JSON:** edit, import, export and share a settings file, to set anything a core offers, and
  to define your own presets and controls: a toggle, slider or choice with your own label. Mistakes are shown at
  their line, with the list of what the core accepts beside them. Anything unknown is listed as ignored. A file
  can't run anything, name files or reach the network, and imports are limited in size, depth and count.
- **Safe mode:** start with defaults, from the game's page or the error when a game won't start, so that no setting
  can lock you out of a game.
- **Shortcuts:** from the keyboard, from a controller by holding Select and pressing another button, and from
  on-screen buttons on a phone. All can be changed. The game menu holds everything above, and works with a
  controller, a TV remote and touch.
- **The game's page:** favourites, your own notes, play count, last played, and a resume banner with a picture.
  Administrators can set what everyone starts with.

### More reliable

- **Games stay playable on a busy Windows server.** The game runner used to run at below-normal priority, and Windows gives that next to
  nothing while other programs are busy: a game could fail with "took too long to load", or crawl at one frame a second. It now runs at
  normal priority there, and shares the machine fairly with a transcode.
- **Save pictures and your own images load in apps that can't send a sign-in cookie.**
- **On Linux, the game runner's limits hold on all of its threads.** Writing outside the save folder could get past them from a thread
  other than the one that set them. A system that can't cover every thread now says so in the log.

### Lower delay

- **Games on the software encoder lost about a quarter of a second of delay** on machines with many cores: it was
  holding back a frame for each of its threads. The new encode-time number showed it.

### For client developers

- API 1.4: game settings, cheats, patches, images, saved-file transfer and session numbers, listed in
  [GAMING-API.md](docs/GAMING-API.md). Nothing about them lives only in the browser.
### Add your own game cores

- **Custom cores for WittyPlay.** An administrator can add a libretro core by uploading it, from a web address, or from the cores folder,
  and use it for a console, for one game, or as a console's default, with other cores still available. See
  [Adding your own core](docs/GAMING.md#adding-your-own-core).
- **Tested before anyone can use it.** Each file first loads in the same sandbox a game runs in, and what the core reports is shown: its name,
  version, file types, BIOS, graphics card and whether it's built for this server. A crash or a hang only stops the test.
- **Safe by default.** Off until an administrator turns it on, with the password each time. The SHA-256 is recorded, and a file that
  changes won't run until someone looks at it. Web addresses are https and public only. Everything is in a history on the page.
- **Custom consoles,** by form or JSON, for a core for a system our list doesn't have. They appear when adding a library.
- **Timing calls for cores:** the game runner now answers the libretro performance interface, which some cores refuse to start without.
- **Going back:** earlier versions of a custom core are kept, and replacing or removing one never touches saves.
- **Which core works best:** a game's page shows administrators how each core has really gone on it.
- **Honest licensing:** a custom core shows its licence if known, or "Unknown license", with non-commercial ones labelled. They're
  marked third-party and unverified, and this project never offers them.
### WittyCD: audio CD images

- **CD images play in a CD player,** a window in the spirit of the desktop players of the early 2000s, with the disc going in as DVDs do, a lit display, a list of
  tracks, and room on its stage for WittyVisualizer: `.cue` with `.bin`, `.wav` or a single `.flac`, `.toc`, `.ccd`, `.nrg`, `.chd`, and a bare
  `.iso` or `.img` that is really audio. In a Music library a disc is an album with its tracks; in a Discs library it sits on the shelf.
- **Gapless by design:** the whole disc is sent as one stream, as lossless FLAC or WAV, with AAC for slow connections. Repeats,
  shuffle, your own program, index points, hidden tracks, pre-emphasis correction, and your place on the disc for each person.
- **Identified by table of contents** through MusicBrainz and the Cover Art Archive, sending nothing else, with a dialog when
  several albums match. It can be turned off in Settings, Metadata agents.
- **Native apps** get it through `GET /cd/{id}`, `GET /cd/{id}/audio` and the ordinary playback door: see *Audio CDs* in
  `docs/CLIENT-API.md`.
- **Tools:** `wms cd info`, `wms cd check` and a standalone `wittycd` command. The module's reader is a public library: track map, samples, disc ID and the lookup (`wittycd/lookup`), for WittyMediaPlayer and anyone else.
### WittyVisualizer

- **Light shows that follow your music,** in the audio player and in WittyMediaPlayer, from one set of shader files:
  spectrum bars, scopes, plasma, a tunnel, a starfield, feedback, a kaleidoscope, particles, fire, a wireframe landscape, a
  fractal and more. Seventeen effects written for this project, with beat-reactive colours, smooth transitions, random order,
  favourites and an automatic change of effect.
- **Press V or the bars button,** on the whole screen, in place of the artwork in the full player, or small in the bar. Keyboard,
  remote and controller all work. Choices are saved per person on a server.
- **Safe by design:** off until you turn it on, a notice before the first use, a calm mode that's the default when the system
  asks for reduced motion, and a flash guard no effect can get around. It's in the last step of drawing. A black and white
  strobe comes out as a dim steady glow.
- **Leaves playback alone:** it listens to a copy of the sound where the browser allows, and on the desktop reads a lock-free
  copy. It runs only on your device, loads nothing until opened, adapts its resolution, and stops fully when hidden or off.
- **You can write your own,** as a small text file, in the web app. It's checked as untrusted and tried in a throwaway graphics context first.

### WittyMediaPlayer

- **Plays and copies audio CDs**, from a drive or an image, on a CD screen with a tracklist, a big now-playing area and a
  visualizer. Copies go to FLAC, ALAC, WAV, MP3, AAC, Opus or Ogg Vorbis, with naming templates, tags and cover art, and
  careful reads that retry, compare two passes, correct for the drive's offset and report on every track. It can also make
  a `.cue` and `.bin` image of a disc. Names and covers come from MusicBrainz only when you press the button, which sends
  nothing but the disc's track layout. Discs that won't read normally get a plain message. The visuals are off until you
  turn them on, tell you about flashing light first, and go through a flash limiter.
- **A new desktop app**, under `apps/wittymediaplayer`, that needs no server. It's a first release for Windows amd64,
  as a portable folder, built with Qt 6 and FFmpeg's libraries.
- **Plays ordinary video and audio files**, with audio and subtitle track choice, seeking, volume, full screen, keyboard
  shortcuts, drag and drop, and subtitle files found beside a video.
- **Plays DVDs and Blu-rays with their real menus,** by arrow keys, Enter and mouse, from images, folders and directly
  from a disc drive. It uses WittyDVD and WittyBluray with the same rules as the server's player, without transcoding.
- **Makes `.iso` and `.img` images of discs** for a server's library. The copy is checked by opening it with the same
  engines the server uses, and it never overwrites anything.
- **Can play through the VLC libraries,** by VideoLAN and the VLC contributors, chosen in Settings and loaded from a VLC
  already on the computer. They aren't included. Disc menus still come from WittyDVD and WittyBluray.
- **WittyDVD and WittyBluray update on their own,** without a new player, under the same rules as a server's modules: a built-in copy
  that always works, signed releases only, version ranges, and going back by itself if a version keeps failing. Looking for updates is
  the only time the player uses the internet, and only when asked.
- **Refuses copy-protected discs,** for playing and for copying, in plain words. It carries no decryption library, no key
  database and nothing that could load one, VLC's disc modules aren't used, and it never uses the network. See
  its design note.
### WittyLog: logging that captures problems across everything

- **Every area has its own level**, changed live with no restart: playback, transcoding, discs, games, Live TV,
  library, modules, updates, remote access, sign-ins, app errors, web requests and storage.
- **Every module has its own controls too.** A level of its own and advanced options, such as a helper's every
  call or a disc's navigation. A module that is installed later is noticed and listed by itself. All of it is in
  *Settings → WittyLog*, and a module can list options of its own in its manifest.
- **Everything about one playback is tied together.** One session links the request that started it, FFmpeg's
  output, a disc's or game's steps, and what the player reported on your device. One press shows it all.
- **A viewer in Settings:** live tail, filters by level, area, module, session and text, and common failures
  explained in plain words with a suggested fix. It works on a phone and with a TV remote.
- **Catch a problem:** one button records everything for a while, then goes back to your usual settings by itself.
- **Crash reports.** A fatal error, a caught panic, or a run that ended without shutting down (a power cut, say)
  leaves a report that survives, and the next start points it out. Each start also logs a summary: version, modules,
  system, graphics card and encoders, disk space and settings that matter.
- **FFmpeg, game runners and module helpers** each leave how they ended, in words, with what they printed, bounded.
- **Failures that used to vanish are recorded:** database errors, failed requests, scans, recordings, installs,
  updates, certificates, port mapping, sign-in lock-outs and background tasks that crash.
- **The apps report too.** The web app sends uncaught errors, failed requests and player and game errors to your
  server. The desktop, Android and Apple apps keep a small log of their own and report crashes to your server.
- **One-click support bundle:** recent logs, crash reports and a system summary as a zip, with a preview and a
  switch to hide titles and file paths. It's downloaded by you, and nothing is uploaded anywhere.
- **It can't get in the way.** Logging never makes anything wait: when a disk is slow, full or gone, messages are
  dropped with a count and the server carries on. Files are limited by size and age. A quiet line costs about 40 ns
  and a written one about 3 µs.
- **Secrets are removed centrally,** tested with secrets planted every way we could think of. Text from outside can't
  forge a log line. The setup code is now only printed on the console, and not kept in the log files.
- Failed requests are now recorded by default. So are app errors, which you can turn off.
- [How every part logs](docs/LOGGING.md), for anyone adding code.

### WittyDiagnoser: check discs and drives without a command line

- *Settings → WittyDiagnoser* checks **a disc**: whether it's encrypted (detected and explained, never bypassed),
  its structure, titles and menus, every menu button pressed with dead ends reported, Blu-ray and Java menu details,
  and damaged or unreadable sectors. The report it saves has nothing copyrighted in it.
- It checks **storage**: free space, permissions, unreadable and missing files, read speed and whether that keeps up
  with a stream, network-drive and file-system quirks, and the drive's own health where the system tells without
  administrator rights. Nothing is changed. The only thing written is a small temporary file, never in a media folder.
- Long checks run in the background, one at a time, with progress and cancel, and give way to anyone watching.
  [What it checks](docs/DIAGNOSER.md).
### Legal notices

- **Short notices across the app** say that web results and third-party content aren't created by,
  associated with, endorsed by or checked by the project, and that a person's own files and what they host are
  theirs. They come from one source, so every screen says the same thing, and apps get the words from
  `GET /api/legal/notices`. The connect screens of the WittyMediaClient apps show one too.
- **A Legal page** in Settings, and at `/legal` for anyone: terms of use, no warranty, no affiliation, who's
  responsible for what, trademarks, games and BIOS files, copy protection, flashing images, age ratings, and a
  privacy list of every outside service, what it receives and what controls it.
  *About & legal* is now *About* and *Legal*.
- **A server's owner can add their own notice** and contact details for the people using their server.
- **One tick in setup** confirms that your files and what you share are your responsibility. Servers set up
  earlier show a one-time bar. The answer stays on your server.
- **Corrected:** the README and setup said nothing leaves your home except titles. Update checks, other
  lookups and more do: the list is on the Legal page. Messages and docs about encrypted discs now just say
  they're refused. Share links say they show your profile name. TheTVDB, Wikipedia on game pages, the
  dictionary service and podcast search now have their credits.
- **Removed from the README:** older screenshots. Docs use made-up titles. Every module's README has a Legal
  section. None of this is legal advice.
- **Privacy:** live TV channel logos now load through the server, so the sites a playlist names never see a
  viewer's address. Only internet addresses are fetched, never devices on the home network. As with other
  artwork, SVG logos are not served, so a channel with one shows no logo. **WittyTuner 0.1.1** ignores a
  playlist logo that isn't a web address.
- **Fixed:** a Blu-ray playlist item that ends or starts part-way through its video could lose up to a second of
  picture at the join, show a little that should not be seen, or leave the sound short. Every item now plays
  exactly from its first frame to its last, with its sound, and an item that carries straight on from the last one
  is read as one recording. None of the discs tested here has such an item, and their main features play as before.
  This was checked with made-up discs built to have them.

## 0.5.0-alpha
### Smooth DVD playback

- **Fixed:** a DVD could freeze or skip for a moment around a chapter change, with nothing pressed, and the
  sound could slip with it. The disc's sections were read one by one and placed by their earliest sound, which
  lies up to a quarter of a second ahead of the picture and differs each time. Sections that follow each other on
  the disc are now read as one recording, and where a join is real its first picture lands exactly in place.
- **Fixed:** a smaller stutter every few minutes on DVD and Blu-ray, at the moment the server starts converting
  again after resting. Sound and picture now carry on from exactly where they left off.
- **Fixed:** skipping within a DVD or Blu-ray could hold the first picture for up to half a second. It now lands
  on the right frame.
- **Fixed:** picking a chapter on a DVD's page could start at your saved place instead of that chapter.
- **Fixed:** the same late landing on TV recordings and other .ts, .m2ts, .vob and .mpg files when skipping or
  when conversion starts again.
- **New for developers:** a measuring check compares a stream with the disc, frame by frame and sound by sound,
  at every chapter. See [DVD.md](docs/DVD.md#diagnosing-a-disc).
### Blu-ray Java menus tested on more than our own test disc

BD-J has now run open-source sample applications, on Java 8, 21 and 25. It has still not run a retail
disc: neither Blu-ray image on hand has Java menus.

- **Security:** a hostile test disc found that disc code could read and write any file and reach the network,
  through XML parsers, colour profiles and RMI. All are closed, and the test now runs every time. Windows share
  and device names are refused before anything touches them. No socket of the Java process can connect now,
  whoever asks.
- **Runaway discs:** past its limits on memory, threads or processor time, a disc's Java process is ended and the
  feature plays. Message floods and requests for playlists and titles are paced. A disc can no longer fill a drive
  through a sparse file.
- **Fixed:** arrow keys stopped reaching a disc's menu after the first press of OK. A disc's saved scores and
  bookmarks were lost whenever the server restarted. Discs that wait to hear a picture has loaded waited for ever.
  Animation drawn straight to the screen didn't update. A finished application's picture stayed on screen, and when
  an application quit the disc had nothing to do; it now returns to the disc's menu. Java stops 3 minutes after the
  viewer has gone, not 30, and a hard stop no longer leaves copies of discs' programs behind.
- **Added:** about 300 more platform classes from the published specifications, among them HAVi widgets and focus,
  Java TV services and timers, DSM-CC files, and `DVBClassLoader`. Several were in the wrong package, or could not
  be linked by a real disc at all.
### Licenses you can read

- **Settings, About** now lists everything in the server that someone else made: every library with its version, license and
  full license text, the separate programs, the game cores, and the online services and their terms. Before, it pointed to a file.
### Game details and ratings

- **Games now get covers, summaries, ratings and more**, in the background, with no account needed: the libretro
  database recognises your exact files by checksum without unpacking them, libretro's thumbnails add box art and
  screenshots, and Wikidata and Wikipedia add summaries.
- **More with a free key:** IGDB, ScreenScraper, RAWG and TheGamesDB, each in the setup wizard and in **Settings, Metadata
  agents**, with a link to get a key, what it costs and a test button. Choose which are on and which is believed first.
- **Age ratings count.** ESRB, PEGI, CERO and others reach Kids and Guest profiles, and a game above a profile's limit is
  hidden exactly as a film would be. Critic and player scores show who gave them.
- **Right matches, or none.** Checksums first, then disc codes, then the name and console. Each game shows how it was matched
  and how sure that is, and can be fixed with a search, locked, or looked up again.
- **The Games page** sorts by title, rating, year or date added, and filters by genre, decade, players, rating and console.
  A game's page looks like a film's, with a backdrop, scores, screenshots and credits.
- **Light on phones and TVs.** Lists use smaller copies of covers, made the first time they're asked for.
- **Find what's missing.** The Games page says how many games have no match, and shows them with one click, to fix.
- **Kind to free services.** Requests are batched and paced to each source's rules, nothing is asked twice, and a restart carries on
  where it stopped. Nothing is written next to your games unless saving next to your media is on.

### Games in archives

- **Nothing needs unpacking first.** Game libraries read `.7z`, `.zip`, `.rar`, `.tar`, gzip, bzip2, xz and Zstandard, and split
  `.7z.001` and `.part1.rar` sets, for every console. That includes disc games: an archive holding a `.cue` and its tracks, a `.gdi`, or several discs, unpacks everything the
  game needs and opens the right file.
- **Scans stay quick.** Only an archive's headers are read, once, until the file changes. About 2,000 archives take about a second.
- **Starting a game** shows how far unpacking has got. It's kept for next time in a space you set in Settings, Gaming (16 GB
  by default), and the longest unplayed goes first. Nothing is written beside your files, and saves carry on as they were.
- **Folders** named like `Super Nintendo (SNES)` are now recognised, and a `.cue` hides its tracks even when the case of the names
  differs.
- **Safe with untrusted files.** Archives are read in a separate, boxed-in process. Ones that try to climb out of their folder, hold
  links, unpack to absurd sizes or are password-protected are refused or skipped with a clear message.
### Games tested with real games

- **`wittyplay-check`** is a new tool that plays real games on the real sandboxed runner with no browser, and reports
  on each. It found everything below. [GAMING.md](docs/GAMING.md) explains it and gives the results.
- **Fixed, games that wouldn't start:** Mesen crashed on load, as the frontend set things up in the wrong order. PCSX ReARMed and Stella broke the connection by printing to it. bsnes crashed on Linux, as did PCSX ReARMed under
  the memory limit, and clownmdemu couldn't load there at all. Supafaust ran at 1.5 frames a second, pinned to two CPUs.
- **Fixed, resuming:** BlastEm started over without saying so, and SMS Plus refused its states. Leaving before the first
  picture no longer overwrites a good resume point with a fresh start.
- **Fixed, playing:** a very short tap of a button now reaches the game. The picture no longer goes wrong when a game
  changes its frame rate or asks to be rotated. Nestopia no longer blurs its picture.
- **Fixed, security:** on Linux the seccomp filter now covers every thread a core starts. It only covered one before.
- **Fixed, connecting:** the WebSocket fallback no longer fails for a device signed in by token, and state pictures now
  load there too.
- **New:** a game a core won't load tries the console's other cores. Crashes say so in plain words. Games on several discs
  can change disc in the player. Encrypted 3DS games are refused up front with a clear reason, and nothing tries to
  decrypt them. Satellaview `.bs` files go to Mesen-S and say if `BS-X.bin` is missing.
- **Changed:** the container image is now based on Debian rather than Alpine, because the runner couldn't start any core
  on Alpine. It is about 800 MB, up from about 150 MB.

### Games: controllers

- **Controllers just work:** common pads are recognised by model, including cheap USB ones and pads on Linux whose buttons a
  browser doesn't put in order. D-pads reported as axes, triggers reported as axes, and hats are all handled. Sticks have a proper
  round dead zone and can be calibrated, triggers reach games as how far they're held, and each console's controller maps
  sensibly, with the Nintendo 64's C buttons on the right stick and a DualShock plugged in for PlayStation where the emulator offers one.
- **Your own profiles:** make, name, copy, edit, delete, export and import mappings, for one controller, console or game. They're kept on
  the server, so they follow you between devices. Remapping is by pressing, conflicts are shown, a stick can press a button and a
  button can push a stick, and there's turbo and a reset.
- **A picture of the controller:** the controller screen, in the game menu and in your account menu, shows a drawing suited to the console, with each
  button labelled, clickable, and lighting up as you press it. Every mapping is also a plain list. All of it works from a remote or controller.
- **Your own background** behind the picture, with position, fit and dimming. Only you can see it.
- **An on-screen analog stick** for consoles with one, and a one-press swap of the face buttons for people who'd rather go by the letters on their pad than by position.
- **Several players:** a pad goes back to its own player when reconnected, and moving onto a taken player swaps the two.
- **Fixed:** unplugging a pad, or switching tabs, could leave buttons held. A new pad at the same place took over the old one's layout. The PlayStation's stick also pressed its D-pad. Pads that aren't
  in standard order couldn't open the menu. Rumble events went out every frame, and only ever ran one motor's strength on both.
- **Plain http:** browsers hide gamepads from such pages. The controller screen now says so, and what to do about it.
### Game PCs: play on any PC running Sunshine, in your browser

- **A Moonlight client in the page.** **Game PCs** lists your own PCs, yours or a friend's: find one on the network or type its address, pair it with a PIN, and its games
  are there. Press Play, and it streams right in the page with a controller, keyboard, mouse or touch. Nothing to install on the device. Your pairings are yours alone.
- **It's played for real:** a real Sunshine, Moonlight's real streaming core, a real browser. Real games on real gaming PCs are next.
- **WittyCouch** (Apache-2.0) is the client and relay. It uses **WittyCouch Host**, a separate **GPL-3.0** program built on Moonlight's own code, which is installed separately.
- **Who may use it:** adult profiles with no limits by default, and admins. Admins choose who, and whether it can reach the server's network or the internet. A PC can also be shared with everyone
  as a library, where Kids and Guest profiles see only the games they're given.
- **WittyRigs** is an advanced option, off by default, for hosting demanding games on the server's own hardware.
- **Handing off to the Moonlight app** stays as the fallback, and is what Android TV and Apple TV use.
- The design, licenses and what's really been tested: `docs/GAME-RIGS.md`.

### Interface audit

- **Fixed:** the TV guide went blank with no channels. The home banner could be an empty box when the newest
  titles had no art. The phone's bottom bar wrapped onto two rows. A folder typed without pressing Enter left
  Add greyed out in setup. A remote's Back button did nothing in a dialog. Home videos under 5 MB were skipped.
- **Games:** large libraries load a page at a time (they stopped at 2,000 before), with search and console filters.
  Files a scan can't use are now reported instead of quietly missing.
- **Wording:** movies, shows and ads throughout. Sign in a TV is clearer, and search asks for a word instead of
  listing everything.

### Modules become their own projects

- **A module store.** Settings, Modules is now grouped by what each module does, and shows its status, versions, whether it updates by itself or with the server, what it needs, its repository, and its recent activity and failures.
- **Choose what's on your server.** First-run setup asks before you make libraries, and what's installed decides which libraries can be made. Add library shows the rest greyed out, with a button to add what each needs, there and then.
- **Choose a version.** Every release is listed with its notes, and older ones can be installed, with a warning, and stay pinned until you go back to the latest. One that doesn't fit this server is shown and explained.
- **Automatic updates, module by module.** Each module that updates on its own has a switch to leave its updates to you, while still showing what's available.
- **Kinds of library shared by modules.** The store says when two modules bring the same kind, and a kind can be given a name of your own, which Add library then uses.
- **Withdrawn versions.** A module can withdraw a version with a signed list. One withdrawn for security reasons is refused, and stops being used even if pinned.
- **More can update apart from the server:** WittyDVD and WittyBluray run in a helper per open disc, WittyTuner's network sources and WittyPlay's game runner update too, along with the file browser and all four reader modules. [MODULES.md](docs/MODULES.md) says exactly what each can and can't do, and each module's built-in copy stays the default and the fallback.
- **Using someone's fork.** An admin can point a module at a fork, with a key they trust for that module alone. It runs under stricter limits and never updates by itself, and the server still refuses encrypted media whatever it says. WittyTuner can't be forked. Brand-new custom modules are marked as in development.
- **Stronger limits on helpers.** On Linux a helper can no longer change any file and has a memory limit, applied so that nothing in it can skip them.
- **Each module can release from its own repository**, with its own workflows, and the steps and script for moving over are in [PUBLISHING.md](docs/PUBLISHING.md). Nothing has been published yet.
- **Versions in one command:** `wittymodule bump` and `scripts/bump-server.sh`, with a check that a changed module has a new number.

### Modules update on their own

- Every module now has its own version and states the oldest and newest server it works with.
  **Settings, Modules** lists them with their status, and a version that doesn't fit is refused with a
  plain reason while the built-in copy carries on.
- **WittyPhotos** is the first that can update without a new server: signed like server updates, installed
  with no restart, and taken back out by itself if it keeps failing. Other modules follow. Looking for
  updates follows the existing update setting, and installing them automatically is off unless turned on.
  See [MODULES.md](docs/MODULES.md).

### New libraries

- **WittyPhotos**: a gallery with a timeline, albums, favourites, folders and a map. JPEG, PNG, GIF, WebP,
  BMP, TIFF, HEIC, AVIF, JPEG XL, camera RAW (shown by the preview the camera stored) and clips, with live
  photos and RAW+JPEG pairs grouped. Scanning reads only file headers; thumbnails are made when first looked
  at. Uploads from any device, slideshows, and a clearly marked placeholder for the local AI. The map needs
  nothing online; an online map is an opt-in setting. See [PHOTOS.md](docs/PHOTOS.md).
- **WittyShorts**: vertical videos, one at a time, with likes, comments, sharing, creators, custom metadata
  and a For You page worked out from what each profile did on this server, and nothing else. See
  [SHORTS.md](docs/SHORTS.md).
- **WittyChannels**: creator videos already on disk, with a home, subscriptions, channel pages, playlists and a
  watch page with comments and up next. Reads the sidecar files video archivers leave, including saved
  comments. See [CHANNELS.md](docs/CHANNELS.md).
- **Music videos and concerts**: by artist, with recordings of 20 minutes or more under Concerts and their
  chapters as a setlist.
- **Internet radio**: stations by stream address or M3U/PLS playlist, relayed by the server, which contacts a
  station only while someone is listening. See [COLLECTIONS.md](docs/COLLECTIONS.md).

### New everywhere

- **Collections and smart playlists** across libraries, with Watch later and Play all.
- **Links for people without an account**, for pictures, clips and albums: with an end date, showing only
  what they name, with EXIF and locations left out unless downloads are allowed. Only a fingerprint of a link
  is stored. Listed and ended in Settings, Sharing & photos.
- **Your year**: time, days, and top titles, shows, artists, creators and genres, from each profile's own record
  on the server. **Recommended for you** on the home page, from the same record.
- **Playback speed on every media type**: music, audiobooks, podcasts and vertical videos join video and discs,
  up to the server's limit. Each kind of listening keeps its own speed, and < and > step through them.
- **Chapters from video files** in the player, for every video library.
- The **WittyPhotos** engine (`modules/wittyphotos`): EXIF, picture sizes and RAW previews in pure Go, fuzz-tested.

Everything new has JSON routes, plays through standard HLS or direct files, and works with a D-pad, for the
coming TV apps.
### Security

A full security review and its fixes; the details are in `docs/SECURITY-REVIEW.md`. Things you may
notice:

- First-time setup from another network asks for a code from the server's log.
- New passwords for full accounts need 8 characters (Kids and Guest PINs stay at 4; passwords
  already set keep working).
- `maxTranscodes` is now enforced: beyond it, viewers are told the server is busy.
- Files that are links leading out of their library are no longer indexed or served.
- The expert FFmpeg fields accept only options that tune encoding.
- Accounts other than the administrator no longer see server folders or podcast feed addresses.
- An HLS playlist opened with a token in its address names its segments with a token for that stream
  alone, so the session's own token doesn't end up in playlists.
Everything found in a full audit of the code; the details are in the project's history.

### Security

- Nothing the API answers can run as a page on this site; a podcast host could have answered with
  a script. Podcast episodes are only passed on as sound.
- Saving metadata can't be made to copy another kind of file beside your media, or to fetch from
  your local network.
- Accounts with limits no longer see hidden shows' artwork, genres, networks or podcasts, and only
  administrators see where files are on the server.
- Sign-in slows down one address trying many accounts, and a flood of attempts can't take the
  whole processor.
- Releases are built with the newest Go patch release.

### Faster, on small machines above all

- The first page loads a third of the script it did; the player, readers and Settings come when
  opened, and scripts travel compressed.
- The home page and library pages ask far less of the database (home: 146 ms to 33 ms on a test
  library of 25000 items, with a thirtieth of the memory churn). Libraries load 120 items at a time.
- FFmpeg rests when it is well ahead of the viewer, *maxTranscodes* is really enforced, and the
  player says when it is done with a stream.

### Fixed

- A film paused for over 10 minutes hung when resumed.
- A library folder that is away no longer marks everything in it as missing.
- An interrupted database upgrade could stop the server from ever starting again.
- One DVD in 256 opened as "expired". Library pages flickered while scanning.
- Starting the server deleted the whole transcode folder, whatever else was in it.
### Getting ready for the TV apps

- **Client API**: `/api/v1`, `GET /api/capabilities`, and [a guide](docs/CLIENT-API.md) and
  [OpenAPI file](docs/openapi.json) covering every route. A test fails when a route is left out, or
  when what they say about sign-in isn't what the server does.
- **One way to play anything**: `POST /api/items/{id}/playback` takes what a device can play and
  chooses direct play, remux or transcode. Built-in profiles for Apple TV and Android TV; apps can
  add what their device reports. Remuxing keeps the picture untouched, in fMP4 for HEVC, for almost
  no work on the server.
- **Stream tokens**: short-lived, read-only addresses for one item's media, for players that can't
  send headers. They end with the sign-in they came from.
- **Apps can find the server on the home network** (mDNS, with an off switch), and check it is really
  your server with a key they remember, so a look-alike is noticed. Only its name, a random ID and
  its version are announced.
- **TV sign-in with a code**, either way round: the TV shows a code, and someone signed in approves it at
  *Sign in a TV*, after seeing which device is asking; or that page shows 6 digits to type on the device.
- **Subtitles for native players**: text tracks as WebVTT, by HLS rendition or as a separate file.
- **Themes as data**: `GET /api/themes/{id}/tokens.json` gives a theme's colours, lengths and fonts.
- The resume rule and how a disc starts now come from the server, for every client.

### Fixed

- **Text subtitles (SRT, ASS) that are burned in now show.** Choosing one converted the video but drew
  nothing.
- **TV remotes and controllers**: no more getting stuck in the search box, a drop-down list or the
  seek bar, and lists no longer change value as focus passes over them (OK opens them). OK brings up
  the player's buttons, and reaches Skip intro and Play when those are waiting. Disc menus hand over to
  the player's buttons at their edges. Episode cards and a disc's list of all titles can be reached.
  In books, OK brings up the toolbar and walking along it no longer turns the page.
### Remote access

Reach your server from outside your home ([REMOTE.md](docs/REMOTE.md)). Everything is off until you
turn it on in the new **Settings → Remote Access**, and nothing phones home.

- **A clear status:** whether the server can be reached, from where and how, based on what it has
  really seen.
- **Guided steps** for Tailscale, NetBird, forwarding a port, your own reverse proxy and a rented
  server. A hosted relay is shown greyed out as a possible future paid service; it doesn't exist.
- **A test with your own phone:** a QR code and a secret address; no outside service is involved.
- **HTTPS** without a restart, with Let's Encrypt or your own certificate (renewals are picked up by
  themselves), beside the home port.
- **Automatic port mapping** with UPnP or NAT-PMP, off by default. It only ever opens the HTTPS port,
  and closes it again. It also says when your provider shares addresses, so forwarding can't work.
- **Limits for viewers away from home:** highest resolution and most data per stream. Every encoder is
  told in the way it really obeys, direct play and direct downloads keep to them too, and playback at
  home is never affected.
- **The apps** ask for a server address: the mobile app has a screen for it, and the desktop app warns
  about unencrypted addresses outside a private network.

### Security

- **Connections from outside your home network are now refused until Remote Access is on.** Servers
  with `publicUrl` set count as on. Behind a reverse proxy, list it under the new trusted proxies
  (Settings, `trustedProxies` or `WMS_TRUSTED_PROXIES`). Forwarded headers are believed from nobody else.
- **Unencrypted connections from the internet are refused** or sent to the HTTPS address.
- **Two-factor sign-in:** optional codes from an authenticator app, with recovery codes, under the new
  **Settings → Sign-in & security**. `wms reset-2fa` is the way back for an administrator.
- **Your devices:** see where each account is signed in, and sign any of them out.
- **Sign-in limits** now also cover one address trying many names and one name tried from many
  addresses (away from home only, so nobody can lock you out at home), and how many passwords are
  checked at once. Changing a password counts too. Wrong tries and locks are shown in Settings.
- **Weak administrator passwords** are warned about when remote access is on.
- **Other websites** can no longer read the server's answers without a sign-in token, such as the list
  of profiles of a server on your network.
- Fixed: with *Show profiles outside your home* on, password-free profiles could sign in from outside.
- Players that can only sign in with `?token=` can now play HLS: the playlist carries it on to its
  segments, when that is how the playlist was fetched.
- Over HTTPS, the web app no longer puts its sign-in token in media addresses, where a reverse proxy
  would log it. The version is hidden from visitors on the internet who aren't signed in.
### TV channels and live TV

See [CHANNELS.md](docs/CHANNELS.md).

- **Channels from your library** that run all the time: tune in part-way through a programme, as on
  real TV. One click makes one from a TV network, an era, a genre or a show. Rules, day parts and a
  full weekly timetable are there for whoever wants them, and moving between them loses nothing.
- **As it aired**: shows in the day and time they first aired, where the metadata knows it.
- **Commercials libraries**, as many as you like. Each channel uses a whole library or only the videos
  you tick. Each library can be shown in the menus or kept out of the way.
- **A guide with a look of your choosing**: a bulky classic cable or satellite box, or clean streaming
  rows, with a line at the current time down all channels and a live preview you can put anywhere.
- **Live TV** through the new **WittyTuner** module: IPTV playlists and streams, network tuners, Linux
  DVB, capture cards, SAT>IP, external backends and a custom command. Most drivers have not been tried
  on real hardware yet, and say so.
- **Encrypted and copy-protected channels are detected and refused**, never decrypted. Every channel
  shows whether it is clear or encrypted, with a help page, and the same station from a clear source
  is offered when there is one.
- **Unencrypted ATSC 3.0** tunes, plays and records. The bundled FFmpeg has no AC-4 decoder, so channels
  with AC-4 sound play silently for now, and say so.
- **Guide data** from XMLTV and from the broadcasts themselves, and **recording** of live channels.
- One stream per channel however many are watching, and FFmpeg runs only while someone is.
### Games

- **Games libraries**: add one for a console, or for a folder of many consoles, with several libraries of
  one console allowed. Zipped games and multi-file games are understood. Bring your own game files.
- **Play in the browser**: games run on the server, each in its own sandboxed process, and stream with
  low latency over WebRTC. Where WebRTC can't connect, the player falls back to a WebSocket with WebCodecs,
  and then to JPEG, without restarting the game.
- **Every controller**: gamepads with hot-plug and up to four players, a keyboard, and a screen for
  changing what every button does.
- **Touch controls**: an on-screen controller per console, with an editor to move, resize, fade or hide
  each control, saved per console, device and orientation. Android gets haptics.
- **Saves**: battery saves and nine save-state slots per account with pictures, and a resume state written
  when you stop.
- **Settings, Gaming**: install cores on request with each licence shown first, and set up streaming.
- **Ready for TV apps**: controller layouts live on the server, and `docs/GAMING-API.md` documents everything a client
  needs. The player works with a TV remote's D-pad.
### Interface

- A new look across every page, built on one design system (see `docs/DESIGN.md`): one type scale,
  a spacing grid, shared buttons, fields, dialogs, cards and empty and loading states. All 20 themes
  are updated; a theme's `--radius` now shapes the whole interface.
- Backdrops run behind the top bar, rows of cards have arrows for the mouse, and dialogs are bottom
  sheets on phones.
- Faster on low-end devices: no blur on anything that scrolls or covers video, and long libraries
  skip the cards that are off screen.
- Accessibility: the featured banner can be paused, field outlines and switches reach 3:1, every
  target is at least 24px, and a focused control is never hidden under the bars.
- Rows show an album once instead of once per song; books no longer say "0 min".

## 0.4.0-alpha

0.3.0-alpha was never published as a release, so this is the first release with everything in it
as well (see its section below).

### Player

- **Scenes**: the Scenes button opens every scene as a picture with its time and name, like the
  disc page, with the one playing now marked.
- **Next moves on**: on the last scene, or in a short clip such as a warning or a trailer, Next goes
  on to what the disc plays next instead of starting the clip again.
- **No black flash** when a disc moves from one clip to the next (a menu to the next screen, Far Far
  Away Idol's show to its vote, a vote to its answer): the last picture stays up until the next
  clip has one.
- **Forced captions** can be turned off in the viewing settings, for one disc or everything.
- The disc remote fits its own edges with every engine name (WittyBluray was cut off).

### DVDs

- **Researched against the DVD-Video specification and the quirks real discs have**
  ([DVD-QUIRKS.md](docs/DVD-QUIRKS.md)): random and shuffle program chains, parental blocks, menu
  language fallback, junk cells used as structural protection, cells without NAV packs, every
  sub-picture control sequence with colour regions (CHG_COLCON), buttons that end when the disc ends
  them, and reserved bits in jump targets. Copy protection is still never decrypted.
- Clips that hold their last picture (menus, games, credits) are never restarted part-way, which
  left empty segments: Far Far Away Idol's credits and their music no longer race by.

### Libraries and setup

- **Built-in folder browser** (WittyIntegratedFileBrowser): choose the server's folders from any
  device, with drives and free space, your folders, a path you can type, filtering, several folders
  at once and full keyboard and screen-reader support. Read-only.
- **Folders of the same kind** join that kind's library or become a new, named one: set the default
  in setup and in *Settings → Libraries*, and choose either way when adding. Setup and Settings
  show how many libraries there are.
- **Server name and logo**: a Rename window with a live preview and a logo upload.
- Setup: a centred welcome, and no Continue button while you choose a folder.

### Accessibility

- All 20 themes meet WCAG 2.2 AA contrast for text and buttons; a new `--accent-text` colours
  links and highlighted words (see [THEMES.md](docs/THEMES.md)).
- Dialogs keep the keyboard while open and give focus back; page changes are announced; settings
  controls are named by their rows; the player says Play/Pause, reads its timeline, speaks what
  changes and lists its keys under **?**.

### Fixes

- Pictures load when the browser holds another server's (or an expired) sign-in cookie.
- The docked music player no longer moves the profile button; the profile's name shows beside it.

### Updates

- **One-click updates**: *Settings → About & legal → Updates* shows the installed and the newest
  version with its release notes. **Update now** downloads it, verifies it, installs it and
  restarts; the page reloads by itself. Admins see a dot on *Settings* when an update is out.
- **Only verified releases install**: each release's checksum list is signed with the project's
  Ed25519 key, built into the server. The server checks that signature and the package's
  SHA-256, downloads only from GitHub over HTTPS, and refuses anything that doesn't match.
- **Your data is never touched**: the new files are swapped in next to the running ones (old
  programs are set aside and removed on the next start); the data folder, `wms.json` and the other
  data folders are never written, and a failed install puts every file back.
- The server looks for new versions twice a day (it only asks GitHub for its list of releases);
  *Check for updates automatically* turns that off.
- Copies that can't replace their own files (macOS, Docker, `install.sh` installs owned by root, a
  read-only program folder) say why and link to the download.

### Windows

- **A setup program** (`…-windows-amd64-setup.exe`): installs for your account without
  administrator rights, adds a Start menu entry, starts at sign-in and appears in *Installed apps*
  with an uninstaller that keeps your library. Installed this way, the server updates itself.
  `wms-setup.exe` in the zip installs an unpacked folder the same way.

### For maintainers

- `cmd/wms-sign` makes the release signing key and signs checksum lists;
  `scripts/build-release.sh` signs each release (`WMS_SIGNING_KEY`, default
  `~/.wms-signing/release.key`) and builds the Windows setup. The release workflow signs with the
  `WMS_SIGNING_KEY` repository secret. See *Signing releases* in `docs/PUBLISHING.md`.

## 0.3.0-alpha

### Home

- **A home page that makes sense at a glance**: the featured carousel, then *Your libraries* as
  tiles (with *Add a library* for admins), one **Jump back in** row for everything you are
  watching, reading or listening to, *Next up*, what's new in each library, and *Can't decide?*
  Saved layouts start fresh once; sections you hid stay hidden.
- **First run**: with no libraries yet, home welcomes you and adds one right there, instead of an
  empty page.
- **Offline**: when the server can't be reached, home says so plainly and reconnects by itself,
  instead of showing "Failed to fetch".

### DVDs and Blu-rays

- **A DVDs & Blu-rays library type**, for a shelf of disc images, films and TV series together.
  Discs still work in Movies and TV shows libraries; the descriptions explain the choice.
- **Film or TV series**: each disc is sorted from its name (season, series, box set…) or its
  library, and you can set it yourself in *Disc settings*. Libraries holding discs get
  *Films* / *TV series* (or *DVDs & Blu-rays*) filters; TV libraries list their discs below the
  shows. Discs of a series are no longer looked up as films.
- Blu-rays are offered by *Can't decide?* again.

### Podcasts

- Adding a podcasts library explains what it holds (shows you follow, downloads, your own files)
  and goes straight on to **following shows**: search the free Apple Podcasts directory, or paste
  any RSS feed. The folder is optional: without one, episodes stream.
- *Keep downloaded* now reads "newest 5 episodes"; an empty podcasts library shows the same
  search instead of a bare message.

### Settings

- **Version and modules**, in *About & legal* and at the foot of the settings menu: this server's
  version and those of WittyDVD, WittyBluray, WittyDisc and the readers inside it.

### Disc engines as Go modules

- **WittyDisc, WittyDVD and WittyBluray v0.1.0**: tagged on their own repositories, so
  `go install github.com/wittywilla/wittydvd/cmd/wittydvd@latest` (or `…/wittybluray/cmd/wittybluray`)
  works without a WittyMediaServer checkout. In this repository a `go.work` builds them from
  local source; `scripts/mirror.sh <Repository> <vX.Y.Z>` publishes and tags a release.

### WittyDVD

- **Angles work**: interleaved multi-angle blocks are read per angle, so intros no longer flicker
  between language versions. Pick a *Video version* while watching; playback continues
  from the same moment.
- **Disc memory**: the audio language, subtitles and angle you pick are remembered per disc and
  put back next time, like a DVD player's last-memory feature.
- Fixed features that were treated as menus (no seek bar, no audio/subtitle choice).
- Fixed playback stalling a few seconds into some titles: streams are now matched by their DVD
  stream id, so cells that list their streams in a different order keep their sound.
- Damaged audio frames no longer stop a transcode (which used to leave the player stuck on a
  warning screen); a watchdog also moves on when a clip stalls right before its end.
- No black flash after pressing a menu button.

### Disc page

- **Feature Presentation** first, with a thumbnail for every scene, then **Bonus Features** and
  shortcuts straight into the **Disc Menus**; the full title list is folded away underneath.
- Admins can name the feature, scenes and bonus features; the names show in the player too.
- Thumbnails that cannot be made show "Preview not available" after a few attempts.

### Player

- Big TV-style tile pickers for **Audio**, **Subtitles** and **Video version** (angles).
- **Viewing settings** (gear): seek bar, chapter marks, remote, remote style, hide delay,
  fit/fill picture, subtitle size — for this disc/video or for everything.
- **Playback speed** from 0.5× to 4× on every kind of media with the pitch of voices kept;
  admins can allow up to 16× in *Settings → Server* (with a hardware warning).
- **Mini player**: *Back* keeps the video playing in a corner window (a bottom bar on phones)
  with play/pause, chapter skip, disc Menu/Title buttons, expand and stop.
- The remote: labelled **Remote** button in the control bar, resizable from every edge and
  corner, see-through tooltips (*Eject the DVD*, *Close the Remote*), and an *In control bar*
  style that puts its buttons in a strip above the seek bar.

### First run and sign-in

- **Setup wizard**: welcome → administrator account → libraries → posters & info → done, with a
  step indicator. Libraries are added by kind (Movies, TV Shows, Home videos).
- **System folder picker**: on the server's own screen, *Choose folder…* opens the native
  dialog (the modern Explorer window on Windows, Finder on macOS, the desktop's dialog on
  Linux); other devices browse the server's folders in the page.
- **Metadata keys in setup**: step-by-step instructions for TMDB and TheTVDB with a *Test*
  button. TMDB accepts either the API key or the API Read Access Token.
- The browser opens the setup page by itself on first start (not on servers, containers or
  with `WMS_NO_BROWSER=1`).
- **"Who's watching?"** profile screen; *Settings → Users → Sign-in screen* switches back to
  the classic form. Profiles are only listed on the home network unless allowed for remote
  devices.
- Sign-in is rate-limited: after 5 wrong passwords for a name, each try waits longer (up to
  15 minutes). First-run account creation cannot be raced.

### Books, comics and manga

- New **Books** library type for EPUB, PDF and CBZ (CBR/CB7/MOBI/AZW3 are listed and can be
  downloaded). Files sharing a name are one book read from the best format; digital-library
  extras (OCR text, scans, DRM-locked copies, metadata databases) are ignored, while their
  `_meta.xml` and thumbnail are used.
- Metadata from the EPUB package (title, author, series, description, cover), `ComicInfo.xml`
  (series, number, writer, summary, manga reading direction, age rating) or the file name
  (`Series 145 (2023) (Digital)` → series, number, year). Folders named "Manga" read right to left.
- **Reader**: comics page by page, as two-page spreads or a vertical strip, left-to-right or
  right-to-left, with tap zones, swipes, keys and preloading; EPUBs paged or scrolling with
  font size and light/sepia/dark pages and the contents; PDFs in the browser's viewer.
  Progress is saved per account.
- Security: book HTML is served with a policy that blocks scripts, forms and outside requests,
  and is shown in a sandboxed frame.

### Podcasts

- New **Podcasts** library type: follow shows by searching the Apple Podcasts directory or by
  pasting a feed address; feeds are checked every 2 hours.
- Episodes play through the server (private; old http:// feeds work; seeking supported) and can
  be **downloaded** into the library folder, by hand or automatically (keep newest N).
- Episodes resume where you stopped; explicit episodes are hidden from Kids and Guest profiles.
- Security: feeds and episodes may only be fetched from the internet — never from the server
  itself or the local network.

### Music and audiobooks

- New **Music** and **Audiobooks** library types: tags (artist, album, album artist, track,
  disc, year, genre), folder or embedded covers (the largest image wins), folder-name fallbacks.
  Nothing is written into music folders.
- Albums / Artists / Songs views (Books / Authors for audiobooks), album and book pages with
  Play, Shuffle, Add to queue and Continue.
- **Audio player bar** that keeps playing while browsing, full *Now playing* view with the
  queue, shuffle and repeat; audiobooks resume on every device, speed up to 3× with pitch kept,
  ±15/30 s, sleep timer (incl. end of chapter); lock-screen and media-key controls.
- MP3/AAC/FLAC/Opus/Vorbis/WAV play directly; other formats (ALAC, WMA, APE…) are converted to
  AAC while playing, with seeking.
- Audit: every FFmpeg/ffprobe process now starts without a console window on Windows (one
  shared helper replaces two copies).

### Anime

- New **Anime** library type with **AniList** information (no key): titles in English, rōmaji
  or Japanese, synopsis, studio, score, cover, banner, episode names; adult titles are rated 18.
- Anime in TV libraries (genre *Anime*) also shows in the Anime library; a setting can show it
  **only** there. An Anime library may have no folders and just collect anime from TV.
- **Absolute episode numbers** (`[Group] Show - 012 [1080p].mkv`, `Show - 05v2`) are parsed;
  release tags ignored, years never mistaken for episodes.

### Layout and home page

- **Navigation where you want it**: side menu, top bar, or both (per device, *Settings →
  Appearance → Layout*). Phones always get a bottom tab bar (Home, Search, Libraries, You) with
  room for the mini player above it.
- **Home page widgets**: *Customize* to drag sections into any order (or use the arrow buttons
  on touch screens, TV remotes and keyboards), hide and show them, or reset. The layout is saved
  to your profile and follows you to every device.
- New widgets: **Your libraries** (big shortcut tiles) and **Shuffle** ("Can't decide?" — a
  random movie or disc with Play and Another).
- Account menu in the corner: Appearance, Settings, **Switch profile**, Sign out.
- Larger touch targets on touch screens; the interface scales up on 4K screens and TVs.

### Metadata without keys

- **TV shows work out of the box** with **TVmaze** (no key): titles, summaries, networks,
  status, posters, backdrops, season posters and episode names. TheTVDB is used instead when a
  key is set; shows switch over on their next scan.
- **Movies get facts without a key** from **Wikidata** and Wikipedia: year, genres, US rating
  and a plot summary (posters still need TMDB). *Refresh* re-reads a title.
- Each title credits its source; both can be switched off in *Settings → Server*.
- **Content rating** can be set by hand on movies and shows (for parental controls).
- The setup wizard shows what is built in before asking for optional keys.

### Profiles and parental controls

- **Kids** and **Guest** profiles next to adult accounts. Kids and Guest profiles may have no
  password: they then sign in with one tap, but only on the home network.
- **Limits per account**: an age level (worked out from US, UK, German and TV ratings), titles
  without a rating on or off, allowed libraries, hidden genres, and *always allow* / *never
  allow* exceptions for single movies and shows. Live TV switches (all Live TV, channels made
  from your libraries, tuner/IPTV channels) are stored for the coming Live TV feature.
- Limits are enforced by the server everywhere (lists, home, search, show pages, playback,
  artwork, recommendations); hidden titles answer "not found". Unrestricted accounts pay no
  extra cost; unreadable limits fail closed.
- Adults may add and manage Kids profiles unless the admin keeps that to themself; Guest and
  adult accounts are admin-only. The setup wizard offers to add a Kids profile.
- The Insert DVD sound can be switched off separately from the animation.

### Config file, portable mode and logs

- **`wms.json` config file** for launch settings (port, folders, FFmpeg, transcode limit, log
  level), found next to the program, in the user config folder, or via `-config`. Typos are
  reported. `wms config path` / `wms config init [--portable]`. See [docs/CONFIG.md](docs/CONFIG.md).
- **Portable mode**: a `wms.json` next to the program keeps all data in that folder.
- **Custom folders** for metadata artwork, cache, transcodes and logs.
- **Logs**: daily files with opt-in categories (playback, discs, FFmpeg, library, web
  requests, app errors), secrets always removed, kept 14 days. *Settings → Logs & privacy*
  explains that logs never leave the server, and has the folder, an *Open folder* button and
  downloads. The web app reports its errors to the server only when allowed there.

### TV, controllers and accessibility

- Arrow keys / D-pad move between controls on every page; Back returns. Game controllers
  (Xbox, PlayStation, Nintendo, generic) work through the Gamepad API.
- Screen readers: labelled landmarks, live announcements, DVD menu options as real buttons,
  visible focus, reduced-motion and high-contrast support.

### Interface

- Fixed missing borders in the default look (a circular colour variable).
- Theme cards: the whole card is clickable and switching themes is reliable (the new theme
  replaces the old one only once it has loaded).

## 0.2.0-alpha

### WittyDVD (the DVD engine, formerly `internal/disc/dvd`)

- Renamed the DVD engine to **WittyDVD** (`internal/wittydvd`).
- **Interactive titles**: buttons inside titles (games, quizzes, voting, such as one disc's
  *Far Far Away Idol*) now work; such titles play cell by cell with their buttons and timers.
- **Insert DVD** button with an optional disc-tray animation and synthesized drive sound
  (per disc and server-wide), and a per-disc start mode (menu or main feature).
- **On-screen DVD remote** (top menu, menu, d-pad, return, audio, subtitle, chapter, transport
  and number keys); movable, resizable and translucent; also available for regular videos with
  disc-only keys greyed out.
- **Audio** tracks map through the disc's audio control table (the right language plays), are
  labelled with their purpose (*Commentary*, …), and switching keeps your position.
- **Subtitles** are rendered from the disc's own sub-pictures in the player: instant switching,
  forced subtitles, purpose labels.
- **Menu** and **Resume** remember the exact frame; *Return* key; *Play movie* works on discs
  that guard their feature.
- Fixes: menus that are a single still frame no longer stall; a still first-play no longer
  hangs; highlights parsed for "same as previous" NAV packs; forced-select/forced-action buttons;
  navigation timer; no black flashes or highlight flicker between menu clips.
- Faster on small machines: cached menu scans and decoded commands, chunked disc reads, shared
  file handles (fixes a handle leak), next-clip prefetch, low-power mode.
- New `wms dvd crawl` command presses every button of every menu.

### TV shows

- New **TV shows** library type: show → season → episode, multi-episode files, specials.
- **TheTVDB** metadata: overview, network, genres, status, content rating, posters, season
  posters, episode titles/overviews/air dates/stills; manual matching by TheTVDB id.
- Show pages with **Cards** or **Playlist** layout (per show + server default), **Next Up**,
  **Skip intro** (chapters or per-show range), **Watch next**, recommendations.
- Networks/genres API (`/api/shows/networks`, `?network=`, `?genre=`) for future TV channels.

### Library and metadata

- Metadata and artwork are **saved next to media** in the standard NFO + artwork layout other media software reads
  (`.nfo`, `poster.jpg`, `fanart.jpg`, …), with backups of hand-written NFOs.
- **Artwork picker** (local files, TMDB, TheTVDB) for movies, discs, episodes and shows.
- Movie recommendations at the end of a film (sequels first).

### Transcoding

- **Settings → Transcoding**: direct-play toggle; one checkbox per hardware encoder (NVENC,
  Quick Sync, VideoToolbox, AMF, VAAPI), each test-encoded at start-up and greyed out when
  missing; **Easy / Advanced / Expert** quality modes with tooltips;
  [transcoding guide](docs/TRANSCODING.md) with GPU/CPU capability tables.
- VAAPI and Quick Sync now upload frames correctly (nv12 + hwupload).

### Interface

- **Themes**: 20 built-in themes (dark, light, OLED and colour variants), custom themes as ZIPs
  in the `themes` folder, per-device or server-wide; [theme guide](docs/THEMES.md).
- Custom server name in the top-left corner.
- Player controls auto-hide outside fullscreen too.
- Version shown at the bottom of the sidebar and the sign-in page.

### Builds and releases

- Release archives for **10 platforms**: Windows x64/ARM64, macOS Intel/Apple Silicon, Linux
  x64/ARM64/ARMv7/x86, FreeBSD x64/ARM64, plus a SHA256 checksum file; Docker images for
  amd64, arm64 and armv7.
- Fixed the FreeBSD FFmpeg build (x264's configure needs bash) and moved it to FreeBSD 14.4;
  a failed FreeBSD FFmpeg build no longer blocks the release.
- macOS FFmpeg downloads fall back to snapshot builds when release links are missing.
- Archives built on Windows now keep the executable permission for Linux/macOS/FreeBSD files.
- CI now runs on `master`; GitHub Actions updated to their Node 24 versions.

### Documentation

- New guides: [Getting started](docs/GETTING_STARTED.md), [DVDs](docs/DVD.md),
  [TV shows](docs/TV.md), [Metadata](docs/METADATA.md), [Transcoding](docs/TRANSCODING.md),
  [Themes](docs/THEMES.md), [Contributing](CONTRIBUTING.md), [Publishing](docs/PUBLISHING.md).

## 0.1.0-alpha

- First public build: Go media server with native DVD-Video menu navigation, libraries,
  metadata, HLS transcoding with instant seeking, users, tray launcher, installers, Docker and
  Kubernetes manifests.
