// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/channels/madelogo"
)

// Every kind of channel WittyTV suggests gets the logo kind for it, told from the definition.
func TestLogoThemeOfEachSuggestion(t *testing.T) {
	age := 7
	cartoon := Rules{Genres: []string{"Animation", "Children", "Kids"}, MaxAge: &age, AllowUnrated: true}
	net := Rules{Networks: []string{"Northwind"}}
	cases := []struct {
		name string
		def  Definition
		want madelogo.Theme
	}{
		{"network", Definition{Mode: "simple", Rules: net}, madelogo.Theme{Kind: "network"}},
		{"network decade", Definition{Mode: "simple", Rules: Rules{Networks: []string{"Northwind"}, YearFrom: 1980, YearTo: 1989}}, madelogo.Theme{Kind: "era", Decade: 1980}},
		{"dayparts", Definition{Mode: "rules", Rules: net, Blocks: []Block{{ID: "a", Start: "06:00", End: "12:00"}, {ID: "b", Start: "12:00", End: "17:00"}}}, madelogo.Theme{Kind: "dayparts"}},
		{"as aired", Definition{Mode: "timetable", Rules: net, Blocks: []Block{{ID: "a", Start: "20:00", End: "21:00"}}}, madelogo.Theme{Kind: "as-aired"}},
		{"era", Definition{Mode: "simple", Rules: Rules{Decades: []int{1970}}}, madelogo.Theme{Kind: "era", Decade: 1970}},
		{"genre", Definition{Mode: "simple", Rules: Rules{Genres: []string{"Horror"}}}, madelogo.Theme{Kind: "horror"}},
		{"unknown genre", Definition{Mode: "simple", Rules: Rules{Genres: []string{"Experimental"}}}, madelogo.Theme{Kind: "genre"}},
		{"studio", Definition{Mode: "simple", Rules: Rules{Studios: []string{"Copper"}}}, madelogo.Theme{Kind: "studio"}},
		{"collection", Definition{Mode: "simple", Rules: Rules{Collections: []int64{4}}}, madelogo.Theme{Kind: "collection"}},
		{"movies", Definition{Mode: "simple", Rules: Rules{Kinds: []string{"movies", "discs"}}}, madelogo.Theme{Kind: "movies"}},
		{"saturday", Definition{Mode: "rules", Rules: cartoon, Blocks: []Block{{ID: "s", Days: []int{6}, Start: "07:00", End: "12:00", Rules: &cartoon}}}, madelogo.Theme{Kind: "saturday"}},
		{"marathon", Definition{Mode: "simple", Rules: Rules{Shows: []int64{9}}, Order: Order{Mode: "sequential"}}, madelogo.Theme{Kind: "marathon"}},
		{"clips", Definition{Mode: "simple", Rules: Rules{Clips: []DiscClip{{ID: "c", Item: 3}}}}, madelogo.Theme{Kind: "discs"}},
		{"clone", Definition{Mode: "clone", Clone: &Clone{}}, madelogo.Theme{Kind: "clone"}},
		{"library", Definition{Mode: "simple", Rules: Rules{Libraries: []int64{2}}}, madelogo.Theme{Kind: "library"}},
		{"kids by age", Definition{Mode: "simple", Rules: Rules{MaxAge: &age}}, madelogo.Theme{Kind: "kids"}},
		{"anything", Definition{Mode: "simple"}, madelogo.Theme{Kind: "general"}},
	}
	for _, c := range cases {
		ch := Channel{ID: 5, Name: c.name, Definition: c.def}
		if got := ch.LogoTheme(); got != c.want {
			t.Errorf("%s: %+v, want %+v", c.name, got, c.want)
		}
	}
}

// "No logo" means none at all, made or otherwise; the logo picks itself from the kind and number.
func TestMadeLogoRespectsNone(t *testing.T) {
	ch := Channel{ID: 12, Name: "Ghost Hours", Definition: Definition{Mode: "simple", Rules: Rules{Genres: []string{"Horror"}}}}
	d, ok := ch.MadeLogo()
	if !ok || d != madelogo.Pick(madelogo.Theme{Kind: "horror"}, 12) {
		t.Errorf("%+v %v", d, ok)
	}
	ch.Name = "Renamed"
	if d2, _ := ch.MadeLogo(); d2 != d {
		t.Error("a new name changed the design")
	}
	ch.Look.LogoKind = "none"
	if _, ok := ch.MadeLogo(); ok {
		t.Error("a channel set to no logo got one")
	}
}
