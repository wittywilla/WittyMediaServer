// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package db

// Library metadata owns its tables and keeps its own version (setting
// "schema.metadata"), as WittyTV does: field locks, match history, logos,
// categories, saved views and streaming listings can grow without taking a
// number in the server's main list.
// Steps 1 to 14 are in the 0.8.0 baseline (schema080.go); this list starts at 15.
var metadataMigrations = []string{
	// 15: .wittyinfo edits kept by the server when they can't be written beside the media
	// (docs/formats/wittyinfo.md). target is item or show; season is -1 for a whole show or
	// an item. body is the .wittyinfo itself; force uses it on a cut it wasn't made for.
	`CREATE TABLE IF NOT EXISTS wittyinfo (
	   target TEXT NOT NULL, target_id INTEGER NOT NULL, season INTEGER NOT NULL DEFAULT -1,
	   body BLOB NOT NULL DEFAULT x'', force INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL DEFAULT 0,
	   PRIMARY KEY(target, target_id, season)) WITHOUT ROWID;
	 CREATE TRIGGER IF NOT EXISTS wittyinfo_item_gone AFTER DELETE ON items BEGIN
	   DELETE FROM wittyinfo WHERE target = 'item' AND target_id = OLD.id; END;
	 CREATE TRIGGER IF NOT EXISTS wittyinfo_show_gone AFTER DELETE ON shows BEGIN
	   DELETE FROM wittyinfo WHERE target = 'show' AND target_id = OLD.id; END;`,
}
