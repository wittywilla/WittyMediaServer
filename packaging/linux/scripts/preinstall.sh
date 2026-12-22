#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Before the files go in: the service's own account.
set -e

DATA=/var/lib/wittymediaserver

if ! id wms >/dev/null 2>&1; then
  useradd --system --home-dir "$DATA" --no-create-home --shell /usr/sbin/nologin --comment "WittyMediaServer" wms 2>/dev/null \
    || useradd -r -d "$DATA" -M -s /sbin/nologin -c "WittyMediaServer" wms
fi
exit 0
