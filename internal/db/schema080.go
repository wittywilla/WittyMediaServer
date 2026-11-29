// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package db

import (
	"context"
	_ "embed"
	"fmt"
	"strconv"
)

// The database as 0.8.0-alpha left it, in one go. Every step each track took up to
// 0.8.0-alpha (main 40, WittyTV 9, metadata 14, music 2, library conversion 3, games 9) is
// in baseline080.sql, written out by SQLite itself after running those steps on an empty
// file; they seeded no rows. The steps since then are in the lists. A new database is the
// baseline and then those steps: the same road a 0.8.0-alpha database takes to today.
//
// A database from before 0.8.0-alpha is refused with TooOldWords. 0.8.5-alpha still has
// every step, so an owner on 0.6 or 0.7 starts that once on their data first.
//
//go:embed baseline080.sql
var baseline080 string

// Base is how far each track had gone at 0.8.0-alpha: what baseline080 holds.
var Base = Versions{Main: 40, TV: 9, Metadata: 14, Music: 2, Games: 9, LibTranscode: 3}

// TooOldWords say what to do with data from before 0.8.0-alpha.
const TooOldWords = "This data was made by WittyMediaServer before 0.8.0. Install 0.8.5-alpha once and start it, so it brings everything up to date, then install 0.9."

type tooOld struct{}

func (tooOld) Error() string { return TooOldWords }

// ErrTooOld is the refusal of a database from before 0.8.0-alpha. Nothing in it is changed.
var ErrTooOld error = tooOld{}

// The tracks with no steps since 0.8.0-alpha. A new step goes here, as the main list's do.
var (
	musicMigrations        []string
	libTranscodeMigrations []string
	gameMigrations         []string
)

// track is one list of steps that keeps its version in a setting rather than in schema.
type track struct {
	key, name string
	base      int
	steps     []string
}

// tracks are the other lists, in the order they run, after the main one.
func tracks() []track {
	return []track{
		{"schema.wittytv", "wittytv", Base.TV, wittyTVMigrations},
		{"schema.metadata", "metadata", Base.Metadata, metadataMigrations},
		{"schema.music", "music", Base.Music, musicMigrations},
		{"schema.libtranscode", "library conversion", Base.LibTranscode, libTranscodeMigrations},
		{"schema.games", "games", Base.Games, gameMigrations},
	}
}

// Before says whether any track of v is behind that of b.
func (v Versions) Before(b Versions) bool {
	return v.Main < b.Main || v.TV < b.TV || v.Metadata < b.Metadata || v.Music < b.Music || v.Games < b.Games || v.LibTranscode < b.LibTranscode
}

// migrateTrack runs the steps of one track that this database hasn't had.
func (d *DB) migrateTrack(ctx context.Context, t track) error {
	version, err := strconv.Atoi(d.GetSetting(ctx, t.key, "0"))
	if err != nil {
		return fmt.Errorf("%s isn't a version", t.key)
	}
	if version < t.base {
		return ErrTooOld
	}
	for i := version; i < t.base+len(t.steps); i++ {
		if _, err := d.ExecContext(ctx, t.steps[i-t.base]); err != nil {
			return fmt.Errorf("%s migration %d: %w", t.name, i+1, err)
		}
		if err := d.SetSetting(ctx, t.key, strconv.Itoa(i+1)); err != nil {
			return err
		}
	}
	return nil
}

// createBaseline makes a new database the 0.8.0-alpha one, with every track's version, in one
// transaction: a failure leaves the file as it was.
func (d *DB) createBaseline(ctx context.Context) error {
	tx, err := d.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	if _, err := tx.ExecContext(ctx, baseline080); err != nil {
		return fmt.Errorf("the 0.8.0 baseline: %w", err)
	}
	if _, err := tx.ExecContext(ctx, `INSERT INTO schema(version) VALUES (?)`, Base.Main); err != nil {
		return err
	}
	for _, t := range tracks() {
		if _, err := tx.ExecContext(ctx, `INSERT OR REPLACE INTO settings(key, value) VALUES (?, ?)`, t.key, strconv.Itoa(t.base)); err != nil {
			return err
		}
	}
	return tx.Commit()
}
