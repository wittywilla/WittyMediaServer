// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"context"
	"encoding/json"
	"reflect"
	"slices"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/library"
)

// A loader that tells the sets of rules these tests use apart by what they name.
func bumperWorld() PoolLoader {
	shows := []Entry{}
	for i := int64(1); i <= 6; i++ {
		shows = append(shows, Entry{ID: 100 + i, Group: 1, ShowID: 1, Dur: 1500, Title: "The Show"})
	}
	for i := int64(1); i <= 6; i++ {
		shows = append(shows, Entry{ID: 200 + i, Group: 2, ShowID: 2, Dur: 1790, Title: "Long Show"})
	}
	sting := []Entry{{ID: 901, Dur: 10, Title: "Sting"}}
	ident := []Entry{{ID: 902, Dur: 20, Title: "Ident"}, {ID: 903, Dur: 30, Title: "Ident 2"}}
	ads := []Entry{{ID: 950, Dur: 60, Title: "Ad A"}, {ID: 951, Dur: 90, Title: "Ad B"}, {ID: 952, Dur: 120, Title: "Ad C"}}
	return func(r Rules, _ int64) ([]Entry, error) {
		switch {
		case len(r.Items) == 1 && r.Items[0] == 901:
			return sting, nil
		case len(r.Items) == 1 && r.Items[0] == 902:
			return ident, nil
		case len(r.Libraries) == 1 && r.Libraries[0] == 50:
			return ads, nil
		case len(r.Shows) == 1 && r.Shows[0] == 2:
			return shows[6:], nil
		case len(r.Shows) == 1 && r.Shows[0] == 1:
			return shows[:6], nil
		}
		return shows, nil
	}
}

func dayOf(t *testing.T, def *Definition) []Programme {
	t.Helper()
	if err := def.Validate(); err != nil {
		t.Fatal(err)
	}
	progs, _, err := GenerateDay(def, 7, 20000, time.UTC, State{}, bumperWorld(), map[string][]Entry{})
	if err != nil {
		t.Fatal(err)
	}
	noOverlap(t, progs)
	return progs
}

func rule(when string, item int64) BumperRule {
	return BumperRule{ID: when, Name: when, When: when, Source: Rules{Items: []int64{item}}}
}

func TestBumpersBeforeAndAfter(t *testing.T) {
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, Bumpers: BumperPlan{Rules: []BumperRule{rule(WhenBefore, 901), rule(WhenAfter, 902)}}}
	progs := dayOf(t, &def)
	want := []string{RolePre, "", RolePost}
	for i, r := range want {
		if progs[i].Role != r {
			t.Fatalf("programme %d has role %q, want %q: %+v", i, progs[i].Role, r, progs[i])
		}
	}
	if progs[0].Title != "Sting" || progs[1].Title != "The Show" || progs[2].Title != "Ident" {
		t.Errorf("wrong order: %s, %s, %s", progs[0].Title, progs[1].Title, progs[2].Title)
	}
	// Videos in a rule take turns.
	if progs[5].Title != "Ident 2" {
		t.Errorf("the rule's second video should come second: %+v", progs[5])
	}
}

func TestBumpersBetweenCommercials(t *testing.T) {
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, Filler: Filler{Between: 3, Rules: &Rules{Libraries: []int64{50}}},
		Bumpers: BumperPlan{Rules: []BumperRule{rule(WhenBetween, 901)}}}
	progs := dayOf(t, &def)
	var roles []string
	for _, p := range progs[1:6] {
		roles = append(roles, p.Role)
	}
	if want := []string{RoleAd, RoleBetween, RoleAd, RoleBetween, RoleAd}; !reflect.DeepEqual(roles, want) {
		t.Fatalf("after a programme: %v, want %v", roles, want)
	}
	// One commercial is no one to come between: not a bumper in sight.
	def.Filler.Between = 1
	for _, p := range dayOf(t, &def) {
		if p.Role == RoleBetween {
			t.Fatalf("a bumper between one commercial: %+v", p)
		}
	}
}

