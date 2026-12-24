-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The episodes a profile with a number of episodes a day has started. Only the latest day of it is kept.
CREATE TABLE profile_episodes (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  -- The day, as YYYYMMDD on the server's calendar.
  day        INTEGER NOT NULL,
  item_id    INTEGER NOT NULL,
  PRIMARY KEY (account_id, day, item_id)
) STRICT, WITHOUT ROWID;
