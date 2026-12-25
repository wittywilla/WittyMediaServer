-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Special features an administrator asked the server to download. Only the source's own names are kept; the address and
-- the license are asked of the source again when the download starts. AUTOINCREMENT: a number names a part file, and is
-- never used twice.
CREATE TABLE special_downloads (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  item_id INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  account_id INTEGER NOT NULL,
  source TEXT NOT NULL,
  ref TEXT NOT NULL,
  file TEXT NOT NULL,
  title TEXT NOT NULL,
  kind TEXT NOT NULL,
  state TEXT NOT NULL DEFAULT 'waiting' CHECK (state IN ('waiting', 'running', 'paused', 'failed', 'done')),
  got INTEGER NOT NULL DEFAULT 0,
  size INTEGER,
  mark TEXT NOT NULL DEFAULT '',
  error TEXT NOT NULL DEFAULT '',
  special_id INTEGER,
  created_at INTEGER NOT NULL
);
