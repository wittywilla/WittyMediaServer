-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Where people stopped in what a module plays by a key of its own (`playOpen`): what is an item of the library has that
-- in its history. `position` is in seconds. It goes with the person, and with the module.
CREATE TABLE module_play_places (
  module     TEXT NOT NULL REFERENCES modules (id) ON DELETE CASCADE,
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  key        TEXT NOT NULL,
  position   REAL NOT NULL,
  at         INTEGER NOT NULL,
  PRIMARY KEY (module, account_id, key)
) STRICT, WITHOUT ROWID;
CREATE INDEX module_play_places_account ON module_play_places (account_id);