func TestBumperTiedToAShow(t *testing.T) {
	r := rule(WhenBefore, 901)
	r.Only = &Rules{Shows: []int64{2}}
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, Bumpers: BumperPlan{Rules: []BumperRule{r}}}
	var seen int
	progs := dayOf(t, &def)
	for i, p := range progs {
		if p.Kind != KindFiller {
			continue
		}
		seen++
		if progs[i+1].Title != "Long Show" {
			t.Fatalf("a bumper tied to one show came before %q", progs[i+1].Title)
		}
	}
	if seen == 0 {
		t.Fatal("the tied bumper never played")
	}
}

// The heart of it: with trimming on, the next programme starts on the grid and
// what gave way says so. A 25-minute show with 5 minutes of room keeps its ads;
// a show of 29:50 cuts them right down.
func TestCutCommercialsShortKeepsTheTimetable(t *testing.T) {
	plan := BumperPlan{Rules: []BumperRule{func() BumperRule { r := rule(WhenBefore, 901); r.Mandatory = true; return r }()},
		Trim: Trim{On: true, Ads: TrimCut, MinKeepSec: 5}}
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, AlignMin: 30, Filler: Filler{Between: 3, Rules: &Rules{Libraries: []int64{50}}}, Bumpers: plan}
	progs := dayOf(t, &def)
	dayStart := DayStart(20000, time.UTC).Unix()
	var trimmed, shows int
	for _, p := range progs {
		if p.Role == RolePre {
			if (p.Start-dayStart)%1800 != 0 {
				t.Fatalf("a slot did not start on the half hour: %+v", p)
			}
			shows++
		}
		if p.Trimmed > 0 {
			trimmed++
			if !p.Mandatory && p.Role != RoleAd && p.Role != RolePad {
				t.Errorf("only commercials may be cut here: %+v", p)
			}
		}
		if p.Mandatory && p.End-p.Start != 10 {
			t.Errorf("a mandatory bumper was shortened: %+v", p)
		}
	}
	if shows < 40 {
		t.Fatalf("only %d slots in a day", shows)
	}
	// Exactly on the grid, every one, with nothing out of place between them.
	for i := 1; i < len(progs); i++ {
		if progs[i].Start != progs[i-1].End {
			t.Fatalf("a gap in the schedule: %+v then %+v", progs[i-1], progs[i])
		}
	}
	if trimmed == 0 {
		t.Error("nothing was cut, though three commercials can't fit after a show of 29:50")
	}
}

// Without trimming the commercials all play, and the show after them is late.
func TestWithoutTrimmingEverythingPlays(t *testing.T) {
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, AlignMin: 30, Filler: Filler{Between: 3, Rules: &Rules{Libraries: []int64{50}}}}
	for _, p := range dayOf(t, &def) {
		if p.Trimmed != 0 {
			t.Fatalf("something was cut with trimming off: %+v", p)
		}
	}
}

func TestDropRatherThanCut(t *testing.T) {
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, AlignMin: 30, Filler: Filler{Between: 3, Rules: &Rules{Libraries: []int64{50}}},
		Bumpers: BumperPlan{Trim: Trim{On: true, Ads: TrimDrop}}}
	for _, p := range dayOf(t, &def) {
		if p.Trimmed != 0 {
			t.Fatalf("whole commercials only, but one was cut: %+v", p)
		}
	}
}

func TestKeepNeverGivesWay(t *testing.T) {
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, AlignMin: 30, Filler: Filler{Between: 3, Rules: &Rules{Libraries: []int64{50}}},
		Bumpers: BumperPlan{Trim: Trim{On: true, Ads: TrimKeep}}}
	ads := 0
	for _, p := range dayOf(t, &def) {
		if p.Role == RoleAd {
			ads++
			if p.Trimmed != 0 {
				t.Fatalf("commercials are to play in full: %+v", p)
			}
		}
	}
	if ads == 0 {
		t.Fatal("no commercials played at all")
	}
}

// A programme a little over its slot may lose its tail, when the owner allows
// it, rather than leave a gap of nearly a whole slot.
func TestTailCanBeCut(t *testing.T) {
	over := func(Rules, int64) ([]Entry, error) {
		return []Entry{{ID: 1, Dur: 1860, Title: "Just Over"}, {ID: 2, Dur: 1860, Title: "Just Over 2"}}, nil
	}
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, AlignMin: 30, Bumpers: BumperPlan{Trim: Trim{On: true, TailSec: 120}}}
	progs, _, err := GenerateDay(&def, 1, 20000, time.UTC, State{}, over, nil)
	if err != nil {
		t.Fatal(err)
	}
	noOverlap(t, progs)
	if progs[0].End-progs[0].Start != 1800 || progs[0].Trimmed != 60 {
		t.Errorf("the first should run 30 minutes, losing 60 seconds: %+v", progs[0])
	}
	if progs[1].Start != progs[0].End || progs[1].Title != "Just Over 2" {
		t.Errorf("the next should start right on time: %+v", progs[1])
	}
}

