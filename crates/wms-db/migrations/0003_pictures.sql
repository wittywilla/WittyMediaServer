-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- "shape:colour", from the lists in wms-core. NULL shows the account's first letter.
ALTER TABLE accounts ADD COLUMN picture TEXT;
-- An account's password_hash may now be empty: a kids' or guest account that signs in with a tap at home. Nothing
-- matches an empty hash, so it can't be signed in to with any password.
