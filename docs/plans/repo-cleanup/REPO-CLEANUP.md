# Witty repository cleanup

Branch, tag, PR and settings cleanup of the 26 `Witty*` repositories under `wittywilla`, started 2026-12-15.

## Target branch model

The owner decided on 2026-12-15 that every repo has the same five long-lived branches, used like this:

| Branch | Use | How changes arrive |
|---|---|---|
| `testing` | New features land here first | Feature PRs, **squash only** |
| `nightly` | Nightly builds come from here | Promotion PR from `testing` only, **merge commit** |
| `alpha` | What proved stable on nightly; alpha releases are tagged here. **Default branch** | Promotion PR from `nightly` only, **merge commit** |
| `beta` | Reserved, blank (README only; created 2026-12-15) | nothing |
| `stable` | Reserved, blank (README only; created 2026-12-15) | nothing |

Flow: **testing, then nightly, then alpha**. Feature branches are short-lived and GitHub deletes them on merge.

**Why merge commits for promotions.** Squash and rebase merges rewrite commits, so after one promotion `nightly` holds copies of `testing`'s commits and the next promotion PR shows the same changes again, with conflicts. A merge commit keeps the original commits as ancestors, so every promotion is clean. `testing` stays a straight line (one squashed commit per feature). A true fast-forward would be perfectly linear, but GitHub cannot fast-forward through a pull request (it needs a direct push), and direct pushes are forbidden on all five. GitHub rulesets can allow a different merge method per branch, which is how both rules coexist; `settings.sh` therefore enables squash and merge commits at repo level, and the rulesets restrict each branch. One thing no ruleset can check is *which* branch a promotion PR comes from; `testing` into `nightly` and `nightly` into `alpha` is a convention (documented in each repo's `RELEASE-CHANNELS.md`).

Until 0.9.5-alpha ships, `master`/`main` and `v0.9.0-alpha` stay as they are. The conversion is in `scripts/` (see the end of this file).

## Backups

