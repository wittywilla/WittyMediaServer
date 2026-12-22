-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- .wittyinfo edits kept by the server when they can't, or may not, be written beside the media (LIB-057). `target` is
-- item or show (a show's id also names its seasons); `season` is -1 for a whole show or an item. `body` is the
-- .wittyinfo itself, empty when only `force` is kept; `force` uses a file on a cut it wasn't made for.
CREATE TABLE wittyinfo (
  target     TEXT NOT NULL CHECK (target IN ('item', 'show')),
  target_id  INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  season     INTEGER NOT NULL DEFAULT -1,
  body       BLOB NOT NULL DEFAULT x'',
  force      INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (target, target_id, season)
) STRICT, WITHOUT ROWID;
