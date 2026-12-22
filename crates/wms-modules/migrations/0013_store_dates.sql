-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- How new the last catalogue taken from a store was: what it says of itself, or its newest release. An older one isn't
-- taken after it.
ALTER TABLE module_stores ADD COLUMN catalog_number INTEGER;
-- When, as RFC 3339 in UTC.
ALTER TABLE module_stores ADD COLUMN catalog_date TEXT;
