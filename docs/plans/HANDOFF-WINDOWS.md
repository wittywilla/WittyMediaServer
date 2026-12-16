# Handoff: picking the work up on the Windows machine

For the owner's Windows machine, or any Claude session started there, if the work has to move off the Mac. It's
written so a session with **none** of the Mac's context or memory can carry on. Updated by the coordinating session.
Each workstream's own notes are in the design doc it names below.

**Last updated:** 2026-12-15.

---

## 1. What's going on (read this first)

- **0.9.5-alpha** is the last release of today's code (a Go server, an Electron desktop app, Swift and Kotlin apps).
  It's being finished on the release branch `v0.9.0-alpha`. Pull requests: server #1071, #1074, #1075, #1085,
  #1086, #1087 (WittyTV) and the module API version text fixes; WittyPlay #185, #181, #190; WittyMediaClient #269,
  #270, #271, #275; WittyModule #37; WittyModuleCatalog #26. **#1088 and WittyModule#36 (module API 7) are NOT for
  0.9.5:** they move into 0.10.0.
- **0.10.0-alpha is one huge release, all in Rust:** a new server; every module rewritten in Rust and moved out of
  the server into its own repository; a rebuilt open module system (module API 7); a module SDK (the `witty` CLI and
  a GUI, Studio); an SDUI SDK; modules that can become standalone apps; and WittyMediaClient as one native Rust app
  for every platform, with no Electron. The browser web app stays TypeScript. **No Go is left, and there's no
  backwards compatibility.** The 0.10.x releases after it carry other features.
- The plan: [ROADMAP.md](ROADMAP.md), with the targets in [INDEPENDENT-MODULES.md](INDEPENDENT-MODULES.md) and
  [MODULE-API7.md](MODULE-API7.md). The site announced it at wittymediaserver.com/news/everything-in-rust/.

## 2. The owner's standing rules (from the Mac's memory: follow them)

1. **No backwards compatibility**, anywhere, in 0.10.x: no legacy code, aliases, shims or downgrade paths. Rebuild
   drastically when that's better. Move code, don't copy it.
2. **Modules own their code:** the server and apps hold nothing that only one module uses (`MODULARITY.md`).
3. **Robust, to an industry-leading standard.** The owner means it literally.
3a. **Efficiency on low-end hardware is a MAJOR priority:** memory budgets, idle near zero, everything must run on a
    "garbage PC". Budgets are measured in CI, and a change that breaks one doesn't merge.
4. **Make the best call and keep work moving**, but **releases, tags and pushes to release or default branches need
   the owner's explicit go-ahead.** Feature branches and draft PRs are fine.
5. **Never name copyrighted media, products or brands** in issues, PRs, commits, docs, code or fixtures. Never
   publish screenshots of the owner's media.
6. **Tests never play sound** on the machine (mute every media element; close test tabs when done).
7. **Never touch the owner's own server** (port 9797). In emulators, clear the app's data before every pass.
8. **Same look on every platform:** shared UI is drawn identically, with no per-platform variants.
9. **A custom coloured server name** must survive every theme or UI change.
10. **Merges with a lock:** take a lock with `if mkdir <lockdir>`; never remove a lock you didn't just take.
11. **Pick the model for the work:** Fable for design and complex rewrites, Opus for hard debugging, Sonnet for
    routine coding, Haiku for mechanical sweeps. Every session shares one usage limit.
12. **Storage:** on the Mac, new clones go on the STUFF drive (`/Volumes/STUFF/WittyDev/`). On Windows, use the
    owner's equivalent large drive and ask if it isn't clear. Never write into the media folders.
