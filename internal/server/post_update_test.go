// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"encoding/json"
	"log/slog"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"sync"
	"testing"

	"github.com/wittywilla/wittymodule"

	modmgr "github.com/wittywilla/wittymediaserver/internal/modules"
)

// fakeFit stands in for the module loader: the modules that need a choice, and what is installed.
type fakeFit struct {
	mu        sync.Mutex
	choices   []ModuleChoice
	installed map[string]string
}

func (f *fakeFit) NeedingChoice() []ModuleChoice {
	f.mu.Lock()
	defer f.mu.Unlock()
	return append([]ModuleChoice{}, f.choices...)
}

func (f *fakeFit) InstalledVersion(id string) (string, bool) {
	f.mu.Lock()
	defer f.mu.Unlock()
	v, ok := f.installed[id]
	return v, ok
}

// resolve: the module was updated to ver, or removed when ver is "".
func (f *fakeFit) resolve(id, ver string) {
	f.mu.Lock()
	defer f.mu.Unlock()
	out := f.choices[:0]
	for _, c := range f.choices {
		if c.ID != id {
			out = append(out, c)
		}
	}
	f.choices = out
	if ver == "" {
		delete(f.installed, id)
	} else {
		f.installed[id] = ver
	}
}

// updatedServer is a server that ran 0.8.5 last and now starts as 0.9.0, with an administrator
// and someone who isn't one, and three modules that need a choice.
func updatedServer(t *testing.T) (ts *testServer, fit *fakeFit, adminTok, userTok string) {
	t.Helper()
	ts = newTestServer(t)
	ts.Version = "0.9.0-alpha"
	fit = &fakeFit{
		choices: []ModuleChoice{
			{ID: "wittyplay", Name: "WittyPlay", Version: "0.8.2", Situation: ChoiceNeedsUpdate, Offer: "0.9.0"},
			{ID: "wittykaraoke", Name: "WittyKaraoke", Version: "0.8.0", Situation: ChoiceNotReady},
			{ID: "wittyphotos", Name: "WittyPhotos", Version: "0.8.1", Situation: ChoiceWithdrawn, Offer: "0.9.1"},
		},
		installed: map[string]string{"wittyplay": "0.8.2", "wittykaraoke": "0.8.0", "wittyphotos": "0.8.1", "wittyvideo": "0.9.0"},
	}
	ts.moduleFitForTest = fit
	_, adminTok = ts.user(t, "Willow", "adult", true, "")
	_, userTok = ts.user(t, "Sam", "adult", false, "")
	if err := ts.DB.SetSetting(context.Background(), settingLastRunVersion, "0.8.5-alpha"); err != nil {
		t.Fatal(err)
	}
	return ts, fit, adminTok, userTok
}

func capabilitiesState(t *testing.T, ts *testServer) (state string, required bool) {
	t.Helper()
	var c struct {
		SetupState    string `json:"setupState"`
		SetupRequired bool   `json:"setupRequired"`
	}
	w := ts.do(t, "GET", "/api/capabilities", "", nil)
	if err := json.Unmarshal(w.Body.Bytes(), &c); err != nil {
		t.Fatalf("capabilities: %d %s", w.Code, w.Body)
	}
	return c.SetupState, c.SetupRequired
}

func TestPostUpdateRunsOnAMinorUpdateOnly(t *testing.T) {
	cases := []struct {
		name, last, now string
		accounts        bool
		want            string
		recorded        string // lastRunVersion afterwards
	}{
		{"0.8 to 0.9", "0.8.5-alpha", "0.9.0-alpha", true, SetupStatePostUpdate, "0.8.5-alpha"},
		{"0.9 to 0.10", "0.9.3-alpha", "0.10.0-alpha", true, SetupStatePostUpdate, "0.9.3-alpha"},
		{"a patch", "0.9.0-alpha", "0.9.1-alpha", true, SetupStateDone, "0.9.1-alpha"},
		{"a step back", "0.10.0", "0.9.4", true, SetupStateDone, "0.9.4"},
		{"never recorded, now 0.9", "", "0.9.0-alpha", true, SetupStatePostUpdate, ""},
		{"never recorded, still 0.8", "", "0.8.5-alpha", true, SetupStateDone, "0.8.5-alpha"},
		{"a build with no version", "0.8.5-alpha", "dev", true, SetupStateDone, "0.8.5-alpha"},
		{"a fresh install", "", "0.9.0-alpha", false, SetupStateFirstRun, ""},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			ts := newTestServer(t)
			ts.Version = c.now
			ctx := context.Background()
			if c.accounts {
				ts.user(t, "Willow", "adult", true, "")
			}
			if c.last != "" {
				_ = ts.DB.SetSetting(ctx, settingLastRunVersion, c.last)
			}
			state, required := capabilitiesState(t, ts)
			if state != c.want || required != (c.want != SetupStateDone) {
				t.Errorf("setupState %q setupRequired %v, want %q", state, required, c.want)
			}
			if got := ts.DB.GetSetting(ctx, settingLastRunVersion, ""); got != c.recorded {
				t.Errorf("lastRunVersion %q, want %q", got, c.recorded)
			}
		})
	}
}

