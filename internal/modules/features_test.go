// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package modules

import (
	"strings"
	"testing"

	"github.com/wittywilla/wittymodule"
)

func cand(id string, provides []wittymodule.Feature, uses ...wittymodule.FeatureUse) candidate {
	return candidate{id: id, name: strings.ToUpper(id[:1]) + id[1:], in: &wittymodule.Integration{Module: id, Provides: provides, Uses: uses}}
}

func offer(name, version string) []wittymodule.Feature {
	return []wittymodule.Feature{{Name: name, Version: version, Calls: []string{"now"}}}
}

func TestFeaturesOneProviderPerName(t *testing.T) {
	st := resolveFeatures([]candidate{cand("wittya", offer("tv.guide", "1.2.0")), cand("wittyb", offer("tv.guide", "2.0.0"))})
	if f := st.offers["tv.guide"]; f.Module != "wittya" || f.Version != "1.2.0" {
		t.Fatalf("the first in module order keeps it: %+v", f)
	}
	if why := st.blocked["wittyb"]; !strings.Contains(why, "Only one module can offer a feature") {
		t.Fatalf("the second is left out with why: %q", why)
	}
}

func TestFeaturesUsesNeedARangeThatFits(t *testing.T) {
	guide := cand("wittyguide", offer("tv.guide", "1.4.0"))
	fits := cand("wittyfits", nil, wittymodule.FeatureUse{Name: "tv.guide", Range: ">=1.0.0 <2.0.0"})
	tooNew := cand("wittynew", nil, wittymodule.FeatureUse{Name: "tv.guide", Range: ">=2.0.0"})
	optional := cand("wittyopt", nil, wittymodule.FeatureUse{Name: "player.pip", Range: ">=1.0.0", Optional: true})
	st := resolveFeatures([]candidate{guide, fits, tooNew, optional})
	if _, out := st.blocked["wittyfits"]; out {
		t.Fatalf("a module whose range fits is left out: %v", st.blocked)
	}
	if why := st.blocked["wittynew"]; !strings.Contains(why, "needs tv.guide >=2.0.0") || !strings.Contains(why, "offers 1.4.0") {
		t.Fatalf("a range that doesn't fit: %q", why)
	}
	if _, out := st.blocked["wittyopt"]; out {
		t.Fatal("an optional feature that isn't there left a module out")
	}
	if got := st.offers["tv.guide"].UsedBy; len(got) != 1 || got[0] != "wittyfits" {
		t.Fatalf("used by %v", got)
	}
}

// Leaving one module out can leave out another that needed it in turn.
func TestFeaturesLeavingOutCascades(t *testing.T) {
	st := resolveFeatures([]candidate{
		cand("wittya", offer("a.one", "1.0.0"), wittymodule.FeatureUse{Name: "z.missing", Range: ">=1.0.0"}),
		cand("wittyb", offer("b.two", "1.0.0"), wittymodule.FeatureUse{Name: "a.one", Range: ">=1.0.0"}),
		cand("wittyc", nil, wittymodule.FeatureUse{Name: "b.two", Range: ">=1.0.0"}),
		cand("wittyd", offer("d.free", "1.0.0")),
	})
	for _, id := range []string{"wittya", "wittyb", "wittyc"} {
		if _, out := st.blocked[id]; !out {
			t.Errorf("%s should be left out: %v", id, st.blocked)
		}
	}
	if _, ok := st.offers["a.one"]; ok {
		t.Error("a left-out module's feature is still offered")
	}
	if _, ok := st.offers["d.free"]; !ok || len(st.blocked) != 3 {
		t.Errorf("an unrelated module was touched: %v %v", st.offers, st.blocked)
	}
}
