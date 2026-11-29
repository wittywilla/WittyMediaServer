// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"errors"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/tasks"
)

// A scan the server's own stopping cut short carries on at the next start. It is written down as
// it ends, as anything cut short is, but it isn't a failed scan for the bell, or for an email or
// a webhook: each restart during a scan raised one.
func TestAScanStoppedByTheServerIsNotAFailedScan(t *testing.T) {
	ts := newTestServer(t)
	_, admin := ts.user(t, "boss", "adult", true, "")
	if ts.Scanner == nil {
		t.Skip("no scanner in this server")
	}
	ts.Scanner.Stopping()
	h := ts.Tasks.Start(tasks.Spec{Type: tasks.TypeScan, Title: "Scanning Films", LibraryName: "Films"})
	h.Fail("The server stopped during this scan. It carries on where it left off when the server starts again.", "", errors.New("context canceled"))
	ts.Tasks.Settle()
	if l := notesOf(t, ts, admin); len(l.Notes) != 0 {
		t.Errorf("a restart during a scan told the administrator: %+v", l.Notes)
	}
}
