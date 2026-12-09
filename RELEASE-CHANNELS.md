# Release channels: alpha, beta and stable

The owner decided this on 2026-12-09. It applies to WittyMediaServer, its apps, WittyPlay, the website and every
module, and to all work from now on. Read it before you make a branch, a release or a module version.

## Where things stand

- The project is in **alpha**. It isn't ready to be recommended as a beta yet; getting there is the goal.
- Versions stay on **0.9.x** for now (0.9.4-alpha, 0.9.5-alpha, …).
- The next release, 0.9.5-alpha, is the WittyTV fixes release. **Nothing below starts until 0.9.5-alpha is out.**

## The three branches

Every repository ends up with exactly three long-lived branches:

| Branch | What it is | When it moves |
|---|---|---|
| `alpha` | Where all work lands. Builds every night. | Every merged pull request |
| `beta` | What can be recommended to testers once the owner says it's ready | When the owner promotes an alpha |
| `master` | Stable, and the default branch | Only at a stable release |

- In WittyMediaServer, `v0.9.0-alpha` is renamed to `alpha`. The rename also ends the clash with the tag of the same
  name (fetch `refs/heads/...` until then).
- Pull requests go to `alpha`. Release tags stay `v0.9.x-alpha` / `v0.9.x-beta` and are made only by the Release
  workflow (`tag.yml`) with `branch` set to `alpha`, `beta` or `master`.
- Whether the modules' `main` is renamed `master` to match the server is still to be asked of the owner.

## Clearing out old branches

After 0.9.5-alpha, in every repository:

1. Delete every branch already merged into `alpha` or `master`.
2. Keep branches with an open pull request.
3. List the remaining unmerged branches for the owner, and delete them only with the owner's OK. Deleting them
   loses work.

## Modules

- Every module gets the same `alpha`, `beta` and `master` branches. The WittyModule kit (`kit/templates`) is
  where the shared workflows come from: change them there and copy them out.
- **Every module moves to alpha:** module versions carry `-alpha` until the owner promotes them.

## The module store

- The catalogue (WittyModuleCatalog) lists each module once per channel.
- A server has a channel setting. On alpha it sees alpha, beta and stable modules; on beta, beta and stable; on
  stable, stable only.
- A server moving to a steadier channel is never offered an older version (no downgrades).

## Nightly builds

- Every `alpha` branch builds each night, from a scheduled workflow in the WittyModule kit copied to every repository.
- Nightlies go to one rolling **nightly** pre-release. They never push a `v*` tag: only the Release workflow does
  that.

## Rules that still apply

- Releases, merges and pushes to `beta` or `master` need the owner's explicit go-ahead.
- No backwards compatibility in alpha: move, don't copy, and update everything that uses the old way.
- Never name copyrighted media in issues, pull requests, commits, docs or code, and never commit screenshots
  of it.
- Tests never play sound on the owner's computer: browsers start muted, and the web dev server runs with
  `VITE_MUTE_ALL=1`.
