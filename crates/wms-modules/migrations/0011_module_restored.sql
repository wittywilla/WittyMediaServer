-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Whether a restore brought back what a module keeps in its folder, and the module hasn't been told so yet.
ALTER TABLE module_told ADD COLUMN restored INTEGER NOT NULL DEFAULT 0 CHECK (restored IN (0, 1));
