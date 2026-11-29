// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"strings"
	"testing"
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
