-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What a profile with time rules asked a parent for that day: how many minutes, when (seconds since 1970), and the
-- minutes given: NULL while nobody answered, 0 for no.
ALTER TABLE screen_time ADD COLUMN asked_minutes INTEGER NOT NULL DEFAULT 0;
ALTER TABLE screen_time ADD COLUMN asked_at INTEGER NOT NULL DEFAULT 0;
ALTER TABLE screen_time ADD COLUMN asked_answer INTEGER;
