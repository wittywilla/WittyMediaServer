-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Copyright (C) 2026 WittyWilla and contributors

-- The stretches of watching a device told of later, by the app's own id for each, so that one is counted once. The day
-- (YYYYMMDD) is the day it began on.
CREATE TABLE screen_time_reports (
  account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
  report_id TEXT NOT NULL,
  day INTEGER NOT NULL,
  PRIMARY KEY (account_id, report_id)
) WITHOUT ROWID;
