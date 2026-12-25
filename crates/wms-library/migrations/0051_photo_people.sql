-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Who is in a photo, by the names somebody's photo program wrote into the file. The server looks for no faces itself.
CREATE TABLE photo_people (
  item_id INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  name    TEXT    NOT NULL COLLATE NOCASE,
  PRIMARY KEY (item_id, name)
) STRICT, WITHOUT ROWID;
CREATE INDEX photo_people_name ON photo_people (name);

-- Photos read before are read once more at the next scan, for these names.
UPDATE photo_facts SET modified = -1;
