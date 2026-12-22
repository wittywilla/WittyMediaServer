-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- Links that show pictures and videos to someone without an account. Times are Unix seconds. Owned by wms-share.

-- AUTOINCREMENT: the number of an ended link is never given to another one.
CREATE TABLE share_links (
  id             INTEGER PRIMARY KEY AUTOINCREMENT,
  account_id     INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  -- SHA-256 of the secret. The secret itself is kept nowhere.
  secret_hash    BLOB NOT NULL UNIQUE,
  kind           TEXT NOT NULL CHECK (kind IN ('item', 'photos')),
  -- The maker's words for a set of photos; empty for one title, which goes by its own.
  title          TEXT NOT NULL,
  allow_download INTEGER NOT NULL,
  created_at     INTEGER NOT NULL,
  -- NULL: no end.
  expires_at     INTEGER,
  -- How often its page was opened.
  opened         INTEGER NOT NULL DEFAULT 0
) STRICT;
CREATE INDEX share_links_account ON share_links (account_id);

CREATE TABLE share_link_items (
  link_id  INTEGER NOT NULL REFERENCES share_links (id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  item_id  INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  PRIMARY KEY (link_id, position)
) STRICT, WITHOUT ROWID;
CREATE INDEX share_link_items_item ON share_link_items (item_id);
