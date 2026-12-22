#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Plays games in the image the way a NAS runs it: locked down, on Docker's own network, with no graphics card. WittyPlay's
# package is uploaded to the server as an administrator would. Two real cores are downloaded and each plays a tiny ROM
# this script writes itself; each has to send pictures over the server's own port. Then a phone's way of starting a
# stream is tried (scripts/smoke/game-stream.mjs).
#   scripts/test/docker-games.sh <image> <wittyplay.wmod>
# The package is built with the SDK's witty CLI, at the pins of scripts/e2e/modules.json:
#   python3 scripts/e2e/build-modules.py --out packages --only wittyplay --no-disc-maker
# TODO(GATE-014, GATE-005): WittyPlay's Rust version doesn't play games yet (its witty.json statusNote: streaming and
# the controller sockets wait on the module SDK's sockets, downloaded cores on native.run), so this has never run.
# Set KEEP=1 to leave the container running afterwards (port in the output).
# DOCKER_ARGS: more for docker run, such as "--cpus 1 --memory 1g --memory-swap 1g" for a small NAS.
set -uo pipefail
IMG=${1:?usage: docker-games.sh <image> <wittyplay.wmod>}
WMOD=${2:?usage: docker-games.sh <image> <wittyplay.wmod>}
[ -s "$WMOD" ] || { echo "FAIL: no package at $WMOD: WittyPlay didn't build (packages.json beside it says why)"; exit 1; }
WMOD=$(cd "$(dirname "$WMOD")" && pwd)/$(basename "$WMOD")
cd "$(dirname "$0")/../.." || exit 1
fails=0
ok() { echo "ok:   $*"; }
# Milliseconds on a clock that never jumps (the wall clock can, under WSL or NTP).
ms() { awk '{ printf "%d", $1 * 1000 }' /proc/uptime; }
bad() { echo "FAIL: $*"; fails=$((fails + 1)); }
# val <python expression on d>: a value of the JSON on stdin, empty when it isn't there.
val() { python3 -c "import json,sys; d=json.load(sys.stdin); print($1)" 2>/dev/null; }
name=wms-games-$$
vol=wms-games-$$
games=$(mktemp -d)
cleanup() {
  [ "${KEEP:-}" = 1 ] && return
  docker rm -f "$name" >/dev/null 2>&1; docker volume rm "$vol" >/dev/null 2>&1; rm -rf "$games"
}
trap cleanup EXIT

# Two ROMs that only loop, written here: an NES one (mapper 0) and a Master System one. A core
# that loads either and runs it sends black pictures, which is all this needs to see.
mkdir -p "$games/NES" "$games/Master System"
python3 - "$games" <<'PY'
import sys
d = sys.argv[1]
prg = bytearray(16384)
prg[0:5] = bytes([0x78, 0xD8, 0x4C, 0x02, 0xC0])  # SEI; CLD; JMP $C002
prg[0x3FFA:0x4000] = bytes([0x00, 0xC0, 0x00, 0xC0, 0x00, 0xC0])  # NMI, reset, IRQ at $C000
open(d + "/NES/Loop Test.nes", "wb").write(b"NES\x1a\x01\x01" + bytes(10) + prg + bytes(8192))
sms = bytearray(32768)
sms[0:3] = bytes([0xF3, 0x18, 0xFE])  # DI; JR -2
open(d + "/Master System/Loop Test.sms", "wb").write(sms)
PY
chmod -R a+rX "$games"

hard=(--read-only --tmpfs /tmp --cap-drop ALL --security-opt no-new-privileges:true)
# shellcheck disable=SC2086
docker run -d ${DOCKER_ARGS:-} --name "$name" "${hard[@]}" -p 127.0.0.1::9797 -v "$vol":/config -v "$games":/media/games:ro \
  "$IMG" >/dev/null || { bad "it didn't start"; exit 1; }
for _ in $(seq 1 90); do
  [ "$(docker inspect -f '{{.State.Health.Status}}' "$name" 2>/dev/null)" = healthy ] && break
  sleep 1
