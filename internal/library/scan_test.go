// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package library

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/db/dbtest"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
)

func scanFixture(t *testing.T) (*Scanner, *Library, string) {
	t.Helper()
	d, err := dbtest.Open(t.TempDir())
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })
	root := filepath.Join(t.TempDir(), "music")
	if err := os.MkdirAll(root, 0o755); err != nil {
		t.Fatal(err)
	}
	st := &Store{DB: d}
	lib, err := st.CreateLibrary(context.Background(), "Music", "music", []string{root})
	if err != nil {
		t.Fatal(err)
	}
	s := &Scanner{Store: st, ImagesDir: t.TempDir(), Tools: &ffmpeg.Tools{}, Log: slog.New(slog.NewTextHandler(io.Discard, nil))}
	return s, lib, root
}

func visible(t *testing.T, s *Scanner, lib int64) map[string]*Item {
	t.Helper()
	items, _, err := s.Store.Items(context.Background(), ItemQuery{LibraryID: lib})
	if err != nil {
		t.Fatal(err)
	}
	out := map[string]*Item{}
	for _, it := range items {
		out[filepath.Base(it.Path)] = it
	}
	return out
}

// A drive that is away is not the same as every file having been deleted: its
// items stay, and when it is back nothing has been lost.
func TestLibraryFolderAwayKeepsItems(t *testing.T) {
	s, lib, root := scanFixture(t)
	ctx := context.Background()
	write := func(name string) {
		if err := os.WriteFile(filepath.Join(root, name), []byte("\xFF\xD8\xFF"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	write("one.mp3")
	write("two.mp3")
	if err := s.scan(ctx, lib.ID); err != nil {
		t.Fatal(err)
	}
	got := visible(t, s, lib.ID)
	if len(got) != 2 {
		t.Fatalf("found %d songs", len(got))
	}
	// Someone edits a title by hand.
	one := got["one.mp3"]
	one.Title = "My Title"
	if err := s.Store.UpdateItem(ctx, one); err != nil {
		t.Fatal(err)
	}

	// The folder goes away.
	away := root + "-away"
	if err := os.Rename(root, away); err != nil {
		t.Fatal(err)
	}
	if err := s.scan(ctx, lib.ID); err != nil {
		t.Fatal(err)
	}
	if n := len(visible(t, s, lib.ID)); n != 2 {
		t.Fatalf("%d songs left while the folder is away", n)
	}
	// Mounted again, but empty: an unmounted mount point looks like this.
	if err := os.MkdirAll(root, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := s.scan(ctx, lib.ID); err != nil {
		t.Fatal(err)
	}
	if n := len(visible(t, s, lib.ID)); n != 2 {
		t.Fatalf("%d songs left under an empty mount point", n)
	}
	if err := os.Remove(root); err != nil {
		t.Fatal(err)
	}
	if err := os.Rename(away, root); err != nil {
		t.Fatal(err)
	}

	// A file really deleted is hidden; put back unchanged, it returns with its
	// edit, and without being read again.
	saved, err := os.ReadFile(filepath.Join(root, "one.mp3"))
	if err != nil {
		t.Fatal(err)
	}
	st, err := os.Stat(filepath.Join(root, "one.mp3"))
	if err != nil {
		t.Fatal(err)
	}
	if err := os.Remove(filepath.Join(root, "one.mp3")); err != nil {
		t.Fatal(err)
	}
	if err := s.scan(ctx, lib.ID); err != nil {
		t.Fatal(err)
	}
	got = visible(t, s, lib.ID)
	if len(got) != 1 || got["two.mp3"] == nil {
		t.Fatalf("after deleting a file: %v", got)
	}
	if err := os.WriteFile(filepath.Join(root, "one.mp3"), saved, 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.Chtimes(filepath.Join(root, "one.mp3"), st.ModTime(), st.ModTime()); err != nil {
		t.Fatal(err)
	}
	if err := s.scan(ctx, lib.ID); err != nil {
		t.Fatal(err)
	}
	got = visible(t, s, lib.ID)
	if got["one.mp3"] == nil || got["one.mp3"].Title != "My Title" {
		t.Fatalf("the file came back without its edit: %+v", got["one.mp3"])
	}
}

// A scan that changes nothing leaves a show alone: the address of its pictures
// carries the time it last changed, and browsers would fetch them all again.
func TestUnchangedShowIsNotSavedAgain(t *testing.T) {
	s, _, _ := scanFixture(t)
	ctx := context.Background()
	lib, err := s.Store.CreateLibrary(ctx, "TV", "shows", []string{"/t"})
	if err != nil {
		t.Fatal(err)
	}
	sh := &Show{LibraryID: lib.ID, Path: "/t/a", Title: "A", Overview: "x", Genres: []string{"Drama"}}
	if err := s.Store.UpsertShow(ctx, sh); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Store.DB.ExecContext(ctx, `UPDATE shows SET updated_at = 1 WHERE id = ?`, sh.ID); err != nil {
		t.Fatal(err)
	}
	loaded, err := s.Store.Show(ctx, sh.ID, 0)
	if err != nil {
		t.Fatal(err)
	}
	before := *loaded
	if err := s.saveShow(ctx, loaded, &before); err != nil {
		t.Fatal(err)
	}
	if again, _ := s.Store.Show(ctx, sh.ID, 0); again.UpdatedAt != 1 {
		t.Fatal("an unchanged show was written")
	}
	loaded.Overview = "changed"
	if err := s.saveShow(ctx, loaded, &before); err != nil {
		t.Fatal(err)
	}
	if again, _ := s.Store.Show(ctx, sh.ID, 0); again.UpdatedAt == 1 {
		t.Fatal("a changed show was not written")
	}
}

// A walk that fails on a fault of the server's own must still answer: the scan waits for it,
// holding its turn at the disk, which every other scan and a backup wait for in their turn.
func TestPanickingWalkEndsTheWait(t *testing.T) {
	done := make(chan error, 1)
	go func() {
		_, err := findUnlessCancelled(context.Background(), func(string, walkStep) ([]candidate, error) {
			var st os.FileInfo
			_ = st.ModTime() // what a folder gone mid-walk did
			return nil, nil
		}, t.TempDir(), func() bool { return false }, func() error { return nil })
		done <- err
	}()
	select {
	case err := <-done:
		if !errors.Is(err, errWalkStopped) {
			t.Fatalf("err = %v, want errWalkStopped", err)
		}
	case <-time.After(10 * time.Second):
		t.Fatal("the walk panicked and nobody was told")
	}
}

// A scan that panics ends as failed: its activity entry mustn't show it running for ever.
func TestPanickingScanIsAnError(t *testing.T) {
	err := scanGuarded(func() error { panic("boom") })
	if err == nil || !strings.Contains(err.Error(), "boom") {
		t.Fatalf("err = %v", err)
	}
}

// A folder that's gone between being listed and being looked at has no time, not a crash.
func TestEntryGoneSinceListing(t *testing.T) {
	dir := t.TempDir()
	if err := os.Mkdir(filepath.Join(dir, "x"), 0o755); err != nil {
		t.Fatal(err)
	}
	entries, err := os.ReadDir(dir)
	if err != nil || len(entries) != 1 {
		t.Fatal(entries, err)
	}
	if err := os.Remove(filepath.Join(dir, "x")); err != nil {
		t.Fatal(err)
	}
	_ = entryMTime(entries[0]) // 0 where Info reads the folder again, its time where the listing held it
}

// Pausing a scan while it walks a big folder takes effect at the next file, not once the
// whole folder has been walked, and cancelling a paused walk lets it go.
func TestPauseStopsTheWalkAtTheNextFile(t *testing.T) {
	var wanted atomic.Bool
	wanted.Store(true)
	var reached atomic.Int32
	find := func(root string, step walkStep) ([]candidate, error) {
		for range 3 {
			if err := step.next(); err != nil {
				return nil, err
			}
			reached.Add(1)
		}
		return []candidate{{path: filepath.Join(root, "a.mkv")}}, nil
	}
	paused, release := make(chan struct{}), make(chan struct{})
	pause := func() error {
		wanted.Store(false)
		close(paused)
		<-release
		return nil
	}
	type result struct {
		c   []candidate
		err error
	}
	done := make(chan result, 1)
	go func() {
		c, err := findUnlessCancelled(context.Background(), find, "root", wanted.Load, pause)
		done <- result{c, err}
	}()
	select {
	case <-paused:
	case <-time.After(5 * time.Second):
		t.Fatal("the walk never paused")
	}
	if n := reached.Load(); n != 0 {
		t.Fatalf("the walk went on past %d files while paused", n)
	}
	close(release)
	got := <-done
	if got.err != nil || len(got.c) != 1 || reached.Load() != 3 {
		t.Fatalf("after resuming, the walk finishes: %+v, %d files", got, reached.Load())
	}

	ctx, cancel := context.WithCancel(context.Background())
	wanted.Store(true)
	go func() {
		c, err := findUnlessCancelled(ctx, find, "root", wanted.Load, func() error { <-ctx.Done(); return ctx.Err() })
		done <- result{c, err}
	}()
	time.Sleep(20 * time.Millisecond)
	cancel()
	select {
	case got := <-done:
		if !errors.Is(got.err, context.Canceled) || got.c != nil {
			t.Fatalf("cancelled while paused: %+v", got)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("cancelling a paused walk didn't let it go")
	}
}
