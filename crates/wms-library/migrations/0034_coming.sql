-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Which episodes the service a show is matched with lists, asked again now and then: what comes when, and what isn't here.
CREATE TABLE listed_shows (
  show_id  INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  source   TEXT NOT NULL DEFAULT '',
  asked_at INTEGER NOT NULL,
  -- An administrator doesn't want to hear what is missing of it.
  quiet    INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE listed_episodes (
  show_id INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  season  INTEGER NOT NULL,
  number  INTEGER NOT NULL,
  title   TEXT NOT NULL,
  aired   TEXT NOT NULL,
  PRIMARY KEY (show_id, season, number)
) WITHOUT ROWID;
CREATE INDEX listed_episodes_aired ON listed_episodes (aired);

-- The address of a person's own calendar of episodes. Whoever has it reads that calendar and nothing else. It is shown to
-- its owner again whenever they ask, so it is kept as it is.
CREATE TABLE calendar_links (
  account_id  INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
  secret      TEXT NOT NULL,
  secret_hash BLOB NOT NULL UNIQUE,
  -- The scheme, name and port they made it on.
  base        TEXT NOT NULL,
  created_at  INTEGER NOT NULL DEFAULT (unixepoch())
);
