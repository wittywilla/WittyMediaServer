-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Whether an administrator asked for the move a module has still to make (`moving_to`). One that only goes along with the
-- server's own channel waits while looking for updates is off, as nobody asked for anything to be downloaded.
ALTER TABLE modules ADD COLUMN moving_asked INTEGER NOT NULL DEFAULT 0 CHECK (moving_asked IN (0, 1));
