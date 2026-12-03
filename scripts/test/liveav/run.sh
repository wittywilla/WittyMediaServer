#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# The live A/V suite (README.md), whole: test broadcasts, a stand-in network tuner (bcast) that joins them part way
# through as a tuner does, a server set up with WittyTuner from the build's catalogue and that tuner added, and the
# browsers tuning in, changing channel, sitting through commercial breaks, while the meter records what is seen and
# heard. Fails when any step breaks a rule a viewer would notice (analyse.mjs).
#
#   scripts/test/liveav/run.sh <build folder> [fast|all]
#     <build folder>: scripts/smoke/build.sh's (bin/wittymediaserver built with -tags updatetest, catalog/).
#     fast: Chromium and Firefox, cold tune-in held through a break, channel up and down, a pause (the pull request
#     check). all: also the throttled link, a phone's screen, and every broadcast (nightly).
#   LIVEAV_BROWSERS="chromium firefox", LIVEAV_BCAST (a built bcast), LIVEAV_HEADLESS=1 (the default where there is no
#   display), FFMPEG (default: on the PATH), SMOKE_OUT (results, logs, recordings).
set -uo pipefail
build=$(cd "${1:?build folder}" && pwd)
set=${2:-fast}
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
. "$root/scripts/smoke/lib.sh"
FF=${FFMPEG:-$(command -v ffmpeg)}
BROWSERS=${LIVEAV_BROWSERS:-chromium firefox}
[ -n "${DISPLAY:-}" ] || export LIVEAV_HEADLESS=${LIVEAV_HEADLESS:-1}
HTTP=${LIVEAV_PORT:-19795} TUNER=${LIVEAV_TUNER_PORT:-18095} CAT=${LIVEAV_CAT_PORT:-18096}
S=http://127.0.0.1:$HTTP
pids=()
teardown() { for p in "${pids[@]}"; do kill "$p" 2>/dev/null; done; sleep 1; for p in "${pids[@]}"; do kill -9 "$p" 2>/dev/null; done; true; }
trap teardown EXIT

step "Test broadcasts and the stand-in tuner"
bc=${LIVEAV_BCAST:-$SMOKE_OUT/liveav-bin/bcast}
[ -n "${LIVEAV_BCAST:-}" ] || (cd "$root" && go build -o "$bc" ./scripts/test/liveav/bcast) >>"$LOG" 2>&1 || fail "building bcast"
media=${LIVEAV_MEDIA:-$SMOKE_OUT/liveav-media}
bash "$here/broadcasts.sh" "$FF" "$bc" "$media" "$set" >>"$LOG" 2>&1 || fail "making the broadcasts"
chans=(-channel "2.1=WLAV|$media/h264-720p5994.ts|$media/break-480p2997.ts|40|12" -channel "4.1=KLAV|$media/mpeg2-1080i2997.ts")
if [ "$set" = all ]; then chans+=(-channel "6.1=DLAV|$media/h264-576i25.ts" -channel "8.1=FLAV|$media/h264-720p50.ts"); fi
"$bc" serve -listen "127.0.0.1:$TUNER" "${chans[@]}" >"$SMOKE_OUT/bcast.log" 2>&1 &
pids+=($!)
until_ok 60 "the tuner answers" curl -fsS -m 2 "http://127.0.0.1:$TUNER/lineup.json" || exit 1

step "A server with WittyTuner and that tuner"
python3 -m http.server --bind 127.0.0.1 "$CAT" --directory "$build/catalog" >"$SMOKE_OUT/liveav-catalog.log" 2>&1 &
pids+=($!)
data=$SMOKE_OUT/liveav-data
mkdir -p "$data"
WMS_NO_BROWSER=1 WMS_FFMPEG="$FF" WMS_MACHINE=${LIVEAV_MACHINE:-small} WMS_UPDATE_KEY=$(cat "$build/catalog/test-key.pub") WMS_MODULE_CATALOG=http://127.0.0.1:$CAT/catalog.json \
  "$build/bin/wittymediaserver" serve -data "$data" -listen "127.0.0.1:$HTTP" -open-browser=false </dev/null >"$SMOKE_OUT/liveav-server.log" 2>&1 &
