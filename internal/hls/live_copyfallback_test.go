// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package hls

import (
	"context"
	"errors"
	"sync"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
)

// A programme whose picture can't be copied (a file damaged part way, a stream the muxer refuses) is
// converted from the next try on, rather than failing the same way until the channel gives up.
func TestLiveConvertsWhatCannotBeCopied(t *testing.T) {
	m := liveTestManager(t)
	var mu sync.Mutex
	var copies []bool
	run := func(ctx context.Context, s *LiveSession, in *LiveInput, n int, burst bool) error {
		mu.Lock()
		copies = append(copies, in.CopyVideo)
		mu.Unlock()
		if in.CopyVideo {
			return errors.New("copy failed")
		}
		return fakeRun(2)(ctx, s, in, n, burst)
	}
	feed := func(ctx context.Context, _ time.Time) (*LiveInput, error) {
		return &LiveInput{InputArgs: ffmpeg.FileInput("/m/show.mkv"), Duration: 600, AudioIndex: 0, CopyVideo: true, Height: 1080, VideoCodec: "h264", PixFmt: "yuv420p"}, nil
	}
	s := startFake(t, m, LiveSpec{ID: "lib-copy", Feed: feed}, run)
	defer m.StopAllLive()
	ctx, cancel := context.WithTimeout(context.Background(), 10*time.Second)
	defer cancel()
	if err := s.WaitReady(ctx); err != nil {
		t.Fatalf("the channel never played: %v", err)
	}
	mu.Lock()
	defer mu.Unlock()
	if len(copies) < 2 || !copies[0] || copies[len(copies)-1] {
		t.Fatalf("runs copied: %v, want a copy that failed and then a conversion", copies)
	}
}
