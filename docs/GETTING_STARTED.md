# Getting started

This guide takes you from nothing to a movie playing on your screen. On Windows and on a Mac you won't need the command line.

- [What you need](#what-you-need)
- [Install it and start it](#install-it-and-start-it)
- [What first-time setup asks](#what-first-time-setup-asks)
- [Finding your way around](#finding-your-way-around)
- [Put your files in order](#put-your-files-in-order)
- [Add your first library](#add-your-first-library)
- [Play your first movie](#play-your-first-movie)
- [Posters and descriptions](#posters-and-descriptions)
- [Watch on other devices](#watch-on-other-devices)
- [Add the family](#add-the-family)
- [Words you'll see](#words-youll-see)
- [Where next](#where-next)

## What you need

- **A computer that stays on while you watch.** Windows 10 or 11, macOS 11 or newer, Linux, FreeBSD 14 or newer, or a NAS that runs Docker.
- **Your media.** Movies and shows in nearly any format, music, books, or images of DVDs and Blu-rays you own. [Supported formats](SUPPORTED-FORMATS.md) has the full list. Encrypted discs are refused, with a plain message.
- **A web browser** on whatever you watch on, or the WittyMediaClient app.

FFmpeg, the program that converts video, comes with the download. So does the database. There's nothing else to install.

## Install it and start it

There is no download of the Rust version yet. Until there is one, build it from source: see [Build and run](../CONTRIBUTING.md#build-and-run).

Once it runs, open `http://localhost:9797` in a browser on that computer, or `http://<the server's address>:9797` from another. Setup starts by itself.

**If a Mac won't open the program** because it can't check who made it: open it once, then open **System Settings → Privacy & Security**, scroll down, click **Open Anyway**, then **Open**. ([Apple's steps](https://support.apple.com/en-us/102445).)

## What first-time setup asks

Setup happens in a browser, in seven steps listed beside the page. Each asks one thing with the usual answer already chosen, so you can press the big button on every page. Answers are saved as you go, so you can stop and carry on another day.

1. **Welcome.** Press **Get started**, or **Advanced setup**, or restore from a [backup](BACKUP.md).
2. **Account.** A name, a password, and if you like the server's name. Keep the password safe: [forgetting it is hard to undo](ACCOUNTS.md#if-you-forget-your-password).
3. **People.** Give everyone their own account, now or later.
4. **Modules.** Movies, shows and music work already. Tick what else you want, such as live TV, games or discs.
5. **Media.** A kind of media and the folder it is in, then **Add a library**. Add as many as you like.
6. **Look.** How everyone's Home starts out.
7. **Ready.** Connect a device, or start watching.

**Advanced setup** asks more: language and time zone, the data folder, posters, lyrics, the home network, two-step sign-in and so on, a page at a time.

**With a remote or the keyboard.** The arrows reach everything, and OK presses it. Back goes back a page.

### If it asks for a setup code

On the computer running the server, setup doesn't ask for one. From any other device it does, so nobody else on your network can claim the server first. The code is on the server's console when it starts (`docker logs wittymediaserver`, or `journalctl -u wittymediaserver` on Linux), and in `setup-code.txt` in the data folder. See [Setting up from another device](ACCOUNTS.md#setting-up-from-another-device).

## Finding your way around

![Search: one box for every library, results grouped by kind, here shows and episodes](images/search.webp)
*One search across every library. Openly licensed and public-domain media, credited in [the list](images/CREDITS.md).*

What you see depends on the look you chose. Some looks have a bar along the top, some a menu down the side, and some both. Each look works on a TV, a phone, a tablet and a computer.

- **The menu** holds Home, your libraries, Search and the modules' pages. An administrator chooses what's in it under **Settings → Pages & menu**. See [Pages and the menu](PAGES.md).
- **Your picture** at the top right opens your account menu: **Settings**, **Help**, **Sign in a TV**, **TV mode**, **Switch profile** and **Sign out**. On a TV or a phone, the same things are under **You**.
- **The activity button** at the top shows scans, conversions and other work in progress. See [Background tasks](TASKS.md).

To change the look or theme for yourself, open **Settings → Appearance**. An administrator can require one for everyone. See [Themes](THEMES.md).

## Put your files in order

The server finds videos in any folder layout, but a tidy one gets the right titles and posters. Keep movies and shows in separate folders. Put the year after a movie's title. Number episodes like `S02E01`:

```
Movies/
  The Long Harbour (2001)/The Long Harbour (2001).mkv
  Paper Lanterns (2014).mp4
TV Shows/
  Night Ferry/
    Season 02/
      Night Ferry - S02E01 - The Crossing.mkv
```

[Libraries](LIBRARIES.md#how-to-lay-out-and-name-your-files) covers every kind of media.

## Add your first library

A library is one or more folders of one kind of media. Setup offers this. Later, use **Settings → Libraries → Add a library**.

1. Choose the **Kind**, such as **Movies**.
2. Press **Choose a folder**, open the folder on the server's computer, and press **Choose this folder**. You can also type the folder's full path.
3. Change the **Name** if you like.
4. Press **Add a library**.

Scanning starts in the background. Titles appear as they're found, and posters and descriptions follow. The activity button shows how it's going.

## Play your first movie

![The first-time setup guide inside the app](images/help-setup-guide.webp)
*This guide, and every other, is in the app under Help.*

![A movie's page, with its poster, plot and a Play button](images/film-page.webp)
*A movie's page. [Sintel](https://durian.blender.org/), Blender Foundation, [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/).*

1. Open **Home**, or your library from the menu, and choose a poster.
2. Press **Play**. If you've watched some of it, you'll see **Resume from** and the time, with **Play from start** beside it.

For a disc image, **Play** starts it like a disc player, with its real menu. See [DVDs](DVD.md) and [Blu-rays](BLURAY.md).

| Key | What it does |
|---|---|
| `Space` | Pause and play |
| `←` `→` | Back or forward 10 seconds |
| `↑` `↓` | Volume |
| `f` | Full screen |
| `m` | Mute |

A TV remote or a game controller works too. [Watching and listening](PLAYING.md) has everything the player does. If it doesn't play, see [Troubleshooting](TROUBLESHOOTING.md).

## Posters and descriptions

Movies and shows get details with no key. For better matches and more artwork, add a free TMDB or TheTVDB key under **Settings → Metadata agents**, then press **Refresh** on a title. If a title is wrong, press **Edit** on its page, or use **Fix matches**. See [Where details come from](METADATA.md).

## Watch on other devices

**At home.** Any phone, tablet, computer or TV browser on your home network can open the server.

1. Find the address. It's on the last page of setup, and in **Settings → About**. It looks like `http://192.168.1.20:9797`.
2. Type it into the browser on the other device.
3. If it doesn't load, the server's firewall may be in the way. See [Troubleshooting](TROUBLESHOOTING.md#connecting).

**The app.** WittyMediaClient is for Windows, macOS, Linux, FreeBSD, Plasma Bigscreen, Android, Android TV, iPhone, iPad and Apple TV. This server needs version 0.7.0 or newer of it. It finds your server at home by itself. To connect it, open **Connect a device** in Settings, press **Show a code**, and type the code into the app. See [Apps and devices](APPS.md#connect-a-device).

**Away from home.** Your server answers only at home until you choose a way in. The easiest is **Use this server away from home**: turn it on in **Settings → Remote access**, and **Connect a device** then shows a QR code as well: a device that scans it joins at home or away from home, with nothing to set up on your router. See [Remote access](REMOTE.md).

## Add the family

Under **Settings → People and parental limits**, add an **Adult**, **Kids** or **Guest** profile for each person. Everyone keeps their own progress. A Kids profile only shows titles up to the age you choose. See [Accounts and profiles](ACCOUNTS.md) and [Profiles and parental controls](PROFILES.md).

## Words you'll see

| Word | What it means |
|---|---|
| **Library** | One or more folders of one kind of media |
| **Scan** | The server looking through a library's folders for new or changed files |
| **Look** | The layout: where the menu sits and how pages are arranged |
| **Theme** | The colours |
| **Module** | A part you can add or remove, such as disc menus or games. Each is its own project, with its own updates |
| **Direct play** | The file is sent as it is, with nothing converted |
| **Transcoding** | Converting a video as it plays, so a device can play it |
| **Disc image** | One file holding a whole disc, usually an `.iso` |
| **NFO** | A small text file beside a video, with its title, plot and year |

## Where next

- [Libraries](LIBRARIES.md): every kind of library, and how to name your files
- [Accounts and profiles](ACCOUNTS.md): people, passwords and limits
- [Themes](THEMES.md): looks, themes and making your own
- [Modules and the store](MODULE-STORE.md): adding discs, games, photos and more
- [Remote access](REMOTE.md): using your server away from home
- [Backup and restore](BACKUP.md): keeping your server safe
- [Troubleshooting](TROUBLESHOOTING.md): when something goes wrong

All of these are in the app too: open your account menu and choose **Help**.

---

<sub>WittyMediaServer documentation</sub>
