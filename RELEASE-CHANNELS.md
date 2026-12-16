# Release channels: testing, nightly and alpha

This is the next major project plan, as of 2026-12-09. It covers the server, alongside WittyMediaServer, its apps,
WittyPlay, the website and every module. Read it before you make a branch, a release or a version.

## Where WittyMediaServer stands

- WittyMediaServer's newest release is **0.9.4-alpha**. It stays on **0.9.x** for now: alpha versions look like 0.9.5-alpha, 0.9.6-alpha.
- Every project is in **alpha**. None is ready to be recommended as a beta yet; getting there is the goal.
- The plan below starts after WittyMediaServer's next release, 0.9.5-alpha. Until then, nothing here changes.

## The branches

Every repository has the same five long-lived branches. Work moves one way: **testing, then nightly, then alpha**.

| Branch | What it is | How changes arrive | Versions |
|---|---|---|---|
| `testing` | Where new features land first | Feature pull requests, squash-merged (one commit each) | not released |
| `nightly` | Nightly builds come from here | A promotion pull request from `testing`, and nothing else | not released; builds are rolling and never get a `v*` tag |
| `alpha` | Features that proved stable on nightly. **The default branch.** Releases are tagged here | A promotion pull request from `nightly`, and nothing else | 0.9.5-alpha, 0.9.6-alpha |
| `beta` | Reserved, blank (a README only) | nothing yet | none yet |
| `stable` | Reserved, blank (a README only) | nothing yet | none yet |

- **Feature pull requests go to `testing`**, never to `alpha`. Make a short-lived branch, open the pull request, and GitHub deletes the branch when it merges.
- **Promotions** (`testing` to `nightly`, then `nightly` to `alpha`) are pull requests merged with a merge commit, not squashed: squashing rewrites the commits, so the next promotion would show the same changes again. `testing` itself stays a straight line, one commit per feature.
- Direct pushes, force-pushes and deleting any of the five are refused by the repository's rules.
- Release tags are `v<version>-alpha` and are made only by the Release workflow (`tag.yml`) with `branch` set to `alpha`. `beta` and `stable` will be used once a release has been promoted that far; until then nothing is released as beta or stable.
- Until 0.9.5-alpha is released, the work branch is still `v0.9.0-alpha` (the tag of the same name is a different thing). It is renamed `alpha` then, and `testing` and `nightly` are made from it.

## The module store

- The server has a channel setting. On alpha it sees alpha, beta and stable modules; on beta, beta and stable; on
  stable, stable only.
- A server moving to a steadier channel is never offered an older version (no downgrades).

## Old branches

On 2026-12-15 every branch already merged was deleted, and so were unmerged branches older than 7 days (a backup of each repository, with every deleted branch and its last commit, is kept; the record is `docs/plans/repo-cleanup/REPO-CLEANUP.md` in WittyMediaServer). Apart from the five branches above, keep none: a branch lives until its pull request merges.

## Nightly builds

- Nightly builds come from the `nightly` branch. `nightly.yml` (from the WittyModule kit) starts the repository's checks on it every night, and every push to `nightly` runs them too.
- The nightly run checks only for now. A rolling **nightly** pre-release with built packages comes once the release build can run without a version tag. Nightlies never push a `v*` tag: only the Release workflow does that.

## Rules that still apply

- Releases, promotions to `alpha` and anything to `beta` or `stable` need an explicit go-ahead.
- No backwards compatibility in alpha: move, don't copy, and update everything that uses the old way.
- Never name copyrighted media in issues, pull requests, commits, docs or code, and never commit screenshots
  of it.
- Tests never play sound on the computer they run on: browsers start muted, and the web dev server runs with
  `VITE_MUTE_ALL=1`.
