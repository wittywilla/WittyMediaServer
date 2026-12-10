// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

// Package db wraps the SQLite store (pure Go driver, no CGO) and migrations.
package db

import (
	"context"
	"database/sql"
	"fmt"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"time"

	_ "modernc.org/sqlite"
)

type DB struct {
	*sql.DB
}

func Open(dataDir string) (*DB, error) {
	// The path is escaped: "file:" names are URIs, so a folder with # or % in
	// its name would otherwise open a different file.
	name := strings.NewReplacer("%", "%25", "?", "%3F", "#", "%23").Replace(filepath.ToSlash(filepath.Join(dataDir, "wms.db")))
	// Every transaction here writes, so each takes the write lock when it begins.
	// One that reads first and writes later fails at once, without waiting, if
	// another write lands in between: busy_timeout can't help it.
	// cache_size: SQLite's default is 2 MB for each connection, on top of what the operating system
	// already holds of this file. 1 MB answered the slowest pages as fast on 43,000 files.
	dsn := fmt.Sprintf("file:%s?_txlock=immediate&_pragma=journal_mode(WAL)&_pragma=busy_timeout(5000)&_pragma=foreign_keys(1)&_pragma=synchronous(NORMAL)&_pragma=cache_size(-1024)", name)
	sdb, err := sql.Open(driverName, dsn) // the SQLite driver with failures logged: logged.go
	if err != nil {
		return nil, err
	}
	// WAL mode lets readers run alongside the single writer; busy_timeout
	// serialises writers. Keep the pool small but never 1: nested queries
	// (a row cursor plus a lookup) would deadlock on a single connection.
	sdb.SetMaxOpenConns(6)
	sdb.SetMaxIdleConns(3) // opening one means reading the schema again
	// But not for long: each holds its cache, and most of the time a home server is doing nothing.
	sdb.SetConnMaxIdleTime(5 * time.Minute)
	sdb.SetConnMaxLifetime(0)
	d := &DB{sdb}
	if err := d.migrate(context.Background()); err != nil {
		sdb.Close()
		return nil, err
	}
	// The database holds password hashes, API keys and sessions: others on a
	// shared machine have no business reading it (no effect on Windows, where
	// the folder's permissions decide).
	for _, suffix := range []string{"", "-wal", "-shm"} {
		_ = os.Chmod(filepath.Join(dataDir, "wms.db"+suffix), 0o600)
	}
	for _, t := range tracks() {
		if err := d.migrateTrack(context.Background(), t); err != nil {
			sdb.Close()
			return nil, err
		}
	}
	return d, nil
}

// migrations are the main list's steps since 0.8.0-alpha: the first is step 41. Steps 1 to 40 are
// in the 0.8.0 baseline (schema080.go).
var migrations = []string{
	// 41: the peer-to-peer devices a session has been used from, comma-separated, so that taking a
	// device off the list signs it out as well.
	`ALTER TABLE sessions ADD COLUMN p2p_devices TEXT;`,
	// 42: notifications, kept for each profile until read and cleared, with the kinds each has
	// turned off and each administrator's own channels (internal/notify).
	`CREATE TABLE IF NOT EXISTS notifications (
	   id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
	   kind TEXT NOT NULL, title TEXT NOT NULL, body TEXT NOT NULL DEFAULT '', link TEXT NOT NULL DEFAULT '',
	   dedupe TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, read_at INTEGER NOT NULL DEFAULT 0);
	 CREATE INDEX IF NOT EXISTS notifications_user ON notifications(user_id, id);
	 CREATE UNIQUE INDEX IF NOT EXISTS notifications_once ON notifications(user_id, dedupe) WHERE dedupe <> '';
	 CREATE TABLE IF NOT EXISTS notify_muted (
	   user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE, kind TEXT NOT NULL, PRIMARY KEY(user_id, kind));
	 CREATE TABLE IF NOT EXISTS notify_channels (
	   user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
	   email_on INTEGER NOT NULL DEFAULT 0, email_to TEXT NOT NULL DEFAULT '',
	   webhook_on INTEGER NOT NULL DEFAULT 0, webhook_url TEXT NOT NULL DEFAULT '', webhook_secret TEXT NOT NULL DEFAULT '');`,
	// 43: account numbers are never given out again: users.id becomes AUTOINCREMENT. A table
	// others refer to is rebuilt in Go with foreign keys off (gosteps.go); this holds its place.
	`-- autoincrementUsers`,
	// 44: a server set up before first run had steps never wrote setupDone, and counted as set up
	// because it had accounts. It's written down once, so that is all first run reads.
	`INSERT INTO settings(key, value) SELECT 'setupDone', '1'
	   WHERE NOT EXISTS (SELECT 1 FROM settings WHERE key = 'setupDone') AND EXISTS (SELECT 1 FROM users);`,
	// 45: when an episode's intro and credits were last listened for (internal/introdetect), found
	// or not, so the background search after a scan does each episode once.
	`ALTER TABLE media_markers ADD COLUMN detected_at INTEGER NOT NULL DEFAULT 0;`,
	// 46: how a logo's white and dark versions are drawn, when an administrator chose
	// (library.LogoDrawing): "" for the automatic cut, and how different a colour must be to
	// be cut, in percent (0 for the usual).
	`ALTER TABLE logos ADD COLUMN draw TEXT NOT NULL DEFAULT '';
	 ALTER TABLE logos ADD COLUMN cut INTEGER NOT NULL DEFAULT 0;`,
}

