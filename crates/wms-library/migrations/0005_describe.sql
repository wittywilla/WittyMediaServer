-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- What describing and matching keep beyond the item row: the match, what a person typed over, files the server wrote
-- beside media, what was set aside in the health page, and where to watch. Owned by wms-library (area "library").

-- A title's match and how it came to be. mode: auto (whatever a lookup found), manual (a person chose it: lookups leave
-- it alone) or none (a person said it has no match: nothing is looked up for it). baseline holds what a source said
-- before a person typed over a field, for Revert, as JSON keyed by field name.
CREATE TABLE item_meta (
  item_id       INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  provider      TEXT NOT NULL DEFAULT '',
  provider_id   TEXT NOT NULL DEFAULT '',
  mode          TEXT NOT NULL DEFAULT 'auto',
  baseline      TEXT NOT NULL DEFAULT '{}',
  -- Network facts were asked of the services for this show, and nothing more is learned by asking again (LIB-127).
  facts_asked   INTEGER NOT NULL DEFAULT 0,
  -- What a person owns (locked fields and what they typed), as JSON field to value. A rescan that rewrites the item row
  -- cannot take it away: the next load puts it back (LIB-044).
  owned         TEXT NOT NULL DEFAULT '{}'
) STRICT;

-- Every file the server wrote beside media, so forgetting removes only these (LIB-055, LIB-126).
CREATE TABLE written_files (
  path       TEXT PRIMARY KEY,
  library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  written_at INTEGER NOT NULL,
  size       INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX written_files_library ON written_files (library_id);

-- Rows of the health page someone said are fine (LIB-125).
CREATE TABLE health_aside (
  key TEXT PRIMARY KEY,
  at  INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- Small settings of this area: the last sidecar check, the listings switch.
CREATE TABLE describe_kv (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- Which streaming services list a title (LIB-128): rows from the last check.
CREATE TABLE item_listings (
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  service    TEXT NOT NULL,
  name       TEXT NOT NULL,
  offer      TEXT NOT NULL,
  checked_at INTEGER NOT NULL,
  PRIMARY KEY (item_id, service)
) STRICT, WITHOUT ROWID;
CREATE INDEX item_listings_service ON item_listings (service);

-- Titles that were checked, so one with no offers isn't asked again until the answer is old.
CREATE TABLE listing_checks (
  item_id    INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  region     TEXT NOT NULL,
  checked_at INTEGER NOT NULL
) STRICT;
