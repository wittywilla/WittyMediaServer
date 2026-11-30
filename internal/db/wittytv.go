// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package db

// WittyTV owns its tables and keeps its own version (setting "schema.wittytv"), so it can grow
// without taking a number in the server's main list. Steps 1 to 9 are in the 0.8.0 baseline
// (schema080.go); this list starts at 10.
var wittyTVMigrations = []string{
	// 10: every name a guide gives a channel (its display names: name, number, call sign), not only
	// the first, and its icon, so WittyTuner can match channels on any of them.
	`ALTER TABLE epg_channels ADD COLUMN aliases TEXT NOT NULL DEFAULT '';
	 ALTER TABLE epg_channels ADD COLUMN icon TEXT NOT NULL DEFAULT '';`,
}
