# Contributing to WittyMediaServer

For developers changing the server. This page covers how to build it, test it and send a change, even if you haven't worked on a Go or React project before.

## Reporting a problem or asking for a feature

- **Something's broken:** open an [issue](https://github.com/wittywilla/WittyMediaServer/issues/new/choose). Issues are only for faults.
- **An idea or a feature request:** post it in [Discussions → Ideas](https://github.com/wittywilla/WittyMediaServer/discussions/categories/ideas), or upvote one that's there. Features the maintainer plans carry the **planned** label. A planned feature becomes an issue or pull request when work on it starts.
- **A security problem:** report it privately, as [SECURITY.md](SECURITY.md) says.

## What you need

| Tool | Version | Get it |
|---|---|---|
| Go | 1.26 or newer | [go.dev](https://go.dev/dl/) |
| Node.js | 24, as CI uses | [nodejs.org](https://nodejs.org/) |
| FFmpeg | any recent build | [ffmpeg.org](https://ffmpeg.org/download.html), or the copy inside a release archive |
| Git | any | [git-scm.com](https://git-scm.com/downloads) |

FFmpeg is needed to run the server. Tests that stream through it skip without it.

## How the code is split

The server and its modules are separate projects. **Discs, games, photos, readers, tuners and the rest each live in a repository of their own**, and a server installs them at run time. The server's source holds none of their code. [Repositories](docs/REPOSITORIES.md) lists them all, and [Modules](docs/MODULES.md) explains how they fit together.

To change a module, work in its repository. A change that crosses the line is two changes in two repositories: see [Developing a server and a module together](docs/MODULES.md#developing-a-server-and-a-module-together).

## Build and run

The server needs only WittyModule and the core libraries (WittyDisc) to build, at the versions `go.mod` names, which Go fetches by itself. To work on WittyModule alongside, clone it beside this one, and run `dev-modules.mjs` once in each checkout:

```bash
git clone https://github.com/wittywilla/WittyModule
git clone https://github.com/wittywilla/WittyMediaServer
cd WittyMediaServer
node scripts/dev-modules.mjs
cd web && npm install && npm run build && cd ..
go build -o wittymediaserver ./cmd/wittymediaserver
./wittymediaserver serve -ffmpeg /path/to/ffmpeg -data ./devdata -listen 127.0.0.1:9797
```

Open `http://localhost:9797`. Always use a `-data` folder of its own while developing, so your real library is never touched. If you're testing against media you care about, also turn off **Settings → Metadata agents → Save information and artwork next to your media**, which is on by default.

**What `dev-modules.mjs` does.** It finds the repositories beside this checkout, and writes a `go.work` and `node_modules` links that git ignores. Clone any other module repositories beside it first if you want them too. If Go says a directory "does not contain modules listed in go.work", run it again. **Never run `go work use`**, because this script remakes that file. `node scripts/dev-modules.mjs WittyPlay=<folder>` points at another checkout of one module, and `--off` removes what it made. [Working on them](docs/REPOSITORIES.md#working-on-them) has the rest.

**Trying real modules on your build.** A build tagged `updatetest` reads a catalogue you make yourself, signed with a throwaway key. See [Developing a server and a module together](docs/MODULES.md#developing-a-server-and-a-module-together).

**Working on the web interface?** Run the server with `-dev`, which serves `web/dist` from disk, and rebuild with `npm run build` after each change. Or run `npm run dev` in `web/` for hot reload, which proxies `/api` to `127.0.0.1:9797`.

## Tests and checks

**Run the full tests on Linux.** On Windows, that means WSL. CI runs on Linux, and a test that listens on a network address makes Windows' firewall prompt for it, which looks like a hang. If you test on Windows, bind only to `127.0.0.1`.

In WSL, use a clone on WSL's own disk, because a worktree's git link is a Windows path that WSL can't follow:

```bash
git clone /mnt/d/projects/WittyMediaServer ~/wms-my-branch
cd ~/wms-my-branch
git fetch origin my-branch && git checkout FETCH_HEAD
node scripts/dev-modules.mjs --repos /mnt/d/projects
```

Change the paths to wherever your repositories are. Then, before you send a change:

```bash
gofmt -l .
go vet ./...
go test ./... -count=1 -timeout 30m
cd web && npx tsc --noEmit -p . && npm run build
```

`gofmt -l .` must print nothing. The tests need more than Go's default 10 minutes: `internal/server` alone is slow, and takes longer on a busy machine.

**Then on Windows too, before a release.** Some faults only show there: files held open, paths with `\`, programs that take a while to stop. From PowerShell:

```powershell
cd web; npm run build; cd ..
go test ./... -count=1 -timeout 60m
```

- Build the web app first. Without `web/dist`, `cmd/wittymediaserver` and `web` stop with "pattern all:dist: no matching files found".
- In a worktree, or any checkout `dev-modules.mjs` didn't set up, Go says the folder "is contained in a module that is not one of the workspace modules". Run `$env:GOWORK = "off"` first, and Go uses the published WittyModule that `go.sum` names.
- Allow an hour. Windows starts programs more slowly than Linux, and the slowest packages take more than 30 minutes there.
- [Windows go test failures](https://github.com/wittywilla/WittyMediaServer/issues/133) lists what fails on Windows today.

**If every package fails at once on Windows**, with "An Application Control policy has blocked this file" or a bare `exit status 1`, Windows' Smart App Control is stopping the test programs. Go builds each package's tests as a new, unsigned program in your temporary folder, and Smart App Control only lets through programs that are signed or that Microsoft already knows. There's no way to allow a folder, so building them somewhere else doesn't help. To check, in PowerShell:

```powershell
(Get-MpComputerStatus).SmartAppControlState
Get-WinEvent -LogName Microsoft-Windows-CodeIntegrity/Operational -MaxEvents 200 | Where-Object Message -match 'go-build' | Select-Object -First 3 TimeCreated, Message
```

`On` or `Eval` with `go-build` lines means it's blocking them: run the tests in WSL instead. Whether to turn Smart App Control off is a decision about your PC's security, not this project's. Windows may not let you turn it back on without a reset, so this guide doesn't ask you to.

CI also runs these, which you can run yourself from the top of the repository:

```bash
python3 scripts/theme-contrast.py && python3 scripts/design-tokens.py --check && python3 scripts/design-check.py
bash scripts/check-executable.sh
node --experimental-strip-types --test web/src/ui/spatial.test.mjs web/src/shell/navModel.test.mjs web/src/pages/setup/plan.test.mjs web/src/sdui/model.test.mjs
```

That's a few of the web app's own tests. The `web` job in `.github/workflows/ci.yml` has the full list.

**Scripts made or changed on Windows** lose their executable bit in git, and `check-executable.sh` fails on them. Give it back with `git update-index --chmod=+x <file>`, or add a new script with `git add --chmod=+x <file>`.

**Tests of what the server does with a real module** need a catalogue, and are skipped without one. Make it with `scripts/make-test-catalog.sh`, then set `WMS_TEST_CATALOG` to its folder.

## Where things are

| Folder | What it is |
|---|---|
| `cmd/wittymediaserver` | The server and its command line |
| `cmd/wittymediaserver-tray` | The app people open: the tray or menu-bar icon |
| `cmd/wittymediaserver-uninstall` | The uninstaller with windows and buttons, on Windows and macOS |
| `cmd/wms-forwarder` | Ships as `wms` in archives only, so a copy of 0.5.2-alpha can update |
| `cmd/wittyconnect`, `pkg/wittyconnect` | Private connections, for reaching a server away from home: [P2P](docs/P2P.md) |
| `internal/server` | The HTTP API |
| `internal/library` | Libraries, the scanner, TV parsing, metadata agents, NFO reading and writing |
| `internal/modules` | The module manager, the catalogue, the helpers' sandbox, and what a Module API 5 module brings: its routes, screens, data and setup steps. See [Module API 5](docs/MODULES-API5.md) |
| `pkg/sdui` | Server-driven screens: the pages every app draws. See [SDUI](docs/SDUI.md) |
| `internal/hls`, `internal/ffmpeg` | On-demand transcoding, and choosing an encoder |
| `internal/dvdsession`, `internal/bdsession` | Turning a disc engine's steps into what the browser shows |
| `internal/mediatypes` | Every file type. [Supported formats](docs/SUPPORTED-FORMATS.md) is generated from it |
| `internal/layout` | What a package holds, and what each program is called |
| `internal/uninstall` | Removing everything, on every system |
| `internal/themes`, `themes/` | Theme ZIP handling, and the built-in themes |
| `packaging/` | The installers: MSI, `.deb`, `.rpm`, AppImage, Flatpak, snap, and the macOS and FreeBSD `.pkg` |
| `scripts/` | Developer tools, none of which ship: [its README](scripts/README.md) |
| `web/src` | The React and TypeScript web app: the shell (top bar, side menu, layouts), setup, Settings, and the renderer for server-driven screens |
| `docs/` | The guides. The web app bundles them as its Help |

## Guidelines

- **Docs.** The guides in `docs/` are what people read inside the app. New settings need a sensible default, a tooltip in the UI and a line in the guides. Some docs are read by tests, such as [the client API](docs/CLIENT-API.md) and [the route table](docs/SECURITY-ROUTES.md).
- **Routes.** Every route checks who's asking, and gets a row in [the route table](docs/SECURITY-ROUTES.md). A test fails for a new route with none.
- **Modules.** Don't import module code into `internal/` or `cmd/`: the server has to work with none of them there.
- **Disc engines.** They live in their own repositories, and stay free of other players' code, because they're written from the public disc formats.
- **Disc bugs.** Attach a report from **Settings → WittyDiagnoser**, or the output of `wittydvd crawl` or `wittybluray walk` from those repositories. Never attach disc images.
- **Style.** Match the code around you, and explain *why* in comments, not *what*. Interface work follows [the design guide](docs/DESIGN.md).
- **Legal notes.** A new screen that shows third-party or web content, or where people add or share media, takes a `<LegalNote>`: [the checklist](docs/LEGAL-NOTICES-CHECKLIST.md) says which. A new outside service goes on the privacy list in `internal/legal/legal.json`, and a test fails otherwise.
- **Examples.** No real films, shows, music, games or people in examples or test files: make something up. Pictures in the docs come from openly licensed media, taken with `web/scripts/shots-setup.mjs` and `web/scripts/shots.mjs`, and each is credited in [docs/images/CREDITS.md](docs/images/CREDITS.md). `scripts/docs-images.py` compresses them.
- **FFmpeg.** A change to how FFmpeg is run is measured before and after, with [the benchmark](docs/FFMPEG-BENCHMARK.md), and the numbers go in the pull request.
- **Copy protection.** Encrypted media is detected and refused. Never add a way around it, or a plugin hook for one, and never link to ROMs or BIOS files.
- **Licences.** Contributions are under the GNU Affero General Public License v3.0 or later (AGPL-3.0-or-later, see `LICENSE`). Contributions to the client-app repositories (WittyMediaClient, WittyMediaPlayer, WittyReader and the smaller apps) are under the GNU General Public License v3.0 or later. Code forked or derived from another project keeps its original licence, labelled with that project's name. A new third-party component goes in `THIRD_PARTY_LICENSES.md`.
- **Versions and changes.** What users will notice goes in the changelog ([below](#changelog)). `scripts/bump-server.sh` raises the server's version everywhere it's written, and a bump isn't a release.

## Changelog

Never write into `CHANGELOG.md`'s Unreleased section: every pull request would write at the same place, and each merge would put all the others into conflict. Add one file to `changes/unreleased/` instead, named for the issue or pull request and what it is about, in small letters and dashes (`882-database-baseline.md`). Its first line is the section, one of `Added`, `Changed`, `Fixed`, `Removed` or `Security`; a line `Group: <title>` may follow, for entries that belong together under a bold title in their section (`Group: WittyTV on a phone (#160)`); the rest is the entry, as the changelog writes them: one list item that opens with its point in bold, written for users, with the issue's number, and its later lines indented two spaces.

```markdown
Fixed
- **Backup keeps the tab you chose.** Settings › Backup went back to its first tab whenever the page was drawn
  again. The tab is now part of the page's address, so it stays (#882).
```

`node scripts/changelog.mjs` shows the Unreleased section as it will read, and `node scripts/changelog.mjs --check` checks every entry and that nothing was written into `CHANGELOG.md`'s Unreleased section, as CI does. To change an entry, edit its file. At a release, `--release <version>` folds the entries into the version's section and deletes their files ([Publishing a release](docs/PUBLISHING.md#publishing-a-release)).

## Sending a change

1. Open an issue first, or find the one for your change.
2. Fork the repository on GitHub and clone your fork.
3. Create a branch: `git checkout -b fix-menu-highlight`.
4. Commit with a clear message, push, and open a pull request against `master`, or against the release branch while one is open, such as `v0.9.0-alpha`. Say `Closes #<issue>` in it.
5. CI runs the checks above. A pull request is merged with a merge commit titled `Merge #<number>: <title>`.

New to Git and GitHub? [Publishing changes](docs/PUBLISHING.md) walks through it.

---

<sub>WittyMediaServer documentation</sub>
