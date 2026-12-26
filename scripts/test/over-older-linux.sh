#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Proves that this server, installed over one from before 0.10, takes its place: its program and service are gone, its
# data folder and port are kept, none of its files changed, and only one server runs. In throwaway containers with
# systemd, with made-up data.
#
#   scripts/test/over-older-linux.sh <folder> [debian:trixie-slim ubuntu:26.04 fedora:43 ...]
#
# The folder holds:
#   wittymediaserver-*-linux-amd64.{tar.gz,deb,rpm}       the packages being tested
#   older/wittymediaserver-*-linux-amd64.{tar.gz,deb,rpm}  the older release's
#
# Runs where Docker runs Linux containers. Writes each run's log to <folder>/results/.
set -uo pipefail

PKGS="$(cd "${1:?folder with packages}" && pwd)"; shift
IMAGES=("$@"); [ ${#IMAGES[@]} -gt 0 ] || IMAGES=(debian:trixie-slim fedora:43)
RESULTS="$PKGS/results"; mkdir -p "$RESULTS"
FAILED=0

for image in "${IMAGES[@]}"; do
  slug="${image//[:\/]/-}"
  tag="wms-over-older-$slug"
  case "$image" in
    fedora*|rocky*|alma*|opensuse*) kind=rpm; prep='dnf install -y systemd procps-ng findutils hostname shadow-utils curl tar gzip' ;;
    *) kind=deb; prep='apt-get update && apt-get install -y --no-install-recommends systemd systemd-sysv procps curl ca-certificates' ;;
  esac
  docker build -q -t "$tag" - >"$RESULTS/$slug-image.log" 2>&1 <<EOF
FROM $image
RUN $prep
CMD ["/sbin/init"]
EOF
  if [ $? -ne 0 ]; then echo "FAILED to prepare $image: see $RESULTS/$slug-image.log"; FAILED=1; continue; fi

  for way in archive-archive archive-package package-package package-drop-in; do
    log="$RESULTS/over-older-$slug-$way.log"
    name="wms-over-$slug-$way"
    docker rm -f "$name" >/dev/null 2>&1
    docker run -d --name "$name" --privileged --cgroupns=host -v /sys/fs/cgroup:/sys/fs/cgroup:rw -v "$PKGS:/pkgs:ro" --tmpfs /run --tmpfs /tmp "$tag" >"$log" 2>&1
    for _ in $(seq 1 30); do docker exec "$name" systemctl is-system-running 2>/dev/null | grep -Eq 'running|degraded' && break; sleep 1; done
    docker exec -i -e KIND="$kind" -e WAY="$way" "$name" bash -s >>"$log" 2>&1 <<'SCRIPT'
set -u
fail() { echo "FAIL: $*"; journalctl -u wittymediaserver --no-pager -n 30; exit 1; }
say() { echo; echo "##### $*"; }
install_pkg() {
  if [ "$KIND" = deb ]; then DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends "$@" >/tmp/out 2>&1
  else dnf install -y "$@" >/tmp/out 2>&1; fi || { cat /tmp/out; fail "installing $*"; }
  tail -n 6 /tmp/out
}
unpack() { mkdir -p "$2" && tar -xzf "$1" -C "$2" --strip-components=1; }
wait_up() { # path, port
  for _ in $(seq 1 60); do curl -fsS "http://127.0.0.1:$2$1" >/dev/null 2>&1 && return 0; sleep 1; done
  fail "no answer on port $2 at $1"
}
old=$(ls /pkgs/older/wittymediaserver-*-linux-amd64.tar.gz)
new=$(ls /pkgs/wittymediaserver-*-linux-amd64.tar.gz)

