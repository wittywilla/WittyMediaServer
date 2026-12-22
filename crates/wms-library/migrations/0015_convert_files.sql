-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Each file of a library conversion (LIB2-117, LIB2-120): how it stands, what was decided and, while its original is
-- kept, what is needed to put it back. `leftover` is 1 while an original is kept or a copy waits beside it for a
-- decision; the run of such a file isn't forgotten. `facts` is the rest, as JSON.
CREATE TABLE convert_files (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id   INTEGER NOT NULL REFERENCES convert_runs (id) ON DELETE CASCADE,
  item_id  INTEGER NOT NULL,
  part     INTEGER NOT NULL,
  state    TEXT NOT NULL,
  leftover INTEGER NOT NULL DEFAULT 0,
  facts    TEXT NOT NULL
) STRICT;
CREATE INDEX convert_files_by_run ON convert_files (run_id, state, id);
CREATE INDEX convert_files_left ON convert_files (id) WHERE leftover = 1;
