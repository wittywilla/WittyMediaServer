-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- How pages and the menu are arranged: a profile's own (account_id), or what every profile starts from (NULL).
-- The arrangement is WittyScreens' Personal, as JSON the server checked.
CREATE TABLE arrangements (
  account_id  INTEGER REFERENCES accounts (id) ON DELETE CASCADE,
  -- The page's ID, or :menu for the main menu.
  page        TEXT NOT NULL,
  personal    TEXT NOT NULL
);
CREATE UNIQUE INDEX arrangements_one ON arrangements (ifnull(account_id, 0), page);
