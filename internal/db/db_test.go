// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package db

import (
	"context"
	"database/sql"
	"errors"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

func indexExists(t *testing.T, d *DB, name string) bool {
	t.Helper()
	var n int
	if err := d.QueryRowContext(context.Background(), `SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?`, name).Scan(&n); err != nil {
		t.Fatal(err)
	}
	return n > 0
}

func TestFreshDatabaseIsCurrent(t *testing.T) {
	dir := t.TempDir()
	d, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	var v, rows int
	if err := d.QueryRowContext(context.Background(), `SELECT version, (SELECT COUNT(*) FROM schema) FROM schema`).Scan(&v, &rows); err != nil {
		t.Fatal(err)
	}
	if v != Base.Main+len(migrations) || rows != 1 {
		t.Fatalf("version %d in %d rows, want %d in 1", v, rows, Base.Main+len(migrations))
	}
	d.Close()
	// Opening again changes nothing and doesn't fail on the ALTER TABLEs.
	d, err = Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	d.Close()
}

// A step that fails leaves nothing behind, so the next start can try it again.
// It used to leave its earlier statements applied and no record of them, and
// ALTER TABLE then failed on every later start.
func TestFailedMigrationLeavesNoTrace(t *testing.T) {
	dir := t.TempDir()
	d, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	d.Close()
	saved := migrations
	defer func() { migrations = saved }()
	migrations = append(append([]string{}, saved...), `ALTER TABLE users ADD COLUMN half_done TEXT; THIS IS NOT SQL;`)
	if _, err := Open(dir); err == nil {
		t.Fatal("a broken migration was accepted")
	}
	migrations = append(append([]string{}, saved...), `ALTER TABLE users ADD COLUMN half_done TEXT;`)
	d, err = Open(dir)
	if err != nil {
		t.Fatalf("the step can't be run again: %v", err)
	}
	d.Close()
}

// "file:" names are URIs: these folder names would open another file.
func TestPathsWithSpecialCharacters(t *testing.T) {
	for _, name := range []string{"a#b", "a?b", "100%", "a b"} {
		if filepath.Separator == '\\' && name == "a?b" {
			continue // not a possible name on Windows
		}
		dir := filepath.Join(t.TempDir(), name)
		if err := mkdir(dir); err != nil {
			t.Fatal(err)
		}
		d, err := Open(dir)
		if err != nil {
			t.Errorf("%q: %v", name, err)
			continue
		}
		d.Close()
		if !fileExists(filepath.Join(dir, "wms.db")) {
			t.Errorf("%q: the database went elsewhere", name)
		}
	}
}

// A transaction that reads before it writes must wait for other writers, not
// fail: this is what a channel rescan does while a guide update is saving.
func TestTransactionsWaitForEachOther(t *testing.T) {
	d, err := Open(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	defer d.Close()
	ctx := context.Background()
	if _, err := d.ExecContext(ctx, `CREATE TABLE tally(n INTEGER)`); err != nil {
		t.Fatal(err)
	}
	if _, err := d.ExecContext(ctx, `INSERT INTO tally VALUES(0)`); err != nil {
		t.Fatal(err)
	}
	const writers = 6
	errs := make(chan error, writers)
	for range writers {
		go func() {
			errs <- func() error {
				tx, err := d.BeginTx(ctx, nil)
				if err != nil {
					return err
				}
				defer tx.Rollback()
				var n int
				if err := tx.QueryRowContext(ctx, `SELECT n FROM tally`).Scan(&n); err != nil {
					return err
				}
				time.Sleep(5 * time.Millisecond) // long enough for another write to land
				if _, err := tx.ExecContext(ctx, `UPDATE tally SET n = ?`, n+1); err != nil {
					return err
				}
				return tx.Commit()
			}()
		}()
	}
	for range writers {
		if err := <-errs; err != nil {
			t.Error(err)
		}
	}
	var n int
	if err := d.QueryRowContext(ctx, `SELECT n FROM tally`).Scan(&n); err != nil {
		t.Fatal(err)
	}
	if n != writers {
		t.Errorf("tally = %d, want %d: a write was lost", n, writers)
	}
}

// A database built by BuildAt must be what Open makes. A new track of migrations that
// BuildAt doesn't know about would otherwise lose its tables in a restore.
func TestBuildAtIsWhatOpenMakes(t *testing.T) {
	ctx := context.Background()
	dir := t.TempDir()
	d, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	defer d.Close()
	b, err := BuildAt(ctx, filepath.Join(t.TempDir(), "built.db"), CurrentVersions())
	if err != nil {
		t.Fatal(err)
	}
	defer b.Close()
	objects := func(q interface {
		QueryContext(ctx context.Context, query string, args ...any) (*sql.Rows, error)
	}) map[string]bool {
		rows, err := q.QueryContext(ctx, `SELECT type || ':' || name FROM sqlite_master WHERE name NOT LIKE 'sqlite_%'`)
		if err != nil {
			t.Fatal(err)
		}
		defer rows.Close()
		out := map[string]bool{}
		for rows.Next() {
			var s string
			if err := rows.Scan(&s); err != nil {
				t.Fatal(err)
			}
			out[s] = true
		}
		return out
	}
	opened, built := objects(d.DB), objects(b)
	for k := range opened {
		if !built[k] {
			t.Errorf("Open makes %s and BuildAt doesn't. Add its track of migrations to Versions in baseline.go", k)
		}
	}
	for k := range built {
		if !opened[k] {
			t.Errorf("BuildAt makes %s and Open doesn't", k)
		}
	}
}

func TestSettingsReadsEverySavedOne(t *testing.T) {
	d, err := Open(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	defer d.Close()
	ctx := context.Background()
	if err := d.SetSetting(ctx, "a", "1"); err != nil {
		t.Fatal(err)
	}
	if err := d.SetSetting(ctx, "b", ""); err != nil {
		t.Fatal(err)
	}
	got, err := d.Settings(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if v, ok := got["a"]; !ok || v != "1" {
		t.Errorf("a: %q %v", v, ok)
	}
	if v, ok := got["b"]; !ok || v != "" {
		t.Errorf("b, saved empty: %q %v", v, ok)
	}
	if _, ok := got["c"]; ok {
		t.Error("c was never saved")
	}
}

// A 0.8.0-alpha database (the baseline alone) comes up to date one step at a time.
func TestUpgradeFrom080(t *testing.T) {
	dir := t.TempDir()
	saved, savedTV, savedMeta := migrations, wittyTVMigrations, metadataMigrations
	migrations, wittyTVMigrations, metadataMigrations = nil, nil, nil
	d, err := Open(dir)
	migrations, wittyTVMigrations, metadataMigrations = saved, savedTV, savedMeta
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	if v, err := ReadVersions(ctx, d, ""); err != nil || v != Base {
		t.Fatalf("the baseline alone: %+v %v", v, err)
	}
	var n int
	if err := d.QueryRowContext(ctx, `SELECT COUNT(*) FROM sqlite_master WHERE name IN ('notifications', 'wittyinfo')`).Scan(&n); err != nil || n != 0 {
		t.Fatalf("0.8.0 has later tables: %d %v", n, err)
	}
	if _, err := d.ExecContext(ctx, `INSERT INTO users(id, name, password_hash, created_at) VALUES(1, 'owner', 'x', 0)`); err != nil {
		t.Fatal(err)
	}
	d.Close()
	if d, err = Open(dir); err != nil {
		t.Fatal(err)
	}
	defer d.Close()
	if v, err := ReadVersions(ctx, d, ""); err != nil || v != CurrentVersions() {
		t.Fatalf("after the steps since: %+v %v", v, err)
	}
	if err := d.QueryRowContext(ctx, `SELECT COUNT(*) FROM sqlite_master WHERE name IN ('notifications', 'wittyinfo')`).Scan(&n); err != nil || n != 2 {
		t.Fatalf("the later tables: %d %v", n, err)
	}
	// Set up before first run had steps: step 44 says so.
	if got := d.GetSetting(ctx, "setupDone", ""); got != "1" {
		t.Errorf("setupDone %q", got)
	}
}

// A new database doesn't count as set up: step 44 only marks one that has accounts.
func TestNewDatabaseIsNotSetUp(t *testing.T) {
	d, err := Open(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	defer d.Close()
	if got := d.GetSetting(context.Background(), "setupDone", ""); got != "" {
		t.Errorf("setupDone %q", got)
	}
}

// A database from before 0.8.0-alpha is refused with the words, and nothing in it changes.
func TestDataFromBefore080IsRefused(t *testing.T) {
	ctx := context.Background()
	version := func(dir string) (main int, meta string) {
		raw, err := sql.Open("sqlite", "file:"+filepath.ToSlash(filepath.Join(dir, "wms.db")))
		if err != nil {
			t.Fatal(err)
		}
		defer raw.Close()
		raw.QueryRow(`SELECT version FROM schema`).Scan(&main)
		raw.QueryRow(`SELECT value FROM settings WHERE key = 'schema.metadata'`).Scan(&meta)
		return main, meta
	}
	refused := func(name, dir string) {
		t.Helper()
		d, err := Open(dir)
		if err == nil {
			d.Close()
			t.Fatalf("%s: opened", name)
		}
		if !errors.Is(err, ErrTooOld) || err.Error() != TooOldWords {
			t.Errorf("%s: %v", name, err)
		}
	}

	// 0.7's main list stopped before step 40.
	dir := t.TempDir()
	raw, err := sql.Open("sqlite", "file:"+filepath.ToSlash(filepath.Join(dir, "wms.db")))
	if err != nil {
		t.Fatal(err)
	}
	if _, err := raw.Exec(`CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL); CREATE TABLE schema (version INTEGER NOT NULL); INSERT INTO schema VALUES (39);`); err != nil {
		t.Fatal(err)
	}
	raw.Close()
	refused("main", dir)
	if m, _ := version(dir); m != 39 {
		t.Errorf("main: the version became %d", m)
	}

	// A track behind its 0.8.0 step, in a database that otherwise is 0.8.0's: nothing runs.
	dir = t.TempDir()
	saved := migrations
	migrations = nil
	d, err := Open(dir)
	migrations = saved
	if err != nil {
		t.Fatal(err)
	}
	if err := d.SetSetting(ctx, "schema.metadata", "13"); err != nil {
		t.Fatal(err)
	}
	d.Close()
	refused("a track", dir)
	if m, meta := version(dir); m != Base.Main || meta != "13" {
		t.Errorf("a track: %d %s, steps ran", m, meta)
	}

	if _, err := BuildAt(ctx, filepath.Join(t.TempDir(), "b.db"), Versions{Main: 39, TV: 9, Metadata: 14, Music: 2, Games: 9, LibTranscode: 3}); !errors.Is(err, ErrTooOld) {
		t.Errorf("BuildAt below the baseline: %v", err)
	}
}

// An account's number is never given to the next account, on a new database and on one that
// comes up from 0.8.x, and the rebuild keeps everything that refers to an account.
func TestAccountNumbersAreNeverReused(t *testing.T) {
	ctx := context.Background()
	add := func(d *DB, name string) int64 {
		t.Helper()
		r, err := d.ExecContext(ctx, `INSERT INTO users(name, password_hash, created_at) VALUES(?, 'x', 0)`, name)
		if err != nil {
			t.Fatal(err)
		}
		id, _ := r.LastInsertId()
		return id
	}
	check := func(what string, d *DB) {
		t.Helper()
		a, b := add(d, what+"-a"), add(d, what+"-b")
		if _, err := d.ExecContext(ctx, `DELETE FROM users WHERE id = ?`, b); err != nil {
			t.Fatal(err)
		}
		if c := add(d, what+"-c"); c == b || c < b {
			t.Errorf("%s: the removed account's number %d went to %d (first %d)", what, b, c, a)
		}
	}

	fresh, err := Open(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	check("new", fresh)
	fresh.Close()

	// 0.8.5's database: the main list up to step 42, with an account and its session.
	dir := t.TempDir()
	saved := migrations
	migrations = saved[:2]
	old, err := Open(dir)
	migrations = saved
	if err != nil {
		t.Fatal(err)
	}
	owner := add(old, "owner")
	if _, err := old.ExecContext(ctx, `INSERT INTO sessions(token, user_id, created_at, expires_at) VALUES('t', ?, 0, 0)`, owner); err != nil {
		t.Fatal(err)
	}
	old.Close()
	up, err := Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	defer up.Close()
	var sessions int
	if err := up.QueryRowContext(ctx, `SELECT COUNT(*) FROM sessions WHERE user_id = ?`, owner).Scan(&sessions); err != nil || sessions != 1 {
		t.Fatalf("the owner's session after the rebuild: %d %v", sessions, err)
	}
	var create string
	up.QueryRowContext(ctx, `SELECT sql FROM sqlite_master WHERE name = 'users'`).Scan(&create)
	if !strings.Contains(create, "AUTOINCREMENT") {
		t.Fatalf("users after the upgrade: %s", create)
	}
	check("upgraded", up)
	// Removing an account still takes its sessions with it: the references hold.
	if _, err := up.ExecContext(ctx, `DELETE FROM users WHERE id = ?`, owner); err != nil {
		t.Fatal(err)
	}
	if err := up.QueryRowContext(ctx, `SELECT COUNT(*) FROM sessions`).Scan(&sessions); err != nil || sessions != 0 {
		t.Errorf("sessions left after their account went: %d %v", sessions, err)
	}
}

// A rebuild that would leave a row referring to nothing isn't kept: the database stays as it
// was, Open says why, and the next start tries again.
func TestAccountRebuildThatBreaksReferencesIsNotKept(t *testing.T) {
	dir := t.TempDir()
	saved, savedStep := migrations, goSteps[43]
	migrations = saved[:2]
	d, err := Open(dir)
	migrations = saved
	if err != nil {
		t.Fatal(err)
	}
	ctx := context.Background()
	if _, err := d.ExecContext(ctx, `INSERT INTO users(id, name, password_hash, created_at) VALUES(1, 'owner', 'x', 0); INSERT INTO sessions(token, user_id, created_at, expires_at) VALUES('t', 1, 0, 0)`); err != nil {
		t.Fatal(err)
	}
	d.Close()
	// A rebuild that loses a row.
	goSteps[43] = func(ctx context.Context, tx *sql.Tx) error {
		if err := autoincrementUsers(ctx, tx); err != nil {
			return err
		}
		_, err := tx.ExecContext(ctx, `DELETE FROM users`)
		return err
	}
	_, err = Open(dir)
	goSteps[43] = savedStep
	if err == nil || !strings.Contains(err.Error(), "refer to nothing") {
		t.Fatalf("a rebuild that broke references: %v", err)
	}
	d, err = Open(dir)
	if err != nil {
		t.Fatalf("the next start: %v", err)
	}
	defer d.Close()
	var users, sessions int
	d.QueryRowContext(ctx, `SELECT (SELECT COUNT(*) FROM users), (SELECT COUNT(*) FROM sessions)`).Scan(&users, &sessions)
	if users != 1 || sessions != 1 {
		t.Errorf("after the refused rebuild and the next start: %d users, %d sessions", users, sessions)
	}
}
