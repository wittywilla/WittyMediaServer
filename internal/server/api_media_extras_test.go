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
	put(t, filepath.Join(filepath.Dir(f.song.Path), "01 Song.vocals.flac"), testFLAC)
	for _, p := range []string{
		f.url("/api/media/%d/stems", f.song), f.url("/api/media/%d/stems/vocals", f.song),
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

func TestStems(t *testing.T) {
	f := newExtrasFixture(t)
	ts := f.ts
	dir := filepath.Dir(f.song.Path)
	put(t, filepath.Join(dir, "01 Song.vocals.flac"), testFLAC)
	put(t, filepath.Join(dir, "01 Song.stems", "accompaniment.flac"), testFLAC)
	put(t, filepath.Join(dir, "01 Song.stem.mp4"), testMP4)
	type list struct {
		Stems []stemView `json:"stems"`
		Names []string   `json:"names"`
	}
	got := decode[list](t, ts.do(t, "GET", f.url("/api/media/%d/stems", f.song), f.adult, nil))
	if len(got.Stems) != 3 || got.Stems[0].Name != "vocals" || got.Stems[1].Name != "instrumental" || !got.Stems[2].Multitrack || len(got.Names) != 5 {
		t.Fatalf("%+v", got)
	}
	if got.Stems[0].URL != f.url("/api/media/%d/stems/vocals", f.song) || got.Stems[0].MIME != "audio/flac" || got.Stems[0].Size != int64(len(testFLAC)) {
		t.Errorf("%+v", got.Stems[0])
	}
	w := ts.do(t, "GET", f.url("/api/media/%d/stems/accompaniment", f.song), f.adult, nil, "Range", "bytes=0-3")
	if w.Code != 206 || w.Body.String() != "fLaC" {
		t.Errorf("range: %d %q", w.Code, w.Body)
	}
	if w := ts.do(t, "GET", f.url("/api/media/%d/stems/drums", f.song), f.adult, nil); w.Code != 404 {
		t.Errorf("missing stem: %d", w.Code)
	}
	// Names that try to lead elsewhere. A bare ".." is cleaned away by the router, which
	// answers with a redirect to the listing and never reaches a stem at all.
	refused := func(code int) bool { return code == 404 || code == 400 || code == 307 }
	for _, bad := range []string{"..", "%2e%2e", "..%2Fsecret", "vocals.flac", "piano", "%2F..%2F..%2Fetc%2Fpasswd", "vocals%00", "..%5C..%5Cwin.ini"} {
		if w := ts.do(t, "GET", f.url("/api/media/%d/stems/", f.song)+bad, f.admin, nil); !refused(w.Code) || strings.Contains(w.Body.String(), "fLaC") {
			t.Errorf("GET %q: %d", bad, w.Code)
		}
		if w := ts.do(t, "PUT", f.url("/api/media/%d/stems/", f.song)+bad, f.admin, testFLAC); !refused(w.Code) {
			t.Errorf("PUT %q: %d", bad, w.Code)
		}
		if w := ts.do(t, "DELETE", f.url("/api/media/%d/stems/", f.song)+bad, f.admin, nil); !refused(w.Code) {
			t.Errorf("DELETE %q: %d", bad, w.Code)
		}
	}
	if entries, _ := os.ReadDir(ts.extrasRoot()); len(entries) != 0 {
		t.Errorf("a refused name left something: %v", entries)
	}
	// Uploads: a drum part, wrong kinds refused, and the upload is listed first.
	if w := ts.do(t, "PUT", f.url("/api/media/%d/stems/drums", f.song), f.adult, testFLAC); w.Code != 403 {
		t.Errorf("non-admin: %d", w.Code)
	}
	if w := ts.do(t, "PUT", f.url("/api/media/%d/stems/drums", f.song), f.admin, []byte("#!/bin/sh\nrm -rf /\n")); w.Code != 415 {
		t.Errorf("script: %d", w.Code)
	}
	if w := ts.do(t, "PUT", f.url("/api/media/%d/stems/multitrack", f.song), f.admin, testFLAC); w.Code != 415 {
		t.Errorf("flac as multitrack: %d", w.Code)
	}
	if w := ts.do(t, "PUT", f.url("/api/media/%d/stems/drums", f.song), f.admin, testFLAC); w.Code != 200 {
		t.Fatalf("upload: %d %s", w.Code, w.Body)
	}
	if w := ts.do(t, "PUT", f.url("/api/media/%d/stems/vocals", f.video), f.admin, testFLAC); w.Code != 400 {
		t.Errorf("stems for a film: %d", w.Code)
	}
	got = decode[list](t, ts.do(t, "GET", f.url("/api/media/%d/stems", f.song), f.adult, nil))
	if len(got.Stems) != 4 || got.Stems[2].Name != "drums" || got.Stems[2].Source != "upload" {
		t.Errorf("after upload: %+v", got.Stems)
	}
	if entries, _ := os.ReadDir(dir); len(entries) != 4 {
		t.Errorf("written beside the song: %v", entries)
	}
	if w := ts.do(t, "DELETE", f.url("/api/media/%d/stems/drums", f.song), f.admin, nil); w.Code != 200 {
		t.Errorf("delete: %d", w.Code)
	}
	if w := ts.do(t, "DELETE", f.url("/api/media/%d/stems/vocals", f.song), f.admin, nil); w.Code != 404 {
		t.Errorf("a sidecar isn't deleted: %d", w.Code)
	}
	// The player gets them with its stream token.
	pb := decode[playbackResponse](t, ts.do(t, "POST", f.url("/api/items/%d/playback", f.song), f.adult, map[string]any{"profile": "web"}))
	if len(pb.Stems) != 3 || !strings.Contains(pb.Stems[0].URL, "st="+pb.StreamToken) {
		t.Errorf("playback stems: %+v", pb.Stems)
	}
	if w := ts.do(t, "GET", pb.Stems[0].URL, "", nil); w.Code != 200 {
		t.Errorf("stem by stream token: %d", w.Code)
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
