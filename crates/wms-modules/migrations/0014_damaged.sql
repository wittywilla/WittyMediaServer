-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What is wrong with the files of the version installed, when they aren't those its publisher signed. It isn't started
-- until it is installed again.
ALTER TABLE modules ADD COLUMN damaged TEXT;