done
port=$(docker port "$name" 9797/tcp | head -n1 | sed 's/.*://')
url=http://127.0.0.1:$port
api=$url/api/v2
code=""
for _ in $(seq 1 30); do code=$(docker exec "$name" cat /config/setup-code.txt 2>/dev/null | tr -d '\r\n ') && [ -n "$code" ] && break; sleep 1; done
pw=$(head -c 18 /dev/urandom | base64 | tr -d '/+=')
tok=$(curl -s -H 'Content-Type: application/json' -d "{\"name\":\"tester\",\"password\":\"$pw\",\"setupCode\":\"$code\",\"device\":\"docker-games\"}" "$api/setup/account" | val 'd["token"]')
[ -n "$tok" ] || { bad "setup"; docker logs "$name" 2>&1 | tail -20; exit 1; }
H="Authorization: Bearer $tok"
J="Content-Type: application/json"
curl -s -X POST -H "$H" "$api/setup/finish" -o /dev/null

# Uploaded as it is, then turned on with everything it asks for.
m=$(curl -s -m 300 -H "$H" --data-binary "@$WMOD" "$api/modules/install")
grants=$(val 'json.dumps([a["capability"] for a in d["asks"]])' <<<"$m")
[ -n "$grants" ] || { bad "WittyPlay install: $m"; docker logs "$name" 2>&1 | tail -20; exit 1; }
r=$(curl -s -m 120 -X PUT -H "$H" -H "$J" -d "{\"enabled\":true,\"grants\":$grants}" "$api/modules/wittyplay")
if [ "$(val 'd["enabled"]' <<<"$r")" = True ]; then ok "WittyPlay installed and on"; else bad "turning WittyPlay on: $r"; docker logs "$name" 2>&1 | tail -20; exit 1; fi

P=$api/modules/wittyplay
for core in fceumm gearsystem; do
  r=$(curl -s -X POST -H "$H" -H "$J" -d '{}' "$P/gaming/cores/$core/install")
  for _ in $(seq 1 90); do
    r=$(curl -s -H "$H" "$P/gaming/cores/$core/install")
    grep -q '"installing":true' <<<"$r" || break
    sleep 2
  done
  if docker exec "$name" sh -c "ls /config/modules/wittyplay/data/cores/${core}_libretro.so" >/dev/null 2>&1; then ok "core $core downloaded for $(docker exec "$name" uname -m)"; else bad "core $core wasn't downloaded: $r"; fi
done

lib=$(curl -s -H "$H" -H "$J" -d '{"name":"Games","kind":"games","folders":["/media/games"]}' "$api/libraries" | val 'd["id"]')
curl -s -X POST -H "$H" "$api/libraries/$lib/scan" -o /dev/null
ids=""
for _ in $(seq 1 60); do
  ids=$(curl -s -H "$H" "$api/items?library=$lib&limit=20" | val '" ".join(str(i["id"]) for i in d["items"])')
  [ "$(wc -w <<<"$ids")" -ge 2 ] && break
  sleep 2
done
[ "$(wc -w <<<"$ids")" -ge 2 ] && ok "both games found" || bad "games found: $ids"

for id in $ids; do
  t0=$(ms)
  r=$(curl -s -m 120 -H "$H" -H "$J" -d '{"client":"browser"}' "$P/games/$id/play")
  started=$(($(ms) - t0))
  sid=$(val 'd["id"]' <<<"$r")
  if [ -z "$sid" ]; then bad "game $id: it didn't start: $r"; continue; fi
  modes=$(val '",".join(m["id"] for m in d.get("modes",[]))' <<<"$r")
  # On Docker's own network WebRTC can't get through, so it mustn't be offered first.
  case $modes in webrtc*) bad "game $id: WebRTC offered behind Docker's network ($modes)";; *) ok "game $id: started in $started ms, modes $modes";; esac
  for kind in h264 jpeg; do
    got=$(node scripts/test/stream-frames.mjs "ws://127.0.0.1:$port/api/v2/modules/wittyplay/play/$sid/stream?token=$tok" "$kind" 8000)
    n=$(sed -n 's/^pictures \([0-9]*\).*/\1/p' <<<"$got")
    if [ "${n:-0}" -ge 10 ]; then ok "game $id: $got over the WebSocket ($kind)"; else bad "game $id ($kind): $got"; fi
  done
  curl -s -X DELETE -H "$H" "$P/play/$sid" -o /dev/null
done

if WMS_URL=$url WMS_TOKEN=$tok node scripts/smoke/game-stream.mjs "${SMOKE_OUT:-$games/out}"; then ok "a button press before the hello"; else bad "a button press before the hello"; fi

if [ $fails -gt 0 ]; then docker logs "$name" 2>&1 | grep -E 'WARN|ERROR|wittyplay' | cut -c1-400 | tail -30; fi
[ "${KEEP:-}" = 1 ] && echo "kept: $name on port $port"
echo "$fails failed"
[ $fails = 0 ]
