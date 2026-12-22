-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What profiles with limits watched and were refused, for whoever looks after them. One row a day for each title.
-- A title keeps its name here, so a day still reads well after the title is gone.
CREATE TABLE profile_watched (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  -- The day, as YYYYMMDD on the server's calendar.
  day        INTEGER NOT NULL,
  item_id    INTEGER NOT NULL,
  title      TEXT NOT NULL,
  -- The show an episode is from.
  show       TEXT,
  ms         INTEGER NOT NULL,
  at         INTEGER NOT NULL,
  PRIMARY KEY (account_id, day, item_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE profile_refused (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  day        INTEGER NOT NULL,
  -- title, feature or time.
  kind       TEXT NOT NULL,
  -- The item's id, the feature, or why there was no time left.
  what       TEXT NOT NULL,
  title      TEXT,
  times      INTEGER NOT NULL,
  at         INTEGER NOT NULL,
  PRIMARY KEY (account_id, day, kind, what)
) STRICT, WITHOUT ROWID;

-- The most each account may stream. No row, or 0, for no limit.
CREATE TABLE stream_limits (
  account_id INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
  max_height INTEGER NOT NULL,
  max_kbps   INTEGER NOT NULL
) STRICT;
