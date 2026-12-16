-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Two-factor sign-in: the authenticator app's secret (base32), whether it's on, the last time step a code was used
-- for (so each code works once), and the unused recovery codes as a JSON list of SHA-256 hashes.
ALTER TABLE accounts ADD COLUMN totp_secret TEXT;
ALTER TABLE accounts ADD COLUMN totp_on INTEGER NOT NULL DEFAULT 0;
ALTER TABLE accounts ADD COLUMN totp_last INTEGER NOT NULL DEFAULT 0;
ALTER TABLE accounts ADD COLUMN recovery_codes TEXT;
-- Until when this session may do things that can't be undone without asking for the password again.
ALTER TABLE sessions ADD COLUMN confirmed_until INTEGER NOT NULL DEFAULT 0;
