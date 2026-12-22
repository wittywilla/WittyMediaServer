-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What a module's views keep for each person (the view bridge's `witty.storage`). It goes with the person, and with the
-- module. Values are JSON.
CREATE TABLE module_person_store (
  module     TEXT NOT NULL REFERENCES modules (id) ON DELETE CASCADE,
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  key        TEXT NOT NULL,
  value      TEXT NOT NULL,
  PRIMARY KEY (module, account_id, key)
) STRICT, WITHOUT ROWID;
CREATE INDEX module_person_store_account ON module_person_store (account_id);
