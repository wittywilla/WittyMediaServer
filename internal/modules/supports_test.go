// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"testing"

	"github.com/wittywilla/wittymodule"
)

// A 0.9 server takes module API 6, made for its own series, read exactly as written: a module made
// for an older server is never widened to fit, never offered, and needs an update.
func TestOnlyAModuleMadeForThisSeriesFits(t *testing.T) {
	cases := []struct {
		min, max, server string
		api              int
		fits, older      bool
	}{
		{"0.9.0-alpha", "0.9.x", "0.9.0-alpha", 6, true, false},
		{"0.9.0-alpha", "0.9.x", "0.9.4", 6, true, false},
		{"0.8.0-alpha", "0.8.x", "0.9.0-alpha", 5, false, true},  // the 0.8 line
		{"0.8.0-alpha", "0.8.x", "0.9.0-alpha", 6, false, true},  // API 6 that stops at 0.8 is still too old
		{"0.9.0-alpha", "0.9.x", "0.9.0-alpha", 5, false, true},  // an older module API
		{"0.9.0-alpha", "0.9.3", "0.9.4", 6, false, true},        // an exact top is kept
		{"0.9.0-alpha", "0.9.x", "0.10.0", 6, false, true},       // a later series needs the module's update too
		{"0.10.0", "0.10.x", "0.9.0-alpha", 6, false, false},     // made for a newer server: not "older"
		{"0.9.0-alpha", "0.9.x", "0.9.0-alpha", 7, false, false}, // a newer module API
	}
	for _, c := range cases {
		man := &wittymodule.Manifest{ID: "wittyx", Name: "X", Version: "0.1.0", Repo: "a/b", Delivery: wittymodule.DeliveryHelper, Entry: "x", API: c.api, MinServer: c.min, MaxServer: c.max}
		if err := supports(man, c.server); (err == nil) != c.fits {
			t.Errorf("%s to %s, API %d, on %s: %v", c.min, c.max, c.api, c.server, err)
		}
		if got := madeForOlder(man, c.server); got != c.older {
			t.Errorf("%s to %s, API %d, on %s: made for an older server %v, want %v", c.min, c.max, c.api, c.server, got, c.older)
		}
		if rangeOnly(man, c.server) && c.older {
			t.Errorf("%s to %s, API %d, on %s: an override could run a version made for an older server", c.min, c.max, c.api, c.server)
		}
		v := wittymodule.CatalogVersion{Version: "0.1.0", Delivery: wittymodule.DeliveryHelper, API: c.api, MinServer: c.min, MaxServer: c.max}
		// The entry names no files, so a version that fits stops at the next check: that there is
		// a build for this computer.
		f := fitOf("X", &v, c.server)
		if (f.Kind == FitOK || f.Kind == FitNoBuild) != c.fits {
			t.Errorf("store: %s to %s, API %d, on %s: %+v", c.min, c.max, c.api, c.server, f)
		}
		if c.older && f.Kind != FitTooOld {
			t.Errorf("store: %s to %s, API %d, on %s: %+v, want %s", c.min, c.max, c.api, c.server, f, FitTooOld)
		}
	}
}

// What a module that needs an update says, with a version for this server and without one.
func TestNeedsAnUpdateSaysWhatToDo(t *testing.T) {
	n := NeedsUpdateFor("WittyPlay", "0.7.20", &Offer{Version: "0.8.0"})
	if n.Kind != FitNeedsUpdate || n.Action != ActionUpdate || n.Title != "WittyPlay needs an update" || n.Button != "Update WittyPlay" ||
		n.Message != "The version you have (0.7.20) was made for an older WittyMediaServer, so it's turned off. Version 0.8.0 is made for this server." {
		t.Errorf("%+v", n)
	}
	n = NeedsUpdateFor("WittyPlay", "0.7.20", nil)
	if n.Kind != FitNotReady || n.Action != ActionCheck || n.Title != "WittyPlay isn't ready for this server yet" || n.Button != "Check again" || n.Update != "" {
		t.Errorf("%+v", n)
	}
	if n.AskAdmin != "Ask whoever runs this server to update WittyPlay." {
		t.Errorf("%q", n.AskAdmin)
	}
	if p := policyWords("0.9.2-alpha"); p != "Modules have to be made for this version of WittyMediaServer (0.9). One made for an older version is turned off until it's updated; nothing it saved is lost." {
		t.Errorf("%q", p)
	}
}
