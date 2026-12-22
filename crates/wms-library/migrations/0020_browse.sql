-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- What browsing music and people keeps, and the indexes its lists walk, so that a library of 100,000 songs is read a
-- page at a time and never sorted whole. Owned by wms-library (area "library").

-- What an account likes: any title.
CREATE TABLE favourites (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  at         INTEGER NOT NULL,
  PRIMARY KEY (account_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX favourites_recent ON favourites (account_id, at);
CREATE INDEX favourites_item ON favourites (item_id);

-- What was found online about an artist, by the name in small letters. found = 0 is a lookup that found nothing, which
-- is asked again after a month. picture is a reference into the image cache.
CREATE TABLE artist_facts (
  key       TEXT PRIMARY KEY,
  found     INTEGER NOT NULL,
  title     TEXT NOT NULL DEFAULT '',
  bio       TEXT NOT NULL DEFAULT '',
  url       TEXT NOT NULL DEFAULT '',
  picture   TEXT,
  looked_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE INDEX progress_most_played ON progress (account_id, play_count, updated_at);

-- Songs, in each order a list of them can be in.
CREATE INDEX tracks_title ON items (sort_title) WHERE kind = 'track';
CREATE INDEX tracks_artist ON items (lower(coalesce(artist, '')), lower(coalesce(album, '')), coalesce(disc_number, 1),
  coalesce(number, 9999)) WHERE kind = 'track';
CREATE INDEX tracks_album ON items (lower(coalesce(album, '')), coalesce(disc_number, 1), coalesce(number, 9999))
  WHERE kind = 'track';
CREATE INDEX tracks_year ON items (coalesce(year, 0)) WHERE kind = 'track';
CREATE INDEX tracks_added ON items (added_at) WHERE kind = 'track';
CREATE INDEX tracks_runtime ON items (coalesce(runtime_ms, 0)) WHERE kind = 'track';
CREATE INDEX tracks_released ON items (coalesce(released, '')) WHERE kind = 'track';

-- Albums and artists.
CREATE INDEX albums_title ON items (sort_title) WHERE kind = 'album';
CREATE INDEX albums_artist ON items (lower(coalesce(album_artist, '')), coalesce(year, 0)) WHERE kind = 'album';
CREATE INDEX albums_year ON items (coalesce(year, 0)) WHERE kind = 'album';
CREATE INDEX albums_added ON items (added_at) WHERE kind = 'album';
CREATE INDEX artists_title ON items (sort_title) WHERE kind = 'artist';