func TestPostUpdateGate(t *testing.T) {
	ts, _, adminTok, userTok := updatedServer(t)
	// Everyone but an administrator gets the plain 503 on every app route.
	for _, tok := range []string{userTok, ""} {
		for _, path := range []string{"/api/libraries", "/api/v1/libraries", "/api/sdui/pages/home", "/api/settings", "/api/modules", "/api/modulestore"} {
			w := ts.do(t, "GET", path, tok, nil)
			var b map[string]string
			_ = json.Unmarshal(w.Body.Bytes(), &b)
			if w.Code != 503 || b["code"] != "post_update_required" || b["error"] != "post_update_required" ||
				!strings.HasSuffix(b["finishAt"], "/setup/update") || b["server"] == "" ||
				!strings.Contains(b["message"], "An admin needs to finish setting it up") {
				t.Errorf("%s signed in=%v: %d %s", path, tok != "", w.Code, w.Body)
			}
		}
	}
	// Setup's own routes answer, as in first run, but only to an administrator.
	for _, tok := range []string{userTok, ""} {
		if w := ts.do(t, "GET", "/api/setup/post-update", tok, nil); w.Code != 403 && w.Code != 401 {
			t.Errorf("setup's view, signed in=%v: %d", tok != "", w.Code)
		}
	}
	// What anyone needs to sign in and to know where the server stands still answers.
	for _, path := range []string{"/api/status", "/api/capabilities", "/api/health", "/api/me", "/"} {
		if w := ts.do(t, "GET", path, userTok, nil); w.Code == 503 {
			t.Errorf("%s answers 503 to someone waiting", path)
		}
	}
	if w := ts.do(t, "POST", "/api/login", "", map[string]string{"username": "Sam", "password": "correct-horse-1"}); w.Code == 503 {
		t.Errorf("signing in: %d %s", w.Code, w.Body)
	}
	if state, _ := capabilitiesState(t, ts); state != SetupStatePostUpdate {
		t.Errorf("setupState %q", state)
	}
	// An administrator's app gets what setup needs: setup's routes, the modules and the store.
	for _, path := range []string{"/api/setup/post-update", "/api/modules", "/api/modulestore", "/api/me/whatsnew", "/api/me/notifications"} {
		if w := ts.do(t, "GET", path, adminTok, nil); w.Code == 503 {
			t.Errorf("an admin's %s: %d %s", path, w.Code, w.Body)
		}
	}
	if w := ts.do(t, "GET", "/api/libraries", adminTok, nil); w.Code != 503 {
		t.Errorf("an admin's app reached the library before setup was finished: %d", w.Code)
	}
	// An administrator's browser passes everywhere, as in first run.
	for _, path := range []string{"/api/libraries", "/api/settings", "/api/setup/post-update"} {
		if w := ts.do(t, "GET", path, adminTok, nil, "Cookie", "wms_token="+adminTok); w.Code == 503 {
			t.Errorf("an admin's browser, %s: %d", path, w.Code)
		}
	}
	if w := ts.do(t, "GET", "/api/libraries", userTok, nil, "Cookie", "wms_token="+userTok); w.Code != 503 {
		t.Errorf("someone else's browser: %d", w.Code)
	}
}

