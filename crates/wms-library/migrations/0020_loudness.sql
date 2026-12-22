-- How loud each song's file is, found once and again only when the file changes. Gains are in decibels towards -18 LUFS
-- and peaks a share of full scale. A row with no gain is a file that couldn't be measured, or is silent.
CREATE TABLE file_loudness (
  file_id    INTEGER PRIMARY KEY REFERENCES media_files (id) ON DELETE CASCADE,
  size       INTEGER NOT NULL,
  modified   INTEGER NOT NULL,
  -- tags (the file or one beside it says) or measured.
  source     TEXT NOT NULL,
  track_db   REAL,
  album_db   REAL,
  track_peak REAL,
  album_peak REAL
) STRICT;
