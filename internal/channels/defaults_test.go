// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"reflect"
	"testing"
)

// A new channel's commercials come from the owner's default: every commercials library,
// or only those chosen, with the breaks set; none when the default is off or there are no
// such libraries, and what else the filler had is kept.
func TestNewChannelAds(t *testing.T) {
	def := DefaultNewChannelAds
	f := def.Filler([]int64{4, 9})
	want := Filler{Commercials: []CommercialPick{{Library: 4}, {Library: 9}}, Between: 2, BreakEveryMin: 15, BreakAds: 2}
	if !reflect.DeepEqual(f, want) {
		t.Fatalf("default: %+v", f)
	}
	only := def
	only.Libraries = []int64{9, 77}
	if f := only.Filler([]int64{4, 9}); len(f.Commercials) != 1 || f.Commercials[0].Library != 9 {
		t.Fatalf("chosen libraries: %+v", f)
	}
	only.Libraries = []int64{77}
	if f := only.Filler([]int64{4, 9}); len(f.Commercials) != 0 || f.Between != 0 {
		t.Fatalf("a chosen library that is gone: %+v", f)
	}
	off := def
	off.On = false
	if f := off.Filler([]int64{4}); len(f.Commercials) != 0 {
		t.Fatalf("off: %+v", f)
	}
	if f := def.Filler(nil); len(f.Commercials) != 0 {
		t.Fatalf("no commercials libraries: %+v", f)
	}
	noBreaks := def
	noBreaks.BreakEveryMin = 0
	if f := noBreaks.Filler([]int64{4}); f.BreakAds != 0 {
		t.Fatalf("no breaks but %d in each", f.BreakAds)
	}

	d := Definition{Mode: "rules", Order: Order{Mode: "rotate"}, AlignMin: 30, Filler: Filler{Rules: &Rules{Genres: []string{"Ident"}}}}
	d.ApplyNewChannelAds(def, []int64{4})
	if d.Filler.Rules == nil || len(d.Filler.Commercials) != 1 || d.Filler.BreakEveryMin != 15 {
		t.Fatalf("applied: %+v", d.Filler)
	}
	if err := d.Validate(); err != nil {
		t.Fatalf("the default makes a channel that doesn't validate: %v", err)
	}
}

func TestNewChannelAdsValidate(t *testing.T) {
	if err := DefaultNewChannelAds.Validate(); err != nil {
		t.Fatal(err)
	}
	for _, a := range []NewChannelAds{{Between: 6}, {Between: -1}, {BreakEveryMin: 3}, {BreakEveryMin: 241}, {BreakAds: 6}, {MaxSeconds: -1}} {
		if a.Validate() == nil {
			t.Errorf("%+v passed", a)
		}
	}
	if ids, ok := ParseIDs(" 3, 12 ,"); !ok || !reflect.DeepEqual(ids, []int64{3, 12}) {
		t.Errorf("ParseIDs: %v %v", ids, ok)
	}
	for _, bad := range []string{"x", "3,-1", "0"} {
		if _, ok := ParseIDs(bad); ok {
			t.Errorf("ParseIDs(%q) passed", bad)
		}
	}
}
