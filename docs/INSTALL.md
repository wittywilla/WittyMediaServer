# Installing WittyMediaServer

Install the server on Windows, macOS, Linux, FreeBSD, a NAS or in a container, keep it up to date, and find out what each program does.

FFmpeg comes with the download, so there's nothing else to install first, apart from one FreeBSD case noted below. To check a computer is enough, see [What hardware it needs](HARDWARE.md). New to all this? [Getting started](GETTING_STARTED.md) walks through it with no command line. To remove it, see [Uninstalling](UNINSTALL.md).

- [Which file to download](#which-file-to-download)
- [What has been tested](#what-has-been-tested)
- [Windows](#windows)
- [macOS](#macos)
- [Linux](#linux)
- [FreeBSD](#freebsd)
- [Docker](#docker)
- [A NAS](#a-nas)
- [What the programs are](#what-the-programs-are)
- [The tray app](#the-tray-app)
- [Updating](#updating)
- [At home and away](#at-home-and-away)
- [Behind a reverse proxy](#behind-a-reverse-proxy)
- [Warnings you'll see](#warnings-youll-see)
- [For developers](#for-developers)

## Which file to download

Everything is on the project's [Releases page](https://github.com/wittywilla/WittyMediaServer/releases). Most people want the installer. Each file name starts `wittymediaserver-<version>-`, followed by what's in the table.

These files are the server, for the computer that holds your media. **For a phone, a TV or another computer, you don't install the server.** Open the server's address in a web browser, or use the app, [WittyMediaClient](https://github.com/wittywilla/WittyMediaClient/releases), which has its own Releases page. It's for Windows, macOS, Linux, FreeBSD, Plasma Bigscreen, Android, iPhone, iPad and Apple TV. [Apps and devices](APPS.md) has how far each has been run.

| System | Installer | Without installing |
|---|---|---|
| Windows 10 or 11 | `windows-amd64.msi`, `windows-arm64.msi` | `windows-amd64.zip`, `windows-arm64.zip` |
| macOS 11 or later | `macos-arm64.pkg` (Apple silicon), `macos-amd64.pkg` (Intel) | `darwin-arm64.tar.gz`, `darwin-amd64.tar.gz` |
| Debian, Ubuntu and relatives | `linux-amd64.deb`, also `arm64`, `armv7`, `386` | `linux-amd64.tar.gz`, and the same |
| Fedora, RHEL and relatives | `linux-amd64.rpm`, also `arm64`, `armv7`, `386` | `linux-amd64.tar.gz`, and the same |
| Any other Linux | `linux-amd64.AppImage`, `linux-amd64.flatpak` or `linux-amd64.snap`, also `arm64`: see [AppImage, Flatpak and snap](#appimage-flatpak-and-snap) | `linux-amd64.tar.gz`, and the same |
| FreeBSD 14 or later | `freebsd-amd64.pkg`, `freebsd-arm64.pkg` | `freebsd-amd64.tar.gz`, `freebsd-arm64.tar.gz` |

For containers, the image is `ghcr.io/wittywilla/wittymediaserver`: see [Docker](#docker).

Each release also has `SHA256SUMS.txt`, a list of every file's checksum, and `SHA256SUMS.txt.sig`, its signature. The server checks that signature before it installs an update.

## What has been tested

| System | How far it has been run |
|---|---|
| **Windows** | 0.8.0-alpha has been built and run on a Windows 11 PC. The `.msi` has been installed on Windows 11, and upgraded and removed under Wine. Before each release it's installed over the one before on GitHub's Windows machines, for everyone, for one account and as a service, with the server running. The ARM64 `.msi` was built once and hasn't been checked |
| **macOS** | 0.8.0-alpha was built and tested on a Mac with Apple silicon (macOS 27), and used there with a real library. Every test passes there. The `.pkg` is installed, run and removed on GitHub's Mac machines, on both chips. It hasn't yet been installed by a person on a real Mac, and the menu-bar app hasn't been opened. See [macOS](MACOS.md) |
| **Linux** | The `.deb` and `.rpm` have been installed, upgraded and removed on Debian trixie, Ubuntu 26.04 and Fedora 43, on amd64, in containers with systemd running. The `arm64`, `armv7` and `386` packages haven't been run. **The AppImage, the Flatpak and the snap are new in 0.8.0-alpha and have never been built or run**: use the `.deb`, the `.rpm` or the `.tar.gz` for anything you rely on |
| **FreeBSD** | The amd64 package and its service have been installed, upgraded and removed in FreeBSD 14.4 and 15.1 virtual machines. Real hardware and arm64 haven't been tried, modules have only been built for it, and a film hasn't been played there |
| **Docker** | The amd64 image has been built and run in WSL, locked down, as several users, upgraded from 0.6.2-alpha, with NVENC through WSL. arm64 and armv7 have been built, not run. No NAS yet. See [Docker](DOCKER.md#what-has-been-tried) |

## Windows

1. Open the `.msi`. If Windows warns about it, see [Warnings you'll see](#warnings-youll-see).
2. Choose who it's for.

   | | Just me | Everyone on this computer |
   |---|---|---|
   | Needs an administrator | No | Yes |
   | Program | `%LOCALAPPDATA%\Programs\WittyMediaServer` | `C:\Program Files\WittyMediaServer` |
   | Library, accounts and settings | Where setup asks: `Documents\WittyMediaServer` by default ([The data folder](DATA-FOLDER.md)) | Each person's own, or with the service, `C:\ProgramData\WittyMediaServer` |
   | **Update now** in Settings | Yes | No: **Download the installer** there, then run it |
   | Can run as a service | No | Yes |

3. Choose how it should run. Each of these is optional.
   - **Start when I sign in:** the tray app starts by itself. You can turn this off from its icon. If it's installed for everyone, turn it off in Windows Settings, under Apps, Startup.
   - **Put a shortcut on the desktop.** There's always a Start menu entry.
   - **Add the wittymediaserver command to the command line,** in every new terminal.
   - **Run as a background service, always on** (for everyone only): it runs even when nobody is signed in, under the limited `LOCAL SERVICE` account. See below for what it needs.
   - **Let other devices on my home network connect** (for everyone only): adds a Windows Firewall rule for networks you've marked private. It opens nothing to the internet, and as it's for the server program, it goes on working when you change the port. Installed just for you, Windows asks when the server first starts: choose **Allow**.
4. Leave **Open WittyMediaServer now** ticked to finish setting up in your browser.

Running a newer installer over an installed copy updates it in place and keeps your choices. It also takes over from a copy that 0.5.2-alpha or older installed: the old program, boot task and firewall rule go, and your library stays where it is.

**If you chose the service.** Give `LOCAL SERVICE` permission to read your media folders: open a folder's **Properties**, then **Security**, **Edit**, **Add**, and type `LOCAL SERVICE`. It can't reach a network share by a mapped drive letter, so use `\\server\share`, on a share that lets it in.

**For admins.** Every choice is a property, and `/qn` asks nothing. Without a choice of who it's for, it installs just for the person running it.

```powershell
msiexec /i wittymediaserver-<version>-windows-amd64.msi /qn MSIINSTALLPERUSER=1 AUTOSTART=1 DESKTOPSHORTCUT=1 ADDTOPATH=1
msiexec /i wittymediaserver-<version>-windows-amd64.msi /qn MSIINSTALLPERUSER="" INSTALLSERVICE=1 ADDFIREWALL=1 AUTOSTART="" PORT=8096
```

| Property | Means | If you don't say |
|---|---|---|
| `MSIINSTALLPERUSER` | `1` for this account, `""` for everyone | This account |
| `AUTOSTART` | `1` starts the tray app at sign-in, `""` doesn't | `1` |
| `DESKTOPSHORTCUT`, `ADDTOPATH` | `1` adds it | Off |
| `INSTALLSERVICE`, `ADDFIREWALL` | `1` adds it, for everyone only | Off |
| `PORT` | The port, saved in [settings.ini](CONFIG.md#the-port) in the data folder: the service's, or the installing account's | What it was: 9797 on a new install, and on an upgrade, the port the service had |

**Without installing.** Unzip the `.zip` anywhere and open `WittyMediaServer.exe`. Add a [`wms.json`](CONFIG.md#portable-mode) beside it to keep everything in that folder, on a USB drive for instance.

## macOS

1. Open the `.pkg`. If the Mac refuses it, see [Warnings you'll see](#warnings-youll-see).
2. Go through the installer. It puts **WittyMediaServer** and **Uninstall WittyMediaServer** in Applications, and the `wittymediaserver` command in `/usr/local/bin`. They always go to Applications, even when another copy of the app is somewhere else on the Mac, such as in Downloads.
3. **Customize** lets you leave out **Run in the background**, which otherwise starts the server when the Mac starts, as the person who installed it, even when nobody is signed in. Without it, the server runs while the app is open.

Your library, accounts and settings are where first-time setup asks: `~/Documents/WittyMediaServer` by default, or `~/Library/Application Support/WittyMediaServer` for an install from before 0.8.1-alpha. See [The data folder](DATA-FOLDER.md).

Running a newer `.pkg` updates it in place, and takes over from what the `install.sh` of 0.5.2-alpha or older put in `/opt`, keeping its library.

**A limit on a Mac.** A module's helper program runs in Apple's own sandbox. **Settings → Module store** says if it couldn't be used, and a module from another publisher never starts without it. See [What limits a module](MODULE-STORE.md#the-sandbox-on-each-system).

**Without installing.** Unpack the `.tar.gz` and open `WittyMediaServer.app`.

## Linux

```bash
sudo apt install ./wittymediaserver-<version>-linux-amd64.deb    # Debian, Ubuntu and relatives
sudo dnf install ./wittymediaserver-<version>-linux-amd64.rpm    # Fedora, RHEL and relatives
```

That's all: the service is running. Open `http://<this computer>:9797/` to finish setting up.

There's no package repository to add yet, so `apt upgrade` and `dnf upgrade` won't find new versions. Download each new package and install it the same way: it updates in place. It also takes over from what the `install.sh` of 0.5.2-alpha or older installed, keeping its data folder, port and account.

| To see or change | Where |
|---|---|
| Its status and log | `systemctl status wittymediaserver`, `journalctl -u wittymediaserver` |
| Program | `/usr/lib/wittymediaserver`, with the command at `/usr/bin/wittymediaserver` |
| Library, accounts and settings | `/var/lib/wittymediaserver` |
| The account it runs as | `wms`, which needs read permission on your media folders |
| The port | **Settings → Network**, or `/var/lib/wittymediaserver/settings.ini`: see [The port](CONFIG.md#the-port) |
| The data folder or anything else | `sudo systemctl edit wittymediaserver` |

A port set with `systemctl edit` before 0.7.0, as `WMS_LISTEN`, moves into `settings.ini` when you install this version. For a different data folder, set both of these, as the service can only write where it's told:

```ini
[Service]
Environment=WMS_DATA_DIR=/tank/witty
ReadWritePaths=/tank/witty
```

A desktop gets **WittyMediaServer** in its app menu. The tray app shows the service, and doesn't start a second server.

**On another distribution, with systemd.** Unpack the `.tar.gz`, and:

```bash
sudo ./install.sh                      # /opt/wittymediaserver, data in /var/lib/wittymediaserver, port 9797
sudo ./install.sh --prefix /srv/witty --data /tank/witty --port 8080 --user media
```

**Without installing.** Run `./WittyMediaServer`, or `./bin/wittymediaserver serve` with no tray icon.

### AppImage, Flatpak and snap

Three more ways to get the same server, for a distribution the `.deb` and `.rpm` don't fit. Each is for `amd64` and `arm64`. **None of them has been run yet.** They come from the Releases page, not from Flathub or the Snap Store.

| | Install and start | Your library, accounts and settings |
|---|---|---|
| **AppImage** | `chmod +x wittymediaserver-<version>-linux-amd64.AppImage`, then open it. On a computer with no desktop, run it with `serve` after its name | `~/.local/share/wittymediaserver`, as for the `.tar.gz` |
| **Flatpak** | `flatpak install ./wittymediaserver-<version>-linux-amd64.flatpak`, then **WittyMediaServer** in the app menu, or `flatpak run com.wittywilla.WittyMediaServer`. Flatpak needs the Flathub remote, for the runtime | `~/.var/app/com.wittywilla.WittyMediaServer/data/wittymediaserver` |
| **Snap** | `sudo snap install --dangerous ./wittymediaserver-<version>-linux-amd64.snap`. `--dangerous` is snap's word for a file that didn't come from its store. The service starts by itself | `/var/snap/wittymediaserver/common` |

The AppImage and the Flatpak open the tray app, which starts the server for your account, as the `.tar.gz` does. The snap runs a service and has no tray app: `snap services wittymediaserver` and `sudo snap logs wittymediaserver` show it. With anything after its name, each one is the server's command line: `./wittymediaserver-….AppImage version`, `flatpak run com.wittywilla.WittyMediaServer version`, `sudo wittymediaserver reset-password`.

**A Flatpak and a snap are shut in, and see little of your computer until you say so.**

- **Flatpak** reads your Videos, Music and Pictures folders, and can't change them. For a library anywhere else, or to let the server save beside your media:

  ```bash
  flatpak override --user --filesystem=/mnt/media com.wittywilla.WittyMediaServer          # read and write
  flatpak override --user --filesystem=/mnt/films:ro com.wittywilla.WittyMediaServer       # read only
  flatpak override --user --device=all com.wittywilla.WittyMediaServer                     # disc drives and TV tuners
  ```

- **Snap** sees none of your files to begin with:

  ```bash
  sudo snap connect wittymediaserver:home               # media in a home folder, read only
  sudo snap connect wittymediaserver:removable-media    # drives under /media, /mnt and /run/media, read and write
  sudo snap connect wittymediaserver:dvb                # TV tuners
  sudo snap connect wittymediaserver:camera             # capture devices
  ```

  A library has to be in a home folder or under `/media`, `/mnt` or `/run/media`.

A module's helper program is boxed in by the server itself, which a Flatpak or a snap may not allow inside its own. **Settings → Module store** says if it couldn't be, and modules from other publishers are then refused.

None of the three replaces its own files, so **Update now** isn't offered. Download the new file and open or install it the same way: your data stays. To remove one: delete the AppImage, `flatpak uninstall com.wittywilla.WittyMediaServer`, or `sudo snap remove wittymediaserver`. `snap remove --purge` and `flatpak uninstall --delete-data` take the library's database and settings with them, never your media.

Run either a service or the tray app on a port, not both by hand. The tray app notices a server already answering, and only shows it.

## FreeBSD

As root:

```sh
pkg add wittymediaserver-<version>-freebsd-amd64.pkg
sysrc wittymediaserver_enable=YES
service wittymediaserver start
```

Then open `http://<this computer>:9797/` to finish setting up. As with FreeBSD's own packages, it doesn't start until you enable it. If it says FFmpeg is missing, run `pkg install ffmpeg`. The arm64 package always needs this, as there's no FFmpeg build of ours for it.

| To see or change | Where |
|---|---|
| Program | `/usr/local/lib/wittymediaserver`, with the command at `/usr/local/bin/wittymediaserver` |
| Library, accounts and settings | `/var/db/wittymediaserver`, and the log is `wms.log` in there |
| The account it runs as | `wms`, which needs read permission on your media folders |
| The account or data folder | `sysrc wittymediaserver_user=media`, `sysrc wittymediaserver_data=/tank/witty` |
| The port | **Settings → Network**, or `/var/db/wittymediaserver/settings.ini`: see [The port](CONFIG.md#the-port). `wittymediaserver_listen` from before 0.7.0 moves there when you update |
| A settings file | `/usr/local/etc/wittymediaserver/wms.json` |

**To update,** run `pkg add -f` with the newer package, then `service wittymediaserver start`, as `pkg` stops it. It also takes over from what `install.sh` installed, keeping its data folder, port and account. A package made for FreeBSD 14 needs `env IGNORE_OSVERSION=yes pkg add <file>` on 15, which hasn't been tried.

**A limit on FreeBSD.** A module's helper program runs with limits here, not a sandbox: it can't start programs, open a network connection or write into a file, but it can still read what the account can read, delete its files and signal its programs. So run the server as its own account, as the package does, and a module from another publisher can't be chosen, and WittyCouch isn't available, as its host has no FreeBSD build. See [Modules](MODULE-STORE.md#using-someones-fork).

**Without a package.** Unpack the `.tar.gz` and run `./install.sh` as root, with the same options as on Linux. It starts the service straight away.

## Docker

```bash
docker run -d --name wittymediaserver --restart unless-stopped   -p 9797:9797 -p 9796:9796/tcp -p 9796:9796/udp   -v wms-config:/config   -v /path/to/media:/media:ro   ghcr.io/wittywilla/wittymediaserver:alpha
```

Then open `http://<this computer>:9797/`. From another device, setup asks for the code that `docker logs wittymediaserver` shows. Port 9796 is for devices away from home, once you turn that on.

[Docker](DOCKER.md) has the rest: ready compose files (plain, locked down, Intel and AMD graphics, NVIDIA, behind a reverse proxy), the tags, every folder and setting, running as your own user, hardware transcoding, and updating. The image is for `amd64`, `arm64` and `armv7`, runs as an ordinary user, and works with a read-only root.

**Another port:** change the first number of the published port, such as `"8096:9797"`, and run `docker compose up -d`. Inside the container it stays 9797, so **Settings → Network** can't change it.

## A NAS

Most NAS systems run containers, and that's the way to do it. Each of these has a guide with its own screens, folders, user IDs and graphics steps:

| | |
|---|---|
| **UGREEN** (UGOS Pro) | [Docker on a UGREEN NAS](DOCKER-UGREEN.md) |
| **Synology** (Container Manager) | [Docker on a Synology NAS](DOCKER-SYNOLOGY.md) |
| **QNAP** (Container Station) | [Docker on a QNAP NAS](DOCKER-QNAP.md) |
| **Unraid** | [Docker on Unraid](DOCKER-UNRAID.md) |
| **TrueNAS SCALE** | [Docker on TrueNAS SCALE](DOCKER-TRUENAS.md) |
| **Asustor** (ADM) | [Docker on an Asustor NAS](DOCKER-ASUSTOR.md) |
| Anything else running Linux | [Docker on a Linux machine](DOCKER-LINUX.md) |
| An older or 32-bit NAS | `armv7` and `amd64` images exist, but no 32-bit x86 one: run the `linux-386.tar.gz` archive by hand |

If your NAS runs Debian underneath, as OpenMediaVault does, the `.deb` should work too. It hasn't been tried there.

## What the programs are

You only ever need to open the first one.

| Program | What it does |
|---|---|
| `WittyMediaServer.exe` (Windows), `WittyMediaServer.app` (Mac), **WittyMediaServer** in the app menu (Linux) | **The app you open.** Puts an icon in the tray or menu bar, starts the server and opens the web app |
| `Uninstall WittyMediaServer.exe`, `Uninstall WittyMediaServer.app` | Removes it, asking first. See [Uninstalling](UNINSTALL.md) |
| `bin/wittymediaserver` | The server itself, and the command line for repairs and support. Try `wittymediaserver help`, or see the [command line reference](REFERENCE.md#commands) |
| `bin/ffmpeg`, `bin/ffprobe` | FFmpeg: converts video when a device needs it, and reads what's in a file |
| `modules` | Signed modules for offline use, in a package that came with any. Otherwise modules arrive from the store, into the data folder, with their own programs such as `wittyplay-game-runner` |
| `package-info.json` | Says how this copy was installed, which decides how it updates |
| `wms` | Only in the `.zip` and `.tar.gz`, so a copy of 0.5.2-alpha can update to this one. It starts `bin/wittymediaserver`, and is safe to delete otherwise |

On Windows each says what it is in its **Properties**, and in Task Manager's **Details**. On a Mac the same programs are inside the app, under `Contents/MacOS` and `Contents/Helpers`, and `modules` under `Contents/Resources`.

## The tray app

An icon appears in the system tray or menu bar. It turns grey while the server is stopped.

| Menu item | What it does |
|---|---|
| **● Running at** `http://localhost:9797` | Shows the status. With a service, it says **Running as a background service** |
| **Open WittyMediaServer** | Opens the web app, or the setup wizard the first time |
| **Stop server**, **Start server**, **Restart server** | Not available when a background service is running it: the service looks after itself |
| **Open data folder**, **View log** | Open what they say |
| **Start at login** | Starts the tray app when you sign in, through a Windows Run entry, a macOS LaunchAgent or an XDG autostart file |
| **About WittyMediaServer** | Shows the version |
| **Quit (stops the server)** | Stops the server it started, with any FFmpeg jobs, and exits. A background service carries on |

The app restarts the server if it crashes. It stops trying after three failures within ten seconds of starting, so a bad configuration doesn't loop.

## Updating

Admins see a banner at the top of Home and Settings when a newer version is out, with its first change in a few words: **Update**, **What's new**, or **Later**, which hides it until the next version. The activity panel, the account menu and the tray icon's menu say so too, and Settings has a dot. **Settings → About**, under **Updates**, shows the installed and the newest version, and what's new in every version since yours, from this changelog. **Update now** installs it:

1. **Downloading:** the release's checksum list and its signature come from GitHub, over HTTPS, and only from GitHub.
2. **Checking:** the checksum list must be signed with the release key built into the server, and the downloaded package must match its checksum. Anything else is refused and nothing changes.
3. **Installing:** the new files are unpacked next to the program and swapped in. The `data` folder, `wms.json` and any other folder the server keeps data in are never written.
4. **Restarting:** the tray app, systemd or the server itself starts the new version, and the page reloads by itself.

The server looks for new versions twice a day while **Check for updates automatically** is on, which it is to begin with. **Check now** asks at once. It only fetches GitHub's list of releases: nothing about you or your library is sent, and nothing is installed until an admin presses **Update now**.

**Before you update.** A module is made for one series of the server, such as 0.9. When the newer version would turn off modules you use, **Settings → About** lists them under **Before you update**: each module with the version made for the newer server, or "not ready yet". The banner counts them too. The question after **Update now** then offers **Update everything** when every module has a version ready, and you're asked to install those as soon as the server has restarted. It offers **Update anyway** when some aren't ready: those stay off, with nothing they saved lost, until there is a version for them.

**Update now** needs a copy installed from a release package, in a folder the server can write. Otherwise there's **Download the installer**: the server fetches the right file for its system and processor from the release, checks it against the release's signed checksums the same way, and keeps it in its cache folder. Settings then says where it is, gives the command that installs it where there is one, and offers **Save the installer** to save it on the device you're using.

| Installed with | How to update |
|---|---|
| Windows installer, **Just me**, or an unpacked folder on Windows, Linux or FreeBSD | **Update now** |
| Windows installer, **Everyone on this computer** | **Download the installer**, then run it on the server's computer, as Windows protects Program Files. It updates in place |
| `.deb`, `.rpm`, FreeBSD `.pkg` | **Download the installer**, then run the command Settings shows (`sudo apt install …`, `sudo dnf install …` or `pkg add -f …`), as your package manager owns these files. The server never runs it itself |
| AppImage, Flatpak, snap | Download the new file from the Releases page, and open or install it as you did the first: see [AppImage, Flatpak and snap](#appimage-flatpak-and-snap). Settings may offer the `.tar.gz` instead, which isn't the one for these |
| `install.sh` | **Download the installer** (the archive), unpack it and run `sudo ./install.sh` again |
| macOS | **Download the installer**, then open the `.pkg` |
| Docker | `docker compose pull`, then `docker compose up -d`. With `docker run`: `docker pull`, then remove and recreate the container. Your `/config` volume stays |

**From 0.8 to 0.9.** Any 0.8 version updates straight to 0.9.0, in whichever way the table gives for your install. The first time the server starts on 0.9, an administrator finishes a short [post-update setup](POST-UPDATE-SETUP.md): each module made for the older server is updated or removed, then the page shows what's new. Until that's done, everyone else sees a page saying the server was just updated, which carries on by itself afterwards. If you can't open the web page, `wittymediaserver setup --post-update` does the same on the server's computer, with the server stopped. An update within 0.9, such as 0.9.0 to 0.9.1, doesn't ask.

A copy of 0.5.2-alpha or older takes the update as well, from a folder it can write. The server moves to `bin/` at the same time, and a small `wms` stays where the old server was, so whatever started it still can. Scripts of yours that call `wms` should change to `wittymediaserver`. In Docker that name has already gone.

## At home and away

WittyMediaServer runs on your own computer, in your home. **Out of the box it's available on your home network only:** every device on the same Wi-Fi or cable network can open `http://<this computer's address>:9797`. The setup wizard and **Settings → About** show the address, and **Settings → Network** changes its port.

**Setting up from another device.** Until the first account exists, whoever makes it owns the server. On the computer running it, setup just works. From any other device, your phone included, setup asks for a **setup code**, because someone else on your network could otherwise get there first. Find it in either place:

- on the server's console when it starts (`This server has no accounts yet...`, in `docker logs` or `journalctl -u wittymediaserver`);
- in `setup-code.txt` in the server's data folder, which goes away once setup is done.

It's never kept in the log files or shown in the log viewer. If you trust everyone on your network and would rather not use it, set [`setupFromHome`](CONFIG.md#security-switches).

A server nobody can reach from a home network first, such as a rented one, also needs [`remoteAccess`](CONFIG.md#security-switches) turned on, and HTTPS.

**If other devices can't connect on Windows.** The installer's firewall rule covers networks you've marked private, not public ones. Set your network to **Private** in Windows' network settings.

**If other devices can't find or connect on a Mac.** The first time the app starts the server, macOS asks whether WittyMediaServer may find devices on local networks. Choose **Allow**. If you didn't, turn it on in **System Settings → Privacy & Security → Local Network**. The server notices within a minute.

**Away from home.** Turn on **Use this server away from home**, on the last page of setup or in **Settings → Remote access**, then add each phone or laptop with **Connect a device** and its QR code. There's nothing to set up on your router. Until then the server refuses connections from outside your home, even if your router lets them through. [Remote access](REMOTE.md) explains the other ways in as well: a private VPN; forwarding a port with HTTPS; your own reverse proxy; or a rented server. The server refuses unencrypted connections from the internet, so use HTTPS, and strong passwords for every adult profile.

## Behind a reverse proxy

WittyMediaServer serves plain HTTP, so put Caddy, nginx or Traefik in front for HTTPS. Video segments are a few MB each and long requests are normal, so turn off body-size limits and raise read timeouts. Set `WMS_PUBLIC_URL` or [`publicUrl`](CONFIG.md#what-you-can-set) to the outside address, and list the proxy in `WMS_TRUSTED_PROXIES` or in **Settings → Remote access**: forwarded headers are believed from nobody else. See [A reverse proxy you already run](REMOTE.md#a-reverse-proxy-you-already-run).

```text
media.example.com {
    reverse_proxy 127.0.0.1:9797
}
```

## Warnings you'll see

The programs in this alpha aren't code-signed yet, so systems warn about them. Everything works once you get past the warning. Each download's checksum is in `SHA256SUMS.txt`, if you want to check it.

| System | What you see | What to do |
|---|---|---|
| **Windows** | "Windows protected your PC", from SmartScreen | Choose **More info**, then **Run anyway** |
| **Windows 11,** with Smart App Control on | Windows blocks the installer, and offers only to turn Smart App Control off | Don't turn it off: Windows can't turn it back on without being reinstalled. Signed releases are being prepared. See [Smart App Control on Windows](TROUBLESHOOTING.md#smart-app-control-on-windows) |
| **Windows,** for everyone | The administrator prompt says "Unknown publisher" | Choose **Yes** if you trust the download |
| **macOS** | The Mac refuses to open the `.pkg` | Right-click it and choose **Open**, then **Open** again. If it still refuses, choose **Open Anyway** in **System Settings → Privacy & Security** |
| **Linux, FreeBSD** | Nothing, for a file you install by name | Nothing. The packages carry no signature of their own |

## For developers

**Kubernetes.** `deploy/k8s` in the source has a setup: `kubectl apply -k deploy/k8s`. Edit `deployment.yaml` for your media volume (NFS, hostPath or CSI) and `ingress.yaml` for your hostname and TLS. The deployment uses `Recreate`, as SQLite has one writer, and an in-memory `emptyDir` for transcoding. The config volume holds the database and artwork. It uses the `latest` image, which exists once there's a full release, so set `newTag` in `kustomization.yaml` to `alpha` until then.

**Making the installers,** and everything about signing: `docs/PUBLISHING.md` and `scripts/test/README.md` in the source.

---

<sub>WittyMediaServer documentation</sub>
