-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Albums and artists an administrator renamed. A song that comes in later still has the old name in its file: this says
-- where it belongs, so it joins the renamed album instead of making the old one again. `key` is the name as a scan finds
-- it and `to_key` the key of the album or artist it is now; `album` is empty for an artist.
CREATE TABLE music_names (
  library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  kind       TEXT NOT NULL CHECK (kind IN ('artist', 'album')),
  key        TEXT NOT NULL,
  owner      TEXT NOT NULL,
  album      TEXT NOT NULL DEFAULT '',
  to_key     TEXT NOT NULL,
  PRIMARY KEY (library_id, kind, key)
) STRICT, WITHOUT ROWID;
CREATE INDEX music_names_to ON music_names (library_id, kind, to_key);
