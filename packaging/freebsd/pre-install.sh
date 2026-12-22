#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (C) 2026 WittyWilla and contributors
# Before the files go in: the service's account.
if ! pw usershow wms >/dev/null 2>&1; then
  pw useradd wms -d /var/db/wittymediaserver -s /usr/sbin/nologin -c "WittyMediaServer"
fi
exit 0
