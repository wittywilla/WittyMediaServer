-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- Every server is a relay for whoever its owner gives a code, and for nobody else. Lending the connection to strangers
-- is gone, so the switch means something new and starts on: without a code nothing is offered.

ALTER TABLE p2p_settings RENAME COLUMN relay_for_others TO relay_on;
UPDATE p2p_settings SET relay_on = 1;

-- The codes given out. The key is what lets a server in: it is kept so that a code can be shown again.
CREATE TABLE p2p_relay_codes (
  id      TEXT PRIMARY KEY,
  name    TEXT NOT NULL,
  key     TEXT NOT NULL,
  -- How many servers it lets in.
  most    INTEGER NOT NULL,
  made_at INTEGER NOT NULL
) STRICT;

-- The servers that came in with each.
CREATE TABLE p2p_relay_servers (
  code      TEXT NOT NULL REFERENCES p2p_relay_codes (id) ON DELETE CASCADE,
  server    TEXT NOT NULL,
  joined_at INTEGER NOT NULL,
  PRIMARY KEY (code, server)
) STRICT;
