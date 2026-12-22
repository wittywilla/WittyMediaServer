-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- What the camera noted in a photo's file. Read by the scan, once for each file while its size and time stay the same
-- (size and modified say which file it was read from). latitude and longitude are personal data: only getPhotoDetails
-- tells them, to those who may see the photo. Owned by wms-library (area "library").
CREATE TABLE photo_facts (
  item_id       INTEGER PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
  size          INTEGER NOT NULL,
  modified      INTEGER NOT NULL,
  -- By the camera's clock, YYYY-MM-DDTHH:MM:SS, with +HH:MM behind it when the camera noted that.
  taken_at      TEXT,
  make          TEXT,
  model         TEXT,
  lens          TEXT,
  -- In seconds, as photographers write it: 1/250 or 2.5.
  exposure_time TEXT,
  aperture      REAL,
  iso           INTEGER,
  focal_mm      REAL,
  -- As it is looked at: turned the way the camera says.
  width         INTEGER,
  height        INTEGER,
  latitude      REAL,
  longitude     REAL
) STRICT;
