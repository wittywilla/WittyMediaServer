-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- A title one account left for another, with a short line. It waits until the recipient dismisses it. One title from one
-- person waits once.
CREATE TABLE title_notes (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  from_id    INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  to_id      INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  line       TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX title_notes_once ON title_notes (to_id, from_id, item_id);
CREATE INDEX title_notes_item ON title_notes (item_id);
