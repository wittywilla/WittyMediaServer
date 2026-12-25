#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Private connections across real networks, on one machine: a home and a phone, each behind its own router, and an
# "internet" with a WittyRelay, all in network namespaces that no other program sees and that reach nothing outside.
#
#   scripts/p2p-networks.sh [case ...]        (no case: all of them)
#
# Linux, no root: unshare, ip, tc, nft (NFT=/path/to/nft when it isn't on the path), python3.
# WITTYRELAY_DIR: a WittyRelay clone (default: ../WittyRelay). CARGO: how cargo is run (default: cargo).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
relay_dir=${WITTYRELAY_DIR:-$root/../WittyRelay}
read -r -a cargo <<<"${CARGO:-cargo}"
export NFT=${NFT:-$(command -v nft || echo /usr/sbin/nft)}
for tool in unshare ip tc python3 "$NFT"; do
  command -v "$tool" >/dev/null || { echo "missing: $tool" >&2; exit 1; }
done
[ -f "$relay_dir/Cargo.toml" ] || { echo "no WittyRelay at $relay_dir (set WITTYRELAY_DIR)" >&2; exit 1; }
export CARGO_PROFILE_DEV_OPT_LEVEL=${CARGO_PROFILE_DEV_OPT_LEVEL:-2}
build() { # <workspace> <cargo arguments...>: prints nothing but errors
  (cd "$1" && shift && "${cargo[@]}" build -q "$@")
}
target() { (cd "$1" && cargo metadata --no-deps --format-version 1 | python3 -c 'import json,sys;print(json.load(sys.stdin)["target_directory"])'); }
build "$root" -p wittymediaserver-connect
build "$root" -p wms-p2p --example p2p-home
CARGO_TARGET_DIR=${RELAY_TARGET_DIR:-$relay_dir/target} build "$relay_dir" --bin wittyrelay
server_target=$(target "$root")
export HELPER=$server_target/debug/wittymediaserver-connect
export HOME_END=$server_target/debug/examples/p2p-home
export RELAY=${RELAY_TARGET_DIR:-$relay_dir/target}/debug/wittyrelay
exec unshare -Urnm python3 "$here/p2p-lab.py" "$@"
