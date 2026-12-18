-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Titles an administrator took out of a library. The title and what is inside it are hidden (items.hidden) and a scan
-- leaves them hidden; restoring by path shows them again. The files are never touched.
CREATE TABLE title_removals (
  item_id    INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  library_id INTEGER NOT NULL,
  path       TEXT NOT NULL,
  title      TEXT NOT NULL,
  at         INTEGER NOT NULL
) STRICT;
CREATE INDEX title_removals_path ON title_removals (path);
CREATE INDEX title_removals_library ON title_removals (library_id, at);
