-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Every parental switch a module of this server has declared. For a child's profile, one that nobody has decided on
-- (module_switches_seen) is off.
CREATE TABLE module_switches_known (
  -- <module id>.<id>
  switch TEXT NOT NULL PRIMARY KEY
) STRICT, WITHOUT ROWID;

-- What was decided on for a grown-up doesn't count for a child: a profile that becomes one starts with all of them off.
CREATE TRIGGER module_switches_for_a_child AFTER UPDATE OF role ON accounts
WHEN NEW.role = 'kids' AND OLD.role <> 'kids'
BEGIN
  DELETE FROM module_switches_seen WHERE account_id = NEW.id;
END;
