-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- One list of every way in: a link, a code a device showed, or a .wittyrelay file. Those that waited before were good
-- for fifteen minutes, so they are not carried over.

DROP TABLE p2p_joins;
DROP TABLE p2p_invites;

-- Only the derived ID of an invitation's secret is kept, never the secret.
CREATE TABLE p2p_invites (
  hash        TEXT PRIMARY KEY,
  -- What it is called by in the list and the API: says nothing about the secret.
  id          TEXT NOT NULL UNIQUE,
  -- link, code or file.
  way         TEXT NOT NULL,
  name        TEXT NOT NULL,
  made_by     INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  -- The sign-in it was made with, when it ends with that. A file outlives it.
  session_id  INTEGER REFERENCES sessions (id) ON DELETE CASCADE,
  -- The device on this list it was made on, or nothing.
  from_device TEXT NOT NULL,
  -- Who a device will be signed in as.
  account_id  INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  -- The invitation's own key, listed with the owner's relays while it is open.
  enrol_id    TEXT NOT NULL,
  made_at     INTEGER NOT NULL,
  expires_at  INTEGER NOT NULL,
  uses        INTEGER NOT NULL,
  -- 1: each device waits for a yes.
  asks        INTEGER NOT NULL,
  -- How many more devices showed it when it was used up.
  others      INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Who came with each.
CREATE TABLE p2p_arrivals (
  invite   TEXT NOT NULL REFERENCES p2p_invites (hash) ON DELETE CASCADE,
  device   TEXT NOT NULL,
  name     TEXT NOT NULL,
  platform TEXT NOT NULL,
  at       INTEGER NOT NULL,
  -- waiting, yes (it may come in), in, or no.
  state    TEXT NOT NULL,
  -- What the device shows, for whoever says yes to type.
  number   TEXT NOT NULL,
  wrong    INTEGER NOT NULL DEFAULT 0,
  reshows  INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (invite, device)
) STRICT;

-- As before: codes typed into the server, waiting for the device that shows them.
CREATE TABLE p2p_joins (
  find       TEXT PRIMARY KEY,
  proof      TEXT NOT NULL,
  invite     TEXT NOT NULL REFERENCES p2p_invites (hash) ON DELETE CASCADE,
  expires_at INTEGER NOT NULL,
  wrong      INTEGER NOT NULL DEFAULT 0
) STRICT;

-- The device that let this one in, by an invitation made on it or by adding it. Nothing when that wasn't a listed one.
ALTER TABLE p2p_devices ADD COLUMN added_by TEXT NOT NULL DEFAULT '';

-- Devices an administrator took away from somebody else: they stay out until an administrator invites them.
CREATE TABLE p2p_removed (
  id TEXT PRIMARY KEY,
  at INTEGER NOT NULL
) STRICT;

ALTER TABLE p2p_settings ADD COLUMN invite_files INTEGER NOT NULL DEFAULT 1;
ALTER TABLE p2p_settings ADD COLUMN invite_asks INTEGER NOT NULL DEFAULT 0;
