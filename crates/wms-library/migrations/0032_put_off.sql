-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- A title someone took out of Continue watching: the updated_at it had then. Playing it again gives it a later one, and
-- it is back.
ALTER TABLE progress ADD COLUMN put_off INTEGER NOT NULL DEFAULT 0;
