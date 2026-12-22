-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- How an administrator arranged a library's categories. A category is made from the genres of its titles; a row here
-- only says what was changed about one: another name, hidden, its place (0 for none), folded into another category, or
-- the title whose picture it shows. key is the name folded for matching.
CREATE TABLE library_categories (
  library_id  INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  key         TEXT NOT NULL,
  name        TEXT NOT NULL DEFAULT '',
  hidden      INTEGER NOT NULL DEFAULT 0,
  position    INTEGER NOT NULL DEFAULT 0,
  merged_into TEXT NOT NULL DEFAULT '',
  art_item    INTEGER REFERENCES items (id) ON DELETE SET NULL,
  PRIMARY KEY (library_id, key)
) STRICT, WITHOUT ROWID;
