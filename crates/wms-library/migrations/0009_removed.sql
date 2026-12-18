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

-- Titles moved to another library. The files stay where they are, so the library that now holds a title may not have
-- the file in its folders: a scan of it leaves such a title alone instead of marking it missing. Each row is a title
-- or something inside it (an episode, a season).
CREATE TABLE library_moves (
  item_id      INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  from_library INTEGER NOT NULL,
  to_library   INTEGER NOT NULL,
  title        TEXT NOT NULL,
  moved_at     INTEGER NOT NULL
) STRICT;
CREATE INDEX library_moves_to ON library_moves (to_library);