say "the older server: $WAY"
DATA=/var/lib/wittymediaserver
PORT=8124
case "$WAY" in
  archive-*)
    DATA=/srv/olddata
    unpack "$old" /tmp/old
    # Its own installer takes a port and a folder.
    sh /tmp/old/install.sh --data "$DATA" --port "$PORT" >/tmp/out 2>&1 || { cat /tmp/out; fail "the older install.sh"; } ;;
  package-package)
    install_pkg "$(ls /pkgs/older/wittymediaserver-*-linux-amd64.$KIND)"
    wait_up /api/health 9797
    systemctl stop wittymediaserver
    # As its Settings, Network does.
    printf 'port = %s\n' "$PORT" > "$DATA/settings.ini"; chown wms "$DATA/settings.ini"
    systemctl start wittymediaserver ;;
  package-drop-in)
    DATA=/srv/olddata
    install_pkg "$(ls /pkgs/older/wittymediaserver-*-linux-amd64.$KIND)"
    systemctl stop wittymediaserver
    install -d -o wms -m 0750 "$DATA"
    mkdir -p /etc/systemd/system/wittymediaserver.service.d
    printf '[Service]\nEnvironment=WMS_DATA_DIR=%s\nEnvironment=WMS_LISTEN=127.0.0.1:%s\nReadWritePaths=%s\n' "$DATA" "$PORT" "$DATA" \
      > /etc/systemd/system/wittymediaserver.service.d/override.conf
    systemctl daemon-reload; systemctl start wittymediaserver ;;
esac
wait_up /api/health "$PORT"
curl -fsS -H 'Content-Type: application/json' -H "Origin: http://127.0.0.1:$PORT" -d "{\"name\":\"tester\",\"password\":\"$(head -c 12 /dev/urandom | od -An -tx1 | tr -d ' \n')\"}" \
  "http://127.0.0.1:$PORT/api/setup" >/dev/null || fail "an account on the older server"
[ -f "$DATA/wms.db" ] || fail "the older server's data isn't in $DATA"
# Everything it has at rest: its own copy of the database's last changes goes into it when it stops.
systemctl stop wittymediaserver
(cd "$DATA" && find . -type f ! -name README.txt -print0 | sort -z | xargs -0 sha256sum) > /tmp/before.txt
wc -l < /tmp/before.txt
systemctl start wittymediaserver; wait_up /api/health "$PORT"
old_pid=$(systemctl show -p MainPID --value wittymediaserver)

say "this server over it"
case "$WAY" in
  *-archive) unpack "$new" /tmp/new; sh /tmp/new/install.sh >/tmp/out 2>&1 || { cat /tmp/out; fail "install.sh"; }; cat /tmp/out ;;
  *) install_pkg "$(ls /pkgs/wittymediaserver-*-linux-amd64.$KIND)" ;;
esac
grep -q ":$PORT/" /tmp/out || fail "it doesn't say the port it answers on"
wait_up /api/v2/health "$PORT"
systemctl is-enabled wittymediaserver || fail "it won't start with the computer"
[ ! -e "/proc/$old_pid" ] || fail "the older server still runs"
[ "$(pgrep -fc 'wittymediaserver.* serve|wittymediaserver$')" -le 1 ] || { ps ax; fail "two servers"; }
ps -o user=,args= -C wittymediaserver
[ -f "$DATA/server.db" ] || fail "it didn't start in the older server's folder"
[ "$DATA" = /var/lib/wittymediaserver ] || [ ! -f /var/lib/wittymediaserver/server.db ] || fail "it started a second folder"
case "$WAY" in archive-package) [ ! -e /etc/systemd/system/wittymediaserver.service ] || fail "the older service stayed"
  [ ! -e /opt/wittymediaserver/bin ] || fail "the older program stayed" ;; esac

say "the older server's files"
sleep 20
systemctl restart wittymediaserver; wait_up /api/v2/health "$PORT"
# Its logs and its lock are both servers' own, and it notes itself how it ended when the installer stops it. Everything
# else is as it was.
(cd "$DATA" && grep -v -e ' ./logs/' -e ' ./instance' -e ' ./crash/last-run.json$' -e ' ./crash/runs.json$' /tmp/before.txt | sha256sum -c --quiet) || fail "a file of the older server changed or is gone"
echo ALLPASSED
SCRIPT
    if tail -n 1 "$log" | grep -q ALLPASSED; then echo "passed: $image, $way"
    else echo "FAILED: $image, $way: $log"; tail -n 25 "$log"; FAILED=1; fi
    docker rm -f "$name" >/dev/null 2>&1
  done
done
exit $FAILED
