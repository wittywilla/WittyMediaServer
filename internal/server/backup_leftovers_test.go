// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"os"
	"path/filepath"
	"testing"
	"time"
)

// A backup cut off (a crash, a kill, the power) leaves its work folder behind, with a whole copy
// of the database in it that no password protects. In the data folder that is cleared at the next
// start. In a folder chosen for backups (another drive, a share) it never was: the start's
// clearing runs before the database that says where that folder is has been opened.
func TestLeftoversInTheChosenBackupFolderAreCleared(t *testing.T) {
	b := newBackupServer(t)
	chosen := t.TempDir()
	if err := b.DB.SetSetting(t.Context(), backupFolderSetting, chosen); err != nil {
		t.Fatal(err)
	}
	raw := filepath.Join(chosen, ".backup-work-123", "wms.db.raw")
	if err := os.MkdirAll(filepath.Dir(raw), 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(raw, []byte("the whole database"), 0o600); err != nil {
		t.Fatal(err)
	}
	keep := filepath.Join(chosen, "holiday.txt")
	if err := os.WriteFile(keep, []byte("x"), 0o600); err != nil {
		t.Fatal(err)
	}
	old := time.Now().Add(-11 * time.Minute)
	_ = os.Chtimes(filepath.Dir(raw), old, old)
	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	b.StartBackupSchedule(ctx)
	for deadline := time.Now().Add(5 * time.Second); time.Now().Before(deadline); time.Sleep(20 * time.Millisecond) {
		if _, err := os.Stat(filepath.Dir(raw)); err != nil {
			break
		}
	}
	if _, err := os.Stat(raw); err == nil {
		t.Error("the copy of the database a cut-off backup left is still in the chosen folder")
	}
	if _, err := os.Stat(keep); err != nil {
		t.Error("something else in the chosen folder was removed")
	}
}
