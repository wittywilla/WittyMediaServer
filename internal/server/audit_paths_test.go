// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"encoding/json"
	"fmt"
	"strings"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/library"
)

// What only an administrator may see stays that way through a collection.
func TestCollectionsDontGiveAwayAddresses(t *testing.T) {
	ts := newTestServer(t)
	lib := ts.library(t, "videos")
	it := ts.item(t, &library.Item{LibraryID: lib, Kind: "video", Path: "https://stream.example.net/live?key=SECRETKEY", Title: "Private"})
	_, adult := ts.user(t, "bob", "adult", false, "")
	w := ts.do(t, "POST", "/api/collections", adult, map[string]any{"name": "Mine"})
	var c struct {
		ID int64 `json:"id"`
	}
	if err := json.Unmarshal(w.Body.Bytes(), &c); w.Code >= 300 || err != nil {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	path := fmt.Sprintf("/api/collections/%d", c.ID)
	if w := ts.do(t, "POST", path+"/items", adult, map[string]any{"items": []int64{it.ID}}); w.Code >= 300 {
		t.Fatalf("%d %s", w.Code, w.Body)
	}
	got := ts.do(t, "GET", path, adult, nil)
	if got.Code != 200 || !strings.Contains(got.Body.String(), "Private") {
		t.Fatalf("%d %s", got.Code, got.Body)
	}
	if strings.Contains(got.Body.String(), "SECRETKEY") || strings.Contains(got.Body.String(), "stream.example.net") {
		t.Errorf("the address came through: %s", got.Body)
	}
}
