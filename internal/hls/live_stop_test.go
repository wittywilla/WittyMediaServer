// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hls

import (
	"context"
	"log/slog"
	"sync/atomic"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
)

// Stopping every channel at shutdown waits for each one's work to end: what a channel plays
// next is read from the database, and the database is closed straight after.
func TestStopAllLiveWaitsForTheChannelsToEnd(t *testing.T) {
	m := NewManager(&ffmpeg.Tools{Encoders: map[string]bool{}}, t.TempDir(), 2, slog.Default())
	var asking, answered atomic.Bool
	_, err := m.EnsureLive(LiveSpec{ID: "lib-1", SegmentSec: 4, Feed: func(ctx context.Context, _ time.Time) (*LiveInput, error) {
		asking.Store(true)
		<-ctx.Done()
		time.Sleep(300 * time.Millisecond) // a query that was under way when the channel stopped
		answered.Store(true)
		return nil, ctx.Err()
	}})
	if err != nil {
		t.Fatal(err)
	}
	for i := 0; i < 200 && !asking.Load(); i++ {
		time.Sleep(5 * time.Millisecond)
	}
	if !asking.Load() {
		t.Fatal("the channel never asked what to play")
	}
	m.StopAllLive()
	if !answered.Load() {
		t.Error("StopAllLive came back while a channel was still asking what to play next")
	}
}
