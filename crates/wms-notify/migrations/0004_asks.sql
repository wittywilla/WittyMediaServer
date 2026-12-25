-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The question a notification asks, for one that can be answered from it with one press. Empty: it asks nothing.
ALTER TABLE notifications ADD COLUMN asks TEXT NOT NULL DEFAULT '';
