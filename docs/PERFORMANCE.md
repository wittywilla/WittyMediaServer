# Performance

How heavy the server is on the machine it runs on, measured the same way for each release so that one can be compared with the next. This page is for people working on the server: running it doesn't need any of this.

- [What is measured](#what-is-measured)
- [Budgets](#budgets)
- [Results](#results)
- [What was found, and where it went](#what-was-found-and-where-it-went)

## What is measured

The Rust server is measured by `scripts/rust/budgets.py`, against `scripts/rust/budgets.json`; the script says how to
run it. The results below were measured on the Go server with its benchmark, which left with that server.

## Budgets

Since 0.8.4-alpha (#643) every pull request is held to budgets, in two checks. A change that goes over fails with a message naming the figure, what it measured and what it may be.

**The web app** (`web` job, step *Web download budget per route*): `web/scripts/bundle-budget.mjs` builds the app with Vite's manifest and adds up, for each route in `web/bundle-budget.json`, the scripts and stylesheets a first visit fetches before anything is drawn, compressed as the server sends them: the app's entry with everything it imports, and the route's own page code with everything that imports. It also caps any one script (pdf.js and hls.js aside). Run it yourself from `web/`:

```bash
node scripts/bundle-budget.mjs
```

When a route goes over, the message lists its largest files. Fetch what the page doesn't need at first with `lazy()` or `import()`: a dialog when it opens, an editor when it's asked for, a page that only a signed-out visitor sees. Raise a budget only when the extra is worth it on a slow TV or phone, and say why in the pull request.

**The server** (`rust.yml`): `scripts/rust/budgets.py` with `scripts/rust/budgets.json`, on one processor core with 256 MB of
memory. Going over an idle budget fails the build; going over another warns.

[Minimum hardware](MINIMUM-HARDWARE.md) was measured on a container held to two processors and 3 GB, with no graphics card.

## Results

All on one laptop: an Intel Core i7-12700H (14 cores, 20 threads) with 64 GB of memory, Windows 11, and Ubuntu in WSL on the same machine. The demo media was read from `D:` (on Linux through WSL's `/mnt/d`, which is much slower to look through than a Linux disk). The machine was running a dozen other builds and tests the whole time, at 100 % of its processors much of it, so **every time below is slower and more spread out than on a quiet machine**: compare the counts.

### 0.7.0-alpha, before the work in #89

The server as it was at the start of 0.7.0-alpha (0.6.2-alpha), 4 November 2026.

**Windows**, with 11 libraries of the demo media (books and photos need modules, so they weren't scanned):

| | |
|---|---|
| Start-up | median 3.4 s (2.1 to 18.9) on a new data folder, 4.0 s (1.6 to 9.6) again: the machine was at its busiest |
| Idle, no libraries | 0.05 % of one core, RSS 34 MB, Go heap 3.5 MB live, 27 goroutines |
| Idle, after the scans | 0.00 % of one core, RSS 46 to 48 MB, Go heap 4.1 MB live, 27 goroutines |
| Scanning, peak RSS | 49 MB |
| First scan of music, 521 files | 174 to 236 s, 5.6 to 6.3 s of the server's processor time (the rest is FFmpeg reading each file) |
| `GET /api/media-types` | **p50 14.4 s, p95 145 s**: DjVuLibre looked for on PATH every time |
| `GET /api/settings` | **102 statements** a request |
| `GET /api/home` | 33 statements, 1.2 MB allocated a request |
| A poster asked `?w=300` | **the whole picture: 1.6 MB** for one demo poster, 503 KB for another |

**Linux** (WSL), with 7 libraries (films, TV, music, podcasts, home videos, music videos and commercials: 764 files):

| | |
|---|---|
| Start-up | median 212 ms (202 to 251) on a new data folder, 139 ms (113 to 253) again |
| Idle, no libraries | 0.010 % of one core, RSS 43 MB (41.5 MB once Go has given back what it can), 27 goroutines |
| Idle, after the scans | 0.007 % of one core, RSS 45 MB (42.8 MB), 27 goroutines |
| Scans with nothing changed | 0.3 to 43 s a library, under 1.2 s of processor each: looking through folders on `/mnt/d` |
| `GET /api/settings` | 102 statements, 138 KB allocated a request |
| `GET /api/home` | 23 statements, 1,032 KB allocated a request |
| `GET /api/media-types` | 1.4 ms: looking through PATH is quick on Linux |

**Query plans:** the statements a request makes on `items`, `progress` and the photo, game and creator tables use an index. What reads a whole table:

- **Once at start-up:** upkeep such as filling in rating ages and the games' queue (two of these read all of `items`), clearing expired sessions, and marking interrupted jobs.
- **Small tables, on requests:** `libraries` (a row for each library), `collections` and `listings`.
- **`shows`, in Browse's queries:** they ask for `(? = 0 OR s.library_id = ?)`, which stops SQLite using the index on `library_id`, so every show in every library is looked at. That costs little at a few thousand shows; it's the first thing to look at if Browse slows down on a large TV library.

The sorts without an index are of the few rows already found (a page of a list, a library's genres). No index was missing for the demo media.

### 0.7.0-alpha, after

The same, with #146, #199, #214, #218 and #273 merged locally. Linux, back to back with the run above:

| | Before | After |
|---|---|---|
| Goroutines while idle | 27 | 25 |
| Wake-ups a minute while idle (the server's own, two runs of each, 3 minutes each) | 89 to 144 | 85 to 141: no change that can be told from the noise. The two disc sweeps woke at the same moments as the HLS sweep, which still runs |
| `GET /api/settings` | 102 statements, 138 KB allocated | 3 statements, 20 KB |
| `GET /api/home` | 23 statements, 1,032 KB | 19 statements, 914 KB |
| A poster asked `?w=300` (item 226) | 1,660,855 bytes, 1 open of the media drive | 25,255 bytes, 1 open of the media drive |
| Its time, five requests | 74 ms to 2.8 s | 18 to 34 ms |
| `GET /api/media-types` on Windows | 2 to 12 s per lookup of DjVuLibre | about 100 ns after the first (`BenchmarkHasDjVu`) |
| Idle CPU and memory | 0.010 %, RSS 43 MB | 0.028 %, RSS 40 MB: the same, within what the busy machine moves them |
| Start-up again | median 139 ms | median 124 ms: the same, within the noise |

Totals of statements over a whole run don't compare between runs: the benchmark looks at a scan's progress every quarter of a second, so a scan that takes longer on a busy machine adds statements of its own.

### 0.8.4-alpha, a small machine (#643)

A Linux container held to **two processors and 3 GB, with no graphics card** (`docker run --cpus 2 --memory 3g`), on the same laptop, with a 2,000-item library from `scripts/perf/make-media.sh` (1,500 films, 500 songs) on WSL's own disk. Before is `v0.8.4-alpha` as it was (b724c3a5), after is #657. Scans were run before and after back to back, twice, as the machine's load moved them.

| | Before | After |
|---|---|---|
| Idle, after the scans: processor | 0.22 to 0.32 % of one core | **0.044 %** |
| Idle: wake-ups a minute | 3,720 to 3,990 | **400 to 465** |
| Idle, after the scans: Go heap live / RSS | 13.5 / 80 MiB | 9.6 / 74 MiB |
| First scan, 1,500 films | 150.6 s, 167.1 s | **100.4 s, 96.1 s** |
| First scan, 500 songs | 15.8 s, 14.6 s | 14.8 s, 14.3 s |
| `/api/browse/facets` on 1,500 films | 597 KiB, 28,277 objects a request | 505 KiB, 26,016 |
| Web: a first visit to Home (scripts / stylesheets) | 349.1 / 72.7 KB | 327.9 / 69.3 KB |
| Web: a second visit to Home | 424 KB (the 350 KB font again) | **24 KB** |
| Web: scrolling the 1,500 films to the end | 298,565 component renders | **2,219** |
| Transcode start, 1080p forced, to the first segment | 2.2 s | 2.2 s (libx264 on two processors; the GPU's job) |

## What was found, and where it went

| What | Where it went |
|---|---|
| The formats page and DjVu books looked for DjVuLibre on PATH every time: seconds on Windows | #118, PR #146 |
| Posters asked for smaller came whole for everything but games; then, checking a poster was inside a library looked at the media drive 37 times | #178, PR #199 (posters, backdrops up to 1920, show and season art, remote art, video frames at least 480) |
| Settings took a statement for each of a hundred settings | #200, PR #214 |
| DVD and Blu-ray sessions were swept every minute from start-up, with no disc open | #215, PR #218 |
| Home read progress once for each library | #252, PR #273 |
| A minimum hardware guide, from these figures and FFmpeg's | #113, PR #269 |
| Start-up ran FFmpeg twice, one after the other, before the database opened | #164, PR #226 (by #81's work) |
| `internal/hls` sweeps every 30 s from start-up, and its live sweep every 5 s once a live stream has been watched; `GameMeta` wakes every 5 minutes with no games | Noted in #215, for the chats changing `hls.go` and for later |
| Go's memory settings (`GOGC`, `GOMEMLIMIT`) | Left as they are: the server's own heap is about 4 MB live while idle and its RSS peaked at 49 MB while scanning, and only 1 to 3 MB is ever waiting to go back to the system. The memory that matters is FFmpeg's (hundreds of MB a conversion, see [Measuring FFmpeg](FFMPEG-BENCHMARK.md#figures)), which these settings don't touch |
| Missing indexes | None found for the demo media; the benchmark's plan list is there to catch one in a later release. Browse's `(? = 0 OR …)` on shows is noted above, not changed |
| Scans with nothing changed, on a slow drive | Up to 43 s a library on `/mnt/d` with under a second of processor: the time is in looking through the folders, as each unchanged file is passed over without reading it. Not changed |
| Not measured yet | Libraries that need a module (books, comics, photos, discs, games), and how long module helpers take to start: the benchmark doesn't install modules. Next time, with `WMS_TEST_CATALOG` |
| Go's execution trace (`logTrace`, on by default) woke an idle server about 3,500 times a minute and took four times its idle processor | #643: off by default on tiny and small machines |
| A server in a container held to two processors counted the host's 20 | #643: `pace` counts `GOMAXPROCS` |
| A scan ran ffprobe and the thumbnail one after the other, film after film | #643: the next films' details are read ahead (`scan_ahead.go`) |
| Fonts and icons had no tag to ask again with, so every visit fetched them | #643: an ETag from their content |
| A big grid drew every card again for each page of items | #643: card views kept by node, and a press context that stays the same |
| The shell's first download carried the layout editor and the sign-in page | #643: fetched when they're needed |
| The hang watchdog asks the server for `/api/health` every 2 s on a new connection: most of the remaining 400 wake-ups a minute | Left: finding a hang quickly is worth it |
| Home's largest picture is drawn 9 to 12 s after the page (LCP) in the headless measurement, with the processor slowed four times | Not looked into: the hero picture, for a later pass |
| Most of a facets request is SQLite's driver reading rows: 1,500 films, 505 KiB | Left; a cache by library would be the next step on a large library |

---

<sub>WittyMediaServer documentation</sub>
