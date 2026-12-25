-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Books somebody read aloud, with the places the pages turned. The sound is a file in the data folder.
CREATE TABLE read_alouds (
  id           INTEGER PRIMARY KEY,
  item_id      INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  -- Whoever read it. One for everyone stays when the account goes.
  account_id   INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
  name         TEXT NOT NULL,
  for_everyone INTEGER NOT NULL DEFAULT 0,
  -- The sound's file name, once it was sent.
  file         TEXT NOT NULL DEFAULT '',
  duration_ms  INTEGER NOT NULL DEFAULT 0,
  -- [[when in the sound, place in the book], ...], both as the reader counts them.
  turns        TEXT NOT NULL DEFAULT '[]',
  created_at   INTEGER NOT NULL
) STRICT;
CREATE INDEX read_alouds_by_item ON read_alouds (item_id);
CREATE INDEX read_alouds_by_account ON read_alouds (account_id);
