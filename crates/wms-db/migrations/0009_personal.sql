-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- A library filter a profile keeps under a name. filter is a JSON object of FilterBar parameters. library_id is not
-- a foreign key: a backup can restore accounts without libraries. Removing a library removes its views.
CREATE TABLE saved_views (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  library_id INTEGER NOT NULL,
  name       TEXT NOT NULL,
  filter     TEXT NOT NULL,
  pinned     INTEGER NOT NULL,
  position   INTEGER NOT NULL
) STRICT;
CREATE INDEX saved_views_account ON saved_views (account_id, position);

-- How an administrator chose one show's episodes to be listed. A show without a row follows the server's setting.
CREATE TABLE show_layouts (
  show_id INTEGER PRIMARY KEY,
  layout  TEXT NOT NULL CHECK (layout IN ('cards', 'list'))
) STRICT;

-- A profile's player and music settings, as WittyScreens' Settings in JSON. Without a row they're the defaults.
CREATE TABLE player_settings (
  account_id INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
  value      TEXT NOT NULL
) STRICT;
