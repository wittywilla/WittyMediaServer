// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"context"
	"database/sql"
	"encoding/binary"
	"encoding/json"
	"hash"
	"hash/fnv"
	"math"
	"strings"
	"sync"
	"sync/atomic"
)

// titleIndex is every playable title, read in one pass, so the suggestions can
// count hundreds of candidate channels without asking the database each time.
// Asking it per candidate read the whole items table hundreds of times: half a
// minute on a large library.
//
// It answers only the rules the suggestions use, exactly as Rules.where would;
// TestTitleIndexMatchesSQL holds the two together.
type titleIndex struct {
	titles []titleFact
	// Collections' members: titles, and shows with all their episodes.
	colItems map[int64]map[int64]bool
	colShows map[int64]map[int64]bool
	// Titles by network (a show's, or a film's own studio): most candidates
	// are a network's, and need only look at its own.
	byNetwork map[string][]int
	// sum is everything the suggestions are made from, hashed: the same sum,
	// the same suggestions.
	sum uint64
}

// suggestCache keeps the last suggestions with the sum of what they came from.
type suggestCache struct {
	mu      sync.Mutex
	sum     uint64
	list    []Suggestion
	warming atomic.Bool
}

// WarmSuggestions makes the suggestions ahead of the channels page, after a
// scan, so the page has them at once. One at a time: a page asking meanwhile
// makes its own, and whatever changed since is seen then.
func (s *Store) WarmSuggestions(ctx context.Context) error {
	if !s.sug.warming.CompareAndSwap(false, true) {
		return nil
	}
	defer s.sug.warming.Store(false)
	_, err := s.Suggest(ctx)
	return err
}

// summer hashes values without formatting them.
type summer struct {
	h   hash.Hash64
	buf [8]byte
}

func (h *summer) num(v int64) {
	binary.LittleEndian.PutUint64(h.buf[:], uint64(v))
	h.h.Write(h.buf[:])
}

func (h *summer) str(v string) {
	h.num(int64(len(v)))
	h.h.Write([]byte(v))
}

func (h *summer) null(v sql.NullInt64) {
	if !v.Valid {
		h.num(math.MinInt64)
		return
	}
	h.num(v.Int64)
}

func (h *summer) flag(v bool) {
	if v {
		h.num(1)
	} else {
		h.num(0)
	}
}

type titleFact struct {
	id, show   int64 // show 0: a film or a disc
	video      bool  // kind 'video', not a disc
	year       int
	hasYear    bool
	genres     []string // the title's and its show's, folded
	network    string   // the show's, folded
	studio     string   // the title's own, folded
	studios    []string // its own and every other one named for it, folded
	age        int
	hasAge     bool
	special    bool // season 0 of a show
	seconds    float64
	commercial bool
}

// fold is SQLite's NOCASE and LIKE: ASCII letters only.
func fold(s string) string {
	for i := 0; i < len(s); i++ {
		if c := s[i]; c >= 'A' && c <= 'Z' {
			b := []byte(s)
			for j := i; j < len(b); j++ {
				if c := b[j]; c >= 'A' && c <= 'Z' {
					b[j] = c + 'a' - 'A'
				}
			}
			return string(b)
		}
	}
	return s
}

