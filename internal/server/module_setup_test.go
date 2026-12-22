// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"net/http/httptest"
	"testing"

	"github.com/wittywilla/wittymodule"
	"github.com/wittywilla/wittymodule/host"
)

// A module says its setup step was done or skipped, on an administrator's behalf; a new version of
// the step isn't done yet.
func TestModuleSetupSteps(t *testing.T) {
	ts := newTestServer(t)
	step := wittymodule.SetupStep{ID: "games", Title: "Games", Page: "wittyplay-setup", Later: &wittymodule.SetupLater{Where: "Settings, Games", To: "/settings/gaming"}}
	integ := &wittymodule.Integration{Module: "wittyplay", Web: &wittymodule.WebPart{Setup: []wittymodule.SetupStep{step, {ID: "webonly"}}}}
	ts.hostModsForTest = fakeHostModules{in: integ}
	api := httptest.NewServer(ts.HostAPI())
	defer api.Close()
	ctx := context.Background()
	c := host.NewAt(api.URL, "tok", nil)
	admin, _ := ts.user(t, "setup-admin", "adult", true, "")
	pal, _ := ts.user(t, "setup-pal", "adult", false, "")
	if err := c.Do(ctx, host.On{User: pal.ID}, "POST", "/setup/games", map[string]bool{}, nil); !host.IsForbidden(err) {
		t.Errorf("someone who isn't an administrator: %v", err)
	}
	if err := c.Do(ctx, host.On{User: admin.ID}, "POST", "/setup/nope", map[string]bool{}, nil); !host.IsNotFound(err) {
		t.Errorf("a step it doesn't have: %v", err)
	}
	if err := c.Do(ctx, host.On{User: admin.ID}, "POST", "/setup/games", map[string]bool{"skip": true}, nil); err != nil {
		t.Fatal(err)
	}
	if done := ts.moduleStepsDone(ctx); len(done) != 1 || done[0] != "wittyplay.games@1" {
		t.Errorf("after skipping: %v", done)
	}
	integ.Web.Setup[0].Version = 2
	var again struct{ Done []string }
	if err := c.Do(ctx, host.On{}, "GET", "/setup", nil, &again); err != nil || len(again.Done) != 0 {
		t.Errorf("a new version of the step: %+v %v", again, err)
	}
	if err := c.Do(ctx, host.On{User: admin.ID}, "POST", "/setup/games", nil, nil); err != nil {
		t.Fatal(err)
	}
	if done := ts.moduleStepsDone(ctx); len(done) != 1 || done[0] != "wittyplay.games@2" {
		t.Errorf("done: %v", done)
	}
	var state struct{ Done []string }
	if err := c.Do(ctx, host.On{}, "GET", "/setup", nil, &state); err != nil || len(state.Done) != 1 || state.Done[0] != "games" {
		t.Errorf("state: %+v %v", state, err)
	}
}

// First-run setup draws a module's step with the module's own page, which may never tell the
// server it was done. The wizard says so itself when someone moves on: done from the step's own
// Next, put off from Skip for now.
func TestModuleStepDoneFromSetup(t *testing.T) {
	ts := newTestServer(t)
	integ := &wittymodule.Integration{Module: "wittytuner", Web: &wittymodule.WebPart{Setup: []wittymodule.SetupStep{{ID: "tv", Title: "Live TV", Page: "wittytuner-setup", Version: 1}}}}
	ts.hostModsForTest = fakeHostModules{in: integ}
	ctx := context.Background()
	_, admin := ts.user(t, "step-admin", "adult", true, "")
	_, pal := ts.user(t, "step-pal", "adult", false, "")

	if rr := ts.do(t, "POST", "/api/setup/module-steps/skip", pal, map[string]any{"module": "wittytuner", "step": "tv", "done": true}); rr.Code != 403 {
		t.Errorf("someone who isn't an administrator: %d", rr.Code)
	}
	if rr := ts.do(t, "POST", "/api/setup/module-steps/skip", admin, map[string]any{"module": "wittytuner", "step": "nope", "done": true}); rr.Code != 404 {
		t.Errorf("a step it doesn't have: %d", rr.Code)
	}
	if rr := ts.do(t, "POST", "/api/setup/module-steps/skip", admin, map[string]any{"module": "wittytuner", "step": "tv", "done": true}); rr.Code != 204 {
		t.Fatalf("done: %d %s", rr.Code, rr.Body)
	}
	if done := ts.moduleStepsDone(ctx); len(done) != 1 || done[0] != "wittytuner.tv@1" {
		t.Errorf("done: %v", done)
	}
	// Twice, as the wizard and the module's own page may both say so, is still one.
	if rr := ts.do(t, "POST", "/api/setup/module-steps/skip", admin, map[string]any{"module": "wittytuner", "step": "tv"}); rr.Code != 204 {
		t.Fatalf("again: %d", rr.Code)
	}
	if done := ts.moduleStepsDone(ctx); len(done) != 1 {
		t.Errorf("recorded twice: %v", done)
	}
}
