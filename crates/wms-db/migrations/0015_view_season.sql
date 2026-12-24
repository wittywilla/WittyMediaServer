-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The days of each year between which a pinned view is a row on Home, as MM-DD. Both empty: all year.
ALTER TABLE saved_views ADD COLUMN season_from TEXT NOT NULL DEFAULT '';
ALTER TABLE saved_views ADD COLUMN season_to TEXT NOT NULL DEFAULT '';
