-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- The library and playback: titles, their files, what was read from them, pictures, people, and where each account got
-- to. Times are Unix seconds, lengths are milliseconds. Owned by wms-library, on its own track of steps (area "library").

-- Each library's options beyond its name, kind and folders, as JSON (naming rules, metadata language, rating country,
-- whether NFO files are read or written...). Read through wms-library, which knows the defaults.
CREATE TABLE library_options (
  library_id   INTEGER PRIMARY KEY REFERENCES libraries (id) ON DELETE CASCADE,
  options      TEXT NOT NULL DEFAULT '{}',
  last_scan_at INTEGER
) STRICT;

-- Every title is an item, in one tree: a show holds seasons, a season holds episodes, an album artist holds albums and
-- an album holds tracks. A film or a video has no parent.
CREATE TABLE items (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  library_id    INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  parent_id     INTEGER REFERENCES items (id) ON DELETE CASCADE,
  kind          TEXT NOT NULL,
  -- What makes it the same title on the next scan: a folder for a show, a file for a film, "artist\nalbum" for an album.
  key           TEXT NOT NULL,
  title         TEXT NOT NULL,
  sort_title    TEXT NOT NULL,
  original_title TEXT,
  -- Its number in its parent (season number, episode number, track number). index_end for a file of several episodes.
  number        INTEGER,
  number_end    INTEGER,
  disc_number   INTEGER,
  year          INTEGER,
  released      TEXT,
  overview      TEXT,
  tagline       TEXT,
  -- JSON arrays of strings.
  genres        TEXT NOT NULL DEFAULT '[]',
  studios       TEXT NOT NULL DEFAULT '[]',
  tags          TEXT NOT NULL DEFAULT '[]',
  rating        REAL,
  content_rating TEXT,
  -- The youngest age that may see it, from content_rating and the library's rating country. NULL: unrated.
  min_age       INTEGER,
  runtime_ms    INTEGER,
  -- Music.
  artist        TEXT,
  album_artist  TEXT,
  album         TEXT,
  -- JSON object of service ids: {"tmdb":"603","imdb":"tt0133093"}.
  ids           TEXT NOT NULL DEFAULT '{}',
  -- Where each field came from, and which ones the owner locked: JSON objects keyed by field name.
  sources       TEXT NOT NULL DEFAULT '{}',
  locks         TEXT NOT NULL DEFAULT '[]',
  -- unmatched, matched, needs-look, manual.
  match_state   TEXT NOT NULL DEFAULT 'unmatched',
  -- Everything else, kind by kind, as JSON (network and status for shows, extra type, audio format...).
  extra         TEXT NOT NULL DEFAULT '{}',
  missing       INTEGER NOT NULL DEFAULT 0,
  hidden        INTEGER NOT NULL DEFAULT 0,
  added_at      INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL,
  -- Set when the next describe pass should look this title up.
  describe      INTEGER NOT NULL DEFAULT 0,
  UNIQUE (library_id, kind, key)
) STRICT;
CREATE INDEX items_parent ON items (parent_id, number);
CREATE INDEX items_library ON items (library_id, kind, sort_title);
CREATE INDEX items_added ON items (library_id, added_at);
CREATE INDEX items_describe ON items (describe) WHERE describe = 1;

-- The files of a playable item. A film in two parts has two, numbered from 0.
CREATE TABLE media_files (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  part       INTEGER NOT NULL DEFAULT 0,
  path       TEXT NOT NULL UNIQUE,
  size       INTEGER NOT NULL,
  -- Nanoseconds, as the file system says.
  modified   INTEGER NOT NULL,
  -- The file system's own id (inode, or the file index on Windows), to notice a move.
  file_id    TEXT,
  -- What the probe found, as wms-media's MediaInfo in JSON. NULL until probed.
  probe      TEXT,
  -- Which reader filled probe: rust or ffprobe.
  probed_by  TEXT,
  missing    INTEGER NOT NULL DEFAULT 0,
  UNIQUE (item_id, part)
) STRICT;