func TestBreaksInsideAProgrammeAreOneInTheGuide(t *testing.T) {
	r := rule(WhenEvery, 901)
	r.EveryMin = 10
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, Bumpers: BumperPlan{Rules: []BumperRule{r}}}
	progs := dayOf(t, &def)
	if progs[1].Role != RoleBreak || progs[2].Offset != 600 {
		t.Fatalf("expected a break at 10 minutes: %+v, %+v", progs[1], progs[2])
	}
	var played int64
	for _, p := range progs[:6] {
		if p.Kind == KindShow && p.ItemID == progs[0].ItemID {
			played += p.End - p.Start
		}
	}
	if played != 1500 {
		t.Errorf("the parts of a 25-minute show add up to %d seconds", played)
	}
	cells := GuideCells(progs)
	if cells[0].Title != "The Show" || cells[0].ItemID != progs[0].ItemID || cells[1].ItemID == cells[0].ItemID {
		t.Fatalf("the guide should show one programme: %+v / %+v", cells[0], cells[1])
	}
	if cells[0].End != cells[1].Start {
		t.Errorf("the guide has a hole: %+v / %+v", cells[0], cells[1])
	}
}

// Commercials inside a programme: a break every so often, one programme in the
// guide, and with trimming on they give way like the ones after it.
func TestCommercialsInBreaks(t *testing.T) {
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, Filler: Filler{BreakEveryMin: 10, BreakAds: 2, Rules: &Rules{Libraries: []int64{50}}}}
	progs := dayOf(t, &def)
	if progs[0].Kind != KindShow || progs[0].End-progs[0].Start != 600 || progs[0].Trimmed != 0 {
		t.Fatalf("the first stretch should run 10 minutes: %+v", progs[0])
	}
	if progs[1].Role != RoleAd || progs[2].Role != RoleAd || progs[3].Offset != 600 {
		t.Fatalf("expected two commercials, then the programme carrying on: %+v / %+v / %+v", progs[1], progs[2], progs[3])
	}
	// None so near the end that the viewer would just wait: 25 minutes has one, at 10.
	if progs[3].ItemID != progs[0].ItemID || progs[3].End-progs[3].Start != 900 || progs[4].ItemID == progs[0].ItemID {
		t.Fatalf("the same programme to its end, then the next: %+v / %+v", progs[3], progs[4])
	}
	cells := GuideCells(progs)
	if cells[0].ItemID != progs[0].ItemID || cells[1].ItemID == cells[0].ItemID || cells[0].End != cells[1].Start {
		t.Fatalf("the guide should show one programme, with no hole: %+v / %+v", cells[0], cells[1])
	}

	// A 25-minute show on a half-hour grid has room for five minutes of commercials,
	// so with a break of two, and three more after it, some may have to give way.
	def = Definition{Mode: "simple", Order: Order{Mode: "sequential"}, AlignMin: 30, Filler: Filler{Between: 3, BreakEveryMin: 10, BreakAds: 2, Rules: &Rules{Libraries: []int64{50}}},
		Bumpers: BumperPlan{Trim: Trim{On: true, Ads: TrimCut}}}
	progs = dayOf(t, &def)
	start := DayStart(20000, time.UTC).Unix()
	breaks, after := 0, 0
	for i := 1; i < len(progs); i++ {
		if progs[i].Start != progs[i-1].End {
			t.Fatalf("a gap: %+v then %+v", progs[i-1], progs[i])
		}
		if progs[i].Kind == KindShow && progs[i].Offset == 0 && (progs[i].Start-start)%1800 != 0 {
			t.Fatalf("a programme off the grid: %+v", progs[i])
		}
	}
	for i, p := range progs[:40] {
		if p.Role != RoleAd {
			continue
		}
		if next := progs[i+1]; next.Kind == KindShow && next.Offset > 0 {
			breaks++
		} else {
			after++
		}
	}
	if breaks == 0 {
		t.Errorf("no commercials stayed in the breaks: %d after", after)
	}

	// Cut right down: a programme that fills its slot has no room for any, and a
	// break with nothing left in it doesn't interrupt anything.
	full := func(Rules, int64) ([]Entry, error) {
		return []Entry{{ID: 1, Dur: 1800, Title: "Fills The Slot"}, {ID: 2, Dur: 1800, Title: "Also"}}, nil
	}
	ads := func(r Rules, m int64) ([]Entry, error) {
		if len(r.Libraries) == 1 {
			return []Entry{{ID: 950, Dur: 60, Title: "Ad"}}, nil
		}
		return full(r, m)
	}
	progs, _, err := GenerateDay(&def, 1, 20000, time.UTC, State{}, ads, nil)
	if err != nil {
		t.Fatal(err)
	}
	if progs[0].End-progs[0].Start != 1800 || progs[1].Start != progs[0].End || progs[1].Title != "Also" {
		t.Fatalf("no room, so no break: %+v / %+v", progs[0], progs[1])
	}
}

