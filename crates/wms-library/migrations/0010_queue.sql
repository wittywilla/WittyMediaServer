-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What is playing and what comes next, kept by the server so a device can be put down and another taken up. One queue
-- belongs to one sign-in session, and goes with it when the session ends. Every change makes a new version, and a write
-- that doesn't name the version it was based on is refused.
CREATE TABLE queues (
  session_id INTEGER PRIMARY KEY REFERENCES sessions (id) ON DELETE CASCADE,
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  version    INTEGER NOT NULL,
  -- The entry that is playing, if one is.
  current    INTEGER,
  shuffle    INTEGER NOT NULL DEFAULT 0,
  repeat     TEXT NOT NULL DEFAULT 'off' CHECK (repeat IN ('off', 'one', 'all')),
  -- What shuffling uses to put entries in a stable order.
  seed       INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL
) STRICT;
CREATE INDEX queues_account ON queues (account_id, updated_at DESC);

-- Entries are kept in the order they play (position). base is the order they had before shuffling, so shuffling off
-- puts them back.
CREATE TABLE queue_entries (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id INTEGER NOT NULL REFERENCES queues (session_id) ON DELETE CASCADE,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  position   INTEGER NOT NULL,
  base       REAL NOT NULL,
  played     INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX queue_entries_session ON queue_entries (session_id, position);
