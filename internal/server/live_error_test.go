// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"errors"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/hls"
)

// What FFmpeg said as a library channel or a start-over stream failed is for the log and for an
// administrator. A viewer was sent it as it was: FFmpeg's own lines, with the file's path in them.
func TestLiveErrorsAreInWordsForViewers(t *testing.T) {
	ts := newTestServer(t)
	root := t.TempDir()
	ts.library(t, "movies", root)
	admin, _ := ts.user(t, "boss", "adult", true, "")
	pal, _ := ts.user(t, "pal", "adult", false, "")
	raw := errors.New("exit status 1: [in#0 @ 000001] Error opening input: Invalid data found when processing input\nError opening input file " + root + "/Film (1999)/film.mkv.")
	ask := func(u any, err error) (int, string) {
		r := httptest.NewRequest("GET", "/api/tv/lib-1/shift/playlist.m3u8", nil)
		r = r.WithContext(context.WithValue(r.Context(), userKey, u))
		w := httptest.NewRecorder()
		ts.liveError(w, r, err)
		return w.Code, w.Body.String()
	}
	code, body := ask(pal, raw)
	if code != 500 || strings.Contains(body, root) || strings.Contains(body, "exit status") || strings.Contains(body, "in#0") {
		t.Errorf("a viewer was told: %d %s", code, body)
	}
	if !strings.Contains(body, `"error":"`) || strings.Contains(body, `"error":""`) {
		t.Errorf("a viewer was told nothing: %s", body)
	}
	if _, body := ask(admin, raw); !strings.Contains(body, "Invalid data found") {
		t.Errorf("an administrator isn't told what happened: %s", body)
	}
	// Busy is said as it is, to anyone.
	if code, body := ask(pal, hls.ErrLiveBusy); code != 503 || !strings.Contains(body, hls.ErrLiveBusy.Error()) {
		t.Errorf("busy: %d %s", code, body)
	}
}
