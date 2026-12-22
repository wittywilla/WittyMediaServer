-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The files a module wrote into a library's folder (putLibraryFile): only these may it delete. `root` is the folder of
-- the library the file went into, and `path` its place in it, with / between names.
CREATE TABLE module_files (
  library    INTEGER NOT NULL,
  path       TEXT NOT NULL,
  root       TEXT NOT NULL,
  module     TEXT NOT NULL,
  written_at INTEGER NOT NULL,
  PRIMARY KEY (library, path)
) STRICT, WITHOUT ROWID;

-- What a module said of a version of its own (reportVersion). Something that worked clears what failed before it.
CREATE TABLE module_reports (
  module  TEXT NOT NULL,
  version TEXT NOT NULL,
  at      INTEGER NOT NULL,
  reason  TEXT NOT NULL
) STRICT;
CREATE INDEX module_reports_of ON module_reports (module, version, at);
