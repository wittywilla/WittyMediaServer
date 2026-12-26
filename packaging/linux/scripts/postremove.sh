#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# After the files have gone. `apt remove` and `dnf remove` keep your library, accounts and
# settings. `apt purge` removes everything the server made, down to its account, as purge
# always does. Only names the server made: recorded TV, backups, library folders and anything
# someone put in the data folder stay, and it says so.
# deb: $1 is remove, purge or upgrade. rpm: $1 is 0 on removal, 1 on upgrade.
set -e

DATA=/var/lib/wittymediaserver

reload() {
  if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
    systemctl daemon-reload >/dev/null 2>&1 || true
  fi
}

purge_data() {
  dir=$1
  [ -d "$dir" ] || return 0
  # The names the server makes (crates/wms-update/src/uninstall/data.rs), and nothing else.
  for name in server.db server.db-wal server.db-shm server.lock instance.lock \
              instance.pid tray.lock run running statistics.json low-drives.json weekly-letter data-location.toml config.toml config.toml.part cache transcode logs \
              crash diagnostics certs branding channel-logos clone-guides bumpers read-aloud separator lyrics-corrections \
              modules module-data module-data-before module-cache module-events module-native \
              module-pictures module-stores module-tmp media-extras themes metadata setup-code.txt update-withdrawn.json restore-staged \
              restore-request.json restore-result.json repair-request.json repair-result.json \
              reset-request.json reset-result.json instance.json from-go README.txt move-request.json move-result.json \
              moved-from.json MOVED.txt .wms-moving service.log; do
    rm -rf "${dir:?}/$name"
  done
  rm -rf "${dir:?}"/before-reset-* "${dir:?}"/repair-stage-*
  # An empty folder is nothing to keep. What libraries made by modules hold always stays.
  find "$dir/library-storage" -depth -type d -empty -delete 2>/dev/null || true
  rmdir "$dir/recordings" "$dir/backups" 2>/dev/null || true
  if ! rmdir "$dir" 2>/dev/null; then
    echo "Left in $dir, because it wasn't made by WittyMediaServer, or holds your recordings or backups:"
    ls -A "$dir" | sed 's/^/  /'
  fi
}

case "$1" in
  purge)
    purge_data "$DATA"
    rm -f /etc/wittymediaserver/config.toml
    rmdir /etc/wittymediaserver 2>/dev/null || true
    # What an install over an earlier one carried over.
    rm -f /etc/systemd/system/wittymediaserver.service.d/upgraded-from-install-sh.conf \
          /etc/systemd/system/wittymediaserver.service.d/port-from-before.conf
    rmdir /etc/systemd/system/wittymediaserver.service.d 2>/dev/null || true
    if id wms >/dev/null 2>&1; then userdel wms >/dev/null 2>&1 || true; fi
    if getent group wms >/dev/null 2>&1; then groupdel wms >/dev/null 2>&1 || true; fi
    reload
    ;;
  remove|0)
    reload
    echo "Your library, accounts and settings are still in $DATA."
    case "$1" in
      remove) echo "To delete them too: sudo apt purge wittymediaserver" ;;
      0) echo "To delete them too: sudo rm -rf $DATA /etc/wittymediaserver, then sudo userdel wms. Your media files aren't in there." ;;
    esac
    ;;
esac
exit 0
