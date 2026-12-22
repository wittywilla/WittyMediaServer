# Settings tour

Use this guide to find where a setting lives and what it does. It goes through the Settings menu group by group, as the website and every app draw it.

Open Settings from your account menu, the picture at the top right. On a TV or a phone, it's under **You**. Settings opens on its menu: you, then the groups **Account**, **Household**, **Yours**, **Modules**, **On this device**, **Server**, **Maintenance** and **Help and about**. You see the rows you can use, so only an administrator sees **Server** and **Maintenance**.

Every row opens inside Settings. On a computer or a tablet the menu stays beside the page you opened, with the open row marked. On a phone, Settings is the menu, then the page, with **Back** to the menu. That holds for rows that are also pages of their own elsewhere, such as **Sign in a TV**, **Connect a device**, **Your year**, **Collections and playlists**, **Fix matches**, **Controllers**, **Help** and **Legal**, and for a module's settings.

![Settings on a phone: your profile, then Account, Household and Yours, one row each](images/phone-settings.webp)
*On a phone.*

![Settings in TV mode: the same menu, large, with the profile beside it](images/tv-settings.webp)
*In TV mode. A page that needs typing shows a card saying where to change it.*

**Finding a setting.** Type in **Search settings**, at the top of the menu: a page's name, a setting's name or a word for it, such as *dark mode*, *colour* or *subtitles*. What it finds takes the menu's place. Press Enter for the first, or move to another with the arrow keys or Tab. Escape empties the search and brings the menu back. Each result goes straight to its part of the page.

**Long pages** have **On this page** under their title: a link to each section, which stays at the top as you scroll and marks the one you're in.

**Who sees what.** Administrators see every row. Everyone else sees their own: **Account**, **Yours**, **On this device** and **Help and about**, with **Module settings** when a module has some, and adults see **Household** too. If you open an administrator's page without being one, you land on **Profiles**.

**Names.** A row's name in the menu isn't always the title of the page it opens: **Playback and discs** opens **Playback**, **Metadata and artwork** opens **Metadata agents**, and **Live TV and tuners** opens **Library channels & WittyTV**. This guide's headings say which.

**Saving.** Some pages save each change straight away. Others show a bar saying "You have unsaved changes", with **Save changes** and **Discard**. If you see that bar, nothing has been saved yet.

## Where do I change this?

