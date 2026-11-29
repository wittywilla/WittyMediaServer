// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package db

import (
	"compress/gzip"
	"context"
	"database/sql"
	"io"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
)

// testdata/wms-0.8.5-alpha.db.gz is a database the released 0.8.5-alpha server made and filled
// through its own API: set up, three accounts and a fourth one removed, a film and a music
// library of the credited demo media scanned, progress, a collection, Watch later. It's 0.8.5's
// schema as released (main list at step 42), not one this code builds.
//
// Opening it brings it up to date, and every row in every table is still there afterwards with
// the values it had: a step may add tables, columns and rows, never lose any.
func TestReal085DatabaseKeepsEveryRow(t *testing.T) {
	dir := t.TempDir()
	unpack085(t, filepath.Join(dir, "wms.db"))

	before := snapshotRows(t, filepath.Join(dir, "wms.db"))
	if before.rows < 800 || len(before.tables) < 70 {
		t.Fatalf("not the database expected: %d rows in %d tables", before.rows, len(before.tables))
	}

	d, err := Open(dir)
	if err != nil {
		t.Fatalf("0.8.5's database didn't open: %v", err)
	}
	ctx := context.Background()
	if v, err := ReadVersions(ctx, d, ""); err != nil || v != CurrentVersions() {
		t.Fatalf("not brought up to date: %+v %v", v, err)
	}
	var integrity string
	if err := d.QueryRowContext(ctx, `PRAGMA integrity_check`).Scan(&integrity); err != nil || integrity != "ok" {
		t.Errorf("integrity after the upgrade: %q %v", integrity, err)
	}
	rows, err := d.QueryContext(ctx, `PRAGMA foreign_key_check`)
	if err != nil {
		t.Fatal(err)
	}
	dangling := 0
	for rows.Next() {
		dangling++
	}
	rows.Close()
	if dangling > 0 {
		t.Errorf("after the upgrade: %d rows refer to nothing", dangling)
	}
	if got := d.GetSetting(ctx, "setupDone", ""); got != "1" {
		t.Errorf("setupDone %q: the server would ask to be set up again", got)
	}
	d.Close()

	// Every row from before, compared by the columns it had then. The step counter is the one
	// value an upgrade is meant to change; ReadVersions checked it above.
	after, err := sql.Open("sqlite", "file:"+filepath.ToSlash(filepath.Join(dir, "wms.db")))
	if err != nil {
		t.Fatal(err)
	}
	defer after.Close()
	for _, tb := range before.order {
		if tb == "schema" {
			continue
		}
		old := before.tables[tb]
		got, err := tableRows(after, tb, old.cols)
		if err != nil {
			t.Errorf("%s: %v", tb, err)
			continue
		}
		if missing := missingRows(old.rows, got); len(missing) > 0 {
			t.Errorf("%s: %d of %d rows lost or changed, such as %s", tb, len(missing), len(old.rows), missing[0])
		}
	}

	// A removed account's number isn't given out again from here on.
	db2, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	defer db2.Close()
	r, err := db2.ExecContext(ctx, `INSERT INTO users(name, password_hash, created_at) VALUES('after', 'x', 0)`)
	if err != nil {
		t.Fatal(err)
	}
	first, _ := r.LastInsertId()
	if _, err := db2.ExecContext(ctx, `DELETE FROM users WHERE id = ?`, first); err != nil {
		t.Fatal(err)
	}
	if r, err = db2.ExecContext(ctx, `INSERT INTO users(name, password_hash, created_at) VALUES('after2', 'x', 0)`); err != nil {
		t.Fatal(err)
	}
	if next, _ := r.LastInsertId(); next <= first {
		t.Errorf("account number %d given out again (now %d)", first, next)
	}
}

func unpack085(t *testing.T, to string) {
	t.Helper()
	f, err := os.Open(filepath.Join("testdata", "wms-0.8.5-alpha.db.gz"))
	if err != nil {
		t.Fatal(err)
	}
	defer f.Close()
	z, err := gzip.NewReader(f)
	if err != nil {
		t.Fatal(err)
	}
	out, err := os.Create(to)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := io.Copy(out, z); err != nil {
		t.Fatal(err)
	}
	if err := out.Close(); err != nil {
		t.Fatal(err)
	}
}

type tableSnap struct {
	cols []string
	rows []string
}

type dbSnap struct {
	order  []string
	tables map[string]tableSnap
	rows   int
}

func snapshotRows(t *testing.T, path string) dbSnap {
	t.Helper()
	raw, err := sql.Open("sqlite", "file:"+filepath.ToSlash(path))
	if err != nil {
		t.Fatal(err)
	}
	defer raw.Close()
	names, err := raw.Query(`SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name`)
	if err != nil {
		t.Fatal(err)
	}
	var s dbSnap
	s.tables = map[string]tableSnap{}
	for names.Next() {
		var n string
		names.Scan(&n)
		s.order = append(s.order, n)
	}
	names.Close()
	for _, n := range s.order {
		cols, err := tableCols(raw, n)
		if err != nil {
			t.Fatal(err)
		}
		rows, err := tableRows(raw, n, cols)
		if err != nil {
			t.Fatal(err)
		}
		s.tables[n] = tableSnap{cols, rows}
		s.rows += len(rows)
	}
	return s
}

func tableCols(d *sql.DB, table string) ([]string, error) {
	rows, err := d.Query(`SELECT name FROM pragma_table_info(?)`, table)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var cols []string
	for rows.Next() {
		var c string
		rows.Scan(&c)
		cols = append(cols, c)
	}
	return cols, rows.Err()
}

// tableRows gives each row as the SQL text of its values (quote()), so a number that became
// text, or text that changed, doesn't compare equal.
func tableRows(d *sql.DB, table string, cols []string) ([]string, error) {
	q := make([]string, len(cols))
	for i, c := range cols {
		q[i] = `quote("` + strings.ReplaceAll(c, `"`, `""`) + `")`
	}
	rows, err := d.Query(`SELECT ` + strings.Join(q, ` || ',' || `) + ` FROM "` + strings.ReplaceAll(table, `"`, `""`) + `"`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out []string
	for rows.Next() {
		var r string
		if err := rows.Scan(&r); err != nil {
			return nil, err
		}
		out = append(out, r)
	}
	return out, rows.Err()
}

// missingRows lists the rows of want that got doesn't have, counting repeats.
func missingRows(want, got []string) []string {
	have := map[string]int{}
	for _, r := range got {
		have[r]++
	}
	var missing []string
	for _, r := range want {
		if have[r] > 0 {
			have[r]--
			continue
		}
		missing = append(missing, r)
	}
	sort.Strings(missing)
	return missing
}
