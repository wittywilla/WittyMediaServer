-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What remote access keeps. `settings` is the owner's choices as JSON; `last_proof` is the last outside test that
-- passed, as JSON. A key that isn't here is the default.
CREATE TABLE remote_state (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT, WITHOUT ROWID;
