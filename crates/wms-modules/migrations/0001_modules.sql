-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Installed modules. Their files are in <data>/modules/<id>/<version>; this says which version runs, whether an
-- administrator turned it on, and which of the capabilities its manifest asks for they agreed to.
CREATE TABLE modules (
  id           TEXT PRIMARY KEY,
  version      TEXT NOT NULL,
  -- The publisher's key the installed version is signed with. A newer version has to be signed with it too.
  signed_by    TEXT NOT NULL,
  enabled      INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
  -- A JSON list of the capabilities agreed to.
  grants       TEXT NOT NULL DEFAULT '[]',
  installed_at INTEGER NOT NULL
) STRICT;
