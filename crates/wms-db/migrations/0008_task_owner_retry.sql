-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Whose a task is and whether it can be started again: private ones are seen only by who started them and
-- administrators, passing ones are only here while they run, and retry holds what starts one again (JSON).
ALTER TABLE tasks ADD COLUMN private INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tasks ADD COLUMN passing INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tasks ADD COLUMN retry TEXT;
