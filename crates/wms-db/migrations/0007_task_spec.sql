-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What a task says about itself beyond its words: whether only administrators may see it, who started it, which library
-- it is about, and how much it did (done of total, in a unit such as episodes).
ALTER TABLE tasks ADD COLUMN admin_only INTEGER NOT NULL DEFAULT 1;
ALTER TABLE tasks ADD COLUMN by_account INTEGER;
ALTER TABLE tasks ADD COLUMN library_id INTEGER;
ALTER TABLE tasks ADD COLUMN library_name TEXT;
ALTER TABLE tasks ADD COLUMN done INTEGER;
ALTER TABLE tasks ADD COLUMN total INTEGER;
ALTER TABLE tasks ADD COLUMN unit TEXT;
