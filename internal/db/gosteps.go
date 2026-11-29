// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package db

import (
	"context"
	"database/sql"
	"fmt"
	"regexp"
	"strings"
)

// goSteps are main steps that SQL in the usual transaction can't take: rebuilding a table other
// tables refer to. Dropping it with foreign keys on would delete every row that refers to it, so
// they run on a connection of their own with foreign keys off, and every reference is checked
// before the step is kept. The step's place in the main list holds its comment only.
var goSteps = map[int]func(ctx context.Context, tx *sql.Tx) error{
	43: autoincrementUsers,
}

// autoincrementUsers gives users.id AUTOINCREMENT: an account's number is never given to another
// account, even once the account with the highest number is removed. Accounts and profiles keep
// their numbers, and everything that refers to them stays.
func autoincrementUsers(ctx context.Context, tx *sql.Tx) error {
	return autoincrementTable(ctx, tx, "users")
}

var plainRowID = regexp.MustCompile(`(?i)\bid\s+INTEGER\s+PRIMARY\s+KEY\b`)

// autoincrementTable rebuilds table with AUTOINCREMENT on its id, keeping its columns, rows,
// indexes and triggers. Foreign keys must be off on tx's connection.
func autoincrementTable(ctx context.Context, tx *sql.Tx, table string) error {
	var create string
	if err := tx.QueryRowContext(ctx, `SELECT sql FROM sqlite_master WHERE type = 'table' AND name = ?`, table).Scan(&create); err != nil {
		return fmt.Errorf("reading %s: %w", table, err)
	}
	if strings.Contains(strings.ToUpper(create), "AUTOINCREMENT") {
		return nil
	}
	loc := plainRowID.FindStringIndex(create)
	open := strings.Index(create, "(")
	if loc == nil || open < 0 {
		return fmt.Errorf("%s has no id INTEGER PRIMARY KEY", table)
	}
	tmp := table + "_autoinc"
	rebuilt := `CREATE TABLE "` + tmp + `" ` + create[open:loc[1]] + ` AUTOINCREMENT` + create[loc[1]:]
	// Its indexes and triggers go with it, and come back as they were.
	var extras []string
	rows, err := tx.QueryContext(ctx, `SELECT sql FROM sqlite_master WHERE tbl_name = ? AND type IN ('index', 'trigger') AND sql IS NOT NULL`, table)
	if err != nil {
		return err
	}
	for rows.Next() {
		var q string
		if err := rows.Scan(&q); err != nil {
			rows.Close()
			return err
		}
		extras = append(extras, q)
	}
	rows.Close()
	cols, err := tx.QueryContext(ctx, `SELECT name FROM pragma_table_info(?) ORDER BY cid`, table)
	if err != nil {
		return err
	}
	var names []string
	for cols.Next() {
		var c string
		if err := cols.Scan(&c); err != nil {
			cols.Close()
			return err
		}
		names = append(names, `"`+c+`"`)
	}
	cols.Close()
	list := strings.Join(names, ", ")
	// Triggers on other tables name this one: with the old rename, they aren't parsed again
	// while it is briefly gone, and keep naming it by name, which is the rebuilt table's.
	if _, err := tx.ExecContext(ctx, `PRAGMA legacy_alter_table = ON`); err != nil {
		return err
	}
	defer func() { _, _ = tx.ExecContext(context.Background(), `PRAGMA legacy_alter_table = OFF`) }()
	for _, q := range []string{
		rebuilt,
		`INSERT INTO "` + tmp + `" (` + list + `) SELECT ` + list + ` FROM "` + table + `"`,
		`DROP TABLE "` + table + `"`,
		`ALTER TABLE "` + tmp + `" RENAME TO "` + table + `"`,
	} {
		if _, err := tx.ExecContext(ctx, q); err != nil {
			return fmt.Errorf("rebuilding %s: %w", table, err)
		}
	}
	for _, q := range extras {
		if _, err := tx.ExecContext(ctx, q); err != nil {
			return fmt.Errorf("rebuilding %s: %w", table, err)
		}
	}
	return nil
}

// applyGoStep runs step i+1 from goSteps on a connection of its own with foreign keys off, and
// keeps it only if every reference still holds.
func (d *DB) applyGoStep(ctx context.Context, i int, step func(context.Context, *sql.Tx) error) error {
	conn, err := d.Conn(ctx)
	if err != nil {
		return err
	}
	defer conn.Close()
	if _, err := conn.ExecContext(ctx, `PRAGMA foreign_keys = OFF`); err != nil {
		return err
	}
	// Back on before the connection returns to the pool, whatever happened.
	defer func() { _, _ = conn.ExecContext(context.Background(), `PRAGMA foreign_keys = ON`) }()
	tx, err := conn.BeginTx(ctx, nil)
	if err != nil {
		return err
	}
	defer tx.Rollback()
	// Rows already pointing nowhere (a database that once ran without foreign keys) aren't this
	// step's doing and mustn't stop the server: only new ones fail it.
	before, err := brokenReferences(ctx, tx)
	if err != nil {
		return err
	}
	if err := step(ctx, tx); err != nil {
		return err
	}
	after, err := brokenReferences(ctx, tx)
	if err != nil {
		return err
	}
	if after > before {
		return fmt.Errorf("the step would leave %d rows that refer to nothing, so nothing was changed; it is tried again at the next start", after-before)
	}
	if _, err := tx.ExecContext(ctx, `DELETE FROM schema`); err != nil {
		return err
	}
	if _, err := tx.ExecContext(ctx, `INSERT INTO schema(version) VALUES (?)`, i+1); err != nil {
		return err
	}
	return tx.Commit()
}

// brokenReferences counts the rows that refer to one that isn't there.
func brokenReferences(ctx context.Context, tx *sql.Tx) (int, error) {
	rows, err := tx.QueryContext(ctx, `PRAGMA foreign_key_check`)
	if err != nil {
		return 0, err
	}
	defer rows.Close()
	n := 0
	for rows.Next() {
		n++
	}
	return n, rows.Err()
}
