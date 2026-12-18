-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- What a scan needs to remember between runs. Owned by wms-library's scan job.

-- Which scan last saw the file (the scan's start in milliseconds). A file no scan has seen since its start, in a
-- folder the scan could read, is missing; a scan keeps no list of paths in memory for this (LIB-011).
ALTER TABLE media_files ADD COLUMN seen INTEGER NOT NULL DEFAULT 0;
-- When the file was last read in full, Unix seconds. A full rescan that a restart cut short reads again only what it
-- has not read since it began (LIB-002).
ALTER TABLE media_files ADD COLUMN read_at INTEGER NOT NULL DEFAULT 0;
CREATE INDEX media_files_seen ON media_files (seen);

-- Playlist files found in a music library (LIB-080): the songs of the library each one names, in order.
CREATE TABLE playlist_files (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  path       TEXT NOT NULL,
  name       TEXT NOT NULL,
  format     TEXT NOT NULL,
  modified   INTEGER NOT NULL DEFAULT 0,
  missing    INTEGER NOT NULL DEFAULT 0,
  seen       INTEGER NOT NULL DEFAULT 0,
  UNIQUE (library_id, path)
) STRICT;

CREATE TABLE playlist_songs (
  playlist_id INTEGER NOT NULL REFERENCES playlist_files (id) ON DELETE CASCADE,
  position    INTEGER NOT NULL,
  item_id     INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  PRIMARY KEY (playlist_id, position)
) STRICT, WITHOUT ROWID;
