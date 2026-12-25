-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What was brought over from another server, so that it can be taken back. Nothing of the file itself is kept.
CREATE TABLE brought (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  at        INTEGER NOT NULL,
  by_id     INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
  -- Which kind of file it came from.
  source    TEXT NOT NULL,
  -- How many of each came in, as JSON.
  counts    TEXT NOT NULL DEFAULT '{}',
  undone_at INTEGER
) STRICT;

-- One row that was added or changed: what it was before (NULL: it wasn't there) and what it was made. `extra` is the day
-- of a time watched, or the number of a collection. An account's go with the account.
CREATE TABLE brought_changes (
  brought_id INTEGER NOT NULL REFERENCES brought (id) ON DELETE CASCADE,
  kind       TEXT NOT NULL CHECK (kind IN ('progress', 'reaction', 'day', 'list', 'listed', 'account')),
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id    INTEGER NOT NULL DEFAULT 0,
  extra      INTEGER NOT NULL DEFAULT 0,
  was        TEXT,
  made       TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (brought_id, kind, account_id, item_id, extra)
) STRICT, WITHOUT ROWID;
CREATE INDEX brought_changes_row ON brought_changes (kind, account_id, item_id, extra);
