-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Where the disc of a title is kept in the house, and who borrowed it since when (a day, as seconds since 1970; 0 while
-- nobody has it).
CREATE TABLE disc_places (
  item_id INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  place   TEXT NOT NULL DEFAULT '',
  lent_to TEXT NOT NULL DEFAULT '',
  lent_at INTEGER NOT NULL DEFAULT 0
) STRICT;
