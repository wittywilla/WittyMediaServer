// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package backup

import (
	"os"
	"path/filepath"
	"testing"
)

func readOr(p string) string {
	b, err := os.ReadFile(p)
	if err != nil {
		return "(not there)"
	}
	return string(b)
}

// Undo after the data folder has moved: the safety copy came along, and its list still names the
// old place. Nothing in it then counted as this folder's, nothing was put back, and the copy was
// removed with "What the restore replaced is back". Either it is put back, or nothing is touched
// and the copy stays.
func TestUndoAfterTheDataFolderMoved(t *testing.T) {
	old, data := t.TempDir(), t.TempDir()
	f := Folders{Data: data, Images: filepath.Join(data, "cache", "images")}
	const copyName = "before-restore-20260101-000000"
	dir := filepath.Join(f.Dir(), copyName)
	writeTestFile(t, filepath.Join(dir, "database", "wms.db"), []byte("old"))
	writeTestFile(t, filepath.Join(data, "wms.db"), []byte("new"))
	// As the restore wrote it, in the folder the data was in then.
	if err := saveJournal(dir, &journal{State: "done", Mode: "restore", Swaps: []swap{{
		Target: filepath.Join(old, "wms.db"), Aside: filepath.Join(old, DirName, copyName, "database", "wms.db"), Moved: true, In: true}}}); err != nil {
		t.Fatal(err)
	}
	if err := AskUndo(f, copyName); err != nil {
		t.Fatal(err)
	}
	res := Apply(f)
	if res == nil {
		t.Fatal("nothing was waiting")
	}
	db, kept := readOr(filepath.Join(data, "wms.db")), readOr(filepath.Join(dir, "database", "wms.db"))
	switch {
	case db == "old":
		// put back
	case !res.OK && kept == "old":
		// refused, and what the restore replaced is still kept
	default:
		t.Errorf("OK %v (%s): the database is %q and the safety copy holds %q", res.OK, res.Error, db, kept)
	}
}

// A restore cut off between moving a file aside and noting that it had: at the next start the
// list says nothing moved, but the file is in the safety copy and not in its place. It is put
// back from what is on the disk, and a safety copy that still holds something is never removed.
func TestRestoreCutOffBeforeItsNoteIsPutBack(t *testing.T) {
	data := t.TempDir()
	f := Folders{Data: data, Images: filepath.Join(data, "cache", "images")}
	const copyName = "before-restore-20260101-000000"
	dir := filepath.Join(f.Dir(), copyName)
	aside := filepath.Join(dir, "database", "wms.db")
	writeTestFile(t, aside, []byte("old"))
	if err := saveJournal(dir, &journal{State: "applying", Mode: "restore", Swaps: []swap{{
		Target: filepath.Join(data, "wms.db"), Source: filepath.Join(data, stagedName, "database", "wms.db"), Aside: aside}}}); err != nil {
		t.Fatal(err)
	}
	_ = Apply(f) // nothing is waiting; the start still looks for a restore cut off
	if db := readOr(filepath.Join(data, "wms.db")); db != "old" {
		t.Errorf("the database is %q, and the safety copy holds %q", db, readOr(aside))
	}
}

// A safety copy goes only once nothing is left in it but its list and empty folders.
func TestSafetyCopyWithSomethingInItStays(t *testing.T) {
	dir := filepath.Join(t.TempDir(), "before-restore-20260101-000000")
	writeTestFile(t, filepath.Join(dir, journalName), []byte("{}"))
	writeTestFile(t, filepath.Join(dir, "artwork", "images", "a.jpg"), []byte("x"))
	if removeEmptied(dir) {
		t.Fatal("a copy holding a picture was removed")
	}
	if got := readOr(filepath.Join(dir, "artwork", "images", "a.jpg")); got != "x" {
		t.Fatalf("the picture is %q", got)
	}
	if err := os.Remove(filepath.Join(dir, "artwork", "images", "a.jpg")); err != nil {
		t.Fatal(err)
	}
	if !removeEmptied(dir) {
		t.Error("a copy with nothing left in it stayed")
	}
	if _, err := os.Stat(dir); err == nil {
		t.Error("the emptied copy is still there")
	}
}

// An undo whose list can't be matched to this folder changes nothing and keeps the copy.
func TestUndoThatAppliesToNothingKeepsTheCopy(t *testing.T) {
	data := t.TempDir()
	f := Folders{Data: data, Images: filepath.Join(data, "cache", "images")}
	const copyName = "before-restore-20260101-000000"
	dir := filepath.Join(f.Dir(), copyName)
	writeTestFile(t, filepath.Join(dir, "database", "wms.db"), []byte("old"))
	writeTestFile(t, filepath.Join(data, "wms.db"), []byte("new"))
	elsewhere := t.TempDir()
	if err := saveJournal(dir, &journal{State: "done", Mode: "restore", Swaps: []swap{{
		Target: filepath.Join(elsewhere, "wms.db"), Aside: filepath.Join(elsewhere, "somewhere", "wms.db"), Moved: true, In: true}}}); err != nil {
		t.Fatal(err)
	}
	if err := AskUndo(f, copyName); err != nil {
		t.Fatal(err)
	}
	res := Apply(f)
	if res == nil || res.OK {
		t.Errorf("an undo with nothing to put back: %+v", res)
	}
	if db, kept := readOr(filepath.Join(data, "wms.db")), readOr(filepath.Join(dir, "database", "wms.db")); db != "new" || kept != "old" {
		t.Errorf("the database is %q and the safety copy holds %q", db, kept)
	}
}
