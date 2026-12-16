-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

ALTER TABLE accounts ADD COLUMN display_name TEXT;
-- JSON, written and read by wms-core's Limits. NULL means nobody has chosen any: the role's own apply.
ALTER TABLE accounts ADD COLUMN limits TEXT;

CREATE TABLE tasks (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  kind       TEXT NOT NULL,
  title      TEXT NOT NULL,
  state      TEXT NOT NULL CHECK (state IN ('running', 'done', 'failed', 'cancelled', 'interrupted')),
  detail     TEXT,
  started_at INTEGER NOT NULL,
  ended_at   INTEGER
) STRICT;
