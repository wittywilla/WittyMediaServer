-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- What accounts do with titles, on this server and nowhere else: lists they keep, likes, comments, what they watched,
-- and the creators of short videos they follow. Deleting an account removes all of it. Times are Unix seconds.

-- A collection is a list one account made: manual (titles put in it) or smart (a saved rule, worked out each time it is
-- opened). It belongs to its owner unless shared. Shows, seasons and albums are titles like any other, so a show is
-- listed by its own id. Each account has at most one system list, Watch later (system 'watchlater').
CREATE TABLE collections (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  owner_id    INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  name        TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  kind        TEXT NOT NULL DEFAULT 'manual' CHECK (kind IN ('manual', 'smart')),
  -- A smart collection's rule, as JSON.
  rule        TEXT NOT NULL DEFAULT '',
  shared      INTEGER NOT NULL DEFAULT 0,
  system      TEXT NOT NULL DEFAULT '',
  created_at  INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL
) STRICT;
CREATE INDEX collections_owner ON collections (owner_id, name);
CREATE UNIQUE INDEX collections_system ON collections (owner_id, system) WHERE system <> '';

CREATE TABLE collection_items (
  collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
  item_id       INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  added_at      INTEGER NOT NULL,
  PRIMARY KEY (collection_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX collection_items_item ON collection_items (item_id);

-- Like (1) or dislike (-1). No row means neither.
CREATE TABLE item_reactions (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  value      INTEGER NOT NULL CHECK (value IN (-1, 1)),
  created_at INTEGER NOT NULL,
  PRIMARY KEY (account_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX item_reactions_item ON item_reactions (item_id, value);

-- Comments on a title. One that came with an archive has no account: it keeps the name it had there and can't be changed.
CREATE TABLE item_comments (
  id         INTEGER PRIMARY KEY AUTOINCREMENT,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  account_id INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
  parent_id  INTEGER REFERENCES item_comments (id) ON DELETE CASCADE,
  author     TEXT NOT NULL DEFAULT '',
  body       TEXT NOT NULL,
  imported   INTEGER NOT NULL DEFAULT 0,
  likes      INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  edited_at  INTEGER
) STRICT;
CREATE INDEX item_comments_item ON item_comments (item_id, created_at);
CREATE INDEX item_comments_account ON item_comments (account_id);

-- How each account got on with a video: plays, seconds, full watches and skips. It feeds the For You order.
CREATE TABLE item_stats (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  plays      INTEGER NOT NULL DEFAULT 0,
  seconds    REAL NOT NULL DEFAULT 0,
  completes  INTEGER NOT NULL DEFAULT 0,
  skips      INTEGER NOT NULL DEFAULT 0,
  last_at    INTEGER NOT NULL,
  PRIMARY KEY (account_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX item_stats_recent ON item_stats (account_id, last_at DESC);

-- Time watched, per account, title and day (YYYYMMDD on the server's calendar): what statistics and Year in review add up.
CREATE TABLE play_log (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  day        INTEGER NOT NULL,
  seconds    REAL NOT NULL,
  PRIMARY KEY (account_id, item_id, day)
) STRICT, WITHOUT ROWID;
CREATE INDEX play_log_day ON play_log (account_id, day);
CREATE INDEX play_log_item ON play_log (item_id);

-- The people or channels that made short videos, in a library of short videos, channels or music videos.
CREATE TABLE creators (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  library_id  INTEGER NOT NULL REFERENCES libraries (id) ON DELETE CASCADE,
  key         TEXT NOT NULL,
  name        TEXT NOT NULL,
  handle      TEXT NOT NULL DEFAULT '',
  description TEXT NOT NULL DEFAULT '',
  -- Paths of the pictures, or empty.
  avatar      TEXT NOT NULL DEFAULT '',
  banner      TEXT NOT NULL DEFAULT '',
  platform    TEXT NOT NULL DEFAULT '',
  url         TEXT NOT NULL DEFAULT '',
  folder      TEXT NOT NULL DEFAULT '',
  added_at    INTEGER NOT NULL,
  updated_at  INTEGER NOT NULL,
  UNIQUE (library_id, key)
) STRICT;

-- What a creator's video has on top of being an item: who made it, where it came from and which playlist it is in.
CREATE TABLE creator_items (
  item_id     INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  creator_id  INTEGER NOT NULL REFERENCES creators (id) ON DELETE CASCADE,
  platform    TEXT NOT NULL DEFAULT '',
  vertical    INTEGER NOT NULL DEFAULT 0,
  upload_date TEXT NOT NULL DEFAULT '',
  playlist    TEXT NOT NULL DEFAULT ''
) STRICT;
CREATE INDEX creator_items_creator ON creator_items (creator_id, upload_date DESC);

CREATE TABLE creator_subs (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  creator_id INTEGER NOT NULL REFERENCES creators (id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (account_id, creator_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX creator_subs_creator ON creator_subs (creator_id);

-- The searches an account made lately, newest first. Ten are kept.
CREATE TABLE recent_searches (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  query      TEXT NOT NULL,
  at         INTEGER NOT NULL,
  PRIMARY KEY (account_id, query)
) STRICT, WITHOUT ROWID;