13. Commits end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>` (or the current model's line); PR
    bodies end with `🤖 Generated with [Claude Code](https://claude.com/claude-code)`.

## 3. Setting up the Windows machine

```powershell
winget install Git.Git GitHub.cli OpenJS.NodeJS.LTS Rustlang.Rustup GoLang.Go Gyan.FFmpeg
rustup default stable
rustup target add aarch64-linux-android x86_64-pc-windows-msvc
gh auth login            # as wittywilla; scopes repo, workflow
```

- Go stays only until 0.9.5-alpha is out (the release branch is Go). After that, 0.10.x needs no Go.
- Android work needs Android Studio and its SDK and NDK. Apple builds can't run on Windows: leave those to the Mac.
- Clone into a folder on the large drive, for example `D:\WittyDev\`:

```powershell
cd D:\WittyDev
foreach ($r in 'WittyMediaServer','WittyMediaClient','WittyModule','WittyModuleCatalog','WittyPlay','WittyMediaServer.com') { gh repo clone "wittywilla/$r" }
```

- The release branch `v0.9.0-alpha` shares its name with a tag. Always use `refs/heads/v0.9.0-alpha` or
  `refs/remotes/origin/v0.9.0-alpha`, until it's renamed `alpha` after 0.9.5-alpha.
- Long Rust `target\` folders: set `CARGO_TARGET_DIR` to one folder on the large drive, and turn on Windows long
  paths (`git config --global core.longpaths true`).

## 4. The workstreams, and where each one's notes are

**Mac-only state:** a session's local branches, worktrees and unpushed commits exist only on the Mac until pushed.
Every session has been asked to push its branches as it goes. If a branch named below isn't on GitHub, the work is
still on the Mac.

| Workstream | What it does | Where its notes and work are |
|---|---|---|
| **0.9.5-alpha release** (coordinator) | Gets the PRs above green, merges them in order, version and changelog PR (as #1072 did for 0.9.4), then the Release workflow: `gh workflow run tag.yml -R wittywilla/WittyMediaServer -f version=0.9.5-alpha -f branch=v0.9.0-alpha`. Signing waits for the owner's approval in the `release` environment | This file; the PRs |
| **Plans** (coordinator) | The 0.10.x roadmap and plans | Branch `independent-modules` in WittyMediaServer: `docs/plans/ROADMAP.md`, `INDEPENDENT-MODULES.md`, `MODULE-API7.md`, this file |
| **Repo cleanup** | 963 stale branches deleted (backups are on the Mac's STUFF drive), community-file PRs in every repo, labels. **Held until 0.9.5-alpha is out:** `settings.sh` (squash only, delete branches on merge) and `channels.sh` (rename `v0.9.0-alpha` to `alpha`, add `beta`, `stable`, `nightly`, `testing`, rulesets). The owner chose `alpha` as the default branch in every repository (2026-12-15). Branches in use: **`testing` → `nightly` → `alpha`**. Feature PRs go to `testing`; `nightly` is promoted from it and builds the nightlies; what proves stable goes to `alpha`, where releases are tagged. `beta` and `stable` are unused placeholders for now. | Branch `repo-cleanup`, draft PR #1092: `docs/plans/repo-cleanup/REPO-CLEANUP.md` (with its own Windows section) and `scripts/` (`labels.sh`, `settings.sh`, `channels.sh`). Blank `beta` and `stable` branches already exist in all 26 repos. Backups stay on the Mac's STUFF drive |
| **Module system and module SDK** | Module API 7 rebuilt; the Rust `witty` CLI, Studio, the standalone host and the conformance suite | `docs/plans/MODULE-SYSTEM-0.10.md` on its server branch, plus its WittyModule branch |
| **SDUI SDK** | SDUI 9 schemas, 132 checked fixtures, lint rules, the Rust `witty-sdui` crate (lays out a scene that the client paints), `witty sdui …` and an editor in Studio | `docs/plans/SDUI-SDK-0.10.md` on its server branch, plus its WittyModule branch and the shared notes `module-sdk-sdui-boundary.md` |
| **Web app on SDUI 9** | The browser app (`web/`) draws SDUI 9 from WittyModule's generated `screens.ts` and proves it with the golden cases in headless Chrome. On Windows: `cd web && npm ci`, clone WittyModule at the commit in `web/sdui-sdk.json`, build `witty` (`cargo build --release --bin witty`), then `WITTY_MODULE=<clone> WITTY=<witty.exe> npm run test:screens`. Chrome or Edge is found by `scripts/cdp.mjs`, or set `WV_BROWSER`. 92 of 132 cases match. The other 40 wait on a WittyModule fix (line limits for parts that aren't drawn) | Branch `web-sdui-9` and its draft PR; `web/tests/screens/README.md` |
| **Rust server** | The new Rust server: the host only, with modules outside | `docs/plans/RUST-SERVER.md` on its server branch, plus its Rust workspace |
| **Rust WittyMediaClient** | One Rust app for every platform, replacing the Electron, Swift and Kotlin apps | `docs/RUST-REBUILD.md` on branch `rust-rebuild` in WittyMediaClient |
| **Website** | The Rust announcement is published (WittyMediaServer.com #70) | wittymediaserver.com/news/everything-in-rust/ |

### After 0.9.5-alpha is out: the branch switch, in order

1. Run, from #1092's `docs/plans/repo-cleanup/scripts/`: `channels.sh` (creates `testing` and `nightly`, retargets
   open PRs, renames `v0.9.0-alpha` to `alpha` and makes it the default, adds rulesets), then `workflows.sh` (one PR
   per repo into `testing`), then `settings.sh`. Promotions (`testing` into `nightly`, `nightly` into `alpha`) are
   merge commits. `testing` is squash only.
2. **Before** `DELETE_OLD=1`: check what `main` and `master` hold that `v0.9.0-alpha` lacks (on the server,
   `master` has the Release workflow's merges and dependabot PRs). Bring anything needed into `testing` first.
3. By hand in the server: `release-tracking.yml` filters on `v[0-9]*` branches, and `pairing-lab.yml` runs its
   nightly on "the newest release branch". Both need updating for `testing`, `nightly` and `alpha`.
4. Nightly **publishing**: the kit's new `nightly.yml` (WittyModule #39) only runs the checks each night. Publishing a
   rolling nightly pre-release needs `release.yml`'s build split from its tagging. That's for the WittySDK work.
5. Required status checks: turn them on with `CHECKS=test` for modules once the job names are settled.

To find each session's branches on GitHub:

```powershell
foreach ($r in 'WittyMediaServer','WittyMediaClient','WittyModule') { gh api "repos/wittywilla/$r/branches?per_page=100" --paginate -q '.[].name' | Select-String -NotMatch 'dependabot' | ForEach-Object { "$r  $_" } }
gh pr list -R wittywilla/WittyMediaServer --state open --draft
```

## 5. Picking it up

1. Read this file, then [ROADMAP.md](ROADMAP.md), then the design doc of the workstream you're taking.
2. Check what's on GitHub against the table above. Anything missing is still on the Mac; ask the owner whether the
   Mac can push it first.
3. **Don't run two sessions on the same workstream** on the Mac and on Windows at once. Ask the owner which machine
   owns which workstream before you start.
4. The decisions still waiting for the owner are listed at the end of [ROADMAP.md](ROADMAP.md#decisions-waiting-for-the-owner).
