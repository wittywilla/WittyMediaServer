// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"crypto/ed25519"
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"slices"
	"testing"
	"time"

	"github.com/wittywilla/wittymodule"
)

// A module from the store made for an older server is turned off after the server's update, and Remove takes it off:
// before, the module manager took it for already gone (its version is never loaded, so nothing looked on disk), Remove
// answered success and did nothing, and post-update setup could never be finished.
func TestRemovingAStoreModuleMadeForAnOlderServer(t *testing.T) {
	pub, key, _ := ed25519.GenerateKey(nil)
	dir := filepath.Join(t.TempDir(), "modules")
	starter := filepath.Join(t.TempDir(), "starter")
	if err := os.MkdirAll(starter, 0o755); err != nil {
		t.Fatal(err)
	}
	mod := listedModule("wittyink", "WittyInk")
	mod.Repo = "wittywilla/WittyInk"
	mod.Libraries = []string{"books"}
	mod.Versions = []wittymodule.CatalogVersion{webReleaseFor(t, starter, key, "wittyink", "WittyInk", "wittywilla/WittyInk", "0.2.0", "0.8.0", "0.8.x")}
	raw := testStoreCatalog(1, mod)
	_ = os.WriteFile(filepath.Join(starter, wittymodule.CatalogName), raw, 0o644)
	_ = os.WriteFile(filepath.Join(starter, wittymodule.CatalogName+".sig"), signed(key, raw), 0o644)
	cfg := Config{Dir: dir, Server: "0.8.5-alpha", Starter: starter, Keys: []ed25519.PublicKey{pub}, Log: slog.New(slog.NewTextHandler(io.Discard, nil))}
	m := New(cfg)
	s := NewStores(StoresConfig{Manager: m, Dir: dir, Log: cfg.Log})
	if _, err := s.InstallWithNeeds("wittyink", "admin"); err != nil {
		t.Fatal(err)
	}
	if r := waitRun(t, s); r.Updated != 1 || r.Failed != 0 {
		t.Fatalf("install on 0.8: %+v", r)
	}
	m.Close()

	// The server is updated to 0.9: the module is turned off, waiting for a choice.
	cfg.Server = MinModuleServer
	m = New(cfg)
	defer m.Close()
	st := reportOf(m, "wittyink")
	if st.NeedsUpdate == nil || !st.Installed || st.Enabled {
		t.Fatalf("after the update, turned off and needing a choice: %+v", st)
	}
	if !m.WaitingForVersion() {
		t.Fatal("a module turned off with no version for this server isn't waiting for one")
	}

	// A library needs it: Remove names it, and the library is kept, waiting for the module.
	books := map[string][]string{"books": {"Books"}}
	err := m.RemoveModule("wittyink", books)
	if inUse, ok := err.(*ErrInUse); !ok || len(inUse.Libraries) != 1 || inUse.Libraries[0] != "Books" {
		t.Fatalf("remove with a library that needs it: %v", err)
	}
	if err := m.RemoveModule("wittyink", nil); err != nil {
		t.Fatal(err)
	}
	st = reportOf(m, "wittyink")
	if st.Installed || st.NeedsUpdate != nil {
		t.Fatalf("Remove left it on the server: %+v", st)
	}
	if m.WaitingForVersion() {
		t.Fatal("still waiting for a version of a module that was removed")
	}
	m.Close()

	// And it stays gone after a restart.
	m = New(cfg)
	if st := reportOf(m, "wittyink"); st.Installed || st.NeedsUpdate != nil {
		t.Fatalf("back after a restart: %+v", st)
	}
}

