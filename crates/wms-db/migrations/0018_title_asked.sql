-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Titles a profile with limits asked a parent for, in its own words. meant is the title the asker's screen named, if it
-- did: nobody but a parent is told whether there is one. answer: NULL while nobody answered, 0 no, 1 yes. A yes lends
-- item_id (a show with all its episodes when is_show is 1) until lent_until; once is for one viewing, which began at
-- begun_at (0: not yet). Times are seconds since 1970.
CREATE TABLE title_asked (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  words      TEXT    NOT NULL,
  meant      INTEGER,
  asked_at   INTEGER NOT NULL,
  ends_at    INTEGER NOT NULL,
  answer     INTEGER,
  item_id    INTEGER,
  is_show    INTEGER NOT NULL DEFAULT 0,
  once       INTEGER NOT NULL DEFAULT 0,
  begun_at   INTEGER NOT NULL DEFAULT 0,
  lent_until INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX title_asked_lent ON title_asked (account_id, lent_until);

-- When a profile's questions were told to a parent, for time or for a title, so that there are only a few an hour.
CREATE TABLE asked_lately (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  at         INTEGER NOT NULL
) STRICT;
CREATE INDEX asked_lately_account ON asked_lately (account_id, at);
