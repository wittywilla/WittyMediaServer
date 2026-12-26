#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Before the files go in: the service's own account, and taking over from a copy that install.sh set up, keeping its
# data folder, port and account. Its data isn't touched.
set -e

DATA=/var/lib/wittymediaserver
OLD_UNIT=/etc/systemd/system/wittymediaserver.service
DROP_IN_DIR=/etc/systemd/system/wittymediaserver.service.d
DROP_IN=$DROP_IN_DIR/upgraded-from-install-sh.conf

if [ -f "$OLD_UNIT" ] && grep -Eq '^ExecStart=.*/(wms|wittymediaserver) serve' "$OLD_UNIT"; then
  # The names a server from before 0.10 had for its folder and address start with WMS.
  said() { sed -n "s/^Environment=\"\{0,1\}\(WITTY\|WMS\)_$1=\([^\"]*\)\"\{0,1\}[[:space:]]*\$/\2/p" "$OLD_UNIT" | head -n 1; }
  old_user=$(sed -n 's/^User=//p' "$OLD_UNIT" | head -n 1)
  old_data=$(said DATA_DIR)
  old_listen=$(said LISTEN)
  old_prefix=$(sed -n 's/^ExecStart=\(.*\)\/\(bin\/wittymediaserver\|wms\) serve.*/\1/p' "$OLD_UNIT" | head -n 1)
  if command -v systemctl >/dev/null 2>&1; then
    systemctl stop wittymediaserver >/dev/null 2>&1 || true
    systemctl disable wittymediaserver >/dev/null 2>&1 || true
  fi
  # What was different from the defaults carries over.
  carry() {
    if [ -n "$old_user" ] && [ "$old_user" != wms ]; then echo "User=$old_user"; fi
    if [ -n "$old_data" ] && [ "$old_data" != "$DATA" ]; then
      echo "Environment=\"WITTY_DATA_DIR=$old_data\""
      echo "ReadWritePaths=\"$old_data\""
    fi
    case "$old_listen" in "" | :9797 | 0.0.0.0:9797) ;; *) echo "Environment=\"WMS_LISTEN=$old_listen\"" ;; esac
  }
  if [ -n "$(carry)" ]; then
    mkdir -p "$DROP_IN_DIR"
    {
      echo "# Carried over from an earlier install. Change it with: sudo systemctl edit wittymediaserver"
      echo "# WMS_LISTEN is the port the earlier server had. One chosen in Settings, Network wins over it."
      echo "[Service]"
      carry
    } > "$DROP_IN"
  fi
  rm -f "$OLD_UNIT"
  old_ini="$old_prefix/settings.ini"
  # The old program, known files only: someone's data folder may be in there, and a folder that isn't ours alone, such
  # as /usr/local, has other programs' files beside them.
  case "$old_prefix" in
    /*wittymediaserver* | /*WittyMediaServer*)
      for f in wms wittyplay-host WittyMediaServer icon.png wittymediaserver.desktop install.sh package-info.json \
               LICENSE NOTICE README.md CHANGELOG.md THIRD_PARTY_LICENSES.md; do
        rm -f "$old_prefix/$f"
      done
      rm -rf "$old_prefix/bin" "$old_prefix/docs" "$old_prefix/share" "$old_prefix/.update" ;;
    /*) rm -f "$old_prefix/bin/wittymediaserver" "$old_prefix/wms" ;;
  esac
  rm -f /usr/local/share/applications/wittymediaserver.desktop
fi

# A folder given to the service of a server from before 0.10, in a drop-in, keeps being its folder.
for f in "$DROP_IN_DIR"/*.conf; do
  [ -f "$f" ] || continue
  sed -i 's/^\(Environment="\{0,1\}\)WMS_DATA_DIR=/\1WITTY_DATA_DIR=/' "$f"
done

# The port someone set by hand beside the program of a server from before 0.10: the file goes with that program. The
# data folder's copy wins, and an address given to the service wins over both.
port_in() { sed -n 's/^[[:space:]]*port[[:space:]]*=[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$1" 2>/dev/null | head -n 1; }
service_data=$(cat "$DROP_IN_DIR"/*.conf 2>/dev/null | sed -n 's/^Environment="\{0,1\}WITTY_DATA_DIR=\([^"]*\)"\{0,1\}[[:space:]]*$/\1/p' | tail -n 1)
if [ -z "$(port_in "${service_data:-$DATA}/settings.ini")" ] && ! grep -qs _LISTEN= "$DROP_IN_DIR"/*.conf; then
  port=$(port_in "${old_ini:-/usr/lib/wittymediaserver/settings.ini}")
  if [ -n "$port" ] && [ "$port" != 9797 ]; then
    mkdir -p "$DROP_IN_DIR"
    printf '# The port the earlier server had. One chosen in Settings, Network wins over it.\n[Service]\nEnvironment="WMS_LISTEN=:%s"\n' "$port" \
      > "$DROP_IN_DIR/port-from-before.conf"
  fi
fi

if ! id wms >/dev/null 2>&1; then
  useradd --system --home-dir "$DATA" --no-create-home --shell /usr/sbin/nologin --comment "WittyMediaServer" wms 2>/dev/null \
    || useradd -r -d "$DATA" -M -s /sbin/nologin -c "WittyMediaServer" wms
fi
exit 0
