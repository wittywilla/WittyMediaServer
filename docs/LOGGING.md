# Logs

Find out what the server was doing when something went wrong, and make a sanitized ZIP you can safely pass to someone helping you. Logs stay on your server: nothing is uploaded, and nobody sees them unless you send a file yourself.

The logs are under **Settings → WittyLog**, for administrators. WittyLog is the name of the server's logging.

- [Where the logs are](#where-the-logs-are)
- [Reading them](#reading-them)
- [Choosing how much is recorded](#choosing-how-much-is-recorded)
- [Catching a problem](#catching-a-problem)
- [Crash reports](#crash-reports)
- [Why it stopped](#why-it-stopped)
- [Downloading logs to share](#downloading-logs-to-share)
- [What sanitizing leaves in](#what-sanitizing-leaves-in)
- [From the command line](#from-the-command-line)
- [For developers](#for-developers)

## Where the logs are

Logs are plain text files named `server-<date>.log`, in the `logs` folder inside the [data folder](CONFIG.md#folders-the-server-uses). The **Files** tab shows where yours are, lists each file with **Download**, and lets you choose another folder. New lines go to the folder you choose, and files already written stay where they are.

So they can't fill your disk:

- With less than 100 MB free on the logs' drive, only warnings and errors are written until there's room again.
- A new file starts after 20 MB.
- They're kept for 14 days and 200 MB in all, and the oldest go first.

If the folder can't be written, lines are kept in memory and on the console, the page says so, and the server tries again every 30 seconds.

Passwords, sign-in tokens, stream tokens, API keys, cookies and setup codes are taken out of every line as it's written.

## Reading them

The **Viewer** tab shows lines as they're written. **Pause** holds them still.

- **Show** chooses how serious a line must be: **Everything**, **Normal and above**, **Warnings and errors** or **Errors only**.
- **Module** and **Areas** narrow it to one part of the server.
- **Search** finds words anywhere in a line.
- **Follow** picks one kind of work to follow from start to end: **A game**, **A watch party**, **A remote-control command**, **A private connection** or **A karaoke separation**. The lines of that kind are shown, with the IDs seen so far as buttons: choose one to see everything about it, from the server, its modules and your apps. **Audit records** shows only the [lines that are always kept](#audit-records).
- **Session** takes a session or request ID.
- **Load older** goes back through older files.

Open a line to read its details. Common failures have an explanation in plain words, with what to do. **Show everything from this session** follows one playback, scan or game from start to finish, including what the player said in the browser.

## Choosing how much is recorded

The **What to log** tab sets each part of the server to **Off**, **Errors only**, **Warnings and errors**, **Normal** or **Everything**. Changes work straight away, with no restart. **Off** still records crashes.

![The WittyLog page in Settings](images/settings-logs.webp)
*Settings, WittyLog.*

Playback, Discs, Sign-ins, Profiles and parental controls, App errors and Web requests start at **Warnings and errors**, because they name what you watch or who signs in. Everything else starts at **Normal**.

### Audit records

Some changes are recorded whatever the levels say, even with their area **Off**, and are never thinned out when lines repeat: every manual override of a module (set, removed, an upload kept or discarded, a password asked for or refused), devices added to or removed from the list that may connect away from home, their invites and the server's connection key being replaced, emulators installed or removed and their licences accepted, pages published or rolled back in the page editor, and extra screen time given. Each says who did it (`by`), and is marked `audit=yes`. **Follow → Audit records** in the viewer lists them.

The **Modules** tab does the same for each module. A module follows the level of its area unless you choose otherwise. **Advanced** turns on extra kinds of detail, for modules that have them, and **Show what this module logged** filters the viewer to it.

## Catching a problem

When you need to see everything for a short while:

1. On the **What to log** tab, under **Catch a problem**, choose **How long**: from 10 minutes to 2 hours.
2. Press **Record everything**. This includes the titles of what is played.
3. Make the problem happen.
4. It stops by itself, or press **Stop now**. Your usual settings aren't changed.
5. [Download the logs](#downloading-logs-to-share).

## When something has just gone wrong

The server keeps the last 10 minutes of everything it says, at the most detailed level, in memory only. If something has just gone wrong (the music stopped, a page won't load, the server seems stuck), press **Save what just happened** at the top of any WittyLog tab, as soon as you can. It writes those minutes down, with what every part of the server is waiting for, as a report on the **Crash reports** tab and in the logs you download.

A report is also written by itself when part of the server crashes and it carries on, and when the server stops answering for half a minute.

Both are on the **What to log** tab, under **Keep the last minutes**: the last 10 minutes, and an execution trace of the last seconds (for a developer; it costs a little speed). The execution trace is on by default only on a roomy machine ([small machines](HARDWARE.md#small-machines)). Turning either off forgets what it held.

## Crash reports

If the server stopped unexpectedly, or part of it crashed and it carried on, a banner at the top of WittyLog says so, and the **Crash reports** tab has each report to read, download or delete, with the files kept beside it. They're kept in the `crash` folder inside the data folder.

## Why it stopped

Every stop writes one line, `stopping`, with the reason and what the server was in the middle of. Search the log for `stopping` to find them:

```
WARN stopping reason=tray-quit why="Quit was chosen in the tray icon" uptime=2h38m transcodes=1 games=0 connections=4 tasks=scan×1
```

| `reason` | What happened |
|---|---|
| `tray-quit`, `tray-stop`, `tray-restart` | **Quit**, **Stop server** or **Restart server** in the tray or menu-bar icon |
| `tray-closed` | The desktop closed the tray app without a shutdown. On Windows that's usually an installer making room to update |
| `tray-gone` | The tray app ended without saying why: it was ended in Task Manager, or crashed |
| `service-stop` | The Windows service, systemd, launchd or rc.d stopped it |
| `installer` | An installer asked it to close |
| `os-shutdown`, `os-logoff` | The computer shut down or restarted, or you signed out |
| `console-closed` | Its console window was closed |
| `signal` | Ctrl+C, or `kill` from a terminal |
| `update` | It restarted to finish installing an update |
| `restart-setting` | It restarted for a reset, a restore or a repair, with who asked |
| `time-zone` | It restarted to take on a new time zone |
| `api` | An administrator pressed **Restart** in Settings |
| `fatal-error` | It couldn't carry on: FFmpeg missing, the database or the port unavailable. The line says which |

**Each start says how the last run ended.** The `started` line has `previous="stopped 2026-11-02 14:33 (tray-quit), ran 2h38m"`. When the last run didn't stop cleanly (a power cut, the process ended in Task Manager, a stop that hung), the start also logs an error, `the last run ended without stopping cleanly`, with its last log line, and writes a [crash report](#crash-reports). A stop that began and never finished says so, with the reason it began.

`run/last-run.json` in the data folder holds how the last run ended, and `run/runs.json` the last 20 runs.

**Standard error.** Where nothing else keeps it, as under a Windows service, it goes to `crash/stderr.txt`, and a run that ends badly has its end in the report. A terminal, the tray app's `console.log`, systemd's journal and Docker's log keep it themselves.

## Downloading logs to share

1. Press **Download logs as ZIP**, on any tab of **Settings → WittyLog**. That opens the **Download logs** tab.
2. Leave **Sanitize for sharing** on.
3. Under **How far back**, choose 1, 3, 7 or 14 days.
4. Look through **What will be in it**. It counts what will be replaced, and **Compare some lines, before and after** shows examples. The "before" stays on this page and isn't in the ZIP.
5. Press **Download logs as ZIP**.

The ZIP holds recent logs (every module's lines among them), crash reports, a summary of this server, what [Repair](REPAIR.md) last found and how each module is. It's made on your server when you ask, and nothing is ever uploaded.

**Sanitized** replaces these with placeholders such as `[path-3]`:

| Placeholder | Stands for |
|---|---|
| `[ip-1]` | IP addresses |
| `[host-1]` | Computer and web names |
| `[mac-1]` | Network card addresses |
| `[email-1]` | Email addresses |
| `[user-1]` | Account names |
| `[path-1]`, `[folder-1]` | File paths and folders |
| `[title-1]`, `[library-1]` | Titles of what you own, and library names |
| `[device-1]` | Device names |
| `[name-1]` | Encoded text, which may be something you typed |
| `[hidden]` | Passwords, tokens, keys and logins in web addresses |

The same thing keeps the same number throughout the file, so what happened to it can still be followed. The list of what each number stood for is never saved.

**With sanitizing off,** the file holds your folder and file names, what's in your libraries, account names and network addresses. Keep it for yourself, or read through it before you pass it on. Passwords, tokens and API keys are still taken out.

## What sanitizing leaves in

These stay in a sanitized file, because they're what makes it useful:

- what went wrong and when: messages, levels, areas and times;
- versions, codecs, status codes and timings;
- the server's own routes and source lines;
- file types, such as `.mkv`.

And a few things you might not expect, on purpose:

- **Loopback addresses** such as `127.0.0.1`, and "any address" such as `0.0.0.0`. They identify nobody, and often explain a problem.
- **Session IDs.** They're random, and they're how a story is followed.
- **A name that's an everyday word in the log's own text.** A title called *Error* or a library called *Movies* isn't hidden, because it says nothing about anyone and hiding it would blot out the diagnosis.
- **A one-word title inside a fixed message.** Titles are looked for where the log names them, and message text is the program's own.

Anything that looks like a name, address or path is replaced even if the server doesn't know it, but no check is perfect. Glance through the file if it matters to you.

## From the command line

If the server won't start, you can still get the same file. Neither command needs a running server, and neither changes anything.

```
wittymediaserver logs zip
wittymediaserver logs zip --days 7 -o server-logs.zip
wittymediaserver logs zip --raw
wittymediaserver logs sanitize -o clean.txt server-2026-11-01.log
```

| Command | What it does |
|---|---|
| `logs zip` | Writes the logs as a ZIP in the current folder, sanitized for sharing. `--days` is 1 to 14, and the default is 3. `-o` names the file, and it won't write over one that exists |
| `logs zip --raw` | The same, not sanitized |
| `logs sanitize <file>` | A sanitized copy of any text log, to `-o <file>` or beside it as `<file>.sanitized`, with a count of what was replaced |

Both also take `--data <folder>`. They read the database for the names to hide. If it's too broken to read they say so and carry on, replacing everything that looks like a name, address or path, and any name the logs themselves label as one.

## For developers

The server's logging is the `wms-log` crate (`crates/wms-log`): the categories in `level.rs`, what's taken out of every line in `redact.rs`, the sanitized download in `sanitize.rs`, and the plain explanations in `explain.rs`.

### Categories and levels

Every message belongs to a category. No category means `server`.

| Category | For |
|---|---|
| `playback` | What is played and how: direct play, codecs, tracks, sessions opening and closing. Names titles |
| `transcode` | FFmpeg: command lines, its stderr, how it ended, hardware encoders |
| `discs` | The DVD and Blu-ray engines: navigation, menus, BD-J, and WittyDiagnoser on discs |
| `games` | Runners, cores, controllers, the game stream |
| `tv` | Tuners, channels, the guide, recordings |
| `library` | Scans, metadata lookups, matching, photos and books |
| `modules` | Helpers starting and stopping, module updates and installs |
| `update` | Server updates |
| `remote` | HTTPS, port mapping, discovery, reachability |
| `auth` | Sign-ins, lock-outs, sessions, pairing, two-factor |
| `clients` | What clients report. Only `POST /api/v2/logs/client` writes this |
| `http` | Web requests |
| `sdui` | Server-driven pages: the page editor (publish, roll back, drafts, what failed validation), pages that couldn't be shown, themes, layouts, each profile's own changes. Older code's `ui` means this |
| `modules-store` | The module store: installs, updates and removals, uploads, and every manual override, as [audit records](#audit-records) |
| `emulators` | WittyPlay's standalone emulators: installs, hash checks, licences, emulators added by hand, the sandbox, Docker or native host, capture and its stream, input and settings written, BIOS and keys present, crashes with their last output, macOS permissions |
| `p2p` | Private connections: the node, NAT type, port mapping, relays, devices connecting and their path (direct or relayed), enrolments, revocations, connection tests |
| `remotectl` | Remote Protocol (devices, commands, acknowledgements, drops) and SyncPlay watch parties (rooms, members, hosts, lag, gate waits that timed out) |
| `profiles` | Profile switches, what parental controls refused, screen time used and extra time given. Names profiles |
| `extras` | Media jobs: karaoke separation, canvases, intro detection |
| `storage` | Folders and disks: free space, permissions, and WittyDiagnoser on storage |
| `server` | Starting, stopping, the database, settings, anything else |

### Module logging: levels and options per module

A module's lines follow the level of its area, unless you give the module a level of its own on the **Modules** tab.

### Clients

Apps report to `POST /api/v2/logs/client` ([Client API](CLIENT-API.md)), signed in. A report holds at most 25 events and 64 KB. Each account may send 60 events a minute, and everyone together 600; past that it answers 429, with `Retry-After`.

---

<sub>WittyMediaServer documentation</sub>