func TestLeadInStartsTheSlotInTheGuide(t *testing.T) {
	def := Definition{Mode: "simple", Order: Order{Mode: "sequential"}, AlignMin: 30, Bumpers: BumperPlan{Rules: []BumperRule{rule(WhenBefore, 901)}}}
	progs := dayOf(t, &def)
	cells := GuideCells(progs)
	if cells[0].Start != progs[0].Start || cells[0].Title != "The Show" {
		t.Fatalf("the slot should start with its bumper: %+v", cells[0])
	}
	for i := 1; i < len(cells); i++ {
		if cells[i].Start != cells[i-1].End {
			t.Fatalf("a hole in the guide at %d: %+v / %+v", i, cells[i-1], cells[i])
		}
	}
}

func TestBumperScheduleIsTheSameEveryTime(t *testing.T) {
	r := rule(WhenBefore, 902)
	def := Definition{Mode: "simple", Order: Order{Mode: "shuffle"}, AlignMin: 30, Filler: Filler{Between: 2, Rules: &Rules{Libraries: []int64{50}}},
		Bumpers: BumperPlan{Rules: []BumperRule{r}, Trim: Trim{On: true}}}
	if a, b := dayOf(t, &def), dayOf(t, &def); !reflect.DeepEqual(a, b) {
		t.Fatal("the same definition gave two different days")
	}
}

func TestBumperValidation(t *testing.T) {
	bad := []BumperPlan{
		{Rules: []BumperRule{{When: "sometimes"}}},
		{Rules: []BumperRule{{When: WhenEvery, EveryMin: 1}}},
		{Rules: []BumperRule{{When: WhenBefore, Count: 99}}},
		{Trim: Trim{Ads: "shred"}},
		{Trim: Trim{TailSec: 99999}},
	}
	for i, p := range bad {
		def := Definition{Bumpers: p}
		if def.Validate() == nil {
			t.Errorf("plan %d should be refused", i)
		}
	}
	for _, f := range []Filler{{BreakEveryMin: 2}, {BreakEveryMin: 999}, {BreakAds: 9}, {BreakAds: -1}} {
		def := Definition{Filler: f}
		if def.Validate() == nil {
			t.Errorf("commercial breaks %+v should be refused", f)
		}
	}
	for _, b := range []Block{{Start: "00:00", End: "01:00", FromDate: "12-01"}, {Start: "00:00", End: "01:00", FromDate: "13-01", ToDate: "12-31"}} {
		def := Definition{Blocks: []Block{b}}
		if def.Validate() == nil {
			t.Errorf("block %+v should be refused", b)
		}
	}
}

func TestOldDefinitionsAreUntouched(t *testing.T) {
	const old = `{"mode":"rules","rules":{"genres":["Comedy"]},"order":{"mode":"rotate"},"blocks":null,"filler":{"between":2},"alignMin":30}`
	var def Definition
	if err := json.Unmarshal([]byte(old), &def); err != nil {
		t.Fatal(err)
	}
	b, err := json.Marshal(def)
	if err != nil {
		t.Fatal(err)
	}
	if string(b) != old {
		t.Fatalf("saving an old channel would change it, and so rebuild its schedule:\n%s\n%s", old, b)
	}
}

