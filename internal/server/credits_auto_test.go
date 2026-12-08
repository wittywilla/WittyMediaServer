// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"fmt"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/introdetect"
	"github.com/wittywilla/wittymediaserver/internal/library"
	"github.com/wittywilla/wittymediaserver/internal/mediaextras"
	"github.com/wittywilla/wittymediaserver/internal/tasks"
)

// After a scan, a library's episodes are listened to once, in the background, and the
// next scan leaves them alone.
func TestFindCreditsAfterScan(t *testing.T) {
	ts := newTestServer(t)
	f := newIntroFixture(t, ts, ".mkv", func(int) []byte { return []byte("not really video") })
	theme := tune(1, 25, introdetect.SampleRate)
	heard := 0
	introDetectPCM = func(_ context.Context, _ *Server, it *library.Item, tail bool) ([]byte, error) {
		if tail {
			return nil, fmt.Errorf("no tail")
		}
		heard++
		i := *it.Episode - 1
		return s16(chatter(int64(100+i), f.before[i], introdetect.SampleRate), theme, chatter(int64(200+i), 30, introdetect.SampleRate)), nil
	}
	t.Cleanup(func() { introDetectPCM = nil })
	lib := f.eps[0].LibraryID
	ctx := context.Background()
	if shows, err := ts.Store.ShowsToListen(ctx, lib); err != nil || len(shows) != 1 || shows[0] != f.show.ID {
		t.Fatalf("before: %v %v", shows, err)
	}
	ts.findCreditsAfterScan(lib)
	done := func() bool {
		ts.credits.mu.Lock()
		defer ts.credits.mu.Unlock()
		return !ts.credits.running
	}
	for deadline := time.Now().Add(60 * time.Second); !done(); time.Sleep(20 * time.Millisecond) {
		if time.Now().After(deadline) {
			t.Fatal("the search never finished")
		}
	}
	var found bool
	for _, tk := range decode[TaskList](t, ts.do(t, "GET", "/api/system/tasks", f.admin, nil)).Recent {
		if tk.Type == tasks.TypeIntro && tk.State == tasks.Done && tk.Done == 3 {
			found = true
		}
	}
	if !found {
		t.Error("no finished task for the search")
	}
	f.check(t)
	if shows, err := ts.Store.ShowsToListen(ctx, lib); err != nil || len(shows) != 0 {
		t.Fatalf("after: %v %v", shows, err)
	}
	// The next scan has nothing to listen to; turned off, nothing is even looked for.
	before := heard
	ts.findCreditsAfterScan(lib)
	for deadline := time.Now().Add(10 * time.Second); !done() && time.Now().Before(deadline); time.Sleep(20 * time.Millisecond) {
	}
	if heard != before {
		t.Errorf("episodes were listened to again: %d", heard-before)
	}
	if err := ts.DB.SetSetting(ctx, "tvFindCredits", "0"); err != nil {
		t.Fatal(err)
	}
	ts.findCreditsAfterScan(lib)
	if !done() {
		t.Error("turned off, a search started")
	}
}

// Episodes whose credits a person (or a file, or the scan) already gave aren't listened to.
func TestFindCreditsSkipsKnownCredits(t *testing.T) {
	ts := newTestServer(t)
	f := newIntroFixture(t, ts, ".mkv", func(int) []byte { return []byte("not really video") })
	ctx := context.Background()
	lib := f.eps[0].LibraryID
	for i, ep := range f.eps {
		if err := ts.Store.SetManualMarkers(ctx, ep.ID, &mediaextras.Markers{Credits: &mediaextras.Range{StartSec: 1200, EndSec: 1260}}); err != nil {
			t.Fatal(err)
		}
		shows, err := ts.Store.ShowsToListen(ctx, lib)
		if err != nil {
			t.Fatal(err)
		}
		if last := i == len(f.eps)-1; last != (len(shows) == 0) {
			t.Fatalf("credits known for %d of %d episodes: shows to listen to %v", i+1, len(f.eps), shows)
		}
	}
}
