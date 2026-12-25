-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- Songs somebody asked to have ready to sing to. state is waiting, ready or failed; a failed one keeps why.
CREATE TABLE karaoke_ahead (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  item_id    INTEGER NOT NULL REFERENCES items (id) ON DELETE CASCADE,
  number     INTEGER NOT NULL,
  state      TEXT    NOT NULL DEFAULT 'waiting',
  reason     TEXT    NOT NULL DEFAULT '',
  PRIMARY KEY (account_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX karaoke_ahead_next ON karaoke_ahead (state, number);
CREATE INDEX karaoke_ahead_item ON karaoke_ahead (item_id);