func TestPostUpdateFinishNeedsEveryModule(t *testing.T) {
	ts, fit, adminTok, userTok := updatedServer(t)
	ctx := context.Background()
	var v PostUpdateView
	_ = json.Unmarshal(ts.do(t, "GET", "/api/setup/post-update", adminTok, nil).Body.Bytes(), &v)
	if !v.Pending || v.From != "0.8.5-alpha" || v.Version != "0.9.0-alpha" || v.Left != 3 || len(v.Modules) != 3 || len(v.WhatsNew) == 0 {
		t.Fatalf("view: %+v", v)
	}
	fit.resolve("wittyplay", "0.9.0")
	w := ts.do(t, "POST", "/api/setup/post-update/finish", adminTok, nil)
	if w.Code != 409 || !strings.Contains(w.Body.String(), "2 modules still need a choice") {
		t.Fatalf("finish with two left: %d %s", w.Code, w.Body)
	}
	if w := ts.do(t, "GET", "/api/libraries", userTok, nil); w.Code != 503 {
		t.Fatalf("a refused finish let people in: %d", w.Code)
	}
	// A restart before it's finished keeps it waiting.
	ts.postUpdate.Store(postUpdateUnknown)
	if state, _ := capabilitiesState(t, ts); state != SetupStatePostUpdate {
		t.Fatalf("after a restart: %q", state)
	}
	if w := ts.do(t, "POST", "/api/setup/post-update/finish", userTok, nil); w.Code != 403 {
		t.Errorf("someone else finishing: %d", w.Code)
	}
	fit.resolve("wittykaraoke", "")
	fit.resolve("wittyphotos", "0.9.1")
	if w := ts.do(t, "POST", "/api/setup/post-update/finish", adminTok, nil); w.Code != 200 {
		t.Fatalf("finish: %d %s", w.Code, w.Body)
	}
	if state, required := capabilitiesState(t, ts); state != SetupStateDone || required {
		t.Errorf("after finishing: %q %v", state, required)
	}
	if w := ts.do(t, "GET", "/api/libraries", userTok, nil); w.Code != 200 {
		t.Errorf("after finishing, the library: %d %s", w.Code, w.Body)
	}
	if got := ts.DB.GetSetting(ctx, settingLastRunVersion, ""); got != "0.9.0-alpha" {
		t.Errorf("lastRunVersion %q", got)
	}
	var detail string
	if err := ts.DB.QueryRowContext(ctx, `SELECT detail FROM game_core_audit WHERE action = 'post-update setup finished'`).Scan(&detail); err != nil {
		t.Fatal(err)
	}
	if detail != "Post-update setup finished by Willow: updated 2 modules, removed 1" {
		t.Errorf("audit: %q", detail)
	}
	notes := ts.do(t, "GET", "/api/me/notifications", adminTok, nil).Body.String()
	if !strings.Contains(notes, "is ready on 0.9.0-alpha") {
		t.Errorf("no notification for the admin: %s", notes)
	}
	// Restarting on the same version doesn't bring it back.
	ts.postUpdate.Store(postUpdateUnknown)
	if state, _ := capabilitiesState(t, ts); state != SetupStateDone {
		t.Errorf("after a restart on the same version: %q", state)
	}
}

func TestPostUpdateOfflineFinishesByRemoving(t *testing.T) {
	ts, fit, adminTok, _ := updatedServer(t)
	fit.choices = []ModuleChoice{{ID: "wittyplay", Name: "WittyPlay", Version: "0.8.2", Situation: ChoiceOffline}}
	if w := ts.do(t, "POST", "/api/setup/post-update/finish", adminTok, nil); w.Code != 409 {
		t.Fatalf("finish with one left: %d", w.Code)
	}
	fit.resolve("wittyplay", "")
	if w := ts.do(t, "POST", "/api/setup/post-update/finish", adminTok, nil); w.Code != 200 {
		t.Fatalf("finish after removing: %d %s", w.Code, w.Body)
	}
}

func TestWhatsNewToggleIsPerAdmin(t *testing.T) {
	ts, _, adminTok, _ := updatedServer(t)
	_, otherTok := ts.user(t, "Robin", "adult", true, "")
	if w := ts.do(t, "PUT", "/api/me/whatsnew", adminTok, map[string]bool{"hidden": true}); w.Code != 200 {
		t.Fatalf("turning it off: %d %s", w.Code, w.Body)
	}
	view := func(tok string) PostUpdateView {
		var v PostUpdateView
		_ = json.Unmarshal(ts.do(t, "GET", "/api/setup/post-update", tok, nil).Body.Bytes(), &v)
		return v
	}
	if v := view(adminTok); !v.WhatsNewHidden || len(v.WhatsNew) != 0 || len(v.Modules) != 3 {
		t.Errorf("for the admin who turned it off (the modules still listed): %+v", v)
	}
	if v := view(otherTok); v.WhatsNewHidden || len(v.WhatsNew) == 0 {
		t.Errorf("for another admin: %+v", v)
	}
	if b := ts.do(t, "GET", "/api/me/whatsnew", adminTok, nil).Body.String(); !strings.Contains(b, `"hidden":true`) {
		t.Errorf("the setting read back: %s", b)
	}
}

