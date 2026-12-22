# The data folder

WittyMediaServer keeps everything it makes in one folder: your library's details, accounts, settings, artwork, modules and logs. Your films, music, photos and other media are never in it; they stay where they are.

This page says where that folder is, what each part of it is for, and how to move it.

## Where it is

On a computer you use (the Windows installer and tray app, the Mac app, a Linux desktop), first-time setup asks where to keep it, on the page after you make your account:

| Choice | Windows | macOS | Linux |
|---|---|---|---|
| **Documents** (the default) | `Documents\WittyMediaServer` | `~/Documents/WittyMediaServer` | `~/Documents/WittyMediaServer`, or the Documents folder your desktop names |
| **The install folder** | `data` in the folder you installed to | Not offered: an app can't change what's inside it | `data` beside the program, for a `.tar.gz` you unpacked |
| **Somewhere else** | Any folder you type, or choose with **Browse folders** | | |

The install folder is offered only when the server's account can write there. A copy installed for everyone, in `C:\Program Files`, usually can't, and setup says so. Install for your account only, or choose Documents. A `.deb`, `.rpm`, AppImage, Flatpak or Snap never offers it.

**Synced folders.** When a sync program keeps Documents in the cloud (OneDrive's backup of Documents, iCloud Drive's Desktop & Documents, Dropbox, Google Drive, Nextcloud and others), setup warns you and offers a folder on the computer instead. The server's database is open the whole time it runs, and a sync program copying it, or another computer changing it, can damage it. You can still choose the synced folder, but it isn't a good idea.

Setup checks each choice before it's made: that the folder is empty or new, that the server can write there, and that there's room. Choosing a place moves what the server has made so far (only a few megabytes), while it restarts, and setup carries on.

**Before setup asks,** the folder is the computer's usual place for an app's data:

| How it runs | Data folder |
|---|---|
| Windows, the app with the tray icon | `%LOCALAPPDATA%\WittyMediaServer` |
| macOS, the menu-bar app | `~/Library/Application Support/WittyMediaServer` |
| Linux or BSD, in your account | `~/.local/share/wittymediaserver`, or under `$XDG_DATA_HOME` |

**Setup doesn't ask** where the folder was set for it: the Windows service (`C:\ProgramData\WittyMediaServer`), the Linux packages' service (`/var/lib/wittymediaserver`), FreeBSD's (`/var/db/wittymediaserver`), the Mac's background service and Docker (`/config`). Neither does a server started with `--data`, `WITTY_DATA_DIR` or a `data-dir` in [config.toml](CONFIG.md): the folder you named is the one it uses.

### How the server finds it

The choice is kept in a small file, `data-location.toml`, in the folder for your account's settings:

| System | The file |
|---|---|
| Windows | `%APPDATA%\WittyMediaServer\data-location.toml` |
| macOS | `~/Library/Application Support/WittyMediaServer/data-location.toml` |
| Linux or BSD | `~/.config/wittymediaserver/data-location.toml` |

It holds the folder's full path, which choice it was and when. When the server starts, the first of these that's set decides the folder:

1. `--data` on the command line
2. the `WITTY_DATA_DIR` environment variable
3. `data-dir` in a [config file](CONFIG.md), or a `data` folder beside a portable copy's `config.toml`
4. a container's `/config`, or a package's service folder when run as root
5. `data-location.toml`
6. a `data` folder with a database in it, in the same folder as `wittymediaserver`
7. the computer's usual place, above

A folder given as a relative path, such as `--data ../data`, is worked out once from the folder the server was started in, and used as a full path from then on. The same goes for the cache, artwork, temporary video and log folders.

**If the folder isn't there,** for example on a drive that isn't plugged in, the server doesn't start, and says so: plug the drive in and start it again. It never makes a new, empty server in its place. To start again with no data instead, delete `data-location.toml`.

## What's in it

**Settings and your library.** Back these up; Settings → Backup does it for you ([Backups](BACKUP.md)).

