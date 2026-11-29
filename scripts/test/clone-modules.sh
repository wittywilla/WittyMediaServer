#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
#
# Clones what a test catalogue is built from (scripts/make-test-catalog.sh), for CI:
#
#   scripts/test/clone-modules.sh <folder> WittyModule WittyPlay ...
#
# WittyModule comes at the version this server's go.mod names (a tag or a pseudo-version, from the
# module proxy), so the catalogue is checked by the same module API the server is built with:
# a server of API 5 isn't tested with a WittyModule of API 6, or the other way round.
#
# Each other repository comes from the first branch it has of: this pull request's own branch
# (GITHUB_HEAD_REF), WMS_MODULE_BRANCH, the branch the pull request goes into (BASE), and
# otherwise its default branch.
set -euo pipefail
out=${1:?usage: clone-modules.sh <folder> <repository>...}
shift
mkdir -p "$out"
here=$(cd "$(dirname "$0")/../.." && pwd)
for r in "$@"; do
  url="https://github.com/wittywilla/$r"
  dest="$out/$r"
  if [ "$r" = WittyModule ]; then
    v=$(sed -n 's|^[[:space:]]*github.com/wittywilla/wittymodule \(v[^ ]*\).*|\1|p' "$here/go.mod" | head -1)
    [ -n "$v" ] || { echo "go.mod names no wittymodule" >&2; exit 1; }
    # The module proxy has every version go.mod can name, tag or pseudo-version, with its kit.
    (cd "$here" && go mod download "github.com/wittywilla/wittymodule@$v")
    src="$(cd "$here" && go env GOMODCACHE)/github.com/wittywilla/wittymodule@$v"
    [ -d "$src" ] || { echo "WittyModule $v couldn't be downloaded" >&2; exit 1; }
    echo "$r: $v (go.mod)"
    cp -R "$src" "$dest"
    chmod -R u+w "$dest"
    continue
  fi
  ref=""
  for b in "${GITHUB_HEAD_REF:-}" "${WMS_MODULE_BRANCH:-}" "${BASE:-}"; do
    if [ -n "$b" ] && git ls-remote --exit-code --heads "$url" "$b" >/dev/null; then ref=$b; break; fi
  done
  if [ -n "$ref" ]; then
    echo "$r: $ref"; git clone -q --depth 1 --branch "$ref" "$url" "$dest"
  else
    echo "$r: its main branch"; git clone -q --depth 1 "$url" "$dest"
  fi
done
