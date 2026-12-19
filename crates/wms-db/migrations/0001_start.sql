-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- Times are Unix seconds.

CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- AUTOINCREMENT: the number of a deleted account is never given to another one.
CREATE TABLE accounts (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  name          TEXT NOT NULL,
  -- The name without regard to capitals, which is what has to be unique.
  name_key      TEXT NOT NULL UNIQUE,
  role          TEXT NOT NULL CHECK (role IN ('admin', 'adult', 'kids', 'guest')),
  -- Empty for a kids' or guest account that signs in with a tap at home. Nothing matches an empty hash, so it can't
  -- be signed in to with any password.
  password_hash TEXT NOT NULL,
  created_at    INTEGER NOT NULL,
  display_name  TEXT,
  -- JSON, written and read by wms-core's Limits. NULL means nobody has chosen any: the role's own apply.
  limits        TEXT,
  -- "shape:colour", from the lists in wms-core. NULL shows the account's first letter.
  picture       TEXT,
  -- Two-factor sign-in: the authenticator app's secret (base32), whether it's on, the last time step a code was used
  -- for (so each code works once), and the unused recovery codes as a JSON list of SHA-256 hashes.
  totp_secret    TEXT,
  totp_on        INTEGER NOT NULL DEFAULT 0,
  totp_last      INTEGER NOT NULL DEFAULT 0,
  recovery_codes TEXT
) STRICT;

CREATE TABLE sessions (
  id           INTEGER PRIMARY KEY AUTOINCREMENT,
  account_id   INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  -- SHA-256 of the token. The token itself is kept nowhere.
  token_hash   BLOB NOT NULL UNIQUE,
  device       TEXT NOT NULL,
  created_at   INTEGER NOT NULL,
  last_seen_at INTEGER NOT NULL,
  expires_at   INTEGER NOT NULL,
  -- Until when this session may do things that can't be undone without asking for the password again.
  confirmed_until INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX sessions_account ON sessions (account_id);

CREATE TABLE libraries (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  name       TEXT NOT NULL,
  kind       TEXT NOT NULL,
  created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE library_folders (
  library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  position   INTEGER NOT NULL,
  path       TEXT NOT NULL,
  PRIMARY KEY (library_id, position)
) STRICT, WITHOUT ROWID;

CREATE TABLE tasks (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  kind       TEXT NOT NULL,
  title      TEXT NOT NULL,
  state      TEXT NOT NULL CHECK (state IN ('running', 'done', 'failed', 'cancelled', 'interrupted')),
  detail     TEXT,
  started_at INTEGER NOT NULL,
  ended_at   INTEGER
) STRICT;

-- Screen time: what each account with time rules played on each day of the server's calendar, and the extra time a
-- parent gave it that day. Kept for 400 days.
CREATE TABLE screen_time (
  account_id    INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  -- The day, as YYYYMMDD.
  day           INTEGER NOT NULL,
  seconds       INTEGER NOT NULL DEFAULT 0,
  extra_seconds INTEGER NOT NULL DEFAULT 0,
  -- Until when, in seconds since 1970, a parent let it go on past its hours. 0 for never.
  extra_until   INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (account_id, day)
) WITHOUT ROWID;

-- How pages and the menu are arranged: a profile's own (account_id), or what every profile starts from (NULL).
-- The arrangement is WittyScreens' Personal, as JSON the server checked.
CREATE TABLE arrangements (
  account_id  INTEGER REFERENCES accounts (id) ON DELETE CASCADE,
  -- The page's ID, or :menu for the main menu.
  page        TEXT NOT NULL,
  personal    TEXT NOT NULL
);
CREATE UNIQUE INDEX arrangements_one ON arrangements (ifnull(account_id, 0), page);