| Name | What it is |
|---|---|
| `server.db`, `server.db-wal`, `server.db-shm` | The database: libraries, accounts, watch history and settings. The three go together |
| `config.toml` | The port, when Settings → Network saved it here. A plain file you can change by hand |
| `certs` | HTTPS certificates, for Remote access |

**Things you made or added.** Keep these.

| Name | What it is |
|---|---|
| `branding` | Your server's logo |
| `themes` | Themes you added ([Themes](THEMES.md)) |
| `bumpers`, `channel-logos` | TV bumpers and channel logos |
| `lyrics-corrections` | Lyrics you corrected |
| `metadata` | Text files for fixing titles by hand ([The metadata folder](METADATA-FOLDER.md)) |
| `recordings` | Recorded TV, when it's kept here |
| `backups` | Backups the server made |

**Modules.** `modules` holds the modules you added, and `module-data` what each one keeps for itself.

**Logs and reports.** Safe to delete, but useful when something goes wrong: `logs`, `crash`, `diagnostics` and `run`, how earlier runs ended ([Logs](LOGGING.md)). The FreeBSD service also writes `service.log`.

**Safe to delete while the server is stopped.** The server makes these again when it needs them.

| Name | What it is |
|---|---|
| `cache` | Artwork and other things downloaded or made. They're fetched or made again, which takes a while for a big library |
| `transcode` | Temporary video for players that need a file converted |

**The server's own bookkeeping.** Leave these alone: `server.lock`, `instance.lock`, `instance.pid` and `instance.json` (the running server), `setup-code.txt`, `update-withdrawn.json`, `moved-from.json`, and the `*-request.json` and `*-result.json` files of a reset, restore, repair or move that's waiting or done. `before-reset-*` folders are copies kept by a reset ([Repair](REPAIR.md)).

[Uninstalling](UNINSTALL.md#what-goes-and-what-stays) removes only names it knows as WittyMediaServer's, so anything else you keep in the folder stays.

### Keeping big or temporary files elsewhere

The cache and temporary video can live on another drive, a bigger or faster one, while the rest stays put. Set `cache-dir`, `metadata-dir` (artwork) or `transcode-dir` in [config.toml](CONFIG.md#what-you-can-set), or `WITTY_CACHE_DIR`, `WITTY_METADATA_DIR` and `WITTY_TRANSCODE_DIR`. Settings → Data folder lists them under **Kept apart**, and a move leaves them where they are.

## Moving it

**Settings → Data folder** shows where the folder is now and how big it is, and moves it:

1. Choose **Documents**, **The install folder** or **Somewhere else**. The page checks the place as you choose: room, whether the server can write there, and whether it's synced.
2. Press **Move data here**, and confirm. The server stops what it's doing (anyone watching is interrupted) and starts again.
3. While it starts, it copies everything except temporary video, then checks the copy: every file is there at the same size, and `config.toml` is the same byte for byte. The page shows how far it is.
4. Only then does it switch: `data-location.toml` names the new folder, and the server opens it.
5. The old copy stays, with a `MOVED.txt` saying where everything went. Once you're happy, **Delete old copy** removes it. That asks for your password, and deletes only what the move copied: anything else you kept in that folder stays.

If anything goes wrong before the switch (no room, a file that can't be read, a copy that doesn't match), the half-made copy is cleared, nothing changes, and the page says why. If the computer turns off in the middle, your data stays where it was. The next start says the new folder isn't empty: empty it, and move again.

The page can't move a folder set by `--data`, `WITTY_DATA_DIR`, `config.toml` or a service, and says where it was set instead. To move one of those by hand: stop the server, copy the folder, change the setting, and start it again.

In first-time setup there's nothing worth keeping in the old folder yet, so it's cleared once the copy is checked.

## Copying it to another computer

Stop the server and copy the whole folder. On the other computer, start the server with `--data` and the folder's path. Setup and Settings → Data folder only move data into an empty folder, so they won't take over a folder that already holds a server's data.

---

<sub>WittyMediaServer documentation</sub>