func (s *Store) loadTitleIndex(ctx context.Context) (*titleIndex, error) {
	h := &summer{h: fnv.New64a()}
	ix := &titleIndex{colItems: map[int64]map[int64]bool{}, colShows: map[int64]map[int64]bool{}, byNetwork: map[string][]int{}}
	// each runs a query and hands every row to scan.
	each := func(q string, scan func(*sql.Rows) error) error {
		rows, err := s.DB.QueryContext(ctx, q)
		if err != nil {
			return err
		}
		defer rows.Close()
		for rows.Next() {
			if err := scan(rows); err != nil {
				return err
			}
		}
		return rows.Err()
	}
	brands := map[int64][]string{}
	if err := each(`SELECT item_id, name FROM title_brands WHERE kind = 'studio' AND item_id IS NOT NULL`, func(rows *sql.Rows) error {
		var id int64
		var name string
		if err := rows.Scan(&id, &name); err != nil {
			return err
		}
		h.num(id)
		h.str(name)
		brands[id] = append(brands[id], fold(name))
		return nil
	}); err != nil {
		return nil, err
	}
	// Every title that is there, playable or not: the networks' and genres' own
	// counts look at more than what a channel can play, and the sum must too.
	lists := map[string][]string{} // genre lists repeat, every episode carrying its show's: fold each once
	if err := each(`SELECT i.id, IFNULL(i.show_id, 0), i.kind = 'video', `+yearExpr+`, IFNULL(i.genres, ''), IFNULL(s.genres, ''),
		IFNULL(s.network, ''), IFNULL(i.studio, ''), COALESCE(i.min_age, s.min_age), i.season,
		IFNULL(i.runtime_sec, 0), NOT (`+notCommercial+`), `+playable+`
		FROM items i LEFT JOIN shows s ON s.id = i.show_id WHERE i.missing = 0`, func(rows *sql.Rows) error {
		var t titleFact
		var year, age, season sql.NullInt64
		var ig, sg, studio string
		var ok bool
		if err := rows.Scan(&t.id, &t.show, &t.video, &year, &ig, &sg, &t.network, &studio, &age, &season, &t.seconds, &t.commercial, &ok); err != nil {
			return err
		}
		h.num(t.id)
		h.num(t.show)
		h.flag(t.video)
		h.null(year)
		h.str(ig)
		h.str(sg)
		h.str(t.network)
		h.str(studio)
		h.null(age)
		h.null(season)
		h.num(int64(math.Float64bits(t.seconds)))
		h.flag(t.commercial)
		h.flag(ok)
		if !ok {
			return nil
		}
		t.year, t.hasYear = int(year.Int64), year.Valid
		t.age, t.hasAge = int(age.Int64), age.Valid
		t.special = t.show != 0 && season.Valid && season.Int64 == 0
		t.network = fold(t.network)
		k := ig + "|" + sg
		g, seen := lists[k]
		if !seen {
			for _, x := range strings.Split(fold(k), "|") {
				if x != "" {
					g = append(g, x)
				}
			}
			lists[k] = g
		}
		t.genres = g
		if studio != "" {
			t.studio = fold(studio)
			t.studios = append(t.studios, t.studio)
		}
		t.studios = append(t.studios, brands[t.id]...)
		if have := t.networkName(); have != "" {
			ix.byNetwork[have] = append(ix.byNetwork[have], len(ix.titles))
		}
		ix.titles = append(ix.titles, t)
		return nil
	}); err != nil {
		return nil, err
	}
	members := func(to map[int64]map[int64]bool) func(*sql.Rows) error {
		return func(rows *sql.Rows) error {
			var c, id int64
			if err := rows.Scan(&c, &id); err != nil {
				return err
			}
			h.num(c)
			h.num(id)
			if to[c] == nil {
				to[c] = map[int64]bool{}
			}
			to[c][id] = true
			return nil
		}
	}
	if err := each(`SELECT collection_id, item_id FROM collection_items`, members(ix.colItems)); err != nil {
		return nil, err
	}
	if err := each(`SELECT collection_id, show_id FROM collection_shows`, members(ix.colShows)); err != nil {
		return nil, err
	}
	// What else a suggestion shows: shows' names, networks and slots, and collections' names.
	if err := each(`SELECT id, IFNULL(title, ''), IFNULL(sort_title, ''), IFNULL(network, ''), IFNULL(air_days, ''), IFNULL(air_time, ''), missing FROM shows`, func(rows *sql.Rows) error {
		var id int64
		var title, sort, network, days, at string
		var missing bool
		if err := rows.Scan(&id, &title, &sort, &network, &days, &at, &missing); err != nil {
			return err
		}
		h.num(id)
		for _, v := range []string{title, sort, network, days, at} {
			h.str(v)
		}
		h.flag(missing)
		return nil
	}); err != nil {
		return nil, err
	}
	if err := each(`SELECT id, IFNULL(name, ''), IFNULL(kind, '') FROM collections`, func(rows *sql.Rows) error {
		var id int64
		var name, kind string
		if err := rows.Scan(&id, &name, &kind); err != nil {
			return err
		}
		h.num(id)
		h.str(name)
		h.str(kind)
		return nil
	}); err != nil {
		return nil, err
	}
	ix.sum = h.h.Sum64()
	return ix, nil
}

