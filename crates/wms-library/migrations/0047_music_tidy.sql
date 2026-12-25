-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What an administrator said to leave as it is when the server proposed tidying it, so it isn't proposed again. `key`
-- says what the proposal was about by its names, not by numbers, so it holds whatever a scan does. The rest is for the
-- list of what was left: its kind, its names, and one of the songs, albums or artists it was about.
CREATE TABLE music_tidy_left (
  library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  key        TEXT NOT NULL,
  kind       TEXT NOT NULL,
  name       TEXT NOT NULL,
  artist     TEXT NOT NULL DEFAULT '',
  item_id    INTEGER REFERENCES items (id) ON DELETE SET NULL,
  at         INTEGER NOT NULL,
  PRIMARY KEY (library_id, key)
) STRICT, WITHOUT ROWID;
CREATE INDEX music_tidy_left_item ON music_tidy_left (item_id);
