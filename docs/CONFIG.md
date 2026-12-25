# Config file and folders

Set what the server has to know before it starts: its port, where it keeps its data, and a few security switches that a web page can't change.

Everyday settings are in **Settings**, and you never need a config file. Without one the server uses its defaults.

- [The port](#the-port)
- [Where the config file goes](#where-the-config-file-goes)
- [What you can set](#what-you-can-set)
- [Security switches](#security-switches)
- [Variables with no setting](#variables-with-no-setting)
- [Setting a variable for a service](#setting-a-variable-for-a-service)
- [Portable mode](#portable-mode)
- [Folders the server uses](#folders-the-server-uses)
- [Logs](#logs)
- [For developers](#for-developers)

## The port

The port is the number at the end of the server's address: `9797` in `http://192.168.1.20:9797`. Change it if another program on the computer needs 9797, or you'd rather use a port of your own. You don't need to write a config file for it.

**The easy way: Settings → Network**, for administrators. Type the new port, and it's checked as you type: a number from 1 to 65535 that nothing else on the computer is using, with a warning for ports below 1024, and a refusal for the ports browsers won't open. Save it and restart the server from the same page.

**By hand.** The port is part of `listen` in [config.toml](#where-the-config-file-goes):

```toml
listen = "[::]:8096"
```

Settings saves it in the config file the server is using. If there isn't one, it makes `config.toml` in the [data folder](#folders-the-server-uses).

From the command line, `wittymediaserver config port` says the port and what sets it, and `wittymediaserver config port 8096` saves one. Run it as the account the server runs as, or as an administrator. Installers use `--data <folder> config port --in-data 8096`, which saves it in that data folder's `config.toml`.

**What wins.** Strongest first: `--listen`, `WITTY_LISTEN`, `listen` in the config file, then `[::]:9797`. When a flag or variable sets it, Settings won't save a port that wouldn't count.

**What follows the port.** Apps on the home network find the server again by themselves: they ask on UDP port 9797, which doesn't change. Remote access keeps its own HTTPS port. A firewall of your own, a reverse proxy, a VPN address you set up, bookmarks, and devices set up by typing the address need the new port.

**Docker.** The port inside the container stays 9797, and the image sets `WITTY_LISTEN` to it. Change the first number of the published port in `docker-compose.yml`, such as `"8096:9797"`, then run `docker compose up -d`.

## Where the config file goes

The file is called `config.toml`. The server uses the first one it finds:

| Order | Where | When to use it |
|---|---|---|
| 1 | The file named by `--config <file>` or `WITTY_CONFIG`. It has to be there | Services, scripts, several servers on one machine |
| 2 | **Beside the program,** in the same folder as `wittymediaserver` | [Portable mode](#portable-mode) |
| 3 | Your own config folder, listed below | A normal install |
| 4 | FreeBSD only: `/usr/local/etc/wittymediaserver/config.toml` | System services |
| 5 | Linux and BSD: `/etc/wittymediaserver/config.toml` | System services |
| 6 | `config.toml` in the data folder | Where the server saves a port |

Your own config folder is:

| System | File |
|---|---|
| Windows | `%APPDATA%\WittyMediaServer\config.toml` |
| macOS | `~/Library/Application Support/WittyMediaServer/config.toml` |
| Linux, BSD | `~/.config/wittymediaserver/config.toml`, or under `$XDG_CONFIG_HOME` if that's set |

Only one file is read. The one in the data folder can't say where the data folder is, so `data-dir` and `portable` are refused there.

To write a starter file, and to see which file and folders are in use:

```bash
wittymediaserver config init
wittymediaserver config path
```

A wrong name in the file stops the server with a clear message, instead of being ignored.

**Packaged services and the image set the data folder themselves.** The Linux, FreeBSD and Mac services set `WITTY_DATA_DIR`, the Windows service passes `--data`, and the Docker image sets `WITTY_TRANSCODE_DIR`, `WITTY_LISTEN` and `WITTY_P2P_PORT` too. These win over the file, so `data-dir` in a config file does nothing there. See [Installing](INSTALL.md).

## What you can set

Every setting is optional. Most can be given three ways, and the strongest wins: a flag, then a variable, then the file, then the default.

| In `config.toml` | Flag | Variable | What it does, and its default |
|---|---|---|---|
| | `--config` | `WITTY_CONFIG` | The config file to use |
| `listen` | `--listen` | `WITTY_LISTEN` | The address and port. `:9797` is every network card on port 9797, and `127.0.0.1:9797` keeps it to this computer. Default: `[::]:9797` |
| `data-dir` | `--data` | `WITTY_DATA_DIR` | The server's own folder: database, settings, accounts, watch history. Default: [see below](#folders-the-server-uses) |
| `cache-dir` | `--cache-dir` | `WITTY_CACHE_DIR` | Cached files. Default: `cache` in the data folder |
| `metadata-dir` | `--metadata-dir` | `WITTY_METADATA_DIR` | Downloaded and made artwork. Default: `images` in the cache folder |
| `transcode-dir` | `--transcode-dir` | `WITTY_TRANSCODE_DIR` | Temporary video while transcoding. Put it on a fast SSD or RAM disk. Default: `transcode` in the data folder |
| `log-dir` | `--log-dir` | `WITTY_LOG_DIR` | Log files. It can also be changed in **Settings → WittyLog**. Default: `logs` in the data folder |
| `log-level` | `--log` | `WITTY_LOG` | `error`, `warn`, `info`, `debug`, `off`, or a filter such as `info,wms_http=debug`. Default: `info` |
| `ffmpeg` | `--ffmpeg` | `WITTY_FFMPEG` | Use this FFmpeg program. Default: the one that comes with the server, or the one on the path |
| `ffprobe` | `--ffprobe` | `WITTY_FFPROBE` | The same, for ffprobe |
| `max-transcodes` | `--max-transcodes` | `WITTY_MAX_TRANSCODES` | How many videos may be transcoded at once, 1 or more. Default: `4`. |
| `max-connections` | `--max-connections` | `WITTY_MAX_CONNECTIONS` | How many connections can be open at once, on every port together. One address can hold 128 of them, except this computer and trusted reverse proxies, and 64 more are kept for the home network. At least 16. Default: `2048` |
| `p2p-port` | `--p2p-port` | `WITTY_P2P_PORT` | The port for private connections away from home (**Settings → Remote access**), UDP and TCP: 0, or 1024 to 65535. Set it when the port has to be known in advance, as in a container. It wins over the one in Settings. Default: `0`, chosen when they're first turned on |
| `public-url` | `--public-url` | `WITTY_PUBLIC_URL` | The address people use from outside your home, with `http://` or `https://`. Naming it also lets devices away from home in. An address set in **Settings → Remote access** is used first |
| `memory-limit` | `--memory-limit` | `WITTY_MEMORY_LIMIT` | The most memory the server may use, such as `512M` or `2G`. **Not used yet** |
| `open-browser` | `--open-browser=false` | `WITTY_NO_BROWSER=1` | Whether to open the setup page in your browser the first time the server starts, on a desktop. Default: `true` |
| `portable` | | | Keep everything next to the program. Default: `false`. See [Portable mode](#portable-mode) |

**Not used yet** means the server reads and checks the value, and nothing acts on it.

A switch is on by itself (`--remote-access`), and `--remote-access=false` turns it off. A variable takes `1`, `true`, `yes` or `on`, and `0`, `false`, `no` or `off`. A flag or variable beats the file either way.

**Paths.** A relative path in the file is taken from the file's folder. One on the command line is taken from the folder the server was started in.

**An example:**

```toml
data-dir = "D:\\WittyMedia\\data"
metadata-dir = "E:\\Artwork"
transcode-dir = "R:\\transcode"
log-level = "info"
```

## Security switches

These are here, and not only in Settings, on purpose. Each one changes what someone with a web session can do or reach, so it's set on the machine, by whoever runs it. Each is off, or empty, until you set it.

| In `config.toml` | Flag | Variable | What it does |
|---|---|---|---|
| `setup-from-home` | `--setup-from-home` | `WITTY_SETUP_FROM_HOME` | Lets anyone on the home network make the first account without the setup code. Whoever makes the first account owns the server |
| `allow-network-paths` | `--allow-network-paths` | `WITTY_ALLOW_NETWORK_PATHS` | Lets settings changed from another device name a network share, such as `\\nas\media`, or a device path. Reaching a share signs in there with the server's own account |
| `remote-access` | `--remote-access` | `WITTY_REMOTE_ACCESS` | Allows connections from outside your home without using **Settings → Remote access**, for a server nobody can reach from a home network first. See [Remote access](REMOTE.md) |
| `import-folders` | `--import-folders` | `WITTY_IMPORT_FOLDERS` | Folders besides the libraries' own that special features can be imported from, separated as in `PATH` (`:`, or `;` on Windows). |
| `trusted-proxies` | `--trusted-proxies` | `WITTY_TRUSTED_PROXIES` | Reverse proxies whose forwarded address is believed: addresses or networks, separated by commas. Added to the ones in **Settings → Remote access** |
| `only-official-modules` | `--only-official-modules` | `WITTY_ONLY_OFFICIAL_MODULES` | Only this project's own modules may be added or run, whatever an administrator chooses. For whoever runs the computer when that is someone else. `WITTY_NO_MODULE_FORKS` below keeps other publishers' modules off too |
| `local-module-store` | `--local-module-store` | none | A folder with a signed module catalogue and its packages, offered as a module store: see [Modules from a folder](#modules-from-a-folder) |
| `local-module-store-key` | `--local-module-store-key` | none | The key that folder's catalogue is signed with (`ed25519:…`). Without it, this project's own key |
| `gaming-custom-cores` | `--gaming-custom-cores` | `WITTY_GAMING_CUSTOM_CORES` | Lets cores somebody adds be turned on in WittyPlay's settings |
| `stem-separator` | `--stem-separator` | `WITTY_STEM_SEPARATOR` | A program that splits a song into its parts for karaoke, with `{input}` and `{output}`. |

### Modules from a folder

For a computer that can't reach a store on the network, or to try modules before publishing them, a folder can be a module store. It holds `catalog.json`, its signature `catalog.json.sig`, and the packages. A package is read from the folder when the catalogue names it by a path inside the folder, or by an address ending in a file name the folder has. With the SDK's `witty` program:

```bash
witty catalog add --catalog /srv/modules/catalog.json /srv/modules/*.wmod
witty catalog sign --catalog /srv/modules/catalog.json --key store.key
```

Then put these in `config.toml` (or give the flags), with the public key `sign` printed, and restart:

```toml
local-module-store = "/srv/modules"
local-module-store-key = "ed25519:..."
```

**Settings → Modules** offers what is in it. Signatures, sizes, digests and the question of what a module may do are checked as for any store. A folder can't be named from the web app, only here, and it leaves the list when you take these lines out.

## Variables with no setting

These have no key in the file. A switch here is on only when it's exactly `1`.

| In `config.toml` | Flag | Variable | What it does |
|---|---|---|---|
| | | `WITTY_NO_MODULE_FORKS` | Keeps modules from other publishers off, whatever an administrator asks |
| | | `WMS_TUNER_COMMANDS` | `1` lets WittyTuner run a program of yours as a tuner. The program has to be where the system's programs are, such as `/usr/local/bin` or `/opt`: it runs in the module's box, which reaches no home folders. Off without it, and nothing in the web app turns it on |
| | | `WMS_TUNER_FILES` | Folders WittyTuner may read playlists, guide files and demo clips in, separated as `PATH` is on this system. It only reads them. One that isn't an absolute path to a folder that is there, is the root of a disk, or holds or is in the server's data folder is left out, with a warning in the log |
| | | `WITTY_MACHINE` | `tiny`, `small`, `roomy` or `large`: says how strong this computer is, in place of what the server works out. See [small machines](HARDWARE.md#small-machines) |
| | | `WITTY_DOCKER` | Says this is a container, so the server doesn't try to replace its own files. The image sets it |
| | | `WITTY_SUPERVISED` | Says a service manager starts the server again when it stops. The FreeBSD and Mac services set it; systemd and the Windows service are recognised by themselves |
| | | `WITTY_NO_DIALOG` | Says nobody is there to answer, so no setup page is opened |
| | | `WITTY_POINTER_FILE` | Another place for the small file that records the [data folder](DATA-FOLDER.md#how-the-server-finds-it) |
| | | `WITTY_DOCUMENTS_DIR` | Stands in for your Documents folder |

The password for [backups](BACKUP.md) can come from the environment too.

## What the server reads from the system

| Variable | What for |
|---|---|
| `APPDATA`, `LOCALAPPDATA` | Where your config and data folders are on Windows |
| `OneDrive`, `OneDriveConsumer`, `OneDriveCommercial` | Where Documents is, and whether a folder is synced, on Windows |
| `XDG_CONFIG_HOME`, `XDG_DATA_HOME` | Where your config and data folders are on Linux and BSD |
| `DISPLAY`, `WAYLAND_DISPLAY`, `SSH_CONNECTION` | Whether there's a screen to open a browser on |
| `INVOCATION_ID`, `KUBERNETES_SERVICE_HOST` | Whether systemd or Kubernetes started the server |
| `PUID`, `PGID` | In a container, only to warn that they aren't used |

## Setting a variable for a service

Where there's a key in `config.toml`, that's the simplest way. For a variable with none:

| How it runs | What to do |
|---|---|
| The tray app | Set it in your account's environment, then choose **Quit** and open the app again |
| Linux service | `sudo systemctl edit wittymediaserver`, add `[Service]` and `Environment=WITTY_NO_MODULE_FORKS=1`, save, then `sudo systemctl restart wittymediaserver` |
| FreeBSD service | `sysrc wittymediaserver_env="WITTY_NO_MODULE_FORKS=1"`, then `service wittymediaserver restart` |
| Windows service | As an administrator: `reg add HKLM\SYSTEM\CurrentControlSet\Services\WittyMediaServer /v Environment /t REG_MULTI_SZ /d WITTY_NO_MODULE_FORKS=1`, then `sc.exe stop WittyMediaServer` and `sc.exe start WittyMediaServer` |
| Mac service | Add it under `EnvironmentVariables` in `/Library/LaunchDaemons/com.wittywilla.wittymediaserver.plist`, then `sudo launchctl bootout system <that file>` and `sudo launchctl bootstrap system <that file>`. A new `.pkg` writes this file again, keeping only the data folder, so add it again after updating |
| Docker | Under `environment:` in the compose file, or `-e` with `docker run` |

## Portable mode

Portable mode keeps **everything** in one place: program, database, artwork and logs. You can run the server from a USB drive or an external disk, or keep several separate copies.

To make an unpacked copy portable, put a `config.toml` in the folder you unpacked, beside `bin`:

```toml
portable = true
data-dir = "data"
```

Or run `wittymediaserver config init --portable`. Any `config.toml` there makes a copy portable, whatever it says. The data then lives in a `data` folder beside it.

Keep a portable server on a drive that stays plugged in while it runs. [Uninstalling](UNINSTALL.md#what-goes-and-what-stays) a portable copy asks before it removes the data. Back up the whole folder to keep your libraries, accounts and watch history.

## Folders the server uses

On a desktop, first-time setup asks where to keep the data folder, and **Settings → Data folder** moves it later. [The data folder](DATA-FOLDER.md) has the details, what's in it, and the order in which the server decides.

Without a config file, and before setup has asked, the data folder is:

| How it runs | Data folder |
|---|---|
| Windows, in your account | `%LOCALAPPDATA%\WittyMediaServer` |
| Windows, as the service | `C:\ProgramData\WittyMediaServer` |
| macOS | `~/Library/Application Support/WittyMediaServer` |
| Linux or BSD, in your account | `~/.local/share/wittymediaserver`, or under `$XDG_DATA_HOME` if that's set |
| The Linux package's service | `/var/lib/wittymediaserver` |
| The FreeBSD package's service | `/var/db/wittymediaserver` |
| Docker | `/config` |

**The command line uses the same rules,** so run it as the same account, or say which folder:

- As root, on a `.deb`, `.rpm` or FreeBSD package, it uses the service's folder.
- With a copy from `install.sh`, add `--data /var/lib/wittymediaserver`.
- For the Windows service, add `--data C:\ProgramData\WittyMediaServer`, in a terminal opened with **Run as administrator**.

**One server per data folder.** Two servers can run on one computer, each with its own data folder and port (`--data` and `--listen`). Starting a second one on a folder already in use prints where the running one is and exits with code 3. The tray app asks instead: open the running one, or start another with a folder and port of its own. A data folder on a network share may not be lockable: the server then starts anyway and says in its log that it can't stop a second server on it.

**To move the artwork folder:**

1. Stop the server.
2. Move the folder's contents to the new place.
3. Set `metadata-dir`.
4. Start the server.

The same works for `transcode-dir`, which only holds temporary files.

## Logs

Logs are plain text files named `server-<date>.log`, one line per message, in the log folder. A new file starts after 20 MB. They're kept for 14 days and 200 MB in all, whichever comes first. See [Logs](LOGGING.md).

With no server running, for a server that won't start:

```bash
wittymediaserver logs zip [--data <folder>] [-o out.zip] [--days N] [--raw]
wittymediaserver logs sanitize [--data <folder>] [-o out.txt] <file>
```

The first makes a ZIP, with names replaced unless you add `--raw`. The second makes a copy of any text log with names replaced.

## For developers

| In `config.toml` | Flag | Variable | What it does |
|---|---|---|---|
| | `--dev` | `WITTY_DEV` | Serves `web/dist-app` from disk instead of the built-in copy |
| | `--watch-stdin` | `WITTY_WATCH_STDIN` | Stops when standard input closes. The tray app uses it |
| | `--windows-service` | | Only Windows' service manager gives it, first on the command line |
| | | `WITTY_RESTARTED` | Set by the server for the copy it starts after a restart, so that it waits for the data folder |
| | | `WITTY_TRAY_RESTART` | Set by the tray app when it starts the server again after it stopped unexpectedly |

How every part of the project logs is in [Logs](LOGGING.md).

---

<sub>WittyMediaServer documentation</sub>
