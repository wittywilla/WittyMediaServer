// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"os"
	"strconv"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/backup"
)

// A schedule that has never run catches up like one that has. Until its first backup the next
// one was always worked out from now, so a machine never on at the chosen hour (a desktop off at
// night, a NAS on a power timer) never made one, and nothing said so.
func TestScheduledBackupCatchesUpBeforeItsFirstRun(t *testing.T) {
	b := newBackupServer(t)
	b.backup.soonest = 10 * time.Millisecond
	f := b.backupFolders()
	if err := os.MkdirAll(f.Dir(), 0o700); err != nil {
		t.Fatal(err)
	}
	// An hour that isn't now, so nothing is due by the clock in the next few seconds.
	hour := (time.Now().Hour() + 12) % 24
	if w := b.call("PUT", "/api/backup/schedule", b.admin, map[string]any{"frequency": "daily", "hour": hour, "keep": 5, "parts": []string{"settings"}, "current": backupPassword}); w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if since := b.DB.GetSetting(t.Context(), backupSinceSetting, ""); since == "" {
		t.Error("when the schedule was set isn't kept")
	}
	// Set two days ago, and the server was off each time its hour came round.
	if err := b.DB.SetSetting(t.Context(), backupSinceSetting, strconv.FormatInt(time.Now().Add(-48*time.Hour).Unix(), 10)); err != nil {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(t.Context())
	defer cancel()
	b.StartBackupSchedule(ctx)
	deadline := time.Now().Add(20 * time.Second)
	for time.Now().Before(deadline) {
		for _, i := range backup.List(f) {
			if i.Auto {
				return
			}
		}
		time.Sleep(50 * time.Millisecond)
	}
	t.Error("no backup was made for the times missed")
}
