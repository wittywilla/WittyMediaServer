-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The house's list: one list of films and shows for everyone here, with one vote each. A title is on it once. Deleting an
-- account takes its votes away and leaves what it added with no name on it.
CREATE TABLE house_list (
  item_id    INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  account_id INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
  added_at   INTEGER NOT NULL
) STRICT;
CREATE INDEX house_list_account ON house_list (account_id);

CREATE TABLE house_votes (
  item_id    INTEGER NOT NULL REFERENCES house_list (item_id) ON DELETE CASCADE,
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  PRIMARY KEY (item_id, account_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX house_votes_account ON house_votes (account_id);
