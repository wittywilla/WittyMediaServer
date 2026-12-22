-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What each module noted of who did what in it (addAudit): only the module reads its own, and the oldest go past
-- 10,000 a module. Whoever did it is forgotten with their account; what was done stays.
CREATE TABLE module_audit (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  module     TEXT NOT NULL REFERENCES modules (id) ON DELETE CASCADE,
  -- Milliseconds since 1970.
  time       INTEGER NOT NULL,
  action     TEXT NOT NULL,
  target     TEXT,
  detail     TEXT,
  account_id INTEGER REFERENCES accounts (id) ON DELETE SET NULL
) STRICT;
CREATE INDEX module_audit_module ON module_audit (module, id);
CREATE INDEX module_audit_account ON module_audit (account_id);
