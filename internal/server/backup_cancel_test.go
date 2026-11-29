// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"os"
	"path/filepath"
	"testing"
)

// A restore still being unpacked can't be taken back from under it: the unpacking carried on
// into the folder just removed, made it again as it went, and the next start brought in part
// of a backup.
func TestARestoreBeingUnpackedCantBeTakenBack(t *testing.T) {
	b := newBackupServer(t)
	staged := filepath.Join(b.backupFolders().Data, "restore-staged")
	if err := os.MkdirAll(staged, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(staged, "half"), []byte("x"), 0o600); err != nil {
		t.Fatal(err)
	}
	b.backup.mu.Lock()
	b.backup.job = backupJob{Kind: "restore", Running: true}
	b.backup.mu.Unlock()
	defer func() {
		b.backup.mu.Lock()
		b.backup.job = backupJob{}
		b.backup.mu.Unlock()
	}()

	w := b.call("DELETE", "/api/backup/restore/request", b.admin, nil)
	if w.Code != 409 {
		t.Errorf("taking back a restore that is being unpacked: %d %s, want 409", w.Code, w.Body)
	}
	if _, err := os.Stat(filepath.Join(staged, "half")); err != nil {
		t.Errorf("what was being unpacked was removed under the unpacking: %v", err)
	}
}
