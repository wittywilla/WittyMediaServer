// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"encoding/json"
	"strings"
	"testing"

	"github.com/wittywilla/wittymediaserver/pkg/sdui"
	builtin "github.com/wittywilla/wittymediaserver/themes"
)

// Until first run is over every route an app uses answers 503 setup_required with the
// address to finish at; only the status route, the setup's own and the web app answer.
func TestFirstRunGatesEveryAppRoute(t *testing.T) {
	ts := newTestServer(t)
	if err := ts.Themes.Install(builtin.Builtin); err != nil {
		t.Fatal(err)
	}
	for _, path := range []string{"/api/sdui/pages/home", "/api/sdui/navigation", "/api/theme", "/api/libraries"} {
		w := ts.do(t, "GET", path, "", nil)
		if w.Code != 503 || !strings.Contains(w.Body.String(), `"setup_required"`) || !strings.Contains(w.Body.String(), "/setup") {
			t.Errorf("%s before setup: %d %s", path, w.Code, w.Body)
		}
	}
	for _, path := range []string{"/api/status", "/api/health", "/api/capabilities", "/api/setup/state", "/api/themes", "/api/sdui/experiences", "/"} {
		if w := ts.do(t, "GET", path, "", nil); w.Code == 503 {
			t.Errorf("%s answers 503 during setup", path)
		}
	}
	var st SetupState
	_ = json.Unmarshal(ts.do(t, "GET", "/api/setup/state", "", nil).Body.Bytes(), &st)
	if st.Complete || len(st.Steps) != 6 || st.Steps[0] != "welcome" || st.Steps[2] != "modules" || st.Steps[5] != "ready" || !strings.HasSuffix(st.URL, "/setup") {
		t.Fatalf("state: %+v", st)
	}
	// The account is the second step. Its administrator's browser carries on; an app's token doesn't.
	if w := ts.do(t, "POST", "/api/setup", "", map[string]string{"name": "Willow", "password": "correct-horse-1"}); w.Code != 200 && w.Code != 201 {
		t.Fatalf("setup: %d %s", w.Code, w.Body)
	}
	_, tok := ts.user(t, "Sam", "adult", true, "")
	if w := ts.do(t, "GET", "/api/sdui/pages/home", tok, nil); w.Code != 503 {
		t.Errorf("an app's token during setup: %d", w.Code)
	}
	// The setup wizard's own browser holds the same token as its cookie and signs every call with it
	// as well: that is one browser session and passes. An app's token with no cookie, or beside
	// another token's cookie, doesn't.
	cookie := "wms_token=" + tok
	for _, path := range []string{"/api/libraries", "/api/me/ui", "/api/settings"} {
		if w := ts.do(t, "GET", path, tok, nil, "Cookie", cookie); w.Code == 503 {
			t.Errorf("the setup browser's %s (cookie and the same bearer): %d %s", path, w.Code, w.Body)
		}
		if w := ts.do(t, "GET", path, "", nil, "Cookie", cookie); w.Code == 503 {
			t.Errorf("the setup browser's %s (cookie only): %d", path, w.Code)
		}
	}
	if w := ts.do(t, "GET", "/api/libraries", "another-token", nil, "Cookie", cookie); w.Code != 503 {
		t.Errorf("another token beside the browser's cookie: %d", w.Code)
	}
	if w := ts.do(t, "GET", "/api/libraries", tok, nil, "Cookie", "wms_token=another-token"); w.Code != 503 {
		t.Errorf("an app's token beside a cookie that isn't its own: %d", w.Code)
	}
	if w := ts.do(t, "PUT", "/api/setup/state", tok, map[string]any{"step": "look", "done": []string{"welcome", "account", "modules", "media"}}); w.Code != 200 {
		t.Fatalf("saving the step: %d %s", w.Code, w.Body)
	}
	// A server set up from 0.9 signs devices in with a PIN.
	if got := ts.DB.GetSetting(t.Context(), "pairRequirePin", ""); got != "1" {
		t.Errorf("pairRequirePin on a new server: %q", got)
	}
	// A step name from 0.8.0 to 0.8.2 is still taken, as the step it became.
	if w := ts.do(t, "PUT", "/api/setup/state", tok, map[string]any{"step": "theme", "done": []string{"language", "welcome", "account", "name", "modules", "libraries", "looks"}}); w.Code != 200 {
		t.Fatalf("saving an old step name: %d %s", w.Code, w.Body)
	} else {
		var got SetupState
		_ = json.Unmarshal(w.Body.Bytes(), &got)
		if got.Step != "look" || strings.Join(got.Done, ",") != "welcome,account,modules,media,look" {
			t.Errorf("old names mapped: step %q done %v", got.Step, got.Done)
		}
	}
	if w := ts.do(t, "PUT", "/api/setup/state", tok, map[string]any{"step": "elsewhere"}); w.Code != 400 {
		t.Errorf("a step that isn't one: %d", w.Code)
	}
	if w := ts.do(t, "POST", "/api/setup/complete", tok, nil); w.Code != 200 {
		t.Fatalf("finishing: %d %s", w.Code, w.Body)
	}
	if w := ts.do(t, "GET", "/api/sdui/pages/home", tok, nil); w.Code != 200 {
		t.Errorf("after setup: %d %s", w.Code, w.Body)
	}
	if w := ts.do(t, "PUT", "/api/setup/state", tok, map[string]any{"step": "look"}); w.Code != 409 {
		t.Errorf("saving a step after setup: %d", w.Code)
	}
}

