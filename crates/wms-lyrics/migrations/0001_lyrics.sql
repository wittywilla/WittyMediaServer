-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- Lyrics kept by the server. Times are Unix seconds, offsets milliseconds. Owned by wms-lyrics (area "lyrics").

-- What an admin typed or chose for a song. It comes before everything else.
CREATE TABLE lyrics_overrides (
  item_id      INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  -- LRC or plain words; empty when instrumental.
  text         TEXT NOT NULL,
  instrumental INTEGER NOT NULL,
  -- The online source it was chosen from; NULL when typed.
  provider     TEXT,
  saved_by     INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
  saved_at     INTEGER NOT NULL
) STRICT;

-- What online lookups answered, so a song is asked about once. "Cleared" by deleting every row.
CREATE TABLE lyrics_cache (
  item_id      INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  -- NULL: the sources had nothing.
  provider     TEXT,
  text         TEXT NOT NULL,
  instrumental INTEGER NOT NULL,
  fetched_at   INTEGER NOT NULL
) STRICT;

-- A person's own timing for a song (or a music video), and the one an admin set for everyone.
CREATE TABLE lyrics_offsets (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  offset_ms  INTEGER NOT NULL,
  PRIMARY KEY (account_id, item_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE lyrics_shared_offsets (
  item_id   INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  offset_ms INTEGER NOT NULL
) STRICT;

-- What listening to a song found about where its lines belong.
CREATE TABLE lyrics_timing (
  item_id     INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  -- Which way of listening, which lines and which sound it was worked out from.
  version     INTEGER NOT NULL,
  lines_key   TEXT NOT NULL,
  -- 0: nothing stood out, the lines stay where they are.
  offset_ms   INTEGER NOT NULL,
  sure        REAL NOT NULL,
  listened_at INTEGER NOT NULL
) STRICT;
