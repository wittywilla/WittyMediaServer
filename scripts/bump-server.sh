#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Raises WittyMediaServer's own version everywhere it is written, and says which
# modules' ranges no longer cover it. A bump isn't a release: nothing is tagged.
#
#   scripts/bump-server.sh 0.4.1-alpha ["What changed, for the changelog."]
#
# To raise a module's version, use: wittymodule bump [-note text] [-changelog CHANGELOG.md] [-consumer .] <folder>
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

ver=${1:-}
note=${2:-}
[[ "$ver" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]] || { echo "usage: scripts/bump-server.sh <version> [note]" >&2; exit 2; }
case "$ver" in *-testing.*|*-nightly.*) echo "a build named by its date gets its name while it is built: scripts/build-release.sh $ver" >&2; exit 2 ;; esac
old=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1 | tr -d '\r')
[ -n "$old" ] || { echo "Cargo.toml's [workspace.package] no longer says version = \"...\"" >&2; exit 1; }
[ "$old" != "$ver" ] || { echo "the server is already $ver" >&2; exit 1; }

scripts/set-version.sh "$ver" # Cargo.toml and Cargo.lock
# perl, not sed -i: GNU and BSD (macOS) sed disagree on -i, and only GNU has 0,/re/.
# -0 reads the whole file, so a substitution without /g changes only the first match.
export NEW="$ver"
perl -0pi -e 's/"version": "[^"]*"/"version": "$ENV{NEW}"/' web/package.json
# package-lock.json names it twice, before anything else: for the package and for its root.
perl -0pi -e '$n = 0; s/"version": "[^"]*"/$n++ < 2 ? "\"version\": \"$ENV{NEW}\"" : $&/ge' web/package-lock.json
echo "server: $old to $ver"

if [ -n "$note" ]; then
  awk -v line="- **Server $ver:** $note" 'done != 1 && /^## Unreleased/ { print; print ""; print line; done = 1; next } { print }' CHANGELOG.md > CHANGELOG.md.new
  mv CHANGELOG.md.new CHANGELOG.md
fi

# A server past a module's maxServer has to go without it until a new version of it comes out.
