-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Finds the photos of a day of any year (MM-DD) without reading them all.
CREATE INDEX photo_facts_day ON photo_facts (substr(taken_at, 6, 5)) WHERE taken_at IS NOT NULL;