// covers: the index can count these rules. Anything else is asked of the database.
func (ix *titleIndex) covers(r Rules) bool {
	for _, g := range r.Genres {
		if strings.ContainsAny(g, "%_|") { // LIKE's wildcards, or a list's separator
			return false
		}
	}
	c := r
	c.Kinds, c.Genres, c.Networks, c.Studios, c.Decades, c.Shows, c.Collections = nil, nil, nil, nil, nil, nil, nil
	c.YearFrom, c.YearTo, c.MaxAge, c.AllowUnrated = 0, 0, nil, false
	b, err := json.Marshal(c)
	return err == nil && string(b) == "{}"
}

// folded rules, matched against every title.
type indexRules struct {
	r                         Rules
	genres, networks, studios []string
	kinds                     map[string]bool
	shows                     map[int64]bool
}

func anyIn(have []string, want []string) bool {
	for _, w := range want {
		for _, h := range have {
			if h == w {
				return true
			}
		}
	}
	return false
}

func foldAll(v []string) []string {
	out := make([]string, len(v))
	for i, x := range v {
		out[i] = fold(x)
	}
	return out
}

// stats counts what the rules choose; covers must have said yes.
func (ix *titleIndex) stats(r Rules) PoolStats {
	q := indexRules{r: r, genres: foldAll(r.Genres), networks: foldAll(r.Networks), studios: foldAll(r.Studios)}
	if len(r.Kinds) > 0 {
		q.kinds = map[string]bool{}
		for _, k := range r.Kinds {
			q.kinds[k] = true
		}
	}
	if len(r.Shows) > 0 {
		q.shows = map[int64]bool{}
		for _, id := range r.Shows {
			q.shows[id] = true
		}
	}
	var st PoolStats
	shows := map[int64]bool{}
	count := func(t *titleFact) {
		if !ix.match(&q, t) {
			return
		}
		st.Titles++
		st.Seconds += t.seconds
		if t.show != 0 {
			shows[t.show] = true
		}
	}
	if len(q.networks) > 0 {
		// A title has one network, so only those networks' titles can match.
		seen := map[string]bool{}
		for _, n := range q.networks {
			if !seen[n] {
				seen[n] = true
				for _, i := range ix.byNetwork[n] {
					count(&ix.titles[i])
				}
			}
		}
	} else {
		for i := range ix.titles {
			count(&ix.titles[i])
		}
	}
	st.Shows = len(shows)
	return st
}

func (ix *titleIndex) match(q *indexRules, t *titleFact) bool {
	r := &q.r
	if t.special {
		return false
	}
	if len(r.Collections) == 0 && t.commercial {
		return false
	}
	if q.kinds != nil && !((q.kinds["episodes"] && t.show != 0) || (q.kinds["movies"] && t.show == 0 && t.video) || (q.kinds["discs"] && !t.video)) {
		return false
	}
	if len(q.genres) > 0 && !anyIn(t.genres, q.genres) {
		return false
	}
	if len(q.networks) > 0 {
		if have := t.networkName(); have == "" || !anyIn([]string{have}, q.networks) {
			return false
		}
	}
	if len(q.studios) > 0 && !anyIn(t.studios, q.studios) {
		return false
	}
	if r.YearFrom != 0 && !(t.hasYear && t.year >= r.YearFrom) {
		return false
	}
	if r.YearTo != 0 && !(t.hasYear && t.year <= r.YearTo) {
		return false
	}
	if len(r.Decades) > 0 {
		ok := false
		for _, d := range r.Decades {
			if t.hasYear && t.year >= d && t.year <= d+9 {
				ok = true
				break
			}
		}
		if !ok {
			return false
		}
	}
	if r.MaxAge != nil {
		if t.hasAge {
			if t.age > *r.MaxAge {
				return false
			}
		} else if !r.AllowUnrated {
			return false
		}
	}
	if q.shows != nil || len(r.Collections) > 0 {
		ok := t.show != 0 && q.shows[t.show]
		for _, c := range r.Collections {
			if ok {
				break
			}
			ok = ix.colItems[c][t.id] || (t.show != 0 && ix.colShows[c][t.show])
		}
		if !ok {
			return false
		}
	}
	return true
}

// networkName: a show's network, or a film's own studio (not the others named for it).
func (t *titleFact) networkName() string {
	if t.show == 0 {
		return t.studio
	}
	return t.network
}
