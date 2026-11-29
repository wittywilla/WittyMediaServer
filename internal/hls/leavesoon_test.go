// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hls

import (
	"testing"
	"time"
)

// A page going away says so (LeaveSoon), and that can reach the server after the next page of the same
// viewer has opened the same stream: a reload, or the same film again. The stream stops only when
// nothing asked for it in the moment after, and never while a request is waiting on it. Stopping it
// anyway cut the next page's conversion off part way (on one processor, 12 s with no picture).
func TestLeaveSoonSparesTheNextPage(t *testing.T) {
	defer func(g time.Duration) { goneGrace = g }(goneGrace)
	goneGrace = 50 * time.Millisecond
	m := testManager(t, 8)
	gone := func(id string, meanwhile func(*Session)) bool {
		s := m.Ensure(Spec{ID: id, Duration: 600, SegmentSec: 4})
		s.See("me")
		m.LeaveSoon(id, "me")
		if meanwhile != nil {
			meanwhile(s)
		}
		time.Sleep(4 * goneGrace)
		return m.Get(id) == nil
	}
	if !gone("v-closed", nil) {
		t.Fatal("a page that closed left its stream converting")
	}
	if gone("v-reloaded", func(s *Session) { time.Sleep(goneGrace / 5); s.See("me") }) {
		t.Fatal("the stream a reloaded page asked for again was stopped")
	}
	if gone("v-waiting", func(s *Session) { s.asking.Add(1) }) {
		t.Fatal("a stream with a request waiting on it was stopped")
	}
	// The same ID opened anew (the old one stopped by something else) is another stream: left alone.
	s := m.Ensure(Spec{ID: "v-anew", Duration: 600, SegmentSec: 4})
	s.See("me")
	m.LeaveSoon("v-anew", "me")
	m.Stop("v-anew")
	time.Sleep(goneGrace / 5)
	m.Ensure(Spec{ID: "v-anew", Duration: 600, SegmentSec: 4}).See("you")
	time.Sleep(4 * goneGrace)
	if m.Get("v-anew") == nil {
		t.Fatal("a stream opened again under the same ID was stopped by the old page's leave")
	}
}
