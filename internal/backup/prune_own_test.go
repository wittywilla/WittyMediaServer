// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package backup

import (
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
	"time"
)

// names writes empty scheduled backups into a folder, oldest first, an hour apart.
func scheduledFiles(t *testing.T, dir string, names ...string) {
	t.Helper()
	for i, n := range names {
		p := filepath.Join(dir, n)
		writeTestFile(t, p, []byte("x"))
		at := time.Now().Add(time.Duration(i-len(names)) * time.Hour)
		_ = os.Chtimes(p, at, at)
	}
}

func left(t *testing.T, dir string) string {
	t.Helper()
	entries, err := os.ReadDir(dir)
	if err != nil {
		t.Fatal(err)
	}
	var names []string
	for _, e := range entries {
		if ValidName(e.Name()) {
			names = append(names, e.Name())
		}
	}
	sort.Strings(names)
	return strings.Join(names, " ")
}

// Two servers saving their scheduled backups to one shared folder each keep their own newest
// few. Either used to count the other's as its own, so with "keep 1" the first to run each
// night was left with none.
func TestTwoServersSharingAFolderPruneOnlyTheirOwn(t *testing.T) {
	share := filepath.Join(t.TempDir(), "share")
	if err := os.MkdirAll(share, 0o700); err != nil {
		t.Fatal(err)
	}
	a, _ := aServer(t)
	a.Store, a.Owner = share, OwnerTag("server-a")
	b := a
	b.Owner = OwnerTag("server-b")
	if a.Owner == b.Owner || len(a.Owner) != 9 {
		t.Fatalf("marks %q and %q", a.Owner, b.Owner)
	}
	at := time.Date(2026, 3, 1, 3, 0, 0, 0, time.UTC)
	var mine, theirs []string
	for i := range 3 {
		mine = append(mine, newName(a, true, at.Add(time.Duration(i)*24*time.Hour)))
		theirs = append(theirs, newName(b, true, at.Add(time.Duration(i)*24*time.Hour)))
	}
	if !strings.Contains(mine[0], a.Owner) || !ValidName(mine[0]) {
		t.Fatalf("a scheduled backup's name doesn't carry its server's mark: %s", mine[0])
	}
	scheduledFiles(t, share, mine[0], theirs[0], mine[1], theirs[1], mine[2], theirs[2])

	removed := Prune(a, 1)
	if len(removed) != 2 {
		t.Errorf("server A removed %v, want its own two oldest", removed)
	}
	if got, want := left(t, share), strings.Join(sortedCopy(append([]string{mine[2]}, theirs...)), " "); got != want {
		t.Errorf("after server A pruned:\n got %s\nwant %s", got, want)
	}
}

// Backups made before names carried a mark are this server's while no other server's are in
// the folder, and nobody's to remove once another server's are.
func TestBackupsWithNoMarkArePrunedOnlyWhenNoOtherServerSharesTheFolder(t *testing.T) {
	f, _ := aServer(t)
	if err := os.MkdirAll(f.Dir(), 0o700); err != nil {
		t.Fatal(err)
	}
	f.Owner = OwnerTag("server-a")
	old := []string{"wms-backup-auto-20260101-030000.zip", "wms-backup-auto-20260102-030000.zip"}
	mine := newName(f, true, time.Date(2026, 3, 1, 3, 0, 0, 0, time.UTC))
	scheduledFiles(t, f.Dir(), old[0], old[1], mine)
	if removed := Prune(f, 1); len(removed) != 2 {
		t.Errorf("alone in the folder: removed %v, want the two older ones", removed)
	}

	other := f
	other.Owner = OwnerTag("server-b")
	scheduledFiles(t, f.Dir(), old[0], old[1], newName(other, true, time.Date(2026, 3, 2, 3, 0, 0, 0, time.UTC)), mine)
	if removed := Prune(f, 1); len(removed) != 0 {
		t.Errorf("with another server's backups in the folder: removed %v, want none", removed)
	}
	// Ones made by hand are never pruned, marked folder or not.
	scheduledFiles(t, f.Dir(), "wms-backup-20260101-120000.zip")
	if removed := Prune(f, 1); len(removed) != 0 {
		t.Errorf("removed %v", removed)
	}
}

func sortedCopy(s []string) []string {
	out := append([]string(nil), s...)
	sort.Strings(out)
	return out
}