// Before anyone has signed in, any experience can be drawn from generated demo data.
func TestPreviewDrawsAnyExperienceBeforeSignIn(t *testing.T) {
	ts := newTestServer(t)
	if err := ts.Themes.Install(builtin.Builtin); err != nil {
		t.Fatal(err)
	}
	for _, e := range sdui.Experiences {
		w := ts.do(t, "GET", "/api/sdui/preview?experience="+e.ID+"&platform=tvos", "", nil)
		if w.Code != 200 {
			t.Fatalf("%s: %d %s", e.ID, w.Code, w.Body)
		}
		var p struct {
			Document   sdui.Document    `json:"document"`
			Navigation sdui.NavDocument `json:"navigation"`
			Theme      struct {
				ID     string            `json:"id"`
				Tokens map[string]string `json:"tokens"`
			} `json:"theme"`
		}
		if err := json.Unmarshal(w.Body.Bytes(), &p); err != nil {
			t.Fatal(err)
		}
		if p.Document.Layout == nil || p.Document.Layout.Shell == nil || p.Document.Layout.Shell.Experience != e.ID || len(p.Document.Root.Children) == 0 {
			t.Errorf("%s: no sample page: %+v", e.ID, p.Document.Layout)
		}
		if p.Theme.ID != e.Theme || p.Theme.Tokens["bg"] == "" || p.Navigation.Shell == nil {
			t.Errorf("%s: theme %q (want %q) or navigation missing", e.ID, p.Theme.ID, e.Theme)
		}
	}
	if w := ts.do(t, "GET", "/api/sdui/preview?experience=spiral", "", nil); w.Code != 400 {
		t.Errorf("an experience that isn't one: %d", w.Code)
	}
	var p struct{ Theme struct{ ID string } }
	_ = json.Unmarshal(ts.do(t, "GET", "/api/sdui/preview?experience=lumen&theme=aeroday", "", nil).Body.Bytes(), &p)
	if p.Theme.ID != "aeroday" {
		t.Errorf("a theme asked for: %q", p.Theme.ID)
	}
}

// A server reads only setupDone: accounts alone don't make first run over (database step 44
// wrote setupDone on servers set up before first run had steps).
func TestOnlySetupDoneEndsFirstRun(t *testing.T) {
	setupDoneByAccounts = false
	defer func() { setupDoneByAccounts = true }()
	ts := newTestServer(t)
	ts.user(t, "Sam", "adult", true, "")
	if ts.setupComplete(t.Context()) {
		t.Fatal("an account alone ended first run")
	}
	if err := ts.DB.SetSetting(t.Context(), settingSetupFlag, "1"); err != nil {
		t.Fatal(err)
	}
	if !ts.setupComplete(t.Context()) {
		t.Fatal("setupDone=1 didn't")
	}
}
