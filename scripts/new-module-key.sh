#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Makes the key that signs modules' releases: a second key, separate from the one that
# signs the server (docs/PUBLISHING.md, The module key, says why). The owner runs this, once.
#
#   scripts/new-module-key.sh ~/.wms-signing/module.key
#
# It writes the new key where you say, refuses to replace any file already there, and
# never opens an existing key. It prints only the public half, which isn't secret.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

path=${1:-}
[ $# -eq 1 ] && [ -n "$path" ] || { echo "usage: scripts/new-module-key.sh <where to keep the new key>" >&2; exit 2; }
[ ! -e "$path" ] || { echo "$path already exists, and this never replaces a key. Choose another path." >&2; exit 1; }

# Inside this checkout it could end up committed.
case "$(cd "$(dirname "$path")" 2>/dev/null && pwd -P)/" in
  "$(pwd -P)"/*) echo "$path is inside this repository. Keep the key outside it." >&2; exit 1 ;;
esac

# witty-release says the public half goes elsewhere, because it is written for the server's
# key, so what it prints is not passed on. --key means no other key is even looked for.
unset WMS_SIGNING_KEY
cargo run --quiet --locked -p witty-release -- keygen --key "$path" >/dev/null
public=$(cargo run --quiet --locked -p witty-release -- pubkey --key "$path")

cat <<EOF

The new key is in $path.
Back it up now: a password manager, or a USB stick kept safe (docs/PUBLISHING.md, The module key).

Its public half, which isn't secret:

  $public

It goes in crates/wms-update/src/verify.rs, as MODULE_KEY:

  "$public"

Next: scripts/set-module-secret.sh $path
EOF