func TestHolidayBlockTakesOver(t *testing.T) {
	holiday := Rules{Shows: []int64{2}}
	def := Definition{Mode: "rules", Order: Order{Mode: "sequential"}, Blocks: []Block{
		{ID: "evening", Start: "18:00", End: "22:00", Rules: &Rules{Shows: []int64{1}}},
		{ID: "xmas", Start: "12:00", End: "20:00", Rules: &holiday, FromDate: "12-20", ToDate: "12-26"},
		{ID: "nye", Start: "00:00", End: "23:00", Rules: &holiday, FromDate: "12-31", ToDate: "01-01", Marathon: true},
	}}
	day := DayNumber(time.Date(2030, 12, 24, 12, 0, 0, 0, time.UTC), time.UTC)
	progs, _, err := GenerateDay(&def, 1, day, time.UTC, State{}, bumperWorld(), nil)
	if err != nil {
		t.Fatal(err)
	}
	noOverlap(t, progs)
	noon := time.Date(2030, 12, 24, 12, 30, 0, 0, time.UTC).Unix()
	evening := time.Date(2030, 12, 24, 20, 30, 0, 0, time.UTC).Unix()
	titleAt := func(u int64) string {
		for _, p := range progs {
			if p.Start <= u && u < p.End {
				return p.Title
			}
		}
		return ""
	}
	if got := titleAt(noon); got != "Long Show" {
		t.Errorf("in season the holiday block plays at noon, got %q", got)
	}
	if got := titleAt(evening); got != "The Show" {
		t.Errorf("after the season's hours the evening block plays, got %q", got)
	}
	// Out of season it isn't there at all.
	day = DayNumber(time.Date(2030, 6, 1, 12, 0, 0, 0, time.UTC), time.UTC)
	progs, _, err = GenerateDay(&def, 1, day, time.UTC, State{}, bumperWorld(), nil)
	if err != nil {
		t.Fatal(err)
	}
	for _, p := range progs {
		if p.Title == "Long Show" && p.Start >= time.Date(2030, 6, 1, 18, 0, 0, 0, time.UTC).Unix() && p.Start < time.Date(2030, 6, 1, 22, 0, 0, 0, time.UTC).Unix() {
			t.Fatalf("the holiday block played in June: %+v", p)
		}
	}
	// Running over New Year: both ends count, and a marathon has no waiting.
	day = DayNumber(time.Date(2031, 1, 1, 12, 0, 0, 0, time.UTC), time.UTC)
	def.AlignMin = 30
	progs, _, err = GenerateDay(&def, 1, day, time.UTC, State{}, bumperWorld(), nil)
	if err != nil {
		t.Fatal(err)
	}
	for i := 1; i < 5; i++ {
		if progs[i].Start != progs[i-1].End || progs[i].Kind != KindShow {
			t.Fatalf("a marathon should run straight on: %+v / %+v", progs[i-1], progs[i])
		}
	}
}

func TestStudioChannels(t *testing.T) {
	s, ls := testStore(t)
	ctx := context.Background()
	lib, err := ls.CreateLibrary(ctx, "Films", "movies", []string{"/f"})
	if err != nil {
		t.Fatal(err)
	}
	for i := 1; i <= 3; i++ {
		res, err := s.DB.ExecContext(ctx, `INSERT INTO items(library_id, kind, path, title, sort_title, runtime_sec, studio, added_at, updated_at) VALUES(?, 'video', ?, ?, ?, 5400, 'First Studio', 1, 1)`,
			lib.ID, "/f/"+string(rune('a'+i)), "A Made Up Film", "A Made Up Film")
		if err != nil {
			t.Fatal(err)
		}
		id, _ := res.LastInsertId()
		if _, err := s.DB.ExecContext(ctx, `INSERT INTO title_brands(kind, key, name, library_id, item_id) VALUES('studio', 'second studio', 'Second Studio', ?, ?)`, lib.ID, id); err != nil {
			t.Fatal(err)
		}
	}
	got, err := s.LoadPool(ctx, Rules{Studios: []string{"second studio"}}, 30)
	if err != nil || len(got) != 3 {
		t.Fatalf("a title's second studio should count: %d %v", len(got), err)
	}
	list, err := s.Suggest(ctx)
	if err != nil {
		t.Fatal(err)
	}
	var names []string
	for _, x := range list {
		if x.Group == "studio" {
			c := Channel{Name: x.Name, Definition: x.Definition}
			kind, name := c.Brand()
			if kind != "studio" || name != x.Name {
				t.Errorf("%s should wear its studio's logo: %s %s", x.Name, kind, name)
			}
			names = append(names, x.Name)
		}
	}
	if !reflect.DeepEqual(names, []string{"First Studio", "Second Studio"}) {
		t.Errorf("studio channels: %v", names)
	}
	o, err := s.EditorOptions(ctx)
	if err != nil || !slices.Contains(o.Studios, "First Studio") || !slices.Contains(o.Studios, "Second Studio") {
		t.Errorf("studios offered: %v %v", o.Studios, err)
	}
}

