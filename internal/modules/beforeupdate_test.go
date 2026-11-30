// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"context"
	"crypto/ed25519"
	"io"
	"log/slog"
	"strings"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/update"
)

// Before a server update: the modules the new server turns off, and whether their update is ready.
// After it: the module is turned off, not deleted, and says it needs an update.
func TestBeforeYouUpdateAndNeedsAnUpdate(t *testing.T) {
	w := newWorld(t)
	w.publish("0.2.0", manifestJSON("0.2.0", "0.4.0", "0.4.x", MinAPI))
	m := w.manager()
	check(t, m)
	if s := installWait(t, m); s.Version != "0.2.0" {
		t.Fatalf("install: %+v", s)
	}
	if b := m.BeforeUpdate("0.4.5"); b != nil {
		t.Fatalf("a server in the same series turns nothing off: %+v", b)
	}
	if b := m.BeforeUpdate("dev"); b != nil {
		t.Fatalf("a version that can't be compared: %+v", b)
	}
	b := m.BeforeUpdate("0.5.0")
	if b == nil || len(b.Modules) != 1 || b.AllReady || b.Button != "Update anyway" || b.Title != "Before you update" {
		t.Fatalf("nothing for 0.5 yet: %+v", b)
	}
	if it := b.Modules[0]; it.ID != "wittyphotos" || it.From != "0.2.0" || it.Ready || it.To != "" || it.Line != "WittyPhotos 0.2.0: not ready yet" {
		t.Fatalf("%+v", it)
	}
	if !strings.Contains(b.Message, "WittyMediaServer 0.5 yet") {
		t.Fatalf("%q", b.Message)
	}

	// A version made for 0.5 is published: the update is ready.
	w.publish("0.3.0", manifestJSON("0.3.0", "0.5.0", "0.5.x", MinAPI))
	check(t, m)
	b = m.BeforeUpdate("0.5.0")
	if b == nil || !b.AllReady || b.Button != "Update everything" || b.Modules[0].To != "0.3.0" || b.Modules[0].Line != "WittyPhotos 0.2.0 → 0.3.0" {
		t.Fatalf("ready: %+v", b)
	}
	m.Close()

	// The server is updated: the module made for 0.4 is turned off, its files kept, and it says so.
	w.server = "0.5.0"
	m = w.manager()
	defer m.Close()
	check(t, m)
	s := one(t, m)
	if s.NeedsUpdate == nil || s.NeedsUpdate.Kind != FitNeedsUpdate || s.NeedsUpdate.Version != "0.2.0" || s.NeedsUpdate.Update != "0.3.0" || s.NeedsUpdate.Action != ActionUpdate {
		t.Fatalf("needs an update: %+v", s.NeedsUpdate)
	}
	if !w.installed("0.2.0") {
		t.Fatal("the version made for the older server was deleted")
	}
	usesBuiltin(t, m)
	// Update installs the version made for this server.
	if s := installWait(t, m); s.Version != "0.3.0" || s.NeedsUpdate != nil {
		t.Fatalf("after Update: %+v", s)
	}
}

// After a server update, while a module waits for a version made for the new server, the module manager looks again
// soon and again, not twice a day: once a version is published it is offered within the next look.
func TestRunLooksAgainSoonWhileAModuleWaits(t *testing.T) {
	oldFirst, oldEager, oldAge := firstCheck, eagerChecks, eagerMaxAge
	firstCheck, eagerChecks, eagerMaxAge = time.Millisecond, []time.Duration{20 * time.Millisecond}, time.Millisecond
	defer func() { firstCheck, eagerChecks, eagerMaxAge = oldFirst, oldEager, oldAge }()
	w := newWorld(t)
	w.publish("0.2.0", manifestJSON("0.2.0", "0.4.0", "0.4.x", MinAPI))
	m := w.manager()
	check(t, m)
	if s := installWait(t, m); s.Version != "0.2.0" {
		t.Fatalf("install: %+v", s)
	}
	m.Close()

	// Updated to 0.5, with nothing made for 0.5 yet.
	w.server = "0.5.0"
	m = New(Config{Dir: w.dir, Server: w.server, Builtins: [][]byte{manifestJSON(builtinVersion, "0.1.0", "0.9.x", MinAPI)}, Keys: []ed25519.PublicKey{w.pub},
		Fetch: &update.Fetcher{UserAgent: "test", Transport: w.gh}, Log: slog.New(slog.NewTextHandler(io.Discard, nil)), CheckEnabled: func() bool { return true }})
	defer m.Close()
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() { m.Run(ctx); close(done) }()
	defer func() { cancel(); <-done }()
	until := func(what string, ok func() bool) {
		t.Helper()
		for deadline := time.Now().Add(time.Minute); !ok(); time.Sleep(5 * time.Millisecond) {
			if time.Now().After(deadline) {
				t.Fatalf("timed out: %s", what)
			}
		}
	}
	until("the first look", func() bool { s := one(t, m); return s.NeedsUpdate != nil && m.Report().CheckedAt != 0 })
	if !m.WaitingForVersion() {
		t.Fatalf("not waiting: %+v", one(t, m).NeedsUpdate)
	}
	w.gh.mu.Lock()
	first := w.gh.requests
	w.gh.mu.Unlock()
	until("looking again while it waits", func() bool { w.gh.mu.Lock(); defer w.gh.mu.Unlock(); return w.gh.requests > first })

	// A version made for 0.5 is published: the next look offers it as Update, and the hurry ends.
	w.publish("0.3.0", manifestJSON("0.3.0", "0.5.0", "0.5.x", MinAPI))
	until("Update offered", func() bool { n := one(t, m).NeedsUpdate; return n != nil && n.Update == "0.3.0" })
	if m.WaitingForVersion() {
		t.Fatal("still waiting with a version offered")
	}
}