-- Subtitles, lyrics and other files that belong to an item but aren't it.
CREATE TABLE side_files (
  item_id  INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  role     TEXT NOT NULL,
  path     TEXT NOT NULL,
  -- JSON: language, forced, sdh, default, title, format.
  facts    TEXT NOT NULL DEFAULT '{}',
  PRIMARY KEY (item_id, role, path)
) STRICT, WITHOUT ROWID;

-- An item's pictures. source: beside (a file next to the media), embedded, made (by the server), or a service name.
CREATE TABLE item_pictures (
  item_id  INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  role     TEXT NOT NULL CHECK (role IN ('poster', 'backdrop', 'logo', 'thumbnail', 'banner', 'cover')),
  source   TEXT NOT NULL,
  -- A path for beside, a path into the image cache otherwise. Never a web address: those are fetched and kept first.
  location TEXT NOT NULL,
  width    INTEGER,
  height   INTEGER,
  PRIMARY KEY (item_id, role)
) STRICT, WITHOUT ROWID;

-- What happened to a title's details, for undo.
CREATE TABLE item_history (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  batch      TEXT NOT NULL,
  action     TEXT NOT NULL,
  account_id INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
  -- The fields as they were, as JSON.
  before     TEXT NOT NULL,
  at         INTEGER NOT NULL,
  undone     INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX item_history_item ON item_history (item_id, id);

-- Match suggestions for titles that need a look.
CREATE TABLE match_suggestions (
  item_id    INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  -- JSON array of candidates with score and reasons.
  candidates TEXT NOT NULL,
  at         INTEGER NOT NULL
) STRICT;

-- A library's naming rules (LIB-030).
CREATE TABLE library_rules (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  position   INTEGER NOT NULL,
  pattern    TEXT NOT NULL,
  lookup     TEXT NOT NULL DEFAULT 'auto',
  tags       TEXT NOT NULL DEFAULT '[]',
  extra      TEXT NOT NULL DEFAULT '',
  enabled    INTEGER NOT NULL DEFAULT 1
) STRICT;

CREATE TABLE people (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  name       TEXT NOT NULL,
  -- The name folded for matching.
  key        TEXT NOT NULL,
  sort_name  TEXT NOT NULL,
  ids        TEXT NOT NULL DEFAULT '{}',
  photo      TEXT,
  details    TEXT NOT NULL DEFAULT '{}',
  details_at INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX people_key ON people (key);

CREATE TABLE credits (
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  person_id  INTEGER NOT NULL REFERENCES people (id) ON DELETE CASCADE,
  source     TEXT NOT NULL,
  role       TEXT NOT NULL,
  department TEXT NOT NULL DEFAULT '',
  job        TEXT NOT NULL DEFAULT '',
  character  TEXT NOT NULL DEFAULT '',
  position   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (item_id, person_id, role, job, character)
) STRICT, WITHOUT ROWID;
CREATE INDEX credits_person ON credits (person_id);

-- Intro, credits and other sections. source: file, chapters, detected or manual.
CREATE TABLE markers (
  item_id  INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  kind     TEXT NOT NULL,
  source   TEXT NOT NULL,
  start_ms INTEGER NOT NULL,
  end_ms   INTEGER NOT NULL,
  label    TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (item_id, kind, source, start_ms)
) STRICT, WITHOUT ROWID;

-- Where each account got to.
CREATE TABLE progress (
  account_id  INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id     INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  position_ms INTEGER NOT NULL,
  runtime_ms  INTEGER,
  watched     INTEGER NOT NULL DEFAULT 0,
  play_count  INTEGER NOT NULL DEFAULT 0,
  updated_at  INTEGER NOT NULL,
  PRIMARY KEY (account_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX progress_recent ON progress (account_id, updated_at);

-- A scan a restart cut short, so it carries on (LIB-006).
CREATE TABLE library_scans (
  library_id INTEGER PRIMARY KEY REFERENCES libraries (id) ON DELETE CASCADE,
  mode       TEXT NOT NULL,
  started_at INTEGER NOT NULL,
  queued     INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Search, with accents folded.
CREATE VIRTUAL TABLE items_search USING fts5 (
  title, original_title, people, content='', contentless_delete=1, tokenize='unicode61 remove_diacritics 2'
);
