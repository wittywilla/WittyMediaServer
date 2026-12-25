-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- Relays for everybody: the owner's switch, off until it is pressed, and the signed list they are chosen from.
ALTER TABLE p2p_settings ADD COLUMN public_relay INTEGER NOT NULL DEFAULT 0;
CREATE TABLE p2p_public_relays (
  id      INTEGER PRIMARY KEY CHECK (id = 1),
  -- The list as it was signed. It is checked again each time it is read.
  signed  TEXT NOT NULL,
  made_at INTEGER NOT NULL
) STRICT;
