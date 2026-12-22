-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What was asked for, as JSON, for a task that can be done again. NULL for one that can't.
ALTER TABLE tasks ADD COLUMN again TEXT;
