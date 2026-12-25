-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Podcasts this server follows. url can be a password in itself (a private feed's), so only administrators read it.
CREATE TABLE podcasts (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  library_id  INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  url         TEXT    NOT NULL,
  title       TEXT    NOT NULL,
  author      TEXT    NOT NULL DEFAULT '',
  description TEXT    NOT NULL DEFAULT '',
  -- How many of its newest episodes are kept on the server's disk.
  keep        INTEGER NOT NULL DEFAULT 0,
  -- What the feed said of its own version, sent back with the next look.
  etag        TEXT    NOT NULL DEFAULT '',
  modified    TEXT    NOT NULL DEFAULT '',
  checked_at  INTEGER NOT NULL DEFAULT 0,
  -- Why the last look failed, in words. Empty: it worked.
  failed      TEXT    NOT NULL DEFAULT '',
  created_at  INTEGER NOT NULL,
  UNIQUE (library_id, url)
) STRICT;

-- Where each episode comes from. Its file on the disk, once there is one, is in media_files.
CREATE TABLE podcast_episodes (
  item_id    INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  podcast_id INTEGER REFERENCES podcasts (id) ON DELETE SET NULL,
  url        TEXT    NOT NULL,
  mime       TEXT    NOT NULL DEFAULT '',
  size       INTEGER NOT NULL DEFAULT 0,
  -- Kept because somebody asked for this one: it isn't cleared when it is no longer among the newest.
  by_hand    INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX podcast_episodes_of ON podcast_episodes (podcast_id);
