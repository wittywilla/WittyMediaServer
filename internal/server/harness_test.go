// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"bytes"
	"context"
	"encoding/json"
	"image"
	"image/png"
	"io"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"path/filepath"
	"strings"
	"testing"
	"testing/fstest"

	"github.com/wittywilla/wittymediaserver/internal/auth"
	"github.com/wittywilla/wittymediaserver/internal/config"
	"github.com/wittywilla/wittymediaserver/internal/db/dbtest"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/hls"
	"github.com/wittywilla/wittymediaserver/internal/library"
	modmgr "github.com/wittywilla/wittymediaserver/internal/modules"
	"github.com/wittywilla/wittymediaserver/internal/modules/modtest"
	"github.com/wittywilla/wittymediaserver/internal/modules/photoengine"
	"github.com/wittywilla/wittymediaserver/internal/themes"
)

// testServer is a real server with its own data folder, no FFmpeg, and a
// handler to send requests to.
type testServer struct {
	*Server
	h http.Handler
}

func newTestServer(t *testing.T) *testServer {
	t.Helper()
	return newTestServerWith(t, &ffmpeg.Tools{Encoders: map[string]bool{}})
}

// newTestServerWith is that, with these tools: a real FFmpeg, for playing real files.
func newTestServerWith(t *testing.T, tools *ffmpeg.Tools) *testServer {
	t.Helper()
	return newTestServerAt(t, t.TempDir(), tools)
}

// newTestServerAt is a test server on the data folder dir, which may hold a database already: a
// server started again on what an earlier one left (a restore, say).
func newTestServerAt(t *testing.T, dir string, tools *ffmpeg.Tools) *testServer {
	t.Helper()
	d, err := dbtest.Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { d.Close() })
	log := slog.New(slog.NewTextHandler(io.Discard, nil))
	h := hls.NewManager(tools, filepath.Join(dir, "transcode"), 2, log)
	store := &library.Store{DB: d}
	s := &Server{
		Cfg: &config.Config{DataDir: dir, ImagesDir: filepath.Join(dir, "images"), CacheDir: filepath.Join(dir, "cache"), MaxTranscode: 2}, DB: d, Log: log, Tools: tools, Store: store,
		Scanner: library.NewScanner(store, tools, filepath.Join(dir, "cache"), func() string { return "" }, log),
		Auth:    &auth.Service{DB: d}, HLS: h,
		Themes: &themes.Manager{Dir: filepath.Join(dir, "themes")}, Web: fstest.MapFS{"index.html": {Data: []byte("<html></html>")}}, Version: "test",
	}
	s.Scanner.ImagesDir = s.Cfg.ImagesDir // as the server's own start has it
	t.Cleanup(s.Close)                    // before the database closes: work a request started may still be using it
	return &testServer{Server: s, h: s.Handler()}
}

// user makes an account and returns a session token for it.
func (ts *testServer) user(t *testing.T, name, kind string, admin bool, restrictions string) (*auth.User, string) {
	t.Helper()
	ctx := context.Background()
	u, err := ts.Auth.CreateProfile(ctx, name, "correct-horse-1", kind, admin, restrictions)
	if err != nil {
		t.Fatal(err)
	}
	tok, _, err := ts.Auth.Login(ctx, name, "correct-horse-1", "test", false)
	if err != nil {
		t.Fatal(err)
	}
	return u, tok
}

// do sends a request from this machine, signed in with token when given.
func (ts *testServer) do(t *testing.T, method, target, token string, body any, hdr ...string) *httptest.ResponseRecorder {
	t.Helper()
	var rd io.Reader
	switch b := body.(type) {
	case nil:
	case []byte:
		rd = bytes.NewReader(b)
	default:
		raw, err := json.Marshal(b)
		if err != nil {
			t.Fatal(err)
		}
		rd = bytes.NewReader(raw)
	}
	r := httptest.NewRequest(method, target, rd)
	r.Host = "127.0.0.1:9797"
	r.RemoteAddr = "127.0.0.1:50000"
	if token != "" {
		r.Header.Set("Authorization", "Bearer "+token)
	}
	for i := 0; i+1 < len(hdr); i += 2 {
		if hdr[i] == "Host" {
			r.Host = hdr[i+1]
		} else if hdr[i] == "RemoteAddr" {
			r.RemoteAddr = hdr[i+1]
		} else {
			r.Header.Set(hdr[i], hdr[i+1])
		}
	}
	w := httptest.NewRecorder()
	ts.h.ServeHTTP(w, r)
	return w
}

// library makes a library on a folder and returns its id.
func (ts *testServer) library(t *testing.T, typ string, paths ...string) int64 {
	t.Helper()
	l, err := ts.Store.CreateLibrary(context.Background(), typ, typ, paths)
	if err != nil {
		t.Fatal(err)
	}
	return l.ID
}

// item stores an item directly, without scanning.
func (ts *testServer) item(t *testing.T, it *library.Item) *library.Item {
	t.Helper()
	if it.Title == "" {
		it.Title = "title"
	}
	it.SortTitle = it.Title
	if err := ts.Store.UpdateItem(context.Background(), it); err != nil {
		t.Fatal(err)
	}
	return it
}

func init() {
	modtest.Wire = func(m *modmgr.Manager) {
		library.SetPhotoEngine(photoengine.PhotoEngine{M: m})
	}
}

// bareServer is a whole server with no libraries, an admin and a Kids profile.
func bareServer(t *testing.T) (h http.Handler, admin, kid string, s *Server) {
	t.Helper()
	dir := t.TempDir()
	d, err := dbtest.Open(dir)
	if err != nil {
		t.Fatal(err)
	}
	mgr := hls.NewManager(&ffmpeg.Tools{Encoders: map[string]bool{}}, t.TempDir(), 2, slog.Default())
	s = &Server{Cfg: &config.Config{DataDir: dir}, DB: d, Log: slog.Default(), Tools: &ffmpeg.Tools{}, Store: &library.Store{DB: d}, Auth: &auth.Service{DB: d}, HLS: mgr}
	h = s.Handler()
	t.Cleanup(func() {
		s.Close()
		d.Close()
	})
	ctx := context.Background()
	if _, err := s.Auth.CreateUser(ctx, "boss", "correct horse", true); err != nil {
		t.Fatal(err)
	}
	if _, err := s.Auth.CreateProfile(ctx, "kid", "", auth.KindKids, false, ""); err != nil {
		t.Fatal(err)
	}
	admin, _, err = s.Auth.Login(ctx, "boss", "correct horse", "t", false)
	if err != nil {
		t.Fatal(err)
	}
	kid, _, err = s.Auth.Login(ctx, "kid", "", "t", true)
	if err != nil {
		t.Fatal(err)
	}
	return h, admin, kid, s
}

// bareCall sends a request from a device on the home network.
func bareCall(h http.Handler, method, path, token, body string) *httptest.ResponseRecorder {
	r := httptest.NewRequest(method, path, strings.NewReader(body))
	r.RemoteAddr = "192.168.1.50:4000"
	if token != "" {
		r.Header.Set("Authorization", "Bearer "+token)
	}
	w := httptest.NewRecorder()
	h.ServeHTTP(w, r)
	return w
}

// logoPicture is a small PNG.
func logoPicture(t *testing.T) []byte {
	t.Helper()
	var b bytes.Buffer
	if err := png.Encode(&b, image.NewRGBA(image.Rect(0, 0, 4, 4))); err != nil {
		t.Fatal(err)
	}
	return b.Bytes()
}
