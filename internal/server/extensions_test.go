// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"encoding/json"
	"errors"
	"net/http/httptest"
	"strconv"
	"strings"
	"sync"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/library"
	modmgr "github.com/wittywilla/wittymediaserver/internal/modules"
	"github.com/wittywilla/wittymodule"
	"github.com/wittywilla/wittymodule/host"
)

// fakeExt is the modules in use, as the module manager would answer for them.
type fakeExt struct {
	in    []modmgr.InUse
	feats []modmgr.FeatureInUse
	left  map[string]string
}

func (f fakeExt) Integrations() ([]modmgr.InUse, uint64) { return f.in, 1 }
func (f fakeExt) Features() ([]modmgr.FeatureInUse, map[string]string) {
	return f.feats, f.left
}
func (f fakeExt) Feature(caller, name string) (modmgr.FeatureInUse, error) {
	for _, m := range f.in {
		if m.ID != caller {
			continue
		}
		for _, u := range m.Integration.Uses {
			if u.Name != name {
				continue
			}
			for _, x := range f.feats {
				if x.Name == name && wittymodule.FeatureInRange(x.Version, u.Range) {
					return x, nil
				}
			}
			return modmgr.FeatureInUse{}, &modmgr.FeatureError{Text: "not there"}
		}
	}
	return modmgr.FeatureInUse{}, &modmgr.FeatureError{NotUsed: true, Text: "doesn't use it"}
}

// helloIntegration is the template module's (WittyModule template/wittyhello), in short.
func helloIntegration() *wittymodule.Integration {
	return &wittymodule.Integration{Format: wittymodule.IntegrationFormat, FormatVersion: wittymodule.IntegrationFormatVersion, Module: "wittyhello",
		HTTP: []wittymodule.Route{
			{Path: "/items/{id}/notes", Methods: []string{"POST"}, Auth: "user", Item: "id"},
			{Path: "/items/{id}/bookmarks", Methods: []string{"POST"}, Auth: "user", Item: "id"},
			{Path: "/notes/tidy", Methods: []string{"POST"}, Auth: "admin"},
		},
		SDUI: &wittymodule.SDUIPart{Ops: []wittymodule.Op{
			{ID: "wittyhello.note.add", HTTP: "POST /items/{id}/notes"},
			{ID: "wittyhello.bookmark", HTTP: "POST /items/{id}/bookmarks"},
			{ID: "wittyhello.tidy", HTTP: "POST /notes/tidy"},
		}},
		Extends: &wittymodule.Extends{
			Menus: []wittymodule.MenuEntry{
				{ID: "wittyhello-tidy", Menu: "admin", Label: "Tidy notes", Admin: true, Run: wittymodule.Run{Op: "wittyhello.tidy"}},
				{ID: "wittyhello-mine", Menu: "account", Label: "My notes", Run: wittymodule.Run{Page: "wittyhello"}},
			},
			Actions: []wittymodule.Action{{ID: "wittyhello-note", On: "item", Label: "Add a note", Run: wittymodule.Run{Op: "wittyhello.note.add"}}},
			PlayerControls: []wittymodule.PlayerControl{{ID: "wittyhello-bookmark", Label: "Bookmark", Icon: "star", Place: "bar",
				MediaKinds: []string{"video"}, Run: wittymodule.Run{Op: "wittyhello.bookmark"}}},
			Jobs: []wittymodule.Job{{ID: "wittyhello-tidy", Label: "Tidy", Every: "1h", AtStart: true}},
		},
		Provides: []wittymodule.Feature{{Name: "hello.notes", Version: "1.0.0", Calls: []string{"count"}}},
	}
}

func TestExtensionsArePerPerson(t *testing.T) {
	ts := newTestServer(t)
	in := helloIntegration()
	ts.extModsForTest = fakeExt{in: []modmgr.InUse{{ID: "wittyhello", Name: "WittyHello", Integration: in}},
		feats: []modmgr.FeatureInUse{{Name: "hello.notes", Version: "1.0.0", Module: "wittyhello", Web: true}, {Name: "hello.server", Version: "1.0.0", Module: "wittyhello"}}}
	_, adminTok := ts.user(t, "boss", "adult", true, "")
	_, palTok := ts.user(t, "pal", "adult", false, "")

	var got Extensions
	w := ts.do(t, "GET", "/api/extensions", adminTok, nil)
	if err := json.Unmarshal(w.Body.Bytes(), &got); err != nil || w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if got.Version != modmgr.ExtVersion || len(got.Menus) != 2 || len(got.Actions) != 1 || len(got.PlayerControls) != 1 {
		t.Fatalf("an administrator sees: %+v", got)
	}
	if len(got.Features) != 1 || got.Features[0].Name != "hello.notes" {
		t.Fatalf("web features: %+v", got.Features)
	}
	if a := got.Actions[0]; a.Module != "wittyhello" || a.On != "item" || a.Run.Op != "wittyhello.note.add" {
		t.Fatalf("action %+v", a)
	}
	got = Extensions{}
	w = ts.do(t, "GET", "/api/extensions", palTok, nil)
	_ = json.Unmarshal(w.Body.Bytes(), &got)
	if len(got.Menus) != 1 || got.Menus[0].ID != "wittyhello-mine" {
		t.Fatalf("someone who isn't an administrator sees the admin menu: %+v", got.Menus)
	}
	if w := ts.do(t, "GET", "/api/extensions", "", nil); w.Code != 401 {
		t.Fatalf("signed out: %d", w.Code)
	}

	// A module kept from a profile by its feature adds nothing for that profile.
	in.Feature = "games"
	_, kidTok := ts.user(t, "kid", "adult", false, `{"maxAge":-1,"allowUnrated":true,"off":["games"]}`)
	got = Extensions{}
	_ = json.Unmarshal(ts.do(t, "GET", "/api/extensions", kidTok, nil).Body.Bytes(), &got)
	if len(got.Menus)+len(got.Actions)+len(got.PlayerControls)+len(got.Features) != 0 {
		t.Fatalf("a profile kept from the module's feature sees: %+v", got)
	}
}

