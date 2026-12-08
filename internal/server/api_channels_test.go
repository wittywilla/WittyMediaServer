// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"bytes"
	"context"
	"encoding/json"
	"image"
	"image/png"
	"log/slog"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/auth"
	"github.com/wittywilla/wittymediaserver/internal/config"
	"github.com/wittywilla/wittymediaserver/internal/db/dbtest"
	"github.com/wittywilla/wittymediaserver/internal/ffmpeg"
	"github.com/wittywilla/wittymediaserver/internal/hls"
	"github.com/wittywilla/wittymediaserver/internal/library"
)

// tvServer is a whole server with no libraries, an admin and a Kids profile.
func tvServer(t *testing.T) (h http.Handler, admin, kid string, s *Server) {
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
		mgr.StopAllLive()
		if s.TV != nil {
			s.TV.Close()
		}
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

func tvCall(h http.Handler, method, path, token, body string) *httptest.ResponseRecorder {
	r := httptest.NewRequest(method, path, strings.NewReader(body))
	r.RemoteAddr = "192.168.1.50:4000"
	if token != "" {
		r.Header.Set("Authorization", "Bearer "+token)
	}
	w := httptest.NewRecorder()
	h.ServeHTTP(w, r)
	return w
}

func TestTVRoutesNeedTheRightAccount(t *testing.T) {
	h, admin, kid, _ := tvServer(t)
	adminOnly := []struct{ method, path string }{
		{"POST", "/api/channels"}, {"GET", "/api/channels/1"}, {"PUT", "/api/channels/1"}, {"DELETE", "/api/channels/1"},
		{"POST", "/api/channels/preview"}, {"GET", "/api/channels/suggestions"}, {"GET", "/api/channels/options"}, {"GET", "/api/channels/new-defaults"},
		{"POST", "/api/channels/from-network"}, {"POST", "/api/channels/networks/refresh"}, {"POST", "/api/channels/1/rebuild"},
		{"GET", "/api/channels/1/history"}, {"POST", "/api/channels/1/restore"}, {"PUT", "/api/channels/1/logo"}, {"DELETE", "/api/channels/1/logo"},
		{"GET", "/api/tv/settings"}, {"PUT", "/api/tv/settings"},
		{"PUT", "/api/libraries/1/main"},
	}
	for _, c := range adminOnly {
		if w := tvCall(h, c.method, c.path, kid, "{}"); w.Code != 403 {
			t.Errorf("%s %s as a Kids profile: %d", c.method, c.path, w.Code)
		}
		if w := tvCall(h, c.method, c.path, "", "{}"); w.Code != 401 {
			t.Errorf("%s %s signed out: %d", c.method, c.path, w.Code)
		}
	}
	for _, p := range []string{"/api/guide", "/api/channels", "/api/tv/lib-1/tune", "/api/tv/lib-1/live/playlist.m3u8", "/api/tv/lib-1/live/seg/x.ts", "/api/tv/tun-1/logo", "/api/recordings"} {
		if w := tvCall(h, "GET", p, "", ""); w.Code != 401 {
			t.Errorf("GET %s signed out: %d", p, w.Code)
		}
	}
	// Recordings are for accounts that may use tuner channels.
	if w := tvCall(h, "GET", "/api/recordings", kid, ""); w.Code != 403 {
		t.Errorf("a Kids profile's recordings: %d", w.Code)
	}
	if w := tvCall(h, "GET", "/api/recordings", admin, ""); w.Code != 200 {
		t.Errorf("admin recordings: %d", w.Code)
	}
}

func TestChannelInputIsChecked(t *testing.T) {
	h, admin, _, _ := tvServer(t)
	bad := []string{
		`{"name":"","definition":{}}`,
		`{"name":"x","number":"abc","definition":{}}`,
		`{"name":"x","definition":{"mode":"nope"}}`,
		`{"name":"x","definition":{"alignMin":7}}`,
		`{"name":"x","definition":{"mode":"rules","blocks":[{"start":"25:00","end":"26:00"}]}}`,
		`{"name":"x","definition":{"rules":{"kinds":["'; DROP TABLE items;--"]}}}`,
		`not json`,
	}
	for _, b := range bad {
		if w := tvCall(h, "POST", "/api/channels", admin, b); w.Code != 400 {
			t.Errorf("%s: %d %s", b, w.Code, w.Body)
		}
	}
	// Rule text goes through bound arguments, whatever it says.
	w := tvCall(h, "POST", "/api/channels", admin, `{"name":"Tricky","definition":{"rules":{"genres":["'; DROP TABLE items;--"],"search":"%' OR 1=1 --"}}}`)
	if w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if w := tvCall(h, "GET", "/api/guide", admin, ""); w.Code != 200 || !strings.Contains(w.Body.String(), "Tricky") {
		t.Fatalf("guide after odd rules: %d %s", w.Code, w.Body)
	}
	for _, p := range []string{"/api/tv/nope/tune", "/api/tv/lib-x/tune", "/api/tv/lib-0/tune", "/api/tv/other-1/tune", "/api/tv/lib-999/tune", "/api/tv/tun-999/tune"} {
		if w := tvCall(h, "GET", p, admin, ""); w.Code != 400 && w.Code != 404 {
			t.Errorf("%s: %d", p, w.Code)
		}
	}
	if w := tvCall(h, "GET", "/api/guide?hours=9999", admin, ""); w.Code != 400 {
		t.Errorf("hours: %d", w.Code)
	}
	if w := tvCall(h, "PUT", "/api/tv/settings", admin, `{"nope":"1"}`); w.Code != 400 {
		t.Errorf("unknown setting: %d", w.Code)
	}
	if w := tvCall(h, "PUT", "/api/tv/settings", admin, `{"dvrFolder":"relative/path"}`); w.Code != 400 {
		t.Errorf("relative folder: %d", w.Code)
	}
	if w := tvCall(h, "POST", "/api/recordings", admin, `{"channel":"lib-1","title":"x","start":1,"stop":2}`); w.Code != 400 || !strings.Contains(w.Body.String(), "already in your library") {
		t.Errorf("library channels are not recorded: %d %s", w.Code, w.Body)
	}
}

func TestChannelLogoIsAPicture(t *testing.T) {
	h, admin, _, _ := tvServer(t)
	w := tvCall(h, "POST", "/api/channels", admin, `{"name":"Logo","definition":{}}`)
	var c struct {
		ID int64 `json:"id"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &c); err != nil || c.ID == 0 {
		t.Fatalf("%v %s", err, w.Body)
	}
	path := "/api/channels/" + itoa(c.ID) + "/logo"
	for _, b := range []string{`<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>`, "not an image", ""} {
		if w := tvCall(h, "PUT", path, admin, b); w.Code != 400 {
			t.Errorf("%q: %d", b, w.Code)
		}
	}
	var png1 bytes.Buffer
	if err := png.Encode(&png1, image.NewRGBA(image.Rect(0, 0, 32, 32))); err != nil {
		t.Fatal(err)
	}
	if w := tvCall(h, "PUT", path, admin, png1.String()); w.Code != 200 {
		t.Fatalf("a real logo: %d %s", w.Code, w.Body)
	}
	if w := tvCall(h, "GET", path, admin, ""); w.Code != 200 || w.Header().Get("Content-Type") != "image/png" {
		t.Fatalf("reading it back: %d %s", w.Code, w.Header().Get("Content-Type"))
	}
}

func TestHiddenCommercialsLibraries(t *testing.T) {
	h, admin, kid, s := tvServer(t)
	ctx := context.Background()
	lib, err := s.Store.CreateLibrary(ctx, "Ads", library.CommercialsType, []string{t.TempDir()})
	if err != nil {
		t.Fatal(err)
	}
	names := func(tok string) string { return tvCall(h, "GET", "/api/libraries", tok, "").Body.String() }
	if !strings.Contains(names(admin), `"Ads"`) {
		t.Error("administrators need it in Settings")
	}
	if strings.Contains(names(kid), `"Ads"`) {
		t.Error("a hidden library must stay out of other people's menus")
	}
	path := "/api/libraries/" + itoa(lib.ID) + "/main"
	if w := tvCall(h, "PUT", path, admin, `{"show":true}`); w.Code != 200 {
		t.Fatalf("%d", w.Code)
	}
	if !strings.Contains(names(kid), `"Ads"`) {
		t.Error("switched on, it shows")
	}
	other, _ := s.Store.CreateLibrary(ctx, "Films", "movies", []string{t.TempDir()})
	if w := tvCall(h, "PUT", "/api/libraries/"+itoa(other.ID)+"/main", admin, `{"show":false}`); w.Code != 404 {
		t.Errorf("only commercials libraries have the switch: %d", w.Code)
	}
}

func TestNoAudioDecoderReadsFFmpeg(t *testing.T) {
	for _, m := range []string{
		"Decoder (codec ac4) not found for input stream #0:1",
		"Decoding requested, but no decoder found for: ac4",
	} {
		if !noAudioDecoder(m) {
			t.Errorf("%q should mean no AC-4 decoder", m)
		}
	}
	if noAudioDecoder("Connection reset by peer") {
		t.Error("other failures are not about sound")
	}
}

// A channel made without its commercials gets the owner's default ones; one that sets
// them, none included, keeps what it says. The default can be changed or turned off.
func TestNewChannelGetsDefaultCommercials(t *testing.T) {
	h, admin, _, s := tvServer(t)
	ctx := context.Background()
	ads, err := s.Store.CreateLibrary(ctx, "Ads", library.CommercialsType, []string{t.TempDir()})
	if err != nil {
		t.Fatal(err)
	}
	more, _ := s.Store.CreateLibrary(ctx, "More ads", library.CommercialsType, []string{t.TempDir()})
	if _, err := s.Store.CreateLibrary(ctx, "Films", "movies", []string{t.TempDir()}); err != nil {
		t.Fatal(err)
	}
	type out struct {
		ID         int64 `json:"id"`
		Definition struct {
			Filler struct {
				Commercials   []struct{ Library int64 } `json:"commercials"`
				Between       int                       `json:"between"`
				BreakEveryMin int                       `json:"breakEveryMin"`
				BreakAds      int                       `json:"breakAds"`
				Rules         any                       `json:"rules"`
			} `json:"filler"`
		} `json:"definition"`
	}
	create := func(body string) out {
		t.Helper()
		w := tvCall(h, "POST", "/api/channels", admin, body)
		if w.Code != 200 {
			t.Fatalf("%s: %d %s", body, w.Code, w.Body)
		}
		var o out
		if err := json.Unmarshal(w.Body.Bytes(), &o); err != nil {
			t.Fatal(err)
		}
		return o
	}

	// What the editor shows before a channel is made.
	w := tvCall(h, "GET", "/api/channels/new-defaults", admin, "")
	if w.Code != 200 || !strings.Contains(w.Body.String(), `"breakEveryMin":15`) {
		t.Fatalf("new-defaults: %d %s", w.Code, w.Body)
	}

	o := create(`{"name":"Plain","definition":{"filler":{"rules":{"genres":["Ident"]}}}}`)
	f := o.Definition.Filler
	if len(f.Commercials) != 2 || f.Commercials[0].Library != ads.ID || f.Commercials[1].Library != more.ID || f.Between != 2 || f.BreakEveryMin != 15 || f.BreakAds != 2 || f.Rules == nil {
		t.Fatalf("default commercials: %+v", f)
	}
	if o := create(`{"name":"Quiet","definition":{"filler":{"commercials":[]}}}`); len(o.Definition.Filler.Commercials) != 0 || o.Definition.Filler.BreakEveryMin != 0 {
		t.Fatalf("a channel made with none: %+v", o.Definition.Filler)
	}
	if o := create(`{"name":"Own","definition":{"filler":{"commercials":[{"library":` + itoa(more.ID) + `}],"between":1}}}`); len(o.Definition.Filler.Commercials) != 1 || o.Definition.Filler.Between != 1 || o.Definition.Filler.BreakEveryMin != 0 {
		t.Fatalf("a channel with its own: %+v", o.Definition.Filler)
	}

	// Only one library, a break every half hour of three.
	if w := tvCall(h, "PUT", "/api/tv/settings", admin, `{"tvNewAdsLibraries":"`+itoa(more.ID)+`","tvNewAdsBreakEveryMin":"30","tvNewAdsBreakAds":"3","tvNewAdsBetween":"0"}`); w.Code != 200 {
		t.Fatalf("settings: %d %s", w.Code, w.Body)
	}
	if f := create(`{"name":"Half hours","definition":{}}`).Definition.Filler; len(f.Commercials) != 1 || f.Commercials[0].Library != more.ID || f.BreakEveryMin != 30 || f.BreakAds != 3 || f.Between != 0 {
		t.Fatalf("changed default: %+v", f)
	}
	// Off.
	if w := tvCall(h, "PUT", "/api/tv/settings", admin, `{"tvNewAds":"0"}`); w.Code != 200 {
		t.Fatalf("off: %d %s", w.Code, w.Body)
	}
	if f := create(`{"name":"No ads","definition":{}}`).Definition.Filler; len(f.Commercials) != 0 {
		t.Fatalf("default off: %+v", f)
	}
	for _, b := range []string{`{"tvNewAdsBetween":"6"}`, `{"tvNewAdsBreakEveryMin":"2"}`, `{"tvNewAdsBreakAds":"x"}`, `{"tvNewAdsLibraries":"a,b"}`, `{"tvNewAds":"yes"}`} {
		if w := tvCall(h, "PUT", "/api/tv/settings", admin, b); w.Code != 400 {
			t.Errorf("%s: %d", b, w.Code)
		}
	}
}
