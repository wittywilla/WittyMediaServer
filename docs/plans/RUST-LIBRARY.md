# The Rust server: library and playing (RS3 and RS4)

The plan for the library and playing core of the Rust server: scanning and watching folders, metadata and pictures,
direct play, remux and transcode (hardware encoders included), subtitles, sound tracks, resume points and watched
state. Its rows are [parity/library.md](parity/library.md) (LIB-*) and [parity/playing.md](parity/playing.md)
(LIB2-*), and their routes in `parity/routes-*.md`. The whole server's design is [RUST-SERVER.md](RUST-SERVER.md),
which owns the architecture; this plan only adds to it.

**Branch:** `rust-library`, off `rust-server-0.10`, merged back by pull request.

## Resume here (2026-12-17, at the weekly usage limit)

**Open PRs**
- #1117 `rust-library` → `rust-server-0.10`: core has approved it (both swap must-fixes are in db4cc5db) and merges it when CI is green. The last push is up to date with the base and has fixes for the licence headers, the Linux "text file busy" stand-in FFmpeg and the Windows folder date in a test. If CI still fails, read the failing job's log (`gh api repos/wittywilla/WittyMediaServer/actions/jobs/<id>/logs`), fix it, merge the base again, and check `cargo tree --locked` before pushing.
- #1126 `lib/child-shim` → `rust-library`: once #1117 merges, retarget it to `rust-server-0.10` (`gh pr edit 1126 --base rust-server-0.10`) and tell core. Its diff is one line plus the dependency.

**In flight:** nothing. No workers are running, and every branch is merged and pushed.

**Next three**
1. The library scan job: walk, probe, identify, describe, pictures. It must be pausable, yield to playback, keep missing items, store `min_age` through `ratings::age_for`, send `Change::Items`, call `Logos::after_scan`, call `Engine::recover` per root at start, and call `set_identified_by` when a module's scan hook identified an item.
2. Routes and contract: `api/items.rs`, `api/playback.rs`, the logo routes (listed in the shared notes, rust-library-state.md) and `library-scan.yaml`, with the owed playback.yaml fields. Then rerun wms-contract and update this branch's rows in parity/library.md and playing.md.
3. Disc media transcode on the host: bounds-check the extents, with offset -1 as zero fill. The guarded reader checks every pack for scrambling, and FFmpeg reads a pipe only.

The other gaps are in the shared notes: the screen-time hooks, LIB-142..146, the brands for logo credits, the Tdarr and logo HTTP transports, and the untested parts of LIB2-110/111/113/115.

## Crates

| Crate | Holds | Database |
|---|---|---|
| `wms-media` | `MediaInfo` (what a file holds), ffprobe and FFmpeg as child processes, Rust header readers, finding FFmpeg, encoders, hardware tests, machine classes | No |
| `wms-guard` | The encryption guard. FFmpeg takes only a `Checked` input | No |
| `wms-scan` | Walking folders, reading names (titles, years, episodes, parts, extras, rules), sidecar files (NFO, wittyinfo, JSON, pictures), subtitles beside media, music tags and grouping, playlists, metadata folder | No |
| `wms-metadata` | Metadata sources (TMDB, TheTVDB, TVmaze, AniList, Wikidata, Wikimedia Commons), match scores, cleaning what a service sends | No |
| `wms-pictures` | Thumbnails at fixed widths, the image cache and its limits, checking pictures by their bytes, cleaning SVG, made posters | No |
| `wms-play` | The plan (direct, remux, transcode, with reasons), device profiles, quality, HLS sessions, FFmpeg command lines, pacing, library conversion | No |
| `wms-library` | The library's records and jobs: running scans, items, progress and watched state, search, parental checks on titles, screen time | Yes |

Everything below `wms-library` is pure: it takes paths, bytes or `MediaInfo` and gives back facts, so it is tested
with tables and generated files, without a database.

## Decisions

Made without waiting, as the owner asked. Each with its reason.

1. **The library's SQL lives in `wms-library`**, not `wms-core`. RUST-SERVER.md puts SQL in `wms-db` and `wms-core`;
   a third place keeps two sessions out of each other's files, and `wms-library` still never sees HTTP. (2026-12-16)
