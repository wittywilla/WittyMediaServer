-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- Times are Unix seconds.

-- read_at: 0 unread, a time when read, -1 cleared (kept only so the same notice isn't said again).
CREATE TABLE notifications (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  kind       TEXT NOT NULL,
  title      TEXT NOT NULL,
  body       TEXT NOT NULL DEFAULT '',
  link       TEXT NOT NULL DEFAULT '',
  dedupe     TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL,
  read_at    INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX notifications_account ON notifications (account_id, id);
-- The same notice is kept once for each profile.
CREATE UNIQUE INDEX notifications_once ON notifications (account_id, dedupe) WHERE dedupe <> '';

-- A kind a profile has turned off. Every kind is on until it is here.
CREATE TABLE notify_muted (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  kind       TEXT NOT NULL,
  PRIMARY KEY (account_id, kind)
) STRICT, WITHOUT ROWID;

-- An administrator's own channels.
CREATE TABLE notify_channels (
  account_id     INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
  email_on       INTEGER NOT NULL DEFAULT 0,
  email_to       TEXT NOT NULL DEFAULT '',
  webhook_on     INTEGER NOT NULL DEFAULT 0,
  webhook_url    TEXT NOT NULL DEFAULT '',
  webhook_secret TEXT NOT NULL DEFAULT ''
) STRICT;
