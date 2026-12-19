#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
#
# Draws this repository's icons, backgrounds and in-app brand marks with WittyMediaServer's
# witty-icons, the one generator for the whole family (WittyMediaServer's docs/BRAND.md). Never edit
# the pictures by hand: change the drawings there and run this.
#
#   scripts/sync-brand.sh            write them
#   scripts/sync-brand.sh --check    change nothing; fail if any is out of date
#
# WITTY_SERVER is the WittyMediaServer checkout (default: beside this repository).
# WITTY_CATALOG is WittyModuleCatalog's catalog.json, for the module icons in docs/brand (default: beside).
# WITTY_BRAND_CONCEPT picks another design than the one in use (`witty-icons --help` lists them).
set -eu
here=$(cd "$(dirname "$0")/.." && pwd)
server=${WITTY_SERVER:-$here}
check=""
[ "${1:-}" = "--check" ] && check="--check"
if [ ! -f "$server/crates/witty-icons/Cargo.toml" ]; then
  echo "WittyMediaServer isn't at $server: set WITTY_SERVER to its checkout." >&2
  exit 1
fi
cd "$server"
cargo run --locked --release -q -p witty-icons -- --target server -o "$here" ${WITTY_BRAND_CONCEPT:+--concept "$WITTY_BRAND_CONCEPT"} $check
# Every form of every logo, for docs/brand (with the module icons when WittyModuleCatalog is beside this one).
cargo run --locked --release -q -p witty-icons -- --target kit -o "$here" --catalog "${WITTY_CATALOG:-$here/../WittyModuleCatalog/catalog.json}" ${WITTY_BRAND_CONCEPT:+--concept "$WITTY_BRAND_CONCEPT"} $check
