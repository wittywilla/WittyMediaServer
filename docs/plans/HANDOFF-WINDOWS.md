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

## 3a. The Windows PC as the shared build machine (set up 2026-12-18)

The owner's Windows 11 PC is the project's shared build and test machine. It has 64 GB of RAM, 20 threads and about 680 GB free on D:. It runs Windows builds natively and Linux builds in WSL. Any session can use it. Send heavy builds, full test runs, Windows checks and Linux/musl checks here instead of the Mac.

### Connection

- SSH alias `windows-pc`, defined in `~/.ssh/config` on the Mac: 192.168.1.224, user `WittyWilla`, key `~/.ssh/witty_windows`, with keepalives every 30 s so long builds don't drop.
- Access is by key only. The key is in `C:\ProgramData\ssh\administrators_authorized_keys`. Nobody types a password.
- The default SSH shell on the PC is `cmd.exe`. It mangles nested quotes, `$`, `|` and `&&`. **Don't hand-quote commands through it.** Use the two helpers below.

### The helpers (on the Mac, `/Volumes/WittyDev/shared/bin/`)

| Command | Runs | How |
|---|---|---|
| `wsl-run 'cmd'` or `wsl-run < script.sh` | bash in WSL (distro `witty-linux`, user `witty`, login shell) | The script goes over stdin to `wsl -d witty-linux -- bash -ls`, so no Windows shell parses it. |
| `pc-run 'ps code'` or `pc-run < script.ps1` | PowerShell on Windows | The script is copied to `D:\WittyDev\tmp\` and run with `-File`, then deleted. |

Both pass the exit code back, and both accept a heredoc:

```bash
/Volumes/WittyDev/shared/bin/wsl-run <<'EOF'
wb WittyMediaServer rust-server-0.10 core "cargo test --workspace"
EOF
```

### Building pushed code

Both build helpers check out a **pushed** branch or sha from GitHub, so push first. Each repo has one mirror, and each session (`<name>`) gets its own worktree and target dir. Each target dir is touched by only one session, so builds never collide.

**Linux (WSL), `wb`:**

```bash
/Volumes/WittyDev/shared/bin/wsl-run 'wb <Repo> <branch|sha> <name> "cargo test --workspace"'
```

- Mirror `~/mirrors/<Repo>.git`, worktree `~/wt/<name>/<Repo>`, target `~/cache/<name>-<Repo>`.
- Toolchains: Rust 1.96 (default) with `x86_64-unknown-linux-musl`, plus any version a repo's `rust-toolchain.toml` pins, which rustup fetches on first use.
- Tools: sccache (shared, 150 GB, on via `~/.profile`), cargo-bloat, ffmpeg, clang/lld, musl-tools.
- Resources: 48 GB of RAM, 20 cores and 16 GB of swap (`C:\Users\WittyWilla\.wslconfig`). The distro's disk is `D:\WittyDev\wsl\ubuntu`.
- git signs in through Windows `gh.exe` (`credential.helper`), so private repos work.

**Windows (native), `wb.ps1`:**

```bash
/Volumes/WittyDev/shared/bin/pc-run 'D:\WittyDev\bin\wb.ps1 -Repo <Repo> -Ref <branch|sha> -Name <name> -Cmd "cargo +1.96 test --workspace"'
```

- Mirror `D:\WittyDev\mirrors\<Repo>.git`, worktree `D:\WittyDev\wt\<name>\<Repo>`, target `D:\WittyDev\cache\<name>-<Repo>`.
- Toolchains: MSVC 1.95, 1.96 and 1.100.1, with the VS 2022 Build Tools.
- sccache for Windows is in `D:\WittyDev\cache\sccache` on **port 4227**. The WSL sccache uses the default 4226, and WSL2 shares localhost ports with Windows, so the two must differ.

### Testing code that isn't pushed

Make a bundle, copy it over and build from it:

```bash
git bundle create /tmp/x.bundle HEAD
scp /tmp/x.bundle windows-pc:D:/WittyDev/tmp/
```

Then, in WSL, run `git clone /mnt/d/WittyDev/tmp/x.bundle ~/wt/<name>/<Repo>` and build there.

### Rules

- Don't change Windows system or security settings, drivers, the firewall, or the OpenSSH `DefaultShell`. Dev tools via winget or apt are fine.
- Don't run anything that plays sound. Mute media, and use `-an` or a null audio sink in ffmpeg tests.
- Never touch port 9797.
- Clean up your own worktree and target dir when your branch merges.

### Troubleshooting

| Symptom | Cause | Fix |
|---|---|---|
| `The system cannot find the path specified.` / `'{' is not recognized` | cmd.exe parsed your quoting | Use `wsl-run` or `pc-run`. |
| `sccache: Server startup failed: Address in use` | The Windows and WSL sccache servers share a port | `wb.ps1` sets `SCCACHE_SERVER_PORT=4227`. Set it in your own Windows commands too. |
| A WSL change to `/etc/wsl.conf` has no effect | The distro is still running | `ssh windows-pc "wsl --terminate witty-linux"`. |
| `gh auth status` invalid over SSH | The Windows credential vault can't be read over key-based SSH | The token is in `%APPDATA%\GitHub CLI\hosts.yml`, set with `gh auth login --insecure-storage`. |
| SSH times out | The PC is asleep or off | Ask the owner. Don't retry in a loop. |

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