2. **One `items` tree** instead of 0.9's `items`, `shows` and `seasons` tables: a show, season, album artist and album
   are items with children. One way to list, search, limit and picture everything. (2026-12-16)
3. **`MediaInfo` is the one shape a probe gives**, whoever read the file (ffprobe or a Rust reader). It is stored as
   JSON per file, so adding a fact needs no migration. (2026-12-16)
4. **Migrations** are on the library's own track: `crates/wms-library/migrations/`, run with
   `db.steps("library", …)` when `Library::start` runs, as agreed with rust-server. They never collide with another
   area's numbers, and they don't alter other areas' tables: library options are in `library_options`. (2026-12-16)
5. **Parallel work:** each area is ported by its own worker in its own git worktree and crate, from the Go source and
   tests, then merged here. Workers never touch another crate. (2026-12-16)
6. **Extras folders are walked.** Go's walk never entered a folder named `extras`, and extras were attached only by
   hand or by a rule. The new walk enters the usual extras folders (Trailers, Featurettes, Behind The Scenes, Deleted
   Scenes, Interviews, Shorts, Extras, Bonus) and attaches what it finds, by folder name or file ending, to the film
   alone in the folder above. Nothing is lost, and a common layout now works without rules. (2026-12-16)
7. **Small crates over hand-written code where it matters:** `regex-lite` for file names (linear time, like Go's
   RE2), `encoding_rs` for subtitle codepages, and `unicode-normalization` for accent folding. Each is small, widely
   used and safe. Parity needs the full character sets the Go server read. (2026-12-16)
8. **Picture widths round down**, as RUST-SERVER.md says: a device never gets a picture wider than it asked for, and
   an ask past 2560 gets the widest copy, never the original. Go rounded up; `Rounding::Up` stays in `wms-pictures`
   for tests only. (2026-12-17)
9. **A picture that keeps failing is given up after 3 tries and tried again after an hour.** Go gave up on the first
   failure. The row asks for "a few tries", and one bad read shouldn't hide a picture for an hour. (2026-12-17)
10. **RAW and PSD previews belong to WittyPhotos** (LIB-095, a module row). The server's picture crate only builds
    their FFmpeg arguments. (2026-12-17)
11. **Subtitle text with no declared charset takes a hint from its language** (Shift_JIS for Japanese, Windows-1250
    for Czech...) before falling back to Windows-1252. Go read only a declared charset, so such files came out
    garbled. (2026-12-17)

## Order

1. Foundations: schema, crates, `MediaInfo`. **Done.**
2. Wave one, side by side: probing; names and extras; subtitles and music tags; the playback plan; pictures.
3. Wave two: encoders and hardware; sidecars, NFO and metadata folder; metadata sources and matching; HLS sessions;
   library conversion.
4. `wms-library`: scans end to end, items, progress, search, limits, screen time. Then the routes in `wms-http`.
5. Budgets: a scan of generated media and a transcode in the memory and CPU job.

## Windows handoff

- Everything builds with `cargo build --workspace` on Windows. FFmpeg is found the same way as on the other systems
  (beside the program, then `PATH`).
- Windows-only code: file ids (the file index from `GetFileInformationByHandle`) in `wms-scan`, and process priority
  and job objects for FFmpeg in `wms-media`. Each is behind `cfg(windows)` with a test that runs on the Windows CI
  runner.
- Hardware encoders to try on Windows: NVENC, Quick Sync (`qsv`), AMF. Each is tested with a tiny real job at start.

## Contract changes owed (from the playback plan, LIB2-001..029)

`wms-play`'s device mirror has optional fields that `api/client/playback.yaml` doesn't have yet. They go into the
contract with the playback routes. Each defaults to the safe value when left out:

- `VideoSupport.codecTags`;
- `SubtitleSupport.embedded`, `sidecar` and `hls`;
- `PlaybackDevice.surround` and `switchAudio`.

Track indexes in requests are positions among the sound tracks, and among the subtitle tracks, not FFmpeg stream
indexes. HLS is always fragmented MP4.
