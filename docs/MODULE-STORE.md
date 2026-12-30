# Modules and the store

Modules are the parts of WittyMediaServer you can add and take away. This guide helps you choose them, keep them up to date, fix them when they fail, and decide how far to trust them.

- [What a module is](#what-a-module-is)
- [Every module and what it adds](#every-module-and-what-it-adds)
- [Finding and adding a module](#finding-and-adding-a-module)
- [Turning off and removing](#turning-off-and-removing)
- [Updating](#updating)
- [Automatic updates](#automatic-updates)
- [Choosing a version, pinning and going back](#choosing-a-version-pinning-and-going-back)
- [When something goes wrong](#when-something-goes-wrong)
- [What limits a module](#what-limits-a-module)
- [Other stores](#other-stores)
- [Using someone's fork](#using-someones-fork)

## What a module is

A module adds something your server can do, such as playing DVD menus or streaming console games. Each one is a project of its own, with its own version, its own database and its own updates. Modules arrive as signed downloads while the server keeps running. You never need to restart for one.

The server works with very few of them, so you only add what you want. Taking a module away leaves your media, watch history and settings as they are. **Remove** asks whether to keep the module's own data, such as its saves or settings, for when you add it again.

Only administrators can add, update or remove modules. Everything is in **Settings → Module store**, on three tabs:

- **Installed:** what's on this server. Anything that needs a look is listed first, with what to do, and **What's new in your modules** opens the latest from each.
- **Browse:** everything the store offers, by what it's for, with search. Each card says what the module does in one sentence, how big it is, what it asks for, and whether it works on this server.
- **Updates:** whether the server looks for updates and installs them by itself, **Check now**, **Update All Modules**, and what each waiting update brings.

If a part of the store can't be shown (a store's list this server can't read, say), that part says so in plain words with **Try again**. Your modules, Settings and every other page keep working.

**Modules for 0.9.5 and newer use Module API 7.** That's the only kind this server runs, and only modules made for 0.9.5-alpha or newer. A module made for an older server can't run here, and isn't offered.

**A module made for an older server is turned off until it's updated.** Each module says which servers it was made for. One made for an older WittyMediaServer doesn't run here and isn't offered. If it's already installed, it's turned off and nothing it saved is lost: **Settings → Module store** says **Needs an update**, with **Update**, or **Not ready yet** when there's no version for this server yet, and its own pages say the same.

## Every module and what it adds

"Without it" says what you lose. Whatever is missing, the rest of the server carries on, and a page that needs a missing module says so. If you're an administrator, it offers an **Add** button.

### Parts of the server

These are in the store so that someone who only wants music can leave films out. They update with the server, and removing one doesn't free any disk space.

| Module | What it adds | Without it |
|---|---|---|
| **WittyVideo** | Films, TV shows, anime and home videos, with posters, plots and continue watching | You can't make libraries of those kinds |
| **WittyChannels** | Creator videos, music videos and concerts, grouped by who made them | You can't make those libraries |
| **WittyShorts** | Vertical videos in a feed you swipe through | You can't make a shorts library |
| **WittyAudio** | Music, audiobooks that remember your place, and internet radio | You can't make those libraries, except music if WittyCD is here |
| **WittyPodcasts** | Podcasts you follow, downloaded for you | You can't make a podcast library |

### Discs

| Module | What it adds | Without it |
|---|---|---|
| **WittyDVD** | DVD images and VIDEO_TS folders with their real menus, chapters, angles and subtitles | A DVD stays listed and waits. It can't be played, and the next scan after you add the module fills in its details |
| **WittyBluray** | Blu-ray images and BDMV folders with their menus, including 4K and HDR discs | The same, for Blu-rays |
| **WittyCD** | Audio CD images played as one gapless disc, with their tracks and CD-TEXT, in a CD player | CD images can't be read. Other music is unaffected |
| **WittyDisc** | Reads disc images without mounting them | Nothing to decide: it comes inside WittyDVD and WittyBluray |

A discs library needs any one of WittyDVD, WittyBluray or WittyCD. Encrypted discs are refused with a clear message whichever you have. WittyBluray has been tested on custom-authored discs, so retail discs may show problems not seen yet, and discs with Java menus need a Java you install yourself: see [Blu-rays](BLURAY.md).

### Reading

| Module | What it adds | Without it |
|---|---|---|
| **WittyEbook** | EPUB books with book view, typography and study tools | EPUB books don't open |
| **WittyPDF** | PDFs with selectable text, zoom, outline, thumbnails and search | PDFs don't open |
| **WittyComics** | Comics and manga: pages, spreads, vertical strips, either reading direction | Comics don't open |
| **WittyInk** | Highlights, notes, definitions, citations and handwriting, for all three readers | It comes with whichever reader you add, and stays |

A books library needs any one of the three readers. A book opens only if the reader for its format is here.

### Photos

| Module | What it adds | Without it |
|---|---|---|
| **WittyPhotos** | Reads when a photo was taken, with what camera and where, its size, and the preview inside a RAW file | You can't make a photo library. If its version stops working, a scan carries on, and photos have only what their files say on the outside |

### Live TV

| Module | What it adds | Without it |
|---|---|---|
| **WittyTuner** | Live TV and recording from network tuners, IPTV playlists, capture cards and more. Encrypted channels are refused | Tuners and IPTV aren't available. Channels you build from your own libraries are part of the server, and they keep working |

IPTV has been tested with local streams and network tuners only against stand-ins. SAT>IP, DVB and capture cards haven't been tried on real hardware. See [Channels and live TV](CHANNELS.md).

### Games

| Module | What it adds | Without it |
|---|---|---|
| **WittyPlay** | Console games streamed to a browser or an app, with every controller and a touch layout editor. Bring your own games, and add cores in **Settings → Games & emulators → Consoles & cores** | You can't make a games library, and one you already have is left as it is |
| **WittyCouch** | Plays the games on any PC running Sunshine, in your browser. WittyCouch Host comes with it | No game PCs on this server |
| **WittyCouch Host** | A separate program (AGPL-3.0-or-later, with Moonlight-derived parts under GPL-3.0) that carries WittyCouch's game streams | WittyCouch can find and pair with PCs, but can't play in the page |
| **WittyRigs** | An advanced option, off until you turn it on: hosts demanding PC games on your server's own hardware, using a Sunshine you install yourself | Nothing most servers need. It's built on WittyCouch, which comes with it |

WittyCouch Host has no build for FreeBSD, so WittyCouch and WittyRigs say so there in place of **Add**. Real games on real gaming PCs haven't been tried yet. See [Games](GAMES.md) and [Game PCs](GAME-RIGS.md).

### Listening and system

| Module | What it adds | Without it |
|---|---|---|
| **WittyVisualizer** | Light shows that follow the music, full screen. Off until each person turns it on, after a notice about flashing | The audio player has no light shows |
| **WittyStats** | A statistics screen you arrange yourself, with charts, tables and exports | No such screen. The server still collects its numbers, and apps can still read them |
| **WittyIntegratedFileBrowser** | Click through the server's folders wherever a folder is asked for, where you can also make a new folder for a library once an administrator turns off Read-only in Settings, Files, and a file manager, Files. Files is always read-only | You type a folder's path by hand, or use the computer's own folder window at the server |
| **WittyModule** | The tool people use to make modules | Nothing to decide: it comes inside the modules built with it |

## Finding and adding a module

![The module store: a grid of modules with their icons](images/module-store.webp)
*The module store, from the module catalogue.*

![A module's own page in the store](images/store-module.webp)
*A module's page in the store.*

1. Open **Settings → Module store**, and choose **Browse**.
2. Type in the search box, or use the category buttons. Every word you type has to match the name, description, category or publisher, so "blu ray" finds Blu-ray.
3. Narrow it down if you want, under **More filters**: **Publisher**, **Platform**, **Kind** (helper, web bundle, program or library) and **Status** (stable, beta, experimental or incomplete). These stay in the page's address, so Back returns you to the same results. Parts that come with other modules aren't on the shelves; searching for one finds it.
4. Open a module to read its page: what it does, what's new, what it asks for, its licence, which servers it fits, and what an update can change. **What this adds** lists its pages in every app, its menu entries, its sections in Settings, its steps in first-time setup, the kinds of library it handles, how many kinds of request it answers and who may make them, and whether it keeps a database of its own. Before you install, this comes from the catalogue; once it's installed, from the copy on the server, which also says who may call each kind of request.
5. Press **Install**.

If the module is built on others, a dialog lists them in order and asks first: press **Install 2 modules**, or however many it says. You'll see **Downloading**, **Checking the signature** and **Installing**, and then it's ready. If something it's built on fails, the module isn't attempted.

You can also add a module from where you need it: adding a library shows which kinds need a module, and a page missing its module has its own button.

Opening the store doesn't look for new versions. It shows what the last check found, and a check happens when you press **Check now** on **Updates**, or by itself if you allow that. The server looks at most once a minute, however often it's pressed. The one thing a page can fetch is a module's icon or screenshots, and the server does that itself.

### What the labels mean

| Label | What it means |
|---|---|
| **Installed** | It's here and working |
| **Update available** | A newer version fits this server |
| **Needs a look** | Something's wrong. Open it to see what, and what to try |
| **Pinned** | You've kept it on this version on purpose |
| **Turned off** | It's on this server, and not in use: you turned it off, or it kept failing here and the server stopped using it (its card says which, and what to try) |
| **Other publisher** | This is someone's fork, not the official module |
| **Third-party** | It comes from a store you added |
| **Works on this server** | It can be installed here |
| **Needs an update** | The version you have was made for an older WittyMediaServer, so it's turned off. Update it: nothing it saved is lost |
| **Not ready yet** | The version you have was made for an older WittyMediaServer, and there's no version for this one yet. It's turned off, nothing it saved is lost, and you'll be told when it's ready |
| **Not available yet** | There's no version of it for this server yet, when the server last looked. The page says when that was, with **Check now** |
| **Nothing to install yet** | No version has been released |
| **Comes with other modules** | There's nothing to install on its own |
| **Not for this system** | It has no version for this kind of computer |
| **Needs a newer server** | Update this server first, from **Settings → About** |
| **Withdrawn** | Its publisher took this version back. The card says why and what to do |
| **Can't be read** | The store's entry for it isn't in a form this server understands |
| **In development** | A module this server doesn't know. It can only be installed from a file (see [Installing from a file](#installing-from-a-file)) |
| **Beta** | Its publisher says it's nearly finished |
| **Experimental** | Its publisher says it may change a lot or break. Its page shows the publisher's note. Installing it needs an override |
| **Incomplete** | Its publisher says parts are missing. Its page shows what. Installing it needs an override |
| **Overridden** | It was installed past a rule that would normally stop it. Its page and its row in **Settings → Module store** say which rules, who accepted them and when |
| **Needs your go-ahead** | A version was downloaded and checked, and then turned out to need an override. Nothing changed until you say yes |

## Turning off and removing

Both are on a module's page in the store, under **Manage**. **Remove** is also on the module's row in **Settings → Module store**.

- **Turn off** keeps the module on this server and stops using it. **Turn on** brings it straight back, with nothing to download.
- **Remove** deletes the versions that were downloaded. You can add it back any time. A part of the server stays on disk, and only its row has **Remove**.

Neither touches your files, watch history or settings. Both are refused while a library or another module needs it, and the message names them. The modules listed under **What other modules are built on** stay, because others are built on them.

## Updating

- **One module:** press **Update** on its row, or open it and press **Update to** with the version.
- **All of them:** press **Update All Modules** on **Updates**. What others are built on goes first. One failure doesn't stop the rest. **What the updates bring** lists each one's notes.
- **To look for new versions now:** press **Check now** on **Updates**.

Update All shows each module's progress and ends with a summary, which stays until you press **Dismiss**, even across a restart. It skips these, and says why:

- A module you've **pinned**.
- A module from **another publisher**, whose versions you choose yourself.
- A version that was **taken out of use before**, by you or because it kept failing. It won't come back unless you choose it.

**Take these updates back**, on the summary, returns each module to the version it was on. An older version may lack security fixes, so it asks for your password. The versions it took back aren't installed automatically again.

Every update is signed, and the server installs only what it can verify. It installs beside the version in use and takes effect with no restart. If it fails, what you had keeps running.

## Automatic updates

On the **Updates** tab of **Settings → Module store**:

- **Look for updates automatically** looks online twice a day, and far sooner while a module waits for a version made for this server or setup after an update waits: after 15 minutes, then 15, 30, 60 and every 2 hours until one is out. Until you set it, it follows the server's own update check. When it's off, the server only looks when you press **Check now**.
- **Install updates automatically** installs what the check finds, if it works with this server. It's off to begin with. A version that fails is taken back out by itself. Pinned modules and forks are left alone.

Each module that updates on its own also has **Update this module by itself** when you open its row. Turn that off and the module still looks for new versions and shows them, and waits for you to install them.

If GitHub asks your network to wait, the page says until when, and everything keeps working as it is.

## Choosing a version, pinning and going back

Open a module’s row on the **Installed** tab of **Settings → Module store**.

- **Versions** lists every version the last check knew of, newest first, with its notes. One that doesn't fit this server shows why, and can't be chosen. Press **Install** or **Switch to this** on the one you want.
- **Pin this version** keeps it where it is. **Unpin** lets automatic updates move it again.
- **Go back to the latest**, or **Return to latest** in the versions list, ends a pin and moves to the newest version that fits.
- **Go back to version** with a number stops using this version and returns to the last one. If there's no earlier version here, the button says **Stop using this version**, and the module won't work until you install another.

Choosing an older version warns you first, then asks for your password, because it may lack security fixes. It's then pinned, so an automatic update doesn't undo your choice. A version already on the server is switched to with no download, so going back works offline.

### What happens without you

- **A version keeps failing.** After three failures it's taken out of use, and the previous version takes over. Failures within two minutes of each other count as one: a helper that crashes takes the calls waiting on it down too. A helper that's slow to start, as on a very busy computer, is given a second start with twice as long (90 seconds) before that counts. If there's no previous version to go back to, it **rests** for 10 minutes instead of going out of use: discs and the other parts that need it say so, and when it'll be tried again, rather than waiting. A restart tries it straight away. For a part that runs in the browser, three reports within a day from an administrator's browser count. A bad file that a module refuses isn't a failure; an answer that breaks the rules counts every time.
- **Its files change.** The server checks a module's files against their signature each time it starts one. If they've changed, that version goes out of use at once.
- **A publisher withdraws a version.** Withdrawn because it's broken: you get a warning, and it isn't picked automatically. Withdrawn for security reasons: it can't be chosen, and it goes out of use straight away, even if pinned.
- **A server update leaves a module behind.** A module made for the older server is turned off, and nothing it saved is lost. The store says **Needs an update**, with **Update**, or **Not ready yet** until a version for this server is out. Its version stays on disk.
- **Before you update the server.** When a newer server would turn modules off, **Settings → About** lists them under **Before you update**, each with the version made for the newer server, or "not ready yet". See [Updating](INSTALL.md#updating).

## When something goes wrong

Each failure says what happened and has a button for the rest: **What to do**, with steps to try. **Show details** has the exact words behind it and the module's own log lines, and **Copy details** copies all of it for anyone helping you.

| What it says | What to do |
|---|---|
| The signature doesn't check out | Try again: a damaged download usually goes away. If it keeps happening, tell whoever publishes the module, and don't look for another copy elsewhere |
| The package is damaged | Try again. If it keeps happening, tell the publisher |
| The download didn't work | Check that this server can reach the internet, or try again later |
| The disk is full | Free some space on the disk that holds the server's data folder, then install it again |
| *The module's name* needs an update | It was made for an older WittyMediaServer, so it's turned off. Nothing you've saved in it is lost. Update it in **Settings → Module store**. If there's no version for this server yet, it's back as soon as there is, and you get a notification |
| The list couldn't be read | Nothing changed, and the last list this server could read is still used. Check again later. If it keeps happening, update this server, or tell whoever runs that store |
| Needs a newer server | Update this server in **Settings → About**, or choose an older version of the module if one fits |
| Nothing to install | Check for updates. If the module doesn't list this kind of computer, its publisher would need to build for it |
| The module's program wouldn't run | Try again, as a virus scanner can hold a new program the first time. If the data folder is on a network share or a disk that doesn't allow programs to run, move it or change that |
| The store's description doesn't match the module | Check for updates in case the list has been corrected. If it keeps happening, tell the publisher |
| This version was taken back | Check for updates, and install the newest version |
| The store's signing key has changed | See [If a store's key changes](#if-a-stores-key-changes) |

Nothing that fails changes what was running before.

**To read a module's log,** press **Show log** on its row or its page. Tokens and passwords are taken out before it reaches the page. **Logging** beside it opens **Settings → WittyLog**, where you can ask that module for more detail: see [Logs](LOGGING.md). Where the repair tools can help, a failure links to them: see [Repair](REPAIR.md).

## What limits a module

A module is code running on your server, so it's worth knowing what stops it and what doesn't.

**What it can always read.** A module's program can read what the server's account can read, on every system. That may include your media and the server's database. It reads media wherever that is, so this is the one limit no system here gives.

**What a part in the browser can do.** A reader or any other web part runs in the browser of whoever is using it, with their access, including yours as an administrator. The server can't limit that. Signing is what protects you here, so this matters most for a module from another publisher.

**What stays out of a module's hands.** The server decides who may see what, so a module can't show a title an account isn't allowed to see. Encrypted media stays refused whatever a module says: the server checks for itself, and no module gets a way around that.

### The sandbox on each system

The server starts each module's program with these limits:

| Limit | Linux | Windows | macOS | FreeBSD |
|---|---|---|---|---|
| Small environment and a soft memory limit | Yes | Yes | Yes | Yes |
| Hard memory limit | Yes | Yes | No | Yes |
| Can't write to or create files | Yes | Yes | Yes | Can't write into a file. **Can still delete and rename them** |
| No network | Yes, on 64-bit | No | Yes | Yes |
| Can't start other programs | No | Yes | Yes | Yes |
| Can't change who may use a file, or reach into another process | Yes, on 64-bit | Yes | Mostly | **No** |
| Can't signal your other programs | Where the system allows | Yes | Yes | **No** |
| Stops when the server stops | Yes | Yes | When its pipe closes | When its pipe closes |

Settings, Module store and the store say what your system does, wherever it's short of a full sandbox.

**On a Mac** that's Apple's own sandbox. It's checked before it's relied on, and if an official module's helper won't start in it, it starts without it and the page says so. A module from another publisher never starts without it. It was tried on a real Mac (macOS 27) in November 2026. WittyPlay's helper runs outside it: a Mac can't start one sandbox inside another, and WittyPlay puts each game in a stricter sandbox of its own, with no network, no other programs and nothing to write but its saves.

**On FreeBSD these are limits, not a sandbox.** FreeBSD can only really box a program in with an administrator's help. They were tried from inside a helper in a FreeBSD 15.1 virtual machine. If the server runs as root, a helper also goes in a jail, with no network and no sight of other programs, but being root it can change any file, so run it as an ordinary account if you can.

On Linux some of this depends on the system. The limit on writing needs a kernel with Landlock (5.13 or newer, with it turned on), and emptying a file is only blocked from kernel 6.2. Containers often refuse the separate network and process view, and an official module then runs without those, keeping its other limits. On 32-bit Linux there's no filter on system calls, so the "64-bit" rows above don't apply.

### What a module can ask for

A module's page lists these under **What it asks for**. A module can't grant them to itself: the server has its own short list of which official modules may have each, and a fork gets none.

| It asks for | What that means | Who may have it |
|---|---|---|
| **The network** | It can connect to other computers, on your network or the internet | WittyTuner, WittyPlay, WittyCouch, WittyRigs |
| **Other programs** | It can start other programs on this server, such as FFmpeg | WittyTuner, WittyPlay, WittyCouch, WittyRigs, WittyBluray |
| **This machine's devices** | It can open hardware such as a TV tuner or a graphics card | WittyTuner, WittyPlay |
| **A folder of its own** | It can write to one folder this server gives it | WittyBluray, WittyPlay, WittyCouch, WittyRigs |

A module with other programs, devices or a folder of its own has fewer limits, because what it starts would be refused otherwise. On Windows it can write what the server's account can write, and with other programs it has no hard memory limit. What's left still applies.

### What a signature proves

Everything installed is signed. Before anything runs, the server checks the signature on the release's list of files, then the download's size and hash, then every file in it. It refuses links and paths that climb out of the module's folder. It checks the files again each time it starts the program.

A signature proves a file came from whoever holds that key, and that nobody changed it on the way. It doesn't prove the code is safe. This project's modules are signed with this project's key. Anything from another publisher is signed with theirs, and nobody here has reviewed it.

**What this doesn't cover.** Someone who can write to the server's data folder can also change the accounts in its database, so that folder has to be protected whatever else is done.

## Other stores

You can add a store run by someone else, and see the modules it offers beside this project's. This is someone else's code running on your server, so only do it for someone you trust.

**Read this before you add one:**

- Nobody at this project has reviewed anything in it.
- Whoever runs the store holds its signing key, not this project. If that key leaks, or its owner turns, this server can't tell.
- A module from it can read what this server's account can read. A web part runs in the browser of whoever uses it, including yours as an administrator.
- What a fork can do depends on your system: see [Using someone's fork](#using-someones-fork).

### Adding a store

1. Open **Settings → Module store → Other stores**.
2. Under **Add a store**, enter the **Address** of its `catalog.json`, which starts with `https://`. Get this from whoever runs the store.
3. Paste **The store's public key** if the owner gave you one. This is better, because then even the first answer doesn't have to be taken on trust. Otherwise the server shows the key the store itself offers, for you to check. A store that offers none needs its owner's key.
4. Tick **Allow an address on my own network** only for a store you run yourself. It asks for your password, as what comes back says what's listening there. Without the tick, an address on this machine or your own network is refused. With it, this one store may also use plain `http`.
5. Press **Look at this store**. Nothing is kept yet. You'll see the warning, what it offers and the key's fingerprint.
6. Compare the fingerprint with the store's owner, somewhere other than the store itself.
7. Tick **I understand, and I trust whoever runs this store**, press **Add this store**, and enter your password, with your code if you use two-factor sign-in. The change is written down, with your name.

A server can have up to 16 stores.

### What the server does about it

| Rule | How it works |
|---|---|
| The key is pinned | It's fixed from the moment you add the store. Anything signed by another key is refused |
| The list is checked first | The signature is checked against the pinned key before anything in the list is read. A list that fails any check is ignored, the last good one stays, and the store says why |
| A store can't go backwards | Its list's number only goes up. An older list, or the same number with different contents, is refused |
| Where a store can be | `https` on the public internet, with no redirect that breaks that, unless you ticked the box. Link-local addresses are never allowed |
| Sizes | 8 MiB for a list, 4 KiB for a signature, 256 KiB for an icon and 2 MiB for a screenshot, enforced while reading |
| Words and pictures | Everything is shown as text, with characters that reorder or hide text taken out. Pictures are fetched and checked by this server, so a page never asks anyone else for anything |
| Labels | Every module from a store says **Third-party** wherever it appears, with the store's name and address. A module using the name of one of this project's modules is called out |
| Updates | Nothing from a store updates by itself |

### What a store can offer

| It lists | What the server does |
|---|---|
| A module this server knows | A fork, with a fork's warning, key and limits. You choose it module by module |
| WittyTuner | **Refused:** it can't be replaced |
| A wholly new kind of module | Shown as **In development**. It can't be installed yet |

To use a store's version of a module, open it in the store and press **Use this fork…**. Read the warning, tick that you trust the store, press **Replace**, and enter your password. **Go back to the official version** on the same page undoes it.

### Turning a store off or removing it

On **Other stores**, the switch on a store's card turns it off. It isn't fetched or listed any more, nothing new can be installed from it, and what's installed from it stays until you remove it. **Remove store** forgets the store and its key, and first puts anything using it back to the official version. **Check now** looks at that one store.

### If a store's key changes

The store shows a loud refusal, and nothing from it can be installed. Someone may have taken the store over, or its owner may have changed their key.

1. Ask the store's owner, somewhere other than the store itself, whether they changed it.
2. If they did, remove the store and add it again, and compare the new fingerprint with what they tell you.
3. If you can't reach them, leave it or remove the store. What's installed from it keeps its own signature check.

There's no button to accept a new key, on purpose.

## Using someone's fork

A fork is someone's own version of a module. Choosing one replaces that module on this server, and everything else treats it as that module.

1. On **Settings → Module store**, open the module's row and then **Advanced**.
2. Under **Use someone's fork of this module**, enter the **Repository**, such as `someone/WittyDVD`, and **The publisher's public key**.
3. Press **Check**. Nothing changes yet. Read the warning and the key's fingerprint, and check the fingerprint with the publisher, somewhere other than where you got the key.
4. Tick **I trust this publisher**, enter your password and press **Confirm**.

The module then shows **Other publisher** for as long as you use it. **Go back to the official version** undoes it and removes what the fork installed.

What the server holds a fork to:

| | Official module | Fork |
|---|---|---|
| Signed | With this project's key | With the key you gave, for this one module only |
| Updates | Automatic if you turned that on | Never automatic: you choose each version |
| Permissions | Those it may have | None |
| Linux | The limits above | No network at all and no changing files. If the system can't apply those, it doesn't run (kernel 6.2 or newer, 64-bit) |
| Windows | The limits above | Can't change the server's files or start programs. **It keeps its network**, so it could send what it reads over the internet |
| macOS | The limits above | Only in Apple's sandbox, never without it, and only with an override: it **can still read** what the server's account can. See below |
| FreeBSD | The limits above | Refused, from **Advanced** and from any store |
| Encrypted media | Refused | Refused: the server checks for itself |

**WittyTuner can't be replaced.** It's what refuses encrypted channels, and it handles live streams with network access, so the server couldn't tell whether a fork still did.

**On a Mac** a fork runs only inside Apple's sandbox, with no network, no other programs and nothing to write, and only after an override of the kind **less boxed in on this system**: that sandbox is deprecated by Apple and doesn't stop the fork reading your media or this server's database. If the sandbox won't start on your Mac, forks are refused. **On FreeBSD** nothing can box in a fork, so forks are refused, from **Advanced** and from any store.

### Keeping forks off a server

If you run the machine and someone else administers the server, start the server with `WITTY_NO_MODULE_FORKS=1`. **Advanced** then refuses forks, whatever an administrator asks, and at each start the server forgets any fork already chosen, including one from a store. See [Configuration](CONFIG.md).

### Custom modules

A wholly new module, rather than a replacement for one the server knows, is installed from its file: see [Installing from a file](#installing-from-a-file). In a store it's marked **In development**, and its page has **Install from a file…**.

## Installing past a rule

Some modules can't be installed the usual way: one that isn't finished, one that needs a newer server, one from a file, one this server doesn't know, one signed by a key it doesn't trust, one that would be less boxed in on this system, or one that isn't signed at all. When you try, a dialog opens instead of the install. This is an **override**: you install it anyway, knowing what you're bypassing.

The dialog names each rule being bypassed, with the server's reason, and you tick each one. It asks for your password again (and the code from your authenticator app, if you use one). The more serious it is, the more it asks:

| Severity | Rules | What it asks |
|---|---|---|
| 1 | Not finished (experimental or incomplete, or its pages failed to check) | Tick it, and your password |
| 2 | Made for a newer server than this one; installed from a file | The same, in a stronger warning |
| 3 | A module this server doesn't know; signed by a key this server doesn't trust; less boxed in on this system | Also type the module's ID |
| 4 | Not signed | The same, marked as the riskiest kind of install |

A module that's unsigned, signed by an untrusted key, new to this server or less boxed in gets **no permissions** and the strictest sandbox, except the permissions you tick in the dialog. None are ticked to start with: give only what you're sure it needs.

Some things can never be overridden, such as a module API this server doesn't speak, a module made for an older server, a version withdrawn for security reasons, a system with no sandbox for other publishers' modules, or a server started with `WITTY_NO_MODULE_FORKS=1`. Those are refused with the reason.

After an override, the module is labelled **Overridden**. Its page, and its row in **Settings → Module store**, list each rule, who accepted it and when, the version, the key's fingerprint and the permissions given. It stays on that version: **Update this module by itself** is off and can't be turned on until the override goes. Choosing a version that needs no override clears it; one that needs an override asks again.

**Remove override** goes back to the last version on this server that needed none, or, if there isn't one, takes the module off the server. Your files and history stay as they are.

A version can also turn out to need an override only once it's downloaded, for example when its own files say it's experimental. It's then held, labelled **Needs your go-ahead**: press **Review…** to see the dialog, or **Drop it** to throw it away. The version in use keeps running meanwhile.

Every override, upload, removed override and refused password is written to the **Module audit log** at the bottom of **Settings → Module store**, newest first.

## Installing from a file

On the **Installed** tab of **Settings → Module store**, **Custom modules → Install from a file…** installs a module from its release archive, for example one you built with `wittymodule`, or one its publisher sent you.

1. Choose the archive (at most 512 MB). If you have them, also choose the checksum list (usually `SHA256SUMS`) and its signature (`.sig`), and paste the publisher's public key.
2. Press **Upload and check**. A bar shows how far the upload has got.
3. The server says what it found: the module's name, ID, version, kind and status, whether it's signed and whether this server trusts the key (with the key's fingerprint), what it asks for, and anything wrong with it. If it can't be installed at all, it says why.
4. Press **Install…**. A file always needs an override (severity 2 at least, 4 if it isn't signed), so the override dialog opens. Tick, type and enter your password as it asks.

The upload is kept for 30 minutes, for you alone. **Discard**, or closing the dialog, throws it away. An unsigned file is fingerprinted when it's installed and signed with this server's own key, so a file changed afterwards is refused.

## For developers

To make a module, publish a fork or run a store, see [Making a module](MODULES.md).

---

<sub>WittyMediaServer documentation</sub>
