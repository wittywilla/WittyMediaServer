-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Which channel a module's versions come from.

-- The module's own choice. NULL follows the default.
ALTER TABLE modules ADD COLUMN channel TEXT CHECK (channel IN ('nightly', 'testing', 'alpha', 'beta', 'stable'));
-- The channel an administrator chose that the module couldn't move to yet. It moves once that channel has a build that
-- can open its data.
ALTER TABLE modules ADD COLUMN moving_to TEXT CHECK (moving_to IN ('nightly', 'testing', 'alpha', 'beta', 'stable'));
-- The build that was tried and why it couldn't be installed, as JSON, so the same one isn't downloaded again.
ALTER TABLE modules ADD COLUMN held_back TEXT;

-- The channel modules follow unless they have their own. No row until an administrator chooses: then it's the server's.
CREATE TABLE module_default_channel (
  one     INTEGER PRIMARY KEY CHECK (one = 1),
  channel TEXT NOT NULL CHECK (channel IN ('nightly', 'testing', 'alpha', 'beta', 'stable'))
) STRICT;
