-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Mixes made ahead for a person, at a quiet hour: the songs of each as a JSON list of ids, in the order they play. What
-- a person may hear is asked again when a mix is looked at. day is YYYYMMDD on the server's calendar.
CREATE TABLE daily_mixes (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  library_id INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  number     INTEGER NOT NULL,
  day        INTEGER NOT NULL,
  songs      TEXT    NOT NULL,
  PRIMARY KEY (account_id, library_id, number)
) STRICT, WITHOUT ROWID;
