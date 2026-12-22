-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The modules' own parental switches someone who looks after a profile has decided on, on or off. One that isn't here is
-- shown as new. Which are off is kept with the profile's other limits.
CREATE TABLE module_switches_seen (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  -- <module id>.<id>
  switch     TEXT NOT NULL,
  PRIMARY KEY (account_id, switch)
) STRICT, WITHOUT ROWID;
