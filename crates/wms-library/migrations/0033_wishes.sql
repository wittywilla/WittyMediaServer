-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What people would like to have here. item_id is the title that came for it, also when the person may not see it: then
-- the state stays as it was, so that they aren't told of a title kept from them.
CREATE TABLE wishes (
  id          INTEGER PRIMARY KEY,
  account_id  INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  kind        TEXT NOT NULL CHECK (kind IN ('film', 'show', 'album', 'book', 'game', 'other')),
  title       TEXT NOT NULL,
  title_key   TEXT NOT NULL,
  year        INTEGER,
  note        TEXT NOT NULL DEFAULT '',
  state       TEXT NOT NULL DEFAULT 'asked' CHECK (state IN ('asked', 'yes', 'no', 'here')),
  reply       TEXT NOT NULL DEFAULT '',
  item_id     INTEGER REFERENCES items (id) ON DELETE SET NULL,
  created_at  INTEGER NOT NULL DEFAULT (unixepoch()),
  changed_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
CREATE INDEX wishes_account ON wishes (account_id, created_at);