// The module manager's report read into choices. Since module API 6, a module made for an older server is turned off
// and says so in NeedsUpdate: "needs-update" with the version to update to, or "not-ready" when there is none, or the
// one there is can't be used (docs/POST-UPDATE-SETUP.md).
func TestChoicesFromTheModuleReport(t *testing.T) {
	older := func(id, ver string) modmgr.Status {
		return modmgr.Status{ID: id, Name: id, Version: ver, Installed: true,
			NeedsUpdate: &modmgr.NeedsUpdate{Kind: modmgr.FitNotReady, Version: ver, Message: id + " was made for 0.8"}}
	}
	withUpdate := older("play", "0.8.2")
	withUpdate.NeedsUpdate.Kind, withUpdate.NeedsUpdate.Update = modmgr.FitNeedsUpdate, "0.9.0"
	// A blocked update is not offered: NeedsUpdate says not-ready.
	blockedUpdate := older("couch", "0.8.0")
	blockedUpdate.Latest = &modmgr.Offer{Version: "0.9.0", Blocked: "it failed to start"}
	withdrawn := modmgr.Status{ID: "photos", Name: "photos", Version: "0.9.0", Installed: true, Withdrawn: &wittymodule.Withdrawn{Version: "0.9.0", Severity: "security", Reason: "a hole"}, Latest: &modmgr.Offer{Version: "0.9.1"}}
	fine := modmgr.Status{ID: "video", Name: "video", Version: "0.9.0", Installed: true}
	builtin := modmgr.Status{ID: "audio", Name: "audio", Installed: false}
	rep := modmgr.Report{Modules: []modmgr.Status{withUpdate, older("ink", "0.4.1"), blockedUpdate, withdrawn, fine, builtin}}
	got := map[string]ModuleChoice{}
	for _, c := range choicesFromReport(rep) {
		got[c.ID] = c
	}
	want := map[string][2]string{"play": {ChoiceNeedsUpdate, "0.9.0"}, "ink": {ChoiceNotReady, ""}, "couch": {ChoiceNotReady, ""}, "photos": {ChoiceWithdrawn, "0.9.1"}}
	if len(got) != len(want) {
		t.Errorf("choices: %+v", got)
	}
	for id, w := range want {
		if c := got[id]; c.Situation != w[0] || c.Offer != w[1] {
			t.Errorf("%s: %+v, want %v", id, c, w)
		}
	}
	rep.CheckError = "no internet"
	for _, c := range choicesFromReport(rep) {
		if c.ID == "ink" && c.Situation != ChoiceOffline {
			t.Errorf("offline, a module with no update: %+v", c)
		}
	}
}

// Remove on the Modules step never leaves an admin stuck behind a library: the module goes, keeping its data, and the
// library that needs it stays, waiting for it (before, the step said "Remove that library first", and an admin in
// post-update setup can't reach Libraries). A module the step doesn't list isn't removed this way.
func TestPostUpdateRemoveKeepsTheLibrary(t *testing.T) {
	ts, fit, admin, user := updatedServer(t)
	// Two modules that each play the one kind of library, as WittyDVD and WittyBluray do.
	man := func(id, name string) []byte {
		return []byte(`{"id":"` + id + `","name":"` + name + `","version":"0.1.0","repo":"wittywilla/WittyMediaServer","delivery":"builtin","api":5,"minServer":"0.1.0","maxServer":"0.x","libraries":["discs"]}`)
	}
	m := modmgr.New(modmgr.Config{Dir: filepath.Join(t.TempDir(), "modules"), Server: "0.4.0", Builtins: [][]byte{man("wittydvd", "WittyDVD"), man("wittybluray", "WittyBluray")}, Log: slog.New(slog.DiscardHandler)})
	t.Cleanup(m.Close)
	ts.Modules = m
	ctx := context.Background()
	if _, err := ts.Store.CreateLibrary(ctx, "Discs", "discs", []string{t.TempDir()}); err != nil {
		t.Fatal(err)
	}
	// WittyBluray can play the library, so WittyDVD goes by the usual route; then WittyBluray is all it has left.
	if w := ts.do(t, "POST", "/api/modules/wittydvd/remove", admin, nil); w.Code != 200 {
		t.Fatalf("wittydvd: %d %s", w.Code, w.Body)
	}
	if w := ts.do(t, "POST", "/api/modules/wittybluray/remove", admin, nil); w.Code != 409 || !strings.Contains(w.Body.String(), "Discs") {
		t.Fatalf("the usual route should still refuse: %d %s", w.Code, w.Body)
	}
	fit.mu.Lock()
	fit.choices = append(fit.choices, ModuleChoice{ID: "wittybluray", Name: "WittyBluray", Version: "0.8.0", Situation: ChoiceNotReady})
	fit.mu.Unlock()

	if w := ts.do(t, "POST", "/api/setup/post-update/modules/wittybluray/remove", user, nil); w.Code != 403 && w.Code != 401 {
		t.Errorf("not an admin: %d", w.Code)
	}
	if w := ts.do(t, "POST", "/api/setup/post-update/modules/wittyvideo/remove", admin, nil); w.Code != 409 {
		t.Errorf("a module the step doesn't list: %d %s", w.Code, w.Body)
	}
	w := ts.do(t, "POST", "/api/setup/post-update/modules/wittybluray/remove", admin, nil)
	var got struct {
		Kept []string `json:"kept"`
	}
	_ = json.Unmarshal(w.Body.Bytes(), &got)
	if w.Code != 200 || len(got.Kept) != 1 || got.Kept[0] != "Discs" {
		t.Fatalf("remove on the step: %d %s", w.Code, w.Body)
	}
	if m.Installed("wittybluray") {
		t.Error("still installed")
	}
	if ls, _ := ts.Store.Libraries(ctx); len(ls) != 1 || ls[0].Name != "Discs" {
		t.Errorf("the library should be kept: %+v", ls)
	}
}

