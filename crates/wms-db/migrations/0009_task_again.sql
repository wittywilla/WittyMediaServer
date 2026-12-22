-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What was asked for, as JSON, for a task that can be done again. NULL for one that can't.
ALTER TABLE tasks ADD COLUMN again TEXT;

-- When each sort of work last began: a regular job is due by it, also after the history of tasks was cleared.
CREATE TABLE task_began (
    kind TEXT PRIMARY KEY,
    at   INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
