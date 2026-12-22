// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"bytes"
	"fmt"
	"os"
	"path/filepath"
	"runtime"
	"strings"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/library"
	"github.com/wittywilla/wittymediaserver/internal/mediaextras"
)

var (
	testMP4  = append([]byte("\x00\x00\x00\x20ftypisom\x00\x00\x02\x00isomiso2mp41"), bytes.Repeat([]byte("v"), 200)...)
	testFLAC = append([]byte("fLaC\x00\x00\x00\x22"), bytes.Repeat([]byte("a"), 300)...)
)

func put(t *testing.T, p string, b []byte) {
	t.Helper()
	if err := os.MkdirAll(filepath.Dir(p), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(p, b, 0o644); err != nil {
		t.Fatal(err)
	}
}

type extrasFixture struct {
	ts                    *testServer
	admin, adult, blocked string
	root                  string
	song, video           *library.Item
}

func newExtrasFixture(t *testing.T) *extrasFixture {
	t.Helper()
	ts := newTestServer(t)
	root := t.TempDir()
	music := ts.library(t, "music", filepath.Join(root, "music"))
	movies := ts.library(t, "movies", filepath.Join(root, "movies"))
	songPath := filepath.Join(root, "music", "Album", "01 Song.flac")
	put(t, songPath, testFLAC)
	videoPath := filepath.Join(root, "movies", "Film (2001)", "Film.mkv")
	put(t, videoPath, []byte("not really a film"))
	song := ts.item(t, &library.Item{LibraryID: music, Kind: "audio", Path: songPath, Title: "Song", VideoCodec: "flac", Container: "flac"})
	video := ts.item(t, &library.Item{LibraryID: movies, Kind: "video", Path: videoPath, Title: "Film", RuntimeSec: 1400, Width: 1920, Height: 1080, Provider: "tmdb", ProviderID: "603"})
	_, admin := ts.user(t, "boss", "adult", true, "")
	_, adult := ts.user(t, "alex", "adult", false, "")
	_, blocked := ts.user(t, "kept", "adult", false, noLibraryForYou)
	return &extrasFixture{ts: ts, admin: admin, adult: adult, blocked: blocked, root: root, song: song, video: video}
}

func (f *extrasFixture) url(format string, it *library.Item) string {
	return fmt.Sprintf(format, it.ID)
}

func TestMediaExtrasRespectLimits(t *testing.T) {
	f := newExtrasFixture(t)
	ts := f.ts
	for _, p := range []string{
	} {
		w := ts.do(t, "GET", p, f.blocked, nil)
		if w.Code != 404 && w.Code != 403 {
			t.Errorf("%s for an account without the library: %d", p, w.Code)
		}
		if strings.Contains(w.Body.String(), "fLaC") || strings.Contains(w.Body.String(), "ftyp") {
			t.Errorf("%s leaked the file", p)
		}
		if w := ts.do(t, "GET", p, "", nil); w.Code != 401 {
			t.Errorf("%s signed out: %d", p, w.Code)
		}
	}
	if w := ts.do(t, "GET", "/api/media/999999/stems", f.admin, nil); w.Code != 404 {
		t.Errorf("no such item: %d", w.Code)
	}
	if w := ts.do(t, "GET", "/api/media/abc/stems", f.admin, nil); w.Code != 400 {
		t.Errorf("bad id: %d", w.Code)
	}
}

	}
}

func TestMediaUploadPath(t *testing.T) {
	for p, want := range map[string]bool{
		"/api/media/5/stems/vocals": true, "/api/v1/media/5/stems/vocals": true,
		"/api/media/5/stems": false, "/api/items/5/stems/vocals": false,
	} {
		if got := mediaUploadPath(p); got != want {
			t.Errorf("%s: %v", p, got)
		}
	}
}
