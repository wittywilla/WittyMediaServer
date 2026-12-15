// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"encoding/json"
	"fmt"
	"strings"
	"testing"
)

// A channel with no logo of its own has a made one in the guide, with its name in it unless
// the owner turns that off; "no logo" means none; the picture is SVG and goes by its address.
func TestMadeLogos(t *testing.T) {
	h, admin, kid, _ := tvServer(t)
	w := tvCall(h, "POST", "/api/channels", admin, `{"name":"Ghost Hours","definition":{"mode":"simple","rules":{"genres":["Horror"]}}}`)
	if w.Code != 200 && w.Code != 201 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	var c struct{ ID int64 }
	_ = json.Unmarshal(w.Body.Bytes(), &c)

	made := func() string {
		t.Helper()
		w := tvCall(h, "GET", "/api/guide", admin, "")
		var g struct {
			Channels []struct {
				ID   int64
				Made string
			}
		}
		if err := json.Unmarshal(w.Body.Bytes(), &g); err != nil {
			t.Fatal(err)
		}
		for _, ch := range g.Channels {
			if ch.ID == c.ID {
				return ch.Made
			}
		}
		t.Fatalf("not in the guide: %s", w.Body)
		return ""
	}
	u := made()
	if !strings.HasPrefix(u, fmt.Sprintf("/api/channels/%d/made-logo?v=1-horror-", c.ID)) {
		t.Fatalf("made: %q", u)
	}
	w = tvCall(h, "GET", u+"&variant=dark", admin, "")
	if w.Code != 200 || w.Header().Get("Content-Type") != "image/svg+xml" || !strings.Contains(w.Header().Get("Content-Security-Policy"), "sandbox") {
		t.Fatalf("%d %v", w.Code, w.Header())
	}
	if b := w.Body.String(); !strings.Contains(b, `aria-label="Ghost Hours"`) || !strings.Contains(b, `viewBox="0 0 300 180"`) || !strings.Contains(b, "#101218") {
		t.Errorf("with the name, dark: %.200s", b)
	}
	if w := tvCall(h, "GET", u+"&variant=pink", admin, ""); w.Code != 400 {
		t.Errorf("a made-up variant: %d", w.Code)
	}
	if w := tvCall(h, "GET", u, "", ""); w.Code != 401 {
		t.Errorf("without signing in: %d", w.Code)
	}
	_ = kid

	// The name under every logo (tvLogoName): the drawn one is the emblem alone, so the name
	// isn't there twice.
	if w := tvCall(h, "PUT", "/api/tv/settings", admin, `{"tvLogoName":"1"}`); w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if under := made(); under == u || !strings.HasSuffix(under, "-0") {
		t.Errorf("name under the logo: %q (was %q)", under, u)
	}
	if w := tvCall(h, "PUT", "/api/tv/settings", admin, `{"tvLogoName":"0"}`); w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if again := made(); again != u {
		t.Errorf("name under the logo off again: %q, want %q", again, u)
	}

	// The name off: a new address, and the emblem alone.
	if w := tvCall(h, "PUT", "/api/tv/settings", kid, `{"tvMadeLogoName":"0"}`); w.Code != 403 {
		t.Errorf("a Kids profile changed it: %d", w.Code)
	}
	if w := tvCall(h, "PUT", "/api/tv/settings", admin, `{"tvMadeLogoName":"maybe"}`); w.Code != 400 {
		t.Errorf("a bad value: %d", w.Code)
	}
	if w := tvCall(h, "PUT", "/api/tv/settings", admin, `{"tvMadeLogoName":"0"}`); w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	off := made()
	if off == u || !strings.HasSuffix(off, "-0") {
		t.Errorf("name off: %q (was %q)", off, u)
	}
	if b := tvCall(h, "GET", off, admin, "").Body.String(); !strings.Contains(b, `viewBox="0 0 180 180"`) {
		t.Errorf("name off still wide: %.120s", b)
	}

	// The owner says no logo: none is made, and the address answers 404.
	if w := tvCall(h, "PUT", fmt.Sprintf("/api/channels/%d", c.ID), admin, `{"name":"Ghost Hours","definition":{"mode":"simple","rules":{"genres":["Horror"]}},"look":{"logoKind":"none"}}`); w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if m := made(); m != "" {
		t.Errorf("a channel set to no logo has %q", m)
	}
	if w := tvCall(h, "GET", off, admin, ""); w.Code != 404 {
		t.Errorf("no logo: %d", w.Code)
	}
}
