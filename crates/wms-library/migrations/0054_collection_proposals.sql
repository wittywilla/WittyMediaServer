-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The suggested collections a person has answered, made or turned down. An answered one isn't suggested again.
CREATE TABLE collection_proposals (
  key         TEXT PRIMARY KEY,
  made        INTEGER NOT NULL,
  answered_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
