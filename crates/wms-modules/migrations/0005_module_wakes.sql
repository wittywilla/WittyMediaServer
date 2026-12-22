-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The times modules asked to be started at (putWake). A row goes when its wake has fired. One that came due while the
-- server or the module was off fires when it starts.
CREATE TABLE module_wakes (
  module  TEXT NOT NULL REFERENCES modules (id) ON DELETE CASCADE,
  key     TEXT NOT NULL,
  -- Seconds since 1970.
  at      INTEGER NOT NULL,
  -- The process to start; empty is the module's main one.
  process TEXT NOT NULL,
  PRIMARY KEY (module, key)
) STRICT, WITHOUT ROWID;