func TestOpRoute(t *testing.T) {
	in := helloIntegration()
	if m, p, ok := opRoute(in, "wittyhello.note.add", 42); !ok || m != "POST" || p != "/items/42/notes" {
		t.Fatalf("%s %s %v", m, p, ok)
	}
	if _, _, ok := opRoute(in, "wittyhello.note.add", 0); ok {
		t.Fatal("an item route ran without an item")
	}
	if m, p, ok := opRoute(in, "wittyhello.tidy", 0); !ok || m != "POST" || p != "/notes/tidy" {
		t.Fatalf("%s %s %v", m, p, ok)
	}
	if _, _, ok := opRoute(in, "wittyhello.nope", 1); ok {
		t.Fatal("an op the module doesn't have")
	}
	if run, control, admin := findRun(in, "wittyhello-bookmark"); run.Op != "wittyhello.bookmark" || !control || admin {
		t.Fatalf("%+v %v %v", run, control, admin)
	}
}

// Running an action goes through the module's own route, with all of its checks.
func TestExtensionRunGoesThroughTheModulesRoute(t *testing.T) {
	ts := newTestServer(t)
	in := helloIntegration()
	got := withModule(t, ts, in)
	ts.extModsForTest = fakeExt{in: []modmgr.InUse{{ID: "wittyhello", Name: "WittyHello", Integration: in}}}
	_, adminTok := ts.user(t, "boss", "adult", true, "")
	_, palTok := ts.user(t, "pal", "adult", false, "")
	films := ts.library(t, "movies", t.TempDir())
	film := ts.item(t, &library.Item{LibraryID: films, Kind: "video", Path: "/f/a.mkv", Title: "A film"})

	if w := ts.do(t, "POST", "/api/extensions/run", palTok, map[string]any{"module": "wittyhello", "id": "wittyhello-bookmark", "item": film.ID, "at": 61.5}); w.Code != 200 {
		t.Fatalf("a player control: %d %s", w.Code, w.Body)
	}
	if len(*got) != 1 || (*got)[0].Path != "/http/items/"+strconv.FormatInt(film.ID, 10)+"/bookmarks" || (*got)[0].Header.Get("X-Witty-Item") == "" {
		t.Fatalf("the module heard: %+v", *got)
	}
	// An item the person can't see is refused by the route's own check, before the module hears.
	if w := ts.do(t, "POST", "/api/extensions/run", palTok, map[string]any{"module": "wittyhello", "id": "wittyhello-note", "item": 999999}); w.Code < 400 {
		t.Fatalf("an item that isn't there: %d", w.Code)
	}
	// An administrator's menu entry, run by someone else.
	if w := ts.do(t, "POST", "/api/extensions/run", palTok, map[string]any{"module": "wittyhello", "id": "wittyhello-tidy"}); w.Code != 404 {
		t.Fatalf("an admin entry run by someone else: %d", w.Code)
	}
	if w := ts.do(t, "POST", "/api/extensions/run", adminTok, map[string]any{"module": "wittyhello", "id": "wittyhello-tidy"}); w.Code != 200 {
		t.Fatalf("an admin entry: %d %s", w.Code, w.Body)
	}
	// A page isn't run by the server: the app opens it.
	if w := ts.do(t, "POST", "/api/extensions/run", palTok, map[string]any{"module": "wittyhello", "id": "wittyhello-mine"}); w.Code != 404 {
		t.Fatalf("a page entry: %d", w.Code)
	}
	if len(*got) != 2 {
		t.Fatalf("the module heard %d requests, want 2", len(*got))
	}
}