// "Keep it off for now": a module with no version for this server yet no longer holds setup up, stays turned off,
// and needs a choice again (the banner) once a version for this server is out. One with an update or a withdrawn one
// can't be kept off.
func TestPostUpdateKeepItOffForNow(t *testing.T) {
	ts, fit, adminTok, userTok := updatedServer(t)
	keep := func(id, tok string) *httptest.ResponseRecorder {
		return ts.do(t, "POST", "/api/setup/post-update/modules/"+id+"/keep-off", tok, nil)
	}
	if w := keep("wittykaraoke", userTok); w.Code != 403 && w.Code != 401 {
		t.Fatalf("someone else keeping it off: %d", w.Code)
	}
	if w := keep("wittyplay", adminTok); w.Code != 409 || !strings.Contains(w.Body.String(), "update it or remove it") {
		t.Fatalf("one with an update: %d %s", w.Code, w.Body)
	}
	if w := keep("wittyphotos", adminTok); w.Code != 409 {
		t.Fatalf("a withdrawn one: %d %s", w.Code, w.Body)
	}
	if w := keep("wittyvideo", adminTok); w.Code != 409 {
		t.Fatalf("one that needs no choice: %d %s", w.Code, w.Body)
	}
	w := keep("wittykaraoke", adminTok)
	var v PostUpdateView
	_ = json.Unmarshal(w.Body.Bytes(), &v)
	if w.Code != 200 || v.Left != 2 || len(v.Modules) != 3 {
		t.Fatalf("kept off: %d %+v", w.Code, v)
	}
	for _, c := range v.Modules {
		if c.KeptOff != (c.ID == "wittykaraoke") {
			t.Fatalf("kept off: %+v", c)
		}
	}
	fit.resolve("wittyplay", "0.9.0")
	fit.resolve("wittyphotos", "0.9.1")
	if w := ts.do(t, "POST", "/api/setup/post-update/finish", adminTok, nil); w.Code != 200 {
		t.Fatalf("finish with one kept off: %d %s", w.Code, w.Body)
	}
	if w := ts.do(t, "GET", "/api/libraries", userTok, nil); w.Code != 200 {
		t.Fatalf("after finishing, everyone else: %d", w.Code)
	}
	// After setup it holds nothing up: the banner has nothing to say.
	_ = json.Unmarshal(ts.do(t, "GET", "/api/setup/post-update", adminTok, nil).Body.Bytes(), &v)
	if v.Pending || v.Left != 0 || len(v.Modules) != 1 || !v.Modules[0].KeptOff {
		t.Fatalf("after setup: %+v", v)
	}
	// A version for this server is out: it needs a choice again, and Update is offered.
	fit.mu.Lock()
	fit.choices[0].Situation, fit.choices[0].Offer = ChoiceNeedsUpdate, "0.9.0"
	fit.mu.Unlock()
	v = PostUpdateView{}
	_ = json.Unmarshal(ts.do(t, "GET", "/api/setup/post-update", adminTok, nil).Body.Bytes(), &v)
	if v.Left != 1 || v.Modules[0].KeptOff || v.Modules[0].Offer != "0.9.0" {
		t.Fatalf("once a version is out: %+v", v)
	}
}
