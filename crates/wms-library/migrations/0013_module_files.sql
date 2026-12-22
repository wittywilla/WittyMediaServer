-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Hashes of whole files, kept by path, size and modified time so a file that hasn't changed is read once for all
-- scans. A hash that wasn't asked for yet is NULL.
CREATE TABLE file_hashes (
  path  TEXT PRIMARY KEY,
  size  INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  crc32 TEXT,
  md5   TEXT,
  sha1  TEXT
) STRICT, WITHOUT ROWID;

-- Files a module wrote beside an item (the capability files.writeBeside). Only these may be overwritten or deleted by
-- the module that wrote them.
CREATE TABLE beside_files (
  path       TEXT PRIMARY KEY,
  module     TEXT NOT NULL,
  item_id    INTEGER NOT NULL,
  written_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
