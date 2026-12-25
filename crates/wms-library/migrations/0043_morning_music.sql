-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Music that starts by itself in the morning: one choice for each account.
CREATE TABLE morning_music (
  account_id  INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
  on_now      INTEGER NOT NULL DEFAULT 0,
  -- Minutes after midnight on the server's clock.
  at          INTEGER NOT NULL,
  -- every, week or weekend.
  days        TEXT NOT NULL,
  device      TEXT NOT NULL,
  device_name TEXT NOT NULL DEFAULT '',
  -- liked, list:<collection> or title:<album>.
  play        TEXT NOT NULL,
  -- How loud it gets, in hundredths, and in how many minutes.
  loud        INTEGER NOT NULL,
  grows       INTEGER NOT NULL,
  -- The day it last began, such as 2026-12-25.
  last_day    TEXT NOT NULL DEFAULT ''
) STRICT;
