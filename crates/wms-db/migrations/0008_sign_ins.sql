-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Which name the corner of the screen shows: the display name (0) or the sign-in name (1).
ALTER TABLE accounts ADD COLUMN show_username INTEGER NOT NULL DEFAULT 0;
-- What the apps keep for the account's interface. The server only stores it.
ALTER TABLE accounts ADD COLUMN ui TEXT NOT NULL DEFAULT '';
-- Whether the password would fall quickly to guessing: 1 weak, 0 fine, NULL not known. It can only be judged while
-- the password is being set, since only its hash is kept.
ALTER TABLE accounts ADD COLUMN password_weak INTEGER;
-- Where a sign-in was last used from, and how: its address, the place (machine, home, vpn or internet) and the way
-- (http, https or proxy).
ALTER TABLE sessions ADD COLUMN address TEXT NOT NULL DEFAULT '';
ALTER TABLE sessions ADD COLUMN place TEXT NOT NULL DEFAULT '';
ALTER TABLE sessions ADD COLUMN via TEXT NOT NULL DEFAULT '';
-- Set once the sign-in has crossed the internet without encryption. Such a sign-in ends within a day.
ALTER TABLE sessions ADD COLUMN plain_away INTEGER NOT NULL DEFAULT 0;
-- The peer-to-peer devices the sign-in was used from, up to four, as a comma-separated list.
ALTER TABLE sessions ADD COLUMN p2p_devices TEXT NOT NULL DEFAULT '';
