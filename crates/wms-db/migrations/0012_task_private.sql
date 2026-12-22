-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The task is the own business of the account that started it, and is forgotten when it ends: a playback's conversion.
ALTER TABLE tasks ADD COLUMN private INTEGER NOT NULL DEFAULT 0;
