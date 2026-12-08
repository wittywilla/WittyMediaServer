// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"context"
	"math"
	"testing"
)

// The suggestions count from a titleIndex read once; a channel plays what
// Rules.where chooses. The two must agree on every suggestion, and on rules
// that test each part of the matching.
func TestTitleIndexMatchesSQL(t *testing.T) {
	s := bigLibrary(t, 60, 30, 600)
	ctx := context.Background()
	ix, err := s.loadTitleIndex(ctx)
	if err != nil {
		t.Fatal(err)
	}
	age, young := 7, 0
	var col int64
	if err := s.DB.QueryRowContext(ctx, `SELECT id FROM collections`).Scan(&col); err != nil {
		t.Fatal(err)
	}
	rules := []Rules{
		{},
		{Networks: []string{"NETWORK 3"}}, // any spelling
		{Networks: []string{"Studio 4", "network 4"}},      // a film's own studio counts as its network
		{Networks: []string{"Network 5", "network 5"}},     // the same one twice
		{Studios: []string{"studio 9"}},                    // its own, or one named for it
		{Genres: []string{"science fiction", "Western"}},   // a show's genres count for its episodes
		{Genres: []string{"Comedy"}, Decades: []int{1990}}, // commercials are left out
		{YearFrom: 1970, YearTo: 1979},
		{Decades: []int{1960, 2000}},
		{MaxAge: &age},
		{MaxAge: &age, AllowUnrated: true},
		{MaxAge: &young, AllowUnrated: true, Genres: []string{"Animation", "Children"}},
		{Kinds: []string{"movies"}},
		{Kinds: []string{"discs"}},
		{Kinds: []string{"episodes", "discs"}},
		{Shows: []int64{1, 2, 3}},
		{Collections: []int64{col}}, // commercials too, when the owner put them there
		{Networks: []string{"Network 7"}, Genres: []string{"Drama", "Crime"}, YearFrom: 1980, YearTo: 1989},
	}
	list, err := s.Suggest(ctx)
	if err != nil {
		t.Fatal(err)
	}
	if len(list) < 40 {
		t.Fatalf("%d suggestions; the library should fill many more", len(list))
	}
	for _, sg := range list {
		rules = append(rules, sg.Definition.Rules)
		for _, b := range sg.Definition.Blocks {
			if b.Rules != nil {
				rules = append(rules, *b.Rules)
			}
		}
		want, err := s.Stats(ctx, sg.Definition.Rules)
		if err != nil {
			t.Fatal(err)
		}
		if !sameStats(sg.Stats, want) {
			t.Errorf("suggestion %s: %+v, the database counts %+v", sg.Key, sg.Stats, want)
		}
	}
	for i, r := range rules {
		if !ix.covers(r) {
			if i < 18 {
				t.Errorf("rules %d (%+v) should be counted from the index", i, r)
			}
			continue
		}
		want, err := s.Stats(ctx, r)
		if err != nil {
			t.Fatal(err)
		}
		if got := ix.stats(r); !sameStats(got, want) {
			t.Errorf("rules %d (%+v): the index counts %+v, the database %+v", i, r, got, want)
		}
	}
	// What the index can't answer goes to the database.
	for _, r := range []Rules{{Ratings: []string{"PG"}}, {Search: "x"}, {Genres: []string{"50%"}}, {Libraries: []int64{1}}} {
		if ix.covers(r) {
			t.Errorf("%+v can't be counted from the index", r)
		}
	}
}

func sameStats(a, b PoolStats) bool {
	return a.Titles == b.Titles && a.Shows == b.Shows && math.Abs(a.Seconds-b.Seconds) < 0.5
}

// Suggestions are kept while nothing they come from changes, and made again
// the moment anything does, whoever changed it and however.
func TestSuggestionsFollowTheLibrary(t *testing.T) {
	s := bigLibrary(t, 30, 10, 100)
	ctx := context.Background()
	names := func() map[string]PoolStats {
		list, err := s.Suggest(ctx)
		if err != nil {
			t.Fatal(err)
		}
		out := map[string]PoolStats{}
		for _, sg := range list {
			out[sg.Key] = sg.Stats
		}
		return out
	}
	first := names()
	s.sug.mu.Lock()
	kept := &s.sug.list[0]
	s.sug.mu.Unlock()
	names()
	s.sug.mu.Lock()
	same := &s.sug.list[0] == kept
	s.sug.mu.Unlock()
	if !same {
		t.Error("nothing changed, yet the suggestions were made again")
	}
	if _, ok := first["network:Network 3"]; !ok {
		t.Fatal("no channel for Network 3")
	}
	// A network fact filled in, not touching updated_at.
	if _, err := s.DB.ExecContext(ctx, `UPDATE shows SET network = 'Network 99' WHERE network = 'Network 3'`); err != nil {
		t.Fatal(err)
	}
	second := names()
	if _, ok := second["network:Network 3"]; ok {
		t.Error("a network nobody has any more is still suggested")
	}
	if _, ok := second["network:Network 99"]; !ok {
		t.Error("the new network isn't suggested")
	}
	// A title gone missing.
	before := second["classic:movies"].Titles
	if _, err := s.DB.ExecContext(ctx, `UPDATE items SET missing = 1 WHERE id = (SELECT MIN(id) FROM items WHERE show_id IS NULL AND kind = 'video')`); err != nil {
		t.Fatal(err)
	}
	if got := names()["classic:movies"].Titles; got != before-1 {
		t.Errorf("the film channel has %d titles after one went missing, want %d", got, before-1)
	}
	// A channel made from one: marked as there, without making them again.
	list, _ := s.Suggest(ctx)
	if err := s.Create(ctx, &Channel{Name: list[0].Name, Definition: list[0].Definition}, 0); err != nil {
		t.Fatal(err)
	}
	list, _ = s.Suggest(ctx)
	if !list[0].Exists {
		t.Errorf("%s was added, but isn't marked as there", list[0].Name)
	}
}
