-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors
-- Where-to-watch answers kept for two weeks (LIB-128), so a restart doesn't ask the service again.

CREATE TABLE watch_answers (
  key        TEXT PRIMARY KEY,
  fetched_at INTEGER NOT NULL,
  offers     TEXT NOT NULL
) STRICT, WITHOUT ROWID;
