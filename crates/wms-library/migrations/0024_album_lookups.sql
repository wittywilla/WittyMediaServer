-- What MusicBrainz said of an album, by artist and title, so a rescan asks nothing again.
CREATE TABLE album_lookups (
  key       TEXT PRIMARY KEY,
  found     INTEGER NOT NULL,
  year      INTEGER,
  -- A path into the image cache.
  picture   TEXT,
  looked_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
