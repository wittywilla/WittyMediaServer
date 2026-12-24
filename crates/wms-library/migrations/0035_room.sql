-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Making room: the titles an administrator picked, and those moved to a holding folder on their own drive. A held title
-- can be put back until its day; then its files are deleted.
CREATE TABLE room_picks (
  item_id INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE
);
CREATE TABLE held_titles (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  item_id  INTEGER REFERENCES items (id) ON DELETE SET NULL,
  -- The path the title was removed under: title_removals.path.
  path     TEXT NOT NULL,
  title    TEXT NOT NULL,
  size     INTEGER NOT NULL,
  -- The name of its folder in the holding folder of each library folder it had files in.
  folder   TEXT NOT NULL UNIQUE,
  -- JSON: [[library folder, path in it], ...].
  files    TEXT NOT NULL,
  held_at  INTEGER NOT NULL,
  goes_at  INTEGER NOT NULL
);
CREATE INDEX held_titles_item ON held_titles (item_id);
