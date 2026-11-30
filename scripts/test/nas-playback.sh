#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Plays a conversion in a container held to one processor and 1 GB, as a small NAS would run the
# image, at 2×, with the web app's player and with the Android app's, and fails on any stall after
# the start or an end before the true end. See scripts/nasplay/README.md.
#   scripts/test/nas-playback.sh <image> [cpus] [memory]
set -uo pipefail
IMG=${1:?usage: nas-playback.sh <image> [cpus] [memory]}
CPUS=${2:-1}
PORT=${NASPLAY_PORT:-19811}
MEM=${3:-1g}
cd "$(dirname "$0")/../.." || exit 1
name=wms-nasplay-$$
vol=wms-nasplay-$$
media=$(mktemp -d)
export NASPLAY_STATE=$media/state.json
cleanup() { docker rm -f "$name" >/dev/null 2>&1; docker volume rm "$vol" >/dev/null 2>&1; rm -rf "$media"; }
trap cleanup EXIT

. scripts/test/nas-clips.sh
nas_clips "$IMG" "$media" || exit 1

docker run -d --name "$name" --cpus "$CPUS" --memory "$MEM" --memory-swap "$MEM" \
  --read-only --tmpfs /tmp --cap-drop ALL --security-opt no-new-privileges:true \
  -p 127.0.0.1:$PORT:9797 -v "$vol":/config -v "$media":/media:ro "$IMG" >/dev/null
py=scripts/nasplay/nasplay.py
python3 $py setup --url http://127.0.0.1:$PORT --container "$name" || { docker logs "$name" 2>&1 | tail -40; exit 1; }
fails=0
for client in hlsjs exo-new; do
  echo "== $client at 2x, $CPUS CPU, $MEM"
  if ! python3 $py play --container "$name" --title "NAS Test" --rate 2 --client "$client" --fail-on-stall --timeout 300; then
    fails=$((fails + 1))
  fi
done
if [ $fails -gt 0 ]; then
  echo "-- server log (transcode)"
  docker logs "$name" 2>&1 | grep -E 'cat=transcode|cat=playback' | grep -v 'level=DEBUG' | tail -40
  exit 1
fi
echo "ok: played to the end at 2x with no stall, in both players"

# Played straight from the file and rewrapped, at 1×, 1.5×, 2× and 3×: neither converts the picture, so
# neither may stall on a small machine at any of them (#715). 40 s of the film each. Kilo is H.264 and AAC
# in MP4 (direct); Oslo is H.264 and AC-3 in Matroska (the picture copied, the sound converted: a remux).
for clip in "Kilo|direct" "Oslo|remux"; do
  IFS='|' read -r title want <<<"$clip"
  for rate in 1 1.5 2 3; do
    echo "== $title ($want) at ${rate}x, $CPUS CPU, $MEM"
    if ! python3 $py play --container "$name" --title "$title" --rate "$rate" --client hlsjs --expect "$want" --until 40 --fail-on-stall --timeout 120; then
      fails=$((fails + 1))
    fi
  done
done
if [ $fails -gt 0 ]; then
  echo "-- server log (playback)"
  docker logs "$name" 2>&1 | grep -E 'cat=transcode|cat=playback' | grep -v 'level=DEBUG' | tail -40
  exit 1
fi
echo "ok: direct and remux played at 1x, 1.5x, 2x and 3x with no stall"

# Sound and picture together at 1×, 1.5×, 2× and 3×, and after a seek and a pause, in the web player
# in a headless browser (web/scripts/test-avsync.mjs), played straight from the file and converted.
browser=${WV_BROWSER:-$(command -v google-chrome || command -v chromium || true)}
if [ -z "$browser" ] || ! command -v node >/dev/null; then
  echo "skipped: A/V sync needs node and Chrome or Chromium"
  exit 0
