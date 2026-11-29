// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"net/http/httptest"
	"sync"
	"testing"
	"time"

	"github.com/wittywilla/wittymediaserver/internal/livetv"
)

// Several requests starting one channel at the same moment (every viewer's player asking again
// after a stream failed, a preview and the player) each open the tuner before any of them has a
// stream to share. Only one stream is made; the tuner the others opened was let go by nobody,
// and stayed taken until the server was started again.
func TestStartingAChannelTwiceAtOnceTakesOneTuner(t *testing.T) {
	ts := newTestServer(t)
	dir := useTuners(t)
	ch := tunerChannel(t, livetv.Channel{ID: 1, Number: "1", Name: "One", Enabled: true, Driver: "iptv"}, "http://provider.invalid/1.m3u8")
	var wg sync.WaitGroup
	for range 20 {
		wg.Add(1)
		go func() {
			defer wg.Done()
			_, _ = ts.ensureTunerLiveAs(httptest.NewRequest("GET", "/api/tv/tuners/1/live.m3u8", nil), ch.ID, "tun-1")
		}()
	}
	wg.Wait()
	if n := dir.InUse(ch.TunerID); n > 1 {
		t.Errorf("%d tuners taken for one stream", n)
	}
	ts.HLS.StopLive("tun-1")
	deadline := time.Now().Add(10 * time.Second)
	for dir.InUse(ch.TunerID) != 0 && time.Now().Before(deadline) {
		time.Sleep(20 * time.Millisecond)
	}
	if n := dir.InUse(ch.TunerID); n != 0 {
		t.Errorf("%d tuners still taken once the stream has stopped", n)
	}
}
