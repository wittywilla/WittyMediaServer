// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 WittyWilla and contributors

package server

import (
	"context"
	"fmt"
	"sync/atomic"
	"testing"

	"github.com/wittywilla/wittymediaserver/internal/auth"
)

// A code to sign a device in is for the profile it was made for. That profile removed, the code
// is worth nothing: it mustn't sign anyone in as whoever is given the number next.
func TestACodeDiesWithTheProfileItWasFor(t *testing.T) {
	ts := newTestServer(t)
	ctx := context.Background()
	_, admin := ts.user(t, "owner", auth.KindAdult, true, "")
	_, mum := ts.user(t, "mum", auth.KindAdult, false, "")
	kid, _ := ts.user(t, "tmp", "kids", false, `{"maxAge":7}`)

	w := ts.do(t, "POST", "/api/pair/invite", mum, map[string]any{"userId": kid.ID})
	if w.Code != 200 {
		t.Fatalf("a code for a Kids profile: %d %s", w.Code, w.Body)
	}
	var made struct {
		Code string `json:"code"`
	}
	readBody(t, w.Body.Bytes(), &made)
	if w := ts.do(t, "DELETE", fmt.Sprintf("/api/users/%d", kid.ID), mum, nil); w.Code != 200 {
		t.Fatalf("removing the profile: %d %s", w.Code, w.Body)
	}
	// The next account made: an administrator.
	next, err := ts.Auth.CreateProfile(ctx, "second-owner", "correct-horse-2", auth.KindAdult, true, "")
	if err != nil {
		t.Fatal(err)
	}
	w = ts.do(t, "POST", "/api/pair/redeem", "", map[string]any{"code": made.Code, "device": "TV"})
	if w.Code == 200 {
		var got struct {
			User struct {
				ID      int64  `json:"id"`
				Name    string `json:"name"`
				IsAdmin bool   `json:"isAdmin"`
			} `json:"user"`
		}
		readBody(t, w.Body.Bytes(), &got)
		t.Errorf("the code for profile %d (removed) signed a device in as %q (id %d, administrator %v); the new account has id %d",
			kid.ID, got.User.Name, got.User.ID, got.User.IsAdmin, next.ID)
	}
	_ = admin
}

// The same for an offer to connect a device (a code and a link), and for the profile's own codes.
func TestOffersGoWithTheirAccount(t *testing.T) {
	var co connectOffers
	spentA, spentB := &atomic.Bool{}, &atomic.Bool{}
	co.open = map[string]*connectOffer{
		"a": {find: "a", by: 2, userID: 3, spent: spentA},
		"b": {find: "b", by: 2, userID: 2, spent: spentB},
	}
	co.forgetUser(3)
	if co.open["a"] != nil || !spentA.Load() || co.open["b"] == nil || spentB.Load() {
		t.Errorf("after profile 3 went: %v, link ended %v; the other: %v", co.open["a"], spentA.Load(), co.open["b"])
	}
	co.forgetUser(2)
	if len(co.open) != 0 || !spentB.Load() {
		t.Errorf("after their maker went: %d left", len(co.open))
	}

	ts := newTestServer(t)
	_, admin := ts.user(t, "owner", auth.KindAdult, true, "")
	other, _ := ts.user(t, "second", auth.KindAdult, true, "")
	// However a code came to name an administrator who didn't make it, it signs nobody in.
	in, err := ts.pair.newInvite(ts.userID(t, admin), other.ID, admin)
	if err != nil {
		t.Fatal(err)
	}
	if w := ts.do(t, "POST", "/api/pair/redeem", "", map[string]any{"code": in.code, "device": "TV"}); w.Code == 200 {
		t.Errorf("a code naming another administrator signed a device in: %s", w.Body)
	}
}
