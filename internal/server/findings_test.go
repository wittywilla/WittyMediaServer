// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"encoding/json"
	"fmt"
	"net/http"
	"net/http/httptest"
	"net/url"
	"strings"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/library"
)

// A library set to read-only takes nothing into its folders, from anyone.
func TestReadOnlyLibraryRefusesUploads(t *testing.T) {
	ts := newGalleryServer(t)
	if err := ts.s.Store.SetLibraryReadOnly(t.Context(), ts.lib.ID, true); err != nil {
		t.Fatal(err)
	}
	w := ts.upload(ts.admin, "picture.jpg", tinyJPEG(t))
	if w.Code != 403 || !strings.Contains(w.Body.String(), "read-only") {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if err := ts.s.Store.SetLibraryReadOnly(t.Context(), ts.lib.ID, false); err != nil {
		t.Fatal(err)
	}
	ts.uploadOK(ts.adult, "picture.jpg")
}

// A rule Settings shows a choice for needs to answer that choice.
func TestStatisticsChoiceTakesWhatSettingsOffers(t *testing.T) {
	ts := newTestServer(t)
	_, admin := ts.user(t, "owner", "adult", true, "")
	for _, v := range []string{"admins", "adults", "everyone"} {
		if w := ts.do(t, "PUT", "/api/settings", admin, map[string]string{"statsViewers": v}); w.Code != 200 {
			t.Errorf("%s: %d %s", v, w.Code, w.Body)
		}
		var got map[string]string
		_ = json.Unmarshal(ts.do(t, "GET", "/api/settings", admin, nil).Body.Bytes(), &got)
		if got["statsViewers"] != v {
			t.Errorf("settings say %q for %s", got["statsViewers"], v)
		}
	}
}

// Settings' 2160p choice is one the server takes.
func TestMaximumResolutionTakes2160(t *testing.T) {
	ts := newTestServer(t)
	_, admin := ts.user(t, "owner", "adult", true, "")
	if w := ts.do(t, "PUT", "/api/settings", admin, map[string]string{"maxHeight": "2160"}); w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
}

// mxmTransport answers for the public service, wherever a request was going.
type mxmTransport struct{ to *url.URL }

func (m mxmTransport) RoundTrip(r *http.Request) (*http.Response, error) {
	r = r.Clone(r.Context())
	r.URL.Scheme, r.URL.Host = m.to.Scheme, m.to.Host
	return http.DefaultTransport.RoundTrip(r)
}

// A Musixmatch answer under Other versions can be chosen, as any other can.
func TestLyricsChoosingAMusixmatchResult(t *testing.T) {
	ts := newTestServer(t)
	_, admin := ts.user(t, "owner", "adult", true, "")
	it, _ := musicSong(t, ts, nil)
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		if q := r.URL.Query(); q.Get("q_track") == "" || q.Get("apikey") != "a-key" {
			t.Errorf("asked with %s", r.URL.RawQuery)
		}
		body := `{}`
		if strings.HasSuffix(r.URL.Path, "matcher.subtitle.get") {
			body = `{"subtitle":{"subtitle_body":"[00:01.00]From the keyed source"}}`
		}
		_, _ = w.Write([]byte(`{"message":{"header":{"status_code":200},"body":` + body + `}}`))
	}))
	t.Cleanup(srv.Close)
	to, _ := url.Parse(srv.URL)
	saved := library.SafeClient
	library.SafeClient = &http.Client{Transport: mxmTransport{to}}
	t.Cleanup(func() { library.SafeClient = saved })
	if w := ts.do(t, "PUT", "/api/settings", admin, map[string]string{"lyricsOnline": "1", "lyricsLrclib": "0", "lyricsMusixmatchKey": "a-key"}); w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	base := fmt.Sprintf("/api/music/lyrics/%d", it.ID)
	w := ts.do(t, "POST", base+"/search", admin, map[string]string{"q": "anything"})
	var found []struct {
		Provider string `json:"provider"`
		ID       string `json:"id"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &found); err != nil || len(found) != 1 || found[0].Provider != "musixmatch" {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if w := ts.do(t, "PUT", base, admin, map[string]string{"provider": found[0].Provider, "id": found[0].ID}); w.Code != 200 {
		t.Fatalf("choosing it: %d %s", w.Code, w.Body)
	}
	if got := decodeLyrics(t, ts.do(t, "GET", base, admin, nil)); len(got.Lines) != 1 || got.Lines[0].Text != "From the keyed source" {
		t.Fatalf("%+v", got)
	}
	// Turned off, nothing can be chosen from it.
	if w := ts.do(t, "PUT", "/api/settings", admin, map[string]string{"lyricsMusixmatchKey": ""}); w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if w := ts.do(t, "PUT", base, admin, map[string]string{"provider": found[0].Provider, "id": found[0].ID}); w.Code != 409 {
		t.Fatalf("with no key: %d %s", w.Code, w.Body)
	}
}
