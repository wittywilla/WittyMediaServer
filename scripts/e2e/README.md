# The end-to-end run

Each part of the 0.10 rewrite has its own tests. This run proves the parts work **together**: the real Rust server,
real modules built from their Rust branches, and the web app in a real browser, going through the flows people use.
Every step names the parity rows (`docs/plans/parity/`) it proves, so the report says which rows are proven end to
end.

CI runs it on every push to `rust-server-0.10`, and on pull requests into it (`.github/workflows/e2e.yml`). The
report is the run's summary and its `e2e-report` artifact (`e2e-report.md`, `e2e-report.json`, the server's log and
the web app's screenshots).

## What it does

1. Starts the server program on a new data folder, on `127.0.0.1` and a free port. It is given a config file of its
   own, so a `config.toml` of a server on the same computer is never read. Port 9797 is never used: the run stops if
   the server ever lands on it.
2. Makes a tiny media set with FFmpeg: test pictures and digital silence, with made-up names (two films, a show with
   two episodes, a song). Never anyone's real media.
3. Installs the modules `scripts/e2e/modules.json` pins, packed and signed with a key made for the run.
4. Goes through the scenarios, in order:

| Scenario | What a person does | Owner |
|---|---|---|
| accounts | first-time setup, signing in and out, adult, kids and guest profiles, switching, passwords, sessions | core |
| libraries | adding films, shows and music libraries over the media, scanning them | library |
| items | the lists and item pages a scan makes: titles, years, lengths, shows, seasons, episodes, search, progress | library |
| playback | direct play with range requests; HLS for a device that can't open the file, segments checked with ffprobe | library |
| screen-time | a kids profile outside its hours can't start; a one-minute allowance runs out and the server stops the stream; extra time | core |
| modules | every module installs, turns on only with what it asks for, answers its routes, views and settings through the server | core, sdk |
| discs | a synthetic DVD is scanned, takes WittyDVD's play route, and its player session opens through the module | discs |
| wittytv | WittyTV makes a channel from the films library and its guide lists them | wittytv |
| web | the web app loads in headless Chromium, the administrator signs in through its form, Home comes from SDUI | client, sdui |

Each step **passes**, **fails**, is **pending** (its piece isn't in this build: a route the contract marks planned
and the server answers 501, a module host that isn't merged, a module with no repository) or is **blocked** (a step
it needs didn't pass). Nothing is skipped without a reason in the report. A run fails when a step fails; pending
doesn't fail it.

**Nothing makes a sound.** Media is checked with ffprobe and never played. Chromium runs with `--mute-audio`, and
every media element on the page is silenced before the page's code runs.

## Running it

On macOS or Linux, from the repository's root, with FFmpeg on the path:

```bash
(cd web && npm ci --ignore-scripts && npm run build:app)        # the web app goes inside the program
cargo build -p wms-server
python3 scripts/e2e/build-modules.py --out ../e2e-packages        # optional; slow the first time
(cd scripts/e2e/web && npm ci && npx playwright install chromium) # optional: the web check
python3 scripts/e2e/e2e.py --server target/debug/wittymediaserver --packages ../e2e-packages --report ../e2e-report
```

- `--only <scenario>` runs one scenario and those it needs. `--no-web` leaves out the browser.
- `--work <folder>` keeps the run's folder (the server's data and log) instead of a temporary one.
- `build-modules.py --local wittytv=<checkout>` builds a module from a local checkout, for one with no pushed branch.

**On Windows** (the owner's PC, for manual runs), in PowerShell, with FFmpeg, Python 3, Node and Rust installed:

```powershell
cd web; npm ci --ignore-scripts; npm run build:app; cd ..
cargo build -p wms-server
python scripts\e2e\build-modules.py --out ..\e2e-packages
python scripts\e2e\e2e.py --server target\debug\wittymediaserver.exe --packages ..\e2e-packages --report ..\e2e-report
```

From the Mac: push the branch, then
`pc-run 'D:\WittyDev\bin\wb.ps1 -Repo WittyMediaServer -Ref <branch> -Name e2e -Cmd "powershell -File scripts\e2e\windows.ps1"'`
(`/Volumes/WittyDev2/shared/WINDOWS-PC.md`).

## What the server cost

Each report ends its summary with what the server cost during the run: its program size, memory and processor use
when idle after setup, the most memory it held overall and in each scenario, and its processor time. Memory is
measured on Linux, the way `scripts/rust/budgets.py` does it. Nothing here fails the run. The owner's rule is that
the server must run well on low-end hardware, but never at the cost of what it has to do, so only `budgets.py`'s idle
checks fail CI. CI's base run uses the server as it ships, a musl release build, and passes `--release`: the report
compares its numbers with `budgets.json` and marks any measure over its budget. Those numbers come with real media
and modules installed, so they can sit above `budgets.py`'s bare-server ones. The preview runs are debug builds,
compared only with earlier runs.

## Adding a step

Steps are small functions in `scripts/e2e/scenarios/`. A step names its rows, says what a person does, and uses only
what an app uses: the HTTP API with a bearer token, a playback URL with no header, the web app's own pages.

```python
@t.step(["RT2-004"], "the administrator adds a library", owner="core")
def _():
    lib = t.admin.post("/libraries", {"name": "Films", "kind": "movies", "folders": [media["films"]]}, expect=201).json
    assert lib["kind"] == "movies", lib
```

- A row id that no parity page has stops the run, so a typo can't count as proof.
- `t.need(condition, why)` marks the step pending when its piece isn't built yet. A call answering 501 is pending by
  itself.
- `alone=True` runs a step even after an earlier step in its scenario broke.
- Pick flows that people use most first: signing in, Home, libraries, playing, then the rest of the parity pages.

## Moving the pins

`modules.json` pins each module to a commit, as modules pin the SDK, so a push to a module never changes this run
without a change here. `python3 scripts/e2e/build-modules.py --bump` moves every pin to its branch's head (and the
disc maker's WittyDVD pin with it); commit the result. The `sdk` pin is the witty CLI that packs, at the commit the
server's module host is built against.

## The preview runs

CI also runs the scenarios on **preview** builds, one per group in `preview.json` (now `preview-library`, and `preview-screens` for the server-drawn pages of #1166). Each is
the base with that group's open branches merged at their pinned commits, so their pieces are tested end to end before
they land. Groups keep apart branches that can't go into one build. When a group empties, take its leg out of the
workflow's `variant` lists. Within a group, a branch that doesn't merge cleanly is left out and named in the report.
Only the base run fails the job. The previews' failures are reported and sent to their owners.

To run a preview locally, make a throwaway worktree and run `python3 scripts/e2e/preview.py library merged.json` in
it. Build the server there, then pass `--preview merged.json` to `e2e.py`. `build-modules.py --bump` moves these pins
to the branch heads as well.

## The Rust client's journeys

Scenario `client` runs WittyMediaClient's journey tests (`cargo test -p witty-client --test journey`) against this
server. It runs at the commit pinned under `client` in `modules.json`, and CI checks the client out beside the server.
The client gets the server's address, its own accounts and the scanned films as `WITTY_SERVER`, `WITTY_DATA` and
`WITTY_E2E_*`, which are also written to `<work>/client.env`. Journeys that fail only because the server doesn't
render screens yet (`POST /screens` answers 501) are pending, not failing. Locally: `e2e.py --client <checkout>`.
