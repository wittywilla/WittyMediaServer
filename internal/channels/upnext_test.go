// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"slices"
	"testing"
)

func upNext(banner string, screen bool) *UpNext {
	return &UpNext{Banner: banner, BannerSec: 10, Screen: screen, ScreenSec: 12}
}

// starts lists the programmes that begin a title (not the parts after a break).
func starts(progs []Programme) []int {
	var out []int
	for i, p := range progs {
		if p.Kind == KindShow && p.Offset == 0 {
			out = append(out, i)
		}
	}
	return out
}

func TestWhatsNextPlaysBeforeEachProgrammeAfterTheCommercials(t *testing.T) {
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, Filler: Filler{Between: 2, Rules: &Rules{Libraries: []int64{50}}},
		Bumpers: BumperPlan{Rules: []BumperRule{rule(WhenBefore, 901)}, UpNext: upNext(BannerEnd, true)}}
	progs := dayOf(t, &def)
	s := starts(progs)
	if len(s) < 3 {
		t.Fatalf("too few programmes: %d", len(s))
	}
	for _, i := range s[1:] {
		// The programme's own bumper leads into it; the screen comes before that, and the
		// commercials before the screen.
		pre, card, ad := progs[i-1], progs[i-2], progs[i-3]
		if pre.Role != RolePre {
			t.Fatalf("programme %d: no bumper before it: %+v", i, pre)
		}
		if card.Role != RoleNext || card.Kind != KindFiller || card.ItemID != 0 || !card.Mandatory || card.End-card.Start != 12 {
			t.Fatalf("programme %d: no What's next screen of 12 s before its bumper: %+v", i, card)
		}
		if ad.Role != RoleAd {
			t.Fatalf("programme %d: the screen should follow the commercials: %+v", i, ad)
		}
	}
}

func TestWhatsNextOffPlaysNone(t *testing.T) {
	for name, u := range map[string]*UpNext{"no setting": nil, "off": upNext(BannerEnd, false)} {
		def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, Filler: Filler{Between: 2, Rules: &Rules{Libraries: []int64{50}}},
			Bumpers: BumperPlan{UpNext: u}}
		if i := slices.IndexFunc(dayOf(t, &def), func(p Programme) bool { return p.Role == RoleNext }); i >= 0 {
			t.Errorf("%s: a What's next screen played", name)
		}
	}
}

func TestWhatsNextKeepsToTheTimeGrid(t *testing.T) {
	for _, trim := range []bool{false, true} {
		def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, AlignMin: 30, Filler: Filler{Between: 3, Rules: &Rules{Libraries: []int64{50}}},
			Bumpers: BumperPlan{Trim: Trim{On: trim, Ads: TrimCut}, UpNext: upNext(BannerEnd, true)}}
		progs := dayOf(t, &def)
		cards := 0
		for i, p := range progs {
			if p.Kind == KindShow && p.Offset == 0 && i > 0 {
				if p.Start%1800 != 0 {
					t.Fatalf("trim %v: programme %d starts off the grid at %d", trim, i, p.Start)
				}
				if progs[i-1].Role == RoleNext {
					cards++
					if progs[i-1].End != p.Start || progs[i-1].End-progs[i-1].Start < minUpNextSec {
						t.Fatalf("trim %v: the screen should end as the programme starts: %+v then %+v", trim, progs[i-1], p)
					}
				}
			}
		}
		// Shows of 25 and 29m50s in 30-minute slots: every one has room for the screen
		// once trimming may cut commercials; without, the gap may be too short now and then.
		if trim && cards < len(starts(progs))-1 {
			t.Errorf("trim on: %d screens for %d programmes", cards, len(starts(progs)))
		}
		if cards == 0 {
			t.Errorf("trim %v: no What's next screen at all", trim)
		}
	}
}

func TestWhatsNextNotInAMarathon(t *testing.T) {
	def := Definition{Mode: "timetable", Order: Order{Mode: "sequential"}, Filler: Filler{Between: 2, Rules: &Rules{Libraries: []int64{50}}},
		Blocks:  []Block{{ID: "m", Start: "00:00", End: "00:00", Marathon: true}},
		Bumpers: BumperPlan{UpNext: upNext(BannerEnd, true)}}
	for _, p := range dayOf(t, &def) {
		if p.Role == RoleNext {
			t.Fatalf("a marathon runs straight on, but a screen played: %+v", p)
		}
	}
}

