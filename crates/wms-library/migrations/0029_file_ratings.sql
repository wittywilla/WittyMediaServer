-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The content rating a module gave a file it wrote, before the file was there: the item a scan makes of the file has it
-- from its first moment. `item_id` is the item it was last given to; one made again of the file is given it again.
CREATE TABLE file_ratings (
  path    TEXT PRIMARY KEY,
  system  TEXT NOT NULL,
  value   TEXT NOT NULL,
  item_id INTEGER
) STRICT, WITHOUT ROWID;
