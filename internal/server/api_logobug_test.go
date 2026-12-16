// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"encoding/json"
	"slices"
	"strings"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/channels"
)

// The server's logo bug starts on, over programmes only; the owner changes it with a
// checked value, and a channel can keep its own.
func TestLogoBugSettingAndChannelsOwn(t *testing.T) {
	h, admin, kid, s := tvServer(t)
	ctx := context.Background()
	if b := s.defaultBug(ctx); !b.On || b.Corner != "bottom-right" || !slices.Equal(b.Over, []string{"programme"}) {
		t.Fatalf("a new server's bug: %+v", b)
	}
	for _, bad := range []string{`not json`, `{"on":true,"corner":"middle","opacity":50,"size":8}`, `{"on":true,"corner":"top-left","opacity":0,"size":8}`, `{"on":true,"corner":"top-left","opacity":50,"size":8,"over":["news"]}`, `{"on":true,"corner":"top-left","opacity":50,"size":8,"fit":"sideways"}`} {
		body, _ := json.Marshal(map[string]string{"tvLogoBug": bad})
		if w := tvCall(h, "PUT", "/api/tv/settings", admin, string(body)); w.Code != 400 {
			t.Errorf("%s: %d", bad, w.Code)
		}
	}
	body, _ := json.Marshal(map[string]string{"tvLogoBug": `{"on":true,"corner":"top-left","opacity":40,"size":10,"over":["slate","commercial","slate"]}`})
	if w := tvCall(h, "PUT", "/api/tv/settings", kid, string(body)); w.Code != 403 {
		t.Errorf("a Kids profile changed it: %d", w.Code)
	}
	w := tvCall(h, "PUT", "/api/tv/settings", admin, string(body))
	if w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	if !containsKV(t, w.Body.Bytes(), "tvLogoBug", `{"on":true,"corner":"top-left","opacity":40,"size":10,"over":["commercial","slate"],"fit":"picture"}`) {
		t.Errorf("not kept cleaned: %s", w.Body)
	}
	if b := s.defaultBug(ctx); b.Corner != "top-left" || b.Opacity != 40 || !b.Shows("commercial") || b.Shows("programme") {
		t.Errorf("default now: %+v", b)
	}

	// A channel of its own: refused when out of bounds, kept when right.
	if w := tvCall(h, "POST", "/api/channels", admin, `{"name":"Bad bug","look":{"bug":{"on":true,"corner":"top-left","opacity":101,"size":8}}}`); w.Code != 400 {
		t.Errorf("a bad bug was saved: %d", w.Code)
	}
	w = tvCall(h, "POST", "/api/channels", admin, `{"name":"Own bug","look":{"bug":{"on":true,"corner":"bottom-left","opacity":25,"size":12,"over":["bumper","programme"]}}}`)
	if w.Code != 200 && w.Code != 201 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	var c channels.Channel
	if err := json.Unmarshal(w.Body.Bytes(), &c); err != nil {
		t.Fatal(err)
	}
	got, err := s.Channels.Get(ctx, c.ID)
	if err != nil {
		t.Fatal(err)
	}
	if b := got.BugFor(s.defaultBug(ctx)); b.Corner != "bottom-left" || b.Opacity != 25 || b.Size != 12 || !slices.Equal(b.Over, []string{"programme", "bumper"}) {
		t.Errorf("channel's own bug: %+v", b)
	}

	// Always on, except commercials and bumpers: kept, with nothing chosen to show over.
	body, _ = json.Marshal(map[string]string{"tvLogoBug": `{"on":true,"corner":"top-right","opacity":60,"size":8,"over":[],"always":true}`})
	if w := tvCall(h, "PUT", "/api/tv/settings", admin, string(body)); w.Code != 200 {
		t.Fatalf("always: %d %s", w.Code, w.Body)
	}
	if b := s.defaultBug(ctx); !b.Always || !b.ShowsAtAll() || !b.Shows("programme") || !b.Shows("slate") || b.Shows("commercial") || b.Shows("bumper") {
		t.Errorf("always, as kept: %+v", b)
	}
}

// A run of commercials is one stretch; a bumper between them is its own.
func TestScreenPartsJoinRuns(t *testing.T) {
	ad := func(a, b int64) channels.Programme {
		return channels.Programme{Start: a, End: b, Kind: channels.KindFiller, Role: channels.RoleAd}
	}
	list := []channels.Programme{
		{Start: 0, End: 600, Kind: channels.KindShow},
		ad(600, 630), ad(630, 660),
		{Start: 660, End: 670, Kind: channels.KindFiller, Role: channels.RoleBetween},
		ad(670, 700),
		{Start: 700, End: 1200, Kind: channels.KindShow, Offset: 600},
		{Start: 1200, End: 1260, Kind: channels.KindSlate},
	}
	got := screenParts(list)
	want := []screenPart{{0, 600, "programme"}, {600, 660, "commercial"}, {660, 670, "bumper"}, {670, 700, "commercial"}, {700, 1200, "programme"}, {1200, 1260, "slate"}}
	if !slices.Equal(got, want) {
		t.Fatalf("got %v", got)
	}
}

// How channel logos are drawn: white by default, colour when chosen; the name under the logo
// off by default. Every viewer reads them; only an administrator changes them.
func TestTVLogoDisplaySettings(t *testing.T) {
	h, admin, kid, _ := tvServer(t)
	w := tvCall(h, "GET", "/api/tv/display", kid, "")
	if w.Code != 200 || !strings.Contains(w.Body.String(), `"logoStyle":"white"`) || !strings.Contains(w.Body.String(), `"logoName":false`) {
		t.Fatalf("defaults: %d %s", w.Code, w.Body)
	}
	for _, bad := range []string{`{"tvLogoStyle":"rainbow"}`, `{"tvLogoName":"yes"}`} {
		if w := tvCall(h, "PUT", "/api/tv/settings", admin, bad); w.Code != 400 {
			t.Errorf("%s: %d", bad, w.Code)
		}
	}
	if w := tvCall(h, "PUT", "/api/tv/settings", kid, `{"tvLogoStyle":"colour"}`); w.Code != 403 {
		t.Errorf("a Kids profile changed it: %d", w.Code)
	}
	if w := tvCall(h, "PUT", "/api/tv/settings", admin, `{"tvLogoStyle":"colour","tvLogoName":"1"}`); w.Code != 200 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	w = tvCall(h, "GET", "/api/tv/display", kid, "")
	if !strings.Contains(w.Body.String(), `"logoStyle":"colour"`) || !strings.Contains(w.Body.String(), `"logoName":true`) {
		t.Errorf("after the change: %s", w.Body)
	}
}
