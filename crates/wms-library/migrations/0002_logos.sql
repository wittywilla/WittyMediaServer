-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- The logo service: logos of studios, networks and streaming services. Never bundled: each is downloaded after the
-- owner agreed, from a freely licensed source, or uploaded by the owner, and kept as the server's own picture.
-- Times are Unix seconds.

-- One row for each name the service has been asked about.
CREATE TABLE logos (
  id          INTEGER PRIMARY KEY AUTOINCREMENT,
  kind        TEXT NOT NULL,                  -- studio, network or platform
  key         TEXT NOT NULL,                  -- the name with its spelling folded (wms_pictures::logos::brand_key)
  name        TEXT NOT NULL,
  status      TEXT NOT NULL DEFAULT 'pending', -- pending, found, none or text
  source      TEXT NOT NULL DEFAULT '',        -- wikimedia, or you for the owner's own upload
  source_id   TEXT NOT NULL DEFAULT '',
  source_url  TEXT NOT NULL DEFAULT '',
  license     TEXT NOT NULL DEFAULT '',
  license_url TEXT NOT NULL DEFAULT '',
  credit      TEXT NOT NULL DEFAULT '',
  -- The name its pictures are kept under in the logo folder: the id and the version, nothing from a source.
  file        TEXT NOT NULL DEFAULT '',
  opaque      INTEGER NOT NULL DEFAULT 0,      -- the background could not be taken off
  version     INTEGER NOT NULL DEFAULT 0,      -- goes up whenever the pictures change
  tried_at    INTEGER NOT NULL DEFAULT 0,
  draw        TEXT NOT NULL DEFAULT '',        -- an administrator's choice of drawing: '', shape, invert or colour
  cut         INTEGER NOT NULL DEFAULT 0,
  UNIQUE (kind, key)
) STRICT;

CREATE INDEX logos_status ON logos (status, id);

-- The service's own answers: whether the owner agreed to downloads (logoConsent, logoConsentAt) and the matte
-- version the kept logos were drawn at (logoMatteVersion).
CREATE TABLE logo_state (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) STRICT;
