-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The module manager: where a module's versions come from, which one ran before, and what waits for an administrator.

-- The version that ran before this one. Its files stay, so it can be gone back to.
ALTER TABLE modules ADD COLUMN previous TEXT;
-- A newer version whose files are here, which asks for more than was agreed to. It runs once an administrator agrees.
ALTER TABLE modules ADD COLUMN pending TEXT;
-- Whether it stays at its version, whatever is newer.
ALTER TABLE modules ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1));
-- Whether it updates itself.
ALTER TABLE modules ADD COLUMN auto_update INTEGER NOT NULL DEFAULT 0 CHECK (auto_update IN (0, 1));
-- The store it came from. NULL for a file an administrator sent.
ALTER TABLE modules ADD COLUMN store TEXT;
-- A JSON list of the problems an administrator accepted to have this version.
ALTER TABLE modules ADD COLUMN accepted TEXT NOT NULL DEFAULT '[]';

-- Whether it was removed and its data kept: only its maker's versions get that data without being asked about.
ALTER TABLE modules ADD COLUMN removed INTEGER NOT NULL DEFAULT 0 CHECK (removed IN (0, 1));

-- Where modules come from: an address of a signed catalogue, and the key it has to be signed with.
CREATE TABLE module_stores (
  id         TEXT PRIMARY KEY,
  name       TEXT NOT NULL,
  url        TEXT NOT NULL UNIQUE,
  -- Public keys, with spaces between them.
  keys       TEXT NOT NULL,
  -- Whether it may be on the home network, or this computer.
  private    INTEGER NOT NULL DEFAULT 0 CHECK (private IN (0, 1)),
  enabled    INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
  checked_at INTEGER,
  -- Why the last look at it failed.
  problem    TEXT
) STRICT;

-- What happened to each module, and who did it. Kept after the module is gone. `actor` is a name, as the account may go.
CREATE TABLE module_audit (
  id      INTEGER PRIMARY KEY,
  at      INTEGER NOT NULL,
  module  TEXT NOT NULL,
  what    TEXT NOT NULL,
  version TEXT,
  actor   TEXT,
  detail  TEXT
) STRICT;
CREATE INDEX module_audit_module ON module_audit (module, id);

-- Versions that kept failing. They aren't chosen again by themselves.
CREATE TABLE module_failed (
  module  TEXT NOT NULL,
  version TEXT NOT NULL,
  at      INTEGER NOT NULL,
  why     TEXT NOT NULL,
  PRIMARY KEY (module, version)
) STRICT, WITHOUT ROWID;

-- What an administrator calls a kind of library.
CREATE TABLE module_kind_labels (
  kind  TEXT PRIMARY KEY,
  label TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- The last time every module was updated, as JSON, so it can be shown and taken back.
CREATE TABLE module_last_run (
  one INTEGER PRIMARY KEY CHECK (one = 1),
  run TEXT NOT NULL
) STRICT;

-- The shape each module's data folder has. It stays with data that is kept after a module is removed.
CREATE TABLE module_data_format (
  module TEXT PRIMARY KEY,
  format INTEGER NOT NULL,
  -- Whether a move to another shape began and hasn't ended: what's there may be half of each.
  moving INTEGER NOT NULL DEFAULT 0 CHECK (moving IN (0, 1))
) STRICT, WITHOUT ROWID;