fi
ids=$(python3 - "$NASPLAY_STATE" <<'PY'
import json, sys, urllib.request
st = json.load(open(sys.argv[1]))
r = urllib.request.Request(st['url'] + '/api/items?limit=50&kind=video', headers={'Authorization': 'Bearer ' + st['token']})
items = json.load(urllib.request.urlopen(r))['items']
print(' '.join(str(i['id']) for i in items if i["title"] in ("Kilo", "Lima")))
PY
)
[ -n "$ids" ] || { echo "FAIL: the sync clips aren't in the library"; exit 1; }
echo "== A/V sync in the web player"
# Any measurement out fails the run (#715): more than 80 ms from 1× at 1.5×, 2× or 3× (exit 3), or still apart
# back at 1× after 4× (exit 4: more than 40 ms from a fresh start at the same place). The one-processor runner
# measured -17 to +8 ms while fast in November 2026, so 80 ms leaves room for a slower runner. AVSYNC_GATE=0
# reports exit 3 without failing, for a machine known to be slower.
avsync=0
WV_BROWSER=$browser WMS_URL=http://127.0.0.1:$PORT WMS_TOKEN=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['token'])" "$NASPLAY_STATE") \
  node web/scripts/test-avsync.mjs $ids || avsync=$?
if [ "$avsync" = 3 ] && [ "${AVSYNC_GATE:-1}" = 0 ]; then
  echo "::warning title=A/V sync::sound more than 80 ms from where it is at 1x while fast (reported, not failing: AVSYNC_GATE=0)"
elif [ "$avsync" != 0 ]; then
  exit 1
fi

# Every film starts with its picture and its sound in step: from the start, resumed part way, and after a
# skip, on the open-GOP, HEVC 10-bit, late-sound and HDR10 clips (web/scripts/test-avstart.mjs). Black or
# a held picture over 0.2 s, or sound more than 40 ms from the same clip's start, fails the run.
start_ids=$(python3 - "$NASPLAY_STATE" <<'PY'
import json, sys, urllib.request
st = json.load(open(sys.argv[1]))
r = urllib.request.Request(st['url'] + '/api/items?limit=50&kind=video', headers={'Authorization': 'Bearer ' + st['token']})
items = json.load(urllib.request.urlopen(r))['items']
print(' '.join(str(i['id']) for i in items if i["title"] in ("Mike", "Nova", "Oslo", "Pluto")))
PY
)
[ "$(wc -w <<<"$start_ids")" = 4 ] || { echo "FAIL: the start clips aren't all in the library ($start_ids)"; exit 1; }
echo "== Starts: picture at once, sound in step"
WV_BROWSER=$browser WMS_URL=http://127.0.0.1:$PORT WMS_TOKEN=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['token'])" "$NASPLAY_STATE") \
  AVSTART_STARTS=0,37.3,seek:30 node web/scripts/test-avstart.mjs $start_ids || {
  echo "-- server log (transcode)"; docker logs "$name" 2>&1 | grep -E 'cat=transcode|cat=playback' | grep -v 'level=DEBUG' | tail -30; exit 1; }

# Leaving a converted film by going to another address ends its conversion (web/scripts/test-leave.mjs):
# FFmpeg went on converting it for 90 s, or for good, while the next film waited for the processor. Pluto
# (HDR10, mapped by the processor) is still being converted 20 s in on one processor, so it shows.
echo "== Leaving a film ends its conversion"
leave_id=$(python3 - "$NASPLAY_STATE" <<'PY'
import json, sys, urllib.request
st = json.load(open(sys.argv[1]))
r = urllib.request.Request(st['url'] + '/api/items?limit=50&kind=video', headers={'Authorization': 'Bearer ' + st['token']})
print(next((str(i['id']) for i in json.load(urllib.request.urlopen(r))['items'] if i["title"] == "Pluto"), ''))
PY
)
leave_out=$(WV_BROWSER=$browser WMS_URL=http://127.0.0.1:$PORT WMS_TOKEN=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['token'])" "$NASPLAY_STATE") \
  node web/scripts/test-leave.mjs "$leave_id") || { echo "$leave_out"; exit 1; }
echo "$leave_out"
stream=$(sed -n 's/^stream //p' <<<"$leave_out")
still=$(docker top "$name" -eo pid,args 2>/dev/null | grep '[f]fmpeg' | grep -c -- "$stream")
if [ -z "$stream" ] || [ "$still" != 0 ]; then
  echo "FAIL: FFmpeg still converting the film 12 s after its page went (stream ${stream:-unknown})"
  docker logs "$name" 2>&1 | grep -E 'cat=transcode|cat=playback' | grep -v 'level=DEBUG' | tail -15
  exit 1
fi
echo "ok:   its conversion ended when the page went"
