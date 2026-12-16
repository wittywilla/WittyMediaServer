// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"slices"
	"testing"
)

func TestDefaultBugIsValidAndOverProgrammesOnly(t *testing.T) {
	b := DefaultBug()
	if err := b.Validate(); err != nil {
		t.Fatal(err)
	}
	if !b.Shows(ScreenProgramme) || b.Shows(ScreenCommercial) || b.Shows(ScreenBumper) || b.Shows(ScreenSlate) {
		t.Fatalf("default bug shows over %v", b.Over)
	}
}

func TestBugValidate(t *testing.T) {
	bad := []Bug{
		{Corner: "middle", Opacity: 50, Size: 8},
		{Corner: "top-left", Opacity: 9, Size: 8},
		{Corner: "top-left", Opacity: 101, Size: 8},
		{Corner: "top-left", Opacity: 50, Size: 3},
		{Corner: "top-left", Opacity: 50, Size: 21},
		{Corner: "top-left", Opacity: 50, Size: 8, Over: []string{"news"}},
	}
	for i, b := range bad {
		if b.Validate() == nil {
			t.Errorf("%d: %+v passed", i, b)
		}
	}
	// What it shows over comes out in one order, once each; none at all is allowed.
	b := Bug{On: true, Corner: "top-left", Opacity: 10, Size: 20, Over: []string{ScreenSlate, ScreenProgramme, ScreenSlate}}
	if err := b.Validate(); err != nil {
		t.Fatal(err)
	}
	if !slices.Equal(b.Over, []string{ScreenProgramme, ScreenSlate}) {
		t.Fatalf("over = %v", b.Over)
	}
	b = Bug{Corner: "bottom-left", Opacity: 100, Size: 4}
	if err := b.Validate(); err != nil || b.Over == nil || b.Shows(ScreenProgramme) {
		t.Fatalf("off bug: %v %v", err, b.Over)
	}
}

func TestBugOffShowsNothing(t *testing.T) {
	b := DefaultBug()
	b.On = false
	if b.Shows(ScreenProgramme) {
		t.Fatal("a bug that is off showed")
	}
}

func TestBugAlwaysLeavesOnlyForCommercialsAndBumpers(t *testing.T) {
	b := DefaultBug()
	b.Always = true
	b.Over = nil
	if err := b.Validate(); err != nil {
		t.Fatal(err)
	}
	for screen, want := range map[string]bool{ScreenProgramme: true, ScreenSlate: true, "": true, ScreenCommercial: false, ScreenBumper: false} {
		if got := b.Shows(screen); got != want {
			t.Errorf("always, over %q: %v, want %v", screen, got, want)
		}
	}
	if !b.ShowsAtAll() {
		t.Error("always, over nothing chosen, said it never shows")
	}
	b.On = false
	if b.Shows(ScreenProgramme) || b.ShowsAtAll() {
		t.Error("always, but off, showed")
	}
}

func TestScreenOfEachStretch(t *testing.T) {
	cases := []struct {
		p    Programme
		want string
	}{
		{Programme{Kind: KindShow}, ScreenProgramme},
		{Programme{Kind: KindShow, Offset: 600}, ScreenProgramme},
		{Programme{Kind: KindSlate}, ScreenSlate},
		{Programme{Kind: KindFiller, Role: RoleAd}, ScreenCommercial},
		{Programme{Kind: KindFiller, Role: RolePad}, ScreenCommercial},
		{Programme{Kind: KindFiller, Role: RolePre}, ScreenBumper},
		{Programme{Kind: KindFiller, Role: RolePost}, ScreenBumper},
		{Programme{Kind: KindFiller, Role: RoleBreak}, ScreenBumper},
		{Programme{Kind: KindFiller, Role: RoleBetween}, ScreenBumper},
		{Programme{Kind: KindFiller}, ScreenBumper},
	}
	for _, c := range cases {
		if got := c.p.Screen(); got != c.want {
			t.Errorf("%s/%s: %s, want %s", c.p.Kind, c.p.Role, got, c.want)
		}
	}
}

func TestChannelFollowsDefaultBugUnlessItHasItsOwn(t *testing.T) {
	def := DefaultBug()
	c := &Channel{Name: "A"}
	if got := c.BugFor(def); got.Corner != def.Corner {
		t.Fatalf("got %+v", got)
	}
	own := Bug{Corner: "top-left", Opacity: 30, Size: 6, Over: []string{ScreenCommercial}}
	c.Look.Bug = &own
	if got := c.BugFor(def); got.Corner != "top-left" || got.On {
		t.Fatalf("got %+v", got)
	}
	if err := c.Check(); err != nil {
		t.Fatal(err)
	}
	c.Look.Bug = &Bug{Corner: "top-left", Opacity: 5, Size: 6}
	if c.Check() == nil {
		t.Fatal("a channel with a bad bug was saved")
	}
}
