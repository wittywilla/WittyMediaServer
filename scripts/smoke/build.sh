#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Builds what the smoke tests run, from this checkout: the server with its web app, and the peer to peer helper.
#
#   scripts/smoke/build.sh <output folder>
#
# Writes <out>/bin/{wittymediaserver,wittymediaserver-connect}. SMOKE_SKIP_WEB=1 uses web/dist-app as it is. It builds
# no module catalogue: a smoke test that needs a module builds its package with scripts/e2e/build-modules.py and
# installs it over the API.
set -euo pipefail
out=${1:?where to build}
here=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$out/bin"
out=$(cd "$out" && pwd)
if [ "${SMOKE_SKIP_WEB:-}" != 1 ]; then
  (cd "$here/web" && { [ -d node_modules ] || npm ci --ignore-scripts --no-audit --no-fund; } && npm run build:app)
fi
target=${CARGO_TARGET_DIR:-$here/target}
(cd "$here" && cargo build --release --locked -p wms-server -p wittymediaserver-connect)
cp "$target/release/wittymediaserver" "$target/release/wittymediaserver-connect" "$out/bin/"
"$out/bin/wittymediaserver" version