// Once a version made for this server is in the catalogue, Update installs it over the one turned off, and what the
// module saved is still there.
func TestUpdatingAStoreModuleMadeForAnOlderServer(t *testing.T) {
	pub, key, _ := ed25519.GenerateKey(nil)
	dir := filepath.Join(t.TempDir(), "modules")
	starter := filepath.Join(t.TempDir(), "starter")
	if err := os.MkdirAll(starter, 0o755); err != nil {
		t.Fatal(err)
	}
	mod := listedModule("wittyink", "WittyInk")
	mod.Repo = "wittywilla/WittyInk"
	mod.Libraries = []string{"books"}
	old := webReleaseFor(t, starter, key, "wittyink", "WittyInk", "wittywilla/WittyInk", "0.2.0", "0.8.0", "0.8.x")
	catalogue := func(versions ...wittymodule.CatalogVersion) {
		mod.Versions = versions
		raw := testStoreCatalog(int64(len(versions)), mod)
		_ = os.WriteFile(filepath.Join(starter, wittymodule.CatalogName), raw, 0o644)
		_ = os.WriteFile(filepath.Join(starter, wittymodule.CatalogName+".sig"), signed(key, raw), 0o644)
	}
	catalogue(old)
	cfg := Config{Dir: dir, Server: "0.8.5-alpha", Starter: starter, Keys: []ed25519.PublicKey{pub}, Log: slog.New(slog.NewTextHandler(io.Discard, nil))}
	m := New(cfg)
	s := NewStores(StoresConfig{Manager: m, Dir: dir, Log: cfg.Log})
	if _, err := s.InstallWithNeeds("wittyink", "admin"); err != nil {
		t.Fatal(err)
	}
	if r := waitRun(t, s); r.Updated != 1 || r.Failed != 0 {
		t.Fatalf("install on 0.8: %+v", r)
	}
	m.Close()
	saved := filepath.Join(dir, "wittyink", "data", "notes.json")
	if err := os.MkdirAll(filepath.Dir(saved), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(saved, []byte(`{"kept":true}`), 0o644); err != nil {
		t.Fatal(err)
	}

	// The server is updated to 0.9, and the catalogue now has a version made for it.
	catalogue(old, webReleaseFor(t, starter, key, "wittyink", "WittyInk", "wittywilla/WittyInk", "0.3.0", MinModuleServer, "0.9.x"))
	cfg.Server = MinModuleServer
	m = New(cfg)
	defer m.Close()
	st := reportOf(m, "wittyink")
	if st.NeedsUpdate == nil || st.NeedsUpdate.Kind != FitNeedsUpdate || st.NeedsUpdate.Update != "0.3.0" || st.Enabled {
		t.Fatalf("after the update, Update is offered: %+v %+v", st, st.NeedsUpdate)
	}
	if m.WaitingForVersion() {
		t.Fatal("waiting for a version that is offered")
	}
	s = NewStores(StoresConfig{Manager: m, Dir: dir, Log: cfg.Log})
	if _, err := s.InstallWithNeeds("wittyink", "admin"); err != nil {
		t.Fatal(err)
	}
	if r := waitRun(t, s); r.Updated != 1 || r.Failed != 0 {
		t.Fatalf("Update on 0.9: %+v", r)
	}
	st = reportOf(m, "wittyink")
	if st.Version != "0.3.0" || !st.Installed || !st.Enabled || st.NeedsUpdate != nil {
		t.Fatalf("after Update: %+v", st)
	}
	if b, err := os.ReadFile(saved); err != nil || string(b) != `{"kept":true}` {
		t.Fatalf("what it saved: %q %v", b, err)
	}
}

// While a module waits for a version, the catalogue is looked at after 15 minutes, then less and less often down to
// every 2 hours; once nothing waits, twice a day again.
func TestLooksSoonerWhileAModuleWaitsForAVersion(t *testing.T) {
	var got []time.Duration
	step := 0
	for range 7 {
		var d time.Duration
		d, step = nextCheck(true, step)
		got = append(got, d)
	}
	want := []time.Duration{15 * time.Minute, 15 * time.Minute, 30 * time.Minute, time.Hour, 2 * time.Hour, 2 * time.Hour, 2 * time.Hour}
	if !slices.Equal(got, want) {
		t.Fatalf("pauses while waiting: %v", got)
	}
	if d, s := nextCheck(false, step); d != 12*time.Hour || s != 0 {
		t.Fatalf("once nothing waits: %v, step %d", d, s)
	}
	if d, _ := nextCheck(true, 0); d != 15*time.Minute {
		t.Fatalf("waiting again starts over: %v", d)
	}
}

func reportOf(m *Manager, id string) Status {
	for _, st := range m.Report().Modules {
		if st.ID == id {
			return st
		}
	}
	return Status{}
}
