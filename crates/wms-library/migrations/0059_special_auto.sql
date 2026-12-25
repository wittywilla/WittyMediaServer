-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- "Get special features for new titles by itself": which downloads the server asked for by itself, and which titles it
-- has searched for. A title is searched once.
ALTER TABLE special_downloads ADD COLUMN automatic INTEGER NOT NULL DEFAULT 0;

CREATE TABLE special_searches (
  item_id INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  searched_at INTEGER NOT NULL
);