func (d *DB) migrate(ctx context.Context) error {
	// No schema table: a new database, which starts as 0.8.0-alpha's. Anything else (busy,
	// damaged) must not be mistaken for that. It asks first because a missing table is an error
	// worth logging everywhere but here.
	var version, tables int
	if err := d.QueryRowContext(ctx, `SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'schema'`).Scan(&tables); err != nil {
		return fmt.Errorf("reading the schema version: %w", err)
	}
	if tables == 0 {
		if err := d.createBaseline(ctx); err != nil {
			return err
		}
		version = Base.Main
	} else if err := d.QueryRowContext(ctx, `SELECT version FROM schema LIMIT 1`).Scan(&version); err != nil {
		return fmt.Errorf("reading the schema version: %w", err)
	}
	if version < Base.Main {
		return ErrTooOld
	}
	// Every track is checked before anything runs, so a refused database is left as it was.
	for _, t := range tracks() {
		if n, err := strconv.Atoi(d.GetSetting(ctx, t.key, "0")); err != nil || n < t.base {
			return ErrTooOld
		}
	}
	for i := version; i < Base.Main+len(migrations); i++ {
		if err := d.applyMigration(ctx, i); err != nil {
			return fmt.Errorf("migration %d: %w", i+1, err)
		}
	}
	return nil
}

// applyMigration runs step i+1 and records it in one transaction: a crash or a failure
// part-way leaves the database as it was, not half changed (ALTER TABLE can't be run twice,
// so a half-done step would stop every later start).
func (d *DB) applyMigration(ctx context.Context, i int) error {
	if step := goSteps[i+1]; step != nil {
		return d.applyGoStep(ctx, i, step)
	}
	tx, err := d.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if _, err := tx.ExecContext(ctx, migrations[i-Base.Main]); err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM schema`); err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, `INSERT INTO schema(version) VALUES (?)`, i+1); err != nil {
		return err
	}
	return tx.Commit()
}

// Optimize lets SQLite refresh its query statistics; cheap, and done after a
// scan has changed a lot of rows.
func (d *DB) Optimize(ctx context.Context) {
	_, _ = d.ExecContext(ctx, `PRAGMA optimize`)
}

func Now() int64 { return time.Now().Unix() }

// Setting helpers.
func (d *DB) GetSetting(ctx context.Context, key, def string) string {
	var v string
	if err := d.QueryRowContext(ctx, `SELECT value FROM settings WHERE key = ?`, key).Scan(&v); err != nil {
		return def
	}
	return v
}

// Settings is every setting saved, in one statement, for pages that show many at once.
func (d *DB) Settings(ctx context.Context) (map[string]string, error) {
	rows, err := d.QueryContext(ctx, `SELECT key, value FROM settings`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	out := map[string]string{}
	for rows.Next() {
		var k, v string
		if err := rows.Scan(&k, &v); err != nil {
			return nil, err
		}
		out[k] = v
	}
	return out, rows.Err()
}

func (d *DB) SetSetting(ctx context.Context, key, value string) error {
	_, err := d.ExecContext(ctx, `INSERT INTO settings(key, value) VALUES(?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value`, key, value)
	return err
}