Every repository was mirrored on 2026-12-15, before any deletion, to the STUFF drive (not the Mac's disk):

- `/Volumes/STUFF/WittyDev/repo-backups/<repo>.git`: bare `git clone --mirror` (all branches, tags and `refs/pull/*`), checked with `git fsck --connectivity-only`
- `/Volumes/STUFF/WittyDev/repo-backups/<repo>.bundle`: `git bundle create --all`, checked with `git bundle verify`

**To restore one deleted branch:**

```bash
git -C /Volumes/STUFF/WittyDev/repo-backups/<repo>.git push https://github.com/wittywilla/<repo>.git <sha>:refs/heads/<branch>
```

The SHA for every deleted branch is listed below. To restore everything a repo had, push from the mirror with `refs/heads/*:refs/heads/*`. Do not use `--mirror`, which would also delete branches made since.

## Inventory summary (2026-12-15)

| Repo | Default | Branches | Release | Open-PR head | Open-PR base | Merged | Stale | Recent unmerged | Held (linked) | To delete | Open PRs (drafts) | Tags |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| WittyBluray | `main` | 25 | 2 | 4 | 0 | 18 | 1 | 0 | 0 | 19 | 4 (2) | 8 |
| WittyCD | `main` | 23 | 2 | 6 | 0 | 15 | 0 | 0 | 0 | 15 | 6 (1) | 7 |
| WittyComics | `main` | 22 | 2 | 5 | 0 | 15 | 0 | 0 | 0 | 15 | 5 (1) | 5 |
| WittyCouch | `main` | 29 | 2 | 11 | 0 | 16 | 0 | 0 | 0 | 16 | 11 (1) | 6 |
| WittyCouchHost | `main` | 20 | 2 | 2 | 0 | 16 | 0 | 0 | 0 | 16 | 2 (1) | 4 |
| WittyDVD | `main` | 23 | 2 | 3 | 0 | 18 | 0 | 0 | 0 | 18 | 3 (1) | 8 |
| WittyDisc | `main` | 25 | 2 | 6 | 0 | 16 | 1 | 0 | 0 | 17 | 6 (1) | 9 |
| WittyEbook | `main` | 22 | 2 | 5 | 0 | 15 | 0 | 0 | 0 | 15 | 5 (1) | 5 |
| WittyInk | `main` | 21 | 2 | 4 | 0 | 15 | 0 | 0 | 0 | 15 | 4 (1) | 4 |
| WittyIntegratedFileBrowser | `main` | 25 | 2 | 5 | 0 | 16 | 2 | 0 | 0 | 18 | 5 (1) | 6 |
| WittyMediaClient | `main` | 149 | 2 | 16 | 1 | 117 | 13 | 0 | 4 | 126 | 16 (13) | 9 |
| WittyMediaPlayer | `main` | 14 | 2 | 0 | 0 | 12 | 0 | 0 | 0 | 12 | 0 (0) | 1 |
| WittyMediaRemoteMedia | `main` | 10 | 2 | 0 | 0 | 8 | 0 | 0 | 0 | 8 | 0 (0) | 0 |
| WittyMediaServer | `master` | 448 | 2 | 25 | 2 | 364 | 55 | 0 | 29 | 390 | 26 (6) | 14 |
| WittyMediaServer.com | `main` | 37 | 2 | 1 | 0 | 33 | 0 | 1 | 0 | 33 | 1 (1) | 0 |
| WittyModule | `main` | 23 | 2 | 5 | 0 | 16 | 0 | 0 | 0 | 16 | 5 (1) | 9 |
| WittyModuleCatalog | `main` | 16 | 2 | 1 | 0 | 13 | 0 | 0 | 0 | 13 | 1 (1) | 1 |
| WittyPDF | `main` | 23 | 2 | 5 | 0 | 16 | 0 | 0 | 0 | 16 | 5 (1) | 7 |
| WittyPhotos | `main` | 25 | 2 | 6 | 0 | 17 | 0 | 0 | 0 | 17 | 6 (1) | 8 |
| WittyPlay | `main` | 85 | 2 | 11 | 0 | 72 | 0 | 0 | 0 | 72 | 11 (0) | 16 |
| WittyReader | `main` | 25 | 2 | 9 | 0 | 13 | 1 | 0 | 0 | 14 | 9 (1) | 1 |
| WittyRelay | `main` | 21 | 2 | 2 | 0 | 17 | 0 | 0 | 0 | 17 | 2 (0) | 1 |
| WittyRigs | `main` | 25 | 2 | 8 | 0 | 15 | 0 | 0 | 0 | 15 | 8 (1) | 6 |
| WittyStats | `main` | 20 | 2 | 4 | 0 | 14 | 0 | 0 | 0 | 14 | 4 (1) | 4 |
| WittyTuner | `main` | 32 | 2 | 8 | 0 | 22 | 0 | 0 | 0 | 22 | 8 (2) | 5 |
| WittyVisualizer | `main` | 21 | 2 | 5 | 0 | 14 | 0 | 0 | 0 | 14 | 5 (2) | 5 |

Total: 1209 branches, of which 963 are to be deleted.

**How "merged" was decided:** the tip is an ancestor of `main`/`master`/`v0.9.0-alpha` (`git merge-base --is-ancestor`); or the branch's PR was merged and the tip equals or is contained in the PR head (squash merges); or every commit is patch-equivalent in a release branch (`git cherry`); or the tip is contained in a release tag. Anything else is **stale** when its last commit is older than 2026-12-08, and **recent unmerged** (kept) otherwise. Branches created on or after 2026-12-15 are never deleted.

## Findings

- **Tag/branch name clash (WittyMediaServer):** branches `v0.8.0-alpha`…`v0.8.5-alpha` and `v0.9.0-alpha` have the same names as release tags. Git resolves the bare name to the **tag**, so `git checkout v0.9.0-alpha` and CI checkouts by name can quietly pick the tag. The old `v0.8.x-alpha` branches are fully merged and are deleted here. `v0.9.0-alpha` itself goes away when it is renamed to `alpha` after 0.9.5-alpha.
- **Old per-version branches** `v0.8.0-alpha`…`v0.8.5-alpha` exist in nearly every repo. All are merged into `v0.9.0-alpha`/`main` or contained in a release tag, so they are deleted.
- **PRs still based on `v0.8.5-alpha`:** WittyMediaServer #966 and #1027, WittyMediaClient #242. Deleting that base branch would close them, so the branch is kept until the owner closes or retargets them.
- **Screenshot branches linked from PR/issue text:** these hold the images that PR descriptions show by branch URL, so deleting them would break the images. They are **held** (see "Held branches"); a decision is needed.
- **WittyMediaServer.com `live`:** the site's generated deploy branch ("Site built from …"), updated today. Kept as a deploy target.
- **No branch protection or branch rulesets anywhere.** Every repo except WittyModuleCatalog and WittyMediaRemoteMedia has the two tag rulesets (version tags are permanent, and only the Release deploy key creates them). WittyModuleCatalog has one combined `v*` tag ruleset with an admin bypass.
- **Merge settings:** all repos allow merge commits, squash and rebase, and none deletes head branches on merge. That is the main reason branches piled up.
- **Community files:** every repo lacks issue templates, a PR template and a code of conduct. Most lack CONTRIBUTING. WittyMediaRemoteMedia has no LICENSE. GitHub community health is 42% (server 71%, RemoteMedia 28%).
- **Labels** differ from repo to repo.
- **Wiki** is on for WittyMediaServer.com and WittyRelay only; projects are on everywhere and discussions almost everywhere.

## Open PRs

<details><summary><b>WittyBluray</b>: 4 open</summary>

- #26 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #36 (draft) `18-libbluray-1.5` → `v0.9.0-alpha`, updated 2026-12-03
- #37 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #38 `dependabot/go_modules/modernc.org/sqlite-1.64.0` → `main`, updated 2026-12-07

</details>

<details><summary><b>WittyCD</b>: 6 open</summary>

- #17 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #20 `dependabot/github_actions/actions/setup-go-7.1.0` → `main`, updated 2026-11-23
- #29 `dependabot/npm_and_yarn/react-router-dom-7.18.7` → `main`, updated 2026-11-30
- #30 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #31 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #36 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyComics</b>: 5 open</summary>

- #15 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #25 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #26 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #27 `dependabot/npm_and_yarn/wittywilla/wittyink-4d2c7fc` → `main`, updated 2026-12-07
- #32 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyCouch</b>: 11 open</summary>

- #18 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #20 `dependabot/github_actions/actions/setup-go-7.1.0` → `main`, updated 2026-11-23
- #34 `dependabot/go_modules/github.com/pion/webrtc/v4-4.2.29` → `main`, updated 2026-11-30
- #36 `dependabot/npm_and_yarn/react-router-dom-7.18.7` → `main`, updated 2026-11-30
- #38 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #39 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #40 `dependabot/go_modules/github.com/pion/ice/v4-4.4.10` → `main`, updated 2026-12-07
- #42 `dependabot/go_modules/modernc.org/sqlite-1.64.0` → `main`, updated 2026-12-07
- #46 `dependabot/go_modules/github.com/pion/rtcp-1.2.21` → `main`, updated 2026-12-14
- #47 `dependabot/go_modules/golang.org/x/net-0.65.0` → `main`, updated 2026-12-14
- #48 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyCouchHost</b>: 2 open</summary>

- #11 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #20 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07

</details>

<details><summary><b>WittyDVD</b>: 3 open</summary>

- #20 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #32 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #33 `dependabot/go_modules/modernc.org/sqlite-1.64.0` → `main`, updated 2026-12-07

</details>

<details><summary><b>WittyDisc</b>: 6 open</summary>

- #19 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #30 `dependabot/npm_and_yarn/react-router-dom-7.18.7` → `main`, updated 2026-11-30
- #32 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #33 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #38 `dependabot/npm_and_yarn/hls.js-1.7.5` → `main`, updated 2026-12-14
- #39 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyEbook</b>: 5 open</summary>

- #19 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #30 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #31 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #32 `dependabot/npm_and_yarn/wittywilla/wittyink-4d2c7fc` → `main`, updated 2026-12-07
- #37 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyInk</b>: 4 open</summary>

- #11 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #25 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #26 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #31 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyIntegratedFileBrowser</b>: 5 open</summary>

- #40 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #53 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #54 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #59 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14
- #60 `dependabot/go_modules/golang.org/x/sys-0.51.0` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyMediaClient</b>: 16 open</summary>

- #91 (draft) `apple-082-ui` → `v0.9.0-alpha`, updated 2026-11-25
- #143 (draft) `pairing-lab-085` → `v0.9.0-alpha`, updated 2026-11-25
- #241 (draft) `docs-090/pictures-demo-only-main` → `main`, updated 2026-11-29
- #242 (draft) `docs-090/pictures-demo-only-v0.8.5-alpha` → `v0.8.5-alpha`, updated 2026-11-29
- #260 (draft) `68-xcode-27-2` → `v0.9.0-alpha`, updated 2026-12-03
- #261 (draft) `90-tv-settings` → `v0.9.0-alpha`, updated 2026-12-03
- #262 (draft) `91-apple-082-ui` → `v0.9.0-alpha`, updated 2026-12-03
- #263 (draft) `153-top-tabs-room` → `v0.9.0-alpha`, updated 2026-12-03
- #264 (draft) `68-hero-scrim-theme-colours` → `v0.9.0-alpha`, updated 2026-12-03
- #265 (draft) `69-tv-levels-page` → `v0.9.0-alpha`, updated 2026-12-03
- #266 (draft) `70-mac-retina-hairline-test` → `v0.9.0-alpha`, updated 2026-12-03
- #267 (draft) `70-mac-dmg-uninstaller-fits` → `v0.9.0-alpha`, updated 2026-12-03
- #268 (draft) `duo-resizable` → `v0.9.0-alpha`, updated 2026-12-03
- #269 `fix/pause-menu-saves` → `v0.9.0-alpha`, updated 2026-12-07 **(0.9.5-alpha, protected)**
- #270 `fix/cast-crew-cards` → `v0.9.0-alpha`, updated 2026-12-07 **(0.9.5-alpha, protected)**
- #271 `clients-upnext` → `v0.9.0-alpha`, updated 2026-12-15 **(0.9.5-alpha, protected)**

</details>

<details><summary><b>WittyMediaServer</b>: 26 open</summary>

- #756 (draft) `restore-keep-live-090` → `v0.9.0-alpha`, updated 2026-12-07
- #802 `dependabot/go_modules/github.com/multiformats/go-multihash-0.3.0` → `master`, updated 2026-11-28
- #803 `dependabot/npm_and_yarn/web/react-router-dom-7.18.7` → `master`, updated 2026-11-28
- #804 `dependabot/go_modules/github.com/libp2p/go-libp2p-kad-dht-0.43.1` → `master`, updated 2026-11-28
- #805 `dependabot/go_modules/github.com/wittywilla/wittymodule-0.5.6` → `master`, updated 2026-11-28
- #806 `dependabot/go_modules/modernc.org/sqlite-1.63.0` → `master`, updated 2026-11-28
- #807 `dependabot/go_modules/github.com/klauspost/compress-1.20.5` → `master`, updated 2026-11-28
- #844 (draft) `737-a11y-suites-ci` → `v0.9.0-alpha`, updated 2026-12-07
- #965 (draft) `docs-090/audit-pictures-master` → `master`, updated 2026-11-29
- #966 (draft) `docs-090/audit-pictures-v0.8.5-alpha` → `v0.8.5-alpha`, updated 2026-11-29
- #1027 `master` → `v0.8.5-alpha`, updated 2026-12-09
- #1047 (draft) `529-videotoolbox-graphics-status` → `v0.9.0-alpha`, updated 2026-12-07
- #1048 (draft) `mac-store-e2e-bsd-sed` → `v0.9.0-alpha`, updated 2026-12-07
- #1054 `dependabot/github_actions/actions/setup-node-7.2.0` → `master`, updated 2026-12-05
- #1055 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `master`, updated 2026-12-05
- #1056 `dependabot/npm_and_yarn/web/types/react-19.3.3` → `master`, updated 2026-12-05
- #1058 `dependabot/npm_and_yarn/web/vitejs/plugin-react-6.3.1` → `master`, updated 2026-12-05
- #1071 `wittytv-squeeze-credits` → `wittytv-find-credits`, updated 2026-12-08 **(0.9.5-alpha, protected)**
- #1074 `wittytv-mobile` → `v0.9.0-alpha`, updated 2026-12-09 **(0.9.5-alpha, protected)**
- #1075 `wittytv-logo-always` → `v0.9.0-alpha`, updated 2026-12-09 **(0.9.5-alpha, protected)**
- #1085 `docs/3d-bluray-vr-plan` → `v0.9.0-alpha`, updated 2026-12-09 **(0.9.5-alpha, protected)**
- #1086 `logo-variant-editor` → `v0.9.0-alpha`, updated 2026-12-10 **(0.9.5-alpha, protected)**
- #1087 `wittytv-generated-logos` → `v0.9.0-alpha`, updated 2026-12-10 **(0.9.5-alpha, protected)**
- #1088 `modularity-extension-points` → `v0.9.0-alpha`, updated 2026-12-10 **(0.9.5-alpha, protected)**
- #1089 `dependabot/npm_and_yarn/web/hls.js-1.7.5` → `master`, updated 2026-12-12
- #1090 `dependabot/npm_and_yarn/web/vite-8.4.2` → `master`, updated 2026-12-12

</details>

<details><summary><b>WittyMediaServer.com</b>: 1 open</summary>

- #32 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25

</details>

<details><summary><b>WittyModule</b>: 5 open</summary>

- #20 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #28 `w1/own-heading` → `v0.9.0-alpha`, updated 2026-11-29
- #31 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #32 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #36 `modularity-extension-points` → `v0.9.0-alpha`, updated 2026-12-10 **(0.9.5-alpha, protected)**

</details>

<details><summary><b>WittyModuleCatalog</b>: 1 open</summary>

- #11 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25

</details>

<details><summary><b>WittyPDF</b>: 5 open</summary>

- #19 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #29 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #30 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #31 `dependabot/npm_and_yarn/wittywilla/wittyink-4d2c7fc` → `main`, updated 2026-12-07
- #36 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyPhotos</b>: 6 open</summary>

- #17 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #33 `dependabot/npm_and_yarn/react-router-dom-7.18.7` → `main`, updated 2026-11-30
- #35 `dependabot/go_modules/modernc.org/sqlite-1.64.0` → `main`, updated 2026-12-07
- #36 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #37 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #42 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyPlay</b>: 11 open</summary>

- #174 `dependabot/go_modules/github.com/ulikunitz/xz-0.5.17` → `main`, updated 2026-11-30
- #175 `dependabot/go_modules/github.com/bodgit/sevenzip-1.6.5` → `main`, updated 2026-11-30
- #177 `dependabot/go_modules/github.com/pion/webrtc/v4-4.2.29` → `main`, updated 2026-11-30
- #178 `dependabot/npm_and_yarn/react-router-dom-7.18.7` → `main`, updated 2026-11-30
- #179 `dependabot/go_modules/modernc.org/sqlite-1.63.0` → `main`, updated 2026-11-30
- #180 `dependabot/go_modules/github.com/moby/moby/client-0.6.3` → `main`, updated 2026-11-30
- #181 `fix/pause-menu-saves` → `v0.9.0-alpha`, updated 2026-12-15 **(0.9.5-alpha, protected)**
- #182 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #183 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #185 `wittyplay-mobile` → `v0.9.0-alpha`, updated 2026-12-15 **(0.9.5-alpha, protected)**
- #189 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyReader</b>: 9 open</summary>

- #42 `fix/mac-origins` → `v0.9.0-alpha`, updated 2026-11-25
- #46 `dependabot/npm_and_yarn/types/react-19.3.3` → `main`, updated 2026-11-30
- #48 (draft) `36-mac-dmg-uninstaller-fits` → `v0.9.0-alpha`, updated 2026-12-03
- #49 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #50 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #51 `dependabot/npm_and_yarn/wittywilla/wittyebook-30e2bc6` → `main`, updated 2026-12-07
- #52 `dependabot/npm_and_yarn/wittywilla/wittyink-4d2c7fc` → `main`, updated 2026-12-07
- #53 `dependabot/npm_and_yarn/wittywilla/wittypdf-6e71f71` → `main`, updated 2026-12-07
- #54 `dependabot/npm_and_yarn/wittywilla/wittycomics-6f5e919` → `main`, updated 2026-12-07

</details>

<details><summary><b>WittyRelay</b>: 2 open</summary>

- #26 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #30 `dependabot/go_modules/golang.org/x/crypto-0.61.0` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyRigs</b>: 8 open</summary>

- #13 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #17 `dependabot/github_actions/actions/setup-go-7.1.0` → `main`, updated 2026-11-23
- #27 `dependabot/npm_and_yarn/react-router-dom-7.18.7` → `main`, updated 2026-11-30
- #30 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #31 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #32 `dependabot/go_modules/github.com/wittywilla/wittycouch-0.5.0` → `main`, updated 2026-12-07
- #33 `dependabot/go_modules/modernc.org/sqlite-1.64.0` → `main`, updated 2026-12-07
- #38 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyStats</b>: 4 open</summary>

- #12 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #23 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #24 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #29 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyTuner</b>: 8 open</summary>

- #31 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #43 `dependabot/npm_and_yarn/react-router-dom-7.18.7` → `main`, updated 2026-11-30
- #45 `dependabot/npm_and_yarn/esbuild-0.28.2` → `main`, updated 2026-11-30
- #46 (draft) `26-demo-without-drawtext` → `v0.9.0-alpha`, updated 2026-12-03
- #47 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #48 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #49 `dependabot/go_modules/modernc.org/sqlite-1.64.0` → `main`, updated 2026-12-07
- #54 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

<details><summary><b>WittyVisualizer</b>: 5 open</summary>

- #14 (draft) `docs/081-pictures` → `v0.9.0-alpha`, updated 2026-11-25
- #25 (draft) `24-metal-quad` → `v0.9.0-alpha`, updated 2026-12-03
- #26 `dependabot/github_actions/softprops/action-gh-release-3.0.5` → `main`, updated 2026-12-07
- #27 `dependabot/github_actions/actions/setup-node-7.2.0` → `main`, updated 2026-12-07
- #32 `dependabot/npm_and_yarn/vite-8.4.2` → `main`, updated 2026-12-14

</details>

## Repo settings before cleanup

| Repo | Licence | Wiki | Projects | Discussions | Delete branch on merge | Merge / squash / rebase | Auto-merge | Branch rulesets | Tag rulesets | Topics |
|---|---|---|---|---|---|---|---|---|---|---|
| WittyBluray | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 4 |
| WittyCD | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 5 |
| WittyComics | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 5 |
| WittyCouch | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 4 |
| WittyCouchHost | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 4 |
| WittyDVD | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 4 |
| WittyDisc | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 5 |
| WittyEbook | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 5 |
| WittyInk | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 5 |
| WittyIntegratedFileBrowser | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 4 |
| WittyMediaClient | GPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 8 |
| WittyMediaPlayer | GPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 6 |
| WittyMediaRemoteMedia | none | False | True | True | False | True/True/True | False | 0 | 0 | 5 |
| WittyMediaServer | AGPL-3.0 | False | True | True | False | True/True/True | True | 0 | 2 | 10 |
| WittyMediaServer.com | AGPL-3.0 | True | True | False | False | True/True/True | False | 0 | 0 | 3 |
| WittyModule | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 5 |
| WittyModuleCatalog | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 1 | 4 |
| WittyPDF | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 5 |
| WittyPhotos | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 5 |
| WittyPlay | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 6 |
| WittyReader | GPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 5 |
| WittyRelay | AGPL-3.0 | True | True | True | False | True/True/True | False | 0 | 2 | 4 |
| WittyRigs | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 4 |
| WittyStats | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 4 |
| WittyTuner | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 7 |
| WittyVisualizer | AGPL-3.0 | False | True | True | False | True/True/True | False | 0 | 2 | 5 |

## Branch inventory per repo

<details><summary><b>WittyBluray</b>: 25 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `cbb705d2c9cd` | merged | ancestor of refs/heads/main | delete-merged |
| `18-libbluray-1.5` | 2026-12-03 | `ad14bbcadc2c` | open-pr | open PR #36 | keep |
| `api6-player` | 2026-11-30 | `d1e2843bca1f` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `8b6d3fab5e2c` | open-pr | open PR #37 | keep |
| `dependabot/go_modules/github.com/wittywilla/wittymodule-0.5.5` | 2026-11-23 | `da5e6706f533` | stale | 1 commits not in release | delete-stale |
| `dependabot/go_modules/modernc.org/sqlite-1.64.0` | 2026-12-07 | `50f2bf991c2b` | open-pr | open PR #38 | keep |
| `deps-083` | 2026-11-23 | `fce01842286e` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `0536e1a94496` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `b8f0d38ee242` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `55337145f4b8` | open-pr | open PR #26 | keep |
| `fix/engine-no-network` | 2026-11-16 | `867ff72d560d` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `88ee0fb2994d` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `41ec45ea4f68` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `d4d9df87f0fd` | merged | ancestor of refs/heads/main | delete-merged |
| `player-api5` | 2026-11-16 | `1e5eb42161bf` | merged | ancestor of refs/heads/main | delete-merged |
| `sec/bdj-confine` | 2026-11-23 | `e92238da248c` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `0a1861e3a5ef` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `0a1861e3a5ef` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `8bc9b25c5f2a` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `cbb705d2c9cd` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `cbb705d2c9cd` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `cbb705d2c9cd` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-30 | `6eebede01990` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `eb6f4c976ae8` | merged | ancestor of refs/heads/main | delete-merged |
| `windows-pass` | 2026-11-15 | `d6be74243a17` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyCD</b>: 23 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `903986c1e84a` | merged | ancestor of refs/heads/main | delete-merged |
| `12-encoded-sheet-files` | 2026-11-18 | `a780521b7e1c` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-go-7.1.0` | 2026-11-23 | `a241848da76f` | open-pr | open PR #20 | keep |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `138334b34551` | open-pr | open PR #31 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `d04a8d0e2000` | open-pr | open PR #30 | keep |
| `dependabot/npm_and_yarn/react-router-dom-7.18.7` | 2026-11-30 | `9ed076c88558` | open-pr | open PR #29 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `356ffc5bb527` | open-pr | open PR #36 | keep |
| `deps-083` | 2026-11-23 | `b5dbf264f7c1` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `24ff46f4ff6b` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `d45f7c7046e3` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `c8bfdaf500d3` | open-pr | open PR #17 | keep |
| `m10/cd-deck` | 2026-11-29 | `ad177bb771b8` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `dac88dd7999e` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `b8872b846756` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `de07a7e3388a` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `ff9bd2aeffc0` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-22 | `e7ca50d46102` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `872c52cd1136` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `903986c1e84a` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `903986c1e84a` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `903986c1e84a` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `b22b0b60661d` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `fc6534c26f1e` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyComics</b>: 22 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `d1cb50868400` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-go-7.1.0` | 2026-11-23 | `ebf7dadc7810` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `19e74189472e` | open-pr | open PR #26 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `2a18af5e8149` | open-pr | open PR #25 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `3b008c79fcea` | open-pr | open PR #32 | keep |
| `dependabot/npm_and_yarn/wittywilla/wittyink-4d2c7fc` | 2026-12-07 | `298c7309f646` | open-pr | open PR #27 | keep |
| `deps-083` | 2026-11-23 | `5ee28e39c0c9` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `c9134f0c9d31` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `eab3baf83b9c` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `6110808e1e17` | open-pr | open PR #15 | keep |
| `m10/comics-keys` | 2026-11-29 | `cd148f2086b1` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `24d4b73d87eb` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `7edeba43ce96` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `01467bbe3352` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `766b24606066` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `766b24606066` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `fe0b4d762064` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `d1cb50868400` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `d1cb50868400` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `d1cb50868400` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `a83816dde5c1` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `91802f622984` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyCouch</b>: 29 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `e1b23168f427` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-go-7.1.0` | 2026-11-23 | `8e83a8b2aa49` | open-pr | open PR #20 | keep |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `43cee72fedaa` | open-pr | open PR #39 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `0857c2869f97` | open-pr | open PR #38 | keep |
| `dependabot/go_modules/github.com/pion/ice/v4-4.4.10` | 2026-12-07 | `0155fda4f5ad` | open-pr | open PR #40 | keep |
| `dependabot/go_modules/github.com/pion/ice/v4-4.4.9` | 2026-11-16 | `1f99878f2b60` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/go_modules/github.com/pion/rtcp-1.2.21` | 2026-12-14 | `d375b2461424` | open-pr | open PR #46 | keep |
| `dependabot/go_modules/github.com/pion/webrtc/v4-4.2.29` | 2026-11-30 | `ac9e945cc441` | open-pr | open PR #34 | keep |
| `dependabot/go_modules/golang.org/x/net-0.65.0` | 2026-12-14 | `075a79574302` | open-pr | open PR #47 | keep |
| `dependabot/go_modules/modernc.org/sqlite-1.64.0` | 2026-12-07 | `0ec5e4c20a9b` | open-pr | open PR #42 | keep |
| `dependabot/npm_and_yarn/esbuild-0.28.2` | 2026-11-23 | `95e0c77aa866` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/npm_and_yarn/react-router-dom-7.18.7` | 2026-11-30 | `5c521471edd4` | open-pr | open PR #36 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `e9a7a2275eef` | open-pr | open PR #48 | keep |
| `deps-083` | 2026-11-23 | `f2b46d24f5e0` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `a1094389e86b` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `bb65ed2e1ea4` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `d0f82f6d5217` | open-pr | open PR #18 | keep |
| `mac-start-here-readme` | 2026-11-23 | `34b396a88986` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `4da58036fbae` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `dbc3198ad278` | merged | ancestor of refs/heads/main | delete-merged |
| `modrev/couch-090` | 2026-11-29 | `bd2d1a73d90c` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `eab763983284` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `eab763983284` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `8b89bb31369c` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `e1b23168f427` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `e1b23168f427` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `e1b23168f427` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `54e36576d17d` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `af1510a17734` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyCouchHost</b>: 20 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `c3c633654250` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-go-7.1.0` | 2026-11-23 | `7c8b39e00bad` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/github_actions/softprops/action-gh-release-3.0.4` | 2026-11-09 | `7e0e708ec47a` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `6aff6ad3d0a2` | open-pr | open PR #20 | keep |
| `deps-083` | 2026-11-23 | `a9462b17be55` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `4a0494994bda` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `adc89022ae67` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `8fd427cc2cd0` | open-pr | open PR #11 | keep |
| `fix-tag-cmake-version` | 2026-11-30 | `3cfb38f384f7` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `8e7f9dce5cf5` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `7a26ea366f77` | release |  | keep |
| `v0.8.0-alpha` | 2026-11-16 | `147fcefd677f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `147fcefd677f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `ad412b4c6a52` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `c3c633654250` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `c3c633654250` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `c3c633654250` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `b1c48ae9e54d` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-28 | `79981485a98a` | merged | ancestor of refs/heads/main | delete-merged |
| `w1/release-tool-060` | 2026-11-29 | `28bca35c1b6b` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyDVD</b>: 23 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `d63bfb2c27ac` | merged | ancestor of refs/heads/main | delete-merged |
| `api6-player` | 2026-11-30 | `5bd8b5e71808` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `dependabot/github_actions/actions/setup-go-7.1.0` | 2026-11-23 | `f1da6f41c042` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `dfb971943844` | open-pr | open PR #32 | keep |
| `dependabot/go_modules/modernc.org/sqlite-1.64.0` | 2026-12-07 | `bac7954fa6a0` | open-pr | open PR #33 | keep |
| `deps-083` | 2026-11-23 | `564d212f85f0` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `9f29e9141c91` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `ea580049cba5` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `f479372207a1` | open-pr | open PR #20 | keep |
| `fix/engine-no-network` | 2026-11-16 | `28063670699b` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `6fd30bf5a7dd` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `f8d3573dc53c` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `742d90475bea` | merged | ancestor of refs/heads/main | delete-merged |
| `player-api5` | 2026-11-16 | `947f8d60eaa3` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `d21dfc3f94a7` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `d21dfc3f94a7` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `1d621e5d721f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `d63bfb2c27ac` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `d63bfb2c27ac` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `d63bfb2c27ac` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-30 | `254ca4ec936d` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `419c4a835b26` | merged | ancestor of refs/heads/main | delete-merged |
| `windows-pass` | 2026-11-15 | `0bf2fa99650d` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyDisc</b>: 25 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `c66d8b2ff610` | merged | ancestor of refs/heads/main | delete-merged |
| `14-stall-watchdog-seeks` | 2026-11-18 | `d9703eef67a5` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `fadf6041c9c8` | open-pr | open PR #32 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `431064a3024a` | open-pr | open PR #33 | keep |
| `dependabot/npm_and_yarn/hls.js-1.7.5` | 2026-12-14 | `d57e2c34082d` | open-pr | open PR #38 | keep |
| `dependabot/npm_and_yarn/react-router-dom-7.18.6` | 2026-11-23 | `71aa42c44fe5` | stale | 1 commits not in release | delete-stale |
| `dependabot/npm_and_yarn/react-router-dom-7.18.7` | 2026-11-30 | `d9b16015bbc5` | open-pr | open PR #30 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `920d1a3b0665` | open-pr | open PR #39 | keep |
| `deps-083` | 2026-11-23 | `76d9955cb872` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `9394f34a8687` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `9bff31d588e2` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `7000455dff5b` | open-pr | open PR #19 | keep |
| `m10/revamp-090` | 2026-11-29 | `057949c445ec` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `ade4949428e0` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `09609b0e5bee` | release |  | keep |
| `menu-bar-layout` | 2026-11-15 | `24bd9a89d83c` | merged | ancestor of refs/heads/main | delete-merged |
| `mod082-pass` | 2026-11-23 | `ce992397f70f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `3033e26ab3c4` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-22 | `d827108702bd` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `90f0b6f19b29` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `c66d8b2ff610` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `c66d8b2ff610` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `c66d8b2ff610` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `4a02569a278e` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-28 | `26a13a1d6517` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyEbook</b>: 22 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `92f0a1061dcc` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `f7f805327562` | open-pr | open PR #31 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `955c6fc730ac` | open-pr | open PR #30 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `7b3817fded7b` | open-pr | open PR #37 | keep |
| `dependabot/npm_and_yarn/wittywilla/wittyink-4d2c7fc` | 2026-12-07 | `95a5a6a2470e` | open-pr | open PR #32 | keep |
| `deps-083` | 2026-11-23 | `bdfd1532c993` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `df1d80e4235a` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `7cbb0a4b56d2` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `3c036c459071` | open-pr | open PR #19 | keep |
| `m10/focus-ring` | 2026-11-29 | `ead406b61bef` | merged | ancestor of refs/heads/main | delete-merged |
| `m10/panel-keys` | 2026-11-29 | `44f79f0788b3` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `589e4c430f3b` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `18770bebbdef` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `6400af2ebadb` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `7a67931e4c71` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `7a67931e4c71` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `48d819df6ca9` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `92f0a1061dcc` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `92f0a1061dcc` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `92f0a1061dcc` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `9fe47f95fff0` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `261f04a225f7` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyInk</b>: 21 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `0e57e9938840` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `7079a37d1bab` | open-pr | open PR #25 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `a2990cc999f6` | open-pr | open PR #26 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `a04efff0a9d1` | open-pr | open PR #31 | keep |
| `deps-083` | 2026-11-23 | `2de06013f4e1` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `2c68f4919f7e` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `be5404f165ea` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `af4ae75cf2b1` | open-pr | open PR #11 | keep |
| `m10/focus-rings` | 2026-11-29 | `c19749c81119` | merged | ancestor of refs/heads/main | delete-merged |
| `m10/no-old-labels` | 2026-11-29 | `cf9c8a00a4af` | merged | ancestor of refs/heads/main | delete-merged |
| `m10/panel-focus` | 2026-11-29 | `474f42df8a59` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `5ad81122bf6a` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `262db3d1b975` | release |  | keep |
| `v0.8.0-alpha` | 2026-11-16 | `d4aba80ce805` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `d4aba80ce805` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `b175c6dc34db` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `b175c6dc34db` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `0e57e9938840` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `0e57e9938840` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `4d2c7fca4c21` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-28 | `d8a495db0bf4` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyIntegratedFileBrowser</b>: 25 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `10c7190c6302` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `7075826d47d5` | open-pr | open PR #53 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `98e5cf64a5f6` | open-pr | open PR #54 | keep |
| `dependabot/go_modules/github.com/wittywilla/wittymodule-0.5.5` | 2026-11-23 | `a4391eb47cc4` | stale | 1 commits not in release | delete-stale |
| `dependabot/go_modules/golang.org/x/sys-0.50.0` | 2026-11-16 | `381dce4d50f7` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/go_modules/golang.org/x/sys-0.51.0` | 2026-12-14 | `295f24f7b504` | open-pr | open PR #60 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `964c1f504271` | open-pr | open PR #59 | keep |
| `deps-083` | 2026-11-23 | `65a8b62a2c0b` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `3efcc97ea355` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures-2` | 2026-11-16 | `ee617357e2ed` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `f6e9bc548dde` | open-pr | open PR #40 | keep |
| `m10/ifb-085-path` | 2026-11-29 | `dcd4a0bc5254` | merged | PR #49 merged | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `f004ee1f17b9` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `5825ef0a390f` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `dfeeca03664a` | merged | ancestor of refs/heads/main | delete-merged |
| `modrev/ifb-090` | 2026-11-29 | `27c1f6d7f0f8` | merged | ancestor of refs/heads/main | delete-merged |
| `screenshots` | 2026-11-04 | `53be9f54335c` | stale | 6 commits not in release | delete-stale |
| `v0.8.0-alpha` | 2026-11-16 | `5bdafe2ca226` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `5bdafe2ca226` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `bc9e60685422` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `10c7190c6302` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `10c7190c6302` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-29 | `275335f1c44d` | merged | contained in tag v0.4.4 | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `41a089f14abf` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `3092c765a892` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyMediaClient</b>: 149 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `085-check-connection` | 2026-11-24 | `1835083c0280` | merged | ancestor of refs/heads/main | delete-merged |
| `131-132-atv-timeshift-hints` | 2026-11-24 | `41a65160cc8f` | merged | ancestor of refs/heads/main | delete-merged |
| `153-top-tabs-room` | 2026-12-03 | `f09b3178414f` | open-pr | open PR #263 | keep |
| `498-bidi-clients` | 2026-11-24 | `48ca4856f00e` | merged | ancestor of refs/heads/main | delete-merged |
| `554-client-a11y` | 2026-11-23 | `d284ad3997ff` | merged | ancestor of refs/heads/main | delete-merged |
| `60-merge-main-into-081` | 2026-11-18 | `bed2284052a7` | merged | ancestor of refs/heads/main | delete-merged |
| `60-ui-parity` | 2026-11-18 | `b73b39a277f1` | merged | ancestor of refs/heads/main | delete-merged |
| `63-tv-levels` | 2026-11-18 | `70c358badd69` | merged | ancestor of refs/heads/main | delete-merged |
| `645-search-voice` | 2026-11-24 | `2b5f14fcbd00` | merged | ancestor of refs/heads/main | delete-merged |
| `648-timeshift` | 2026-11-24 | `16d69b35522f` | merged | ancestor of refs/heads/main | delete-merged |
| `65-relay-limits` | 2026-11-18 | `8f2398ec5bbc` | merged | ancestor of refs/heads/main | delete-merged |
| `68-hero-scrim-theme-colours` | 2026-12-03 | `0a45c381a00c` | open-pr | open PR #264 | keep |
| `68-xcode-27-2` | 2026-12-03 | `4b9dd5c603f4` | open-pr | open PR #260 | keep |
| `688-no-live-skip-forward` | 2026-11-24 | `5c4948281837` | merged | ancestor of refs/heads/main | delete-merged |
| `69-tv-levels-page` | 2026-12-03 | `a90802e60a03` | open-pr | open PR #265 | keep |
| `70-mac-dmg-uninstaller-fits` | 2026-12-03 | `f0e13da5ae79` | open-pr | open PR #267 | keep |
| `70-mac-retina-hairline-test` | 2026-12-03 | `1d7e37acbcd2` | open-pr | open PR #266 | keep |
| `78-native-player-menus` | 2026-11-24 | `5c8d2a5dfcea` | merged | ancestor of refs/heads/main | delete-merged |
| `90-tv-settings` | 2026-12-03 | `9f50eb95b470` | open-pr | open PR #261 | keep |
| `91-apple-082-ui` | 2026-12-03 | `9e4e3088c0a2` | open-pr | open PR #262 | keep |
| `align-085` | 2026-11-24 | `01a591c9592a` | merged | ancestor of refs/heads/main | delete-merged |
| `android-070-contract` | 2026-11-29 | `877db5964081` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `android-070-livetv` | 2026-11-29 | `6cf440735139` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `android-070-phone-player` | 2026-11-29 | `3d9ccb2e08f9` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `android-070-postupdate` | 2026-11-29 | `99afe14bf2df` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `android-cutout-landscape` | 2026-11-29 | `81b744101c23` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `android-no-module-pad-maps` | 2026-11-29 | `4b79bbda9b81` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `android-polish-screenshots` | 2026-11-04 | `216fe56961ef` | stale | 3 commits not in release | delete-stale |
| `android-tap-controls` | 2026-11-29 | `50798bb40f23` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `android-web-look-screenshots` | 2026-11-05 | `3c2be9db7d9e` | stale | 1 commits not in release | delete-stale |
| `apple-081-ui` | 2026-11-22 | `f461e26b5556` | merged | ancestor of refs/heads/main | hold |
| `apple-082-ui` | 2026-11-22 | `6e12b35cb8ff` | open-pr | open PR #91 | keep |
| `apple-listening-screenshots` | 2026-11-04 | `eede4307000c` | stale | 1 commits not in release | delete-stale |
| `apple-mobile-look-screenshots` | 2026-11-05 | `dc377ea100c9` | stale | 5 commits not in release | delete-stale |
| `apple070-contract` | 2026-11-29 | `8f1a6f331971` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `apple070-enter-code` | 2026-11-29 | `8dab7a0eb5df` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `apple070-fix183` | 2026-11-29 | `1332182772ad` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `apple070-live-auto` | 2026-11-29 | `bd3be35da31b` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `apple070-mac-steps` | 2026-11-29 | `f6392c267e8f` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `apple070-mobile-native` | 2026-11-29 | `70a92ea63434` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `apple070-no-module-pads` | 2026-11-29 | `97e1bee8821c` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `apple070-post-update` | 2026-11-29 | `7f7f1e5dc29b` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `apple070-read-fixes` | 2026-11-29 | `88bc0a5c2298` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `apple070-saved-data` | 2026-11-29 | `fc89dd862205` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `apple070-taps` | 2026-11-29 | `b23c0ced333d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `atv-wittytv-screenshots` | 2026-11-04 | `8ec69b637f62` | stale | 1 commits not in release | hold |
| `av-speed-090` | 2026-11-25 | `5a9746c22a67` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `away-from-home-apps` | 2026-11-29 | `88a31b8556b2` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `centre-layout-083` | 2026-11-23 | `6e4b764b3500` | merged | ancestor of refs/heads/main | delete-merged |
| `changelog-fragments-090` | 2026-11-29 | `5da1d702e73c` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `ci-go-retry` | 2026-11-24 | `651f83b241ab` | merged | ancestor of refs/heads/main | delete-merged |
| `ci-light-prs` | 2026-11-29 | `4972801f00d0` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `ci/site-after-release` | 2026-11-23 | `d879c5932e99` | merged | ancestor of refs/heads/main | delete-merged |
| `ci/snap-container-timeout` | 2026-11-23 | `8b1a243c2920` | merged | ancestor of refs/heads/main | delete-merged |
| `clients-081-parity` | 2026-11-19 | `4af3a5809e0b` | merged | ancestor of refs/heads/main | hold |
| `clients-connect-082` | 2026-11-23 | `53967bde80f3` | merged | ancestor of refs/heads/main | delete-merged |
| `clients-issues-082` | 2026-11-23 | `e222456dec24` | merged | ancestor of refs/heads/main | delete-merged |
| `clients-upnext` | 2026-12-15 | `01a5e736026f` | open-pr | open PR #271 | keep |
| `connecting-screen` | 2026-11-28 | `7b717411a135` | merged | ancestor of refs/heads/main | delete-merged |
| `connecting-screen-090` | 2026-11-28 | `ab09aa340a64` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `desk070-185-joinrun` | 2026-11-29 | `bf72ac85821f` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `desk070-186-contract` | 2026-11-29 | `03d53a531d4b` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `desk070-190-strings` | 2026-11-29 | `062fffae62cb` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `desk070-bugs` | 2026-11-29 | `52ada03962b9` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `desk070-postupdate` | 2026-11-29 | `671b8fec8392` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `desktop-connect-screenshots` | 2026-11-04 | `4265d351ca26` | stale | 1 commits not in release | delete-stale |
| `desktop-connect-spec-screenshots` | 2026-11-05 | `a8133e9f7af3` | stale | 1 commits not in release | delete-stale |
| `desktop-design2-p2p` | 2026-11-16 | `4bbc1dc0c184` | merged | ancestor of refs/heads/main | delete-merged |
| `desktop-from-away` | 2026-11-15 | `8d1704465e3b` | merged | ancestor of refs/heads/main | delete-merged |
| `desktop-joinrun-070` | 2026-11-28 | `16f549e325d6` | stale | 2 commits not in release | delete-stale |
| `desktop-tests-082` | 2026-11-23 | `0ebad60de934` | merged | ancestor of refs/heads/main | delete-merged |
| `desktop-tv-start-082` | 2026-11-23 | `7b4aff2c09d0` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/docs` | 2026-11-29 | `ee4eac934ed2` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/games-notes` | 2026-11-29 | `1dc0fde89d25` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/pictures-demo-only` | 2026-11-29 | `3762f9e1a4e8` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/pictures-demo-only-main` | 2026-11-29 | `53b03acb14d3` | open-pr | open PR #241 | keep |
| `docs-090/pictures-demo-only-v0.8.5-alpha` | 2026-11-29 | `5343bbba3496` | open-pr | open PR #242 | keep |
| `docs/080-pictures` | 2026-11-16 | `b267e5dbc733` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-24 | `2f110e9b97dc` | merged | ancestor of refs/heads/main | delete-merged |
| `dsk2-224-help-text` | 2026-11-29 | `29d0c37c2e43` | stale | 1 commits not in release | delete-stale |
| `dsk2-228-tv-menu-pad` | 2026-11-29 | `a1c6434e51f6` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `dsk2-230-lost-retry` | 2026-11-29 | `8531df078bb9` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `dsk2-237-away-words` | 2026-11-29 | `e713f9651e6d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `dsk2-249-code-wait` | 2026-11-29 | `b025f064f921` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `dsk2-qr-gap` | 2026-11-29 | `d327699050d4` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `duo-resizable` | 2026-12-03 | `42d3e6036c19` | open-pr | open PR #268 | keep |
| `fix/android-stable-signing` | 2026-11-23 | `02e0e1d1996f` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/cast-crew-cards` | 2026-12-07 | `fb31b1067d1d` | open-pr | open PR #270 | keep |
| `fix/pause-menu-saves` | 2026-12-07 | `4e32eda0774e` | open-pr | open PR #269 | keep |
| `fix/visualizer-remote` | 2026-11-25 | `8272d8b9dd18` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/visualizer-remote-090` | 2026-11-25 | `40261e0ed3b7` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `live-realign-065` | 2026-11-25 | `3bd870045865` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `afad22b2412e` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `b3189416039d` | release |  | keep |
| `nas-playback-085` | 2026-11-24 | `a0600237b784` | merged | ancestor of refs/heads/main | delete-merged |
| `notifications-084` | 2026-11-24 | `01dad36950f5` | merged | ancestor of refs/heads/main | delete-merged |
| `p2p-harden-082` | 2026-11-23 | `9fe2594d879e` | merged | ancestor of refs/heads/main | delete-merged |
| `pairing-lab-085` | 2026-11-24 | `c2d9c947266e` | open-pr | open PR #143 | keep |
| `parental-controls` | 2026-11-24 | `111308b605e9` | merged | ancestor of refs/heads/main | delete-merged |
| `phone-pair-away` | 2026-11-24 | `34c954129e75` | merged | ancestor of refs/heads/main | delete-merged |
| `plus30-tv` | 2026-11-25 | `02e6a1a91668` | merged | ancestor of refs/heads/main | delete-merged |
| `plus30-tv-090` | 2026-11-25 | `9237bfd61ee3` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `pr-shots-60` | 2026-11-18 | `ea55564df409` | stale | 1 commits not in release | hold |
| `relay-invite-614` | 2026-11-23 | `0ece23a3ae90` | merged | ancestor of refs/heads/main | delete-merged |
| `release-051` | 2026-11-16 | `9ce2966b5a81` | merged | ancestor of refs/heads/main | delete-merged |
| `release-065` | 2026-11-29 | `fecef6f3a5f4` | merged | ancestor of refs/heads/main | delete-merged |
| `remote-access-083` | 2026-11-23 | `b12bde5ab84d` | merged | ancestor of refs/heads/main | delete-merged |
| `sec/mac-checks` | 2026-11-23 | `9dd5987bb2d2` | merged | ancestor of refs/heads/main | delete-merged |
| `settings-parity-083` | 2026-11-24 | `bdecb3d80c5e` | merged | ancestor of refs/heads/main | delete-merged |
| `smoke-away-cgroup` | 2026-11-24 | `6b06625427a2` | merged | ancestor of refs/heads/main | delete-merged |
| `smoke-connecting-flake` | 2026-11-29 | `f8f93322be97` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `smoke-connecting-proof` | 2026-11-29 | `6c2883312e41` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `smoke-e2e` | 2026-11-24 | `37c114ae5128` | merged | ancestor of refs/heads/main | delete-merged |
| `smoke-phone-guide` | 2026-11-29 | `1b4682364738` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `smoke-readme-rerun` | 2026-11-24 | `8f23c1a78f73` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `smoke-rotation-retry` | 2026-11-25 | `d3358b978973` | merged | ancestor of refs/heads/main | delete-merged |
| `speed-cap-086` | 2026-11-25 | `c9935041cf5b` | merged | ancestor of refs/heads/main | delete-merged |
| `speed-cap-090` | 2026-11-25 | `f2bfff75f8b3` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `speed-resync-086` | 2026-11-25 | `699a1b71a1d0` | merged | ancestor of refs/heads/main | delete-merged |
| `speed-resync-090` | 2026-11-25 | `95322bd7ecfd` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `standalone-pages-083` | 2026-11-24 | `de3ddd12bb86` | merged | ancestor of refs/heads/main | delete-merged |
| `sync-connect-steps-090` | 2026-11-29 | `f5f51e9b6428` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `themes-sync-082` | 2026-11-23 | `615ba2d22f68` | merged | ancestor of refs/heads/main | delete-merged |
| `tv-album-081` | 2026-11-22 | `94deb4744080` | merged | ancestor of refs/heads/main | delete-merged |
| `tv-banner-3s` | 2026-11-22 | `41b208358183` | merged | ancestor of refs/heads/main | delete-merged |
| `tv-card-081` | 2026-11-22 | `7e8a83407f7e` | stale | 2 commits not in release | delete-stale |
| `tv-card-title-size` | 2026-11-23 | `3284bc8d131e` | merged | ancestor of refs/heads/main | delete-merged |
| `tv-fullscreen-handover` | 2026-11-25 | `273cb10b42ab` | merged | ancestor of refs/heads/main | delete-merged |
| `tv-join-hint-090` | 2026-11-28 | `40df5888ca30` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `tv-picker-pairing-081` | 2026-11-22 | `de867178be46` | merged | ancestor of refs/heads/main | delete-merged |
| `tv-polish-082` | 2026-11-23 | `57f435ba7a0c` | merged | ancestor of refs/heads/main | delete-merged |
| `tv-quality-menu-081` | 2026-11-22 | `9c291a6f69cc` | merged | ancestor of refs/heads/main | delete-merged |
| `tv-settings-082` | 2026-11-22 | `1423598f4ec4` | stale | 5 commits not in release | delete-stale |
| `tv-small-fixes-081` | 2026-11-22 | `f90f84def8db` | merged | ancestor of refs/heads/main | delete-merged |
| `tv-top-menu-screenshots` | 2026-11-05 | `a79d9c8a63bc` | stale | 1 commits not in release | delete-stale |
| `ui-audit-085` | 2026-11-24 | `e39276491bf3` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `4589c3e6232a` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-23 | `5509ef954012` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `97661299fe82` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-24 | `f49856708dae` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-24 | `ee26eef44383` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-29 | `8faab1a1035e` | open-pr-base | open PR #[242] | keep |
| `v0.9.0-alpha` | 2026-11-29 | `64b92262d823` | release |  | keep |
| `windows-pass` | 2026-11-15 | `0ac59abf8283` | merged | patches in refs/heads/main | delete-merged |
| `wittyplay-android-stream` | 2026-11-23 | `6216b29ab7aa` | merged | ancestor of refs/heads/main | delete-merged |
| `wittyplay-slow-first-picture` | 2026-11-23 | `0083ad1bbb3a` | merged | ancestor of refs/heads/main | delete-merged |
| `wittytv-guide-picker-081` | 2026-11-22 | `69e967b958ea` | merged | ancestor of refs/heads/main | delete-merged |
| `wtv-phone-086` | 2026-11-25 | `203608a64656` | merged | ancestor of refs/heads/main | delete-merged |
| `wtv-phone-090` | 2026-11-25 | `a56e33bcd477` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |

</details>

<details><summary><b>WittyMediaPlayer</b>: 14 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `api6-parts` | 2026-11-30 | `c5989b504091` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/docs` | 2026-11-29 | `09740f5afcbc` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `f1ce60737734` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `fix/18-release-0.1.3` | 2026-11-16 | `2137e764a7ca` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `473bfb530199` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `main` | 2026-12-09 | `24e0903ff200` | release |  | keep |
| `site-build-on-release` | 2026-11-23 | `7164b2b302e6` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `f33b8befd466` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `f33b8befd466` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `601d17a214cc` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `29a310afdf57` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `29a310afdf57` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `29a310afdf57` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.9.0-alpha` | 2026-11-30 | `18389db12053` | release |  | keep |

</details>

<details><summary><b>WittyMediaRemoteMedia</b>: 10 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `docs-090/docs` | 2026-11-29 | `f006d4d4a99a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `01291e86225d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `main` | 2026-12-09 | `f60c48eaf5b6` | release |  | keep |
| `v0.8.0-alpha` | 2026-11-16 | `4b80f5e9800a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `4b80f5e9800a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `9eed13403228` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `9eed13403228` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `9eed13403228` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `9eed13403228` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `9f2efa1728a0` | release |  | keep |

</details>

<details><summary><b>WittyMediaServer</b>: 448 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `082-art-width` | 2026-11-23 | `fd4658a88d53` | merged | ancestor of refs/heads/master | delete-merged |
| `082-contract-every-build` | 2026-11-23 | `14507ad6da16` | merged | ancestor of refs/heads/master | delete-merged |
| `082-dead-code` | 2026-11-23 | `08c45b8c7058` | merged | ancestor of refs/heads/master | delete-merged |
| `082-helper-restart` | 2026-11-23 | `49a5ca1025fb` | merged | ancestor of refs/heads/master | delete-merged |
| `082-libraries-readonly` | 2026-11-23 | `7518b50d5370` | merged | ancestor of refs/heads/master | delete-merged |
| `082-module-bundle-reports` | 2026-11-23 | `f10923e7cad4` | merged | ancestor of refs/heads/master | delete-merged |
| `082-mpegts-tests` | 2026-11-23 | `35f8ee92fbd9` | merged | ancestor of refs/heads/master | delete-merged |
| `082-music-albums` | 2026-11-23 | `20a6b8387473` | merged | ancestor of refs/heads/master | delete-merged |
| `082-player` | 2026-11-23 | `9f33faa9c5dd` | merged | ancestor of refs/heads/master | delete-merged |
| `082-server-log` | 2026-11-23 | `eb8bea9e891b` | merged | ancestor of refs/heads/master | delete-merged |
| `082-stale-art` | 2026-11-23 | `10a6a04f349a` | merged | ancestor of refs/heads/master | delete-merged |
| `082-tests` | 2026-11-23 | `4390089290ea` | merged | ancestor of refs/heads/master | delete-merged |
| `082-tv-music` | 2026-11-23 | `dfba907b294a` | merged | ancestor of refs/heads/master | delete-merged |
| `082-web-fixes` | 2026-11-23 | `d19aceeb3be7` | merged | ancestor of refs/heads/master | delete-merged |
| `082-wittyinfo-memory` | 2026-11-23 | `7e2a160d2484` | merged | ancestor of refs/heads/master | delete-merged |
| `083-setup-simplify` | 2026-11-24 | `d91e17787228` | merged | ancestor of refs/heads/master | delete-merged |
| `084-perf-overhaul` | 2026-11-24 | `9d0e6c85756c` | merged | ancestor of refs/heads/master | delete-merged |
| `085-check-connection` | 2026-11-24 | `46ef090b6ef0` | merged | ancestor of refs/heads/master | delete-merged |
| `085-public-relay-only` | 2026-11-24 | `8b2c9673c003` | merged | ancestor of refs/heads/master | delete-merged |
| `085-tv-walk-map` | 2026-11-24 | `4855c2c17c27` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `1035-forced-idr` | 2026-12-02 | `aa7496a84b85` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `115-soak-report` | 2026-11-05 | `216586bd789d` | stale | 1 commits not in release | delete-stale |
| `17-lyrics-hang-shots` | 2026-11-04 | `26c453aadf2a` | stale | 1 commits not in release | delete-stale |
| `176-music-videos-shots` | 2026-11-04 | `e399aee43b41` | stale | 1 commits not in release | delete-stale |
| `280-tuner-check-try-shots` | 2026-11-04 | `eb81061a2fde` | stale | 1 commits not in release | delete-stale |
| `378-setup-module-steps` | 2026-11-16 | `b83dbab1d17a` | merged | ancestor of refs/heads/master | delete-merged |
| `380-theme-follows-look` | 2026-11-16 | `a8844f165a58` | merged | ancestor of refs/heads/master | delete-merged |
| `382-setup-module-icons` | 2026-11-18 | `1b0292d6205c` | merged | ancestor of refs/heads/master | delete-merged |
| `384-module-icons-fresh` | 2026-11-16 | `19cf3c1ea38e` | merged | ancestor of refs/heads/master | delete-merged |
| `385-setup-language-first` | 2026-11-16 | `76f6bdbb1ea4` | merged | ancestor of refs/heads/master | delete-merged |
| `387-i18n-media` | 2026-11-16 | `77af15470cc6` | merged | ancestor of refs/heads/master | delete-merged |
| `387-i18n-pages` | 2026-11-16 | `c6b5d334c244` | merged | ancestor of refs/heads/master | delete-merged |
| `387-i18n-sdui` | 2026-11-16 | `5b3a4d7b7a6b` | merged | ancestor of refs/heads/master | delete-merged |
| `387-i18n-server` | 2026-11-16 | `96bab5256806` | merged | ancestor of refs/heads/master | delete-merged |
| `387-i18n-settings` | 2026-11-16 | `27a0812445b8` | merged | ancestor of refs/heads/master | delete-merged |
| `387-i18n-settings-pages` | 2026-11-16 | `73af5b2481c2` | merged | ancestor of refs/heads/master | delete-merged |
| `387-i18n-settings-store` | 2026-11-16 | `41532660d28e` | merged | ancestor of refs/heads/master | delete-merged |
| `387-i18n-setup` | 2026-11-16 | `6b6b059730fa` | merged | ancestor of refs/heads/master | delete-merged |
| `387-i18n-shell` | 2026-11-16 | `17d713cf9086` | merged | ancestor of refs/heads/master | delete-merged |
| `387-i18n-tv` | 2026-11-16 | `a6030daf8a3d` | merged | ancestor of refs/heads/master | delete-merged |
| `387-translate-ui` | 2026-11-18 | `45b96a4562ad` | merged | ancestor of refs/heads/master | delete-merged |
| `390-scene-class` | 2026-11-16 | `aad41e404953` | merged | ancestor of refs/heads/master | delete-merged |
| `395-race-shards` | 2026-11-23 | `bea81bf65d18` | merged | ancestor of refs/heads/master | delete-merged |
| `400-detail-actions-left` | 2026-11-18 | `d6bc6c31813d` | merged | ancestor of refs/heads/master | delete-merged |
| `401-player-menu-contrast` | 2026-11-17 | `abc7088ceaf3` | merged | ancestor of refs/heads/master | delete-merged |
| `402-theme-fades` | 2026-11-17 | `cebfadcc36d1` | merged | ancestor of refs/heads/master | delete-merged |
| `403-phone-bar-logo-centre` | 2026-11-17 | `8559f6d8d14d` | merged | ancestor of refs/heads/master | delete-merged |
| `404-episode-cards-grid` | 2026-11-18 | `3372dee6d781` | merged | ancestor of refs/heads/master | delete-merged |
| `405-tv-live-button` | 2026-11-17 | `87f6471771d5` | merged | ancestor of refs/heads/master | delete-merged |
| `406-bumper-libraries` | 2026-11-17 | `fcb5b4c60ea0` | merged | ancestor of refs/heads/master | delete-merged |
| `407-karaoke-legacy` | 2026-11-17 | `897a0ec9aaf8` | merged | ancestor of refs/heads/master | delete-merged |
| `408-karaoke-cover` | 2026-11-17 | `a89b7771e997` | merged | ancestor of refs/heads/master | delete-merged |
| `414-karaoke-mix-controls` | 2026-11-17 | `66b497ee251c` | merged | ancestor of refs/heads/master | delete-merged |
| `419-stream-quality` | 2026-11-18 | `49a3503ea7c7` | merged | ancestor of refs/heads/master | delete-merged |
| `421-phone-detail-hero` | 2026-11-17 | `a4f6de8bd633` | stale | 1 commits not in release | delete-stale |
| `423-theme-text-contrast` | 2026-11-18 | `f468238282a0` | merged | ancestor of refs/heads/master | delete-merged |
| `424-karaoke-voice-settings` | 2026-11-17 | `5ffffe1e1d71` | merged | ancestor of refs/heads/master | delete-merged |
| `426-topbar-content-offset` | 2026-11-18 | `94ab4a810935` | merged | ancestor of refs/heads/master | delete-merged |
| `427-module-step-done` | 2026-11-17 | `d821c236a8d2` | merged | ancestor of refs/heads/master | delete-merged |
| `428-music-navigation` | 2026-11-17 | `d426b772e6ff` | merged | ancestor of refs/heads/master | delete-merged |
| `430-karaoke-demucs-install` | 2026-11-18 | `5de2036ba108` | merged | ancestor of refs/heads/master | delete-merged |
| `430-karaoke-directml` | 2026-11-18 | `1078963645bb` | merged | ancestor of refs/heads/master | delete-merged |
| `431-todo-recording-test` | 2026-11-17 | `3cf528216f4e` | stale | 1 commits not in release | delete-stale |
| `437-gpu-transcode-pipeline` | 2026-11-18 | `9b79f8348498` | merged | ancestor of refs/heads/master | delete-merged |
| `438-ui-audit-groundwork` | 2026-11-18 | `d3cf055fd19a` | merged | ancestor of refs/heads/master | delete-merged |
| `442-seek-bursts` | 2026-11-18 | `dbaf4abc20c8` | merged | ancestor of refs/heads/master | delete-merged |
| `445-gaming-docs-perf` | 2026-11-18 | `38c8917ad889` | merged | ancestor of refs/heads/master | delete-merged |
| `447-module-missing-names-the-missing-one` | 2026-11-18 | `359fa1bc2cfb` | merged | ancestor of refs/heads/master | delete-merged |
| `449-controller-first-click` | 2026-11-18 | `5250e4626eb7` | merged | ancestor of refs/heads/master | delete-merged |
| `451-spec-test-windows-path` | 2026-11-18 | `c3ae14bba1d0` | merged | patches in refs/heads/master | delete-merged |
| `453-audit-allowlist` | 2026-11-18 | `1a41453b21ce` | merged | ancestor of refs/heads/master | delete-merged |
| `455-spec-test-windows-path` | 2026-11-18 | `b507231c10a5` | merged | ancestor of refs/heads/master | delete-merged |
| `457-video-player-polish` | 2026-11-18 | `6afcfdf8fb24` | merged | ancestor of refs/heads/master | delete-merged |
| `459-wittyinfo` | 2026-11-18 | `7c976aa13ca3` | merged | ancestor of refs/heads/master | delete-merged |
| `459-wittyinfo-ui` | 2026-11-18 | `95a5d76d187e` | merged | ancestor of refs/heads/master | delete-merged |
| `463-music-karaoke-phone` | 2026-11-18 | `e04e975ba6da` | merged | ancestor of refs/heads/master | delete-merged |
| `465-music-look` | 2026-11-18 | `ca8371bd80ec` | merged | ancestor of refs/heads/master | delete-merged |
| `469-tv-levels` | 2026-11-18 | `8e96e5007015` | merged | ancestor of refs/heads/master | delete-merged |
| `470-player-ui-audit` | 2026-11-24 | `2e675f3f2345` | merged | ancestor of refs/heads/master | delete-merged |
| `471-data-location` | 2026-11-18 | `6fceab757867` | merged | ancestor of refs/heads/master | delete-merged |
| `471-service-data-tests` | 2026-11-19 | `cc55d2ebb5a5` | merged | ancestor of refs/heads/master | delete-merged |
| `472-live-tv-checkup` | 2026-11-19 | `97c3d7be5127` | merged | ancestor of refs/heads/master | delete-merged |
| `476-p2p-robust` | 2026-11-18 | `525337e75005` | merged | ancestor of refs/heads/master | delete-merged |
| `479-people-photo-token` | 2026-11-18 | `0b4622568e09` | merged | ancestor of refs/heads/master | delete-merged |
| `481-runtime-minutes` | 2026-11-18 | `9987c6810725` | merged | ancestor of refs/heads/master | delete-merged |
| `483-untitled-streams` | 2026-11-18 | `594bb03f8dbe` | merged | ancestor of refs/heads/master | delete-merged |
| `485-encrypted-pdf-meta` | 2026-11-18 | `3b40ad2fadda` | merged | ancestor of refs/heads/master | delete-merged |
| `487-timezone-race` | 2026-11-19 | `931524372fe5` | merged | ancestor of refs/heads/master | delete-merged |
| `489-album-m3u` | 2026-11-18 | `c4a82c249ad7` | merged | ancestor of refs/heads/master | delete-merged |
| `491-artist-case` | 2026-11-18 | `b027ff6ec8e0` | merged | ancestor of refs/heads/master | delete-merged |
| `495-music-quick-dupes` | 2026-11-18 | `38db473b2597` | merged | ancestor of refs/heads/master | delete-merged |
| `497-498-i18n-bidi` | 2026-11-24 | `a187ac802fb7` | merged | ancestor of refs/heads/master | delete-merged |
| `499-wikidata-year` | 2026-11-18 | `5b5a998e812d` | merged | ancestor of refs/heads/master | delete-merged |
| `502-cue-renamed` | 2026-11-18 | `a15bff414b12` | merged | ancestor of refs/heads/master | delete-merged |
| `504-race-launcher-memory` | 2026-11-18 | `7a4704992784` | merged | ancestor of refs/heads/master | delete-merged |
| `507-setup-rework` | 2026-11-19 | `398b521b2203` | merged | ancestor of refs/heads/master | hold |
| `509-hls-lock-order` | 2026-11-19 | `09287f75dab0` | merged | ancestor of refs/heads/master | delete-merged |
| `512-layout-081` | 2026-11-19 | `9b528dce9af5` | merged | ancestor of refs/heads/master | delete-merged |
| `516-karaoke-081` | 2026-11-22 | `2d6d27ecb48c` | merged | ancestor of refs/heads/master | delete-merged |
| `529-videotoolbox-graphics-status` | 2026-12-03 | `495eaab72e78` | open-pr | open PR #1047 | keep |
| `537-nav-placement` | 2026-11-19 | `ab5d73ff89ff` | merged | ancestor of refs/heads/master | delete-merged |
| `551-phone-player-a11y` | 2026-11-23 | `e036e9672b9f` | merged | ancestor of refs/heads/master | delete-merged |
| `570-mac-start-here` | 2026-11-23 | `0ce70bdd7519` | merged | ancestor of refs/heads/master | hold |
| `634-player-nitpicks` | 2026-11-24 | `75ce2f3196da` | merged | ancestor of refs/heads/master | delete-merged |
| `646-library-health` | 2026-11-24 | `9deabd53951a` | merged | ancestor of refs/heads/master | delete-merged |
| `647-backup-folder` | 2026-11-24 | `d4142ecef6d0` | merged | ancestor of refs/heads/master | delete-merged |
| `648-phone-start-over` | 2026-11-24 | `41b6f50ebad5` | merged | ancestor of refs/heads/master | delete-merged |
| `669-timeshift-to-url` | 2026-11-24 | `2dd89f303f83` | merged | ancestor of refs/heads/master | delete-merged |
| `708-topbar-h-lint` | 2026-11-28 | `993ac231e3f1` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `717-compact-start-over` | 2026-11-29 | `3d585cb106f7` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `719-settings-layout` | 2026-11-29 | `b44be3fa4892` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `72-updates-shots` | 2026-11-04 | `53c2b11d431c` | stale | 1 commits not in release | hold |
| `720-layout-ci-shards` | 2026-11-29 | `16719ff4b8b5` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `722-setup-tv-arrows` | 2026-11-28 | `2b1479b466ff` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `736-tv-themes-room` | 2026-11-29 | `328754d938b7` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `737-a11y-suites-ci` | 2026-11-29 | `b5f9045d669b` | open-pr | open PR #844 | keep |
| `80-robust-streaming-shots` | 2026-11-04 | `efb2b59dc906` | stale | 1 commits not in release | delete-stale |
| `83-ui-hunt-shots` | 2026-11-04 | `da1358803bee` | stale | 6 commits not in release | hold |
| `90-web-perf-shots` | 2026-11-04 | `71b8e0c3698f` | stale | 1 commits not in release | hold |
| `906-music-rail` | 2026-11-29 | `d50891f12a26` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `align-085` | 2026-11-24 | `7692b22e487f` | merged | ancestor of refs/heads/master | delete-merged |
| `app-redraw-module-cards` | 2026-11-29 | `d409881c2bc9` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `audit-081-fixes` | 2026-11-22 | `85546909e07c` | merged | ancestor of refs/heads/master | delete-merged |
| `avsync-drift-087` | 2026-11-25 | `65a8a99664e4` | merged | PR #789 merged | delete-merged |
| `avsync-drift-090` | 2026-11-25 | `77301d2a10ff` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `away-from-home-one-way` | 2026-11-28 | `16b32377722d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `away-words-090` | 2026-11-29 | `22652dd23ff8` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `backup-tab-address` | 2026-11-29 | `cff0aacfb078` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `backups-085` | 2026-11-29 | `9a20664f318d` | merged | PR #969 merged | delete-merged |
| `break-pids-090` | 2026-12-03 | `3b0dc63ab718` | merged | PR #1049 merged | delete-merged |
| `broadcast-cloning` | 2026-11-24 | `a43d1f41e56e` | merged | ancestor of refs/heads/master | delete-merged |
| `bughunt-090/backup-schedule` | 2026-11-28 | `502fe4c7a528` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/backups-2` | 2026-11-29 | `c481f3dfca3d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/backups-3` | 2026-11-29 | `d5ab44bdaa86` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/changelog` | 2026-11-29 | `8cc7c1064d82` | stale | 2 commits not in release | delete-stale |
| `bughunt-090/changelog-fragments` | 2026-11-29 | `e35811c8ea71` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/ci-it-runs` | 2026-11-29 | `0aa9f254e512` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/library` | 2026-11-29 | `7670151cd42b` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/live-errors` | 2026-11-28 | `530cabd99dd4` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/live-stop-waits` | 2026-11-29 | `5a39928e870d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/notify-parental` | 2026-11-28 | `f08efaacbfc4` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/recordings` | 2026-11-28 | `c9b45f851dab` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/restore-safety` | 2026-11-28 | `bff59151cb1f` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/scan-stop-note` | 2026-11-28 | `315223ac840f` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/small-fixes` | 2026-11-28 | `97f251a90b84` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/tests-loopback` | 2026-11-29 | `cad36302b0e3` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `bughunt-090/tuner-slot` | 2026-11-28 | `5f36313bac8e` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `catalogue-look-sooner-090` | 2026-12-02 | `3c8c8b584e67` | merged | PR #1033 merged | delete-merged |
| `centre-layout-083` | 2026-11-23 | `9d32efb771f6` | merged | ancestor of refs/heads/master | delete-merged |
| `changelog-fragments-090` | 2026-11-29 | `cdf57fe32512` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `channel-schedules` | 2026-11-16 | `dc88b1b1bab8` | merged | ancestor of refs/heads/master | delete-merged |
| `channels-own-episodes` | 2026-11-16 | `ef7911b7f185` | merged | ancestor of refs/heads/master | delete-merged |
| `ci-cheaper` | 2026-11-29 | `3ab503ca75d6` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `ci-light-085` | 2026-11-29 | `995096c5d0e2` | merged | PR #992 merged | delete-merged |
| `ci-light-push` | 2026-11-29 | `b56f3ce82a9a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `ci-module-branch-085` | 2026-11-29 | `f69b5a6705d3` | stale | 42 commits not in release | delete-stale |
| `ci-record-test-race` | 2026-11-18 | `6dc7aa8f750f` | merged | ancestor of refs/heads/master | delete-merged |
| `ci-speed-083` | 2026-11-23 | `489e08cad5e6` | merged | ancestor of refs/heads/master | delete-merged |
| `ci-web-tests-discover` | 2026-11-29 | `4779ee369c56` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `ci/no-gpu-tonemap` | 2026-11-25 | `0437aaf08fb2` | merged | patches in refs/heads/master | delete-merged |
| `ci/site-after-release` | 2026-11-23 | `f736868cf9f3` | merged | ancestor of refs/heads/master | delete-merged |
| `ci/tag-rules-relay` | 2026-11-23 | `203edd1584ae` | merged | ancestor of refs/heads/master | delete-merged |
| `codec-matrix-087` | 2026-11-29 | `b51283a06d9b` | merged | PR #836 merged | delete-merged |
| `codec-matrix-090` | 2026-11-29 | `6b65c28c72e6` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `connect-steps-doing` | 2026-11-28 | `1e4f60969e68` | stale | 14 commits not in release | delete-stale |
| `connect-steps-doing-090` | 2026-11-25 | `0a5524420716` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `dependabot/docker/node-26-alpine` | 2026-11-14 | `7ed5e94de284` | stale | 1 commits not in release | delete-stale |
| `dependabot/github_actions/actions/setup-go-7.1.0` | 2026-11-23 | `d247f97f9b20` | merged | patches in refs/heads/master | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-05 | `aa9ea018e39c` | open-pr | open PR #1054 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-05 | `d806a0b072dd` | open-pr | open PR #1055 | keep |
| `dependabot/go_modules/github.com/klauspost/compress-1.20.5` | 2026-11-28 | `ca6696d8dd44` | open-pr | open PR #807 | keep |
| `dependabot/go_modules/github.com/libp2p/go-libp2p-kad-dht-0.43.1` | 2026-11-28 | `5a0f50f7d1c3` | open-pr | open PR #804 | keep |
| `dependabot/go_modules/github.com/multiformats/go-multihash-0.3.0` | 2026-11-28 | `c221edea7b56` | open-pr | open PR #802 | keep |
| `dependabot/go_modules/github.com/wittywilla/wittydisc-0.3.3` | 2026-11-21 | `5acbb0778eaa` | stale | 1 commits not in release | delete-stale |
| `dependabot/go_modules/github.com/wittywilla/wittymodule-0.5.6` | 2026-11-28 | `5d925233f915` | open-pr | open PR #805 | keep |
| `dependabot/go_modules/modernc.org/sqlite-1.63.0` | 2026-11-28 | `f255693edc44` | open-pr | open PR #806 | keep |
| `dependabot/npm_and_yarn/web/hls.js-1.7.5` | 2026-12-12 | `4913e9132f54` | open-pr | open PR #1089 | keep |
| `dependabot/npm_and_yarn/web/react-router-dom-7.18.7` | 2026-11-28 | `f71e8137f06b` | open-pr | open PR #803 | keep |
| `dependabot/npm_and_yarn/web/types/react-19.3.3` | 2026-12-05 | `92bdff28e893` | open-pr | open PR #1056 | keep |
| `dependabot/npm_and_yarn/web/vite-8.4.2` | 2026-12-12 | `e48f47e508eb` | open-pr | open PR #1090 | keep |
| `dependabot/npm_and_yarn/web/vitejs/plugin-react-6.3.1` | 2026-12-05 | `fc0153840b9c` | open-pr | open PR #1058 | keep |
| `deps-083-server` | 2026-11-23 | `b5ed27a98729` | merged | ancestor of refs/heads/master | delete-merged |
| `deps/360-080-updates` | 2026-11-16 | `75d33388887b` | merged | ancestor of refs/heads/master | delete-merged |
| `desktop-brand-marks` | 2026-11-16 | `08133833cb35` | merged | ancestor of refs/heads/master | delete-merged |
| `device-waiting-090` | 2026-11-28 | `4988971e34d1` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `disc-remote-shots` | 2026-11-05 | `f02b81e10c22` | stale | 1 commits not in release | hold |
| `docker-changelog-script` | 2026-11-29 | `f7698edb4ab4` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/after-920` | 2026-11-29 | `74ebab654bf7` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/audit-pictures` | 2026-11-29 | `9c18bd05f295` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/audit-pictures-master` | 2026-11-29 | `a19ab3db8f28` | open-pr | open PR #965 | keep |
| `docs-090/audit-pictures-v0.8.5-alpha` | 2026-11-29 | `3158e4c4f3fb` | open-pr | open PR #966 | keep |
| `docs-090/games-karaoke-pictures` | 2026-11-29 | `3c9dc7c63c41` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/modules-api6` | 2026-11-29 | `44fc77d03221` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/pictures` | 2026-11-29 | `7803958e6713` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/pictures-2` | 2026-11-29 | `fbaf1cb20c03` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/server-docs` | 2026-11-29 | `28a138792516` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/server-playing` | 2026-11-29 | `e166d421a2c5` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-site-build-token` | 2026-11-23 | `f7e4d8295c18` | merged | ancestor of refs/heads/master | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `e7ac388adcef` | merged | ancestor of refs/heads/master | delete-merged |
| `docs/080-pictures-2` | 2026-11-16 | `bff55aaac2d7` | merged | ancestor of refs/heads/master | delete-merged |
| `docs/081-pictures` | 2026-11-24 | `18245e9ef106` | merged | ancestor of refs/heads/master | delete-merged |
| `docs/085-no-setup-notice` | 2026-11-24 | `9ddcebc85cee` | merged | ancestor of refs/heads/master | delete-merged |
| `docs/364-080-overhaul` | 2026-11-16 | `a7a0f6ccd5c1` | merged | ancestor of refs/heads/master | delete-merged |
| `docs/3d-bluray-vr-plan` | 2026-12-09 | `a6bc12727383` | open-pr | open PR #1085 | keep |
| `docs/wittyplay-pause-menu` | 2026-12-07 | `3f61081478a7` | merged | PR #1060 merged | delete-merged |
| `docs/wittytv-pictures` | 2026-11-16 | `f6455d498ce4` | merged | ancestor of refs/heads/master | delete-merged |
| `enrol-relay-early-090` | 2026-11-29 | `5bc57cde6f1d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `enrolkey-comment-084` | 2026-11-24 | `e2cfdd341806` | merged | ancestor of refs/heads/master | delete-merged |
| `fix-module-store-cover` | 2026-11-24 | `fcd1a0f879bf` | merged | ancestor of refs/heads/master | delete-merged |
| `fix-reset-test` | 2026-12-08 | `f2ed1217cfe0` | merged | PR #1073 merged | delete-merged |
| `fix/345-title-under-bar` | 2026-11-15 | `46b6f63db95a` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/536-534-restore-setup-polish` | 2026-11-23 | `b43ea9c5bc0a` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/553-wording-status` | 2026-11-23 | `08a1b004a8de` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/cast-crew-cards` | 2026-12-07 | `1ce15ee363f9` | merged | PR #1062 merged | delete-merged |
| `fix/docker-games` | 2026-11-24 | `2094f6ca4c60` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/docker-igpu` | 2026-11-24 | `16910b3448ab` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/graphics-software` | 2026-11-25 | `657a9b99c506` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/graphics-software-090` | 2026-11-25 | `f18037cd63a3` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `fix/helper-stderr-on-hello` | 2026-11-24 | `54cb7f254141` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/phone-karaoke` | 2026-11-16 | `57e32b895bf2` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/playlist-pictures` | 2026-12-07 | `1d1b899938f0` | merged | PR #1061 merged | delete-merged |
| `fix/recent-pointer` | 2026-11-25 | `e9cb1f9a4234` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/recent-pointer-090` | 2026-11-25 | `350f34864b34` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `fix/visualizer-coldstart` | 2026-11-25 | `e69d45d27f34` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/visualizer-coldstart-090` | 2026-11-25 | `5a498081aaa6` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `fix/visualizer-expect-module` | 2026-11-25 | `eb743b4ab4e2` | merged | PR #793 merged | delete-merged |
| `fix/visualizer-mini-full` | 2026-11-25 | `bcc43ea755bb` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/visualizer-mini-full-090` | 2026-11-25 | `6cc12fda7662` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `fix/wittyplay-88-scan-step` | 2026-11-19 | `2f773fa89bad` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/wittyplay-hover-select` | 2026-11-22 | `dac7e2062b9d` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/wittyplay-phone-stream` | 2026-11-23 | `409fdd978b5b` | merged | ancestor of refs/heads/master | delete-merged |
| `fix/wittytv-av-sync` | 2026-12-05 | `0cd0befbd485` | merged | PR #1059 merged | delete-merged |
| `gpu-nas-check` | 2026-12-02 | `3c872fd01ff3` | merged | PR #1044 merged | delete-merged |
| `hardening-085` | 2026-11-29 | `69ed5568c636` | merged | PR #948 merged | delete-merged |
| `hardening-090` | 2026-11-28 | `048da12240e4` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `hdhr-network-tuners` | 2026-11-22 | `3733b9a899bd` | merged | ancestor of refs/heads/master | delete-merged |
| `hero-edges-081` | 2026-11-22 | `c2a384e3b60b` | merged | ancestor of refs/heads/master | delete-merged |
| `i18n-081-final` | 2026-11-19 | `e828fc8c5573` | merged | ancestor of refs/heads/master | delete-merged |
| `i18n-strays-084` | 2026-11-24 | `6ab7f42a98ce` | merged | ancestor of refs/heads/master | delete-merged |
| `intel-cap-probe` | 2026-12-02 | `f875e4fe7933` | merged | PR #1040 merged | delete-merged |
| `invite-target-090` | 2026-11-29 | `12d3ba370be2` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `join-nil-dht-090` | 2026-11-29 | `eb7a28df0a6e` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `join-relay-728-090` | 2026-11-29 | `f295029d1dfe` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `kar090/instant-voice` | 2026-11-29 | `7d7bfe637fcb` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `kar090/legacy` | 2026-11-29 | `b6774f326e0a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `kar090/separate-faster` | 2026-11-29 | `469f2e5d1ebe` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `kept-profile-085` | 2026-11-29 | `2adf3bb10250` | merged | PR #945 merged | delete-merged |
| `kept-profile-other-devices-090` | 2026-11-29 | `489c85c8e0c7` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `lab-gate-728-090` | 2026-11-29 | `2ad2d476584b` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `lab-nightly-master` | 2026-11-29 | `685875f6c4db` | merged | ancestor of refs/heads/master | delete-merged |
| `lab-paths-090` | 2026-11-29 | `980807bb6683` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `lab-prep-evidence-090` | 2026-11-29 | `a4ab4c2d0402` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `live-realign-087` | 2026-11-25 | `b132f2c54914` | merged | PR #795 merged | delete-merged |
| `livetv-086-to-090` | 2026-11-25 | `bac790e27f93` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `livetv-auto-robust` | 2026-11-28 | `38688676e1c2` | merged | PR #809 merged | delete-merged |
| `livetv-av-sync` | 2026-11-24 | `416d8ae20f87` | merged | ancestor of refs/heads/master | delete-merged |
| `livetv-fast-tunein` | 2026-11-25 | `f73be33e5c70` | merged | ancestor of refs/heads/master | delete-merged |
| `livetv-guide-handover` | 2026-11-25 | `001abe4e3a1a` | merged | ancestor of refs/heads/master | delete-merged |
| `livetv-hold-audio` | 2026-11-25 | `ae94d9973f21` | merged | ancestor of refs/heads/master | delete-merged |
| `livetv-open-gop` | 2026-11-25 | `14d9b52b322b` | merged | patches in refs/heads/master | delete-merged |
| `livetv-open-gop-090` | 2026-11-25 | `df9933cd248c` | merged | patches in refs/heads/v0.9.0-alpha | delete-merged |
| `livetv-open-gop-test` | 2026-11-25 | `20e8a794a906` | merged | ancestor of refs/heads/master | delete-merged |
| `livetv-p2p-auto` | 2026-11-28 | `d673f3a540fe` | stale | 23 commits not in release | delete-stale |
| `livetv-p2p-auto-090` | 2026-11-28 | `38c63731c045` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `livetv-plus30` | 2026-11-25 | `08e9926e88f3` | merged | ancestor of refs/heads/master | delete-merged |
| `livetv-stall-guard` | 2026-11-25 | `e4634ea872b5` | merged | ancestor of refs/heads/master | delete-merged |
| `livetv-tunein-090` | 2026-11-25 | `e95422ab1f4e` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `logo-variant-editor` | 2026-12-10 | `9347e74431a5` | open-pr | open PR #1086 | keep |
| `mac-followups-081` | 2026-11-19 | `60d9ae4a3d2b` | merged | ancestor of refs/heads/master | hold |
| `mac-followups-081-ui` | 2026-11-22 | `e19cb0638fa9` | merged | ancestor of refs/heads/master | delete-merged |
| `mac-pkg-relocate-087` | 2026-11-28 | `3e25b67cad08` | merged | PR #812 merged | delete-merged |
| `mac-store-e2e-bsd-sed` | 2026-12-03 | `4d30fa2a6079` | open-pr | open PR #1048 | keep |
| `master` | 2026-12-09 | `8749f10f3e7e` | release |  | keep |
| `modularity-extension-points` | 2026-12-10 | `114fdb9f90e8` | open-pr | open PR #1088 | keep |
| `module-store-090` | 2026-11-24 | `bee71d0edd3d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `nas-playback-085` | 2026-11-24 | `db7aa10fbbb0` | merged | ancestor of refs/heads/master | delete-merged |
| `notifications-084` | 2026-11-24 | `984f6031d1a5` | merged | ancestor of refs/heads/master | delete-merged |
| `offers-090` | 2026-11-29 | `9dafc6086efb` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `oobe-language-time` | 2026-11-16 | `4edfbf4a0e64` | merged | ancestor of refs/heads/master | delete-merged |
| `p2p-082-backup` | 2026-11-23 | `85de5efc7267` | merged | ancestor of refs/heads/master | delete-merged |
| `p2p-082-limits` | 2026-11-23 | `3f980a8dcfb3` | merged | ancestor of refs/heads/master | delete-merged |
| `p2p-082-netsim` | 2026-11-23 | `e770794044fb` | merged | ancestor of refs/heads/master | delete-merged |
| `p2p-082-revoke` | 2026-11-23 | `ed4b21190179` | merged | ancestor of refs/heads/master | delete-merged |
| `p2p-id-log-090` | 2026-11-29 | `0c929a25a3b3` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `p2p-keep-circuits` | 2026-11-24 | `2d4a4a085340` | merged | ancestor of refs/heads/master | delete-merged |
| `p2p-key-restore-090` | 2026-11-29 | `abfb30bb673c` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `p2p-target-check-090` | 2026-11-29 | `0d0d93e28035` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `p2p-tests-loopback-090` | 2026-11-29 | `0daba81b6dc7` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `pair-code-target-090` | 2026-11-29 | `d50dfffa7279` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `pairing-invites-085` | 2026-11-24 | `fd1953b6689d` | merged | patches in refs/heads/master | delete-merged |
| `pairing-joincode-085` | 2026-11-24 | `21f8d74c9623` | merged | ancestor of refs/heads/master | delete-merged |
| `pairing-lab-085` | 2026-11-29 | `d38b80c2430b` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `pairing-targets-085` | 2026-11-29 | `0694494ca4cd` | merged | PR #944 merged | delete-merged |
| `parental-controls` | 2026-11-24 | `850dd9127614` | merged | ancestor of refs/heads/master | delete-merged |
| `perf/tv-suggestions` | 2026-12-08 | `4924fcd750a4` | merged | PR #1068 merged | delete-merged |
| `phone-pair-away` | 2026-11-24 | `69b01cf4cf03` | merged | ancestor of refs/heads/master | delete-merged |
| `post-update-keep-off-090` | 2026-11-30 | `1ea70fb2c240` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `post-update-more-090` | 2026-11-29 | `2b37e60922ab` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `post-update-setup-090` | 2026-11-29 | `6475ce7088b8` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `post-update-tv-focus-090` | 2026-11-29 | `9056b8730cff` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `pr-shots-18` | 2026-11-04 | `b990b83110ff` | stale | 1 commits not in release | hold |
| `pr-shots-402` | 2026-11-17 | `5eca5e54741d` | stale | 1 commits not in release | hold |
| `pr-shots-404` | 2026-11-17 | `5cd95df7fe1e` | stale | 4 commits not in release | hold |
| `pr-shots-419` | 2026-11-18 | `aa3f557a8bec` | stale | 2 commits not in release | hold |
| `pr-shots-423` | 2026-11-17 | `efeb7d8a2adb` | stale | 1 commits not in release | hold |
| `pr-shots-426` | 2026-11-18 | `30ccf4f125e9` | stale | 3 commits not in release | hold |
| `pr-shots-428` | 2026-11-17 | `11c01680614f` | stale | 2 commits not in release | hold |
| `pr-shots-457` | 2026-11-18 | `ced52e88d49d` | stale | 3 commits not in release | hold |
| `pr-shots-463` | 2026-11-18 | `9f9f4a85b819` | stale | 1 commits not in release | hold |
| `pr-shots-465` | 2026-11-18 | `4f8610512fb4` | stale | 1 commits not in release | hold |
| `pr-shots-469` | 2026-11-18 | `c8e62b297e6c` | stale | 4 commits not in release | hold |
| `pr-shots-471` | 2026-11-18 | `deb7e0df25c6` | stale | 1 commits not in release | hold |
| `pr-shots-472` | 2026-11-18 | `aa84c1db04b2` | stale | 1 commits not in release | hold |
| `pr-shots-507` | 2026-11-19 | `ec361391e483` | stale | 1 commits not in release | hold |
| `pr-shots-558` | 2026-11-22 | `054701555538` | stale | 2 commits not in release | hold |
| `pr-shots-609` | 2026-11-23 | `31c3661d90f3` | stale | 1 commits not in release | delete-stale |
| `pr-shots-679` | 2026-11-24 | `d78df5c11f12` | stale | 2 commits not in release | hold |
| `pr-shots-71` | 2026-11-04 | `055fae3092d9` | stale | 1 commits not in release | hold |
| `pr-shots-765` | 2026-11-25 | `91d642fe60e4` | stale | 2 commits not in release | hold |
| `pr-shots-touch-090` | 2026-11-29 | `c50e75296f4f` | stale | 7 commits not in release | hold |
| `pr-shots-w3-oobe-090` | 2026-11-29 | `d3735700e340` | stale | 2 commits not in release | hold |
| `pr-shots-w6-090` | 2026-11-29 | `1085623ab733` | stale | 1 commits not in release | hold |
| `proxy-says-who-085` | 2026-11-29 | `9ffda18c3980` | merged | PR #949 merged | delete-merged |
| `proxy-says-who-090` | 2026-11-29 | `4817feb6803c` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `readability-081` | 2026-11-22 | `5b7f36a16094` | merged | ancestor of refs/heads/master | delete-merged |
| `readme-080` | 2026-11-16 | `98ea1f22ece9` | merged | ancestor of refs/heads/master | delete-merged |
| `refresh-090/rescan-keeps-titles` | 2026-11-29 | `1314d1828108` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `rel-081-train` | 2026-11-18 | `ab71a32aa656` | merged | ancestor of refs/heads/master | delete-merged |
| `relay-first-test-090` | 2026-11-29 | `ffdd4ca5b8a9` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `relay-health-srv` | 2026-11-23 | `73339a0f14b2` | merged | ancestor of refs/heads/master | delete-merged |
| `relay-invite-614` | 2026-11-24 | `48ea2e7cb758` | merged | ancestor of refs/heads/master | delete-merged |
| `relay-robust-090` | 2026-11-29 | `f4f95f961641` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `release-0.9.4-alpha` | 2026-12-08 | `87cbfde7f964` | merged | PR #1072 merged | delete-merged |
| `release-080-combined` | 2026-11-16 | `e194893198a7` | merged | ancestor of refs/heads/master | delete-merged |
| `release-087` | 2026-11-29 | `4df8d43ce81a` | merged | PR #1002 merged | delete-merged |
| `release-088` | 2026-11-29 | `97ef85e641c4` | merged | PR #1026 merged | delete-merged |
| `release-090-final` | 2026-11-29 | `17f439bee89d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `release-090-fixes` | 2026-11-29 | `237414d979fe` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `release-090-names` | 2026-11-29 | `eca8d4ac8fbc` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `release-090-prep` | 2026-11-29 | `b1528ce78ea8` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `release-091` | 2026-11-30 | `13b9d3349c4a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `release-092` | 2026-12-04 | `1eabf84257b7` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `release-092-known` | 2026-12-04 | `6b52937f0855` | merged | PR #1053 merged | delete-merged |
| `release-093` | 2026-12-07 | `60f185ccebb2` | merged | PR #1063 merged | delete-merged |
| `release-prep-080` | 2026-11-16 | `2517f4a8e706` | merged | ancestor of refs/heads/master | delete-merged |
| `remote-access-083` | 2026-11-23 | `997001a2c8ef` | merged | ancestor of refs/heads/master | delete-merged |
| `restore-invite-test-090` | 2026-11-29 | `7169929b1d93` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `restore-keep-live-090` | 2026-11-24 | `140b91664494` | open-pr | open PR #756 | keep |
| `scenes-pause-setting` | 2026-11-24 | `6467756bd418` | merged | ancestor of refs/heads/master | delete-merged |
| `screenshots/tv-77-78-120` | 2026-11-04 | `d9026fac12bd` | stale | 4 commits not in release | delete-stale |
| `search-overhaul` | 2026-11-24 | `40a2a79d27df` | merged | ancestor of refs/heads/master | delete-merged |
| `search-perf-budget` | 2026-11-24 | `82e4370bd7ab` | merged | ancestor of refs/heads/master | delete-merged |
| `search-race-budget` | 2026-11-24 | `8bad2572ae62` | merged | ancestor of refs/heads/master | delete-merged |
| `sec-082-media-cookie` | 2026-11-23 | `fbd5832fa3e8` | merged | ancestor of refs/heads/master | delete-merged |
| `sec-082-parser-fuzz` | 2026-11-23 | `f0bd43b34a92` | merged | ancestor of refs/heads/master | delete-merged |
| `sec084-guidekey` | 2026-11-24 | `0aa7964ba61e` | merged | ancestor of refs/heads/master | delete-merged |
| `settings-parity-083` | 2026-11-24 | `a621255d2e1b` | merged | ancestor of refs/heads/master | delete-merged |
| `settings-shell-086` | 2026-11-25 | `d38b79e6e784` | merged | ancestor of refs/heads/master | delete-merged |
| `settings-shell-090` | 2026-11-25 | `687c4912e351` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `setup-modules-step` | 2026-11-29 | `4b3db22fc224` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `setup-polish-081` | 2026-11-22 | `2a6837e71de3` | merged | ancestor of refs/heads/master | delete-merged |
| `setup-translations-084` | 2026-11-24 | `2996c99b5614` | merged | ancestor of refs/heads/master | delete-merged |
| `shots/150-port-setting` | 2026-11-04 | `7576690d54d8` | stale | 1 commits not in release | hold |
| `shots/161-preview-slate` | 2026-11-04 | `c69dd3607782` | stale | 1 commits not in release | delete-stale |
| `shots/201-brand-colours` | 2026-11-04 | `49b96ac7c521` | stale | 1 commits not in release | delete-stale |
| `shots/67-tv-fullscreen` | 2026-11-04 | `bc63e541108d` | stale | 1 commits not in release | delete-stale |
| `shots/68-guide-focus` | 2026-11-04 | `56217754ee69` | stale | 1 commits not in release | delete-stale |
| `shots/69-photos-map` | 2026-11-04 | `8345b9191b05` | stale | 1 commits not in release | delete-stale |
| `shots/70-remote-access-page` | 2026-11-04 | `0adda08be05c` | stale | 1 commits not in release | delete-stale |
| `shots/79-appearance-nav` | 2026-11-04 | `a424e32447df` | stale | 2 commits not in release | delete-stale |
| `shots/91-plain-http-away` | 2026-11-04 | `5707412b68f8` | stale | 1 commits not in release | delete-stale |
| `shots/95-small-ui` | 2026-11-04 | `209da9ee3392` | stale | 1 commits not in release | delete-stale |
| `smoke-connect-relay` | 2026-11-24 | `7e3c6380b798` | merged | ancestor of refs/heads/master | delete-merged |
| `smoke-ffmpeg` | 2026-11-24 | `206c5dc4402f` | merged | ancestor of refs/heads/master | delete-merged |
| `speed-cap-086` | 2026-11-25 | `1d44527b3c5f` | merged | ancestor of refs/heads/master | delete-merged |
| `speed-cap-090` | 2026-11-25 | `efaca22bfc0e` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `speed-resync-086` | 2026-11-25 | `d6e8039495a9` | merged | ancestor of refs/heads/master | delete-merged |
| `speed-resync-090` | 2026-11-25 | `6fe2555f9d75` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `standalone-cleanup-084` | 2026-11-24 | `6350a0b69770` | merged | ancestor of refs/heads/master | delete-merged |
| `standalone-pages-083` | 2026-11-24 | `e6aaa0c9e2ff` | merged | ancestor of refs/heads/master | delete-merged |
| `sync-master-080` | 2026-11-17 | `a354f5a41457` | merged | ancestor of refs/heads/master | delete-merged |
| `timeshift-live-tv` | 2026-11-24 | `653e76d08a1f` | merged | ancestor of refs/heads/master | delete-merged |
| `timeshift-tests-midnight` | 2026-11-24 | `740992554414` | merged | ancestor of refs/heads/master | delete-merged |
| `touch-090/album-phone` | 2026-11-29 | `2e950aaa4325` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `touch-090/guide-sideways` | 2026-11-29 | `6ba8fefd2584` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `touch-090/music` | 2026-11-29 | `20ae6661cca2` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `touch-090/player-touch` | 2026-11-29 | `6f7f3a12a25d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `touch-090/tap-shows-controls` | 2026-11-29 | `330a909a8aa2` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `touch-090/tv-pages-words` | 2026-11-29 | `696550f9b9d6` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `touch-090/wittytv` | 2026-11-29 | `9765a119885b` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `tunein-sync-090` | 2026-12-02 | `90338483bfa6` | merged | PR #1045 merged | delete-merged |
| `tv-album-081` | 2026-11-22 | `024f015f2ab4` | merged | ancestor of refs/heads/master | delete-merged |
| `tv-banner-3s` | 2026-11-22 | `99face9d0bc8` | merged | ancestor of refs/heads/master | delete-merged |
| `tv-card-081` | 2026-11-22 | `ae9d19b7f711` | merged | ancestor of refs/heads/master | delete-merged |
| `tv-code-words-090` | 2026-11-28 | `2b62d4c8ed70` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `tv-guide-081` | 2026-11-22 | `77de2feba55b` | merged | ancestor of refs/heads/master | delete-merged |
| `tv-mode-shots` | 2026-11-05 | `7e7b628f0671` | stale | 1 commits not in release | delete-stale |
| `tv-settings-082-data-folder` | 2026-11-22 | `d09de47e9590` | stale | 2 commits not in release | delete-stale |
| `tv-tablet-087` | 2026-11-25 | `7ed016f832c6` | stale | 5 commits not in release | delete-stale |
| `tv-tablet-090` | 2026-11-28 | `dd76cb7df7ca` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.0-alpha` | 2026-11-17 | `0c3536d77378` | merged | ancestor of refs/heads/master (same name as a tag) | delete-merged |
| `v0.8.1-alpha` | 2026-11-23 | `5e47159acad6` | merged | ancestor of refs/heads/master (same name as a tag) | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `92c7bbe1b48e` | merged | ancestor of refs/heads/master (same name as a tag) | delete-merged |
| `v0.8.3-alpha` | 2026-11-24 | `26ef4488be63` | merged | ancestor of refs/heads/master (same name as a tag) | delete-merged |
| `v0.8.4-alpha` | 2026-11-24 | `20777835f06b` | merged | ancestor of refs/heads/master (same name as a tag) | delete-merged |
| `v0.8.5-alpha` | 2026-11-29 | `3d64bf830dc8` | open-pr-base | open PR #[1027, 966] (same name as a tag) | keep |
| `v0.9.0-alpha` | 2026-12-09 | `c4081cd508be` | release |  (same name as a tag) | keep |
| `vaapi-bitmap-subs` | 2026-12-02 | `d629df5df37d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `vaapi-decode-caps` | 2026-12-02 | `adae475e3271` | merged | PR #1042 merged | delete-merged |
| `w1/085-module-base` | 2026-11-29 | `27fe9252928e` | merged | PR #999 merged | delete-merged |
| `w1/api6-only` | 2026-11-29 | `139bfa897249` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w1/no-route-aliases` | 2026-11-29 | `8d08da2324bf` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w1/own-heading` | 2026-11-29 | `e4207b8911e7` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w2-702-old-settings` | 2026-11-29 | `e975ae9fec53` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w2-703-web-fallbacks` | 2026-11-29 | `6636453d9745` | stale | 2 commits not in release | delete-stale |
| `w2-704-platform-data-dir` | 2026-11-28 | `c06d94b59ace` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w2-705-app-contract` | 2026-11-29 | `997b14d5ede9` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w2-706-route-aliases` | 2026-11-28 | `c49fb8ed23b8` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w2-707-db-baseline` | 2026-11-29 | `d091a5423a4b` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w2-709-installer-data-check` | 2026-11-29 | `03953bce1752` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w2-721-absolute-data` | 2026-11-28 | `b3869b0e5938` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w2-account-numbers` | 2026-11-29 | `69f95a7792f1` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w2-libtranscode-wait` | 2026-11-29 | `a89ad85300fc` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w2-sweep-pre080` | 2026-11-29 | `937dda0f282a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w5-demo-channels-718` | 2026-11-28 | `42db5b70bdc9` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w5-forward-809` | 2026-11-28 | `065321dcf38d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w5-live-hdr-781` | 2026-11-28 | `a29cf69dbdee` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w5-nas-rig-716` | 2026-11-29 | `258f2c819204` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w5-plain-errors-868` | 2026-11-28 | `0f9acd209e45` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w5-rate-buffer-715` | 2026-11-28 | `c0edd93daf67` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w5-skip-wait` | 2026-11-29 | `e684ac984331` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w6-audit-fixes` | 2026-11-29 | `0feae705c76a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `web-ui-polish` | 2026-11-16 | `54b79abcb22f` | merged | ancestor of refs/heads/master | delete-merged |
| `websocket-vuln-084` | 2026-11-23 | `42904a511f5c` | stale | 1 commits not in release | delete-stale |
| `windows-linux-pass` | 2026-11-16 | `72e2a96485b3` | merged | ancestor of refs/heads/master | delete-merged |
| `wittyconnect-join` | 2026-11-16 | `28007c78a6c6` | merged | ancestor of refs/heads/master | delete-merged |
| `wittytv-channel-create` | 2026-12-08 | `d1a08a4830ce` | merged | PR #1065 merged | delete-merged |
| `wittytv-channel-logo` | 2026-12-08 | `ae962d72ae35` | merged | PR #1067 merged | delete-merged |
| `wittytv-find-credits` | 2026-12-08 | `589fbf205c41` | open-pr-base | open PR #[1071] | keep |
| `wittytv-full-screen` | 2026-12-08 | `fb1ae0f04f65` | merged | PR #1064 merged | delete-merged |
| `wittytv-generated-logos` | 2026-12-10 | `b8091d65b03f` | open-pr | open PR #1087 | keep |
| `wittytv-logo-always` | 2026-12-09 | `5b107a9007e2` | open-pr | open PR #1075 | keep |
| `wittytv-mini-player` | 2026-12-08 | `0588185244f9` | merged | PR #1066 merged | delete-merged |
| `wittytv-mobile` | 2026-12-09 | `23d548a5e74b` | open-pr | open PR #1074 | keep |
| `wittytv-squeeze-credits` | 2026-12-08 | `6b17162ef7c4` | open-pr | open PR #1071 | keep |
| `wittytv-up-next` | 2026-12-08 | `5cc2387939e7` | merged | PR #1069 merged | delete-merged |
| `wtv-phone-086` | 2026-11-25 | `1ac08bd5b03a` | merged | PR #773 merged | delete-merged |
| `wtv-phone-090` | 2026-11-25 | `ba1755e3ef96` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |

</details>

<details><summary><b>WittyMediaServer.com</b>: 37 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `docs-090/site-090` | 2026-11-29 | `affa154f89bf` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/site-games` | 2026-11-29 | `317b5f026182` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/site-improve` | 2026-11-29 | `7a670e7b300a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/site-karaoke` | 2026-11-29 | `2784b01d6472` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/site-merge-main` | 2026-11-29 | `eec8aacd1c11` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/site-shots` | 2026-11-29 | `5646db0dec6a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/site-store-words` | 2026-11-29 | `ba3a3c5c930e` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `cf0aca911966` | open-pr | open PR #32 | keep |
| `home-ampchor-button` | 2026-12-10 | `e442f0c6b8e5` | merged | PR #59 merged | delete-merged |
| `home-ampchor-shade` | 2026-12-10 | `072b48b155c0` | merged | PR #60 merged | delete-merged |
| `live` | 2026-12-15 | `f3ff1a0f5c34` | recent-unmerged | 102 commits not in release | keep |
| `mac-start-here-readme` | 2026-11-23 | `5341526ded78` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `main` | 2026-12-15 | `7ca7c204218e` | release |  | keep |
| `news-ampchor` | 2026-12-10 | `99931da57de5` | merged | PR #58 merged | delete-merged |
| `news-ampchor-dates` | 2026-12-14 | `28f257c606dd` | merged | PR #63 merged | delete-merged |
| `news-ampchor-expose` | 2026-12-14 | `7a36d342ea9b` | merged | PR #62 merged | delete-merged |
| `news-ampchor-nothing-new` | 2026-12-14 | `40970a1d47c3` | merged | PR #64 merged | delete-merged |
| `publish-080` | 2026-11-15 | `de52ebf18b8f` | merged | ancestor of refs/heads/main | delete-merged |
| `site/080-redesign` | 2026-11-15 | `240a767d6a36` | merged | ancestor of refs/heads/main | delete-merged |
| `site/album-art` | 2026-11-15 | `678bc10479f3` | merged | ancestor of refs/heads/main | delete-merged |
| `site/brand-steady` | 2026-11-16 | `c6bf7fa6ee61` | merged | ancestor of refs/heads/main | delete-merged |
| `site/design-pass` | 2026-11-16 | `f4d97bf728ba` | merged | ancestor of refs/heads/main | delete-merged |
| `site/dvd-bar` | 2026-11-16 | `57a2c4e5ef6e` | merged | ancestor of refs/heads/main | delete-merged |
| `site/faq-ai-tools` | 2026-11-16 | `5f4483f54e71` | merged | ancestor of refs/heads/main | delete-merged |
| `site/karaoke` | 2026-11-16 | `f387c7c80872` | merged | ancestor of refs/heads/main | delete-merged |
| `site/karaoke-placement` | 2026-11-16 | `9436beb5befd` | merged | ancestor of refs/heads/main | delete-merged |
| `site/logo-cache` | 2026-11-16 | `cc3cdb30b787` | merged | ancestor of refs/heads/main | delete-merged |
| `site/nav-steady` | 2026-11-16 | `ca60c03352f5` | merged | ancestor of refs/heads/main | delete-merged |
| `site/shelf-fix` | 2026-11-16 | `c61593631983` | merged | ancestor of refs/heads/main | delete-merged |
| `site/tv-sideload` | 2026-11-16 | `c3464b63b651` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `cac2f5a462e3` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `cac2f5a462e3` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `ac96d0ddfc55` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `ac96d0ddfc55` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `ac96d0ddfc55` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `ac96d0ddfc55` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `6ccfb1b9b1fc` | release |  | keep |

</details>

<details><summary><b>WittyModule</b>: 23 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `7d0a994e217d` | open-pr | open PR #31 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `ee413c8a0c87` | open-pr | open PR #32 | keep |
| `deps-083` | 2026-11-23 | `2ec8bb3f870e` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/readme` | 2026-11-29 | `ed951da8b676` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `eab7e4d3f370` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `a0739664b8e2` | open-pr | open PR #20 | keep |
| `mac-start-here-readme` | 2026-11-23 | `1786dc3ee8fc` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `9b06c7224e75` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `87c443039ec4` | merged | ancestor of refs/heads/main | delete-merged |
| `modularity-extension-points` | 2026-12-10 | `c5ff4ee0b15c` | open-pr | open PR #36 | keep |
| `revert-api6-until-modules` | 2026-11-28 | `ef4c36cd08d6` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `sec/plain-text-fuzz` | 2026-11-23 | `28caaed5d153` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `deec1cc7430f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `deec1cc7430f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `6aceb123a9a2` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `2b9abb50bef9` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `2b9abb50bef9` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `2b9abb50bef9` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `eda647321095` | release |  | keep |
| `w1/api6` | 2026-11-28 | `52e12aeef65a` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w1/api6-again` | 2026-11-28 | `eb21b8d6377d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w1/own-heading` | 2026-11-29 | `df252deba1b2` | open-pr | open PR #28 | keep |
| `windows-pass` | 2026-11-15 | `da0bc4d09f9a` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyModuleCatalog</b>: 16 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `docs-090/readme` | 2026-11-29 | `738a599f8d62` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `0fd43d865ce1` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `b14407bfcbb6` | open-pr | open PR #11 | keep |
| `mac-start-here-readme` | 2026-11-23 | `3b924c377b04` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `main` | 2026-12-09 | `a4edd72b6333` | release |  | keep |
| `site-build-on-release` | 2026-11-23 | `ed348ac2f84e` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `f788ef63fca4` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `f788ef63fca4` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `061aad50bdbf` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `d871f31d6e27` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `d871f31d6e27` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `d871f31d6e27` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `137e3dbc4462` | release |  | keep |
| `w1/check-api-6` | 2026-11-28 | `0bfa32bd2a4c` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `w1/main-tool-060` | 2026-11-29 | `fb43a36d6bd4` | merged | ancestor of refs/heads/main | delete-merged |
| `w1/tool-060` | 2026-11-29 | `3b4642e10a60` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |

</details>

<details><summary><b>WittyPDF</b>: 23 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-24 | `025da8e04d00` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `e6da910728c4` | open-pr | open PR #29 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `333e5aee8553` | open-pr | open PR #30 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `730157c43abf` | open-pr | open PR #36 | keep |
| `dependabot/npm_and_yarn/wittywilla/wittyink-4d2c7fc` | 2026-12-07 | `45a933aa09a4` | open-pr | open PR #31 | keep |
| `deps-083` | 2026-11-23 | `24bcd775f245` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `b83876dc13e8` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `37a3457a5333` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `2cb469a0163d` | open-pr | open PR #19 | keep |
| `fix/pdfjs-6.5` | 2026-11-24 | `6101922d2e6b` | merged | ancestor of refs/heads/main | delete-merged |
| `m10/panel-keys` | 2026-11-29 | `8b4ab52492d0` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `d05be3e481c8` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `40fac69920ee` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `eff9c2090a74` | merged | ancestor of refs/heads/main | delete-merged |
| `sec/pdf-no-eval` | 2026-11-23 | `bfea6ba98e1a` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `18d4c7ee3c3f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `18d4c7ee3c3f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `a95f30584eec` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `46e45624a95f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `46e45624a95f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-24 | `025da8e04d00` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `45bfa8e8f2fc` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `acf126c2a226` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyPhotos</b>: 25 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-24 | `d5cda8908c2e` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `d570406e59de` | open-pr | open PR #37 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `f7cd242d9e9f` | open-pr | open PR #36 | keep |
| `dependabot/go_modules/github.com/wittywilla/wittymodule-0.5.5` | 2026-11-23 | `8f1c55e7930b` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/go_modules/modernc.org/sqlite-1.64.0` | 2026-12-07 | `852c60bad91c` | open-pr | open PR #35 | keep |
| `dependabot/npm_and_yarn/react-router-dom-7.18.6` | 2026-11-23 | `59c712aa519b` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/npm_and_yarn/react-router-dom-7.18.7` | 2026-11-30 | `68fa5534f8f7` | open-pr | open PR #33 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `5127a491076b` | open-pr | open PR #42 | keep |
| `deps-083` | 2026-11-23 | `2226a1231d72` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `5779989d5c89` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `99c9bfe364d4` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `6d14a696a4cb` | open-pr | open PR #17 | keep |
| `m10/photos-viewer` | 2026-11-29 | `992648704117` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `060ee62f9329` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `0c1ca1e70f50` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `bd500912dbe3` | merged | ancestor of refs/heads/main | delete-merged |
| `ui-audit-085` | 2026-11-24 | `0033737adba5` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `ff38fd97d901` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `ff38fd97d901` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `13d360b8c25b` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `5b01bd4b7bbb` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `aeb23891df11` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-24 | `d5cda8908c2e` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `2487f8cbc0fc` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `9f7c67f8b5df` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyPlay</b>: 85 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-25 | `f60abd19819a` | merged | contained in tag v0.7.24 | delete-merged |
| `470-studio-phone-rows` | 2026-11-23 | `9d493603adb2` | merged | ancestor of refs/heads/main | delete-merged |
| `59-all-games-views` | 2026-11-16 | `0dd2f33594bb` | merged | ancestor of refs/heads/main | delete-merged |
| `61-photo-cutout` | 2026-11-18 | `444562d4dcd4` | merged | ancestor of refs/heads/main | delete-merged |
| `63-wii-pointer` | 2026-11-18 | `8b70c7f78e17` | merged | ancestor of refs/heads/main | delete-merged |
| `66-controller-screen` | 2026-11-18 | `efdda514e796` | merged | ancestor of refs/heads/main | delete-merged |
| `68-gpu-games-speed` | 2026-11-18 | `36da1be12a3e` | merged | ancestor of refs/heads/main | delete-merged |
| `70-relay-unwatched-windows` | 2026-11-18 | `73ef0fc3df8f` | merged | ancestor of refs/heads/main | delete-merged |
| `72-vulkan` | 2026-11-18 | `6d18326c068f` | merged | ancestor of refs/heads/main | delete-merged |
| `74-gpu-nv12` | 2026-11-18 | `39ec79d2b879` | merged | ancestor of refs/heads/main | delete-merged |
| `75-wittyplay-package` | 2026-11-18 | `666808df2323` | merged | ancestor of refs/heads/main | delete-merged |
| `76-core-fixes` | 2026-11-18 | `ee2a47d16eaa` | merged | ancestor of refs/heads/main | delete-merged |
| `78-performance-profiles` | 2026-11-18 | `86d713f8153e` | merged | ancestor of refs/heads/main | delete-merged |
| `81-tv-levels` | 2026-11-18 | `8305d3fd2fa7` | merged | ancestor of refs/heads/main | delete-merged |
| `84-vulkan-cores` | 2026-11-18 | `98ff1049828d` | merged | ancestor of refs/heads/main | delete-merged |
| `85-wittyplay-pictures-versions` | 2026-11-18 | `c96be8b36082` | merged | ancestor of refs/heads/main | delete-merged |
| `94-first-open` | 2026-11-23 | `b674ffb85efc` | merged | ancestor of refs/heads/main | delete-merged |
| `align-085` | 2026-11-24 | `b3c18404737d` | merged | ancestor of refs/heads/main | delete-merged |
| `controllers-nav-086` | 2026-11-25 | `a1b100e065ca` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `1f1a91e43194` | open-pr | open PR #183 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `4c5c9342ecd7` | open-pr | open PR #182 | keep |
| `dependabot/go_modules/github.com/bodgit/sevenzip-1.6.5` | 2026-11-30 | `a68c33b6d27a` | open-pr | open PR #175 | keep |
| `dependabot/go_modules/github.com/moby/moby/client-0.6.3` | 2026-11-30 | `b903e634ce55` | open-pr | open PR #180 | keep |
| `dependabot/go_modules/github.com/pion/ice/v4-4.4.9` | 2026-11-16 | `6a5b62de1c2c` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/go_modules/github.com/pion/webrtc/v4-4.2.29` | 2026-11-30 | `3172b6dd3afe` | open-pr | open PR #177 | keep |
| `dependabot/go_modules/github.com/ulikunitz/xz-0.5.17` | 2026-11-30 | `e8ea69f0aca0` | open-pr | open PR #174 | keep |
| `dependabot/go_modules/golang.org/x/sys-0.50.0` | 2026-11-14 | `369a6508332d` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/go_modules/modernc.org/sqlite-1.63.0` | 2026-11-30 | `81311785c942` | open-pr | open PR #179 | keep |
| `dependabot/npm_and_yarn/react-router-dom-7.18.7` | 2026-11-30 | `ef53f3276b2b` | open-pr | open PR #178 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `8a1a7ae343ac` | open-pr | open PR #189 | keep |
| `deps-083` | 2026-11-23 | `377fe1520a30` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/picture` | 2026-11-29 | `f5ad9ae1af7c` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `12c543f52447` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `ff5e4b2a9b28` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-24 | `b0679b8fd935` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/553-games-waiting` | 2026-11-23 | `f768b3e31701` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/88-scan-progress` | 2026-11-19 | `d8197c0b439c` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/console-library` | 2026-11-25 | `810bc2daeded` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/deps-vuln` | 2026-11-24 | `a27dbf5dfffb` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/desktop-scale` | 2026-11-22 | `581588255a1c` | merged | patches in refs/heads/main | delete-merged |
| `fix/docker-stream` | 2026-11-24 | `91fc838bd4eb` | merged | patches in refs/heads/main | delete-merged |
| `fix/games-tv-button` | 2026-11-24 | `83165ccb3155` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/gpic-choice-contrast` | 2026-11-19 | `d72bfb088112` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/hello-after-binary` | 2026-11-23 | `620926048159` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/igpu-docker` | 2026-11-24 | `e56043a93d78` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/libdragon-needs-vulkan` | 2026-11-24 | `3665fbf98691` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/n64-homebrew-and-phone-panel` | 2026-11-24 | `46587d7b1edf` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/pause-menu-saves` | 2026-12-07 | `f88060e11e83` | open-pr | open PR #181 | keep |
| `fix/pointer-chooses` | 2026-11-25 | `4cceecfd7afa` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/pointer-picker-menu` | 2026-11-22 | `425eede28c0c` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/probe-gpu-exit` | 2026-11-24 | `035e1a9b01a3` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/setup-games-step` | 2026-11-22 | `2ef50a52102f` | merged | ancestor of refs/heads/main | delete-merged |
| `fix/stream-origin` | 2026-11-24 | `913fbb061078` | merged | ancestor of refs/heads/main | delete-merged |
| `kyoto-label` | 2026-11-23 | `1f80fa6c733b` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `b6b5c3332010` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `2a4dc4f1250d` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `eb82e995a287` | merged | ancestor of refs/heads/main | delete-merged |
| `modrev/wplay-090` | 2026-11-28 | `0a5ef16fb666` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/all` | 2026-11-29 | `c6b3b945b8d2` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/diag-host` | 2026-11-29 | `db7649a179d9` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/emu-encoder-auto` | 2026-11-29 | `ec4f5053f461` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/esc-goes-back` | 2026-11-29 | `b7cb5af9e6ed` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/file-editor-controls` | 2026-11-29 | `c4d2b1448fcf` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/hw-auto` | 2026-11-29 | `f56100f7758e` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/nfo-title-rescan` | 2026-11-29 | `07662025c310` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/old-gamepad-map` | 2026-11-29 | `7bcc11c1039a` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/play-words` | 2026-11-29 | `a96053d799c4` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/psp-homebrew-id` | 2026-11-29 | `46afc2038072` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/readme-windows` | 2026-11-29 | `7b9f0f4ce854` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/touch-44` | 2026-11-29 | `dd10493a1604` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/win-label` | 2026-11-29 | `fbd5a27158ef` | merged | ancestor of refs/heads/main | delete-merged |
| `refresh-090/ws-small` | 2026-11-29 | `724e4cdb416f` | merged | ancestor of refs/heads/main | delete-merged |
| `sec/input-fuzz` | 2026-11-23 | `c5cd57eedc42` | merged | ancestor of refs/heads/main | delete-merged |
| `settings-shell-086` | 2026-11-25 | `db35994c8695` | merged | ancestor of refs/heads/main | delete-merged |
| `ui-audit-085` | 2026-11-24 | `b735d8ce8ab6` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `815f8516618b` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-22 | `06b7cfc0a017` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `b51d9f9d4c17` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `6d48077a2177` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-24 | `3012cf41bd07` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-24 | `06c4cd1c9a4a` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `e43b58dd47ed` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `145e1d32225f` | merged | ancestor of refs/heads/main | delete-merged |
| `windows-pass` | 2026-11-15 | `4fcf4e275a63` | merged | ancestor of refs/heads/main | delete-merged |
| `wittyplay-mobile` | 2026-12-15 | `2bc50b6db9d2` | open-pr | open PR #185 | keep |

</details>

<details><summary><b>WittyReader</b>: 25 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `36-mac-dmg-uninstaller-fits` | 2026-12-03 | `9bfa22bb80cc` | open-pr | open PR #48 | keep |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `800b56578855` | open-pr | open PR #49 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `4ea54bcc8b76` | open-pr | open PR #50 | keep |
| `dependabot/npm_and_yarn/types/react-19.3.3` | 2026-11-30 | `1a56caea5250` | open-pr | open PR #46 | keep |
| `dependabot/npm_and_yarn/vite-8.3.8` | 2026-11-23 | `f7a52c4d14ed` | merged | patches in refs/heads/v0.9.0-alpha | delete-merged |
| `dependabot/npm_and_yarn/vitejs/plugin-react-6.3.0` | 2026-11-23 | `ba786fb01853` | stale | 1 commits not in release | delete-stale |
| `dependabot/npm_and_yarn/wittywilla/wittycomics-6f5e919` | 2026-12-07 | `d429fb43cb16` | open-pr | open PR #54 | keep |
| `dependabot/npm_and_yarn/wittywilla/wittyebook-2dd5003` | 2026-11-16 | `20b6e2cfdc9d` | merged | patches in refs/heads/v0.9.0-alpha | delete-merged |
| `dependabot/npm_and_yarn/wittywilla/wittyebook-30e2bc6` | 2026-12-07 | `8015b3001fac` | open-pr | open PR #51 | keep |
| `dependabot/npm_and_yarn/wittywilla/wittyink-4d2c7fc` | 2026-12-07 | `62a193486d28` | open-pr | open PR #52 | keep |
| `dependabot/npm_and_yarn/wittywilla/wittypdf-6e71f71` | 2026-12-07 | `c985c6f71f38` | open-pr | open PR #53 | keep |
| `deps-083` | 2026-11-23 | `51a8cb9f25b2` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `docs-090/docs` | 2026-11-29 | `3a9586bdfcca` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `fix/mac-origins` | 2026-11-24 | `10bbf69ed817` | open-pr | open PR #42 | keep |
| `mac-start-here-readme` | 2026-11-23 | `d55cb2ba0ef3` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `main` | 2026-12-09 | `51885d6a8355` | release |  | keep |
| `release-ready` | 2026-11-16 | `155e233d8a9a` | merged | ancestor of refs/heads/main | delete-merged |
| `site-build-on-release` | 2026-11-23 | `d44ac068d7a0` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `a963c7bef011` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `a963c7bef011` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `669f3be36581` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `b157e75f266c` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `b157e75f266c` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `b157e75f266c` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `71a3f6db92dd` | release |  | keep |

</details>

<details><summary><b>WittyRelay</b>: 21 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `1-release-on-tags` | 2026-11-18 | `5b2429d90da4` | merged | PR #2 merged | delete-merged |
| `3-web-ui` | 2026-11-23 | `f57ed7c03ea5` | merged | PR #5 merged | delete-merged |
| `admin-words-090` | 2026-11-29 | `be6e9e40879d` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `align-085` | 2026-11-24 | `c2213613cd12` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `2bf70e959451` | open-pr | open PR #26 | keep |
| `dependabot/go_modules/golang.org/x/crypto-0.61.0` | 2026-12-14 | `d42bd66267bf` | open-pr | open PR #30 | keep |
| `deps-083` | 2026-11-23 | `bf747df34539` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/relay-docs` | 2026-11-29 | `fbb974f2ec77` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `76cd199b816f` | merged | PR #4 merged | delete-merged |
| `main` | 2026-12-09 | `1906f471b6da` | release |  | keep |
| `p2p-harden-082` | 2026-11-23 | `4d8e8c3265e0` | merged | PR #6 merged | delete-merged |
| `relay-live-health` | 2026-11-23 | `714e9e59504b` | merged | PR #9 merged | delete-merged |
| `relay-ws-085` | 2026-11-24 | `013551446426` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `release-tags` | 2026-11-23 | `1516acc32830` | merged | ancestor of refs/heads/main | delete-merged |
| `retry-after-030` | 2026-11-28 | `782436639b56` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `sec/relay-limits` | 2026-11-23 | `aaea0fb92fd5` | merged | PR #3 merged | delete-merged |
| `standalone-pages` | 2026-11-23 | `935e838db8ae` | merged | ancestor of refs/heads/main | delete-merged |
| `tests-loopback-090` | 2026-11-29 | `3b0850f365aa` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `1389d8dbaa35` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-24 | `9efbaaf273c2` | merged | ancestor of refs/heads/v0.9.0-alpha | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `8b561bd56f68` | release |  | keep |

</details>

<details><summary><b>WittyRigs</b>: 25 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-24 | `e6399234d0ff` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-go-7.1.0` | 2026-11-23 | `fc87bd54bdbc` | open-pr | open PR #17 | keep |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `f6a4abd6a327` | open-pr | open PR #31 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `d2d8fee5f7ca` | open-pr | open PR #30 | keep |
| `dependabot/go_modules/github.com/wittywilla/wittycouch-0.5.0` | 2026-12-07 | `ea489efa1bfe` | open-pr | open PR #32 | keep |
| `dependabot/go_modules/modernc.org/sqlite-1.64.0` | 2026-12-07 | `294c4ae57326` | open-pr | open PR #33 | keep |
| `dependabot/npm_and_yarn/react-router-dom-7.18.7` | 2026-11-30 | `e1489eb45b87` | open-pr | open PR #27 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `52fd6fbeecad` | open-pr | open PR #38 | keep |
| `deps-083` | 2026-11-23 | `d22883e6bfb0` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `cfba86fdea34` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `693103d2b566` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `ac499eea870c` | open-pr | open PR #13 | keep |
| `mac-start-here-readme` | 2026-11-23 | `456d48e485d0` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `445186485dcc` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `7ea017218238` | merged | ancestor of refs/heads/main | delete-merged |
| `modrev/rigs-090` | 2026-11-29 | `34f8c837025f` | merged | ancestor of refs/heads/main | delete-merged |
| `ui-audit-085` | 2026-11-24 | `a4a050097439` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `27177b83b735` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `27177b83b735` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `c116b07880ee` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `33503ec26539` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `33503ec26539` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-24 | `e6399234d0ff` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `ee2df8e599f9` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `545d35d1e32e` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyStats</b>: 20 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `0f9a2ebbe0f1` | merged | ancestor of refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `c25aa73b66f8` | open-pr | open PR #23 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `7d7d9c85b382` | open-pr | open PR #24 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `d15e3e34b3d9` | open-pr | open PR #29 | keep |
| `deps-083` | 2026-11-23 | `ca1eab972c88` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `e5fab22b6fea` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures-2` | 2026-11-16 | `f09365d678be` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `5e99ea127d1a` | open-pr | open PR #12 | keep |
| `fix/553-stats-collecting` | 2026-11-23 | `2b2edf4e60ba` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `bd4908173664` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `bf0797d213aa` | release |  | keep |
| `modrev/stats-090` | 2026-11-29 | `e7a05ba46234` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `5b11125db5ef` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `5b11125db5ef` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `8543be3a0811` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `0f9a2ebbe0f1` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `0f9a2ebbe0f1` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `0f9a2ebbe0f1` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `c2fe3fd025d8` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-28 | `d1ad4db8c102` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyTuner</b>: 32 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `64228854436e` | merged | ancestor of refs/heads/main | delete-merged |
| `12-web-api-paths` | 2026-11-16 | `2f303dc18c80` | merged | ancestor of refs/heads/main | delete-merged |
| `14-setup-step-paths-guard` | 2026-11-18 | `c630bc930cb7` | merged | ancestor of refs/heads/main | delete-merged |
| `16-probe-timeout-message` | 2026-11-18 | `e308941e3da2` | merged | ancestor of refs/heads/main | delete-merged |
| `18-iptv-live-tv` | 2026-11-18 | `6f763a1e0498` | merged | ancestor of refs/heads/main | delete-merged |
| `26-demo-without-drawtext` | 2026-12-03 | `3c9696e861ee` | open-pr | open PR #46 | keep |
| `dependabot/github_actions/actions/setup-go-7.1.0` | 2026-11-23 | `895003282e00` | merged | patches in refs/heads/main | delete-merged |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `d727d5c129c1` | open-pr | open PR #48 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `f8d6c0183eca` | open-pr | open PR #47 | keep |
| `dependabot/go_modules/modernc.org/sqlite-1.64.0` | 2026-12-07 | `34c9c2c4ef36` | open-pr | open PR #49 | keep |
| `dependabot/npm_and_yarn/esbuild-0.28.2` | 2026-11-30 | `25c2869eec3c` | open-pr | open PR #45 | keep |
| `dependabot/npm_and_yarn/react-router-dom-7.18.7` | 2026-11-30 | `43126b962b2b` | open-pr | open PR #43 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `c9d1ef07bc0d` | open-pr | open PR #54 | keep |
| `deps-083` | 2026-11-23 | `3e37819e7a48` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `380fdb4c67f7` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures` | 2026-11-16 | `77fb61900556` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `f53ef7649b0d` | open-pr | open PR #31 | keep |
| `hdhr-network-tuners` | 2026-11-22 | `c4ec85ea8ffa` | merged | ancestor of refs/heads/main | delete-merged |
| `mac-start-here-readme` | 2026-11-23 | `cb3b4ef5417e` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `956ec723fb7e` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `e6db9f295c94` | merged | ancestor of refs/heads/main | delete-merged |
| `modrev/tuner-090` | 2026-11-29 | `69cb07218f89` | merged | ancestor of refs/heads/main | delete-merged |
| `readability-081` | 2026-11-19 | `5d1d3aba89da` | merged | ancestor of refs/heads/main | delete-merged |
| `sec/parser-fuzz` | 2026-11-23 | `06f7b8c6515f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `f3074d144cee` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-22 | `84e8c7eeaf69` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `ed5a61d9ad2f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `64228854436e` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `64228854436e` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `64228854436e` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `a85639322a38` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-29 | `61ea582f18f3` | merged | ancestor of refs/heads/main | delete-merged |

</details>

<details><summary><b>WittyVisualizer</b>: 21 branches</summary>

| Branch | Last commit | SHA | Category | Why | Action |
|---|---|---|---|---|---|
| `0.8` | 2026-11-23 | `b99a10de9509` | merged | ancestor of refs/heads/main | delete-merged |
| `24-metal-quad` | 2026-12-03 | `23acb56a1a46` | open-pr | open PR #25 | keep |
| `dependabot/github_actions/actions/setup-node-7.2.0` | 2026-12-07 | `c2c3d14d8430` | open-pr | open PR #27 | keep |
| `dependabot/github_actions/softprops/action-gh-release-3.0.5` | 2026-12-07 | `63433e0dc6a7` | open-pr | open PR #26 | keep |
| `dependabot/npm_and_yarn/vite-8.4.2` | 2026-12-14 | `03681dec3600` | open-pr | open PR #32 | keep |
| `deps-083` | 2026-11-23 | `1e7dce69f2b1` | merged | ancestor of refs/heads/main | delete-merged |
| `docs-090/readme` | 2026-11-29 | `6a1a9541e7d2` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/080-pictures-2` | 2026-11-16 | `cb8e5047392a` | merged | ancestor of refs/heads/main | delete-merged |
| `docs/081-pictures` | 2026-11-23 | `8cad651d4f90` | open-pr | open PR #14 | keep |
| `mac-start-here-readme` | 2026-11-23 | `f43aa39269f8` | merged | ancestor of refs/heads/main | delete-merged |
| `main` | 2026-12-09 | `7bff259d41a5` | release |  | keep |
| `mod082-pass` | 2026-11-23 | `c81793c08f8b` | merged | ancestor of refs/heads/main | delete-merged |
| `modrev/visualizer-090` | 2026-11-29 | `ccdb7d4a093f` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.0-alpha` | 2026-11-16 | `0ba8df36472e` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.1-alpha` | 2026-11-16 | `0ba8df36472e` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.2-alpha` | 2026-11-23 | `d83322cdbea9` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.3-alpha` | 2026-11-23 | `b99a10de9509` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.4-alpha` | 2026-11-23 | `b99a10de9509` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.8.5-alpha` | 2026-11-23 | `b99a10de9509` | merged | ancestor of refs/heads/main | delete-merged |
| `v0.9.0-alpha` | 2026-11-29 | `6b6ae40f2321` | release |  | keep |
| `w1/made-for-0.9` | 2026-11-28 | `01ed12bbe5ec` | merged | ancestor of refs/heads/main | delete-merged |

</details>


## Deleted branches (2026-12-15)

Each line is `branch` @ last SHA. Restore with the command in the Backups section.

<details><summary><b>WittyBluray</b>: 19 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `cbb705d2c9cdc7cbafb97b1a2043d056fd1abb58` | ancestor of refs/heads/main |
| `api6-player` | `d1e2843bca1fcbaffff281dd3088c1974f9b4c74` | ancestor of refs/heads/v0.9.0-alpha |
| `dependabot/go_modules/github.com/wittywilla/wittymodule-0.5.5` | `da5e6706f53364ff092769df2d7dd323ce460623` | stale (unmerged, older than 7 days) |
| `deps-083` | `fce01842286e12f789d38a6d217f11543e81c4e4` | ancestor of refs/heads/main |
| `docs-090/readme` | `0536e1a94496b5566692d3b09e3b248126a1d92f` | ancestor of refs/heads/main |
| `docs/080-pictures` | `b8f0d38ee242dced664f078f7e12e45c1b6ee205` | ancestor of refs/heads/main |
| `fix/engine-no-network` | `867ff72d560d00de97ad5feeb99a625f2f884654` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `88ee0fb2994dc6f324de08e93cb19bc551ba8fa0` | ancestor of refs/heads/main |
| `mod082-pass` | `d4d9df87f0fd4a1bd3f7d151e99b7fc54ff62e9e` | ancestor of refs/heads/main |
| `player-api5` | `1e5eb42161bf6952fe670a1882683add9753ccee` | ancestor of refs/heads/main |
| `sec/bdj-confine` | `e92238da248ccaca889efa51e197370ae0bd50cd` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `0a1861e3a5ef1ee34547dbee2ba144fd3af8b895` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `0a1861e3a5ef1ee34547dbee2ba144fd3af8b895` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `8bc9b25c5f2a116643785fafa12c0ca15e4f9e7d` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `cbb705d2c9cdc7cbafb97b1a2043d056fd1abb58` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `cbb705d2c9cdc7cbafb97b1a2043d056fd1abb58` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `cbb705d2c9cdc7cbafb97b1a2043d056fd1abb58` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `eb6f4c976ae833ee3e87b07ce6300d5faa19b768` | ancestor of refs/heads/main |
| `windows-pass` | `d6be74243a1707f108d538fe42a69a829df1d13e` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyCD</b>: 15 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `903986c1e84ae641bd850acad51111892636d89e` | ancestor of refs/heads/main |
| `12-encoded-sheet-files` | `a780521b7e1c46ba373b6df0ffed6a4b5fba72b9` | ancestor of refs/heads/main |
| `deps-083` | `b5dbf264f7c1fa91007d1dee09007c7f80401bcc` | ancestor of refs/heads/main |
| `docs-090/readme` | `24ff46f4ff6b0e5b2070f2a040311072eb25b6bb` | ancestor of refs/heads/main |
| `docs/080-pictures` | `d45f7c7046e3757ea34495478d7a250d707e613b` | ancestor of refs/heads/main |
| `m10/cd-deck` | `ad177bb771b850c20d5a69ee2647b156331baa71` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `dac88dd7999e4f7b82115e668775d07350740147` | ancestor of refs/heads/main |
| `mod082-pass` | `de07a7e3388aff23ce7bc5d1c90c41135c0cfad6` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `ff9bd2aeffc0df7f1931074c46150ffb52faa316` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `e7ca50d461023741e687d629919541a1e8fd5867` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `872c52cd11361b5ade4737a972dc53e1bd21491c` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `903986c1e84ae641bd850acad51111892636d89e` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `903986c1e84ae641bd850acad51111892636d89e` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `903986c1e84ae641bd850acad51111892636d89e` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `fc6534c26f1eeacd2fbe4ddae59c3130a85b42bd` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyComics</b>: 15 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `d1cb50868400a05518f4fac33ff4ce2db911ceba` | ancestor of refs/heads/main |
| `dependabot/github_actions/actions/setup-go-7.1.0` | `ebf7dadc78104d3fdacdd21c639de20787d65552` | patches in refs/heads/main |
| `deps-083` | `5ee28e39c0c9e6971a8bbb71a16ca2a42d2553d3` | ancestor of refs/heads/main |
| `docs-090/readme` | `c9134f0c9d31fcf5c02acd297f007e275c780ea0` | ancestor of refs/heads/main |
| `docs/080-pictures` | `eab3baf83b9ce1d240118c99c67e422d26c24475` | ancestor of refs/heads/main |
| `m10/comics-keys` | `cd148f2086b153883bfc7ac23468b411263750b4` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `24d4b73d87eb8bbf976a3a69152647626e3b4ade` | ancestor of refs/heads/main |
| `mod082-pass` | `01467bbe3352f3a459f524978148ae20f748d6fd` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `766b246060669dd21a973b8444514b6f267d587f` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `766b246060669dd21a973b8444514b6f267d587f` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `fe0b4d7620642737bbb13b622ed443610d02f99c` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `d1cb50868400a05518f4fac33ff4ce2db911ceba` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `d1cb50868400a05518f4fac33ff4ce2db911ceba` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `d1cb50868400a05518f4fac33ff4ce2db911ceba` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `91802f62298443858845c2e0149d4245569e62d0` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyCouch</b>: 16 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `e1b23168f427cf52961f5a7f4d6261f91599d8a7` | ancestor of refs/heads/main |
| `dependabot/go_modules/github.com/pion/ice/v4-4.4.9` | `1f99878f2b6055650558d5112ee2bbe81dad1eb2` | patches in refs/heads/main |
| `dependabot/npm_and_yarn/esbuild-0.28.2` | `95e0c77aa86649204b182b6f99c01858dda22e36` | patches in refs/heads/main |
| `deps-083` | `f2b46d24f5e00e08ae5556df0f9747a221344bb8` | ancestor of refs/heads/main |
| `docs-090/readme` | `a1094389e86b14ba2d6bd0f543341b014b1adc41` | ancestor of refs/heads/main |
| `docs/080-pictures` | `bb65ed2e1ea4a9b57e520c2bcf3af80c44a23d9f` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `34b396a88986dc04b5d43a5274d0d5fe95f698ba` | ancestor of refs/heads/main |
| `mod082-pass` | `dbc3198ad278b6a39f422743e914b7581f32ee08` | ancestor of refs/heads/main |
| `modrev/couch-090` | `bd2d1a73d90c11b263cfb87717a9f4f938544cab` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `eab7639832847d76d97a82bc6708e18aaaea2cc2` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `eab7639832847d76d97a82bc6708e18aaaea2cc2` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `8b89bb31369c21c673893be46008b9778db65a73` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `e1b23168f427cf52961f5a7f4d6261f91599d8a7` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `e1b23168f427cf52961f5a7f4d6261f91599d8a7` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `e1b23168f427cf52961f5a7f4d6261f91599d8a7` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `af1510a177345111d574fddea63d43b810bfd5e4` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyCouchHost</b>: 16 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `c3c6336542503ae780ae6662474b04cb0899332d` | ancestor of refs/heads/main |
| `dependabot/github_actions/actions/setup-go-7.1.0` | `7c8b39e00bad5e07a07575b5885fe119723c2969` | patches in refs/heads/main |
| `dependabot/github_actions/softprops/action-gh-release-3.0.4` | `7e0e708ec47a0c7a95cfd32cccb34900ff7597f1` | patches in refs/heads/main |
| `deps-083` | `a9462b17be551dadf2e5ff3bf25a29031393452b` | ancestor of refs/heads/main |
| `docs-090/readme` | `4a0494994bda162a5f8002bb6e2755b05bbaf24a` | ancestor of refs/heads/main |
| `docs/080-pictures` | `adc89022ae6786f9d428ae689058836b48ba287b` | ancestor of refs/heads/main |
| `fix-tag-cmake-version` | `3cfb38f384f7d63533fb86c88328b6878e232828` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `8e7f9dce5cf5101d75e5a7c251509e32dc9b28bf` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `147fcefd677fc7d2151d32cb4cb29fc6165746c3` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `147fcefd677fc7d2151d32cb4cb29fc6165746c3` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `ad412b4c6a520c4c742c0941a7b1d1c8a0a97449` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `c3c6336542503ae780ae6662474b04cb0899332d` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `c3c6336542503ae780ae6662474b04cb0899332d` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `c3c6336542503ae780ae6662474b04cb0899332d` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `79981485a98a7bbda504d625ff0113b94b1df8f7` | ancestor of refs/heads/main |
| `w1/release-tool-060` | `28bca35c1b6b8f989c4ede1eaf27558a70c42210` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyDVD</b>: 18 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `d63bfb2c27acec0c2604baec22c14e59176e3bfc` | ancestor of refs/heads/main |
| `api6-player` | `5bd8b5e7180881a4fe7a11ab672f60b9ec1908a1` | ancestor of refs/heads/v0.9.0-alpha |
| `dependabot/github_actions/actions/setup-go-7.1.0` | `f1da6f41c0420209e4a33a37f4747315af92a9ed` | patches in refs/heads/main |
| `deps-083` | `564d212f85f0f96e9ef50c88fc2ca52def1bc170` | ancestor of refs/heads/main |
| `docs-090/readme` | `9f29e9141c9137b999b442150ce47f9ec57bcb18` | ancestor of refs/heads/main |
| `docs/080-pictures` | `ea580049cba57da77b80f246168fc6630746956c` | ancestor of refs/heads/main |
| `fix/engine-no-network` | `28063670699b0db149d981514753fea1b3bf661b` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `6fd30bf5a7dd66a63515a42d0075c781ef4a2268` | ancestor of refs/heads/main |
| `mod082-pass` | `742d90475bea073b7561f71e6fc5e5d51cdd2d15` | ancestor of refs/heads/main |
| `player-api5` | `947f8d60eaa372bc6c42d41e2148ecf4acd09a54` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `d21dfc3f94a7b4063adee9adedc79b9db98fe724` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `d21dfc3f94a7b4063adee9adedc79b9db98fe724` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `1d621e5d721f77981e0b175d116a4ec9bcbae07d` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `d63bfb2c27acec0c2604baec22c14e59176e3bfc` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `d63bfb2c27acec0c2604baec22c14e59176e3bfc` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `d63bfb2c27acec0c2604baec22c14e59176e3bfc` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `419c4a835b26d77b1b61d537296402b846fe8be0` | ancestor of refs/heads/main |
| `windows-pass` | `0bf2fa99650d9dbe35bab57e45c99b5363019856` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyDisc</b>: 17 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `c66d8b2ff6109f6575c30d1b55a26ff9f6fa86b4` | ancestor of refs/heads/main |
| `14-stall-watchdog-seeks` | `d9703eef67a55b31609c78959f983c5a0aff7b51` | ancestor of refs/heads/main |
| `dependabot/npm_and_yarn/react-router-dom-7.18.6` | `71aa42c44fe5dc7f72bebbb9cbd402ecf0366086` | stale (unmerged, older than 7 days) |
| `deps-083` | `76d9955cb8726c23e1557ee01ab98f6d1af5ba7d` | ancestor of refs/heads/main |
| `docs-090/readme` | `9394f34a8687ec98ee05c10ca5fa97abc8b9bf54` | ancestor of refs/heads/main |
| `docs/080-pictures` | `9bff31d588e2f01916233936d904ae45c4d8124e` | ancestor of refs/heads/main |
| `m10/revamp-090` | `057949c445eca68ac8259d5452509df2d4897fa1` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `ade4949428e09a737ab6c4cf5f9e96f4e3db6531` | ancestor of refs/heads/main |
| `menu-bar-layout` | `24bd9a89d83c8ba0c780acaf18abd19befee000b` | ancestor of refs/heads/main |
| `mod082-pass` | `ce992397f70f315a81b1b53a866d1d8a03a8f9c4` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `3033e26ab3c414ce1788d999db0d68394d472646` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `d827108702bdb89ebe6979082ff4b1c55b255561` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `90f0b6f19b29b26e062615467efb119412b6234a` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `c66d8b2ff6109f6575c30d1b55a26ff9f6fa86b4` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `c66d8b2ff6109f6575c30d1b55a26ff9f6fa86b4` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `c66d8b2ff6109f6575c30d1b55a26ff9f6fa86b4` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `26a13a1d651734d4ab2fa5c3f33115028e2cfce6` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyEbook</b>: 15 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `92f0a1061dccd4ac646403f32e2439dc5cb2ade4` | ancestor of refs/heads/main |
| `deps-083` | `bdfd1532c993c96a05a10af4782946c726cfaec5` | ancestor of refs/heads/main |
| `docs-090/readme` | `df1d80e4235ab252ec41d57a72ff1ebbf8e91e76` | ancestor of refs/heads/main |
| `docs/080-pictures` | `7cbb0a4b56d236dc18905c43ec1366888d1e75a4` | ancestor of refs/heads/main |
| `m10/focus-ring` | `ead406b61bef764eba34263dc982744f04b258ab` | ancestor of refs/heads/main |
| `m10/panel-keys` | `44f79f0788b3bcb724746c8b53ee13b8f7a514bb` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `589e4c430f3bfbf4a92fa1d3cb2ec049b78682e9` | ancestor of refs/heads/main |
| `mod082-pass` | `6400af2ebadbe2c73efd5057b738fa913d035571` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `7a67931e4c7119dae3f536482ec1669577b7f0f7` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `7a67931e4c7119dae3f536482ec1669577b7f0f7` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `48d819df6ca950a37092f0b6d6800ca7eaa7f688` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `92f0a1061dccd4ac646403f32e2439dc5cb2ade4` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `92f0a1061dccd4ac646403f32e2439dc5cb2ade4` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `92f0a1061dccd4ac646403f32e2439dc5cb2ade4` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `261f04a225f74757a43de6d20dfcd40d69ab27cb` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyInk</b>: 15 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `0e57e993884043329242fea1aea649d7bf06e70b` | ancestor of refs/heads/main |
| `deps-083` | `2de06013f4e1adc0bc54bcde2f5fe8b4ef58f625` | ancestor of refs/heads/main |
| `docs-090/readme` | `2c68f4919f7ed16b313a0cc2fc5d521844b8242c` | ancestor of refs/heads/main |
| `docs/080-pictures` | `be5404f165eac46be396eb224da4475dd5c80fd6` | ancestor of refs/heads/main |
| `m10/focus-rings` | `c19749c8111964c88221acac995790b5f9906378` | ancestor of refs/heads/main |
| `m10/no-old-labels` | `cf9c8a00a4afe063f17beeb1f40c3eaa958462ec` | ancestor of refs/heads/main |
| `m10/panel-focus` | `474f42df8a597f05ad1c858c7e6f5d46c495305c` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `5ad81122bf6a09bef95686ae82a3db1bf1ea089b` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `d4aba80ce805a65067627503c01cd2e71866da6f` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `d4aba80ce805a65067627503c01cd2e71866da6f` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `b175c6dc34db4c7644526fe398ce3b7083335e7a` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `b175c6dc34db4c7644526fe398ce3b7083335e7a` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `0e57e993884043329242fea1aea649d7bf06e70b` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `0e57e993884043329242fea1aea649d7bf06e70b` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `d8a495db0bf41ab6a5b0ae897ab7133f6aef0963` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyIntegratedFileBrowser</b>: 18 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `10c7190c630252a48c617d5b559223b6966cfed1` | ancestor of refs/heads/main |
| `dependabot/go_modules/github.com/wittywilla/wittymodule-0.5.5` | `a4391eb47cc416e7c319a95d16123ac98515d208` | stale (unmerged, older than 7 days) |
| `dependabot/go_modules/golang.org/x/sys-0.50.0` | `381dce4d50f7701b0223df70953c440e179dbf02` | patches in refs/heads/main |
| `deps-083` | `65a8b62a2c0b255296a3337684a0a44580b80fd0` | ancestor of refs/heads/main |
| `docs-090/readme` | `3efcc97ea355190f0f2ec1ffa141e9a4fb52ac04` | ancestor of refs/heads/main |
| `docs/080-pictures-2` | `ee617357e2edf85d902bce735d4ac6237f4a0bd5` | ancestor of refs/heads/main |
| `m10/ifb-085-path` | `dcd4a0bc5254b85b32a697b0cf492c76821dfe2c` | PR #49 merged |
| `mac-start-here-readme` | `f004ee1f17b934957f6f2a00c93dbd831112a70a` | ancestor of refs/heads/main |
| `mod082-pass` | `dfeeca03664a7857405dbf7dbcb5c717c31d3ca1` | ancestor of refs/heads/main |
| `modrev/ifb-090` | `27c1f6d7f0f80edec057c89fba1cbc6e9b4d6c5a` | ancestor of refs/heads/main |
| `screenshots` | `53be9f54335cfd46924b3bb28a477b5810540710` | stale (unmerged, older than 7 days) |
| `v0.8.0-alpha` | `5bdafe2ca22655247c4ed2de7c0de9bf7a70050f` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `5bdafe2ca22655247c4ed2de7c0de9bf7a70050f` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `bc9e606854226eed39add85659184984b14d14d5` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `10c7190c630252a48c617d5b559223b6966cfed1` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `10c7190c630252a48c617d5b559223b6966cfed1` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `275335f1c44d9b255d73b67da6a1db10130eec67` | contained in tag v0.4.4 |
| `w1/made-for-0.9` | `3092c765a892c34a9e592bac6d394757d0238a68` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyMediaClient</b>: 126 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `085-check-connection` | `1835083c0280caa904e1d9b4e49899245e1d915d` | ancestor of refs/heads/main |
| `131-132-atv-timeshift-hints` | `41a65160cc8fb9dc61c0330acc8735bdb2898f61` | ancestor of refs/heads/main |
| `498-bidi-clients` | `48ca4856f00e85cacd15eed59ed7786d86829511` | ancestor of refs/heads/main |
| `554-client-a11y` | `d284ad3997ff64de2ec11c735beb1d794ebe2dd5` | ancestor of refs/heads/main |
| `60-merge-main-into-081` | `bed2284052a70e628678dd4d858531e243016bf0` | ancestor of refs/heads/main |
| `60-ui-parity` | `b73b39a277f15e14870bc54ccb3aa1f85436a992` | ancestor of refs/heads/main |
| `63-tv-levels` | `70c358badd69f03db5c00ea16a1e6bb794a59cd1` | ancestor of refs/heads/main |
| `645-search-voice` | `2b5f14fcbd00b4588a3bfeb0f4687d71fc0730c4` | ancestor of refs/heads/main |
| `648-timeshift` | `16d69b35522ff9d7a9501dc13512cc3fd4f3365a` | ancestor of refs/heads/main |
| `65-relay-limits` | `8f2398ec5bbc483207fa599be2acf576a5f44a24` | ancestor of refs/heads/main |
| `688-no-live-skip-forward` | `5c49482818377538983f5db1e62267072ede362a` | ancestor of refs/heads/main |
| `78-native-player-menus` | `5c8d2a5dfceac316a7952fd5ac372e007019c72f` | ancestor of refs/heads/main |
| `align-085` | `01a591c9592a929e87877f004885066780e88030` | ancestor of refs/heads/main |
| `android-070-contract` | `877db596408125728ba43bebe2552f80a884a41e` | ancestor of refs/heads/v0.9.0-alpha |
| `android-070-livetv` | `6cf4407351393f4871faaa74ed7f16cfb226c8bf` | ancestor of refs/heads/v0.9.0-alpha |
| `android-070-phone-player` | `3d9ccb2e08f94af7de1fd0341185e3167adef9c5` | ancestor of refs/heads/v0.9.0-alpha |
| `android-070-postupdate` | `99afe14bf2dfffdf7141d83d47a8d6eab3d8cb35` | ancestor of refs/heads/v0.9.0-alpha |
| `android-cutout-landscape` | `81b744101c2301d5d44b93124b6227ca1bef69a0` | ancestor of refs/heads/v0.9.0-alpha |
| `android-no-module-pad-maps` | `4b79bbda9b81f2b170262df4e9b130222f374600` | ancestor of refs/heads/v0.9.0-alpha |
| `android-polish-screenshots` | `216fe56961effdd1c744c6b962797dd1a8e49129` | stale (unmerged, older than 7 days) |
| `android-tap-controls` | `50798bb40f234f2cd0d12a38e8d7971c4f65035d` | ancestor of refs/heads/v0.9.0-alpha |
| `android-web-look-screenshots` | `3c2be9db7d9e2a49773de507bceeadc9876a3ad9` | stale (unmerged, older than 7 days) |
| `apple-listening-screenshots` | `eede4307000c1275d67cc0810ac1ec5bbd688c9a` | stale (unmerged, older than 7 days) |
| `apple-mobile-look-screenshots` | `dc377ea100c9b2bfd81d9d4f7ca4cdf99291d507` | stale (unmerged, older than 7 days) |
| `apple070-contract` | `8f1a6f331971ac3807f4782c10a111e45032b05e` | ancestor of refs/heads/v0.9.0-alpha |
| `apple070-enter-code` | `8dab7a0eb5dfcf121a3929b6e3ac81b628c080bb` | ancestor of refs/heads/v0.9.0-alpha |
| `apple070-fix183` | `1332182772ad482e61fef05c504d6c5b163b4312` | ancestor of refs/heads/v0.9.0-alpha |
| `apple070-live-auto` | `bd3be35da31b1bc4e9e456f926a31787e9ec80bc` | ancestor of refs/heads/v0.9.0-alpha |
| `apple070-mac-steps` | `f6392c267e8f4aa93c9847eca0e73937a0b2f75b` | ancestor of refs/heads/v0.9.0-alpha |
| `apple070-mobile-native` | `70a92ea63434d8e917c2ac9eaba7a537a000d160` | ancestor of refs/heads/v0.9.0-alpha |
| `apple070-no-module-pads` | `97e1bee8821c11ee419f0c0ada46a75148c82602` | ancestor of refs/heads/v0.9.0-alpha |
| `apple070-post-update` | `7f7f1e5dc29b8351666d7837e3618327fb26f591` | ancestor of refs/heads/v0.9.0-alpha |
| `apple070-read-fixes` | `88bc0a5c229875733be031e1f23efb3abf94e587` | ancestor of refs/heads/v0.9.0-alpha |
| `apple070-saved-data` | `fc89dd8622052e456ae10b624ca75466e16d5c3f` | ancestor of refs/heads/v0.9.0-alpha |
| `apple070-taps` | `b23c0ced333d22a58d257a265ed1de46ed669eca` | ancestor of refs/heads/v0.9.0-alpha |
| `av-speed-090` | `5a9746c22a676618acd0914d585563259d2f9d37` | ancestor of refs/heads/v0.9.0-alpha |
| `away-from-home-apps` | `88a31b8556b21bb8da86dbb2af3340f06f2f7eef` | ancestor of refs/heads/v0.9.0-alpha |
| `centre-layout-083` | `6e4b764b3500b8d260544022192f0ce8ce156062` | ancestor of refs/heads/main |
| `changelog-fragments-090` | `5da1d702e73c5f2a934e17d2c825513c4d24e433` | ancestor of refs/heads/v0.9.0-alpha |
| `ci-go-retry` | `651f83b241ab083b30cb85ab8daeff80af2639f0` | ancestor of refs/heads/main |
| `ci-light-prs` | `4972801f00d0fb8df834396257819144fd3d2d0a` | ancestor of refs/heads/v0.9.0-alpha |
| `ci/site-after-release` | `d879c5932e99a39da05a00eeacd9cc28de10f27d` | ancestor of refs/heads/main |
| `ci/snap-container-timeout` | `8b1a243c2920d73434146ea3d776de258d3d069c` | ancestor of refs/heads/main |
| `clients-connect-082` | `53967bde80f3d9c979246148b8d6482b6be81d53` | ancestor of refs/heads/main |
| `clients-issues-082` | `e222456dec24f40afa8648cca54467d8d322bc26` | ancestor of refs/heads/main |
| `connecting-screen` | `7b717411a135a199959775330dd642e75787f462` | ancestor of refs/heads/main |
| `connecting-screen-090` | `ab09aa340a64772d162772902e6ea8441f7d789e` | ancestor of refs/heads/v0.9.0-alpha |
| `desk070-185-joinrun` | `bf72ac85821f58484d9f180764544557f28229a0` | ancestor of refs/heads/v0.9.0-alpha |
| `desk070-186-contract` | `03d53a531d4b66fe5bb76f485100b0a52e544c6e` | ancestor of refs/heads/v0.9.0-alpha |
| `desk070-190-strings` | `062fffae62cbb27f007146627ce4054f5149053e` | ancestor of refs/heads/v0.9.0-alpha |
| `desk070-bugs` | `52ada03962b9ce02f75601af0a9dde35089cf61a` | ancestor of refs/heads/v0.9.0-alpha |
| `desk070-postupdate` | `671b8fec839229e63ab641edc75c5d27d629c315` | ancestor of refs/heads/v0.9.0-alpha |
| `desktop-connect-screenshots` | `4265d351ca261ad1f1a2128e95519e8104a4470f` | stale (unmerged, older than 7 days) |
| `desktop-connect-spec-screenshots` | `a8133e9f7af3e74997aa3479658158b68f690075` | stale (unmerged, older than 7 days) |
| `desktop-design2-p2p` | `4bbc1dc0c184845d2749c71164456a300bf9985c` | ancestor of refs/heads/main |
| `desktop-from-away` | `8d1704465e3bde70065d4d9dc934cb5efa27eb31` | ancestor of refs/heads/main |
| `desktop-joinrun-070` | `16f549e325d63c95b1c2ee922d9cf0da754a6813` | stale (unmerged, older than 7 days) |
| `desktop-tests-082` | `0ebad60de93413c18388166f5b3e3c834d7703f0` | ancestor of refs/heads/main |
| `desktop-tv-start-082` | `7b4aff2c09d0572cc0f3515a1a400d37cfc6c09a` | ancestor of refs/heads/main |
| `docs-090/docs` | `ee4eac934ed23ee33083e3307c94511aadc6bbe0` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/games-notes` | `1dc0fde89d25acb71564cf65e0dd474286384e99` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/pictures-demo-only` | `3762f9e1a4e85a9eca512d8f701c1450e7cf673e` | ancestor of refs/heads/v0.9.0-alpha |
| `docs/080-pictures` | `b267e5dbc7330e8f19627dd00d5d05abda63c82d` | ancestor of refs/heads/main |
| `docs/081-pictures` | `2f110e9b97dc4032ce1d703b1729e348a9555bb4` | ancestor of refs/heads/main |
| `dsk2-224-help-text` | `29d0c37c2e43a0d417b80c2bf2c8b31e2d3e327c` | stale (unmerged, older than 7 days) |
| `dsk2-228-tv-menu-pad` | `a1c6434e51f64544256b8fc6c85235bd1911ab71` | ancestor of refs/heads/v0.9.0-alpha |
| `dsk2-230-lost-retry` | `8531df078bb9f10ea98a80b384b42dc66aef0e7c` | ancestor of refs/heads/v0.9.0-alpha |
| `dsk2-237-away-words` | `e713f9651e6d8251688aec45f9538aba803fe71c` | ancestor of refs/heads/v0.9.0-alpha |
| `dsk2-249-code-wait` | `b025f064f921eea31cfeee5693ff5b158150aad4` | ancestor of refs/heads/v0.9.0-alpha |
| `dsk2-qr-gap` | `d327699050d42ac933422919651d4580b31b2537` | ancestor of refs/heads/v0.9.0-alpha |
| `fix/android-stable-signing` | `02e0e1d1996fea0671f0ff1a2e120ecff3208a32` | ancestor of refs/heads/main |
| `fix/visualizer-remote` | `8272d8b9dd186fcf71c43da436a176295ac4ff98` | ancestor of refs/heads/main |
| `fix/visualizer-remote-090` | `40261e0ed3b7f95527fa227ccc874146681c31fa` | ancestor of refs/heads/v0.9.0-alpha |
| `live-realign-065` | `3bd87004586561f722d03992bd14ff75e6ccf665` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `afad22b2412e2ea85a40bde535776b51dbd54380` | ancestor of refs/heads/main |
| `nas-playback-085` | `a0600237b78436e7c5e60312c8d3c5a9581b8a74` | ancestor of refs/heads/main |
| `notifications-084` | `01dad36950f5b1364833cdc4e5095a2cd2806697` | ancestor of refs/heads/main |
| `p2p-harden-082` | `9fe2594d879ed76991af61703ad496d1c45198a7` | ancestor of refs/heads/main |
| `parental-controls` | `111308b605e9533e8299c2d6e5d7c2e6a01e8fef` | ancestor of refs/heads/main |
| `phone-pair-away` | `34c954129e75ca27586773617b8fb68202d8d28b` | ancestor of refs/heads/main |
| `plus30-tv` | `02e6a1a91668d72bd6f81b004e97cbf3ade09494` | ancestor of refs/heads/main |
| `plus30-tv-090` | `9237bfd61ee336daab9d06c341ee9eb2dce8c07b` | ancestor of refs/heads/v0.9.0-alpha |
| `relay-invite-614` | `0ece23a3ae90b9f4f050b279e65ac039eee18bde` | ancestor of refs/heads/main |
| `release-051` | `9ce2966b5a813df6f240d8acab5ac208601b6faf` | ancestor of refs/heads/main |
| `release-065` | `fecef6f3a5f4b9ba24b8470fc6e8a5a9250ebe7c` | ancestor of refs/heads/main |
| `remote-access-083` | `b12bde5ab84de22652fef29c7caa96d8f894a2fe` | ancestor of refs/heads/main |
| `sec/mac-checks` | `9dd5987bb2d22d387e2a113bb2f38aac0ddf11d2` | ancestor of refs/heads/main |
| `settings-parity-083` | `bdecb3d80c5e5c1f5f7deb11f07cb009451b70d4` | ancestor of refs/heads/main |
| `smoke-away-cgroup` | `6b06625427a2efb451168fd7a88289169f5940ec` | ancestor of refs/heads/main |
| `smoke-connecting-flake` | `f8f93322be97e242c69c7b6340371e04767da587` | ancestor of refs/heads/v0.9.0-alpha |
| `smoke-connecting-proof` | `6c2883312e414007544c20d3ffe43af9c7b90739` | ancestor of refs/heads/v0.9.0-alpha |
| `smoke-e2e` | `37c114ae51287b82e7e541e2ff6f6d315df8f726` | ancestor of refs/heads/main |
| `smoke-phone-guide` | `1b46823647383e84ac9120cccbe91dec62d03e2d` | ancestor of refs/heads/v0.9.0-alpha |
| `smoke-readme-rerun` | `8f23c1a78f7319cc2beca62c0583f2475cfa4cf7` | ancestor of refs/heads/v0.9.0-alpha |
| `smoke-rotation-retry` | `d3358b97897360491abdaeb87f28da878c32489a` | ancestor of refs/heads/main |
| `speed-cap-086` | `c9935041cf5bd3d7e6dc12549901c99b69572d0e` | ancestor of refs/heads/main |
| `speed-cap-090` | `f2bfff75f8b39e5ad59b2ec741a3283a3954e506` | ancestor of refs/heads/v0.9.0-alpha |
| `speed-resync-086` | `699a1b71a1d05ff3704be20879bdb838feb8f983` | ancestor of refs/heads/main |
| `speed-resync-090` | `95322bd7ecfd24e06145176eb09a3865ae2390f9` | ancestor of refs/heads/v0.9.0-alpha |
| `standalone-pages-083` | `de3ddd12bb8675565d26106d36637b3640cc955b` | ancestor of refs/heads/main |
| `sync-connect-steps-090` | `f5f51e9b6428f9bba5e48be080a0dec869edec2f` | ancestor of refs/heads/v0.9.0-alpha |
| `themes-sync-082` | `615ba2d22f68335dd4053417756cbb7a8a7e7cf4` | ancestor of refs/heads/main |
| `tv-album-081` | `94deb47440805d57c2d62c842d044756e0a76587` | ancestor of refs/heads/main |
| `tv-banner-3s` | `41b2083581838a625d10d92e85a4a385588f0734` | ancestor of refs/heads/main |
| `tv-card-081` | `7e8a83407f7eee3df9c2038c5ebd8ef8e7dc5b4f` | stale (unmerged, older than 7 days) |
| `tv-card-title-size` | `3284bc8d131e93ea528a2dfc753bfad667d2ab7c` | ancestor of refs/heads/main |
| `tv-fullscreen-handover` | `273cb10b42ab961cd0af88a67dccbae61e1b2e33` | ancestor of refs/heads/main |
| `tv-join-hint-090` | `40df5888ca30f7b524434e79ab0096f51a69f696` | ancestor of refs/heads/v0.9.0-alpha |
| `tv-picker-pairing-081` | `de867178be467982f1afe6056305ff1bf56ca351` | ancestor of refs/heads/main |
| `tv-polish-082` | `57f435ba7a0cc651fc7716934ad9ec0f1a8ee0fc` | ancestor of refs/heads/main |
| `tv-quality-menu-081` | `9c291a6f69cc018efbdfcbfc6920665f3ec6e5fa` | ancestor of refs/heads/main |
| `tv-settings-082` | `1423598f4ec4dc27baab6ba4a067d59510a38cb5` | stale (unmerged, older than 7 days) |
| `tv-small-fixes-081` | `f90f84def8db429bb376ee7e5681c3a2bedff456` | ancestor of refs/heads/main |
| `tv-top-menu-screenshots` | `a79d9c8a63bc3727fba21c9913209d06b79702bb` | stale (unmerged, older than 7 days) |
| `ui-audit-085` | `e39276491bf3ee0a5144a2e0c92eb35499ba17c6` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `4589c3e6232abbfa889d118b4e131aeae88f4e6b` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `5509ef954012df638293f0752cddf5380c693203` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `97661299fe824f4e33c7109b96b58b5fe1650578` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `f49856708daee98c8e778f0ca7271366308163bb` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `ee26eef443831296154792275321effd1b2f398c` | ancestor of refs/heads/main |
| `windows-pass` | `0ac59abf82839fdd2f4c7fd9a39ef7793f8dd68a` | patches in refs/heads/main |
| `wittyplay-android-stream` | `6216b29ab7aa94411e98715fd546458bd0b93067` | ancestor of refs/heads/main |
| `wittyplay-slow-first-picture` | `0083ad1bbb3a9d06370e4be28d4bf8dca0850711` | ancestor of refs/heads/main |
| `wittytv-guide-picker-081` | `69e967b958ea19499bb3d54558be5b67db289b8b` | ancestor of refs/heads/main |
| `wtv-phone-086` | `203608a64656cb2996d1e30f6f0beeb587df42a3` | ancestor of refs/heads/main |
| `wtv-phone-090` | `a56e33bcd477bad5500db0ba149c3183ba3780ba` | ancestor of refs/heads/v0.9.0-alpha |

</details>

<details><summary><b>WittyMediaPlayer</b>: 12 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `api6-parts` | `c5989b504091659bf7f5ee7a56a023cd1e38a138` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/docs` | `09740f5afcbc2a51b237f6c7fe47dc4dbc26fad1` | ancestor of refs/heads/v0.9.0-alpha |
| `docs/080-pictures` | `f1ce60737734ce90fe6b425cd814ad006aa94512` | ancestor of refs/heads/v0.9.0-alpha |
| `fix/18-release-0.1.3` | `2137e764a7ca841018a4568c78560000f0d42cc1` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `473bfb530199495aa7713a5c7ba9f5caaf3088b1` | ancestor of refs/heads/v0.9.0-alpha |
| `site-build-on-release` | `7164b2b302e6150730a6cb571acabd7800d5fc92` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.0-alpha` | `f33b8befd466c34cae628c693bca40efb083c660` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.1-alpha` | `f33b8befd466c34cae628c693bca40efb083c660` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.2-alpha` | `601d17a214cc89f21505614d3445c0e990e8e073` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.3-alpha` | `29a310afdf57461101bf11252bea94b6757b36d8` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.4-alpha` | `29a310afdf57461101bf11252bea94b6757b36d8` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.5-alpha` | `29a310afdf57461101bf11252bea94b6757b36d8` | ancestor of refs/heads/v0.9.0-alpha |

</details>

<details><summary><b>WittyMediaRemoteMedia</b>: 8 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `docs-090/docs` | `f006d4d4a99a483d396a742a67fb8edfce1f7562` | ancestor of refs/heads/v0.9.0-alpha |
| `mac-start-here-readme` | `01291e86225dce7b274f78e214ea13216420ed2a` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.0-alpha` | `4b80f5e9800adcec4acfd57be311c94638ecadf5` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.1-alpha` | `4b80f5e9800adcec4acfd57be311c94638ecadf5` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.2-alpha` | `9eed13403228d9c805dd9eb0a1b151e182b6037a` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.3-alpha` | `9eed13403228d9c805dd9eb0a1b151e182b6037a` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.4-alpha` | `9eed13403228d9c805dd9eb0a1b151e182b6037a` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.5-alpha` | `9eed13403228d9c805dd9eb0a1b151e182b6037a` | ancestor of refs/heads/v0.9.0-alpha |

</details>

<details><summary><b>WittyMediaServer</b>: 390 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `082-art-width` | `fd4658a88d53a246c26e17ea42d46c6850d13fd9` | ancestor of refs/heads/master |
| `082-contract-every-build` | `14507ad6da16e264f971ccb068e7a088c5c0ed14` | ancestor of refs/heads/master |
| `082-dead-code` | `08c45b8c7058c4040f1366f1286a47361a737577` | ancestor of refs/heads/master |
| `082-helper-restart` | `49a5ca1025fb87cb7925299a2fe849d4f77f4a1d` | ancestor of refs/heads/master |
| `082-libraries-readonly` | `7518b50d5370e06d5fdbabbba2ae78e0ae3e28e5` | ancestor of refs/heads/master |
| `082-module-bundle-reports` | `f10923e7cad4c3c69b00f3dff1a4f36a06923003` | ancestor of refs/heads/master |
| `082-mpegts-tests` | `35f8ee92fbd9dc3e75447b8e6b2a6400060a8707` | ancestor of refs/heads/master |
| `082-music-albums` | `20a6b838747330a5bc44f23d15534341086fe136` | ancestor of refs/heads/master |
| `082-player` | `9f33faa9c5dd51c6847ca2762775418ac87bc589` | ancestor of refs/heads/master |
| `082-server-log` | `eb8bea9e891b3c6851159f8320b00df0f7e90840` | ancestor of refs/heads/master |
| `082-stale-art` | `10a6a04f349a02e7e8bd8441018217998f6c2d00` | ancestor of refs/heads/master |
| `082-tests` | `4390089290ead185045cfecffaf768e0d4bf6dda` | ancestor of refs/heads/master |
| `082-tv-music` | `dfba907b294a8f71104a16471fcc3343cbc0b255` | ancestor of refs/heads/master |
| `082-web-fixes` | `d19aceeb3be79ca6c3da621fccbb59ea04c2d6fe` | ancestor of refs/heads/master |
| `082-wittyinfo-memory` | `7e2a160d24846db1b4d248a14be3b3cf2dd8da92` | ancestor of refs/heads/master |
| `083-setup-simplify` | `d91e17787228686910070a4383790bcca352b0c7` | ancestor of refs/heads/master |
| `084-perf-overhaul` | `9d0e6c85756c117aff39e5270e023cffb7be0331` | ancestor of refs/heads/master |
| `085-check-connection` | `46ef090b6ef027a0a13ae89da7d7a34a3878dbc6` | ancestor of refs/heads/master |
| `085-public-relay-only` | `8b2c9673c0035c06a50c04d824f50fa03037a357` | ancestor of refs/heads/master |
| `085-tv-walk-map` | `4855c2c17c2755369fec5c196f518ab709788c3c` | ancestor of refs/heads/v0.9.0-alpha |
| `1035-forced-idr` | `aa7496a84b853734b4b9f4c080f8edcd9510a9da` | ancestor of refs/heads/v0.9.0-alpha |
| `115-soak-report` | `216586bd789deb0181a91ae053aa6ecd7c5b7805` | stale (unmerged, older than 7 days) |
| `17-lyrics-hang-shots` | `26c453aadf2ab176d4c5514fcd94bb8e4a553cb6` | stale (unmerged, older than 7 days) |
| `176-music-videos-shots` | `e399aee43b41f5887486e8e0bd3e1b3e9e785e8c` | stale (unmerged, older than 7 days) |
| `280-tuner-check-try-shots` | `eb81061a2fded7c1601be2c913915e2db60e9fa5` | stale (unmerged, older than 7 days) |
| `378-setup-module-steps` | `b83dbab1d17af9c49916bc413afbfc953b5a1def` | ancestor of refs/heads/master |
| `380-theme-follows-look` | `a8844f165a583d144dec8d519b678d970ada81fc` | ancestor of refs/heads/master |
| `382-setup-module-icons` | `1b0292d6205cabc01e9dc2280f15b3352751cbde` | ancestor of refs/heads/master |
| `384-module-icons-fresh` | `19cf3c1ea38e389872b7fbee5820711fa83a3412` | ancestor of refs/heads/master |
| `385-setup-language-first` | `76f6bdbb1ea4d4711cbccbd6e05249e4486f4cf6` | ancestor of refs/heads/master |
| `387-i18n-media` | `77af15470cc6a3ab13f2ca4da4b6769146fa3ccd` | ancestor of refs/heads/master |
| `387-i18n-pages` | `c6b5d334c244a6b8753c18966e779e58f581d3b7` | ancestor of refs/heads/master |
| `387-i18n-sdui` | `5b3a4d7b7a6bd9753d8a6cab5eb73a90e4aecd3e` | ancestor of refs/heads/master |
| `387-i18n-server` | `96bab525680666dd115f76907b6aef78ebd7d6bd` | ancestor of refs/heads/master |
| `387-i18n-settings` | `27a0812445b883de62b2bbb187cade635c94c140` | ancestor of refs/heads/master |
| `387-i18n-settings-pages` | `73af5b2481c222ee42620a8fd2be6deb3c2e6e53` | ancestor of refs/heads/master |
| `387-i18n-settings-store` | `41532660d28e7250c7847b6bdc3aa79fc4e8a68f` | ancestor of refs/heads/master |
| `387-i18n-setup` | `6b6b059730fa2e0845ed596b059bd182692e5d53` | ancestor of refs/heads/master |
| `387-i18n-shell` | `17d713cf9086e3d29d5760629eb24a4f2f98a844` | ancestor of refs/heads/master |
| `387-i18n-tv` | `a6030daf8a3d8bb0612f5b40b8768cbe66b28c98` | ancestor of refs/heads/master |
| `387-translate-ui` | `45b96a4562ad948fd86f8865a73c7a9cd92a4042` | ancestor of refs/heads/master |
| `390-scene-class` | `aad41e4049532cc27e1e306d0a90c3838156824c` | ancestor of refs/heads/master |
| `395-race-shards` | `bea81bf65d1827c27745221c591705b4bc62dfe3` | ancestor of refs/heads/master |
| `400-detail-actions-left` | `d6bc6c31813d9efb14216fb12d0b963173974de3` | ancestor of refs/heads/master |
| `401-player-menu-contrast` | `abc7088ceaf3c0ed105423c68f048816b164d243` | ancestor of refs/heads/master |
| `402-theme-fades` | `cebfadcc36d1636698beb35fef4ff5b5bdf41045` | ancestor of refs/heads/master |
| `403-phone-bar-logo-centre` | `8559f6d8d14d59315ffafcf43022be371c997ae0` | ancestor of refs/heads/master |
| `404-episode-cards-grid` | `3372dee6d781b8f96a23f05811df1f3d8f4fbe6b` | ancestor of refs/heads/master |
| `405-tv-live-button` | `87f6471771d5eead1a90c7420901a04ffb4a43fe` | ancestor of refs/heads/master |
| `406-bumper-libraries` | `fcb5b4c60ea042123f5970efd002db22cbcddd6c` | ancestor of refs/heads/master |
| `407-karaoke-legacy` | `897a0ec9aaf8c7820efdd4b7ae1bd2ca6c830958` | ancestor of refs/heads/master |
| `408-karaoke-cover` | `a89b7771e997adadb3c39bbeb954324a2e996aa0` | ancestor of refs/heads/master |
| `414-karaoke-mix-controls` | `66b497ee251c712a98a60c02d46394dcc22a73e2` | ancestor of refs/heads/master |
| `419-stream-quality` | `49a3503ea7c72d1244174fd899aab1b1b64d4c19` | ancestor of refs/heads/master |
| `421-phone-detail-hero` | `a4f6de8bd633a6349cf2e51129eccc385a851515` | stale (unmerged, older than 7 days) |
| `423-theme-text-contrast` | `f468238282a0b2ce7642e55c8bddf11982dbd12e` | ancestor of refs/heads/master |
| `424-karaoke-voice-settings` | `5ffffe1e1d7156182467615ff386186c1c666c68` | ancestor of refs/heads/master |
| `426-topbar-content-offset` | `94ab4a8109354bcbebdfb160a40f97defc931b98` | ancestor of refs/heads/master |
| `427-module-step-done` | `d821c236a8d24c0b60d2cb3476785d3f6fb86a94` | ancestor of refs/heads/master |
| `428-music-navigation` | `d426b772e6ff6a154e578d46c312807338d3e409` | ancestor of refs/heads/master |
| `430-karaoke-demucs-install` | `5de2036ba108875200ad0e72c40fbe5e7eb8c468` | ancestor of refs/heads/master |
| `430-karaoke-directml` | `1078963645bbfbfb807c34b7e601dab99bd71533` | ancestor of refs/heads/master |
| `431-todo-recording-test` | `3cf528216f4eeb1599e1e3c183bd7fec6d50459a` | stale (unmerged, older than 7 days) |
| `437-gpu-transcode-pipeline` | `9b79f83484989e6c09b5b22606bcf6ddce44aa5c` | ancestor of refs/heads/master |
| `438-ui-audit-groundwork` | `d3cf055fd19aa42f9a17e3cf285514734e89db5d` | ancestor of refs/heads/master |
| `442-seek-bursts` | `dbaf4abc20c8937541c1c97867b965f44fa4bbab` | ancestor of refs/heads/master |
| `445-gaming-docs-perf` | `38c8917ad8894d1c66f0cefd70f366ad60495137` | ancestor of refs/heads/master |
| `447-module-missing-names-the-missing-one` | `359fa1bc2cfb5ee3f879f6696c260ce7db424b1c` | ancestor of refs/heads/master |
| `449-controller-first-click` | `5250e4626eb7f648a570831713d1c7e70badb4ea` | ancestor of refs/heads/master |
| `451-spec-test-windows-path` | `c3ae14bba1d00a0e88e4cb752f7219b8f89610b0` | patches in refs/heads/master |
| `453-audit-allowlist` | `1a41453b21ce2ae7676f2894d41590b997240a80` | ancestor of refs/heads/master |
| `455-spec-test-windows-path` | `b507231c10a542d4aef37e8662dac0d492829441` | ancestor of refs/heads/master |
| `457-video-player-polish` | `6afcfdf8fb24e8937bbd6b7b022e4cff04cf0f01` | ancestor of refs/heads/master |
| `459-wittyinfo` | `7c976aa13ca3f06ce8825c7cb543ca528a080168` | ancestor of refs/heads/master |
| `459-wittyinfo-ui` | `95a5d76d187e0c960f09d3b5ff9fba353edf09c4` | ancestor of refs/heads/master |
| `463-music-karaoke-phone` | `e04e975ba6da90fdae9c6843486659f28ab337ac` | ancestor of refs/heads/master |
| `465-music-look` | `ca8371bd80ec579671c33567e5744e1e1d99baff` | ancestor of refs/heads/master |
| `469-tv-levels` | `8e96e5007015b4b9125ad2643f5dc796e350aac3` | ancestor of refs/heads/master |
| `470-player-ui-audit` | `2e675f3f23451d1d2c9408aa57013874fdff652e` | ancestor of refs/heads/master |
| `471-data-location` | `6fceab7578673da74c7f64ccc55aa1bb254fbd61` | ancestor of refs/heads/master |
| `471-service-data-tests` | `cc55d2ebb5a526c972f772d3f5e23011c2a4f32b` | ancestor of refs/heads/master |
| `472-live-tv-checkup` | `97c3d7be51278ae71614700480c9d704f7eccc5a` | ancestor of refs/heads/master |
| `476-p2p-robust` | `525337e75005533de0d8997b87ec1bdd538465a0` | ancestor of refs/heads/master |
| `479-people-photo-token` | `0b4622568e09bdece6f7f6eff8e32724fc0f2330` | ancestor of refs/heads/master |
| `481-runtime-minutes` | `9987c68107250ab592e0cf22b93f3e1068e7adac` | ancestor of refs/heads/master |
| `483-untitled-streams` | `594bb03f8dbefb90e7537666db362beffe282fae` | ancestor of refs/heads/master |
| `485-encrypted-pdf-meta` | `3b40ad2faddae86cffa99a19eb301077ae944b60` | ancestor of refs/heads/master |
| `487-timezone-race` | `931524372fe59ddfeac05393fb28fa0b1d14f28f` | ancestor of refs/heads/master |
| `489-album-m3u` | `c4a82c249ad7fd3e48c9dcd0f02c5fd5340fb45e` | ancestor of refs/heads/master |
| `491-artist-case` | `b027ff6ec8e0f70e7b2ca8d789ffc4a8df8a223d` | ancestor of refs/heads/master |
| `495-music-quick-dupes` | `38db473b2597aa37b0606bb0a95bd58bfb8c35f3` | ancestor of refs/heads/master |
| `497-498-i18n-bidi` | `a187ac802fb755850ef5db04fbee5d1252eaac86` | ancestor of refs/heads/master |
| `499-wikidata-year` | `5b5a998e812d59a7f672dd075b333d7e4c391e43` | ancestor of refs/heads/master |
| `502-cue-renamed` | `a15bff414b129b8da258f9ada5ffd5dbd3a52036` | ancestor of refs/heads/master |
| `504-race-launcher-memory` | `7a4704992784bb2b6e0e36dd6bf08f62e702170e` | ancestor of refs/heads/master |
| `509-hls-lock-order` | `09287f75dab0b6f73d0c6d3787c8813cd9400919` | ancestor of refs/heads/master |
| `512-layout-081` | `9b528dce9af5cc408b93e4cf1a604a38033437d2` | ancestor of refs/heads/master |
| `516-karaoke-081` | `2d6d27ecb48c145646654637a19c6e0f6d6e4122` | ancestor of refs/heads/master |
| `537-nav-placement` | `ab5d73ff89ffad0702902567b5bfa3d4609a1449` | ancestor of refs/heads/master |
| `551-phone-player-a11y` | `e036e9672b9fe1aa1ac4db04f5373945c3ec94d9` | ancestor of refs/heads/master |
| `634-player-nitpicks` | `75ce2f3196da31d569f5a806dfaa1e8005c9e8df` | ancestor of refs/heads/master |
| `646-library-health` | `9deabd53951a6f76fa325bc8d5ba83218108ea06` | ancestor of refs/heads/master |
| `647-backup-folder` | `d4142ecef6d04f1a2749289301eb5be7829f8735` | ancestor of refs/heads/master |
| `648-phone-start-over` | `41b6f50ebad520823b9de163d9dbb66e11d15dad` | ancestor of refs/heads/master |
| `669-timeshift-to-url` | `2dd89f303f835333f9dcaa2afc493ed8d4eda8c5` | ancestor of refs/heads/master |
| `708-topbar-h-lint` | `993ac231e3f137f5f9f547a1b84873bbf9b04aa6` | ancestor of refs/heads/v0.9.0-alpha |
| `717-compact-start-over` | `3d585cb106f7e2d4503897588b842ea7810e156f` | ancestor of refs/heads/v0.9.0-alpha |
| `719-settings-layout` | `b44be3fa48922495d9a724547d927cb0a807e6a2` | ancestor of refs/heads/v0.9.0-alpha |
| `720-layout-ci-shards` | `16719ff4b8b588f5566923d19bb0b149e096200f` | ancestor of refs/heads/v0.9.0-alpha |
| `722-setup-tv-arrows` | `2b1479b466ff4eb1c766febf963b894ab10d5f06` | ancestor of refs/heads/v0.9.0-alpha |
| `736-tv-themes-room` | `328754d938b79ab98ba825801dc8d13cf1414205` | ancestor of refs/heads/v0.9.0-alpha |
| `80-robust-streaming-shots` | `efb2b59dc906a9e9305fbdcf3893d2139f64a68b` | stale (unmerged, older than 7 days) |
| `906-music-rail` | `d50891f12a26cd8ca9df714b79065da2930f98bc` | ancestor of refs/heads/v0.9.0-alpha |
| `align-085` | `7692b22e487fdf059479323d2799b846b3f82904` | ancestor of refs/heads/master |
| `app-redraw-module-cards` | `d409881c2bc907d52cc098fbe5d81f6e71f62e93` | ancestor of refs/heads/v0.9.0-alpha |
| `audit-081-fixes` | `85546909e07c5bed9d514796f840e07c7893b6ef` | ancestor of refs/heads/master |
| `avsync-drift-087` | `65a8a99664e4e693b0e9c7b354f02fdad7eed401` | PR #789 merged |
| `avsync-drift-090` | `77301d2a10ff8c2db370a442d5e3d936073e5746` | ancestor of refs/heads/v0.9.0-alpha |
| `away-from-home-one-way` | `16b32377722dea79faf3f058cade352d372c4e13` | ancestor of refs/heads/v0.9.0-alpha |
| `away-words-090` | `22652dd23ff8f6c0f15be028f997cf5074dd385a` | ancestor of refs/heads/v0.9.0-alpha |
| `backup-tab-address` | `cff0aacfb078e3e793a96c6f14aba91110485bfb` | ancestor of refs/heads/v0.9.0-alpha |
| `backups-085` | `9a20664f318dd3049a33df7a4ff241e7bda72092` | PR #969 merged |
| `break-pids-090` | `3b0dc63ab718ee82a2022ce88512847697137573` | PR #1049 merged |
| `broadcast-cloning` | `a43d1f41e56eb1368acbce2015f3ea847d2209c5` | ancestor of refs/heads/master |
| `bughunt-090/backup-schedule` | `502fe4c7a528d31ed43a758a532ed9153ad8566e` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/backups-2` | `c481f3dfca3d7f1bb60ccbf1536251c46ad60781` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/backups-3` | `d5ab44bdaa86b63a0b47cd074da4250498045cef` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/changelog` | `8cc7c1064d82c9097bd565cc2f7b5d00b15b9fb3` | stale (unmerged, older than 7 days) |
| `bughunt-090/changelog-fragments` | `e35811c8ea71e3ea0f84d8486b647a0643f2a5bd` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/ci-it-runs` | `0aa9f254e5123812e7001affdfeccb1e1463c2d6` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/library` | `7670151cd42be55df4760941223794b65a4fb049` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/live-errors` | `530cabd99dd494db0d63b778b9f57f9beac7e7f2` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/live-stop-waits` | `5a39928e870d8cdefe89646a3c372e07bb2b0866` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/notify-parental` | `f08efaacbfc4b9646d8002e67ab5e2b8e51f2ef4` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/recordings` | `c9b45f851dab20ac7fd7b94f68891c1cb1e01ef8` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/restore-safety` | `bff59151cb1fb125031b3b60849691c3ea2d1f78` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/scan-stop-note` | `315223ac840f8631e10576acf494b32801d64762` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/small-fixes` | `97f251a90b84d41b9d1bea30aa8ab9db433b32b9` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/tests-loopback` | `cad36302b0e3b9def14c93460ca2c50de43cc356` | ancestor of refs/heads/v0.9.0-alpha |
| `bughunt-090/tuner-slot` | `5f36313bac8ecac6ddc603d913ae0554296fd3dc` | ancestor of refs/heads/v0.9.0-alpha |
| `catalogue-look-sooner-090` | `3c8c8b584e6760a380b84d68a6c363c2dd78df98` | PR #1033 merged |
| `centre-layout-083` | `9d32efb771f6352906bde4d1fc9dc04378681777` | ancestor of refs/heads/master |
| `changelog-fragments-090` | `cdf57fe32512bcc44b69bf485bf03b1d7f2e26ed` | ancestor of refs/heads/v0.9.0-alpha |
| `channel-schedules` | `dc88b1b1bab8511801d678ff96f8c80a936feadc` | ancestor of refs/heads/master |
| `channels-own-episodes` | `ef7911b7f185b18dd61d6bcdc7bc68584666bd2c` | ancestor of refs/heads/master |
| `ci-cheaper` | `3ab503ca75d6331580d09f243805690d4dae7eed` | ancestor of refs/heads/v0.9.0-alpha |
| `ci-light-085` | `995096c5d0e2f6a75b46badde41be151eeb94f60` | PR #992 merged |
| `ci-light-push` | `b56f3ce82a9ae2244539aa05522dee7a2aee4990` | ancestor of refs/heads/v0.9.0-alpha |
| `ci-module-branch-085` | `f69b5a6705d326d277516255987f8ced6360fcea` | stale (unmerged, older than 7 days) |
| `ci-record-test-race` | `6dc7aa8f750f5d2b7546e3721d157e7f84059827` | ancestor of refs/heads/master |
| `ci-speed-083` | `489e08cad5e6d05c08f4347e82b51c059a06a74f` | ancestor of refs/heads/master |
| `ci-web-tests-discover` | `4779ee369c563ce9f268a450ea357b1745d94922` | ancestor of refs/heads/v0.9.0-alpha |
| `ci/no-gpu-tonemap` | `0437aaf08fb2416ad8f5a20e68f626bddeb598f9` | patches in refs/heads/master |
| `ci/site-after-release` | `f736868cf9f3416ff0fabc415f7409fbdebb437a` | ancestor of refs/heads/master |
| `ci/tag-rules-relay` | `203edd1584ae284abcf022e2a3acb395554ca48a` | ancestor of refs/heads/master |
| `codec-matrix-087` | `b51283a06d9ba6338e7501c2c130ec173eb95890` | PR #836 merged |
| `codec-matrix-090` | `6b65c28c72e6e1f80bb4b2d2298578740350fbd7` | ancestor of refs/heads/v0.9.0-alpha |
| `connect-steps-doing` | `1e4f60969e68d4475333a53e13bcc7b23f35e0cb` | stale (unmerged, older than 7 days) |
| `connect-steps-doing-090` | `0a5524420716e8ca94d9fb818ad151d57a8a8c1e` | ancestor of refs/heads/v0.9.0-alpha |
| `dependabot/docker/node-26-alpine` | `7ed5e94de28458328ef05682f13d9e4fa0727196` | stale (unmerged, older than 7 days) |
| `dependabot/github_actions/actions/setup-go-7.1.0` | `d247f97f9b2042f9383afd12d5e403a1a33418f9` | patches in refs/heads/master |
| `dependabot/go_modules/github.com/wittywilla/wittydisc-0.3.3` | `5acbb0778eaa0c83133559fdfa7ef634b56c5baf` | stale (unmerged, older than 7 days) |
| `deps-083-server` | `b5ed27a987294e9f6d21eab25eb2026ee10e3b8f` | ancestor of refs/heads/master |
| `deps/360-080-updates` | `75d33388887b485d3762dc46f43ca1ea21e60bae` | ancestor of refs/heads/master |
| `desktop-brand-marks` | `08133833cb35695f48ce8f92a9682cd64cbef21c` | ancestor of refs/heads/master |
| `device-waiting-090` | `4988971e34d1c0621866818e03cdf1574c1eada4` | ancestor of refs/heads/v0.9.0-alpha |
| `docker-changelog-script` | `f7698edb4ab41d62c54d562deec9ba049c8f6cc9` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/after-920` | `74ebab654bf7cc6a145f2d69ecd51c164e47ffd1` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/audit-pictures` | `9c18bd05f2951607e134c6f078dfdddae575d0db` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/games-karaoke-pictures` | `3c9dc7c63c41d5216573b8877b6e6711731a6a86` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/modules-api6` | `44fc77d0322175ace2e643e7e32ddc93f097397a` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/pictures` | `7803958e67133ac6ca994e811253da6593c4eb24` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/pictures-2` | `fbaf1cb20c0349b4b2808d5f508fc209b3f08c5a` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/server-docs` | `28a138792516c36a2eedafc14d78fedf381f9885` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/server-playing` | `e166d421a2c540c2cf7fca61598a44dc07b2278e` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-site-build-token` | `f7e4d8295c181e081d52426036bd42d1254eecb3` | ancestor of refs/heads/master |
| `docs/080-pictures` | `e7ac388adcefcc9a18e8f1d01ee52ab4d184f2d6` | ancestor of refs/heads/master |
| `docs/080-pictures-2` | `bff55aaac2d749ec73a13ba32076d637304a3a34` | ancestor of refs/heads/master |
| `docs/081-pictures` | `18245e9ef1064180512c041a38619e5653d5a8c9` | ancestor of refs/heads/master |
| `docs/085-no-setup-notice` | `9ddcebc85ceedcc0edf7606f54cc55018068fd53` | ancestor of refs/heads/master |
| `docs/364-080-overhaul` | `a7a0f6ccd5c161906a85a52065c22a6c35cfab17` | ancestor of refs/heads/master |
| `docs/wittyplay-pause-menu` | `3f61081478a721c0cf92b6f494bb15d8f01af243` | PR #1060 merged |
| `docs/wittytv-pictures` | `f6455d498ce46f3c76f92b6f9f17cfd872d96a56` | ancestor of refs/heads/master |
| `enrol-relay-early-090` | `5bc57cde6f1d45f285ef88fead2aa6c4c994043c` | ancestor of refs/heads/v0.9.0-alpha |
| `enrolkey-comment-084` | `e2cfdd34180637ef184bd1e716a07b823d4afbe9` | ancestor of refs/heads/master |
| `fix-module-store-cover` | `fcd1a0f879bf378f424e9a68b8141240431b95a5` | ancestor of refs/heads/master |
| `fix-reset-test` | `f2ed1217cfe0f9f66f48186aa7c8c626a55281d0` | PR #1073 merged |
| `fix/345-title-under-bar` | `46b6f63db95ad827041d7ff647812878a4441de0` | ancestor of refs/heads/master |
| `fix/536-534-restore-setup-polish` | `b43ea9c5bc0ab0e0cd5ff231c6ecb290aaaa1736` | ancestor of refs/heads/master |
| `fix/553-wording-status` | `08a1b004a8de8bd46141f56f498ed5cdc98d7331` | ancestor of refs/heads/master |
| `fix/cast-crew-cards` | `1ce15ee363f9d6700a9a76027025f4c97ba7f28a` | PR #1062 merged |
| `fix/docker-games` | `2094f6ca4c609d4092e1cb648e1eb319dff4f592` | ancestor of refs/heads/master |
| `fix/docker-igpu` | `16910b3448ab02419a5fb8191f0f2b5d9c404030` | ancestor of refs/heads/master |
| `fix/graphics-software` | `657a9b99c506f19da44d2c22e807da3ed932f6ec` | ancestor of refs/heads/master |
| `fix/graphics-software-090` | `f18037cd63a3fccd884cc547b7873bd9804141bd` | ancestor of refs/heads/v0.9.0-alpha |
| `fix/helper-stderr-on-hello` | `54cb7f254141092913f7713a58959b9529dd0d73` | ancestor of refs/heads/master |
| `fix/phone-karaoke` | `57e32b895bf20fc43b3860f2ca856a41188d0460` | ancestor of refs/heads/master |
| `fix/playlist-pictures` | `1d1b899938f0f451c4144d973ef0aec877b1a53e` | PR #1061 merged |
| `fix/recent-pointer` | `e9cb1f9a42343448e4c407a2a2ea9b8f71cdf638` | ancestor of refs/heads/master |
| `fix/recent-pointer-090` | `350f34864b34c64dfce2ebe018a7ac41a00834a0` | ancestor of refs/heads/v0.9.0-alpha |
| `fix/visualizer-coldstart` | `e69d45d27f3449e132694141bd7ed1e14b91e6da` | ancestor of refs/heads/master |
| `fix/visualizer-coldstart-090` | `5a498081aaa631db7c79f0e3e5d5d9ab09f2bce2` | ancestor of refs/heads/v0.9.0-alpha |
| `fix/visualizer-expect-module` | `eb743b4ab4e25400d8eb10567cf322d96012e1a3` | PR #793 merged |
| `fix/visualizer-mini-full` | `bcc43ea755bbce628996d497101a0f255f60a42f` | ancestor of refs/heads/master |
| `fix/visualizer-mini-full-090` | `6cc12fda76622d1a6957db4aa8f8f39d98484cbd` | ancestor of refs/heads/v0.9.0-alpha |
| `fix/wittyplay-88-scan-step` | `2f773fa89bad63883e67de617897abc8a71bf6fe` | ancestor of refs/heads/master |
| `fix/wittyplay-hover-select` | `dac7e2062b9df30e8cb33e79f4c3f2d85d69fb23` | ancestor of refs/heads/master |
| `fix/wittyplay-phone-stream` | `409fdd978b5b2c71af4346813213d5afd909391a` | ancestor of refs/heads/master |
| `fix/wittytv-av-sync` | `0cd0befbd485235cd9030226fa358c1eba154d5c` | PR #1059 merged |
| `gpu-nas-check` | `3c872fd01ff384f46ead63b4f7e8707cc83e2613` | PR #1044 merged |
| `hardening-085` | `69ed5568c63681f888ff47678e2fda3d35ab3fc7` | PR #948 merged |
| `hardening-090` | `048da12240e42b3289e2ef6c5a9f3355d0558228` | ancestor of refs/heads/v0.9.0-alpha |
| `hdhr-network-tuners` | `3733b9a899bdd2f35c5ba52fd638608f83c6ea9e` | ancestor of refs/heads/master |
| `hero-edges-081` | `c2a384e3b60b084bde5396cfe9e8adea6e92c2bd` | ancestor of refs/heads/master |
| `i18n-081-final` | `e828fc8c5573406289be7b18ef25cc5c070f9afc` | ancestor of refs/heads/master |
| `i18n-strays-084` | `6ab7f42a98ce8209bf24e76b576fc444f2590753` | ancestor of refs/heads/master |
| `intel-cap-probe` | `f875e4fe79333030768ed9fa9bf8e92666638d90` | PR #1040 merged |
| `invite-target-090` | `12d3ba370be2180f2b190805b68aa2c2c358eb5e` | ancestor of refs/heads/v0.9.0-alpha |
| `join-nil-dht-090` | `eb7a28df0a6e43139fd265a10b0d24927c2b6075` | ancestor of refs/heads/v0.9.0-alpha |
| `join-relay-728-090` | `f295029d1dfe83cfc1ceff8622b09e7894153ee6` | ancestor of refs/heads/v0.9.0-alpha |
| `kar090/instant-voice` | `7d7bfe637fcbd193b9066b45bc44c13110442cad` | ancestor of refs/heads/v0.9.0-alpha |
| `kar090/legacy` | `b6774f326e0a216a06c9e75a368ee6e2544d89e1` | ancestor of refs/heads/v0.9.0-alpha |
| `kar090/separate-faster` | `469f2e5d1ebe04a1d4b55b67da2896566c229983` | ancestor of refs/heads/v0.9.0-alpha |
| `kept-profile-085` | `2adf3bb102505b247205e5f91c1cdea2d54455b3` | PR #945 merged |
| `kept-profile-other-devices-090` | `489c85c8e0c724696e723d6897b9b414c03a3d85` | ancestor of refs/heads/v0.9.0-alpha |
| `lab-gate-728-090` | `2ad2d476584b343519b69a5cf5f74b08f47ad669` | ancestor of refs/heads/v0.9.0-alpha |
| `lab-nightly-master` | `685875f6c4db58699990546e4501a7f28a33cb6d` | ancestor of refs/heads/master |
| `lab-paths-090` | `980807bb6683e9356aab9284fef0a0baf8ac8bf0` | ancestor of refs/heads/v0.9.0-alpha |
| `lab-prep-evidence-090` | `a4ab4c2d0402aee47b41dc6c6774de5fd6a01054` | ancestor of refs/heads/v0.9.0-alpha |
| `live-realign-087` | `b132f2c549146328c0f39e49f0cf735b95cc31fc` | PR #795 merged |
| `livetv-086-to-090` | `bac790e27f9342ba2404beb4249ae3341a0b32b4` | ancestor of refs/heads/v0.9.0-alpha |
| `livetv-auto-robust` | `38688676e1c201a50db4e76b7a4c7e425b98f35f` | PR #809 merged |
| `livetv-av-sync` | `416d8ae20f87e93ae2b21f1a19a7890403c9a122` | ancestor of refs/heads/master |
| `livetv-fast-tunein` | `f73be33e5c70f81b6a604f05786a95dfbb12fca8` | ancestor of refs/heads/master |
| `livetv-guide-handover` | `001abe4e3a1a5b9c4356a7d2d69f030715d2921f` | ancestor of refs/heads/master |
| `livetv-hold-audio` | `ae94d9973f2145687aac2f8cee96502980429425` | ancestor of refs/heads/master |
| `livetv-open-gop` | `14d9b52b322b23db43013dd8fe596375800f501d` | patches in refs/heads/master |
| `livetv-open-gop-090` | `df9933cd248c37cab63f620718ce6bab4af140cc` | patches in refs/heads/v0.9.0-alpha |
| `livetv-open-gop-test` | `20e8a794a906338ad8ad22c3cf49f629023dcce4` | ancestor of refs/heads/master |
| `livetv-p2p-auto` | `d673f3a540fef92ada77fc48b5a3134384571f36` | stale (unmerged, older than 7 days) |
| `livetv-p2p-auto-090` | `38c63731c04526233736c9a54bfe84022b38641d` | ancestor of refs/heads/v0.9.0-alpha |
| `livetv-plus30` | `08e9926e88f358aff25356181d6263f98c417a84` | ancestor of refs/heads/master |
| `livetv-stall-guard` | `e4634ea872b52c982df4b8f2d71e065f3753db01` | ancestor of refs/heads/master |
| `livetv-tunein-090` | `e95422ab1f4e3058129935c2941216cc3cf6b7f9` | ancestor of refs/heads/v0.9.0-alpha |
| `mac-followups-081-ui` | `e19cb0638fa9ac411a4e0fb7306783ee1bd700d3` | ancestor of refs/heads/master |
| `mac-pkg-relocate-087` | `3e25b67cad08572acc6f4152e7a4e9649095a336` | PR #812 merged |
| `module-store-090` | `bee71d0edd3d4b38124d65a93298ad3e8705b61f` | ancestor of refs/heads/v0.9.0-alpha |
| `nas-playback-085` | `db7aa10fbbb09d95b9ca16f8d46751d1d3ba0a21` | ancestor of refs/heads/master |
| `notifications-084` | `984f6031d1a5fd72457a9515dc030647bbfac541` | ancestor of refs/heads/master |
| `offers-090` | `9dafc6086efbefc56f8b70b2e246b2ff09e1f943` | ancestor of refs/heads/v0.9.0-alpha |
| `oobe-language-time` | `4edfbf4a0e6419a162d522e1abed63216dc92de1` | ancestor of refs/heads/master |
| `p2p-082-backup` | `85de5efc726746411d382ab3df45deb613d56a9d` | ancestor of refs/heads/master |
| `p2p-082-limits` | `3f980a8dcfb368c1076212679e87f25718dcb3dc` | ancestor of refs/heads/master |
| `p2p-082-netsim` | `e770794044fbb06c123dc90a6b054516a3e49c8e` | ancestor of refs/heads/master |
| `p2p-082-revoke` | `ed4b21190179122a0de7fb00ff92a7555bba3d75` | ancestor of refs/heads/master |
| `p2p-id-log-090` | `0c929a25a3b32f68d811f677cb5aab10f123eabd` | ancestor of refs/heads/v0.9.0-alpha |
| `p2p-keep-circuits` | `2d4a4a085340591a0be544a754e9b0553259ed4a` | ancestor of refs/heads/master |
| `p2p-key-restore-090` | `abfb30bb673cf337d4a291d5fe0ae04390228810` | ancestor of refs/heads/v0.9.0-alpha |
| `p2p-target-check-090` | `0d0d93e280354f44c2aa82a4d5f738ccfa0c798d` | ancestor of refs/heads/v0.9.0-alpha |
| `p2p-tests-loopback-090` | `0daba81b6dc7dc65ce23557f59fab36f910e1f99` | ancestor of refs/heads/v0.9.0-alpha |
| `pair-code-target-090` | `d50dfffa72796bddda12bd2a51aa54351fcb8213` | ancestor of refs/heads/v0.9.0-alpha |
| `pairing-invites-085` | `fd1953b6689df335cc30219a3b54fccbd6d45f36` | patches in refs/heads/master |
| `pairing-joincode-085` | `21f8d74c9623f39f628b0400ce2138e044f3df08` | ancestor of refs/heads/master |
| `pairing-lab-085` | `d38b80c2430b73db8720a2f8dc620e0946567951` | ancestor of refs/heads/v0.9.0-alpha |
| `pairing-targets-085` | `0694494ca4cd1ced9ea60373fe60ac79b7de60f8` | PR #944 merged |
| `parental-controls` | `850dd9127614ca68d922f4ac659909df762691ba` | ancestor of refs/heads/master |
| `perf/tv-suggestions` | `4924fcd750a4f29cb3b1ffa0619ee524e8f8b09e` | PR #1068 merged |
| `phone-pair-away` | `69b01cf4cf032c73c2b3ca9cffd123cbaa76e817` | ancestor of refs/heads/master |
| `post-update-keep-off-090` | `1ea70fb2c2406693d58154bd828dbf16ad4c61d6` | ancestor of refs/heads/v0.9.0-alpha |
| `post-update-more-090` | `2b37e60922abfdb63209ff1ae34f2dee9fc64ff3` | ancestor of refs/heads/v0.9.0-alpha |
| `post-update-setup-090` | `6475ce7088b81138098521ff57ae115572174293` | ancestor of refs/heads/v0.9.0-alpha |
| `post-update-tv-focus-090` | `9056b8730cff3634690d28843dcbe379197ff7b6` | ancestor of refs/heads/v0.9.0-alpha |
| `pr-shots-609` | `31c3661d90f3a5822a5f0915d52dd06cb520d6db` | stale (unmerged, older than 7 days) |
| `proxy-says-who-085` | `9ffda18c3980f0eb8620d3a7f46b9084de9d7365` | PR #949 merged |
| `proxy-says-who-090` | `4817feb6803c381774359789a3aea3ab9cd11949` | ancestor of refs/heads/v0.9.0-alpha |
| `readability-081` | `5b7f36a1609432a139288f9bbde9637a2359fefc` | ancestor of refs/heads/master |
| `readme-080` | `98ea1f22ece973bb39d3002fac399c812b430850` | ancestor of refs/heads/master |
| `refresh-090/rescan-keeps-titles` | `1314d18281088cf1bb8e7fd8b6278acd5c1ed4f6` | ancestor of refs/heads/v0.9.0-alpha |
| `rel-081-train` | `ab71a32aa656dd65317fecbdaf5861fc4105183e` | ancestor of refs/heads/master |
| `relay-first-test-090` | `ffdd4ca5b8a98feb5e6352b28eeb63853b65786d` | ancestor of refs/heads/v0.9.0-alpha |
| `relay-health-srv` | `73339a0f14b29677e41438455c2dee4cb5eee325` | ancestor of refs/heads/master |
| `relay-invite-614` | `48ea2e7cb7582cdafa50d4dc4432cc5fef9177cf` | ancestor of refs/heads/master |
| `relay-robust-090` | `f4f95f9616415d766114894fe044d4f57be0ba23` | ancestor of refs/heads/v0.9.0-alpha |
| `release-0.9.4-alpha` | `87cbfde7f96494b614734cd3328cc33e0e585bce` | PR #1072 merged |
| `release-080-combined` | `e194893198a7a5396e42f010c8071c83e5c02109` | ancestor of refs/heads/master |
| `release-087` | `4df8d43ce81ae19fba2cb4bfb352a42df2f199b9` | PR #1002 merged |
| `release-088` | `97ef85e641c4ac9853fbcb554c81cb83512a3d8b` | PR #1026 merged |
| `release-090-final` | `17f439bee89d55639bf9700f01853637c77cee49` | ancestor of refs/heads/v0.9.0-alpha |
| `release-090-fixes` | `237414d979fe014b8dcaab69472cbac96066a4cd` | ancestor of refs/heads/v0.9.0-alpha |
| `release-090-names` | `eca8d4ac8fbcd60fed0b5b5cae32561f20c2fb88` | ancestor of refs/heads/v0.9.0-alpha |
| `release-090-prep` | `b1528ce78ea81f95dfb465b8334f381f9e9208f1` | ancestor of refs/heads/v0.9.0-alpha |
| `release-091` | `13b9d3349c4afa51d7433983412bd51ea7b4b665` | ancestor of refs/heads/v0.9.0-alpha |
| `release-092` | `1eabf84257b725adf966e045bc5ae8b0410236e9` | ancestor of refs/heads/v0.9.0-alpha |
| `release-092-known` | `6b52937f085510d486d349e8ec58f1394cc3764c` | PR #1053 merged |
| `release-093` | `60f185ccebb26390f5af2c1521dae280b07d75fa` | PR #1063 merged |
| `release-prep-080` | `2517f4a8e706e60ff096e163f4f9f57d20e49027` | ancestor of refs/heads/master |
| `remote-access-083` | `997001a2c8efd6e147c88d31a9ed5d01af65128f` | ancestor of refs/heads/master |
| `restore-invite-test-090` | `7169929b1d932057edad68da7e450f6f2fd0f209` | ancestor of refs/heads/v0.9.0-alpha |
| `scenes-pause-setting` | `6467756bd41891707c821d81d099401a26ef7a41` | ancestor of refs/heads/master |
| `screenshots/tv-77-78-120` | `d9026fac12bdb169fa807510018f671580971c90` | stale (unmerged, older than 7 days) |
| `search-overhaul` | `40a2a79d27dfbca2e0b445c1e60257f6717b8179` | ancestor of refs/heads/master |
| `search-perf-budget` | `82e4370bd7ab0ecaa418b294421e87217e54a94e` | ancestor of refs/heads/master |
| `search-race-budget` | `8bad2572ae62ca563aa41e5cc9bd61dd57c07f20` | ancestor of refs/heads/master |
| `sec-082-media-cookie` | `fbd5832fa3e8efeb6ba2d6feb87056bb5d2a8fbc` | ancestor of refs/heads/master |
| `sec-082-parser-fuzz` | `f0bd43b34a92535b0f496421cfddd55d1628f508` | ancestor of refs/heads/master |
| `sec084-guidekey` | `0aa7964ba61eaf08c14b8bec881bac749d2c8e0e` | ancestor of refs/heads/master |
| `settings-parity-083` | `a621255d2e1bc39b4099c7c81f71acd5a362b48e` | ancestor of refs/heads/master |
| `settings-shell-086` | `d38b79e6e784c5b7e95e6cf2b947c6f580c8b8a5` | ancestor of refs/heads/master |
| `settings-shell-090` | `687c4912e3517f85cf2dd3b092f989f97bd4f8d8` | ancestor of refs/heads/v0.9.0-alpha |
| `setup-modules-step` | `4b3db22fc2246027d1b3efd1c993079ebd400ec2` | ancestor of refs/heads/v0.9.0-alpha |
| `setup-polish-081` | `2a6837e71de377f767fa9a5e18a3144334fc57c2` | ancestor of refs/heads/master |
| `setup-translations-084` | `2996c99b5614e61b33975fbe379f3c3ebcd498f5` | ancestor of refs/heads/master |
| `shots/161-preview-slate` | `c69dd3607782981639f7e523a8939920b119511f` | stale (unmerged, older than 7 days) |
| `shots/201-brand-colours` | `49b96ac7c521a5879d16e1a881de3ce2669d964f` | stale (unmerged, older than 7 days) |
| `shots/67-tv-fullscreen` | `bc63e541108d150745cf4cdfab3831be3df6e142` | stale (unmerged, older than 7 days) |
| `shots/68-guide-focus` | `56217754ee69ca1dd07659be6d0569637463f405` | stale (unmerged, older than 7 days) |
| `shots/69-photos-map` | `8345b9191b05fcfa8f1b2cffc2eef435da0e5a4d` | stale (unmerged, older than 7 days) |
| `shots/70-remote-access-page` | `0adda08be05c3d4a08342ce724321f2c849b69e3` | stale (unmerged, older than 7 days) |
| `shots/79-appearance-nav` | `a424e32447df616f534bb75a0d4b0c90bc015119` | stale (unmerged, older than 7 days) |
| `shots/91-plain-http-away` | `5707412b68f81ab8b3849641f11dab66d1054c90` | stale (unmerged, older than 7 days) |
| `shots/95-small-ui` | `209da9ee3392bcde747fe34ed9636aee2b6c35a8` | stale (unmerged, older than 7 days) |
| `smoke-connect-relay` | `7e3c6380b7982ff891186b08a1e28d96679d856e` | ancestor of refs/heads/master |
| `smoke-ffmpeg` | `206c5dc4402f481d0ea5d6e9c60bc9d82f6f3f4a` | ancestor of refs/heads/master |
| `speed-cap-086` | `1d44527b3c5f61c49d8a02524c66d016aae944e3` | ancestor of refs/heads/master |
| `speed-cap-090` | `efaca22bfc0e70a361724ba444e6df04c4ad9bad` | ancestor of refs/heads/v0.9.0-alpha |
| `speed-resync-086` | `d6e8039495a9f4898d7f7703a7028bd1f8ad2909` | ancestor of refs/heads/master |
| `speed-resync-090` | `6fe2555f9d750bdf65b9d3409066251a7eaad77f` | ancestor of refs/heads/v0.9.0-alpha |
| `standalone-cleanup-084` | `6350a0b69770e2a6dc7c04aeffc6a1264bf08545` | ancestor of refs/heads/master |
| `standalone-pages-083` | `e6aaa0c9e2ff7b17b9de51cf48ee14d46a673631` | ancestor of refs/heads/master |
| `sync-master-080` | `a354f5a414571f8f2e0c43c7e9a10eb905d9f3ad` | ancestor of refs/heads/master |
| `timeshift-live-tv` | `653e76d08a1fcd4a046eb8e19f7836f41980e99b` | ancestor of refs/heads/master |
| `timeshift-tests-midnight` | `740992554414e8d8e4f9369b62f7fbf597e20701` | ancestor of refs/heads/master |
| `touch-090/album-phone` | `2e950aaa4325b9f22c188283a137d510589d09ce` | ancestor of refs/heads/v0.9.0-alpha |
| `touch-090/guide-sideways` | `6ba8fefd25846eb46358fb3c08f1a4855d5976f0` | ancestor of refs/heads/v0.9.0-alpha |
| `touch-090/music` | `20ae6661cca2d8d6773e609d4f610636094e6c96` | ancestor of refs/heads/v0.9.0-alpha |
| `touch-090/player-touch` | `6f7f3a12a25de42469e0a5b02da394861c86cb14` | ancestor of refs/heads/v0.9.0-alpha |
| `touch-090/tap-shows-controls` | `330a909a8aa222d75e35900e2f2e56d2c0039163` | ancestor of refs/heads/v0.9.0-alpha |
| `touch-090/tv-pages-words` | `696550f9b9d6192b42cfae5627deaa56ecd50065` | ancestor of refs/heads/v0.9.0-alpha |
| `touch-090/wittytv` | `9765a119885b5d807e112e76735db5b206176db2` | ancestor of refs/heads/v0.9.0-alpha |
| `tunein-sync-090` | `90338483bfa6a4f696711fc226c77bfdf733d318` | PR #1045 merged |
| `tv-album-081` | `024f015f2ab42859e45b1566d5330d7dd37441ef` | ancestor of refs/heads/master |
| `tv-banner-3s` | `99face9d0bc8ad7fe97f67023eb23f145f8bc42b` | ancestor of refs/heads/master |
| `tv-card-081` | `ae9d19b7f71129ddc20648b51202c3f0ffb81d3a` | ancestor of refs/heads/master |
| `tv-code-words-090` | `2b62d4c8ed70a04bda6127103470ca67bab34562` | ancestor of refs/heads/v0.9.0-alpha |
| `tv-guide-081` | `77de2feba55b703b0f9a681c45b0c1da0772cddf` | ancestor of refs/heads/master |
| `tv-mode-shots` | `7e7b628f06716c59a0fd75813f834f1f077e789c` | stale (unmerged, older than 7 days) |
| `tv-settings-082-data-folder` | `d09de47e95905aab35ecc8dc27a943e8caeb0b66` | stale (unmerged, older than 7 days) |
| `tv-tablet-087` | `7ed016f832c603ee49477870834725b85847bf8e` | stale (unmerged, older than 7 days) |
| `tv-tablet-090` | `dd76cb7df7ca7a08ef0a596c9e3f8359d652b09c` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.0-alpha` | `0c3536d77378e85b296ceb0a89cd52aa7bd4f76a` | ancestor of refs/heads/master |
| `v0.8.1-alpha` | `5e47159acad6f1f784aa4479aa45682b90531b98` | ancestor of refs/heads/master |
| `v0.8.2-alpha` | `92c7bbe1b48ee6d5cf9545bf71f78858b67448da` | ancestor of refs/heads/master |
| `v0.8.3-alpha` | `26ef4488be639a21d00f41c35911b57c69f1c201` | ancestor of refs/heads/master |
| `v0.8.4-alpha` | `20777835f06b69254b60f1da8b019691584623c3` | ancestor of refs/heads/master |
| `vaapi-bitmap-subs` | `d629df5df37dd9e78a90ab2e1013bf88f695e20c` | ancestor of refs/heads/v0.9.0-alpha |
| `vaapi-decode-caps` | `adae475e32716ba7c2962b87fc24513b1f4ea2b0` | PR #1042 merged |
| `w1/085-module-base` | `27fe9252928ef39e22831a418a6a6b2a31fe9002` | PR #999 merged |
| `w1/api6-only` | `139bfa897249eafbc5736fb5798512c95abd6697` | ancestor of refs/heads/v0.9.0-alpha |
| `w1/no-route-aliases` | `8d08da2324bfae589f41d64d231f2b2f02102aec` | ancestor of refs/heads/v0.9.0-alpha |
| `w1/own-heading` | `e4207b8911e7d7ed58d41634603c28ef8921ff2d` | ancestor of refs/heads/v0.9.0-alpha |
| `w2-702-old-settings` | `e975ae9fec530b125be9e322ec113323467d1c2a` | ancestor of refs/heads/v0.9.0-alpha |
| `w2-703-web-fallbacks` | `6636453d97455850e0dc9b6dfaa6a3995d7fa077` | stale (unmerged, older than 7 days) |
| `w2-704-platform-data-dir` | `c06d94b59ace4c42ec0ed804ece872ca895b5bfc` | ancestor of refs/heads/v0.9.0-alpha |
| `w2-705-app-contract` | `997b14d5ede9fcd457d5847b1df72bee33c65c70` | ancestor of refs/heads/v0.9.0-alpha |
| `w2-706-route-aliases` | `c49fb8ed23b89f52d6a3b1f12be440398a3aea58` | ancestor of refs/heads/v0.9.0-alpha |
| `w2-707-db-baseline` | `d091a5423a4b48bc7049552fce37714037256eac` | ancestor of refs/heads/v0.9.0-alpha |
| `w2-709-installer-data-check` | `03953bce1752c480f3d233e481557581222beb83` | ancestor of refs/heads/v0.9.0-alpha |
| `w2-721-absolute-data` | `b3869b0e59381152b532ccfc40d5235bcf05f7d1` | ancestor of refs/heads/v0.9.0-alpha |
| `w2-account-numbers` | `69f95a7792f10e099bcbce371fada77162da95fc` | ancestor of refs/heads/v0.9.0-alpha |
| `w2-libtranscode-wait` | `a89ad85300fcaa7ae1ccd9951128befd37af6f2c` | ancestor of refs/heads/v0.9.0-alpha |
| `w2-sweep-pre080` | `937dda0f282ae6f37b2d1dece5de65e112359edc` | ancestor of refs/heads/v0.9.0-alpha |
| `w5-demo-channels-718` | `42db5b70bdc93089fb1f14f3d7ec02a7ee35cf35` | ancestor of refs/heads/v0.9.0-alpha |
| `w5-forward-809` | `065321dcf38dd82b0535bd72dfe291de4f959b85` | ancestor of refs/heads/v0.9.0-alpha |
| `w5-live-hdr-781` | `a29cf69dbdeef372d546b789bd9225ecff03bbc2` | ancestor of refs/heads/v0.9.0-alpha |
| `w5-nas-rig-716` | `258f2c81920426875458bf0113026d99218a5c04` | ancestor of refs/heads/v0.9.0-alpha |
| `w5-plain-errors-868` | `0f9acd209e45083b061e5f907fec2a082180fe57` | ancestor of refs/heads/v0.9.0-alpha |
| `w5-rate-buffer-715` | `c0edd93daf6768c3b6f3e0c1a7d575c896d14acd` | ancestor of refs/heads/v0.9.0-alpha |
| `w5-skip-wait` | `e684ac9843318f04456a8ac94b94fee5636b12d7` | ancestor of refs/heads/v0.9.0-alpha |
| `w6-audit-fixes` | `0feae705c76ab9c30702d0520ba97da5ae04c51d` | ancestor of refs/heads/v0.9.0-alpha |
| `web-ui-polish` | `54b79abcb22f74550249fbf3e35b178b4057e1d6` | ancestor of refs/heads/master |
| `websocket-vuln-084` | `42904a511f5ccfe6f190eeba05829f9d28301037` | stale (unmerged, older than 7 days) |
| `windows-linux-pass` | `72e2a96485b3a9722262470bd923f18378db6b9b` | ancestor of refs/heads/master |
| `wittyconnect-join` | `28007c78a6c6d67fffe90b03c5de75c823eff414` | ancestor of refs/heads/master |
| `wittytv-channel-create` | `d1a08a4830cec276ec4f254f5b2cf89c24bb56cb` | PR #1065 merged |
| `wittytv-channel-logo` | `ae962d72ae35e34fca5aba41eef89ad01c2fa4f0` | PR #1067 merged |
| `wittytv-full-screen` | `fb1ae0f04f656585e6a8a816575ae8f7e15580fb` | PR #1064 merged |
| `wittytv-mini-player` | `0588185244f95a913c76aa65b90592959c261063` | PR #1066 merged |
| `wittytv-up-next` | `5cc2387939e748c32e726a9843aa0189702711f3` | PR #1069 merged |
| `wtv-phone-086` | `1ac08bd5b03a79251604463da36019f64513819f` | PR #773 merged |
| `wtv-phone-090` | `ba1755e3ef968282f4eeb24f14726e7f3bcb0348` | ancestor of refs/heads/v0.9.0-alpha |

</details>

<details><summary><b>WittyMediaServer.com</b>: 33 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `docs-090/site-090` | `affa154f89bfe309a362464abc8174fd9282612c` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/site-games` | `317b5f026182dc86853eb72bbcf55101fdfe17de` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/site-improve` | `7a670e7b300ab47a6be8aa324893cf637cda769b` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/site-karaoke` | `2784b01d64720984bf3427b0403994217ed333a6` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/site-merge-main` | `eec8aacd1c119542ab8fb215d704d3836c697372` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/site-shots` | `5646db0dec6a53d0d5bbb6d2f98d9b0e673a44d2` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/site-store-words` | `ba3a3c5c930e7d5b0839cb6740e96d6425694569` | ancestor of refs/heads/v0.9.0-alpha |
| `home-ampchor-button` | `e442f0c6b8e51368c0fc2e4fd2edb28cd95e8689` | PR #59 merged |
| `home-ampchor-shade` | `072b48b155c0339389025ca69fe9f9fc13d87020` | PR #60 merged |
| `mac-start-here-readme` | `5341526ded788ba6eb5aa1cd42a40044a0265354` | ancestor of refs/heads/v0.9.0-alpha |
| `news-ampchor` | `99931da57de5aa6de8478cfd4c61b63f32b8bd6b` | PR #58 merged |
| `news-ampchor-dates` | `28f257c606dd4f11adf6a7f52c0535855880a59b` | PR #63 merged |
| `news-ampchor-expose` | `7a36d342ea9bfd8c7604398da492a0859c2e3096` | PR #62 merged |
| `news-ampchor-nothing-new` | `40970a1d47c3b6e54590e1499f5435f658fd525c` | PR #64 merged |
| `publish-080` | `de52ebf18b8f6803d035a004b0e5bca6a1ebe569` | ancestor of refs/heads/main |
| `site/080-redesign` | `240a767d6a36829ddc7d9d7dcfc58c1acae5d70a` | ancestor of refs/heads/main |
| `site/album-art` | `678bc10479f3d50c6e97e2741ec053490f776284` | ancestor of refs/heads/main |
| `site/brand-steady` | `c6bf7fa6ee6175ae519d76ca8fe3a61d11a77663` | ancestor of refs/heads/main |
| `site/design-pass` | `f4d97bf728ba22a491290720111cb458044386c6` | ancestor of refs/heads/main |
| `site/dvd-bar` | `57a2c4e5ef6eabd4461ff29a878c01b07f4d2546` | ancestor of refs/heads/main |
| `site/faq-ai-tools` | `5f4483f54e71ca91dc201d1e3602f578df161497` | ancestor of refs/heads/main |
| `site/karaoke` | `f387c7c80872ff50407fad07c2609a59be4ee7a4` | ancestor of refs/heads/main |
| `site/karaoke-placement` | `9436beb5befd496a2c210ed354a5e71f493b0cbd` | ancestor of refs/heads/main |
| `site/logo-cache` | `cc3cdb30b7876c9d27dceaabaeb4cb483b6a4d13` | ancestor of refs/heads/main |
| `site/nav-steady` | `ca60c03352f50ac1b76b1fec64b02b4f6d505529` | ancestor of refs/heads/main |
| `site/shelf-fix` | `c61593631983d78d9953f7688343e988c5b13e6f` | ancestor of refs/heads/main |
| `site/tv-sideload` | `c3464b63b651801563cfe60ebfaad3a03d644b4d` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `cac2f5a462e32f4b122486d4f558fed2826c42c6` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.1-alpha` | `cac2f5a462e32f4b122486d4f558fed2826c42c6` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.2-alpha` | `ac96d0ddfc55bf40e1d0ba6977b1f75029934a80` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.3-alpha` | `ac96d0ddfc55bf40e1d0ba6977b1f75029934a80` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.4-alpha` | `ac96d0ddfc55bf40e1d0ba6977b1f75029934a80` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.5-alpha` | `ac96d0ddfc55bf40e1d0ba6977b1f75029934a80` | ancestor of refs/heads/v0.9.0-alpha |

</details>

<details><summary><b>WittyModule</b>: 16 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `deps-083` | `2ec8bb3f870e95590c0c2d39e033812ad51abb63` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/readme` | `ed951da8b6765c3174fd9be45827890532098c83` | ancestor of refs/heads/v0.9.0-alpha |
| `docs/080-pictures` | `eab7e4d3f370b6d43ec6748477a27101c8a36c13` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `1786dc3ee8fcded6199d81a5c7f82161b06e4bac` | ancestor of refs/heads/main |
| `mod082-pass` | `87c443039ec4832d1e4ceca252ad22ac1b6c4ba8` | ancestor of refs/heads/main |
| `revert-api6-until-modules` | `ef4c36cd08d6d3b0cd44b85723c72ab709ee93b7` | ancestor of refs/heads/v0.9.0-alpha |
| `sec/plain-text-fuzz` | `28caaed5d153833ea1d9b5c87162a895a5f30219` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `deec1cc7430fac432e8aadb951e818fa614cdb62` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `deec1cc7430fac432e8aadb951e818fa614cdb62` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `6aceb123a9a2467a54d25cc14d150364979eb551` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `2b9abb50bef9506ce9aff0d178b175c046934579` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.4-alpha` | `2b9abb50bef9506ce9aff0d178b175c046934579` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.5-alpha` | `2b9abb50bef9506ce9aff0d178b175c046934579` | ancestor of refs/heads/v0.9.0-alpha |
| `w1/api6` | `52e12aeef65abf99590d72b400a0aadf608f74c8` | ancestor of refs/heads/v0.9.0-alpha |
| `w1/api6-again` | `eb21b8d6377dd804d09c7e46934f5ca2ec917fd8` | ancestor of refs/heads/v0.9.0-alpha |
| `windows-pass` | `da0bc4d09f9a58be33c938f03a5cfa09fccca34e` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyModuleCatalog</b>: 13 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `docs-090/readme` | `738a599f8d62c969a4e3b4e4c24b646d7f6c192a` | ancestor of refs/heads/v0.9.0-alpha |
| `docs/080-pictures` | `0fd43d865ce11416c688756d0196d7a92c50a323` | ancestor of refs/heads/v0.9.0-alpha |
| `mac-start-here-readme` | `3b924c377b04495bb6750e32f9388636d98529a3` | ancestor of refs/heads/v0.9.0-alpha |
| `site-build-on-release` | `ed348ac2f84e331380ecb6af54f6462ac6d9bcc9` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.0-alpha` | `f788ef63fca4434a33f9a268f677adabedbd3695` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.1-alpha` | `f788ef63fca4434a33f9a268f677adabedbd3695` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.2-alpha` | `061aad50bdbf7e4c1f6820b0bd41bdfd01b266bb` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.3-alpha` | `d871f31d6e27133dd7ab5333d7de42751c3ffe97` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.4-alpha` | `d871f31d6e27133dd7ab5333d7de42751c3ffe97` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.5-alpha` | `d871f31d6e27133dd7ab5333d7de42751c3ffe97` | ancestor of refs/heads/v0.9.0-alpha |
| `w1/check-api-6` | `0bfa32bd2a4cdc03b08960121d845f7132848a2c` | ancestor of refs/heads/v0.9.0-alpha |
| `w1/main-tool-060` | `fb43a36d6bd4c00157aaa76621272e9c3d91dd49` | ancestor of refs/heads/main |
| `w1/tool-060` | `3b4642e10a609b4bd7754708760f2fd39eab8cab` | ancestor of refs/heads/v0.9.0-alpha |

</details>

<details><summary><b>WittyPDF</b>: 16 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `025da8e04d000f826b72a90bf1dbac5656aaf737` | ancestor of refs/heads/main |
| `deps-083` | `24bcd775f2451bc37c746fc99c0c9c36ff241a1d` | ancestor of refs/heads/main |
| `docs-090/readme` | `b83876dc13e82e65f6324620c62137a05ba99703` | ancestor of refs/heads/main |
| `docs/080-pictures` | `37a3457a5333e67afe6ae45b79993cedcb7ffccf` | ancestor of refs/heads/main |
| `fix/pdfjs-6.5` | `6101922d2e6b0a4e82e2b8bebf93d82091dc975a` | ancestor of refs/heads/main |
| `m10/panel-keys` | `8b4ab52492d0b013341f435cdfe0eaafbc23f141` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `d05be3e481c8581255f679e408a3a35a41a2bc72` | ancestor of refs/heads/main |
| `mod082-pass` | `eff9c2090a74a9f65c3bf17c021caf9306fa2f08` | ancestor of refs/heads/main |
| `sec/pdf-no-eval` | `bfea6ba98e1aa473aef4133fbd0b5b5e52863b8c` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `18d4c7ee3c3f7902c99005b97ec91b513ef787ef` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `18d4c7ee3c3f7902c99005b97ec91b513ef787ef` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `a95f30584eec6a09baabe6731a0704f6cefbb776` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `46e45624a95f42530c9baeee4820cdf77ed8051c` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `46e45624a95f42530c9baeee4820cdf77ed8051c` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `025da8e04d000f826b72a90bf1dbac5656aaf737` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `acf126c2a2266b186f07b7fdcf21522438eb7354` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyPhotos</b>: 17 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `d5cda8908c2ecc11d90943cb226423f75597ad80` | ancestor of refs/heads/main |
| `dependabot/go_modules/github.com/wittywilla/wittymodule-0.5.5` | `8f1c55e7930bd5b56530b6991bb3576dc40a9a98` | patches in refs/heads/main |
| `dependabot/npm_and_yarn/react-router-dom-7.18.6` | `59c712aa519b48dcf19b9895d6c1714abff1d667` | patches in refs/heads/main |
| `deps-083` | `2226a1231d7203ffa2b120343b0b3d0b4232d277` | ancestor of refs/heads/main |
| `docs-090/readme` | `5779989d5c89bf9c2417af6d427de6915a15c698` | ancestor of refs/heads/main |
| `docs/080-pictures` | `99c9bfe364d4437d401b5c9494ee1fd22af3b4b0` | ancestor of refs/heads/main |
| `m10/photos-viewer` | `992648704117c22a48e4755aa164d4c44b4920de` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `060ee62f932974830abd990e0e5394c534b67cb4` | ancestor of refs/heads/main |
| `mod082-pass` | `bd500912dbe32fed26b975a919456176d2835373` | ancestor of refs/heads/main |
| `ui-audit-085` | `0033737adba587ca9a2ff43c6f39c68b81c6fbf0` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `ff38fd97d9012eb21decae97129d22338fe1df9b` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `ff38fd97d9012eb21decae97129d22338fe1df9b` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `13d360b8c25b16e0c64b9b9e455d8ec7b4865679` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `5b01bd4b7bbbb5d56fd65880e841c22b5e1159ef` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `aeb23891df115e1f6dce6af5db967b89d48c99a4` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `d5cda8908c2ecc11d90943cb226423f75597ad80` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `9f7c67f8b5df2f42f66d64b4ee1e7161372d8541` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyPlay</b>: 72 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `f60abd19819a18fdbecccb926fed5939e71a3f86` | contained in tag v0.7.24 |
| `470-studio-phone-rows` | `9d493603adb22f837660ef0886457b30c7534f3f` | ancestor of refs/heads/main |
| `59-all-games-views` | `0dd2f33594bb84dcb20f59b48321d548f15f6e72` | ancestor of refs/heads/main |
| `61-photo-cutout` | `444562d4dcd4aa0d02c40d63b8619882cc4ef958` | ancestor of refs/heads/main |
| `63-wii-pointer` | `8b70c7f78e174d52cc22f5a02ee8522b970b92d0` | ancestor of refs/heads/main |
| `66-controller-screen` | `efdda514e796a2193ef318c283e85b1d8d74062c` | ancestor of refs/heads/main |
| `68-gpu-games-speed` | `36da1be12a3e1b073d16c72c6c26853cf5ce6542` | ancestor of refs/heads/main |
| `70-relay-unwatched-windows` | `73ef0fc3df8fb53a6e92b45f0191a079d87bfe03` | ancestor of refs/heads/main |
| `72-vulkan` | `6d18326c068f4997da6d5227a53ccb4a188ccefb` | ancestor of refs/heads/main |
| `74-gpu-nv12` | `39ec79d2b879a0c3bf25068766e902f1610091f8` | ancestor of refs/heads/main |
| `75-wittyplay-package` | `666808df232338a3e81a17cd9a12936b2729bbbe` | ancestor of refs/heads/main |
| `76-core-fixes` | `ee2a47d16eaa2661559c7e4ed3420f8340ddc23c` | ancestor of refs/heads/main |
| `78-performance-profiles` | `86d713f8153e368fc52cd9e079eb55a6024e30a2` | ancestor of refs/heads/main |
| `81-tv-levels` | `8305d3fd2fa707081ef28777535192a89358eb39` | ancestor of refs/heads/main |
| `84-vulkan-cores` | `98ff1049828d323275e3b0d69fc7e995d5ea3bc4` | ancestor of refs/heads/main |
| `85-wittyplay-pictures-versions` | `c96be8b360826d6de54b013f23c8fdc8f3b33be3` | ancestor of refs/heads/main |
| `94-first-open` | `b674ffb85efcf18554f34d2e4245e3e45dfcead8` | ancestor of refs/heads/main |
| `align-085` | `b3c18404737d9b3c617580f56c15d24725d7f2a8` | ancestor of refs/heads/main |
| `controllers-nav-086` | `a1b100e065ca5222b2e7917ffa5bb8c41c161c11` | ancestor of refs/heads/main |
| `dependabot/go_modules/github.com/pion/ice/v4-4.4.9` | `6a5b62de1c2cf521e418074c712797b28238e5cb` | patches in refs/heads/main |
| `dependabot/go_modules/golang.org/x/sys-0.50.0` | `369a6508332d1e2cbea8bca2d60889e90777097a` | patches in refs/heads/main |
| `deps-083` | `377fe1520a304767bd39e0e9fa1b2cbd6449dfce` | ancestor of refs/heads/main |
| `docs-090/picture` | `f5ad9ae1af7c4fb60cf60228362aa0567f09c75c` | ancestor of refs/heads/main |
| `docs-090/readme` | `12c543f5244733e3ceb7eff42fb2dde5c79ac149` | ancestor of refs/heads/main |
| `docs/080-pictures` | `ff5e4b2a9b2801911c8d78b24882e45668889999` | ancestor of refs/heads/main |
| `docs/081-pictures` | `b0679b8fd9357cc67e2c9b9d0c7d5d4c463e8df4` | ancestor of refs/heads/main |
| `fix/553-games-waiting` | `f768b3e31701eaa620827c61cd89835b88ca4a2e` | ancestor of refs/heads/main |
| `fix/88-scan-progress` | `d8197c0b439cf014233cd3bca976ba59cd8b5bd3` | ancestor of refs/heads/main |
| `fix/console-library` | `810bc2daeded7d7adf13edbcfa1d466beeed7f30` | ancestor of refs/heads/main |
| `fix/deps-vuln` | `a27dbf5dfffb162dabd28f763f65a8ef53c8463e` | ancestor of refs/heads/main |
| `fix/desktop-scale` | `581588255a1c547cfda5b48a9e3fc47158f47ea0` | patches in refs/heads/main |
| `fix/docker-stream` | `91fc838bd4ebe42df45a4fcf0b74b8aabd8a1efe` | patches in refs/heads/main |
| `fix/games-tv-button` | `83165ccb31552b567f17fc0a947c25949268a1f8` | ancestor of refs/heads/main |
| `fix/gpic-choice-contrast` | `d72bfb088112faff7ccfb3dd70cd61a3dbabbd02` | ancestor of refs/heads/main |
| `fix/hello-after-binary` | `620926048159182cb29b23db962facadeed775bc` | ancestor of refs/heads/main |
| `fix/igpu-docker` | `e56043a93d788c21b5bb07434c12ad62a46e7f4b` | ancestor of refs/heads/main |
| `fix/libdragon-needs-vulkan` | `3665fbf98691065ab3a3422be4165cc81cf4e2d8` | ancestor of refs/heads/main |
| `fix/n64-homebrew-and-phone-panel` | `46587d7b1edf6ea907c8db65f57eaadd6b7887a3` | ancestor of refs/heads/main |
| `fix/pointer-chooses` | `4cceecfd7afa714605ff0c0a73e2ac1b831c7784` | ancestor of refs/heads/main |
| `fix/pointer-picker-menu` | `425eede28c0ceb6b326d8bbed738abd49df78a83` | ancestor of refs/heads/main |
| `fix/probe-gpu-exit` | `035e1a9b01a3612ce766a8dd3f49d9a0fc5de3a9` | ancestor of refs/heads/main |
| `fix/setup-games-step` | `2ef50a52102f90c66bac4712119cf62294bc98f4` | ancestor of refs/heads/main |
| `fix/stream-origin` | `913fbb06107844bdf1a11dd4881e8846b9460203` | ancestor of refs/heads/main |
| `kyoto-label` | `1f80fa6c733b3129173e53f4817deabb8c9e7ce8` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `b6b5c333201009495b7e1a2f52d429dbba358c8a` | ancestor of refs/heads/main |
| `mod082-pass` | `eb82e995a287c389548dfaa1defc0ba4294d9d7b` | ancestor of refs/heads/main |
| `modrev/wplay-090` | `0a5ef16fb666617091b1f75606a821dfea7c0a8a` | ancestor of refs/heads/main |
| `refresh-090/all` | `c6b3b945b8d21aceecf6d4dd9f98a7bbf3693936` | ancestor of refs/heads/main |
| `refresh-090/diag-host` | `db7649a179d90b6c80176a32ab6baadb82bce516` | ancestor of refs/heads/main |
| `refresh-090/emu-encoder-auto` | `ec4f5053f461c206feeb6c574087c3854b81bb03` | ancestor of refs/heads/main |
| `refresh-090/esc-goes-back` | `b7cb5af9e6ede6903f6d4b0d0f777008c8a9aaf9` | ancestor of refs/heads/main |
| `refresh-090/file-editor-controls` | `c4d2b1448fcf3566632ab74b9c09ba0f8d203ef9` | ancestor of refs/heads/main |
| `refresh-090/hw-auto` | `f56100f7758e7bb22b7dacd1c2ae0a448aa99be8` | ancestor of refs/heads/main |
| `refresh-090/nfo-title-rescan` | `07662025c3102543356414d34f54a482d4092d5a` | ancestor of refs/heads/main |
| `refresh-090/old-gamepad-map` | `7bcc11c1039ab24696d0878162e80878f1618aaa` | ancestor of refs/heads/main |
| `refresh-090/play-words` | `a96053d799c45ffadcdf3ca2430925ed4ced7215` | ancestor of refs/heads/main |
| `refresh-090/psp-homebrew-id` | `46afc20380724f8e85ff33a23bf2bca28a41bf50` | ancestor of refs/heads/main |
| `refresh-090/readme-windows` | `7b9f0f4ce854c5fdd3f92e0c9d58a69cf80ae74d` | ancestor of refs/heads/main |
| `refresh-090/touch-44` | `dd10493a16048c6ddbeb8cf53ce943491e041e62` | ancestor of refs/heads/main |
| `refresh-090/win-label` | `fbd5a27158ef1520825909213b7a04ce92436d8d` | ancestor of refs/heads/main |
| `refresh-090/ws-small` | `724e4cdb416f54cfb6742eb7cd1bd965429856da` | ancestor of refs/heads/main |
| `sec/input-fuzz` | `c5cd57eedc421c67de7f489b6bdc66420f6cd9c5` | ancestor of refs/heads/main |
| `settings-shell-086` | `db35994c8695996ca4f9ed2e1b46f98bce7d8273` | ancestor of refs/heads/main |
| `ui-audit-085` | `b735d8ce8ab65707b65bc1e1daed565edc8a087a` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `815f8516618b9fd89fc52fbcfc5bc8b95627f2d8` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `06b7cfc0a01796b2aab4cf946f093297c3017f85` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `b51d9f9d4c1716a9b1d08651f055e2de8e2c8edc` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `6d48077a2177761a8b04f09bb22b81f2fb4aad2b` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `3012cf41bd070783371e4bd3e555576affc8d518` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `06c4cd1c9a4a8a200c7e11db6bd42f57753aaed1` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `145e1d32225f396a071d2d9dc24a2d0dda01734d` | ancestor of refs/heads/main |
| `windows-pass` | `4fcf4e275a63e057c66c95a2d9b100679a557d00` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyReader</b>: 14 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `dependabot/npm_and_yarn/vite-8.3.8` | `f7a52c4d14ed3e562afe32d114b8d19dcdaa1063` | patches in refs/heads/v0.9.0-alpha |
| `dependabot/npm_and_yarn/vitejs/plugin-react-6.3.0` | `ba786fb018532731fc2a084b700605c06f09c7d6` | stale (unmerged, older than 7 days) |
| `dependabot/npm_and_yarn/wittywilla/wittyebook-2dd5003` | `20b6e2cfdc9d61ab610067242b5dd451a607aaf8` | patches in refs/heads/v0.9.0-alpha |
| `deps-083` | `51a8cb9f25b21ee7c243d924e32a764f4871e4e2` | ancestor of refs/heads/v0.9.0-alpha |
| `docs-090/docs` | `3a9586bdfcca21f37103aa5481b81b52ae8f5fda` | ancestor of refs/heads/v0.9.0-alpha |
| `mac-start-here-readme` | `d55cb2ba0ef303a9aa43e29686705aedd5191d67` | ancestor of refs/heads/v0.9.0-alpha |
| `release-ready` | `155e233d8a9a3f3900ca3ea60605dccb4c94bdf7` | ancestor of refs/heads/main |
| `site-build-on-release` | `d44ac068d7a02911dae3759e9e87abd95c28f474` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.0-alpha` | `a963c7bef011c5492d232a71fe5d4de8ef80984b` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.1-alpha` | `a963c7bef011c5492d232a71fe5d4de8ef80984b` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.2-alpha` | `669f3be365817863b3374bd21f31fa1b72b34872` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.3-alpha` | `b157e75f266cc7323b7bf9b54fc2c26a4fea5d59` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.4-alpha` | `b157e75f266cc7323b7bf9b54fc2c26a4fea5d59` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.5-alpha` | `b157e75f266cc7323b7bf9b54fc2c26a4fea5d59` | ancestor of refs/heads/v0.9.0-alpha |

</details>

<details><summary><b>WittyRelay</b>: 17 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `1-release-on-tags` | `5b2429d90da448af1169128cf393db0600e1738c` | PR #2 merged |
| `3-web-ui` | `f57ed7c03ea530c6ad2410cedd8616081b06bac2` | PR #5 merged |
| `admin-words-090` | `be6e9e40879d2e4ece0b7f8caecba7a58526b3be` | ancestor of refs/heads/v0.9.0-alpha |
| `align-085` | `c2213613cd12764dbd7498681f6d4afaeded057f` | ancestor of refs/heads/v0.9.0-alpha |
| `deps-083` | `bf747df345393357ed552380087809e0fff87061` | ancestor of refs/heads/main |
| `docs-090/relay-docs` | `fbb974f2ec77d53b2cf89718ab4706f76e7a4e8a` | ancestor of refs/heads/v0.9.0-alpha |
| `mac-start-here-readme` | `76cd199b816f16327693b684eb02847cb6e49552` | PR #4 merged |
| `p2p-harden-082` | `4d8e8c3265e0496d90be19dc351ab54767f8732b` | PR #6 merged |
| `relay-live-health` | `714e9e59504b0cb7452ebe137036073313b563a4` | PR #9 merged |
| `relay-ws-085` | `013551446426703c50e820f8a993ad7f960ef595` | ancestor of refs/heads/v0.9.0-alpha |
| `release-tags` | `1516acc32830f76d720ba8d660809da62c186247` | ancestor of refs/heads/main |
| `retry-after-030` | `782436639b568fafb123516d23ce0afc35e29b19` | ancestor of refs/heads/v0.9.0-alpha |
| `sec/relay-limits` | `aaea0fb92fd5a9621e79cee2d9898080007e0df3` | PR #3 merged |
| `standalone-pages` | `935e838db8ae5a81aca28a1065f29fd48a542461` | ancestor of refs/heads/main |
| `tests-loopback-090` | `3b0850f365aa10c7c3bd722bd11f7c51c0a04f81` | ancestor of refs/heads/v0.9.0-alpha |
| `v0.8.4-alpha` | `1389d8dbaa3520612190a25ac0f353ef43226ad1` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `9efbaaf273c2a1101b6c8a71a98fb885d10a45a8` | ancestor of refs/heads/v0.9.0-alpha |

</details>

<details><summary><b>WittyRigs</b>: 15 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `e6399234d0ff32649e673e125e81a7945180a210` | ancestor of refs/heads/main |
| `deps-083` | `d22883e6bfb03ed9de6a74f881382e4c99bd3ad7` | ancestor of refs/heads/main |
| `docs-090/readme` | `cfba86fdea344c035b9112951ce117dcc78f2a25` | ancestor of refs/heads/main |
| `docs/080-pictures` | `693103d2b56646afcbfcc5d671d21b46f95201d6` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `456d48e485d029127f493e886f6e5042a263dce0` | ancestor of refs/heads/main |
| `mod082-pass` | `7ea01721823896c456d8d13755db0c55d1d3efda` | ancestor of refs/heads/main |
| `modrev/rigs-090` | `34f8c837025fd8fa055c7fd08852e2c246b65504` | ancestor of refs/heads/main |
| `ui-audit-085` | `a4a0500974398db914bae259e4ca62f3a37ffba1` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `27177b83b735f1ca97c298eb7ccdd182859a590f` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `27177b83b735f1ca97c298eb7ccdd182859a590f` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `c116b07880ee763bba46a63ef16421918b9837a9` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `33503ec265393e553a81fe350654311e7e66bf03` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `33503ec265393e553a81fe350654311e7e66bf03` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `e6399234d0ff32649e673e125e81a7945180a210` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `545d35d1e32eb644bd289a6a11af59a6acd49daa` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyStats</b>: 14 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `0f9a2ebbe0f1823ee9df45f51ebb9f849fcbaa73` | ancestor of refs/heads/main |
| `deps-083` | `ca1eab972c88cf0494e64deb337e6b68acde066d` | ancestor of refs/heads/main |
| `docs-090/readme` | `e5fab22b6fea6d6c6b9a2fcbf55bb8934e1c4902` | ancestor of refs/heads/main |
| `docs/080-pictures-2` | `f09365d678be98463f30103d24ba663d698f026a` | ancestor of refs/heads/main |
| `fix/553-stats-collecting` | `2b2edf4e60bacbbc2c454a79743a4a116c9b12a6` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `bd4908173664defa59c95344af69381a90490d82` | ancestor of refs/heads/main |
| `modrev/stats-090` | `e7a05ba46234dfa48d98a181efb273e1aa45ce60` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `5b11125db5efb99b79b520192eadcd7fd450c205` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `5b11125db5efb99b79b520192eadcd7fd450c205` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `8543be3a0811ca792401a316459a91a650cfa5bc` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `0f9a2ebbe0f1823ee9df45f51ebb9f849fcbaa73` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `0f9a2ebbe0f1823ee9df45f51ebb9f849fcbaa73` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `0f9a2ebbe0f1823ee9df45f51ebb9f849fcbaa73` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `d1ad4db8c1023543d7f21fa27b175cff544bcec8` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyTuner</b>: 22 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `64228854436e2f3dc491933881a8d6e2e0dd8902` | ancestor of refs/heads/main |
| `12-web-api-paths` | `2f303dc18c80916fdb7ab42fedc84fe7a0af0236` | ancestor of refs/heads/main |
| `14-setup-step-paths-guard` | `c630bc930cb73aeec33df740956602d3e44feb48` | ancestor of refs/heads/main |
| `16-probe-timeout-message` | `e308941e3da29981cd735789d1c5ea347074feb1` | ancestor of refs/heads/main |
| `18-iptv-live-tv` | `6f763a1e0498201bb6a165599309e9a0f2754ea1` | ancestor of refs/heads/main |
| `dependabot/github_actions/actions/setup-go-7.1.0` | `895003282e002f31be0fc4842abfd163a7c7c761` | patches in refs/heads/main |
| `deps-083` | `3e37819e7a4843c578200c690fc9f0a8d26a7852` | ancestor of refs/heads/main |
| `docs-090/readme` | `380fdb4c67f7e37734b93dc799bf7ba903124bd9` | ancestor of refs/heads/main |
| `docs/080-pictures` | `77fb61900556f0b08fa58436d1fdc861eaa8f751` | ancestor of refs/heads/main |
| `hdhr-network-tuners` | `c4ec85ea8ffa9fd5358794107bd8563c11dcaace` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `cb3b4ef5417e1bfda3cf67b528404c872bdbfa17` | ancestor of refs/heads/main |
| `mod082-pass` | `e6db9f295c947c2ea20be1b51719e9244b49a887` | ancestor of refs/heads/main |
| `modrev/tuner-090` | `69cb07218f89e9df6188cd0fbe3744004b71d18f` | ancestor of refs/heads/main |
| `readability-081` | `5d1d3aba89dafb83341679de18be2d618de74484` | ancestor of refs/heads/main |
| `sec/parser-fuzz` | `06f7b8c6515f59875855c195de77d7fcf71b05ec` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `f3074d144ceeb96fa428b60959848b3151ddc67c` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `84e8c7eeaf69273c9303a2037e9dbc7ee0a07cd6` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `ed5a61d9ad2fda6385285c0eded6a660e8f04b48` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `64228854436e2f3dc491933881a8d6e2e0dd8902` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `64228854436e2f3dc491933881a8d6e2e0dd8902` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `64228854436e2f3dc491933881a8d6e2e0dd8902` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `61ea582f18f3fca4c92ab7f6af5286efc839db12` | ancestor of refs/heads/main |

</details>

<details><summary><b>WittyVisualizer</b>: 14 deleted</summary>

| Branch | Last SHA | Why |
|---|---|---|
| `0.8` | `b99a10de95099c5d39827f198985f0467d410b74` | ancestor of refs/heads/main |
| `deps-083` | `1e7dce69f2b120dd03d08bee4fbd7a350cabd9b9` | ancestor of refs/heads/main |
| `docs-090/readme` | `6a1a9541e7d2decac316615e6693ee6842e09467` | ancestor of refs/heads/main |
| `docs/080-pictures-2` | `cb8e5047392a2b2499f70235e9eede41290628bb` | ancestor of refs/heads/main |
| `mac-start-here-readme` | `f43aa39269f8050c6afb11c8050091f92c2ec748` | ancestor of refs/heads/main |
| `mod082-pass` | `c81793c08f8bbca3bccf48aca3d2466eb6e67bae` | ancestor of refs/heads/main |
| `modrev/visualizer-090` | `ccdb7d4a093f2861279e7728e0cc540e3a0b5408` | ancestor of refs/heads/main |
| `v0.8.0-alpha` | `0ba8df36472e45f4487db8b64798f3679c389a48` | ancestor of refs/heads/main |
| `v0.8.1-alpha` | `0ba8df36472e45f4487db8b64798f3679c389a48` | ancestor of refs/heads/main |
| `v0.8.2-alpha` | `d83322cdbea97a9b83bb7f92d958ebc783760de8` | ancestor of refs/heads/main |
| `v0.8.3-alpha` | `b99a10de95099c5d39827f198985f0467d410b74` | ancestor of refs/heads/main |
| `v0.8.4-alpha` | `b99a10de95099c5d39827f198985f0467d410b74` | ancestor of refs/heads/main |
| `v0.8.5-alpha` | `b99a10de95099c5d39827f198985f0467d410b74` | ancestor of refs/heads/main |
| `w1/made-for-0.9` | `01ed12bbe5ec2b4bb8eaa97ab58a377a43de7a04` | ancestor of refs/heads/main |

</details>

## Held branches (not deleted; need an owner decision)

These hold screenshots that PR and issue text link to by branch URL, or are linked from docs. Deleting them would break the images. Move the images into the repo or release assets first, then delete.

- **WittyMediaClient** (4): `apple-081-ui`, `atv-wittytv-screenshots`, `clients-081-parity`, `pr-shots-60`
- **WittyMediaServer** (29): `507-setup-rework`, `570-mac-start-here`, `72-updates-shots`, `83-ui-hunt-shots`, `90-web-perf-shots`, `disc-remote-shots`, `mac-followups-081`, `pr-shots-18`, `pr-shots-402`, `pr-shots-404`, `pr-shots-419`, `pr-shots-423`, `pr-shots-426`, `pr-shots-428`, `pr-shots-457`, `pr-shots-463`, `pr-shots-465`, `pr-shots-469`, `pr-shots-471`, `pr-shots-472`, `pr-shots-507`, `pr-shots-558`, `pr-shots-679`, `pr-shots-71`, `pr-shots-765`, `pr-shots-touch-090`, `pr-shots-w3-oobe-090`, `pr-shots-w6-090`, `shots/150-port-setting`

## After the cleanup (2026-12-15)

| Repo | Branches left |
|---|---|
| WittyBluray | 8 |
| WittyCD | 10 |
| WittyComics | 9 |
| WittyCouch | 15 |
| WittyCouchHost | 5 |
| WittyDVD | 7 |
| WittyDisc | 10 |
| WittyEbook | 9 |
| WittyInk | 7 |
| WittyIntegratedFileBrowser | 9 |
| WittyMediaClient | 25 |
| WittyMediaPlayer | 3 |
| WittyMediaRemoteMedia | 4 |
| WittyMediaServer | 60 |
| WittyMediaServer.com | 5 |
| WittyModule | 10 |
| WittyModuleCatalog | 5 |
| WittyPDF | 9 |
| WittyPhotos | 10 |
| WittyPlay | 15 |
| WittyReader | 12 |
| WittyRelay | 5 |
| WittyRigs | 12 |
| WittyStats | 8 |
| WittyTuner | 12 |
| WittyVisualizer | 9 |

What remains is the default branch, `v0.9.0-alpha`, branches with live PRs, the `v0.8.5-alpha` PR base (server #966/#1027, client #242), the held screenshot branches, `chore/community-files` and `live` on the website repo.

## Community files

One PR per repo, created through the API against the branch the repo's open PRs target (no clones): [WittyBluray](https://github.com/wittywilla/WittyBluray/pull/43), [WittyCD](https://github.com/wittywilla/WittyCD/pull/38), [WittyComics](https://github.com/wittywilla/WittyComics/pull/34), [WittyCouch](https://github.com/wittywilla/WittyCouch/pull/50), [WittyCouchHost](https://github.com/wittywilla/WittyCouchHost/pull/24), [WittyDVD](https://github.com/wittywilla/WittyDVD/pull/38), [WittyDisc](https://github.com/wittywilla/WittyDisc/pull/41), [WittyEbook](https://github.com/wittywilla/WittyEbook/pull/39), [WittyInk](https://github.com/wittywilla/WittyInk/pull/32), [WittyIntegratedFileBrowser](https://github.com/wittywilla/WittyIntegratedFileBrowser/pull/62), [WittyMediaClient](https://github.com/wittywilla/WittyMediaClient/pull/276), [WittyMediaPlayer](https://github.com/wittywilla/WittyMediaPlayer/pull/35), [WittyMediaRemoteMedia](https://github.com/wittywilla/WittyMediaRemoteMedia/pull/10), [WittyMediaServer](https://github.com/wittywilla/WittyMediaServer/pull/1091), [WittyMediaServer.com](https://github.com/wittywilla/WittyMediaServer.com/pull/69), [WittyModule](https://github.com/wittywilla/WittyModule/pull/38), [WittyModuleCatalog](https://github.com/wittywilla/WittyModuleCatalog/pull/27), [WittyPDF](https://github.com/wittywilla/WittyPDF/pull/38), [WittyPhotos](https://github.com/wittywilla/WittyPhotos/pull/44), [WittyPlay](https://github.com/wittywilla/WittyPlay/pull/191), [WittyReader](https://github.com/wittywilla/WittyReader/pull/58), [WittyRelay](https://github.com/wittywilla/WittyRelay/pull/31), [WittyRigs](https://github.com/wittywilla/WittyRigs/pull/40), [WittyTuner](https://github.com/wittywilla/WittyTuner/pull/56), [WittyVisualizer](https://github.com/wittywilla/WittyVisualizer/pull/34).

They add (never overwrite) `.github/ISSUE_TEMPLATE/{bug,config}.yml`, `PULL_REQUEST_TEMPLATE.md`, `CODEOWNERS`, `SECURITY.md`, `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`; WittyMediaRemoteMedia also gets its missing `LICENSE`. WittyModule's PR also adds the shared set as `kit/templates/community/`. Dependabot config, LICENSE and NOTICE already exist everywhere else. Labels: the standard set was applied to every repo (`REPO-CLEANUP-scripts/labels.sh`).

## Deferred until 0.9.5-alpha ships

Scripts are in `scripts/`, not yet run. Order: `channels.sh`, then `workflows.sh`, then `settings.sh`.

1. `channels.sh [--dry]`: creates `testing` and `nightly` at the tip of `v0.9.0-alpha`; retargets open PRs (base `v0.9.0-alpha`, `v0.8.5-alpha` or the old default) to **`testing`**; renames `v0.9.0-alpha` to `alpha` and makes it the default (the rename also ends the clash with the tag of the same name); adds three rulesets: *testing* (PR required, squash only, linear history, no force-push, no deletion), *nightly and alpha* (PR required, merge commit only, no force-push, no deletion), *beta and stable* (no updates, no force-push, no deletion). `CHECKS=test` adds the required status check (the module CI job is named `test`); it is empty by default so a wrong name cannot block every merge. `DELETE_OLD=1` also removes `main`/`master`, which holds commits `v0.9.0-alpha` lacks. A PR whose head is the work branch itself (a release PR) is reported, not retargeted. Skips WittyMediaServer.com, WittyModuleCatalog (both deploy from `main`) and WittyMediaRemoteMedia (design only).
2. `workflows.sh [--dry]`: one PR per repo into `testing`. Every `branches: [...]` list naming `main`, `master` or `v0.*` becomes `[testing, nightly, alpha]`; `tag.yml` releases from `alpha` by default; `nightly.yml` (a nightly schedule that starts `ci.yml` on the `nightly` branch) is added. These are the edits WittyModule's kit now generates (WittyModule PR `chore/channel-templates`, which also renders `nightly.yml` from `module-kit.sh`). **Check by hand afterwards** in the server: `release-tracking.yml` filters on `v[0-9]*` branches, and `pairing-lab.yml` runs its nightly on "the newest release branch"; both assume the old branch names.
3. `settings.sh`: delete head branch on merge; squash and merge commits on (the rulesets pick which applies where), rebase off, PR title as the commit title, no wiki or projects, Dependabot alerts and security updates. Held because delete-on-merge would delete `v0.9.0-alpha` when it is merged into the default branch.
4. `RELEASE-CHANNELS.md` in every repo already describes the new model; it is part of each repo's community-files PR.
5. The nightly run only starts the checks. Publishing a rolling `nightly` pre-release with built packages needs the build job in `release.yml` split from tagging, which nobody has done yet. Add required status checks to the rulesets (`CHECKS=...`) once `workflows.sh` has landed everywhere.
6. The existing tag rulesets stay. WittyModuleCatalog's differs (one combined rule with an admin bypass) and could be aligned.

## Branches that must survive any cleanup

- WittyMediaServer `rust-server-0.10`: the new Rust server (draft PR #1093 into `independent-modules`), kept until 0.10.0-alpha's stage 1 is done. To move its PR to `testing` once that is in use: `gh pr edit 1093 -R wittywilla/WittyMediaServer --base testing`, or run `channels.sh` with `EXTRA_BASES=independent-modules`. Its `rust.yml` already runs on `testing`, `nightly` and `alpha`, so `workflows.sh` leaves it alone.
- WittyMediaClient `rust-rebuild`: the Rust rebuild for 0.10.0-alpha, created after the cleanup began (owner session request). Not in the deleted list; the deletion script only touches branches in the 2026-12-15 inventory, so it was never at risk. Keep it out of any later sweep.

## Windows handoff

For resuming this work from the owner's Windows machine. Everything here is plain `gh` and `git`; nothing needs the Mac except the backups.

**Where things are.** These files live in WittyMediaServer on branch `repo-cleanup`, under `docs/plans/repo-cleanup/` (`REPO-CLEANUP.md` and `scripts/`). The scripts were written for the Mac; they work unchanged in Git Bash or WSL.

**What is done (2026-12-15).**
- All 26 `Witty*` repos were mirrored and bundled before any deletion.
- 963 merged or stale branches were deleted (every one is listed above with its last SHA). Branches with open PRs, the default branches, `v0.9.0-alpha`, `v0.8.5-alpha` (still a PR base) and 33 screenshot branches linked from PR text were kept.
- Blank `beta` and `stable` branches (README only) exist in every repo.
- Each repo's community-files PR also updates `RELEASE-CHANNELS.md` for the testing, nightly, alpha model. WittyModule has a second PR, `chore/channel-templates`, changing the kit's `ci.yml`, `tag.yml`, `module-kit.sh` and adding `nightly.yml`.
- The standard label set is applied everywhere, and one "community health files" PR (`chore/community-files`) is open in every repo for you to review and merge.

**What is held until 0.9.5-alpha is released** (do not run before the coordinator says it is out):
See "Deferred until 0.9.5-alpha ships" above for exactly what `channels.sh`, `workflows.sh` and `settings.sh` do and the order to run them in (channels, then workflows, then settings).

**Running the scripts from Windows.**
1. Install [GitHub CLI](https://cli.github.com/) and Git for Windows (Git Bash), or use WSL with `gh` installed.
2. Sign in as the owner with the scopes this needs: `gh auth login`, then `gh auth refresh -h github.com -s repo,workflow,read:org`. Admin rights on the repos are required for settings and rulesets. `delete_repo` is never needed and must not be granted.
3. Check out the branch (`git fetch origin repo-cleanup`, then `git switch repo-cleanup`) and run from Git Bash or WSL:

```bash
cd docs/plans/repo-cleanup/scripts
./channels.sh --dry          # shows every step without changing anything
./channels.sh WittyStats     # try one repo first
./channels.sh                # then all
./workflows.sh WittyStats    # PR into testing; check it, then all
./workflows.sh
./settings.sh WittyStats
./settings.sh
```

In Git Bash the files must keep Unix line endings (`git config core.autocrlf input` before checking out), or bash fails with `\r` errors.

**Backups.** They stay on the Mac's STUFF drive, in `/Volumes/STUFF/WittyDev/repo-backups/`: `<repo>.git` (bare mirror of all branches, tags and `refs/pull/*`) and `<repo>.bundle`. To restore a branch, find its last SHA in the deleted-branches table above and, on the Mac (or anywhere the drive is mounted):

```bash
git -C /Volumes/STUFF/WittyDev/repo-backups/<repo>.git push https://github.com/wittywilla/<repo>.git <sha>:refs/heads/<branch>
```

From another machine, copy the `.bundle` and restore with `git clone <repo>.bundle <dir>`, then push the branch you need from there (`git push <url> <sha>:refs/heads/<branch>`). A bundle is one file, so copying it over is easier than the mirror folder, and exFAT is why the mirror has no symlinks or executable bits: treat the backups as data, not as a place to build.

## Screenshot branches moved (2026-12-15)

30 branches whose images were linked from merged or closed PRs/issues were deleted after their 496 files were uploaded as release assets of WittyMediaRemoteMedia (`screenshots-WittyMediaServer`, `screenshots-WittyMediaClient`; that repo has no workflows or updater, unlike the server, where a release would trigger `release-tracking.yml` and be read by the updater) and the links in 45 PR/issue/comment bodies rewritten. Original bodies are saved in `/Volumes/STUFF/WittyDev/repo-backups/pr-body-originals/`. Still held because an open PR/issue links to them: `apple-081-ui`, `clients-081-parity` (client) and `mac-followups-081` (server). Delete them once those close.

## The switch (2026-12-16, after 0.9.5-alpha)

Done:
- A fresh backup of every branch was fetched into each mirror as `refs/backup-2026-12-16/heads/*` (and tags as `refs/backup-2026-12-16/tags/*`), checked against GitHub and with `git fsck`. The first backup's refs were not touched.
- `channels.sh` ran in all 23 channel repos: `testing` and `nightly` made at `v0.9.0-alpha`'s tip; 168 open PRs retargeted to `testing` (including WittyMediaServer #1093 via `EXTRA_BASES=independent-modules`); `v0.9.0-alpha` renamed `alpha` and made the default; the three channel rulesets added. WittyMediaServer #1027 (a stale 0.8.8 PR from `master` into `v0.8.5-alpha`) was left as it is.
- Dependabot moved its own PRs from `testing` to `alpha` seconds later, because it follows the default branch. `workflows.sh` now also sets `target-branch: testing` in `.github/dependabot.yml`, and so does WittyModule's kit (PR #39). Dependabot reads that file from the default branch, so its PRs move to `testing` only once that change reaches `alpha`.
- `workflows.sh` opened one PR into `testing` per channel repo (23). The server's (#1103) also removes `release-tracking.yml`'s release-branch trigger (it now runs by hand or on a published release with a version tag) and points `pairing-lab.yml`'s nightly run at the `nightly` branch, with WittyRelay from `alpha`.
- `settings.sh` ran in all 26 repos; every repo now reads: delete head branch on merge, squash and merge commits on, rebase off, PR title as the commit title, no wiki, no projects.
- The old default branches were compared with `v0.9.0-alpha`. In 20 module repos `main` holds the release-channel and modularity docs and, in some, newer dependency versions the last release was built with (for example WittyDisc 0.4.0, WittyInk 0.5.0). It merges cleanly into `testing`, so each has a PR from `main` into `testing`; merging it deletes `main` (it is no longer the default). WittyMediaServer `master`, WittyMediaClient `main` and WittyRelay `main` conflict with `alpha` (the server and client hold the 0.8.6 hotfix line, about 20 files each; WittyRelay an admin-page change) and are kept.

Waiting for the owner's approval (merging was blocked as an irreversible action without it):
1. Merge the 20 sync PRs (`main` into `testing`, squash), which deletes each `main`.
2. Merge the 23 workflow PRs (squash). Known failures not caused by them: WittyRelay's Go vulnerability check (failing on `main` since 2026-12-09) and WittyMediaPlayer's Windows build (`unzip` missing on the runner image since today).
3. Rebuild each community-files PR branch on top of `testing` (it was cut from `main` or `v0.9.0-alpha` and would otherwise conflict on `RELEASE-CHANNELS.md`), then merge.
4. Promote `testing` to `nightly` and `nightly` to `alpha` (merge commits), but only where `testing` holds nothing but these changes. Until `alpha` has the new workflows, the nightly schedule, `tag.yml`'s `alpha` default and Dependabot's `target-branch` do not act.

Security note: the server's `release` environment has no required reviewers, so signing runs without approval, though `docs/PUBLISHING.md` says it should wait for the owner. 18 module repos do require reviewers there. WittyMediaClient signs Android builds in `android-release`, which has a branch rule only. WittyMediaClient, WittyMediaPlayer, WittyModule, WittyReader and WittyRelay have no `release` environment. Left as it is: it is the owner's control.
