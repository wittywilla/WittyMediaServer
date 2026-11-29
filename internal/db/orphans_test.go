// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package db

import (
	"context"
	"path/filepath"
	"testing"
)

// Rows whose parent has gone are removed from a database being repaired or restored, in tables
// made WITHOUT ROWID too: the check names no row for those, and they were passed over. An item's
// leftover files and hand edits then belonged to whichever new item was given its number.
func TestRemoveOrphansInTablesWithoutRowIDs(t *testing.T) {
	dir := t.TempDir()
	d, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	d.Close()
	p, err := OpenPlainFile(filepath.Join(dir, "wms.db"))
	if err != nil {
		t.Fatal(err)
	}
	defer p.Close()
	ctx := context.Background()
	for _, q := range []string{
		`INSERT INTO libraries(id, name, type, created_at) VALUES (1, 'Films', 'movies', 0)`,
		`INSERT INTO items(id, library_id, kind, path, title, sort_title, added_at, updated_at) VALUES (5, 1, 'video', '/f/a.mkv', 'A', 'a', 0, 0)`,
		`INSERT INTO item_edits(item_id, field) VALUES (5, 'title')`,   // its item is there
		`INSERT INTO item_edits(item_id, field) VALUES (999, 'title')`, // its item has gone
		`INSERT INTO item_edits(item_id, field) VALUES (999, 'year')`,
		`INSERT INTO item_files(item_id, n, path) VALUES (999, 0, '/g/disc1.bin')`,
		`INSERT INTO item_files(item_id, n, path) VALUES (5, 0, '/f/a.mkv')`,
		`INSERT INTO progress(user_id, item_id, position_sec, duration_sec, updated_at) VALUES (42, 5, 1, 2, 0)`, // a table with row ids: no such user
	} {
		if _, err := p.ExecContext(ctx, q); err != nil {
			t.Fatalf("%s: %v", q, err)
		}
	}
	n, err := RemoveOrphans(ctx, p)
	if err != nil {
		t.Fatal(err)
	}
	if n != 4 {
		t.Errorf("%d rows removed, want 4", n)
	}
	count := func(q string) (c int) {
		t.Helper()
		if err := p.QueryRowContext(ctx, q).Scan(&c); err != nil {
			t.Fatal(err)
		}
		return c
	}
	if c := count(`SELECT COUNT(*) FROM item_edits WHERE item_id = 999`) + count(`SELECT COUNT(*) FROM item_files WHERE item_id = 999`); c != 0 {
		t.Errorf("%d rows of an item that has gone are left", c)
	}
	if c := count(`SELECT COUNT(*) FROM item_edits WHERE item_id = 5`) + count(`SELECT COUNT(*) FROM item_files WHERE item_id = 5`); c != 2 {
		t.Errorf("%d of the 2 rows of an item that is there are left", c)
	}
	var left int
	rows, err := p.QueryContext(ctx, `PRAGMA foreign_key_check`)
	if err != nil {
		t.Fatal(err)
	}
	for rows.Next() {
		left++
	}
	rows.Close()
	if left != 0 {
		t.Errorf("%d rows without a parent are left", left)
	}
}
