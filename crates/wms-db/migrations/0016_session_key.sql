-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The one device key a sign-in made by a web page away from home may be used with. Empty: any.
ALTER TABLE sessions ADD COLUMN only_from TEXT NOT NULL DEFAULT '';
