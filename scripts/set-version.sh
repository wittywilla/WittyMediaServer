#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Writes the version the programs say into Cargo.toml and Cargo.lock, and touches nothing else.
#
#   scripts/set-version.sh <version> [folder]
#
# A numbered version (0.10.0-alpha) is written once, in a commit, by scripts/bump-server.sh. A build named by its date
# (2026.12.31-testing.1, 2026.12.31-nightly.1) never is: the source keeps the number of the release it leads to, and
# scripts/build-release.sh and the Dockerfile run this on their own copy while they build. So one commit can be a
# testing build, and then the nightly, with nothing else different.
#
# Only sh and awk, as this also runs on FreeBSD and in the image's build.
set -eu
VERSION="${1:?usage: set-version.sh <version> [folder]}"
cd "${2:-$(dirname "$0")/..}"

# The same rule as the servers' own (witty-manifest), which couldn't read anything else.
printf '%s\n' "$VERSION" | awk '
  function whole(s) { return s ~ /^(0|[1-9][0-9]*)$/ }
  {
    dash = index($0, "-"); core = dash ? substr($0, 1, dash - 1) : $0; end = dash ? substr($0, dash + 1) : ""
    parts = split(core, n, "."); words = split(end, w, ".")
    ok = parts == 3 && whole(n[1]) && whole(n[2]) && whole(n[3]) && (!dash || (words >= 1 && words <= 2))
    if (ok && words == 2) ok = whole(w[2])
    if (ok && (w[1] == "testing" || w[1] == "nightly")) {
      split("31 28 31 30 31 30 31 31 30 31 30 31", days, " ")
      if (n[1] % 4 == 0 && (n[1] % 100 != 0 || n[1] % 400 == 0)) days[2] = 29
      ok = length(n[1]) == 4 && n[2] >= 1 && n[2] <= 12 && n[3] >= 1 && n[3] <= days[n[2] + 0] && words == 2 && w[2] >= 1
    } else if (ok && dash) ok = w[1] == "alpha" || w[1] == "beta"
    exit !ok
  }' || { echo "$VERSION isn't a version: 1.2.3, 1.2.3-alpha, 1.2.3-beta.2, 2026.12.31-testing.1 or 2026.12.31-nightly.1" >&2; exit 2; }

OLD="$(awk '/^\[/ { on = $0 ~ /^\[workspace\.package\]/ } on && /^version *= *"/ { split($0, p, "\""); print p[2]; exit }' Cargo.toml)"
[ -n "$OLD" ] || { echo "Cargo.toml's [workspace.package] no longer says version = \"...\"" >&2; exit 1; }
[ "$OLD" != "$VERSION" ] || exit 0

new="$(mktemp)"
trap 'rm -f "$new"' EXIT
awk -v to="$VERSION" '
  /^\[/ { on = $0 ~ /^\[workspace\.package\]/ }
  on && !done && /^version *= *"/ { print "version = \"" to "\""; done = 1; next }
  { print }' Cargo.toml > "$new"
cat "$new" > Cargo.toml
# The lock names it once for each crate of the workspace: those are the ones with no source.
awk -v from="version = \"$OLD\"" -v to="version = \"$VERSION\"" '
  function flush(  i) {
    for (i = 1; i <= n; i++) print (own && line[i] == from) ? to : line[i]
    n = 0; own = 0
  }
  /^\[\[package\]\]/ { flush(); own = 1 }
  /^source = / { own = 0 }
  { line[++n] = $0 }
  END { flush() }' Cargo.lock > "$new"
cat "$new" > Cargo.lock
