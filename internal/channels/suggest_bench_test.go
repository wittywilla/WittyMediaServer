// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package channels

import (
	"context"
	"fmt"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/db/dbtest"
	"github.com/wittywilla/wittymediaserver/internal/library"
)

// bigLibrary makes a library the size of a large home server: shows on many
// networks across the decades, and films from many studios. Every name is made up.
func bigLibrary(tb testing.TB, shows, episodes, films int) *Store {
	tb.Helper()
	d, err := dbtest.Open(tb.TempDir())
	if err != nil {
		tb.Fatal(err)
	}
	tb.Cleanup(func() { d.Close() })
	ctx := context.Background()
	ls := &library.Store{DB: d}
	tv, err := ls.CreateLibrary(ctx, "TV", "shows", []string{"/tv"})
	if err != nil {
		tb.Fatal(err)
	}
	mv, err := ls.CreateLibrary(ctx, "Films", "movies", []string{"/films"})
	if err != nil {
		tb.Fatal(err)
	}
	ads, err := ls.CreateLibrary(ctx, "Ads", library.CommercialsType, []string{"/ads"})
	if err != nil {
		tb.Fatal(err)
	}
	genres := []string{"Comedy", "Drama", "Crime", "Animation", "Children", "Family", "Science Fiction", "Horror", "Talk Show", "Game Show", "Reality", "Mystery", "Action", "Thriller", "Documentary", "Western"}
	// Some titles have no age: a channel for children takes them only when asked to.
	age := func(n int) any {
		if n%5 == 0 {
			return nil
		}
		return 4 + n%14
	}
	days := []string{"Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"}
	tx, err := d.BeginTx(ctx, nil)
	if err != nil {
		tb.Fatal(err)
	}
	for s := 0; s < shows; s++ {
		year := 1955 + (s*7)%65
		res, err := tx.ExecContext(ctx, `INSERT INTO shows(library_id, path, title, sort_title, year, genres, network, air_days, air_time, added_at, updated_at)
			VALUES(?, ?, ?, ?, ?, ?, ?, ?, ?, 1, 1)`, tv.ID, fmt.Sprintf("/tv/show%d", s), fmt.Sprintf("Show %d", s), fmt.Sprintf("Show %05d", s), year,
			genres[s%len(genres)]+"|"+genres[(s/3)%len(genres)], fmt.Sprintf("Network %d", s%40), days[s%7], fmt.Sprintf("%02d:%02d", 6+s%17, (s%2)*30))
		if err != nil {
			tb.Fatal(err)
		}
		id, _ := res.LastInsertId()
		for e := 0; e < episodes; e++ {
			if _, err := tx.ExecContext(ctx, `INSERT INTO items(library_id, kind, path, title, sort_title, runtime_sec, show_id, season, episode, aired, added_at, updated_at, min_age)
				VALUES(?, 'video', ?, ?, ?, ?, ?, ?, ?, ?, 1, 1, ?)`, tv.ID, fmt.Sprintf("/tv/show%d/%d.mkv", s, e), fmt.Sprintf("Episode %d", e), fmt.Sprintf("Episode %04d", e),
				1320+(s%3)*1320, id, (1+e/20)*min(1, (e+1)%25), 1+e%20, fmt.Sprintf("%d-05-01", year+e/20), age(s)); err != nil {
				tb.Fatal(err)
			}
		}
	}
	for f := 0; f < films; f++ {
		studio := fmt.Sprintf("Studio %d", f%80)
		res, err := tx.ExecContext(ctx, `INSERT INTO items(library_id, kind, path, title, sort_title, runtime_sec, year, genres, studio, added_at, updated_at, min_age)
			VALUES(?, 'video', ?, ?, ?, 5400, ?, ?, ?, 1, 1, ?)`, mv.ID, fmt.Sprintf("/films/%d.mkv", f), fmt.Sprintf("Film %d", f), fmt.Sprintf("Film %05d", f),
			1940+f%85, genres[f%len(genres)]+"|"+genres[(f/5)%len(genres)], studio, age(f))
		if err != nil {
			tb.Fatal(err)
		}
		id, _ := res.LastInsertId()
		// A second studio, as co-productions have.
		if _, err := tx.ExecContext(ctx, `INSERT INTO title_brands(kind, key, name, library_id, item_id) VALUES('studio', ?, ?, ?, ?)`,
			fmt.Sprintf("studio %d", (f+7)%80), fmt.Sprintf("Studio %d", (f+7)%80), mv.ID, id); err != nil {
			tb.Fatal(err)
		}
	}
	// Commercials, a disc that can't play, and a collection of the owner's.
	for c := 0; c < 50; c++ {
		if _, err := tx.ExecContext(ctx, `INSERT INTO items(library_id, kind, path, title, sort_title, runtime_sec, year, genres, studio, added_at, updated_at)
			VALUES(?, 'video', ?, 'Ad', 'Ad', 30, 1990, 'Comedy', 'Studio 1', 1, 1)`, ads.ID, fmt.Sprintf("/ads/%d.mp4", c)); err != nil {
			tb.Fatal(err)
		}
	}
	if _, err := tx.ExecContext(ctx, `INSERT INTO items(library_id, kind, path, title, sort_title, runtime_sec, year, genres, studio, disc_json, added_at, updated_at)
		VALUES(?, 'dvd-iso', '/films/locked.iso', 'Locked', 'Locked', 5400, 1999, 'Comedy', 'Studio 1', '{"scrambled":true}', 1, 1),
		(?, 'dvd-iso', '/films/open.iso', 'Open', 'Open', 5400, 1999, 'Comedy', 'Studio 1', '{}', 1, 1)`, mv.ID, mv.ID); err != nil {
		tb.Fatal(err)
	}
	res, err := tx.ExecContext(ctx, `INSERT INTO users(name, password_hash, created_at) VALUES('owner', '', 1)`)
	if err != nil {
		tb.Fatal(err)
	}
	owner, _ := res.LastInsertId()
	res, err = tx.ExecContext(ctx, `INSERT INTO collections(owner_id, name, kind, created_at, updated_at) VALUES(?, 'Favourites', 'manual', 1, 1)`, owner)
	if err != nil {
		tb.Fatal(err)
	}
	col, _ := res.LastInsertId()
	if _, err := tx.ExecContext(ctx, `INSERT INTO collection_items(collection_id, item_id, added_at) SELECT ?, id, 1 FROM items WHERE library_id IN (?, ?) AND id % 97 = 0`, col, mv.ID, ads.ID); err != nil {
		tb.Fatal(err)
	}
	if _, err := tx.ExecContext(ctx, `INSERT INTO collection_shows(collection_id, show_id, added_at) SELECT ?, id, 1 FROM shows WHERE id % 31 = 0`, col); err != nil {
		tb.Fatal(err)
	}
	if err := tx.Commit(); err != nil {
		tb.Fatal(err)
	}
	return &Store{DB: d, Loc: time.UTC}
}

// BenchmarkSuggest: the suggestions for a large library (20,000 episodes of 400
// shows on 40 networks, 6,000 films from 80 studios), made from nothing. Before
// the library was read once for them, this took half a minute.
func BenchmarkSuggest(b *testing.B) {
	s := bigLibrary(b, 400, 50, 6000)
	ctx := context.Background()
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		s.forgetSuggestions() // nothing kept from before
		if _, err := s.Suggest(ctx); err != nil {
			b.Fatal(err)
		}
	}
}

// BenchmarkSuggestUnchanged: asked again with nothing changed, as each visit to
// the channels page does.
func BenchmarkSuggestUnchanged(b *testing.B) {
	s := bigLibrary(b, 400, 50, 6000)
	ctx := context.Background()
	if _, err := s.Suggest(ctx); err != nil {
		b.Fatal(err)
	}
	b.ResetTimer()
	for i := 0; i < b.N; i++ {
		if _, err := s.Suggest(ctx); err != nil {
			b.Fatal(err)
		}
	}
}

func (s *Store) forgetSuggestions() {
	s.sug.mu.Lock()
	s.sug.list = nil
	s.sug.mu.Unlock()
}
