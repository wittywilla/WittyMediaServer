// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package backup

import (
	"archive/zip"
	"bytes"
	"context"
	"errors"
	"os"
	"path/filepath"
	"testing"
)

// A picture that can't be read is left out and said; the database isn't something a backup
// can do without. A backup that "succeeded" without it would also let a schedule prune the
// older, whole ones.
func TestABackupIsNotMadeWithoutItsDatabase(t *testing.T) {
	var problems []string
	o := &Options{Problem: func(file, why string) { problems = append(problems, file) }}
	sink := &zipSink{zw: zip.NewWriter(&bytes.Buffer{}), opts: o, man: &Manifest{}}
	gone := filepath.Join(t.TempDir(), "not-there")

	if err := sink.addFile(context.Background(), "artwork", "artwork/a.jpg", gone); err != nil {
		t.Fatalf("a picture that can't be read stopped the backup: %v", err)
	}
	if len(problems) != 1 {
		t.Fatalf("the picture left out wasn't said: %v", problems)
	}
	if err := sink.addFile(context.Background(), "", dbEntry, gone); err == nil {
		t.Fatal("the backup carried on without its database")
	}
}

// localised is an operating system's error with its words in another language, as Windows
// gives them when it isn't set to English.
type localised struct{ errno error }

func (l localised) Error() string { return "Le fichier ne peut pas être déplacé" }
func (l localised) Unwrap() error { return l.errno }

// A move to another drive is known by its error number, not by English words.
func TestAMoveAcrossDrivesIsKnownByItsNumber(t *testing.T) {
	err := &os.LinkError{Op: "rename", Old: "a", New: "b", Err: localised{crossDeviceErrno}}
	if !isCrossDevice(err) {
		t.Error("a move across drives, said in another language, wasn't taken for one")
	}
	if isCrossDevice(&os.LinkError{Op: "rename", Old: "a", New: "b", Err: errors.New("access is denied")}) {
		t.Error("another failure was taken for a move across drives")
	}
}
