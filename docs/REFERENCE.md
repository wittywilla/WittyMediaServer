# Command line reference

Look up every `wittymediaserver` command, and how to script the server through its API. Everyday settings are in the web app: this is what sits underneath.

- [Commands](#commands)
- [Flags](#flags)
- [Tools for looking inside discs](#tools-for-looking-inside-discs)
- [HTTP API](#http-api)
- [For developers](#for-developers)

## Commands

The command is `wittymediaserver`. With a package it's on your `PATH`. Otherwise it's in the program's `bin` folder, and on a Mac in `Contents/Helpers` inside the app. Each command works on the data folder the server would use: add `--data <dir>` to name another, as [Folders the server uses](CONFIG.md#folders-the-server-uses) explains. Most work with the server stopped.

**Running and version:**

```text
wittymediaserver [serve] [flags]        start the server (the default)
wittymediaserver version                the version
wittymediaserver help                   this list, in short
wittymediaserver health                 exits 0 if the server on this machine answers: the
                                        container's health check
```

**Hardware:**

```text
wittymediaserver hardware [--json]      which graphics devices the server can use, which hardware
                 [--test]               encoders work, and what to change when one can't be used;
                                        --test also converts a film and a channel with each encoder
                                        and the processor, and times them
```

In Docker, run it inside the container: `docker exec wittymediaserver wittymediaserver hardware`. See [Live transcoding](TRANSCODING.md), and for what `--test` prints, [Docker](DOCKER.md#checking-it-on-your-nas-start-times-sound-and-picture).

**Config:**

```text
wittymediaserver config path            the config file and folders in use
wittymediaserver config init            write a starter config.toml in your own config folder
wittymediaserver config init --portable write it next to the program, for portable mode
wittymediaserver config port            the port, where it comes from, and where Settings saves it
wittymediaserver config port <port>     save a port in config.toml, for the next start
  --in-data                             save it in the data folder's config.toml
```

**After an update,** with the server stopped. See [Post-update setup](POST-UPDATE-SETUP.md).

```text
wittymediaserver setup --post-update [--data <dir>]
                                        say whether setup waits, and list every module that
                                        needs a choice
  --update <module>                     install the version made for this server (goes online)
  --remove <module>                     remove it. Its settings and saved data are kept
  --remove-all                          remove every module that needs a choice
  --finish                              finish setup once no module needs a choice
```

**Sign-in:**

```text
wittymediaserver reset-password [--data <dir>] <username>
                                        a new password for an account that can't sign in, asked for
                                        twice without showing it. See If you forget your password
  --generate                            make a random one and show it once, instead of asking
  --password-stdin                      read it from one line of input, for a script
wittymediaserver reset-password --list [--data <dir>]
                                        every account's username
wittymediaserver reset-2fa [--data <dir>] <name>
                                        turn off an account's two-factor sign-in, when the phone
                                        and the recovery codes are both gone
wittymediaserver reset-2fa-rule [--data <dir>]
                                        stop asking anyone for two-factor sign-in, when the server's
                                        own rule keeps its administrators out
```

**Repair**, the same checks as **Settings → Repair**. See [Repair](REPAIR.md).

```text
wittymediaserver doctor [--data <dir>]   look, and say what's wrong and what a fix would do
  --fix                                 fix what can be fixed. A safety copy is made first
  --safe-only                           with --fix, only fixes that can't lose anything
  --yes                                 with --fix, don't ask before the ones that change data
  --only <id,id or area>                only these checks. Areas: data, metadata, modules, install
  --json                                a report for a program
  --try-port                            also try the port by listening on it for a moment
wittymediaserver doctor list            every check
wittymediaserver doctor remap --from <old> --to <new> [--fix]
                                        a library's drive or folder moved: rewrite the paths
wittymediaserver doctor reinstall <module>
                                        download a module again from its publisher
wittymediaserver doctor help            more about these
```

`doctor` returns 0 when nothing needs attention, 1 when something does, and 2 when it couldn't run.

**Backup**, the same as **Settings → Backup**. See [Backup](BACKUP.md).

```text
wittymediaserver backup create [--data <dir>] [-o out.zip] [--parts a,b,c] [password option]
                                        a ZIP of this server's data and metadata
wittymediaserver backup parts           what can be included, and how large each part is
wittymediaserver backup list [--data <dir>]
wittymediaserver backup inspect <file> [--data <dir>] [password option]
                                        check a backup from end to end, and say what's in it
wittymediaserver backup restore <file> [--data <dir>] [--parts a,b,c] [--yes] [password option]
                                        bring a backup back
wittymediaserver backup undo [<safety copy>] [--data <dir>]
                                        put back what the last restore replaced
wittymediaserver backup cancel [--data <dir>]
                                        take back a restore waiting for the next start
wittymediaserver backup help            more about these
```

The password options are `--password-file <file>`, `--password-stdin` and `--ask-password`. `WITTY_BACKUP_PASSWORD` also works. A password is never taken on the command line, where other programs could see it.

**Logs,** with no server needed. See [Logs](LOGGING.md).

```text
wittymediaserver logs zip [--data <dir>] [-o out.zip] [-days N] [--raw]
                                        the logs as a ZIP, sanitized for sharing unless --raw
wittymediaserver logs sanitize [--data <dir>] [-o out.txt] <file>
                                        a sanitized copy of any text log
```

**Starting again:**

```text
wittymediaserver reset [--data <dir>] [--delete] [--yes]
                                        back to a new install, the next time the server starts.
                                        It keeps a copy unless --delete
wittymediaserver reset --list           the copies kept
wittymediaserver reset --restore <copy> bring one back
wittymediaserver reset --delete-copy <copy>
                                        delete one
wittymediaserver reset --cancel         take back a reset that's waiting
```

**Removing it.** See [Uninstalling](UNINSTALL.md).

```text
wittymediaserver uninstall [--keep-data | --remove-data] [--remove-recordings] [--remove-backups]
                             [--yes] [--dry-run] [--json] [--report <file>]
```

The installers run two more themselves, and there's no reason to use them by hand: `--windows-service` and `--secure-service-data`.

## Flags

Flags go after `wittymediaserver serve`. Each of them, with its variable and its name in `config.toml`, is in [What you can set](CONFIG.md#what-you-can-set) and [Security switches](CONFIG.md#security-switches). A flag is written with two dashes, such as `--listen`.

The port is also in [config.toml](CONFIG.md#the-port), which **Settings → Network** and `config port` change; `--listen` wins over it.

Everything else, such as API keys, metadata agents, transcoding, disc behaviour, themes and profiles, is set in the web app and kept in `server.db` in the data folder. [Back up](BACKUP.md) to keep your libraries, people and watch history.

## Tools for looking inside discs

These are for developers and bug reports, and playing a disc doesn't need them. They're in each disc module's project, not in the module you add from the store, so as not to make that download larger. They need Go 1.26 or newer:

```bash
go install github.com/wittywilla/wittydvd/cmd/wittydvd@latest
```

```bash
go install github.com/wittywilla/wittybluray/cmd/wittybluray@latest
```

```bash
go install github.com/wittywilla/wittycd/cmd/wittycd@latest
```

They never print video or artwork, so their output is safe to attach to a bug report.

```text
wittydvd info    <image>                titles, menus, languages, first-play program
wittydvd walk    <image> [button...]    simulate inserting the disc and pressing buttons
wittydvd crawl   <image>                press every button of every menu, and report dead ends
wittydvd pgc     <image> <domain> <vts> <pgcn>
                                        the commands of one program chain
wittydvd render  <image> <out-dir>      save the first menu's highlight images
wittydvd disc ls <image>                list the files inside a disc image
wittybluray info     <disc>             titles, the disc's program, playlists, clips and streams
wittybluray playlist <disc> <number>    every item, stream and chapter of one playlist
wittybluray menu     <disc> <playlist>  a playlist's menu: pages, buttons and every command
wittybluray walk     <disc> [button...] simulate inserting the disc, then pressing buttons by id
wittybluray render   <disc> <out-dir>   save the first menu's pages as PNG files
wittycd info  [-json] <image>           tracks, indexes, CD-TEXT, flags and disc ID
wittycd check [-json] <image>           read the whole image and report what is wrong with it
```

Run one with no arguments for its full list. To go through what a disc does in the app, use **Settings → WittyDiagnoser**: see [WittyDiagnoser](DIAGNOSER.md).

## HTTP API

**Writing an app or a tool?** The [client API](CLIENT-API.md) is the guide. Everything is under `/api/v2` and answers JSON. The files in [`api/client`](https://github.com/wittywilla/WittyMediaServer/tree/master/api/client) list every route, what it takes and who may call it, and the server hands out the same description at `/api/v2/openapi.json`.

Sign in with `POST /api/v2/sessions` and send the token as `Authorization: Bearer <token>`.

## For developers

The server is one program, written in Rust, with no module's code in it. Its parts are the crates under `crates/`: `wms-server` is the program and its command line, `wittymediaserver-tray` is the app people open, and `wittymediaserver-uninstall` the uninstaller with windows and buttons. What a module adds arrives at run time: see [Modules](MODULES.md).

### Building from source

You need **Rust** (`rustup` fetches the version `rust-toolchain.toml` names) and **Node 24**, as CI uses. FFmpeg is only needed to run it.

```bash
git clone https://github.com/wittywilla/WittyMediaServer && cd WittyMediaServer
(cd web && npm install && npm run build:app)             # the web app, built into the program
cargo build --release -p wms-server                      # the server
cargo build --release -p wittymediaserver-tray --features gui   # the tray app
target/release/wittymediaserver serve --data ./devdata --log debug
cargo test --workspace
```

Release archives for every platform come from `scripts/build-release.sh <version>`. They're unsigned, as a test build should be. `docs/PUBLISHING.md` covers real releases.

- A system's programs are built on that system: cargo can't make the Windows or Mac ones anywhere else.
- FreeBSD has no public static FFmpeg. `scripts/build-ffmpeg-static.sh` builds one in CI, for amd64.
- `crates/witty-icons` draws every logo, icon and background of the family from code: see [BRAND.md](BRAND.md).

See `CONTRIBUTING.md` in the source before sending changes.

---

<sub>WittyMediaServer documentation</sub>
