-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- Times are Unix seconds. Private connections away from home: the owner's choices, the server's key, the devices that
-- may connect, and the invites and codes waiting for devices.

-- The owner's choices. One row. Peer to peer is off until the owner turns it on.
CREATE TABLE p2p_settings (
  id               INTEGER PRIMARY KEY CHECK (id = 1),
  enabled          INTEGER NOT NULL DEFAULT 0,
  -- 0 until chosen, which happens once, when it is first turned on.
  port             INTEGER NOT NULL DEFAULT 0,
  dht              INTEGER NOT NULL DEFAULT 1,
  relay            INTEGER NOT NULL DEFAULT 1,
  hole_punch       INTEGER NOT NULL DEFAULT 1,
  port_map         INTEGER NOT NULL DEFAULT 1,
  ipv6             INTEGER NOT NULL DEFAULT 1,
  devices_only     INTEGER NOT NULL DEFAULT 1,
  relay_kbps       INTEGER NOT NULL DEFAULT 4000,
  relay_for_others INTEGER NOT NULL DEFAULT 0,
  share_kbps       INTEGER NOT NULL DEFAULT 8000,
  share_max_height INTEGER NOT NULL DEFAULT 720,
  -- JSON lists.
  static_relays    TEXT NOT NULL DEFAULT '[]',
  own_relays       TEXT NOT NULL DEFAULT '[]'
) STRICT;
INSERT INTO p2p_settings (id) VALUES (1);

-- The server's key: a random seed, as base64 text. One row, made the first time it is needed.
CREATE TABLE p2p_identity (
  id      INTEGER PRIMARY KEY CHECK (id = 1),
  seed    TEXT NOT NULL,
  made_at INTEGER NOT NULL
) STRICT;

-- The devices that may connect, by the ID of their key.
CREATE TABLE p2p_devices (
  id         TEXT PRIMARY KEY,
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  name       TEXT NOT NULL,
  platform   TEXT NOT NULL,
  -- signed-in or invite.
  how        TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  last_seen  INTEGER NOT NULL DEFAULT 0,
  last_path  TEXT NOT NULL DEFAULT ''
) STRICT;
CREATE INDEX p2p_devices_account ON p2p_devices (account_id);

-- Invites waiting for their device. Only the derived ID of an invite's secret is kept, never the secret.
CREATE TABLE p2p_invites (
  hash       TEXT PRIMARY KEY,
  -- Who made it, and the sign-in they made it with: it ends when that sign-in does.
  made_by    INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  session_id INTEGER NOT NULL REFERENCES sessions (id) ON DELETE CASCADE,
  -- Who the device will be signed in as.
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  -- The invite's own key, listed with the owner's relays while the invite is open.
  enrol_id   TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  -- The device the invite put on the list, when it has.
  used_by    TEXT NOT NULL DEFAULT '',
  reshows    INTEGER NOT NULL DEFAULT 0
) STRICT;

-- Codes typed into the server, waiting for the device that shows them. The code is never kept: only the two keys made
-- from it, and the invite it stands for.
CREATE TABLE p2p_joins (
  find       TEXT PRIMARY KEY,
  proof      TEXT NOT NULL,
  invite     TEXT NOT NULL REFERENCES p2p_invites (hash) ON DELETE CASCADE,
  expires_at INTEGER NOT NULL,
  wrong      INTEGER NOT NULL DEFAULT 0
) STRICT;