func TestHostFeatureCalls(t *testing.T) {
	ts := newTestServer(t)
	user := helloIntegration()
	user.Module, user.Provides = "wittyplay", nil
	user.Uses = []wittymodule.FeatureUse{{Name: "hello.notes", Range: ">=1.0.0 <2.0.0"}, {Name: "tv.guide", Range: ">=1.0.0", Optional: true}}
	// fakeHostModules says the secret "tok" is wittyplay's, so wittyplay is the module using it here.
	ts.extModsForTest = fakeExt{
		in:    []modmgr.InUse{{ID: "wittyhello", Integration: helloIntegration()}, {ID: "wittyplay", Integration: user}},
		feats: []modmgr.FeatureInUse{{Name: "hello.notes", Version: "1.0.0", Module: "wittyhello", Calls: []string{"count"}}},
	}
	var calls []wittymodule.FeatureCall
	ts.moduleCallForTest = func(_ context.Context, module, call string, args, out any) error {
		if module != "wittyhello" || call != wittymodule.CallFeature {
			return errors.New("called the wrong module")
		}
		calls = append(calls, args.(wittymodule.FeatureCall))
		*out.(*json.RawMessage) = json.RawMessage(`{"7":2}`)
		return nil
	}
	ts.hostModsForTest = fakeHostModules{in: user}
	api := httptest.NewServer(ts.HostAPI())
	defer api.Close()
	ctx := context.Background()
	pal, _ := ts.user(t, "pal", "adult", false, "")
	c := host.NewAt(api.URL, "tok", nil)

	f, err := c.Feature(ctx, "hello.notes")
	if err != nil || f.Module != "wittyhello" || f.Version != "1.0.0" {
		t.Fatalf("asking for a feature: %+v %v", f, err)
	}
	if _, err := c.Feature(ctx, "tv.guide"); !errors.Is(err, host.ErrNoFeature) {
		t.Fatalf("an optional feature nobody offers: %v", err)
	}
	var out map[string]int
	if err := c.CallFeature(ctx, host.On{User: pal.ID}, "hello.notes", "count", map[string]any{"items": []int{7}}, &out); err != nil || out["7"] != 2 {
		t.Fatalf("a call: %v %v", out, err)
	}
	if len(calls) != 1 || calls[0].From != "wittyplay" || calls[0].User != pal.ID || calls[0].Call != "count" || !strings.Contains(string(calls[0].Body), "items") {
		t.Fatalf("the provider was told: %+v", calls)
	}
	if err := c.CallFeature(ctx, host.On{}, "hello.notes", "wipe", nil, nil); !host.IsNotFound(err) {
		t.Fatalf("a call the feature doesn't list: %v", err)
	}
	if err := c.CallFeature(ctx, host.On{}, "secret.thing", "x", nil, nil); !host.IsForbidden(err) {
		t.Fatalf("a feature the module doesn't say it uses: %v", err)
	}
	if err := c.CallFeature(ctx, host.On{}, "tv.guide", "now", nil, nil); !errors.Is(err, host.ErrNoFeature) {
		t.Fatalf("a feature nobody offers: %v", err)
	}
}

func TestJobsRunOnTheirSchedule(t *testing.T) {
	ts := newTestServer(t)
	in := helloIntegration()
	ts.extModsForTest = fakeExt{in: []modmgr.InUse{{ID: "wittyhello", Name: "WittyHello", Integration: in}}}
	var mu sync.Mutex
	var runs []wittymodule.JobArgs
	done := make(chan struct{}, 8)
	ts.moduleCallForTest = func(_ context.Context, module, call string, args, _ any) error {
		mu.Lock()
		runs = append(runs, args.(wittymodule.JobArgs))
		mu.Unlock()
		done <- struct{}{}
		return nil
	}
	wait := func() {
		select {
		case <-done:
		case <-time.After(5 * time.Second):
			t.Fatal("the job didn't run")
		}
		// It has finished once the runner says it isn't running.
		for i := 0; i < 100; i++ {
			ts.jobs.mu.Lock()
			r := ts.jobs.running[jobKey("wittyhello", "wittyhello-tidy")]
			ts.jobs.mu.Unlock()
			if !r {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
	}
	now := time.Now()
	ts.jobsDue(context.Background(), now) // at start
	wait()
	ts.jobsDue(context.Background(), now.Add(30*time.Minute)) // not due yet
	ts.jobsDue(context.Background(), now.Add(61*time.Minute)) // due
	wait()
	_, adminTok := ts.user(t, "boss", "adult", true, "")
	_, palTok := ts.user(t, "pal", "adult", false, "")
	if w := ts.do(t, "POST", "/api/extensions/jobs/wittyhello/wittyhello-tidy", palTok, nil); w.Code != 403 {
		t.Fatalf("someone else runs a job: %d", w.Code)
	}
	if w := ts.do(t, "POST", "/api/extensions/jobs/wittyhello/wittyhello-tidy", adminTok, nil); w.Code != 202 {
		t.Fatalf("an administrator runs it: %d %s", w.Code, w.Body)
	}
	wait()
	mu.Lock()
	defer mu.Unlock()
	if len(runs) != 3 || runs[0].Why != "start" || runs[1].Why != "schedule" || runs[2].Why != "admin" || runs[0].ID != "wittyhello-tidy" {
		t.Fatalf("runs: %+v", runs)
	}
}
