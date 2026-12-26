# Publishing a release

Put changes on GitHub, publish a release of the server, and look after the key that signs it. This is for the project's owner and developers, and isn't in the app's help.

**Releases are signed only with `SIGN=1`, and only by the owner.** Nobody else signs with the release key, and no test build ever does: for a signing test, make a throwaway key. Nothing leaves the development machine, and nothing is pushed or tagged, until the owner says so.

Modules are signed with a key of their own: see [The module key](#the-module-key).

Words you'll see: a *commit* is a saved snapshot of your changes, *push* uploads commits, a *branch* is a separate line of work, and a *release* is a downloadable version on GitHub's Releases page.

## Putting changes on GitHub

**With GitHub Desktop:**

1. Install [GitHub Desktop](https://desktop.github.com/) and sign in.
2. Choose **File**, then **Add local repository**, and pick the `WittyMediaServer` folder.
3. Write a summary at the bottom left, and click **Commit**.
4. Click **Push origin** at the top.

**On the command line,** inside the folder:

```bash
git status                     # see what changed
git add -A                     # stage everything: .gitignore keeps build output out
git commit -m "What changed"
git push origin master
```

The first push asks you to sign in: choose **Sign in with your browser**.

Never commit disc images, media, API keys or a data folder. Run the checks in `CONTRIBUTING.md` before pushing. GitHub runs them too, in the **Actions** tab.

## Publishing a release

Before it, a soak run of at least 4 hours on Linux, and on Windows when a machine can be spared: [Soak runs](../scripts/README.md#soak-runs). It has to pass, or what it found has an issue.

1. Run `scripts/bump-server.sh <version>`, then `node scripts/changelog.mjs --release <version>`, which folds the entries waiting in `changes/unreleased/` into the version's dated section and deletes their files. Write the section's opening paragraph under its date, and read it through. The release page opens with what to download and where WittyMediaClient is, from `body` in `.github/workflows/release.yml`: keep what it says has been run the same as the README's.
2. Release it with the **Release** workflow. Nobody pushes a version tag by hand: the repository refuses one from any
   computer, and nobody can move or delete one ([Version tags](#version-tags)). In the **Actions** tab choose **Release**,
   then **Run workflow**, with the version (without the `v`) and the branch. Or:

   ```bash
   gh workflow run tag.yml -R wittywilla/WittyMediaServer -f version=0.8.0-alpha -f branch=v0.8.0-alpha
   ```

   A build named by its date takes `-f branch=testing`, and step 1 isn't for it: see [From testing to nightly](#from-testing-to-nightly).

   It checks that the version files say that version and that every check on the commit passed, then makes the tag,
   which starts the release. Tick **dry_run** to check without making it.
3. Watch the **Actions** tab. `.github/workflows/release.yml` builds everything, stops at the `release` environment for the owner's approval if it requires one, signs the checksum list, and publishes.
4. Check the **Releases** page lists the archives for all ten platforms, the installers (Windows `.msi`, macOS `.pkg`, Linux `.deb`, `.rpm`, `.AppImage`, `.flatpak` and `.snap`, FreeBSD `.pkg`), `SHA256SUMS.txt` and `SHA256SUMS.txt.sig`.
5. Give the release a short summary. Installed servers show it as the notes under **Settings → About**.

A tag with a suffix such as `-alpha` is published as a pre-release. The Docker image has a tag for each channel, which moves with every release that channel offers: `testing` and `nightly` with their own builds, `alpha` with alpha, beta and full releases, `beta` with beta and full ones, and `latest` only with a tag that has no suffix.

**The tracking issue.** Starting the **release tracking** workflow by hand with a version opens an issue called "Release <version> tracking", labelled `release`, with the checklist in `.github/release-checklist.md`. Starting it again brings the issue up to date and keeps its ticks. Once the release is published, the workflow ticks every line whose files the release has, says in a comment what's left, and closes the issue when nothing is. `scripts/release-tracking.sh` does the same from your own computer, and `DRY_RUN=1` only says what it would do.

**To retry,** fix what failed and run the release workflow again on the same tag from the **Actions** tab (**Re-run jobs**). A tag can't be moved or deleted, and a published version number is never used again: if the fix needs a new commit, release the next version.

## From testing to nightly

A testing build is the work in progress. A nightly is a testing build that was run on every platform we offer and didn't break the server on any of them. It's built again from the **same commit**, so only the channel and the version differ.

**Names.** A testing build is named by its day in UTC and that day's number, `2026.12.31-testing.1`, and its nightly keeps both: `2026.12.31-nightly.1`. So a server can tell which of two builds has the later code, and never moves to an older one, which couldn't open its database. A day's nightlies may skip numbers: not every testing build becomes one.

The source never says a dated name. It keeps the number of the release it leads to (`0.10.0-alpha`), and the build writes the name into its own copy with `scripts/set-version.sh`:

```bash
scripts/build-release.sh 2026.12.31-testing.1 linux/amd64
docker build --build-arg VERSION=2026.12.31-testing.1 -t wittymediaserver:2026.12.31-testing.1 .
```

Its tag on GitHub is `build-2026.12.31-testing.1`, without a `v`: see [Version tags](#version-tags).

Modules go by the release line: to a module that asks for server 0.10.0-alpha or newer, every dated build of this source is a 0.10 server.

What each system's installer is told, as each has rules of its own:

| | `2026.12.31-testing.1` | `2026.12.31-nightly.1` | |
|---|---|---|---|
| `.deb`, `.rpm` | `2026.12.31.1~testing` | `2026.12.31.1+nightly` | `~` sorts before and `+` after, so the nightly updates the testing build it was made from, and any later build updates both. All are newer than 0.8 and 0.9 |
| `.msi` | `26.12.31001` | `126.12.31001` | Year without the century, month, then day × 1000 + number. A nightly's year has 100 added. Room for 999 builds a day, up to 2099 |
| `.pkg` | `2026.12.31.1` | `2026.12.31.1` | The installer takes any version over any other |

The `.msi` refuses an older build of the same channel, and goes from one channel to another freely. The mapping is in `packaging/windows/msi-version.ps1`, and the packages' in `packaging/linux/package-version.sh`. A numbered release that comes after dated builds has a lower number than they do: `apt` needs `--allow-downgrades` and `dnf` needs `downgrade` for it, and the command under **Settings → About** says so.

**Making the nightly.** Nothing here runs by itself, and nothing is made without the owner.

1. Get the newest builds, and a results file to fill in:

   ```bash
   git fetch origin --tags
   python3 scripts/promote-nightly.py --new-results 2026.12.31-testing.1 > results.json
   ```

2. Run the testing build's own packages on each platform. For each, write the commit, `passed` or what went wrong as the `result`, and what was run:

   ```json
   {
     "version": "2026.12.31-testing.1",
     "platforms": {
       "windows-amd64": {
         "commit": "<all 40 characters>",
         "result": "passed",
         "ran": ["Installed on a clean system, started, restarted, updated with data kept, removed"]
       }
     }
   }
   ```

   All six are needed: `windows-amd64`, `macos-arm64`, `linux-amd64-deb`, `linux-amd64-rpm`, `linux-amd64-archive` and `docker-amd64`.
   Only these systems are published: `release.yml` leaves every other file out of a dated build, and its Docker image is `linux/amd64`. When a platform joins, add it there and in `scripts/promote-nightly.py`.

3. See what it would do. This changes nothing:

   ```bash
   python3 scripts/promote-nightly.py 2026.12.31-testing.1 --results results.json
   ```

4. With the owner's go, add `--go 2026.12.31-nightly.1`. That starts the **Release** workflow, which tags the commit. The build then waits for approval before it's signed and published.

The **promote nightly** workflow does the same from the **Actions** tab: paste the results file, and leave **go** empty to only check. It's only ever started by hand, and GitHub lists it once the file is on the default branch.

It refuses, and says why, when a platform is red, missing, of another commit or doesn't say what was run; when the commit isn't on `testing`; when more than the channel and the version would differ; and when the last nightly has later work. Then nothing changes, and **the last good nightly stays**. Repair the fault on `testing`, and start again with the next testing build.

Nothing runs on a push to `testing`, so before either build is tagged, start the checks on its commit by hand: `gh workflow run rust.yml --ref testing`, and the same for `ci.yml` and `build.yml`. The Release workflow refuses a dated build without them.

### The way back

A newer server changes its database, and an older one can't open it afterwards: it says so and doesn't start. So going back always takes a backup from before the update.

**Before every update:** open **Settings → Backup**, make a backup [with a password](BACKUP.md#the-password), and **Download** it. Note the version you have, under **Settings → About**, and keep its installer.

**To go back to the last good build:**

1. Stop the server. Copy the whole data folder somewhere safe, in case you want something from it later.
2. Empty the data folder, apart from `config.toml`: the older server can't use the rest.
3. Install the last good build from the Releases page. On Windows, remove the newer one first, as its installer refuses an older build of the same channel. On Debian and Ubuntu it's `sudo apt install --allow-downgrades ./<file>.deb`, and on Fedora `sudo dnf downgrade ./<file>.rpm`. With Docker, name the version in place of the channel: `ghcr.io/wittywilla/wittymediaserver:2026.12.30-nightly.1`.
4. Open the server, and on the first page of setup press **Restore from a backup**. Everyone signs in again, and modules are installed again: [what comes back](BACKUP.md#what-happens-to-sign-ins-keys-and-modules).

What happened after the backup was made isn't in it. When a published build turns out to be bad, also [take it back](#if-a-release-has-to-be-taken-back), so no other server is offered it.

## The website, after a release

wittymediaserver.com lists the newest server, client, player and reader, and the modules in the catalogue. Its build runs on a schedule, but GitHub can start scheduled builds hours late, so a published release, or a published catalogue, starts the site's build itself. For that, each of those repositories needs the same secret, made once:

1. On github.com, click your picture, then **Settings**, **Developer settings**, **Personal access tokens** and **Fine-grained tokens**. Click **Generate new token**.
2. Name it `Website rebuild`. Under **Repository access**, choose **Only select repositories** and pick **wittywilla/WittyMediaServer.com**. Under **Permissions**, set **Actions** to **Read and write**, and leave everything else as it is. Click **Generate token** and copy it.
3. In **wittywilla/WittyMediaServer**, open **Settings**, **Secrets and variables**, **Actions**, and click **New repository secret**. Name it `SITE_BUILD_TOKEN`, paste the token, and click **Add secret**.
4. Do the same, with the same token, in **wittywilla/WittyMediaClient**, **wittywilla/WittyMediaPlayer**, **wittywilla/WittyReader** and **wittywilla/WittyModuleCatalog**. The modules don't need it: their new versions reach the site through the catalogue.

The token can only start the website's builds, nothing else. GitHub makes you pick an expiry date; when you make a new token, replace the secret in all five repositories. Without it, or once it has expired, a release still publishes: its **website** job says so, and the site catches up on its own schedule. To rebuild the site now, open **Actions** in wittywilla/WittyMediaServer.com, then **Build and publish**, **Run workflow**.

## Version tags

A version tag (`v0.8.0-alpha`, `v0.4.0`, and a Go module folder's `wittydvdplayer/v0.3.0`) starts a release, as does a server's `build-2026.12.31-testing.1`, and Go's module
proxy keeps every version it has seen for ever. So in every repository that releases:

- **Only the Release workflow makes one** (`.github/workflows/tag.yml`, from WittyModule's kit for the modules). It pushes the
  tag with a deploy key kept in the repository's `tag` environment, and the rules let nothing else create one: a
  `git push origin v9.9.9` from any computer, the owner's included, is refused.
- **Nobody moves or deletes one**, the owner included: there's no exception.

**A build of the server named by its date is tagged `build-`,** as in `build-2026.12.31-testing.1`, and only such a build is. The version and every file name stay `2026.12.31-testing.1`. The last Go servers (0.8 and 0.9) take any tag of a `v` and three numbers for a release and the highest for the newest, so with a `v` a testing build would be offered to everyone who still runs one. They skip `build-`, and read on. The Release workflow makes the right tag from the version, `release.yml` refuses a wrong one, and servers ignore it.

Those servers look at the newest 20 releases only. Numbered releases, and the `withdrawals` one, have to be among them to be seen, so with many dated builds published, delete the oldest of them from the Releases page. Their tags stay.

`scripts/set-tag-rules.sh` sets this up (the `tag` environment, its deploy key, the two rulesets) for every repository, and
`scripts/set-tag-rules.sh --check` says what each has.

## Signing releases

Installed servers update themselves from Settings, but only to a release whose checksum list has a valid signature from **the release key**. Its public half is built into every server, in `crates/wms-update/src/verify.rs`. Whoever has the private half can make updates that every installed server accepts. Lose it, and installed servers can't update themselves any more.

The key was made once, with `cargo run -p witty-release -- keygen`, and is at `~/.wms-signing/release.key` on the owner's computer. `.gitignore` refuses `*.key` files, but still never copy it into the project folder.

### Looking after the key

1. **Back it up now.** Copy `release.key` to a password manager, or a USB stick kept somewhere safe. Never email it, or put it in a chat or a shared cloud folder.
2. **Let GitHub sign releases.** On github.com, open **Settings**, then **Environments**, then **New environment**, and name it `release`. Tick **Required reviewers** and add yourself. Under **Environment secrets**, add `WMS_SIGNING_KEY`, with all of `release.key` as its value. Delete any repository secret of that name. A tag then waits for your approval before it's signed.
3. **Protect tags.** Run `scripts/set-tag-rules.sh` once: see [Version tags](#version-tags).

Without the secret, a release comes out unsigned, and servers can't update to it from Settings.

### Signing on your own computer

`scripts/build-release.sh` doesn't sign unless you ask. Only for a real release:

```bash
SIGN=1 scripts/build-release.sh 0.8.0-alpha
```

It uses `~/.wms-signing/release.key`, or the file in `WMS_SIGNING_KEY`, and checks the signature against the key built into the server. With `SIGN=1`, a missing key warns, and `REQUIRE_SIGNING=1` makes that an error.

### If a release came out unsigned

Download its `SHA256SUMS.txt`, sign it, and upload the `.sig` to the same release:

```bash
cargo run -p witty-release -- sign wittymediaserver-0.8.0-alpha-SHA256SUMS.txt
cargo run -p witty-release -- verify wittymediaserver-0.8.0-alpha-SHA256SUMS.txt   # "good signature"
```

### If a release has to be taken back

1. Write `wittymediaserver-withdrawn.json`, raising `serial` each time:

   ```json
   {"module":"wittymediaserver","serial":1,"versions":[{"version":"0.6.0-alpha","severity":"security","reason":"What's wrong."}]}
   ```

2. Sign it with `cargo run -p witty-release -- sign`.
3. Attach both files to a release tagged `withdrawals`.

Servers stop offering that version, and one already running it says so under **Settings → About**. A server keeps the highest serial it has seen, so hiding or replaying the list changes nothing. Deleting a release from GitHub isn't enough, as a server that has already seen it can still be offered it.

### If the key is exposed or lost

- **Exposed:** make a new one with `cargo run -p witty-release -- keygen --key new.key`, and add its public key to `trusted_keys` in `crates/wms-update/src/verify.rs`, beside the old one. Publish a release signed with the **old** key, so installed servers learn the new one. Sign later releases with the new key, and remove the old public key a release after that. Replace the `WMS_SIGNING_KEY` secret straight away.
- **Lost, with nothing exposed:** servers can't update themselves any more, as nothing else can sign a release they'll accept. Add a new key the same way, and announce that the next release has to be installed by hand, once.

## The module key

Modules and the module catalogue are signed with a second key, **the module key**, kept apart from the release key. A module key can't sign a server, so losing it can't put a bad server on anyone's machine. Its public half is `MODULE_KEY` in `crates/wms-update/src/verify.rs`, and the private half is at `~/.wms-signing/module.key` on the owner's computer.

**To make one,** on another machine or to replace it, run the command below and put the public half it prints in `keys.go`. It refuses to replace a file that's already there, won't put the key inside this repository, and never opens your existing key.

```bash
scripts/new-module-key.sh ~/.wms-signing/module.key
```

**Back it up** the same way as the release key: a password manager, or a USB stick kept somewhere safe.

**Give the repositories the key,** with approval, and check it's there. The second command lists names only, and never prints the key:

```bash
scripts/set-module-secret.sh --require-approval ~/.wms-signing/module.key
```

```bash
scripts/set-module-secret.sh --check
```

A module's release then stops before it's signed, and waits for you to click **Approve** on its page in the **Actions** tab. Every module shares the one key, so this approval is what stops a compromised build in one repository getting a release of another signed.

The catalogue also needs the public half, as the variable `MODULE_PUBLIC_KEY` in WittyModuleCatalog.

**To release a module,** run its Release workflow, approve the `release` environment on the run it starts, then run the catalogue's `refresh.yml` and approve its `publish` run:

```bash
gh workflow run tag.yml -R wittywilla/<Repository> -f version=<x.y.z> -f branch=main
```


- **Module key lost:** make a new one, set it in `keys.go`, and publish a server release. Older servers can't take new module versions until they update, and keep working with what they have.
- **Module key stolen:** the same, and replace the secret in every repository straight away.

**Versions.** `wittymodule bump [-part minor] [-note text] [-changelog CHANGELOG.md] <folder>` raises a module's version everywhere it's written, and each module's CI runs `wittymodule needs-bump .`, which fails when code changed since the last tag and the version didn't. `scripts/bump-server.sh <version>` does the same for the server. A bump isn't a release.

## Building on your own computer

The same script the workflow uses runs locally, from Git Bash on Windows, or as `scripts\build-release.ps1`. It's unsigned. Build into a folder of your own, and never over one that may be running.

```bash
DIST=dist/mine scripts/build-release.sh 0.6.0-alpha                                # all ten platforms
DIST=dist/mine scripts/build-release.sh 0.6.0-alpha windows/amd64 linux/arm64      # just some
```

On a computer that isn't a Mac, the macOS archives have no menu-bar app, as it needs a Mac to compile, and their apps aren't signed. Unsigned, macOS's Local Network privacy keeps the server off the network: run `packaging/macos/sign-app.sh <folder>` on a Mac, as the release does. The FreeBSD archives use FreeBSD's own FFmpeg unless you give them a static build, from `scripts/build-ffmpeg-static.sh`.

Each installer is made from a folder that script built. `scripts/test/README.md` says what proves each works.

```bash
packaging/linux/build-packages.sh 0.6.0-alpha dist/mine/wittymediaserver-0.6.0-alpha-linux-amd64 amd64   # .deb and .rpm, needs nfpm
packaging/linux/appimage/build-appimage.sh 0.6.0-alpha dist/mine/wittymediaserver-0.6.0-alpha-linux-amd64 amd64   # .AppImage, on Linux; downloads appimagetool
packaging/linux/flatpak/build-flatpak.sh 0.6.0-alpha dist/mine/wittymediaserver-0.6.0-alpha-linux-amd64 amd64     # .flatpak, needs flatpak-builder
packaging/linux/snap/build-snap.sh 0.6.0-alpha dist/mine/wittymediaserver-0.6.0-alpha-linux-amd64 amd64           # .snap, needs snapcraft
packaging/linux/make-repository.sh dist/mine out                                                         # an apt and dnf repository
packaging/macos/build-pkg.sh 0.6.0-alpha dist/mine/wittymediaserver-0.6.0-alpha-darwin-arm64 arm64       # .pkg, on a Mac
packaging/freebsd/build-pkg.sh 0.6.0-alpha dist/mine/wittymediaserver-0.6.0-alpha-freebsd-amd64 amd64    # .pkg, on FreeBSD
```

The AppImage, the Flatpak and the snap are for `amd64` and `arm64`, and are made in the `installers-linux` job. **None of the three has been built or run**, here or on GitHub: the first run of `build.yml` with them in is their first build. They are in the signed checksum list like every other file, and nothing puts them on Flathub or in the Snap Store. `appimagetool` and the AppImage runtime are pinned by hash in `packaging/linux/appimage/tools.lock`. The server doesn't yet know these three kinds by name (`internal/layout`), so an installed one refuses **Update now**, which is right, but may offer the `.tar.gz` as its installer.

```powershell
packaging\windows\build-msi.ps1 -Version 0.6.0-alpha -PackageDir dist\mine\wittymediaserver-0.6.0-alpha-windows-amd64 -Arch amd64
```

## Signing the programs, so nothing warns people

This is a separate thing from the release key. Without these, Windows says "Windows protected your PC", and a Mac refuses the installer until it's right-clicked. Everything works without them. Prices are from memory, so check before buying.

| | What it costs | What you do |
|---|---|---|
| **Windows** | A code-signing certificate, about US$200 to $400 a year. Azure Trusted Signing, about US$10 a month, where you qualify. Or SignPath Foundation, free for open source, if accepted | Add the signing step to the `installers-windows` job in `release.yml`, on the programs before the MSI is built and on the MSI after |
| **macOS** | Apple Developer Program, US$99 a year | Make the Developer ID Application and Developer ID Installer certificates and a notary profile, then set `APPLE_APP_IDENTITY`, `APPLE_INSTALLER_IDENTITY` and `APPLE_NOTARY_PROFILE` for `packaging/macos/build-pkg.sh` |
| **apt and dnf repositories** | Free, plus somewhere to host them. None is hosted yet | Make a GPG key, keep it as carefully as the release key, and give its id to `packaging/linux/make-repository.sh` |

The WiX Toolset that builds the MSI is free for this project. Its maintenance fee applies to organisations earning over US$10,000 a year.

---

<sub>WittyMediaServer documentation</sub>
