// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package whatsnew

import "testing"

func TestMinor(t *testing.T) {
	for in, want := range map[string][2]int{"0.9.0-alpha": {0, 9}, "v0.10.2": {0, 10}, "1.2": {1, 2}} {
		a, b, ok := Minor(in)
		if !ok || a != want[0] || b != want[1] {
			t.Errorf("Minor(%q) = %d.%d %v", in, a, b, ok)
		}
	}
	for _, in := range []string{"", "dev", "9"} {
		if _, _, ok := Minor(in); ok {
			t.Errorf("Minor(%q) read as a version", in)
		}
	}
}

func TestBetween(t *testing.T) {
	cards := Between("0.8.5-alpha", "0.9.0-alpha")
	if len(cards) == 0 {
		t.Fatal("no cards for 0.9")
	}
	for _, c := range cards {
		if c.Version != "0.9" || c.Title == "" || c.Body == "" || c.ID == "" {
			t.Errorf("card %+v", c)
		}
	}
	if got := Between("0.9.0-alpha", "0.9.3-alpha"); len(got) != 0 {
		t.Errorf("a patch update has cards: %v", got)
	}
	if got := Between("", "0.9.1"); len(got) != len(cards) {
		t.Errorf("an update from an unknown version: %d cards, want 0.9's %d", len(got), len(cards))
	}
	if got := Between("0.8.0", "dev"); got != nil {
		t.Errorf("a dev build has cards: %v", got)
	}
	if got := Between("0.6.0", "0.9.0"); len(got) > MaxCards {
		t.Errorf("%d cards, more than %d", len(got), MaxCards)
	}
}
