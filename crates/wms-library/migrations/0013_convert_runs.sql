-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What conversions did, kept across restarts (LIB2-120): the newest 20 finished runs of each kind for each library.
-- `kind` is transcode (a library converted to a recipe) or wittyinfo (NFO, pictures and skips gathered into
-- .wittyinfo files, or spread back out). `record` is the run as JSON. A run that was not finished when the server
-- stopped is marked interrupted at the next start.
CREATE TABLE convert_runs (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  library_id INTEGER NOT NULL,
  kind       TEXT NOT NULL CHECK (kind IN ('transcode', 'wittyinfo')),
  finished   INTEGER NOT NULL DEFAULT 0,
  at         INTEGER NOT NULL,
  record     TEXT NOT NULL
) STRICT;
CREATE INDEX convert_runs_by_library ON convert_runs (library_id, kind, id);

-- What an automatic conversion did to a file, so it isn't tried again until the file or the recipe changes (LIB2-109).
CREATE TABLE convert_memo (
  path    TEXT NOT NULL,
  policy  TEXT NOT NULL,
  size    INTEGER NOT NULL,
  mtime   INTEGER NOT NULL,
  outcome TEXT NOT NULL,
  at      INTEGER NOT NULL,
  PRIMARY KEY (path, policy)
) STRICT, WITHOUT ROWID;

-- The conversion settings (key `settings`) and each library's rule (key `rule:<library id>`), as JSON (LIB2-108).
CREATE TABLE convert_config (
  key  TEXT NOT NULL PRIMARY KEY,
  json TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- The connection to a separately installed transcode manager (LIB2-121). The API key is in a column of its own and is
-- never read back out to a client.
CREATE TABLE convert_manager (
  id      INTEGER PRIMARY KEY CHECK (id = 1),
  link    TEXT NOT NULL,
  api_key TEXT NOT NULL DEFAULT ''
) STRICT;
