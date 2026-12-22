#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Builds what the smoke tests run, from this checkout: the server with its web app (with the
# updatetest tag, so it trusts a throwaway catalogue key), Wittyconnect, a catalogue holding
# WittyPlay and WittyTuner, and WittyRelay.
#
#   scripts/smoke/build.sh <output folder> [folder with module checkouts]
#
# Module repositories missing from that folder are cloned at SMOKE_MODULE_REF (the release branch
# this checkout targets, else main). Writes <out>/bin/{wittymediaserver,wittyconnect,wittyrelay}
# and <out>/catalog. SMOKE_SKIP_WEB=1 uses web/dist-app as it is.
#
# SMOKE_MODULES=all puts every first-party module in the catalogue instead of WittyPlay and
# WittyTuner (the layout checks run with all of them installed); SMOKE_ONLY_CATALOG=1 builds the
# catalogue alone, into <out>/catalog, for a job that has the server from another.
set -euo pipefail
out=${1:?where to build}
here=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$out/bin"
out=$(cd "$out" && pwd)
repos=${2:-$out/repos}
mkdir -p "$repos"
repos=$(cd "$repos" && pwd)
ref=${SMOKE_MODULE_REF:-}

clone() {
  local r=$1
  [ -d "$repos/$r/.git" ] || [ -f "$repos/$r/go.mod" ] && return 0
  local b=$ref
  # WMS_MODULE_BRANCH, when the repository has it, comes first (a server change tested with the
  # modules' matching branches).
  if [ -n "${WMS_MODULE_BRANCH:-}" ] && git ls-remote --exit-code --heads "https://github.com/wittywilla/$r" "$WMS_MODULE_BRANCH" >/dev/null 2>&1; then b=$WMS_MODULE_BRANCH; fi
  if [ -n "$b" ] && ! git ls-remote --exit-code --heads "https://github.com/wittywilla/$r" "$b" >/dev/null 2>&1; then b=; fi
  git clone -q --depth 1 ${b:+--branch "$b"} "https://github.com/wittywilla/$r" "$repos/$r"
  # SMOKE_REF_WITTYPLAY=<tag or commit> (any module, by its name in capitals): that version instead,
  # to show what a test makes of an older one.
  local pin
  pin=$(printenv "SMOKE_REF_$(tr 'a-z' 'A-Z' <<<"$r")" || true)
  if [ -n "$pin" ]; then
    git -C "$repos/$r" fetch -q --depth 1 origin "$pin" && git -C "$repos/$r" checkout -q FETCH_HEAD
  fi
  echo "$r: $(git -C "$repos/$r" log --oneline -1)"
}
# WittyModule at the version this server's go.mod names, so the catalogue is checked by the module
# API the server is built with (scripts/test/clone-modules.sh); the modules at SMOKE_MODULE_REF.
[ -d "$repos/WittyModule" ] || bash "$here/scripts/test/clone-modules.sh" "$repos" WittyModule
mods=(WittyPlay WittyTuner)
if [ "${SMOKE_MODULES:-}" = all ]; then
  # Every first-party module (scripts/make-test-catalog.sh's list); WittyDisc is what the disc modules build on.
  mods=(WittyPhotos WittyIntegratedFileBrowser WittyDVD WittyBluray WittyCD WittyTuner WittyPlay WittyCouch WittyCouchHost WittyRigs WittyInk WittyEbook WittyPDF WittyComics WittyVisualizer WittyStats)
  clone WittyDisc
fi
for r in "${mods[@]}"; do clone "$r"; done
[ "${SMOKE_ONLY_CATALOG:-}" = 1 ] || clone WittyRelay

if [ "${SMOKE_ONLY_CATALOG:-}" = 1 ]; then
  [ -d "$here/web/node_modules" ] || (cd "$here/web" && npm ci --ignore-scripts --no-audit --no-fund)
elif [ "${SMOKE_SKIP_WEB:-}" != 1 ]; then
  (cd "$here/web" && { [ -d node_modules ] || npm ci --ignore-scripts --no-audit --no-fund; } && npm run build)
fi
if [ "${SMOKE_ONLY_CATALOG:-}" != 1 ]; then
  (cd "$here" && go build -tags updatetest -o "$out/bin/wittymediaserver" ./cmd/wittymediaserver)
  (cd "$here" && go build -o "$out/bin/wittyconnect" ./cmd/wittyconnect)
  (cd "$repos/WittyRelay" && GOWORK=off go build -o "$out/bin/wittyrelay" ./cmd/wittyrelay)
fi

# The catalogue is the slow part (WittyPlay's helpers): built again only when a module changed.
stamp=$({ grep "wittywilla/wittymodule " "$here/go.mod"; for r in WittyModule "${mods[@]}"; do git -C "$repos/$r" rev-parse HEAD 2>/dev/null || echo "$r"; done; } | sha256sum | cut -c1-16)
if [ "$(cat "$out/catalog/.stamp" 2>/dev/null)" != "$stamp" ]; then
  rm -rf "$out/catalog"
  bash "$here/scripts/make-test-catalog.sh" "$out/catalog" "$repos" "${mods[@]}"
  echo "$stamp" >"$out/catalog/.stamp"
fi
ls -la "$out/catalog"; [ "${SMOKE_ONLY_CATALOG:-}" = 1 ] || ls -la "$out/bin"