| I want to | Go to |
|---|---|
| Add, change or remove a folder of media | [Libraries](#libraries) |
| Add a key for posters and plots | [Metadata agents](#metadata-agents) |
| Fix a film matched to the wrong title | [Metadata agents](#metadata-agents), **Fix matches** |
| Save posters and info files beside my media | [Metadata agents](#metadata-agents), **Saving information** |
| Skip disc menus, or change the disc region | [DVDs and Blu-rays](#dvds-and-blu-rays) |
| Allow faster playback speeds | [Playback](#playback) |
| Add a TV tuner, an IPTV list or guide data | [Library channels and WittyTV](#library-channels-and-wittytv), then **Live TV & tuners** |
| Make a channel from my library | [Library channels and WittyTV](#library-channels-and-wittytv) |
| Install what a console needs to play | [Games and emulators](#consoles-and-cores) |
| Change how my games look and sound | [My game settings](#my-game-settings) |
| Make conversion easier on my computer | [Live transcoding](#live-transcoding) |
| Use my graphics card to convert video | [Live transcoding](#live-transcoding) |
| Convert files ahead of time | [Library transcoding](#library-transcoding) |
| Change the port in the server's address | [Network](#network) |
| Connect a phone, tablet or TV | **Household**, then **Connect a device** or **Sign in a TV**. See [Apps and devices](APPS.md) |
| Watch away from home | [Remote access](#remote-access) |
| Limit quality for viewers away from home | [Remote access](#remote-access) |
| Choose the picture size and data my videos use | [Video quality](#video-quality) |
| Choose what the bell tells me | [Notifications](#notifications) |
| Move the server's data to another folder | [Data folder](#data-folder) |
| Add a person, or a Kids or Guest profile | [Profiles](#profiles) |
| Limit what someone can watch | [Profiles](#profiles), **Limits** |
| Change my password or my name | [Profiles](#profiles) |
| Choose the sign-in screen | [Profiles](#profiles), **Signing in** |
| Stop apps finding this server by themselves | [Profiles](#profiles), **Signing in** |
| Turn on two-factor sign-in | [Sign-in and security](#sign-in-and-security) |
| Sign out a device I lost | [Sign-in and security](#sign-in-and-security) |
| Hide the activity button | [Activity](#activity) |
| Change the theme, or switch between light and dark | [Appearance](#appearance), **Theme** |
| Make a theme in my own colours | [Appearance](#appearance), **Colours** |
| Change the layout, or where the menu sits | [Appearance](#appearance), **Look** |
| Require a layout or theme for someone | [Pages and the menu](PAGES.md), **Looks** |
| Turn off the moving posters | [Appearance](#appearance), **Motion and big screens** |
| Use this device as a TV | [Appearance](#appearance), **Motion and big screens** |
| Change how the TV guide looks | [Appearance](#appearance), **WittyTV** |
| Hide the seek bar, or fill the screen with the picture | [Appearance](#appearance), **Player** |
| Rename this server, or change its logo | [Appearance](#appearance), **Name and logo** |
| Turn off uploads or share links | [Sharing and photos](#sharing-and-photos) |
| Send logs to someone helping me | [WittyLog](#wittylog), **Download logs** |
| Check a disc image or a drive | [WittyDiagnoser](#wittydiagnoser) |
| Add or update a module | [Modules](#modules) |
| Make or restore a backup | [Backup](#backup) |
| Tell the server a drive has moved | [Repair](#repair), **Moved a drive?** |
| Update the server | [About](#about), **Updates** |

One thing people look for here lives elsewhere: rearranging a page is **Customise this page**, at the foot of that page. See [Pages and the menu](PAGES.md).

**Your year**, **Controllers** (when you have a games library) and **Sign in a TV** are in your account menu as well as in Settings.

## Account

**Name and username** and **Password** open [Profiles](#profiles), under Household below. **Two-step sign-in** and **Your devices** open Sign-in & security.

### Sign-in and security

The page is called **Sign-in & security**.

![The Sign-in and security page in Settings](images/settings-security.webp)
*Settings, Sign-in & security.*

- **Your devices** lists where you're signed in. Sign out anything you don't recognise, then change your password. **Sign out the others** does them all.
- **Two-factor sign-in** (adults) asks for a 6-digit code from an app on your phone as well as your password. Save the 8 recovery codes it gives you somewhere that isn't your phone. Turning it on signs out your other devices.
- **Other people's two-factor sign-in** (administrators) turns it off for someone who lost their phone and their recovery codes. An administrator's own can only be reset on the server itself, with `wittymediaserver reset-2fa`.

More: [Remote access](REMOTE.md#step-2-lock-down-your-accounts).

## Household

For adults. **Sign in a TV** and **Connect a device** put this server on another device: see [Apps and devices](APPS.md). **Profiles and parental limits** opens Profiles.

### Profiles

Everyone who uses this server, with their passwords and what they may watch.

![The Profiles page in Settings](images/settings-users.webp)
*Settings, Profiles, with made-up names.*

- **Your account** has your **Profile name**, your **Username** (what you sign in with) and **Change password**. Changing your password signs out your other devices. Kids and Guest profiles can't rename themselves or change a password: an adult does that.
- **Everyone on this server** (administrators) or **Kids profiles you manage** (adults) lists people, with **Names**, **Limits** and a remove button. Removing a profile deletes its watch history too, and can't be undone.
- **Password** or **Password or PIN** beside someone gives them a new one, for a forgotten password. See [If you forget your password](ACCOUNTS.md#if-you-forget-your-password).
- **Add profile** makes an **Adult**, **Kids** or **Guest** profile. Other adults may add Kids profiles only, unless an administrator keeps that to themselves. A Kids or Guest profile with no password signs in with a tap, and only on your home network.
- **Limits** sets an age level, for everything or for each kind of media, which libraries are allowed, genres to hide or the only ones to show, tags and collections, titles always or never allowed, and Live TV. **What they can do** turns off games, recording, downloads, share links, comments, watch parties, playing on other devices, use away from home, and changing their own name and picture. **Screen time** sets how long and when. See [Profiles and parental controls](PROFILES.md).
- **Signing in** (administrators) chooses **Profiles** or **Classic**, whether to **Show profiles outside your home**, **Let apps find this server**, and **Who may manage Kids profiles**.

More: [Accounts and profiles](ACCOUNTS.md).

## Yours

Everyone can open these. **Your year** and **Collections and playlists** are in [Collections, radio and Your year](COLLECTIONS.md). **Share links**, **Remote control** and **Watch party** open their parts of Sharing & photos. **Game settings** and **Controllers** are there when the server has games.

### Video quality

The picture size and data your videos play at. For everyone.

- **Your profile** has a choice for **At home** and one for **Away from home**. Every device and app you sign in on follows them. Both start on **Auto (recommended)**.
- **This device** can have its own for each, saved in this browser only. Choosing in the player's **Quality** menu changes these.
- **Limits** shows what the server allows. Your choices never go above them. An administrator sets them for viewers away from home under [Remote access](#remote-access), and for one profile with its **Streaming** button under [Profiles](#profiles).

More: [Quality, direct play and converting](PLAYING.md#quality-direct-play-and-converting).

### Sharing and photos

The page is called **Sharing & photos**. **Your links** is for everyone who has made one. The rest is for administrators.

![The Sharing and photos page in Settings](images/settings-sharing.webp)
*Settings, Sharing & photos.*

- **Uploads:** **Allow uploads** lets adults add pictures and videos to Photos and Vertical videos libraries. It's on by default. **Largest upload** and **Room for each person** set the limits. Uploads also stop when under 2 GB is left on the disk.
- **Links for people without an account:** **Allow links** is on by default. Turning it off stops every existing link too.
- The photo map's **Use an online map** isn't on this page. It's in WittyPhotos' own settings: see [The map and the internet](PHOTOS.md#the-map-and-the-internet).
- **Local AI** is planned and doesn't exist yet. The switch does nothing.
- **Play on other devices:** **Allow playing on other devices** is on by default: any signed-in device can be played on, and steered, from another signed in as the same account. Under it is every account with a switch, **Can control other people's devices**, off for everyone to begin with. Turn it on for the accounts that should be able to steer devices signed in as someone else, such as a parent's for the TV on a Kids profile. It never lets anyone play what they, or that device's account, aren't allowed to see.
- **Watch parties:** **Allow watch parties** is on by default. **Who can start one** is **Everyone**, **Adults** or **Only administrators**; anyone signed in can join one they have the code for. Both, and playing on other devices, can also be turned off for one profile, under **Profiles → Limits → What they can do**.
- **Your links** lists your links, with **End link**. Administrators can tick **Everyone's**.

More: [Photos](PHOTOS.md), [Vertical videos](SHORTS.md), [Playing on another device](PLAYING.md#playing-on-another-device), [Watch parties](SYNCPLAY.md).

### Activity

The button in the top bar that shows library scans and other background work.

![The Activity page in Settings](images/settings-activity.webp)
*Settings, Activity.*

- **Show the activity button** only changes what you see. The work carries on either way.
- **On this server** (administrators) turns the button off for everyone, and sets **Who else can see it**. Anyone but an administrator gets a read-only view with no file names and no controls. **Who else can see statistics** does the same for [statistics](STATS.md#who-may-see-it).
- **History** (administrators) keeps at most 500 tasks for 30 days unless you change it, and **Clear history** empties it.

More: [Background tasks](TASKS.md), [Watching and listening](PLAYING.md#the-activity-button).

### Notifications

What the bell tells you about. **What you're told about** only changes your own profile. Administrators also get **Advanced: send them on**, which sends notifications by email or to a webhook.

More: [Notifications](NOTIFICATIONS.md).

### My game settings

How your games look, sound and behave: picture, speed, shortcuts and more. You can set something for every game or for one console, and a game's own page can change it for just that game. It follows you to every device. Administrators can choose **Everyone** at the top of a panel to set the starting point for all.

![The My game settings page](images/settings-games.webp)
*Settings, My game settings.*

More: [Games](GAMES.md).

## Modules

**Module settings** and **Module store**.

### Modules

What this server can do, one piece at a time. **Module store** is for administrators. **Module settings**, the other row in this group, lists what the modules on this server let you set.

![The Modules page in Settings](images/settings-modules.webp)
*Settings, Module store.*

- The page has three tabs: **Installed**, **Browse** and **Updates**. **Other stores** is at the top.
- A module made for an older server is turned off until it's updated, and says **Needs an update** or **Not ready yet**. Nothing it saved is lost.
- **Updates** has **Look for updates automatically** and **Install updates automatically**. Each update is signed, and takes effect with no restart.
- Each module has its own version, **Store page** and **Logging**. Using someone's fork is under its **Advanced**.
- **What other modules are built on** lists modules others depend on, which can't be removed on their own.

More: [Modules and the store](MODULE-STORE.md).

## On this device

**Layout**, **Edit layout**, **Theme** and **Playing on this device** open their parts of Appearance. The apps add rows of their own here, such as **Servers on this device** and **Away from home**.

### Appearance

How this server looks for you, from the app's theme to the look of each part of it. **On this page** at the top jumps to each section, and **Search settings** finds any of them by name.

![The Appearance page in Settings](images/settings-appearance.webp)
*Settings, Appearance.*

- **Theme:** a large preview shows the theme in use, and any other you point at, before you choose it. Choosing one changes this device only. **Automatic** follows the device's light or dark setting. Administrators also get **Make default** and **Install a theme ZIP…**.
- **Colours:** make a theme of your own from a few choices, with a preview as you go. **Use on this device**, or, for administrators, **Add for everyone**.
- **Look:** the layout on this device. Choose one of the fourteen layouts, then its colours. **Use the server's** goes back to the one everyone gets. **Edit layout…** moves the menu, the server's name, search, the Dock and the spotlight, or hides what you don't use. Below that you arrange the menu, and choose **Spacing**: compact, comfortable or spacious.
- **Motion and big screens:** **Moving posters**, **Moving backgrounds**, and **TV mode**, which lays this device out for a screen across the room. See [Big screens](APPS.md#big-screens).
- **WittyTV:** the TV guide's own theme, colours, preview and rows. See [The look](CHANNELS.md#the-look).
- **Player:** the seek bar, chapter marks, how soon the controls hide, fit or fill, and the size of disc subtitles, on this device.
- **Name and logo** (administrators): the name in the corner, on the sign-in page and in the browser tab, with its colours and mark.

A look or theme an administrator requires shows a lock, and who set it. It's changed under **Settings → Pages & menu → Looks**.

More: [Themes](THEMES.md), [Watching and listening](PLAYING.md#moving-posters).


**WittyTV** has themes of its own, apart from the app's theme: see [The look](CHANNELS.md#the-look).

## Server

Everything in this group is for administrators only. **Name and logo** and **Appearance and branding** open [Appearance](#appearance).

### Libraries

Each library is one or more folders of one kind of media. The server watches them and keeps everything up to date.

![The Libraries page in Settings](images/settings-libraries.webp)
*Settings, Libraries.*

- **Add library** asks what's in the folder and where it is. **Edit** changes the name, kind and folders, then scans. **Scan for changes** looks again straight away, and the arrow beside it has **Full rescan…**, which reads every file and its details again from scratch. The bin icon removes a library: your files stay where they are, and only the server forgets them.
- **Folders of the same kind** decides what happens when you add a folder of a kind you already have. It can join that library, or become a new one with its own name, such as "Kids' movies". You can choose differently each time you add one.
- A kind that needs a module you don't have is greyed out, with a link to the store.
- A **Commercials** library has a switch, **Show in the main menus and on Home**. Off means only channels use it.

More: [Libraries](LIBRARIES.md), [Media types](MEDIA-TYPES.md).

### Pages and menu

The page is called **Pages & menu**. It sets what Home, the libraries and the menu hold, for everyone. See [Pages and the menu](PAGES.md).

### Metadata agents

The row is **Metadata and artwork**. Where titles, posters, plots and ratings come from. Information inside your files and NFO files comes first, then your custom agents in order, then the built-in ones.

![The Metadata agents page in Settings](images/settings-metadata.webp)
*Settings, Metadata agents.*

- **Built-in agents:** the ones marked "No API key needed" work straight away. **The Movie Database (TMDB)** and **TheTVDB** need a free key from their sites, and **Test** checks a key.
- **Fix matches** at the top opens the list of titles to look over. It has a row of its own in the menu too.
- **Custom agents** are your own web services, for catalogues nothing else covers.
- **Logos** downloads logos for studios, networks, TV channels, consoles and services, only if you agree, and finds or sets any one of them by name. **Streaming listings** shows which of your titles a streaming service has now.
- **Anime** sets where anime from TV libraries appears, and how titles are written.
- **Saving information:** **Save information and artwork next to your media** writes NFO files and pictures beside your files. It's on by default. Turn it off and nothing more is written to your media folders.

More: [Metadata](METADATA.md), [Fixing metadata](FIXING-METADATA.md), [The metadata folder](METADATA-FOLDER.md).

### Playback

The row is **Playback and discs**, and the page is called **Playback**. It sets how videos and shows play for everyone.

![The Playback page in Settings](images/settings-playback.webp)
*Settings, Playback.*

- **Fastest playback speed** is the highest speed the player offers. 4× is the recommended limit: above it, most browsers mute the sound, and a video being converted has to convert faster than it plays.
- **TV episode layout** is the default for every show. A show can change it on its own page.
- **Skipping** is the one part of this page that is yours alone, not the server's: whether the player skips intros, recaps, credits, adverts, previews and other marked parts by itself for the profile signed in. All six start off, **Do as the video's file says** starts on, and they save as you change them. Profiles that aren't administrators find the same switches under [Appearance](#appearance). See [Skipping without pressing anything](PLAYING.md#skipping-without-pressing-anything).
- **Streaming for viewers away from home** is **Standard**, as it always was, or **Robust**, which favours staying smooth on poor connections. **On this device** is the browser's own choice, which wins over the server's at home or away. See [Robust streaming](PLAYING.md#robust-streaming).

More: [Watching and listening](PLAYING.md).

### DVDs and Blu-rays

The page is called **DVDs and Blu-rays**, and it's WittyDisc's: it's there with WittyDVD or WittyBluray. It sets how discs play for everyone; each disc can change some of it in its own **Disc settings**.

- **When a disc is inserted** starts with the disc's menu, or skips to the movie.
- **Disc insert animation** and **Drive sounds** are the tray effect.
- **Preferred languages** take two-letter codes such as `en` or `fr`, for menus, audio and subtitles on discs that offer them.
- **Low-power mode for discs** helps small computers such as a Raspberry Pi, at a small cost in quality.
- **Run Blu-ray Java menus (BD-J)** shows menus written in Java. It needs Java 8 or newer installed on the server, and runs code from the disc in a boxed-in process, so it starts off. With it off, these discs play their main feature directly.
- **Ask libbluray for a second opinion** lets an administrator have a libbluray installed on the server compare its reading of a Blu-ray with WittyBluray's. It isn't included, and it starts off.
- **DVD region** and **Blu-ray region** are for discs that check where they're being played. A Blu-ray from another region shows its own message instead of the movie, so pick the region your discs are from.
- **Parental limits** are the disc's own checks, used to choose a version of the film. They aren't a lock on the server: use [Profiles](#profiles) for that.

More: [DVDs](DVD.md), [Blu-rays](BLURAY.md).

### Library channels and WittyTV

The row is **Live TV and tuners**, and the page is called **Library channels & WittyTV**.

![The Library channels and WittyTV page in Settings](images/settings-channels.webp)
*Settings, Library channels & WittyTV.*

- **Channels from your library** run all the time, like real TV. You tune in and join the show part-way through. They're made and changed on a page of their own, **Channels** (**Open the channel list**, or **Edit channels** in the guide), with the channels suggested from your library and **Network facts**, which fills in the network and original day and time of shows.
- **Tuners and IPTV** adds tuners and internet TV lists. **Add live TV** goes a step at a time, from what you have to its channels and guide data, finding devices where it can and taking the rest by hand. No channel lists or stream addresses come with the server. Encrypted channels are shown as encrypted and are never decrypted.
- **Guide data** adds listings for tuner and IPTV channels, in XMLTV format.
- **Options** holds the guide's starting layout and colours, how far back people can pause (**Pause buffer**), the largest picture on channels and where recordings go. Each person can change the guide's look on their own device with the **Look** button on the guide.

More: [Live TV](TV.md), [Channels](CHANNELS.md).

### Consoles and cores

WittyPlay's page is called **Games & emulators**. It's a Settings page with a button that opens WittyPlay's own settings, where **Cores & emulators** has three tabs: **Consoles & cores**, **What this server plays** and **Standalone emulators**. Games run on this server and stream to whatever you're playing on.

![The Consoles and cores page in Settings](images/settings-consoles.webp)
*Settings, Games & emulators, Consoles & cores.*

- **Your consoles** shows what each console with games needs. A core is a small free program that plays a console's games. A button to install all the recommended cores appears when more than one is missing. Installing one downloads it from the libretro project's build server, after asking.
- **BIOS files** says where to put the files some consoles need, copied from a console you own. They're never downloaded for you.
- **Which version comes first** is the order of regions when a game has more than one version.
- **How games play** sets the picture quality and **Games at once**. Under **Advanced** are the internal resolution, fast-forward, rewind, run-ahead, the space for unpacked games, and the network settings for playing away from home.
- **Custom cores** and **Custom consoles** are for cores this project hasn't checked. They're off, and whoever runs the machine has to allow them first.

More: [Games](GAMES.md).

### Game PCs

Lets people play the games on any PC running Sunshine, in their browser, through this server. This feature is called WittyCouch.

![The Game PCs page in Settings](images/settings-couch.webp)
*Settings, Game PCs.*

- **This server** says whether WittyCouch Host, a separate program, is installed. Without it, people can add and pair PCs but can't play in the page.
- **Who may connect** sets who can use it. The recommended choice is **Adult profiles with no limits set**. The switches below it decide whether that covers PCs on this network, PCs over the internet, and ports other than Sunshine's usual one.
- **Streams at once** matters because each stream passes through this server.
- **Reaching browsers away from home** is the UDP port and public address. Nothing is needed at home.
- **Share a PC with this server's people** pairs a PC once, and its games become a library, with everyone's limits applied.

More: [Game PCs](GAME-RIGS.md).

### Live transcoding

What happens while someone watches a video their device can't play as it is. Your files aren't changed, and the work stops when they stop watching.

![The Live transcoding page in Settings](images/settings-transcoding.webp)
*Settings, Live transcoding.*

- **Allow direct play** sends a file untouched when the device can play it. Leave it on.
- **Maximum resolution** converts taller videos down, even ones that could play as they are. 720p is about half the work of 1080p.
- **Sound format while converting** is AAC unless a browser can't play it.
- **Hardware encoders** lists what your graphics chip can do. Every one that passes its test when the server starts is ticked until you choose, and the first ticked one that works is used. Where the chip can also decode the file, the picture stays on it from decoding to encoding, which takes a fifth of the processor time; if that fails, the same stream is decoded on the processor instead. With none ticked it's all software, which gives the best quality for the size and uses the most processor.
- **Picture quality** starts in **Easy** with **Speed**, **Balanced** and **Quality**, each saying which machines it suits. **Advanced** and **Expert** give you more to choose.

More: [Transcoding](TRANSCODING.md).

### Library transcoding

Converts the files in a library ahead of time, so they play without being converted later. It changes your files, so it starts off.

![The Library transcoding page in Settings](images/settings-library-transcoding.webp)
*Settings, Library transcoding.*

- **Before you turn this on** explains the risks. **Try it on one file** and **This whole library** can show what would happen, and change nothing.
- **How it runs on this server** keeps it out of people's way: pausing while anyone is streaming, low priority, certain hours, and how much free space to leave.
- Each library has its own recipe: **What should the files become?** and **What happens to the old file?**. Keeping the original is the default.
- **Convert new files by themselves** handles new arrivals. **This library is read-only** stops the server changing a library's files at all.
- **Originals and copies** lists what's waiting for a decision.
- **Connect your own transcode manager** links a transcode manager server you already run.

More: [Library transcoding](LIBRARY-TRANSCODING.md), [the transcode manager](TRANSCODE-MANAGER.md).

### Network

The port this server answers on at home, the number at the end of its address, such as `9797` in `http://192.168.1.20:9797`. For administrators.

- **Port** is checked as you type: free on this computer, in range, and not one browsers refuse. **Save** keeps it for the next start, and **Restart now** moves the server there and opens this page again at the new address.
- **Saved in** is the [settings.ini](CONFIG.md#the-port) it's kept in, which you can also change in any text editor.
- When the port is set somewhere stronger, such as `-listen` or Docker's published port, the page says where to change it instead.
- **What follows the port** lists what catches up by itself, such as apps on the home network and the Windows firewall rule, and what needs the new port by hand, such as bookmarks.

The last page of the setup wizard has the same, under **Change the port**. More: [The port](CONFIG.md#the-port).

### Data folder

Where the server keeps its settings, database and artwork: the folder, its size, and why it's there. **Move it** copies everything to another folder, checks the copy, and uses it from the next start. The old copy is kept until you delete it.

More: [The data folder](DATA-FOLDER.md).

### Remote access

Connecting your other devices to this server, at home or away from home. Read [Remote access](REMOTE.md) before you open anything to the internet.

![The Remote access page in Settings](images/settings-remote.webp)
*Settings, Remote access. The address is an example.*

- **Connect a device** comes first. It shows a QR code to scan with the other device, which works at home and away from home, and a code to type on a device at home. It says whether devices away from home can connect yet, and **Use this server away from home…** turns that on, after saying who is contacted.
- **Advanced and other ways in** is folded away below it, for people who want to know how, or to set up a way in of their own:
  - The status card says what really works, from where, and how you're connected now.
  - **Private connections** is how devices reach the server away from home with nothing to set up on your router. It lists the devices that may connect, and your own WittyRelay if you run one, which is optional and free.
  - **Who can connect** is one choice: **Home network only**, **Home and away, through a private network**, or **Home and away, through the internet**. Only what your choice needs is shown below it.
  - **Check from outside** proves it with your own phone.
  - **Limits for viewers away from home** sets the largest picture and the most data for each stream.
  - **People connected from outside** lists those devices, and can sign them out.
  - **Sign-in protection** shows wrong sign-ins and locked addresses.
  - **Advanced** holds the outside address, trusted reverse proxies and which networks count as home. Mistakes here can make strangers look like family.

### WittyRigs

For administrators. It's for playing demanding PC games installed on this server itself, using this machine's graphics card. Most servers don't need it. To play on other PCs, use [Game PCs](#game-pcs).

![The WittyRigs page in Settings](images/settings-wittyrigs.webp)
*Settings, WittyRigs.*

**Turn on** explains what you're agreeing to first. It uses Sunshine, a separate program you install yourself, which streams this machine's screen to whoever plays.

More: [Game PCs](GAME-RIGS.md).

## Maintenance

For administrators only.

### WittyLog

What the server records and for how long. Nothing is ever sent anywhere. The tabs are:

![The WittyLog page in Settings](images/settings-logs.webp)
*Settings, WittyLog.*

- **Viewer** reads the log as it's written.
- **What to log** sets how much each part of the server writes down. **Catch a problem** records everything for a while, then goes back to your usual settings.
- **Modules** sets the same for each module.
- **Files** shows where the logs are, with the log files themselves.
- **Crash reports** lists times the server stopped unexpectedly. A notice appears on every Settings page until you've looked.
- **Download logs** makes a ZIP. Leave **Sanitize for sharing** on for anything you send to someone else.

More: [Logging](LOGGING.md).

### WittyDiagnoser

The disk diagnoser. It checks your discs and your drives, and changes nothing.

![The WittyDiagnoser page in Settings](images/settings-diagnoser.webp)
*Settings, WittyDiagnoser.*

- **A disc** checks a disc image, or a folder holding `VIDEO_TS` or `BDMV`. **Press every menu button** finds buttons that lead nowhere. **Check for damaged or unreadable sectors** reads the whole disc.
- **Storage** checks free space, drive health and read speed for the server's folders.

It never gets around copy protection. To fix the server's own data, use [Repair](#repair).

More: [WittyDiagnoser](DIAGNOSER.md).

### Backup

A ZIP of your data and metadata, for when something goes wrong or you move to another machine. Your media files are never in a backup, and neither are modules, game cores, BIOS files, logs or sign-ins.

![The Backup page in Settings](images/settings-backup.webp)
*Settings, Backup.*

- **What to include**, **Protect it with a password** and **Make the backup** make one now. A password encrypts it, and everything comes back, including API keys.
- **Backups on this server** can be downloaded. Download one to keep it on another drive.
- **Back up by itself** makes one on a schedule.
- **Restore a backup** brings one back, from this server or from a file.

More: [Backup](BACKUP.md).

### Repair

Finds and fixes problems with your metadata, the database, modules and this install. It only looks until you press a fix, and a safety copy is made first. It never changes or removes your media files.

![The Repair page in Settings](images/settings-repair.webp)
*Settings, Repair.*

- **Check and fix** runs the checks and shows what it found. **Moved a drive?** changes where the server looks when a library's folder has moved, and keeps everything it knows about those titles.
- **Metadata files** is for editing what the server knows about a title by hand.

If the server won't start, the same checks are on the command line. See [Repair](REPAIR.md) and [The metadata folder](METADATA-FOLDER.md).

### Reset

The page is called **Reset this server**. It puts the server back the way it was first installed, for everyone who uses it.

![The Reset page in Settings](images/settings-reset.webp)
*Settings, Reset.*

Accounts, library lists, watch progress, settings, API keys, game saves and installed modules go away. Your media files, the program and its config file stay. Read the page's own list first.

- **Keep a copy** (recommended) moves it all into a folder you can bring back from this page.
- **Delete everything for good** also deletes earlier copies and any backups kept on this server. It can't be undone.

It asks for your password, and for you to type `RESET`. Make a [backup](#backup) first.

## From modules

Some modules add a settings page of their own. It appears in the menu under **From modules**, once the module is on your server. See [Modules and the store](MODULE-STORE.md).

## Help and about

For everyone. **Help** opens these guides, built into the server, so they work with no internet. **Licences** opens the licences part of About.

### About

For everyone: the version, the modules inside this server, the license, every kind of file it takes, and third-party licenses.

![The About page in Settings](images/settings-about.webp)
*Settings, About.*

For administrators, also:

- **Updates**: **Check now**; what's new in every version since yours; **Update now**, **Download the installer** or, in Docker, the commands that update the container, depending on how the server was installed; and **Check for updates automatically**. Twice a day the server asks GitHub for its list of releases and shows a dot on Settings when there's a newer one. Nothing about you or your library is sent, and nothing installs without you.
- **This server**: the addresses to open it on other devices at home, the system, hardware video and the data folder.

More: [Supported formats](SUPPORTED-FORMATS.md).

### Legal

Terms of use, who's responsible for what, what leaves this server, and the notices the law or a license asks for. Administrators can add **Your notice** and a **Contact** for people using this server.

![The Legal page in Settings](images/settings-legal.webp)
*Settings, Legal.*

---

<sub>WittyMediaServer documentation</sub>
