-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- An arrangement can be for one kind of device: tv, phone, tablet, desktop, web or headset. '' is for any.
ALTER TABLE arrangements ADD COLUMN form_factor TEXT NOT NULL DEFAULT '';
DROP INDEX arrangements_one;
CREATE UNIQUE INDEX arrangements_one ON arrangements (ifnull(account_id, 0), page, form_factor);

-- What a profile (account_id) or the server (NULL) chose about how the apps look.
-- look: the look and theme, keyed by form factor ('' for any). colours: colour overrides, keyed by '' for the whole
-- theme or a module's ID for its pages. placements: where the frame's regions go, keyed by form factor for a profile
-- and by look for the server.
CREATE TABLE screen_choices (
  account_id INTEGER REFERENCES accounts (id) ON DELETE CASCADE,
  kind       TEXT NOT NULL CHECK (kind IN ('look', 'colours', 'placements')),
  key        TEXT NOT NULL,
  value      TEXT NOT NULL
);
CREATE UNIQUE INDEX screen_choices_one ON screen_choices (ifnull(account_id, 0), kind, key);

-- Themes people added, as their packages (ZIP): an administrator's for everyone (NULL), or a profile's own.
CREATE TABLE themes (
  id         TEXT PRIMARY KEY,
  account_id INTEGER REFERENCES accounts (id) ON DELETE CASCADE,
  -- When it was kept, in milliseconds: another each time it's replaced.
  stamp      INTEGER NOT NULL,
  package    BLOB NOT NULL
) STRICT;
CREATE INDEX themes_account ON themes (account_id);

-- The server's own logo: at most one.
CREATE TABLE server_logo (
  id      INTEGER PRIMARY KEY CHECK (id = 1),
  -- Its content type.
  kind    TEXT NOT NULL,
  picture BLOB NOT NULL,
  etag    TEXT NOT NULL,
  set_at  INTEGER NOT NULL
) STRICT;

-- Every version an administrator saved of a page, or of the main menu (:menu), as WittyScreens' JSON.
CREATE TABLE page_versions (
  id       INTEGER PRIMARY KEY AUTOINCREMENT,
  page     TEXT NOT NULL,
  -- The page's kind (home, library, detail, custom…), so a render reads only the pages it may use; '' for the menu.
  kind     TEXT NOT NULL DEFAULT '',
  document TEXT NOT NULL,
  -- Who saved it, by name: the version outlives the account.
  saved_by TEXT NOT NULL,
  saved_at INTEGER NOT NULL,
  note     TEXT NOT NULL DEFAULT ''
) STRICT;
CREATE INDEX page_versions_page ON page_versions (page, id);

-- Which version of a page the apps are shown, and which one is a draft nobody sees yet.
CREATE TABLE page_heads (
  page      TEXT PRIMARY KEY,
  published INTEGER REFERENCES page_versions (id),
  draft     INTEGER REFERENCES page_versions (id),
  -- The version in use (0: the built-in page) when the draft was begun: what publishing it would write over.
  draft_base INTEGER NOT NULL DEFAULT 0
) STRICT, WITHOUT ROWID;
