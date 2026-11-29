// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package main

import (
	"bytes"
	"context"
	"path/filepath"
	"strings"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/modules"
)

func runSetup(args ...string) (int, string, string) {
	var out, errs bytes.Buffer
	code := setupCommand(args, &out, &errs)
	return code, out.String(), errs.String()
}

// An admin who can't reach the web page finishes post-update setup in a terminal: it says what waits, and
// --finish lets everyone in once no module needs a choice.
func TestSetupPostUpdateInATerminal(t *testing.T) {
	dir, svc := recoveryData(t)
	ctx := context.Background()
	if _, err := svc.CreateUser(ctx, "Owner", "a-good-password", true); err != nil {
		t.Fatal(err)
	}
	// A server set up and last run on 0.8.5: first-run setup finished (setupDone), as it writes.
	for k, v := range map[string]string{"lastRunVersion": "0.8.5-alpha", "setupDone": "1"} {
		if err := svc.DB.SetSetting(ctx, k, v); err != nil {
			t.Fatal(err)
		}
	}
	saved, savedMgr := version, moduleManagerFor
	version = "0.9.0-alpha"
	// No built-in modules and no catalogue: nothing goes online in a test.
	moduleManagerFor = func(data string) *modules.Manager {
		return modules.New(modules.Config{Dir: filepath.Join(data, "modules"), Server: version})
	}
	t.Cleanup(func() { version, moduleManagerFor = saved, savedMgr })

	if code, _, errs := runSetup("-data", dir); code != 2 || !strings.Contains(errs, "--post-update") {
		t.Errorf("without --post-update: %d %s", code, errs)
	}
	code, out, errs := runSetup("--post-update", "-data", dir)
	if code != 0 || !strings.Contains(out, "updated from 0.8.5-alpha to 0.9.0-alpha") || !strings.Contains(out, "All your modules are ready") || !strings.Contains(out, "--finish") {
		t.Fatalf("looking: %d %q %q", code, out, errs)
	}
	if got := svc.DB.GetSetting(ctx, "lastRunVersion", ""); got != "0.8.5-alpha" {
		t.Fatalf("looking changed lastRunVersion to %q", got)
	}
	code, out, errs = runSetup("--post-update", "-data", dir, "--finish")
	if code != 0 || !strings.Contains(out, "Setup is finished") {
		t.Fatalf("finishing: %d %q %q", code, out, errs)
	}
	if got := svc.DB.GetSetting(ctx, "lastRunVersion", ""); got != "0.9.0-alpha" {
		t.Errorf("lastRunVersion %q after finishing", got)
	}
	var detail string
	if err := svc.DB.QueryRowContext(ctx, `SELECT detail FROM game_core_audit WHERE action = 'post-update setup finished'`).Scan(&detail); err != nil || !strings.Contains(detail, "an admin at the server's computer") {
		t.Errorf("audit: %q %v", detail, err)
	}
	if code, out, _ := runSetup("--post-update", "-data", dir); code != 0 || !strings.Contains(out, "Nothing waits") {
		t.Errorf("again: %d %q", code, out)
	}
	if code, _, errs := runSetup("--post-update", "-data", dir, "--update"); code != 2 {
		t.Errorf("--update with no module: %d %s", code, errs)
	}
}
