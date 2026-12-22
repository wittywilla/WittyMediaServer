# Contributing to WittyMediaServer

For developers changing the server. This page covers how to build it, test it and send a change, even if you haven't worked on a Rust or React project before.

## Reporting a problem or asking for a feature

- **Something's broken:** open an [issue](https://github.com/wittywilla/WittyMediaServer/issues/new/choose). Issues are only for faults.
- **An idea or a feature request:** post it in [Discussions → Ideas](https://github.com/wittywilla/WittyMediaServer/discussions/categories/ideas), or upvote one that's there. Features the maintainer plans carry the **planned** label. A planned feature becomes an issue or pull request when work on it starts.
- **A security problem:** report it privately, as [SECURITY.md](SECURITY.md) says.

## What you need

| Tool | Version | Get it |
|---|---|---|
| Rust | the version `rust-toolchain.toml` names | [rustup.rs](https://rustup.rs/) |
| Node.js | 24, as CI uses | [nodejs.org](https://nodejs.org/) |
| FFmpeg | any recent build | [ffmpeg.org](https://ffmpeg.org/download.html), or the copy inside a release archive |
| Git | any | [git-scm.com](https://git-scm.com/downloads) |

FFmpeg is needed to run the server. Tests that stream through it skip without it.

## How the code is split

The server and its modules are separate projects. **Discs, games, photos, readers, tuners and the rest each live in a repository of their own**, and a server installs them at run time. The server's source holds none of their code. [Repositories](docs/REPOSITORIES.md) lists them all, and [Modules](docs/MODULES.md) explains how they fit together.

To change a module, work in its repository. A change that crosses the line is two changes in two repositories: see [Developing a server and a module together](docs/MODULES.md#developing-a-server-and-a-module-together).

## Build and run

```bash
git clone https://github.com/wittywilla/WittyMediaServer
cd WittyMediaServer
cd web && npm install && npm run build:app && cd ..
cargo build -p wms-server
WITTY_DATA_DIR=./devdata WITTY_LISTEN=127.0.0.1:9797 target/debug/wittymediaserver serve
```

Open `http://localhost:9797`. Always use a data folder of its own (`WITTY_DATA_DIR`) while developing, so your real library is never touched. If you're testing against media you care about, also turn off **Settings → Metadata agents → Save information and artwork next to your media**, which is on by default.

**Working on the web interface?** Run `npm run dev` in `web/` for hot reload, which proxies `/api` to `127.0.0.1:9797`.

## Tests and checks

**Run the full tests on Linux.** On Windows, that means WSL. CI runs on Linux, and a test that listens on a network address makes Windows' firewall prompt for it, which looks like a hang. If you test on Windows, bind only to `127.0.0.1`.

Before you send a change:

```bash
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cd web && npx tsc --noEmit -p . && npm run build
```

CI also runs these, which you can run yourself from the top of the repository:

```bash
python3 scripts/theme-contrast.py && python3 scripts/design-tokens.py --check && python3 scripts/design-check.py
bash scripts/check-executable.sh
node web/scripts/test-unit.mjs
```

The last runs every web unit test: each `*.test.mjs` under `web/src` and `web/scripts` is found, so a new test needs no list. Run one on its own with `node --experimental-strip-types --test <file>`.

**Scripts made or changed on Windows** lose their executable bit in git, and `check-executable.sh` fails on them. Give it back with `git update-index --chmod=+x <file>`, or add a new script with `git add --chmod=+x <file>`.


## Where things are

| Folder | What it is |
|---|---|
| `crates/wms-server` | The server and its command line |
| `crates/wms-http` | The HTTP API; the contract it is generated from is in `api/client` |
| `crates/wms-core`, `crates/wms-library`, `crates/wms-scan` | The rules, libraries and the scanner |
| `crates/wms-modules`, `crates/wms-sandbox` | The module manager and the helpers' sandbox |
| `crates/wms-play`, `crates/wms-media` | Playback and FFmpeg |
| `crates/wittymediaserver-tray` | The app people open: the tray or menu-bar icon |
| `crates/wittymediaserver-uninstall` | The uninstaller with windows and buttons, on Windows and macOS |
| `crates/wittymediaserver-connect`, `crates/wms-p2p` | Private connections, for reaching a server away from home: [P2P](docs/P2P.md) |
| `themes/` | The three palettes the icons are drawn in |
| `packaging/` | The installers: MSI, `.deb`, `.rpm`, AppImage, Flatpak, snap, and the macOS and FreeBSD `.pkg` |
| `scripts/` | Developer tools, none of which ship: [its README](scripts/README.md) |
| `web/src` | The React and TypeScript web app: the shell (top bar, side menu, layouts), setup, Settings, and the renderer for server-driven screens |
| `docs/` | The guides. The web app bundles them as its Help |

## Guidelines

- **Docs.** The guides in `docs/` are what people read inside the app. New settings need a sensible default, a tooltip in the UI and a line in the guides. Some docs are read by tests, such as [the client API](docs/CLIENT-API.md) and [the route table](docs/SECURITY-ROUTES.md).
- **Routes.** Every route checks who's asking: declare it in `api/client/*.yaml` with its `x-witty-auth`, then run `cargo run -p wms-contract`.
- **Modules.** Don't put module code in `crates/`: the server has to work with none of them there.
- **Disc engines.** They live in their own repositories, and stay free of other players' code, because they're written from the public disc formats.
- **Disc bugs.** Attach a report from **Settings → WittyDiagnoser**, or the output of `wittydvd crawl` or `wittybluray walk` from those repositories. Never attach disc images.
- **Style.** Match the code around you, and explain *why* in comments, not *what*. Interface work follows [the design guide](docs/DESIGN.md).
- **Legal notes.** A new screen that shows third-party or web content, or where people add or share media, takes a `<LegalNote>`: [the checklist](docs/LEGAL-NOTICES-CHECKLIST.md) says which. A new outside service goes on the privacy list in `crates/wms-diag/data/legal.json`.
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