pids+=($!)
until_ok 90 "the server answers" curl -fsS -m 2 "$S/api/health" || exit 1
until_ok 30 "the setup code" test -s "$data/setup-code.txt" || exit 1
PW=$(head -c 18 /dev/urandom | base64 | tr -dc 'A-Za-z0-9')x9
TOK=$(curl -sS -H 'Content-Type: application/json' -d "{\"name\":\"owner\",\"password\":\"$PW\",\"setupCode\":\"$(tr -d '\r\n ' <"$data/setup-code.txt")\",\"acknowledgedLegal\":true}" "$S/api/setup" | json "d['token']") || fail "no administrator"
api() { curl -sS -m 60 -X "$1" -H "Authorization: Bearer $TOK" -H 'Content-Type: application/json' ${3:+--data "$3"} "$S$2"; }
api POST /api/setup/complete '{}' >>"$LOG"
api POST /api/modules/check >>"$LOG"
api POST /api/modules/wittytuner/add '{}' >>"$LOG"
installed() { api GET /api/modules | json "any(m['id'] == 'wittytuner' and m.get('installed') for m in d['modules']) or exit(1)" >/dev/null; }
until_ok 240 "WittyTuner installed" installed || exit 1
api POST /api/v1/modules/wittytuner/tuners "{\"driver\":\"network\",\"name\":\"Live A/V tuner\",\"options\":{\"address\":\"127.0.0.1:$TUNER\",\"source\":\"Antenna\"},\"enabled\":true}" >>"$LOG"
api POST /api/v1/modules/wittytuner/setup/tv '{"skip":false}' >>"$LOG"
key() { api GET '/api/guide?list=1&lite=1&limit=50' | json "[c['key'] for c in d.get('channels') or [] if c.get('name') == '$1'][0]"; }
until_ok 90 "the channels in the guide" key WLAV || exit 1
CB=$(key WLAV) CM=$(key KLAV)

step "Tune in, change channel, sit through a break: what is seen and heard"
export WMS_URL=$S WMS_TOKEN=$TOK LIVEAV_TMP=$SMOKE_OUT
rig() { # rig <name> <browser> <args...>
  local name=$1 br=$2; shift 2
  node "$here/rig.mjs" "$br" "$SMOKE_OUT/liveav/$name.json" --ref "$media/ref.mp4" "$@" >"$SMOKE_OUT/liveav/$name.result.json" 2>>"$LOG"
  local code=$?
  node -e '
    const text = require("fs").readFileSync(process.argv[1], "utf8")
    if (!text.trim()) { console.log(`FAIL ${process.argv[2]}: the browser run itself failed (its error is in the step log)`); process.exit(0) }
    const a = JSON.parse(text)
    for (const s of a.steps) console.log(`${s.fails.length ? "FAIL" : "ok  "} ${process.argv[2]} ${s.step}: picture ${s.firstPictureMs} ms, moving ${s.firstMovingMs} ms, still with sound ${s.frozenWithSoundMs} ms, sound vs picture ${s.av.median} ms [${s.av.min}, ${s.av.max}] over ${s.av.pairs} flashes${s.fails.length ? " | " + s.fails.join("; ") : ""}`)
  ' "$SMOKE_OUT/liveav/$name.result.json" "$name" 2>&1 | tee -a "$SMOKE_OUT/liveav.txt"
  return $code
}
mkdir -p "$SMOKE_OUT/liveav"
bad=0
for br in $BROWSERS; do
  rig "$br-main" "$br" --plan "ref@12,$CB@75,up@30,down@30,pause:8@20" --secs 30 || bad=1
  rig "$br-mpeg2" "$br" --plan "ref@12,$CM@40" || bad=1
done
if [ "$set" = all ]; then
  rig chromium-throttled chromium --throttle --plan "ref@12,$CB@60,$CM@40" || bad=1
  rig chromium-phone chromium --phone --plan "ref@12,$CB@60" || bad=1
  for name in DLAV FLAV; do rig "chromium-$name" chromium --plan "ref@12,$(key $name)@40" || bad=1; done
fi
[ $bad = 0 ] || fail "a viewer would have noticed: see liveav.txt"
finish
