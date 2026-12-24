-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Seasons an administrator doesn't collect: what they lack isn't missing.
CREATE TABLE skipped_seasons (
  show_id INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  season  INTEGER NOT NULL,
  PRIMARY KEY (show_id, season)
) WITHOUT ROWID;
