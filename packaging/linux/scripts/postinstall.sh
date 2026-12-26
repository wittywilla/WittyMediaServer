#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# After the files go in: the data folder, and the service running.
# deb: $1 is "configure". rpm: $1 is 1 on a first install, 2 on an upgrade.
set -e

DATA=/var/lib/wittymediaserver

# What an earlier install was given, in drop-ins: its account, its folder and its port.
DROP_INS=/etc/systemd/system/wittymediaserver.service.d
dropped() { cat "$DROP_INS"/*.conf 2>/dev/null | sed -n "$1" | tail -n 1; }
RUN_AS=$(dropped 's/^User=//p')
[ -n "$RUN_AS" ] || RUN_AS=wms
SERVICE_DATA=$(dropped 's/^Environment="\{0,1\}WITTY_DATA_DIR=\([^"]*\)"\{0,1\}[[:space:]]*$/\1/p')
[ -n "$SERVICE_DATA" ] || SERVICE_DATA=$DATA

install -d -m 0750 -o "$RUN_AS" "$DATA"
# Hardware transcoding reads the GPU devices.
for g in video render; do
  if getent group "$g" >/dev/null 2>&1; then usermod -aG "$g" "$RUN_AS" 2>/dev/null || true; fi
done

# The port, to say where to go: chosen in Settings, Network, or by listen in the data folder's config.toml.
PORT=$(sed -n 's/^[[:space:]]*listen[[:space:]]*=[[:space:]]*"[^"]*:\([0-9][0-9]*\)".*/\1/p' "$SERVICE_DATA/config.toml" 2>/dev/null | head -n 1)
# Else the one a server from before 0.10 had, which this one starts on.
if [ -z "$PORT" ]; then PORT=$(dropped 's/^Environment="\{0,1\}W[A-Z]*_LISTEN=[^"]*:\([0-9][0-9]*\)"\{0,1\}[[:space:]]*$/\1/p'); fi
if [ -z "$PORT" ]; then
  PORT=$(sed -n 's/^[[:space:]]*port[[:space:]]*=[[:space:]]*\([0-9][0-9]*\).*/\1/p' "$SERVICE_DATA/settings.ini" 2>/dev/null | head -n 1)
fi
[ -n "$PORT" ] || PORT=9797

if command -v update-desktop-database >/dev/null 2>&1; then update-desktop-database -q /usr/share/applications 2>/dev/null || true; fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then gtk-update-icon-cache -q /usr/share/icons/hicolor 2>/dev/null || true; fi

# Containers and chroots may have no systemd running. The files are still right.
if [ -d /run/systemd/system ] && command -v systemctl >/dev/null 2>&1; then
  systemctl daemon-reload
  if systemctl is-enabled wittymediaserver >/dev/null 2>&1 && systemctl is-active wittymediaserver >/dev/null 2>&1; then
    systemctl restart wittymediaserver
  else
    systemctl enable wittymediaserver >/dev/null 2>&1 || true
    systemctl start wittymediaserver
  fi
fi
cat <<EOF

WittyMediaServer is installed. Open http://$(hostname 2>/dev/null || echo localhost):$PORT/ to finish setup.
Status:  systemctl status wittymediaserver
Remove:  sudo wittymediaserver --uninstall (asks about your data)

EOF
exit 0
