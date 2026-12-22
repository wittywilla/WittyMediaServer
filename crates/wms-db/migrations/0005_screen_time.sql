-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Screen time: what each account with time rules played on each day of the server's calendar, and the extra time a
-- parent gave it that day. Kept for 400 days.
CREATE TABLE screen_time (
  account_id    INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  -- The day, as YYYYMMDD.
  day           INTEGER NOT NULL,
  seconds       INTEGER NOT NULL DEFAULT 0,
  extra_seconds INTEGER NOT NULL DEFAULT 0,
  -- Until when, in seconds since 1970, a parent let it go on past its hours. 0 for never.
  extra_until   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (account_id, day)
) WITHOUT ROWID;
