#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# The A/V and stall rig (#716): the image in a container held to a small NAS's 2 processors and 2 GB plays
# each decision (direct, remux, converted, converted 10-bit HEVC) at 1×, 1.5×, 2× and 3× with the web app's
# player model (scripts/nasplay), records start-up, stalls, stalled seconds and the server's lead, then
# measures sound against picture at each speed in the real web player in a headless browser
# (web/scripts/test-avsync.mjs). Writes <out>/results.jsonl, <out>/avsync.txt and <out>/summary.md.
#
#   scripts/test/nas-rig.sh <image> [cpus] [memory] [out folder]
#
# Fails on: any stall, or an end before the end, in direct play or a remux (they don't convert the picture);
# a conversion that stops early; sound and picture apart (test-avsync's own limits). A conversion's stalls are
# reported, not failed: choosing a quality a small machine can sustain is #729 (0.9.1).
set -uo pipefail
IMG=${1:?usage: nas-rig.sh <image> [cpus] [memory] [out folder]}
CPUS=${2:-2}
MEM=${3:-2g}
OUT=${4:-nas-rig-out}
PORT=${NASPLAY_PORT:-19812}
SECONDS_EACH=${RIG_SECONDS:-60}
cd "$(dirname "$0")/../.." || exit 1
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
name=wms-nasrig-$$
vol=wms-nasrig-$$
media=$(mktemp -d)
export NASPLAY_STATE=$media/state.json
cleanup() { docker logs "$name" >"$OUT/server.log" 2>&1; docker rm -f "$name" >/dev/null 2>&1; docker volume rm "$vol" >/dev/null 2>&1; rm -rf "$media"; }
trap cleanup EXIT

. scripts/test/nas-clips.sh
nas_clips "$IMG" "$media" || exit 1
docker run -d --name "$name" --cpus "$CPUS" --memory "$MEM" --memory-swap "$MEM" \
  --read-only --tmpfs /tmp --cap-drop ALL --security-opt no-new-privileges:true \
  -p 127.0.0.1:$PORT:9797 -v "$vol":/config -v "$media":/media:ro "$IMG" >/dev/null
py=scripts/nasplay/nasplay.py
python3 $py setup --url http://127.0.0.1:$PORT --container "$name" || { docker logs "$name" 2>&1 | tail -40; exit 1; }

: >"$OUT/results.jsonl"
fails=0
# title | decision it must get | whether a stall fails the run
for clip in "Kilo|direct|1" "Oslo|remux|1" "Lima|transcode|0" "Nova|transcode|0"; do
  IFS='|' read -r title want strict <<<"$clip"
  for rate in 1 1.5 2 3; do
    echo "== $title ($want) at ${rate}x, $CPUS CPU, $MEM"
    line=$(python3 $py play --container "$name" --title "$title" --rate "$rate" --client hlsjs --expect "$want" --until "$SECONDS_EACH" --timeout 600 2>"$OUT/play.err")
    rc=$?
    [ -n "$line" ] || line="{\"title\": \"$title\", \"rate\": $rate, \"result\": \"error\", \"error\": $(tail -1 "$OUT/play.err" | python3 -c 'import json,sys;print(json.dumps(sys.stdin.read().strip()))')}"
    echo "$line" | python3 -c "import json,sys; d=json.loads(sys.stdin.read()); d.update(want='$want', strict=$strict, cpus='$CPUS', memory='$MEM'); print(json.dumps(d))" >>"$OUT/results.jsonl"
    echo "$line"
    bad=$(python3 - "$line" "$strict" "$rc" <<'PY'
import json, sys
d, strict, rc = json.loads(sys.argv[1]), sys.argv[2] == '1', int(sys.argv[3])
early = d.get('result') != 'end' or d.get('reached', 0) < d.get('of', 0) - 1
print('1' if rc or early or (strict and d.get('stalls')) else '0')
PY
)
    [ "$bad" = 1 ] && { echo "FAIL: $title at ${rate}x"; fails=$((fails + 1)); }
  done
done

browser=${WV_BROWSER:-$(command -v google-chrome || command -v chromium || true)}
avsync=skipped
if [ -n "$browser" ] && command -v node >/dev/null; then
  ids=$(python3 - "$NASPLAY_STATE" <<'PY'
import json, sys, urllib.request
st = json.load(open(sys.argv[1]))
r = urllib.request.Request(st['url'] + '/api/v2/items?limit=100&kind=movie', headers={'Authorization': 'Bearer ' + st['token']})
print(' '.join(str(i['id']) for i in json.load(urllib.request.urlopen(r))['items'] if i["title"] in ("Kilo", "Lima")))
PY
)
  echo "== A/V sync in the web player (Kilo direct, Lima converted)"
  avsync=0
  WV_BROWSER=$browser WMS_URL=http://127.0.0.1:$PORT WMS_TOKEN=$(python3 -c "import json,sys;print(json.load(open(sys.argv[1]))['token'])" "$NASPLAY_STATE") \
    node web/scripts/test-avsync.mjs $ids >"$OUT/avsync.txt" 2>&1 || avsync=$?
  cat "$OUT/avsync.txt"
  [ "$avsync" = 0 ] || fails=$((fails + 1))
fi

python3 - "$OUT" "$avsync" <<'PY'
import json, sys
out, av = sys.argv[1], sys.argv[2]
rows = [json.loads(l) for l in open(f'{out}/results.jsonl') if l.strip()]
md = [f"## NAS rig: {rows[0].get('cpus', '?')} CPUs, {rows[0].get('memory', '?')}" if rows else '## NAS rig', '',
      '| Clip | Decision | Rate | Start-up | Stalls | Stalled | Lead min | Lead avg | Reached | Result |', '|---|---|---|---|---|---|---|---|---|---|']
for d in rows:
    md.append(f"| {d.get('title')} | {d.get('decision') or d.get('want')} | {d.get('rate')}× | {d.get('startup', '—')} s | {d.get('stalls', '—')} | {d.get('stallSec', '—')} s | "
              f"{d.get('leadMin', '—')} s | {d.get('leadAvg', '—')} s | {d.get('reached', '—')} of {d.get('of', '—')} s | {d.get('result')} |")
md += ['', f"A/V sync (test-avsync.mjs): {'passed' if av == '0' else 'skipped (no browser)' if av == 'skipped' else 'FAILED, exit ' + av}", '']
try:
    md += ['```', open(f'{out}/avsync.txt').read().strip()[-3000:], '```']
except FileNotFoundError:
    pass
open(f'{out}/summary.md', 'w').write('\n'.join(md) + '\n')
PY
cat "$OUT/summary.md"
[ $fails -eq 0 ] || { echo "FAIL: $fails checks failed"; exit 1; }
echo "ok: direct and remux with no stall at 1x-3x, conversions to the end, sound and picture together"
