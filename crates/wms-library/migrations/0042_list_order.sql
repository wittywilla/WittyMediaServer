-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- A title's place in a collection someone put in order, from 0. NULL: after those, in the order they were put in.
ALTER TABLE collection_items ADD COLUMN place INTEGER;