func TestBumperLibraryAndViewerLists(t *testing.T) {
	s, ls := testStore(t)
	ctx := context.Background()
	lib, err := ls.CreateLibrary(ctx, "Ads", library.CommercialsType, []string{"/ads"})
	if err != nil {
		t.Fatal(err)
	}
	add := func(path string, libID int64) int64 {
		res, err := s.DB.ExecContext(ctx, `INSERT INTO items(library_id, kind, path, title, sort_title, runtime_sec, added_at, updated_at) VALUES(?, 'video', ?, ?, ?, 15, 1, 1)`, libID, path, path, path)
		if err != nil {
			t.Fatal(err)
		}
		id, _ := res.LastInsertId()
		return id
	}
	inLib := add("/ads/a.mp4", lib.ID)
	other, _ := ls.CreateLibrary(ctx, "Clips", "videos", []string{"/c"})
	chosen := add("/c/x.mp4", other.ID)
	if err := s.AddBumper(ctx, chosen, false); err != nil {
		t.Fatal(err)
	}
	list, err := s.Bumpers(ctx)
	if err != nil || len(list) != 2 {
		t.Fatalf("list: %+v %v", list, err)
	}
	if !list[0].Chosen || list[0].ItemID != chosen || list[1].Chosen || list[1].Uploaded {
		t.Errorf("wrong flags or order: %+v", list)
	}
	if _, err := s.RemoveBumper(ctx, inLib); err != ErrBundledBumper {
		t.Errorf("one from a commercials library is managed there: %v", err)
	}
	if up, err := s.RemoveBumper(ctx, chosen); up || err != nil {
		t.Errorf("remove chosen: %v %v", up, err)
	}

	// Favourites and reminders belong to one account.
	for _, name := range []string{"one", "two"} {
		if _, err := s.DB.ExecContext(ctx, `INSERT INTO users(name, password_hash, created_at) VALUES(?, '', 1)`, name); err != nil {
			t.Fatal(err)
		}
	}
	if err := s.SetFavourite(ctx, 1, "lib-1", true); err != nil {
		t.Fatal(err)
	}
	if f, _ := s.Favourites(ctx, 1); !f["lib-1"] {
		t.Error("favourite not kept")
	}
	if f, _ := s.Favourites(ctx, 2); len(f) != 0 {
		t.Error("favourites leaked to another account")
	}
	if err := s.SetFavourite(ctx, 1, "lib-1", false); err != nil {
		t.Fatal(err)
	}
	if f, _ := s.Favourites(ctx, 1); len(f) != 0 {
		t.Error("favourite not removed")
	}
	r := &Reminder{Channel: "lib-1", Title: "Show", Start: 1000, End: 2000}
	if err := s.AddReminder(ctx, 1, r); err != nil || r.ID == 0 {
		t.Fatalf("reminder: %+v %v", r, err)
	}
	if list, _ := s.Reminders(ctx, 2, 0); len(list) != 0 {
		t.Error("reminders leaked to another account")
	}
	if err := s.RemoveReminder(ctx, 2, r.ID); err != nil {
		t.Fatal(err)
	}
	if list, _ := s.Reminders(ctx, 1, 0); len(list) != 1 {
		t.Error("another account removed this one's reminder")
	}
	if list, _ := s.Reminders(ctx, 1, 3000); len(list) != 0 {
		t.Error("a reminder for what has ended should be forgotten")
	}
}
