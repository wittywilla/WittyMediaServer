-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What to do about a task that failed, when what failed knew.
ALTER TABLE tasks ADD COLUMN fix TEXT;