func TestUpNextValidate(t *testing.T) {
	good := []UpNext{DefaultUpNext, {Banner: BannerOff}, {Banner: BannerBoth, BannerSec: 30, Screen: true, ScreenSec: 5}}
	for _, u := range good {
		if err := u.Validate(); err != nil {
			t.Errorf("%+v: %v", u, err)
		}
	}
	bad := []UpNext{{}, {Banner: "sometimes"}, {Banner: BannerEnd, BannerSec: 2}, {Banner: BannerEnd, ScreenSec: 31}}
	for _, u := range bad {
		if u.Validate() == nil {
			t.Errorf("%+v should be refused", u)
		}
	}
	def := Definition{Mode: "simple", Bumpers: BumperPlan{UpNext: &UpNext{Banner: "x"}}}
	if def.Validate() == nil {
		t.Error("a channel with a bad up next should be refused")
	}
	if u, err := ParseUpNext(""); err != nil || u != DefaultUpNext {
		t.Errorf("no setting is the default: %+v %v", u, err)
	}
	if u, err := ParseUpNext(`{"banner":"middle","screen":false}`); err != nil || u.Banner != BannerMiddle || u.Screen {
		t.Errorf("setting not read: %+v %v", u, err)
	}
	if _, err := ParseUpNext(`{"banner":"never"}`); err == nil {
		t.Error("a bad setting should be refused")
	}
	if got := (&Definition{}).ResolveUpNext(DefaultUpNext); got != DefaultUpNext {
		t.Errorf("a channel without its own follows the default: %+v", got)
	}
	own := UpNext{Banner: BannerOff}
	if got := (&Definition{Bumpers: BumperPlan{UpNext: &own}}).ResolveUpNext(DefaultUpNext); got != own {
		t.Errorf("a channel's own wins: %+v", got)
	}
}

func TestBannerTimes(t *testing.T) {
	// A 30-minute programme from 1000, with a 120 s break 10 minutes in.
	list := []Programme{
		{Start: 1000, End: 1600, Kind: KindShow, ItemID: 7},
		{Start: 1600, End: 1720, Kind: KindFiller, Role: RoleBreak},
		{Start: 1720, End: 2920, Kind: KindShow, ItemID: 7, Offset: 600},
		{Start: 2920, End: 2980, Kind: KindFiller, Role: RoleAd},
	}
	cur := &Programme{Start: 1000, End: 2980, Kind: KindShow, ItemID: 7}
	u := UpNext{Banner: BannerBoth, BannerSec: 10}
	got := BannerTimes(u, list, cur, 0)
	// Halfway through 1800 s of programme is 895 s in: past the break, so 1720+295.
	// Near the end: 1800-30-10 = 1760 s in, so 1720+1160.
	want := []int64{2015, 2880}
	if !slices.Equal(got, want) {
		t.Fatalf("got %v, want %v", got, want)
	}
	u.Banner = BannerEnd
	if got := BannerTimes(u, list, cur, 0); !slices.Equal(got, want[1:]) {
		t.Errorf("end only: %v", got)
	}
	u.Banner = BannerMiddle
	if got := BannerTimes(u, list, cur, 0); !slices.Equal(got, want[:1]) {
		t.Errorf("middle only: %v", got)
	}
	u.Banner = BannerOff
	if got := BannerTimes(u, list, cur, 0); got != nil {
		t.Errorf("off: %v", got)
	}
	// Too short to carry one, and not a programme at all.
	short := []Programme{{Start: 0, End: 90, Kind: KindShow, ItemID: 1}}
	if got := BannerTimes(UpNext{Banner: BannerBoth}, short, &short[0], 0); got != nil {
		t.Errorf("a 90 s programme: %v", got)
	}
	slate := &Programme{Start: 0, End: 3600, Kind: KindSlate}
	if got := BannerTimes(UpNext{Banner: BannerEnd}, []Programme{*slate}, slate, 0); got != nil {
		t.Errorf("a slate: %v", got)
	}
}

func TestBannerOverTheCredits(t *testing.T) {
	list := []Programme{
		{Start: 1000, End: 1600, Kind: KindShow, ItemID: 7},
		{Start: 1600, End: 1720, Kind: KindFiller, Role: RoleBreak},
		{Start: 1720, End: 2920, Kind: KindShow, ItemID: 7, Offset: 600},
	}
	cur := &Programme{Start: 1000, End: 2920, Kind: KindShow, ItemID: 7}
	// Credits 1700 s into the title: after the break, so 1720 + 1100, and 3 s into them.
	if got := BannerTimes(UpNext{Banner: BannerEnd, BannerSec: 10}, list, cur, 1700); !slices.Equal(got, []int64{2823}) {
		t.Errorf("banner over the credits: %v", got)
	}
	// Credits too near the end for the banner to fit: the usual guess.
	if got := BannerTimes(UpNext{Banner: BannerEnd, BannerSec: 10}, list, cur, 1795); !slices.Equal(got, []int64{2880}) {
		t.Errorf("credits at the very end: %v", got)
	}
	from, to, ok := CreditsSpan(list, cur, 1700)
	if !ok || from != 2820 || to != 2920 {
		t.Errorf("credits span: %d %d %v", from, to, ok)
	}
	// Credits in a part that was cut (the programme lost its end): none.
	if _, _, ok := CreditsSpan(list, cur, 1850); ok {
		t.Error("credits that don't play should have no span")
	}
	if _, _, ok := CreditsSpan(list, cur, 0); ok {
		t.Error("unknown credits should have no span")
	}
}
