// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package livetv

import (
	"context"
	"errors"
	"log/slog"
	"sync/atomic"
	"testing"
	"time"

	wittytuner "github.com/wittywilla/wittymediaserver/internal/tuner"
)

// Cancelling one airing of a series recording stays cancelled: the next look at the guide (every
// few minutes, and whenever the rule is changed) put it straight back.
func TestCancelledAiringOfASeriesStaysCancelled(t *testing.T) {
	m, f := testManager(t)
	srv := iptvServer(t)
	_, ch := addIPTV(t, f, srv)
	ctx := context.Background()
	future := time.Now().Add(2 * time.Hour).Unix()
	key := ch[0].GuideKey()
	for i := int64(0); i < 2; i++ {
		s := future + i*7200
		if _, err := m.DB.Exec(`INSERT INTO epg_programmes(channel, start, stop, title) VALUES(?,?,?,?)`, key, s, s+1800, "Weekly"); err != nil {
			t.Fatal(err)
		}
	}
	rule, err := m.AddRule(ctx, ch[0].ID, 1, "weekly")
	if err != nil {
		t.Fatal(err)
	}
	m.applyRules(ctx)
	list, _ := m.Recordings(ctx)
	if len(list) != 2 {
		t.Fatalf("%+v", list)
	}
	gone := list[0].Start
	if err := m.CancelRecording(ctx, list[0].ID, false); err != nil {
		t.Fatal(err)
	}
	m.applyRules(ctx)
	list, _ = m.Recordings(ctx)
	if len(list) != 1 || list[0].Start == gone {
		t.Fatalf("the cancelled airing is back: %+v", list)
	}
	// Changing the rule schedules its airings afresh, without the one cancelled.
	if err := m.UpdateRule(ctx, rule.ID, RuleOptions{PadAfter: 5}); err != nil {
		t.Fatal(err)
	}
	m.applyRules(ctx)
	if list, _ = m.Recordings(ctx); len(list) != 1 || list[0].Start == gone {
		t.Fatalf("after a change to the rule: %+v", list)
	}
	// It can still be asked for by hand.
	if _, err := m.Schedule(ctx, ch[0].ID, 1, "Weekly", "", gone, gone+1800); err != nil {
		t.Errorf("recording it after all: %v", err)
	}
	// Nothing of the rule outlives it.
	if err := m.DeleteRule(ctx, rule.ID); err != nil {
		t.Fatal(err)
	}
	var left int
	_ = m.DB.QueryRow(`SELECT COUNT(*) FROM recordings WHERE rule_id = ?`, rule.ID).Scan(&left)
	if left != 0 {
		t.Errorf("%d rows of a removed rule are left", left)
	}
}

// Two programmes of one guide that overlap by a few minutes are both in the guide: the later one
// took the earlier one's place, leaving a hole a series recording then never filled.
func TestOverlappingGuideEntriesAreBothKept(t *testing.T) {
	m, f := testManager(t)
	_, ch := addIPTV(t, f, iptvServer(t))
	ctx := context.Background()
	at := time.Now().Add(time.Hour).Truncate(time.Hour).Unix()
	key := ch[0].GuideKey()
	for _, p := range []struct {
		start, stop int64
		title       string
	}{{at, at + 3900, "A"}, {at + 3600, at + 7200, "B"}} {
		if _, err := m.DB.Exec(`INSERT INTO epg_programmes(channel, start, stop, title, source) VALUES(?,?,?,?,'xmltv:1')`, key, p.start, p.stop, p.title); err != nil {
			t.Fatal(err)
		}
	}
	got, err := m.Guide(ctx, ch[0], time.Unix(at, 0), time.Unix(at+7200, 0))
	if err != nil {
		t.Fatal(err)
	}
	if len(got) != 2 || got[0].Title != "A" || got[1].Title != "B" {
		t.Fatalf("the guide: %+v", got)
	}
	if got[0].End > got[1].Start {
		t.Errorf("A runs to %d, past B's start at %d", got[0].End, got[1].Start)
	}
}

// While WittyTuner can't be asked (it is restarting, or off), a playing stream is looked at again
// now and then, not a thousand times a second.
func TestWatchWaitsBetweenLooksThatFail(t *testing.T) {
	var calls atomic.Int64
	o := &Opened{Stream: &wittytuner.Stream{}, Channel: &Channel{Name: "Live"}, refused: make(chan struct{})}
	o.note = func(string) {}
	o.Stream.Recheck = func(context.Context) (string, time.Duration, error) {
		calls.Add(1)
		return "", 0, errors.New("WittyTuner isn't answering")
	}
	ctx, cancel := context.WithTimeout(context.Background(), 300*time.Millisecond)
	defer cancel()
	o.watch(ctx, slog.New(slog.DiscardHandler))
	if n := calls.Load(); n > 3 {
		t.Errorf("asked %d times in 300 ms", n)
	}
}
