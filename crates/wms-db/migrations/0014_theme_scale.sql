-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- How big a theme's writing is, against its usual size.
ALTER TABLE themes ADD COLUMN scale REAL NOT NULL DEFAULT 1;
