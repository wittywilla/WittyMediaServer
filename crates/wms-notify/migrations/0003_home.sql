-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- Home automation: the one address in the house that is told when playing starts, pauses, goes on and stops. No row
-- until an administrator sets it up.
CREATE TABLE notify_home (
  one    INTEGER PRIMARY KEY CHECK (one = 1),
  is_on  INTEGER NOT NULL,
  url    TEXT NOT NULL,
  secret TEXT NOT NULL,
  -- Whether music and audiobooks count too.
  music  INTEGER NOT NULL
) STRICT;
