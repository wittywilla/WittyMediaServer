-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What each module was told of its own life, so that it hears of each step once: the version it was last told it is,
-- and whether it was last told that it's on.
CREATE TABLE module_told (
  module  TEXT PRIMARY KEY REFERENCES modules (id) ON DELETE CASCADE,
  version TEXT NOT NULL,
  is_on   INTEGER NOT NULL DEFAULT 0 CHECK (is_on IN (0, 1))
) STRICT, WITHOUT ROWID;
