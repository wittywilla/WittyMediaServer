#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Proves that this server's image, put where an older one (from before 0.10) was, starts on the same volume and port and
# changes none of the older server's files. The older server is run from its release's archive, with the variables its
# image had, on a volume of made-up data.
#   scripts/test/over-older-docker.sh <image> <older wittymediaserver-*-linux-amd64.tar.gz>
set -uo pipefail
IMG=${1:?usage: over-older-docker.sh <image> <older archive>}
OLD=$(realpath "${2:?the older archive}")
BASE=${BASE:-debian:trixie-slim}
name=wms-over-older-$$ vol=wms-over-older-$$
cleanup() { docker rm -f "$name" >/dev/null 2>&1; docker volume rm "$vol" >/dev/null 2>&1; }
trap cleanup EXIT
fail() { echo "FAIL: $*"; docker logs "$name" 2>&1 | tail -20; exit 1; }
healthy() { # <container's port> <path>: answers there within a minute
  local port
  for _ in $(seq 1 60); do
    port=$(docker port "$name" "$1/tcp" 2>/dev/null | head -n1 | sed 's/.*://')
    [ -n "$port" ] && curl -fsS "http://127.0.0.1:$port$2" >/dev/null 2>&1 && return 0
    sleep 1
  done
  return 1
}
sums() { docker run --rm --user 1000:1000 -v "$vol:/config" "$BASE" sh -c 'cd /config && find . -type f ! -name README.txt ! -path "./logs/*" ! -name "instance*" -exec sha256sum {} + | sort -k2'; }

docker volume create "$vol" >/dev/null
docker run --rm -v "$vol:/config" "$BASE" chmod 0777 /config
# As its compose file was, with a port of the person's own.
settings=(-e WMS_DOCKER=1 -e WMS_DATA_DIR=/config -e WMS_LISTEN=:8096 -p 127.0.0.1::8096 -v "$vol:/config" --user 1000:1000)
docker create --name "$name" "${settings[@]}" -e HOME=/tmp "$BASE" \
  sh -c 'mkdir /tmp/old && tar -xzf /tmp/old.tar.gz -C /tmp/old --strip-components=1 && exec /tmp/old/bin/wittymediaserver serve' >/dev/null
docker cp "$OLD" "$name:/tmp/old.tar.gz" >/dev/null || fail "copying the older archive"
docker start "$name" >/dev/null
healthy 8096 /api/health || fail "the older server didn't answer"
docker stop -t 30 "$name" >/dev/null; docker rm "$name" >/dev/null
before=$(sums)
grep -q '\./wms\.db$' <<<"$before" || fail "the older server left no data"

docker run -d --name "$name" "${settings[@]}" "$IMG" >/dev/null
healthy 8096 /api/v2/health || fail "the new image doesn't answer on the port the older one had"
docker exec "$name" wittymediaserver health >/dev/null || fail "its own health check looks at another port"
docker exec "$name" test -f /config/server.db || fail "it didn't start on the older server's volume"
sleep 10
docker stop -t 30 "$name" >/dev/null
after=$(sums)
lost=$(comm -23 <(sort <<<"$before") <(sort <<<"$after"))
[ -z "$lost" ] || { echo "$lost"; fail "files of the older server changed or are gone"; }
echo "ok: the same volume and port, and $(wc -l <<<"$before") files as they were"
