-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What each module keeps through the Host API. All of it goes when the module is removed, and a person's own settings
-- go with the person. Values are JSON.

-- The server's settings of a module, secrets among them: only what was set; the schema's defaults fill in the rest. A
-- secret is marked, so a backup without a password can leave it out.
CREATE TABLE module_settings (
  module TEXT NOT NULL REFERENCES modules (id) ON DELETE CASCADE,
  key    TEXT NOT NULL,
  value  TEXT NOT NULL,
  secret INTEGER NOT NULL DEFAULT 0 CHECK (secret IN (0, 1)),
  PRIMARY KEY (module, key)
) STRICT, WITHOUT ROWID;

-- What each person set for themselves ("x-witty-scope": "person").
CREATE TABLE module_person_settings (
  module     TEXT NOT NULL REFERENCES modules (id) ON DELETE CASCADE,
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  key        TEXT NOT NULL,
  value      TEXT NOT NULL,
  PRIMARY KEY (module, account_id, key)
) STRICT, WITHOUT ROWID;
CREATE INDEX module_person_settings_account ON module_person_settings (account_id);

-- A module's own keys and values. The version goes up by one at every write.
CREATE TABLE module_store (
  module  TEXT NOT NULL REFERENCES modules (id) ON DELETE CASCADE,
  key     TEXT NOT NULL,
  value   TEXT NOT NULL,
  version INTEGER NOT NULL,
  PRIMARY KEY (module, key)
) STRICT, WITHOUT ROWID;
