// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hls

import "testing"

// A viewer converts one stream of a film at a time. After a step-down (or another audio track) the
// stream they came from stops at once, not when it has been idle for minutes: on a small machine the
// two together were both slower than the film. Someone else still watching it keeps it; another film,
// another viewer's stream and the viewer's own new stream are left alone. After closing the film
// (Leave) nothing of theirs converts.
func TestOneConversionPerViewerOfAFilm(t *testing.T) {
	m := testManager(t, 8)
	mk := func(id string) *Session {
		s := m.Ensure(Spec{ID: id, Duration: 600, SegmentSec: 4})
		return s
	}
	old1080, new720 := mk("v-film-n1080"), mk("v-film-n720")
	shared, other := mk("v-film-nshared"), mk("v-other-n1080")
	old1080.See("me")
	new720.See("me")
	shared.See("me")
	shared.See("you")
	other.See("me")
	m.LeaveOthers("me", "v-film-", "v-film-n720")
	if m.Get("v-film-n1080") != nil {
		t.Error("the stream stepped down from still converts")
	}
	if m.Get("v-film-n720") == nil {
		t.Error("the new stream was stopped")
	}
	if m.Get("v-film-nshared") == nil {
		t.Error("a stream someone else watches was stopped")
	}
	if m.Get("v-other-n1080") == nil {
		t.Error("another film was stopped")
	}
	conversions := 0
	for id := range m.session {
		if s := m.Get(id); s != nil && len(id) > 7 && id[:7] == "v-film-" {
			s.mu.Lock()
			_, mine := s.viewers["me"]
			s.mu.Unlock()
			if mine && id != "v-film-nshared" {
				conversions++
			}
		}
	}
	if conversions != 1 {
		t.Errorf("%d conversions of the film for one viewer after a step-down, want 1", conversions)
	}
	// Closing the film: the player says so, and it stops at once.
	m.Leave("v-film-n720", "me")
	if m.Get("v-film-n720") != nil {
		t.Error("the film's stream converts on after its only viewer closed it")
	}
	// Nothing for an unknown viewer or prefix.
	m.LeaveOthers("", "v-other-", "x")
	m.LeaveOthers("me", "", "x")
	if m.Get("v-other-n1080") == nil {
		t.Error("an empty viewer or prefix stopped a stream")
	}
}
